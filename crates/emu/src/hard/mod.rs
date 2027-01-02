//! The image of a hard disk, a file on the card that is never whole in memory: read in pieces, and written soon after the machine has done it.
//! What is here already or not yet makes no difference to the machine, it only stands still for some pictures.
//!
//! Sectors are written in batches: what the card has there goes into the journal (`journal.rs`), then the journal's first block says so, then come the
//! sectors. After a power cut all of it can be done again. A state notes how long the journal was and what was still to be written; when it is
//! loaded the disk goes back to there, in batches like any others, before the machine goes on.

use alloc::{format, string::{String, ToString}, sync::Arc, vec, vec::Vec};

pub mod journal;

use self::journal::{BATCH, Back, Log};
use crate::state::Reader;
use crate::{Error, JOURNAL, Progress, Told, Wish, sum};

pub const SECTOR: usize = 512;

/// What a machine waits for: whole sectors.
#[derive(Clone, Copy)]
pub enum Asked<'a> {
    Read { from: u64, len: usize },
    Write { from: u64, data: &'a [u8] },
}

/// Looks at the first piece of an image: why a system can't use it.
pub type Check = fn(first: &[u8]) -> Option<&'static str>;

/// Read at once.
const PIECE: usize = 64 << 10;
/// What an old file system needs to be of any use.
const SMALLEST: u64 = 256 << 10;
/// Pieces kept, if the machine leaves room for them.
const ROOM: usize = 64;
/// Sectors that wait to be written before the machine has to wait, too.
const MANY: usize = (512 << 10) / SECTOR;

#[derive(Clone)]
struct Piece {
    n: u32,
    /// When it was last of use.
    used: u64,
    data: Arc<Vec<u8>>,
}

/// A sector on its way to the card.
#[derive(Clone)]
struct Sector {
    new: Vec<u8>,
    /// What the card has there, if that is known.
    old: Option<Vec<u8>>,
}

/// Sorted by their numbers. There are never many, and a tree would be 30 KB of code.
#[derive(Clone, Default)]
struct Sectors(Vec<(u32, Sector)>);

impl Sectors {
    fn insert(&mut self, n: u32, sector: Sector) {
        let i = self.0.partition_point(|(other, _)| *other < n);
        self.0.insert(i, (n, sector));
    }

    fn remove(&mut self, n: u32) -> Option<Sector> {
        self.0.binary_search_by_key(&n, |(n, _)| *n).ok().map(|i| self.0.remove(i).1)
    }
}

#[derive(Clone)]
enum Journal {
    /// Nobody was asked yet.
    Unknown,
    /// Its first block isn't here yet.
    There { size: u64, whose: u64, seed: u64, note: String },
    Open(Log),
    None,
}

/// A batch.
#[derive(Clone)]
struct Job {
    sectors: Vec<(u32, Sector)>,
    logged: bool,
    /// So many are on the card.
    done: usize,
}

/// Where a state wants the disk to be.
#[derive(Clone)]
struct Goal {
    size: u64,
    /// The journal then: `None` if there was none.
    log: Option<(u64, u64)>,
    dirty: Sectors,
    /// It is on its way there.
    begun: bool,
}

/// What it asks the card for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Size,
    Journal,
    First,
    Commit,
    Piece(u32),
    /// Sectors of the job, from this one on.
    Old(usize, usize),
    Record,
    Sectors(usize),
    Back,
}

#[derive(Clone)]
pub struct Image {
    file: String,
    check: Check,
    /// All of it, if it isn't on the card: a small one. What is written to it is only here, and in states.
    whole: Option<Arc<Vec<u8>>>,
    /// As soon as the card has said it.
    pub size: Option<u64>,
    pieces: Vec<Piece>,
    /// So many are kept. It changes only how often the card is asked.
    pub room: usize,
    count: u64,
    /// The machine needs this one before it goes on, and will soon need that one.
    needed: Option<u32>,
    next: Option<u32>,
    /// Still to be written.
    dirty: Sectors,
    job: Option<Job>,
    journal: Journal,
    back: Option<Back>,
    goal: Option<Goal>,
    /// The disk can't be as the state wants it: the machine has to begin anew.
    lost: bool,
    waits: Option<Step>,
    /// The card didn't do it: why. Nothing is written any more then.
    pub broken: Option<Progress>,
    /// Nothing can be written to it.
    fixed: bool,
}

impl Image {
    pub fn new(file: &str, check: Check) -> Self {
        let file = file.rsplit('/').next().unwrap_or(file).to_string();
        Self {
            file, check, whole: None, size: None, pieces: Vec::new(), room: ROOM, count: 0, needed: Some(0), next: None, dirty: Sectors::default(), job: None, journal: Journal::Unknown, back: None, goal: None, lost: false,
            waits: None, broken: None, fixed: false,
        }
    }

    /// The image of a CD with so many bytes: only read, and nothing of it is in a state but its name.
    pub fn of_cd(file: &str, size: u64) -> Self {
        Self { size: Some(size), journal: Journal::None, needed: None, fixed: true, ..Self::new(file, |_| None) }
    }

    /// In bytes, as a state wants it.
    pub fn wanted_size(&self) -> u64 {
        self.goal.as_ref().map(|g| g.size).or(self.size).unwrap_or(0)
    }

    pub fn file(&self) -> &str {
        &self.file
    }

    /// Whoever was asked for something won't answer any more.
    pub fn ask_again(&mut self) {
        self.waits = None;
    }

    /// One that is here already.
    pub fn whole(file: &str, check: Check, data: &[u8]) -> Self {
        let mut data = data.to_vec();
        data.resize(data.len().next_multiple_of(SECTOR), 0);
        let mut image = Self { size: Some(data.len() as u64), journal: Journal::None, needed: None, ..Self::new(file, check) };
        image.set_whole(Arc::new(data));
        image
    }

    fn set_whole(&mut self, data: Arc<Vec<u8>>) {
        self.pieces = (0..).zip(data.chunks(PIECE)).map(|(n, piece)| {
            let mut piece = piece.to_vec();
            piece.resize(PIECE, 0);
            lay(&self.dirty.0, n, &mut piece);
            Piece { n, used: 0, data: Arc::new(piece) }
        }).collect();
        self.whole = Some(data);
    }

    /// The disk is as the machine expects it, or never will be.
    pub fn is_settled(&self) -> bool {
        self.broken.is_some() || self.goal.is_none() && self.back.is_none() && self.size.is_some() && matches!(self.journal, Journal::Open(_) | Journal::None)
    }

    /// Once: the machine doesn't fit the disk, and has to begin anew.
    pub fn is_lost(&mut self) -> bool {
        if self.lost && self.broken.is_none() {
            self.needed = Some(0);
        }
        core::mem::take(&mut self.lost)
    }

    /// Whether the first piece is there: then the machine can begin.
    pub fn is_ready(&self) -> bool {
        self.is_settled() && (self.needed.is_none() || self.broken.is_some())
    }

    fn piece(&self, n: u32) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.n == n)
    }

    /// Its beginning, if that is here.
    pub fn first(&self) -> Option<&[u8]> {
        self.piece(0).map(|p| &p.data[..])
    }

    /// The same, and if it isn't it will be.
    pub fn beginning(&mut self) -> Option<&[u8]> {
        if self.piece(0).is_none() && self.broken.is_none() {
            self.needed = Some(0);
        }
        self.first()
    }

    /// Something that would be destroyed here isn't touched.
    fn look(&mut self, first: &[u8]) {
        let small = self.size.is_none_or(|s| s < SMALLEST).then_some("is too small for a hard disk");
        if let Some(why) = (self.check)(first).or(small) {
            self.fail(why);
        }
    }

    fn fail(&mut self, why: &str) {
        self.broken = Some(Progress::Failed(format!("{} {why}", self.file)));
        self.lost |= self.goal.take().is_some();
    }

    /// Its name: what is in it changes all the time.
    pub fn id(&self) -> u64 {
        sum(self.file.to_ascii_lowercase().as_bytes())
    }

    /// Does what the machine has asked for, if all of it is here: what was read, or nothing. `Err`: the card can't. `None`: not yet.
    pub fn serve(&mut self, asked: Asked) -> Option<Result<Vec<u8>, ()>> {
        let (from, len) = match asked {
            Asked::Read { from, len } => (from, len),
            Asked::Write { from, data } => (from, data.len()),
        };
        if self.dirty.0.len() > MANY && self.broken.is_none() && self.whole.is_none() || !self.is_settled() {
            return None;
        }
        let pieces = (from / PIECE as u64) as u32..((from + len as u64).div_ceil(PIECE as u64)) as u32;
        self.count += 1;
        for n in pieces.clone() {
            match self.pieces.iter_mut().find(|p| p.n == n) {
                Some(piece) => piece.used = self.count,
                None if self.broken.is_some() => return Some(Err(())),
                None => {
                    self.needed = Some(n);
                    return None;
                }
            }
        }
        self.next = Some(pieces.end).filter(|n| *n as u64 * (PIECE as u64) < self.size.unwrap_or(0) && self.piece(*n).is_none());
        // The part of a piece, and where that is in the request.
        let part = |n: u32| {
            let start = n as u64 * PIECE as u64;
            let (a, b) = (from.max(start), (from + len as u64).min(start + PIECE as u64));
            ((a - start) as usize..(b - start) as usize, (a - from) as usize..(b - from) as usize)
        };
        match asked {
            Asked::Read { .. } => {
                let mut out = vec![0; len];
                for n in pieces {
                    let (inside, to) = part(n);
                    out[to].copy_from_slice(self.piece(n)?.data.get(inside)?);
                }
                Some(Ok(out))
            }
            Asked::Write { data, .. } => {
                if self.broken.is_some() || self.fixed {
                    return Some(Err(()));
                }
                let keep = matches!(self.journal, Journal::Open(_));
                for (n, sector) in ((from / SECTOR as u64) as u32..).zip(data.as_chunks::<SECTOR>().0) {
                    let per = (PIECE / SECTOR) as u32;
                    let place = Arc::make_mut(&mut self.pieces.iter_mut().find(|p| p.n == n / per)?.data).get_mut((n % per) as usize * SECTOR..)?.get_mut(..SECTOR)?;
                    let old = self.dirty.remove(n).map_or_else(|| keep.then(|| place.to_vec()), |s| s.old);
                    place.copy_from_slice(sector);
                    self.dirty.insert(n, Sector { new: sector.to_vec(), old });
                }
                Some(Ok(Vec::new()))
            }
        }
    }

    /// All that can be done without the card.
    fn prepare(&mut self) {
        while self.job.is_none() && self.size.is_some() {
            let log = match &mut self.journal {
                Journal::Open(log) if !log.stale => Some(log),
                Journal::None => None,
                _ => return,
            };
            if !self.dirty.0.is_empty() {
                let count = self.dirty.0.len().min(BATCH);
                self.job = Some(Job { sectors: self.dirty.0.drain(..count).collect(), logged: log.is_none(), done: 0 });
                self.check_job();
            } else if let Some(back) = &mut self.back {
                if back.at < back.to {
                    return;
                }
                if !back.checked {
                    back.again();
                    back.checked = true;
                    return;
                }
                if let Some(log) = log {
                    if back.full { log.renew() } else { (log.back, log.stale) = (None, true) }
                }
                self.back = None;
            } else if let Some(mut goal) = self.goal.take() {
                match (log, goal.log) {
                    (Some(log), Some((seed, end))) if goal.begun || goal.size == self.size.unwrap_or(0) && log.fits(seed, end) => {
                        if !goal.begun && end < log.end {
                            log.back = Some((end, log.end));
                            log.stale = true;
                            self.back = Some(Back::new((end, log.end), goal.size / SECTOR as u64));
                            goal.begun = true;
                            self.goal = Some(goal);
                        } else {
                            self.pieces.clear();
                            self.dirty = goal.dirty;
                        }
                    }
                    _ => self.lost = true,
                }
            } else {
                return;
            }
        }
    }

    /// What is on the card already needn't be written.
    fn check_job(&mut self) {
        if let Some(job) = self.job.as_mut().filter(|job| !job.logged && job.sectors.iter().all(|(_, s)| s.old.is_some())) {
            job.sectors.retain(|(_, s)| s.old.as_ref() != Some(&s.new));
            if job.sectors.is_empty() {
                self.job = None;
            }
        }
    }

    fn step(&mut self) -> Option<Step> {
        if self.size.is_none() {
            return Some(Step::Size);
        }
        match &self.journal {
            Journal::Unknown => return Some(Step::Journal),
            Journal::There { .. } => return Some(Step::First),
            Journal::Open(log) if log.stale => return Some(Step::Commit),
            _ => {}
        }
        // What the machine stands still for goes first, then what would be lost.
        if let Some(n) = self.needed.filter(|_| self.is_settled()) {
            return Some(Step::Piece(n));
        }
        if let Some(job) = &self.job {
            // How many follow each other from here on.
            let run = |from: usize, good: &dyn Fn(&Sector) -> bool| job.sectors[from..].iter().zip(job.sectors[from].0..).take_while(|((n, s), at)| n == at && good(s)).count();
            if job.logged {
                return Some(Step::Sectors(run(job.done, &|_| true)));
            }
            let unknown = job.sectors.iter().position(|(_, s)| s.old.is_none());
            return Some(unknown.map_or(Step::Record, |i| Step::Old(i, run(i, &|s| s.old.is_none()))));
        }
        if self.back.is_some() {
            return Some(Step::Back);
        }
        // The machine may have needed it meanwhile. A second one wouldn't get what is written to the first.
        self.next.take().filter(|n| self.piece(*n).is_none()).map(Step::Piece)
    }

    pub fn wants(&mut self) -> Option<Wish> {
        if self.waits.is_some() || self.broken.is_some() || self.whole.is_some() {
            return None;
        }
        self.prepare();
        let step = self.step()?;
        let file = self.file.clone();
        let own = || JOURNAL.to_string();
        let wish = match (step, &mut self.journal) {
            (Step::Size, _) => Wish::Names,
            (Step::Journal, _) => Wish::Journal,
            (Step::First, _) => Wish::Read { file: own(), from: 0, len: SECTOR },
            (Step::Commit, Journal::Open(log)) => Wish::Write { file: own(), from: 0, data: log.first_block() },
            (Step::Back, Journal::Open(log)) => {
                let back = self.back.as_ref()?;
                let (from, most) = log.place(back.at);
                Wish::Read { file: own(), from, len: most.min((back.to - back.at) as usize * SECTOR) }
            }
            (Step::Record, Journal::Open(log)) => {
                let job = self.job.as_ref()?;
                let sectors = job.sectors.iter().map(|(n, s)| (*n, s.old.as_deref().unwrap_or(&[0; SECTOR])));
                let Some((at, data, _)) = log.record(sectors) else {
                    // The disk has to get where it is going, or it would be a mixture. A power cut changes nothing in that.
                    self.back.iter_mut().for_each(|back| back.full = true);
                    self.job.iter_mut().for_each(|job| job.logged = true);
                    return self.wants();
                };
                Wish::Write { file: own(), from: log.place(at).0, data }
            }
            (Step::Old(i, count), _) => Wish::Read { file, from: self.job.as_ref()?.sectors[i].0 as u64 * SECTOR as u64, len: count * SECTOR },
            (Step::Sectors(count), _) => {
                let job = self.job.as_ref()?;
                let sectors = &job.sectors[job.done..][..count];
                Wish::Write { file, from: sectors.first()?.0 as u64 * SECTOR as u64, data: sectors.iter().flat_map(|(_, s)| s.new.iter().copied()).collect() }
            }
            (Step::Piece(n), _) => {
                let from = n as u64 * PIECE as u64;
                let size = self.size.unwrap_or(0);
                Wish::Read { file, from, len: PIECE.min((size - from.min(size)) as usize) }
            }
            _ => return None,
        };
        self.waits = Some(step);
        Some(wish)
    }

    /// The way back can't be read: the disk stays as it is.
    fn give_up(&mut self) {
        if let Journal::Open(log) = &mut self.journal {
            log.renew();
        }
        self.back = None;
        self.lost |= self.goal.take().is_some();
    }

    pub fn told(&mut self, answer: &Told) {
        let Some(step) = self.waits.take() else { return };
        match (step, answer) {
            (Step::Size, Told::Names(names)) => match names.iter().find(|(name, _)| *name == self.file) {
                Some((_, size)) => self.size = Some(*size),
                None => self.fail("is gone"),
            },
            (Step::Journal, Told::Journal { size, whose, seed, note }) => self.journal = Journal::There { size: *size, whose: *whose, seed: *seed, note: note.clone() },
            // Without one states don't fit, that is all.
            (Step::Journal, _) => self.journal = Journal::None,
            (Step::First, Told::Read(data)) => {
                let Journal::There { size, whose, seed, note } = self.journal.clone() else { return };
                self.journal = Log::open(data, size, whose, seed, note).map_or(Journal::None, |log| {
                    self.back = log.back.map(|back| Back::new(back, self.size.unwrap_or(0) / SECTOR as u64));
                    // The power went on the way to this very state.
                    if let (Some(goal), Some((from, _))) = (&mut self.goal, log.back) {
                        goal.begun = goal.log == Some((log.seed, from)) && self.size == Some(goal.size);
                    }
                    Journal::Open(log)
                });
            }
            (Step::Commit, Told::Written) => {
                if let Journal::Open(log) = &mut self.journal {
                    log.stale = false;
                }
            }
            (Step::Old(from, count), Told::Read(data)) if data.len() == count * SECTOR => {
                if let Some(job) = &mut self.job {
                    job.sectors[from..].iter_mut().zip(data.chunks(SECTOR)).for_each(|((_, s), old)| s.old = Some(old.to_vec()));
                }
                self.check_job();
            }
            (Step::Record, Told::Written) => {
                if let (Journal::Open(log), Some(job)) = (&mut self.journal, &mut self.job) {
                    // Only its length counts here.
                    if let Some((.., end)) = log.record(job.sectors.iter().map(|(n, _)| (*n, &[0; SECTOR][..]))) {
                        (log.end, log.stale, job.logged) = (end, true, true);
                    }
                }
            }
            (Step::Sectors(count), Told::Written) => {
                self.job = self.job.take().map(|job| Job { done: job.done + count, ..job }).filter(|job| job.done < job.sectors.len());
            }
            (Step::Back, Told::Read(data)) => {
                let (Journal::Open(log), Some(back)) = (&self.journal, &mut self.back) else { return };
                match back.read(log, data) {
                    Some(_) if !back.checked => {}
                    Some(sectors) => sectors.into_iter().for_each(|(n, new)| self.dirty.insert(n, Sector { new, old: None })),
                    None => self.give_up(),
                }
            }
            (Step::Piece(n), Told::Read(data)) => {
                let mut data = data.clone();
                // The last one is shorter.
                data.resize(PIECE, 0);
                if let Some(job) = &self.job {
                    lay(&job.sectors, n, &mut data);
                }
                lay(&self.dirty.0, n, &mut data);
                self.make_room();
                if n == 0 {
                    self.look(&data);
                }
                self.pieces.push(Piece { n, used: self.count, data: Arc::new(data) });
                self.needed = self.needed.filter(|needed| *needed != n);
            }
            (_, Told::Failed(why)) => self.fail(&format!("can't be used: {why}")),
            _ => self.fail("can't be read"),
        }
    }

    /// The piece that nobody has needed for the longest time goes.
    fn make_room(&mut self) {
        while self.pieces.len() >= self.room && let Some((i, _)) = self.pieces.iter().enumerate().min_by_key(|(_, p)| p.used) {
            self.pieces.swap_remove(i);
        }
    }

    /// For a state: the size, the journal's length, and the sectors that the card may not have.
    pub fn save(&self, out: &mut Vec<u8>) {
        let none: &[(u32, Sector)] = &[];
        // What is in both is newer in the second.
        let (size, log, first, second) = match &self.goal {
            Some(goal) => (goal.size, goal.log, none, &goal.dirty.0[..]),
            None => {
                let log = if let Journal::Open(log) = &self.journal { Some((log.seed, log.end)) } else { None };
                (self.size.unwrap_or(0), log, self.job.as_ref().map_or(none, |job| &job.sectors), &self.dirty.0[..])
            }
        };
        out.extend(size.to_le_bytes());
        out.push(log.is_some() as u8);
        let (seed, end) = log.unwrap_or_default();
        out.extend(seed.to_le_bytes());
        out.extend(end.to_le_bytes());
        let count = out.len();
        out.extend([0; 4]);
        let (mut a, mut b, mut all) = (first.iter().peekable(), second.iter().peekable(), 0u32);
        while let Some(n) = a.peek().into_iter().chain(b.peek()).map(|(n, _)| *n).min() {
            let old = a.next_if(|s| s.0 == n);
            if let Some((_, sector)) = b.next_if(|s| s.0 == n).or(old) {
                out.extend(n.to_le_bytes());
                out.extend_from_slice(&sector.new);
                all += 1;
            }
        }
        out[count..count + 4].copy_from_slice(&all.to_le_bytes());
    }

    /// This image on its way to where a state had it.
    pub fn restored(&self, r: &mut Reader) -> Result<Image, Error> {
        let long = |r: &mut Reader| Ok::<_, Error>(r.number()? as u64 | (r.number()? as u64) << 32);
        let (size, there) = (long(r)?, r.byte()? != 0);
        let place = (long(r)?, long(r)?);
        let log = there.then_some(place);
        let mut goal = Goal { size, log, dirty: Sectors::default(), begun: false };
        for _ in 0..r.number()? {
            let n = r.number()?;
            if (n as u64 + 1) * SECTOR as u64 > size {
                return Err(Error::State);
            }
            if goal.dirty.0.last().is_some_and(|(before, _)| *before >= n) {
                return Err(Error::State);
            }
            goal.dirty.0.push((n, Sector { new: r.take(SECTOR)?.to_vec(), old: None }));
        }
        if let Some(data) = &self.whole {
            if size != data.len() as u64 {
                return Err(Error::State);
            }
            let mut new = Image { dirty: goal.dirty, ..self.clone() };
            new.set_whole(data.clone());
            return Ok(new);
        }
        let fits = match &self.journal {
            Journal::Open(now) => {
                // Before this way back begins, the journal gets longer by the record of a batch that has begun, and by what another way back needs.
                let mut now = now.clone();
                if let Some(job) = self.job.as_ref().filter(|job| !job.logged)
                    && let Some((.., end)) = now.record(job.sectors.iter().map(|(n, _)| (*n, &[0; SECTOR][..])))
                {
                    now.end = end;
                }
                now.end += now.back.map_or(0, |(from, to)| to - from);
                self.size == Some(size) && log.is_some_and(|(seed, end)| now.fits(seed, end))
            }
            Journal::None => false,
            // It turns out later.
            _ => true,
        };
        if !fits || self.broken.is_some() {
            return Err(Error::State);
        }
        // A batch that has begun is ended first. The machine as it was before has nothing more to write.
        let mut new = Image { goal: Some(goal), waits: None, next: None, lost: false, ..self.clone() };
        new.dirty.0.clear();
        if let Some(back) = &mut new.back {
            back.again();
        }
        if new.size.is_some() {
            new.needed = None;
        }
        Ok(new)
    }
}

/// These sectors over a piece.
fn lay(sectors: &[(u32, Sector)], piece: u32, data: &mut [u8]) {
    let per = (PIECE / SECTOR) as u32;
    for (n, sector) in sectors.iter().filter(|(n, _)| n / per == piece) {
        data[(n % per) as usize * SECTOR..][..SECTOR].copy_from_slice(&sector.new);
    }
}

#[cfg(test)]
mod tests {
    use super::journal::note;
    use super::*;

    const SECTORS: usize = 3000;

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }
    }

    struct Card {
        image: Vec<u8>,
        journal: Vec<u8>,
        seed: u64,
        whose: u64,
        /// Blocks until the power goes.
        left: usize,
    }

    impl Card {
        /// False: the power went.
        fn serve(&mut self, image: &mut Image) -> bool {
            let Some(wish) = image.wants() else { return true };
            let part = |all: &[u8], from: u64, len: usize| Told::Read(all[(from as usize).min(all.len())..(from as usize + len).min(all.len())].to_vec());
            let told = match wish {
                Wish::Names => Told::Names(vec![("a.hdf".into(), self.image.len() as u64)]),
                Wish::Journal => {
                    self.seed += 1;
                    Told::Journal { size: self.journal.len() as u64, whose: self.whose, seed: self.seed, note: "12 /a b.hdf".into() }
                }
                Wish::Read { file, from, len } => part(if file == JOURNAL { &self.journal } else { &self.image }, from, len),
                Wish::Write { file, from, data } => {
                    let to = if file == JOURNAL { &mut self.journal } else { &mut self.image };
                    for (i, block) in data.chunks(SECTOR).enumerate() {
                        if self.left == 0 {
                            return false;
                        }
                        self.left -= 1;
                        to[from as usize + i * SECTOR..][..SECTOR].copy_from_slice(block);
                    }
                    Told::Written
                }
                _ => panic!("a disk needs only files"),
            };
            image.told(&told);
            true
        }

        /// Until nothing is left to be done.
        fn drain(&mut self, image: &mut Image) -> bool {
            loop {
                if !self.serve(image) {
                    return false;
                }
                if image.waits.is_none() && image.is_settled() && image.job.is_none() && image.dirty.0.is_empty() && !matches!(&image.journal, Journal::Open(l) if l.stale) {
                    return true;
                }
            }
        }
    }

    fn saved(image: &Image) -> Vec<u8> {
        let mut out = Vec::new();
        image.save(&mut out);
        out
    }

    /// Whatever happens in whatever order, and whenever the power goes: with a state that is taken comes the disk of its time.
    #[test]
    fn every_state_finds_its_disk() {
        let (mut back, mut refused, mut cuts, mut half) = (0, 0, 0, 0);
        for round in 0..60 {
            let mut r = Random(round);
            let mut card = Card { image: vec![1; SECTORS * SECTOR], journal: vec![3; (1 + 16 * 512 + r.below(3000)) * SECTOR], seed: 0, whose: 7, left: usize::MAX };
            let mut image = Image::new("x/a.hdf", |_| None);
            assert!(card.drain(&mut image));
            let mut disk = card.image.clone();
            let mut states: Vec<(Vec<u8>, Vec<u8>)> = vec![(saved(&image), disk.clone())];
            for _ in 0..150 {
                match r.below(12) {
                    0..5 => {
                        let most = if r.below(4) == 0 { 256 } else { 6 };
                        let len = 1 + r.below(most);
                        let at = r.below(SECTORS - len);
                        let data: Vec<u8> = (0..len).flat_map(|_| [r.below(256) as u8; SECTOR]).collect();
                        let asked = Asked::Write { from: (at * SECTOR) as u64, data: &data };
                        while image.serve(asked).is_none() {
                            (0..1 + r.below(3)).for_each(|_| assert!(card.serve(&mut image)));
                        }
                        disk[at * SECTOR..][..data.len()].copy_from_slice(&data);
                    }
                    5 => {
                        let at = r.below(SECTORS - 9);
                        let read = loop {
                            if let Some(read) = image.serve(Asked::Read { from: (at * SECTOR) as u64, len: 9 * SECTOR }) {
                                break read.unwrap();
                            }
                            (0..1 + r.below(3)).for_each(|_| assert!(card.serve(&mut image)));
                        };
                        assert!(read == disk[at * SECTOR..][..9 * SECTOR]);
                    }
                    6..8 => _ = card.serve(&mut image),
                    8 => states.push((saved(&image), disk.clone())),
                    9 => {
                        // Back in time, without waiting for what is on its way.
                        let (state, then) = &states[r.below(states.len())];
                        match image.restored(&mut Reader(state)) {
                            Ok(new) => {
                                assert!(saved(&new) == *state);
                                (image, disk) = (new, then.clone());
                                back += 1;
                                if r.below(2) == 0 {
                                    assert!(card.drain(&mut image) && !image.lost);
                                    assert!(card.image == disk);
                                } else {
                                    (0..r.below(9)).for_each(|_| _ = card.serve(&mut image));
                                }
                            }
                            Err(_) => refused += 1,
                        }
                    }
                    _ => {
                        // The power goes, sometimes several times in a row, and somebody goes on from a state, or without one.
                        let at_once = r.below(3) == 0;
                        let which = r.below(states.len());
                        for _ in 0..1 + r.below(3) {
                            card.left = r.below(900);
                            while card.left > 0 && !image.lost && !(card.drain(&mut image)) {}
                            card.left = usize::MAX;
                            cuts += 1;
                            let new = Image::new("a.hdf", |_| None);
                            image = if at_once { new } else { new.restored(&mut Reader(&states[which].0)).unwrap() };
                            half += (!at_once) as usize;
                        }
                        assert!(card.drain(&mut image));
                        if !at_once && !image.is_lost() {
                            assert!(card.image == states[which].1, "round {round}");
                        }
                        image.lost = false;
                        disk = card.image.clone();
                        states.push((saved(&image), disk.clone()));
                    }
                }
                assert!(image.broken.is_none());
            }
        }
        assert!(back > 100 && refused > 50 && cuts > 500 && half > 300, "{back} {refused} {cuts} {half}");
    }

    fn a_card(whose: u64, ring: usize) -> (Card, Image) {
        let mut card = Card { image: vec![b'0'; SECTORS * SECTOR], journal: vec![0; (1 + ring) * SECTOR], seed: whose << 32, whose, left: usize::MAX };
        let mut image = Image::new("a.hdf", |_| None);
        assert!(card.drain(&mut image));
        (card, image)
    }

    fn write(card: &mut Card, image: &mut Image, sector: usize, count: usize, value: u8) {
        let asked = Asked::Write { from: (sector * SECTOR) as u64, data: &vec![value; count * SECTOR] };
        while image.serve(asked).is_none() {
            assert!(card.serve(image));
        }
        assert!(card.drain(image));
    }

    /// The machine reads what it wrote last, also with little room for pieces and whenever they come. If what was asked for ahead of it came a second
    /// time, only one of the two would get what is written, and when that one goes the disk is an old one.
    #[test]
    fn nothing_old_is_read() {
        for round in 0..40 {
            let mut r = Random(round);
            let (mut card, mut image) = a_card(1, 16 * 512);
            image.room = 4 + r.below(3);
            let (mut disk, mut at) = (card.image.clone(), 0);
            for step in 0..400 {
                // Often the same place once more, as a folder is, mostly on from there, as files are.
                at = match r.below(8) {
                    0 => r.below(SECTORS - 16),
                    1..5 => at,
                    _ => (at + 16 + r.below(100)) % (SECTORS - 16),
                };
                let (from, len) = ((at * SECTOR) as u64, (1 + r.below(16)) * SECTOR);
                let data = (r.below(3) == 0).then(|| vec![r.below(256) as u8; len]);
                let read = loop {
                    if let Some(read) = image.serve(data.as_ref().map_or(Asked::Read { from, len }, |data| Asked::Write { from, data })) {
                        break read.unwrap();
                    }
                    // The next wish may go out before the machine runs again.
                    (0..1 + r.below(3)).for_each(|_| assert!(card.serve(&mut image)));
                };
                let disk = &mut disk[from as usize..][..len];
                match data {
                    Some(data) => disk.copy_from_slice(&data),
                    None => assert!(read == disk, "round {round}, step {step}"),
                }
                (0..r.below(3)).for_each(|_| assert!(card.serve(&mut image)));
            }
            assert!(card.drain(&mut image) && card.image == disk, "round {round}");
        }
    }

    /// One without a card: what was written goes with the state.
    #[test]
    fn a_whole_one_needs_nobody() {
        let mut image = Image::whole("a.img", |_| None, &vec![7; 300 * SECTOR - 5]);
        assert!(image.is_ready() && image.size == Some(300 * SECTOR as u64) && image.wants().is_none());
        let empty = saved(&image);
        for n in [3u64, 4, 299, 3] {
            assert_eq!(image.serve(Asked::Write { from: n * SECTOR as u64, data: &[n as u8; SECTOR] }), Some(Ok(vec![])));
        }
        let read = |image: &mut Image, n: u64| image.serve(Asked::Read { from: n * SECTOR as u64, len: SECTOR }).unwrap().unwrap()[0];
        let state = saved(&image);
        let mut old = image.restored(&mut Reader(&empty)).unwrap();
        let mut new = old.restored(&mut Reader(&state)).unwrap();
        assert!([3, 4, 5, 299].map(|n| read(&mut new, n)) == [3, 4, 7, 43] && [3, 299].map(|n| read(&mut old, n)) == [7, 7]);
        assert!(image.wants().is_none() && saved(&new) == state);
    }

    /// Even if two disks get the same file for their journals, none of them ever gets the other one's sectors, nor a part of its own.
    #[test]
    fn a_strange_journal_changes_nothing() {
        let (mut back, mut kept) = (0, 0);
        for before in 0..6 {
            for between in 0..6 {
                for len in [1, 5, 500] {
                    let ((mut a, mut one), (mut b, mut two)) = (a_card(1, 16 * 512), a_card(2, 16 * 512));
                    let (state, then) = (saved(&one), a.image.clone());
                    (0..before).for_each(|n| write(&mut a, &mut one, 100 * n, 1, b'a'));
                    let now = a.image.clone();
                    core::mem::swap(&mut a.journal, &mut b.journal);
                    (0..between).for_each(|n| write(&mut b, &mut two, 200 + 100 * n, len, b'b'));
                    core::mem::swap(&mut a.journal, &mut b.journal);
                    let mut one = one.restored(&mut Reader(&state)).unwrap();
                    assert!(a.drain(&mut one));
                    let lost = one.is_lost();
                    assert!(a.image == if lost { &now[..] } else { &then[..] }, "{before} {between} {len}");
                    (back, kept) = (back + !lost as u32, kept + lost as u32);
                    // Started again, with the other one's journal.
                    core::mem::swap(&mut a.journal, &mut b.journal);
                    let before = a.image.clone();
                    let mut one = Image::new("a.hdf", |_| None).restored(&mut Reader(&state)).unwrap();
                    assert!(a.drain(&mut one) && a.image == before);
                }
            }
        }
        assert!(back > 10 && kept > 10, "{back} {kept}");
    }

    #[test]
    fn a_journal_says_whose_it_is() {
        let (mut card, mut image) = a_card(5, 16 * 512);
        write(&mut card, &mut image, 3, 2, b'x');
        let (size, first) = (card.journal.len() as u64, &card.journal[..SECTOR]);
        assert_eq!(note(first, size), Some((5, "12 /a b.hdf")));
        assert_eq!((note(first, size - 512), note(&first[1..], size), note(&[0; SECTOR], size)), (None, None, None));
        for i in 0..SECTOR {
            let mut bad = first.to_vec();
            bad[i] ^= 1;
            assert_eq!(note(&bad, size), None, "{i}");
        }
        let long = Log::open(&[], size, 5, 1, "x".repeat(447)).unwrap().first_block();
        assert_eq!((long.len(), note(&long, size)), (SECTOR, None));
    }

    /// All of the way back is read before the first sector is written.
    #[test]
    fn damage_far_back_changes_nothing() {
        let (mut card, mut image) = a_card(1, 16 * 512);
        let state = saved(&image);
        (0..5).for_each(|n| write(&mut card, &mut image, 500 * n, 500, b'a'));
        let now = card.image.clone();
        let Journal::Open(log) = &image.journal else { panic!() };
        let end = log.end as usize;
        for block in [0, 3, 700, 1500, end - 1] {
            card.journal[(1 + block) * SECTOR + 100] ^= 1;
            let mut back = image.restored(&mut Reader(&state)).unwrap();
            assert!(card.drain(&mut back) && back.is_lost() && card.image == now, "{block}");
            card.journal[(1 + block) * SECTOR + 100] ^= 1;
            // As it was, with its first block.
            card.journal[..SECTOR].copy_from_slice(&log.first_block());
        }
        let mut back = image.restored(&mut Reader(&state)).unwrap();
        assert!(card.drain(&mut back) && !back.is_lost() && card.image.iter().all(|b| *b == b'0'));
    }

    /// However often the power goes on the way back: it ends where it was to end, also if the journal has no more room for it.
    #[test]
    fn the_way_back_has_an_end() {
        let mut full = 0;
        for left in (300..1300).step_by(37) {
            let (mut card, mut image) = a_card(1, 16 * 512);
            let state = saved(&image);
            (0..5).for_each(|n| write(&mut card, &mut image, 500 * n, 500, b'a' + n as u8));
            let mut image = image.restored(&mut Reader(&state)).unwrap();
            for _ in 0..40 {
                card.left = left;
                if card.drain(&mut image) {
                    break;
                }
                full += image.back.as_ref().is_some_and(|b| b.full) as u32;
                image = Image::new("a.hdf", |_| None).restored(&mut Reader(&state)).unwrap();
            }
            card.left = usize::MAX;
            assert!(card.drain(&mut image) && !image.is_lost() && card.image.iter().all(|b| *b == b'0'), "{left}");
            // It goes on like any other.
            let state = saved(&image);
            write(&mut card, &mut image, 7, 100, b'x');
            let mut image = image.restored(&mut Reader(&state)).unwrap();
            assert!(card.drain(&mut image) && !image.is_lost() && card.image.iter().all(|b| *b == b'0'), "{left}");
        }
        assert!(full > 0);
    }
}
