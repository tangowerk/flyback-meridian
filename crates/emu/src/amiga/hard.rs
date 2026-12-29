//! The image of a hard disk, a file on the card that is never whole in memory: read in pieces, and written soon after the machine has done it.
//! What is here already or not yet makes no difference to the machine, it only stands still for some pictures.

use alloc::{collections::BTreeMap, format, string::{String, ToString}, sync::Arc, vec, vec::Vec};

use luneo_beam_a500::harddisk::{Asked, SECTOR};

use crate::state::Reader;
use crate::{Error, MOST, Progress, Told, Wish, sum};

/// Read at once.
const PIECE: usize = 64 << 10;
/// What an old file system needs to be of any use.
const SMALLEST: u64 = 256 << 10;
/// Pieces kept.
const ROOM: usize = 64;
/// Sectors that wait to be written before the machine has to wait, too.
const MANY: usize = (1 << 20) / SECTOR;

#[derive(Clone)]
struct Piece {
    /// When it was last of use.
    used: u64,
    data: Arc<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq)]
enum Waits {
    No,
    Size,
    Piece(u32),
    /// Until this is written, from this sector on.
    Written(u32, Vec<u8>),
}

#[derive(Clone)]
pub struct Image {
    file: String,
    /// As soon as the card has said it.
    pub size: Option<u64>,
    pieces: BTreeMap<u32, Piece>,
    count: u64,
    /// The machine needs this one before it goes on, and will soon need that one.
    needed: Option<u32>,
    next: Option<u32>,
    /// Sectors that are still to be written.
    dirty: BTreeMap<u32, Vec<u8>>,
    waits: Waits,
    /// The card didn't do it: why. Nothing is written any more then.
    pub broken: Option<Progress>,
}

impl Image {
    pub fn new(file: &str) -> Self {
        let file = file.rsplit('/').next().unwrap_or(file).to_string();
        Self { file, size: None, pieces: BTreeMap::new(), count: 0, needed: Some(0), next: None, dirty: BTreeMap::new(), waits: Waits::No, broken: None }
    }

    /// Whether the first piece is there: then the machine can begin.
    pub fn ready(&self) -> bool {
        self.size.is_some() && (self.needed.is_none() || self.broken.is_some())
    }

    /// An Amiga has formatted it.
    pub fn is_formatted(&self) -> bool {
        self.pieces.get(&0).is_some_and(|p| p.data.starts_with(b"DOS"))
    }

    /// Something that would be destroyed here isn't touched.
    fn look(&mut self, first: &[u8]) {
        let table = first.chunks(SECTOR).take(16).any(|s| s.starts_with(b"RDSK"));
        if table || self.size.is_none_or(|s| s < SMALLEST) {
            let why = if table { "has a table of partitions, only images of a single one can be used" } else { "is too small for a hard disk" };
            self.broken = Some(Progress::Failed(format!("{} {why}", self.file)));
        }
    }

    /// Its name: what is in it changes all the time.
    pub fn id(&self) -> u64 {
        sum(self.file.to_ascii_lowercase().as_bytes())
    }

    /// Does what the machine has asked for, if all of it is here: what was read, or nothing. `Err`: the card can't. `None`: not yet.
    pub fn serve(&mut self, asked: &Asked) -> Option<Result<Vec<u8>, ()>> {
        let (from, len) = match asked {
            Asked::Read { from, len } => (*from, *len),
            Asked::Write { from, data } => (*from, data.len()),
        };
        if self.dirty.len() > MANY && self.broken.is_none() {
            return None;
        }
        let pieces = (from / PIECE as u64) as u32..((from + len as u64).div_ceil(PIECE as u64)) as u32;
        self.count += 1;
        for n in pieces.clone() {
            match self.pieces.get_mut(&n) {
                Some(piece) => piece.used = self.count,
                None if self.broken.is_some() => return Some(Err(())),
                None => {
                    self.needed = Some(n);
                    return None;
                }
            }
        }
        self.next = Some(pieces.end).filter(|n| *n as u64 * (PIECE as u64) < self.size.unwrap_or(0) && !self.pieces.contains_key(n));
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
                    out[to].copy_from_slice(self.pieces.get(&n)?.data.get(inside)?);
                }
                Some(Ok(out))
            }
            Asked::Write { data, .. } => {
                if self.broken.is_some() {
                    return Some(Err(()));
                }
                for n in pieces {
                    let (inside, of) = part(n);
                    Arc::make_mut(&mut self.pieces.get_mut(&n)?.data).get_mut(inside)?.copy_from_slice(&data[of]);
                }
                self.dirty.extend(((from / SECTOR as u64) as u32..).zip(data.as_chunks::<SECTOR>().0.iter().map(|s| s.to_vec())));
                Some(Ok(Vec::new()))
            }
        }
    }

    pub fn wants(&mut self) -> Option<Wish> {
        if self.waits != Waits::No || self.broken.is_some() {
            return None;
        }
        let Some(size) = self.size else {
            self.waits = Waits::Size;
            return Some(Wish::Names);
        };
        // What the machine stands still for goes first, then what would be lost.
        if self.needed.is_none() && let Some(first) = self.dirty.first_key_value().map(|(n, _)| *n) {
            let mut data = Vec::new();
            while data.len() < MOST && let Some(sector) = self.dirty.remove(&(first + (data.len() / SECTOR) as u32)) {
                data.extend(sector);
            }
            self.waits = Waits::Written(first, data.clone());
            return Some(Wish::Write { file: self.file.clone(), from: first as u64 * SECTOR as u64, data });
        }
        let n = self.needed.or(self.next.take())?;
        self.waits = Waits::Piece(n);
        let from = n as u64 * PIECE as u64;
        Some(Wish::Read { file: self.file.clone(), from, len: PIECE.min((size - from.min(size)) as usize) })
    }

    pub fn told(&mut self, answer: &Told) {
        match (core::mem::replace(&mut self.waits, Waits::No), answer) {
            (Waits::Size, Told::Names(names)) => match names.iter().find(|(name, _)| *name == self.file) {
                Some((_, size)) => self.size = Some(*size),
                None => self.broken = Some(Progress::Failed(format!("{} is gone", self.file))),
            },
            (Waits::Piece(n), Told::Read(data)) => {
                let mut data = data.clone();
                // The last one is shorter.
                data.resize(PIECE, 0);
                lay(&self.dirty, n, &mut data);
                self.make_room();
                if n == 0 {
                    self.look(&data);
                }
                self.pieces.insert(n, Piece { used: self.count, data: Arc::new(data) });
                self.needed = self.needed.filter(|needed| *needed != n);
            }
            (Waits::Written(..), Told::Written) => {}
            (waits, answer) => {
                self.waits = waits;
                self.back();
                self.broken = Some(Progress::Failed(match answer {
                    Told::Failed(why) => format!("{}: {why}", self.file),
                    _ => format!("{} can't be read", self.file),
                }));
            }
        }
    }

    /// What is on its way to the card is still to be written.
    fn back(&mut self) {
        if let Waits::Written(first, data) = core::mem::replace(&mut self.waits, Waits::No) {
            for (n, sector) in (first..).zip(data.as_chunks::<SECTOR>().0) {
                self.dirty.entry(n).or_insert_with(|| sector.to_vec());
            }
        }
    }

    /// The piece that nobody has needed for the longest time goes.
    fn make_room(&mut self) {
        while self.pieces.len() >= ROOM && let Some(n) = self.pieces.iter().min_by_key(|(_, p)| p.used).map(|(n, _)| *n) {
            self.pieces.remove(&n);
        }
    }

    /// For a state: the size, and the sectors that the card may not have.
    pub fn save(&self, out: &mut Vec<u8>) {
        let mut all = self.clone();
        all.back();
        out.extend(self.size.unwrap_or(0).to_le_bytes());
        out.extend((all.dirty.len() as u32).to_le_bytes());
        for (n, sector) in &all.dirty {
            out.extend(n.to_le_bytes());
            out.extend_from_slice(sector);
        }
    }

    /// This image, with what a state had still to write. The rest of it is as it is now.
    pub fn restored(&self, r: &mut Reader) -> Result<Image, Error> {
        let mut new = self.clone();
        let size = u64::from_le_bytes(r.take(8)?.try_into().map_err(|_| Error::State)?);
        if self.size.is_some_and(|now| now != size) {
            return Err(Error::State);
        }
        new.size = Some(size).filter(|s| *s > 0);
        new.back();
        // Only the beginning needs the first piece.
        new.needed = new.size.is_none().then_some(0);
        for _ in 0..r.number()? {
            let n = r.number()?;
            if n as u64 * SECTOR as u64 >= size {
                return Err(Error::State);
            }
            new.dirty.insert(n, r.take(SECTOR)?.to_vec());
        }
        if !new.dirty.is_empty() {
            new.pieces.iter_mut().for_each(|(n, piece)| lay(&new.dirty, *n, Arc::make_mut(&mut piece.data).as_mut_slice()));
        }
        Ok(new)
    }
}

/// The newer sectors over this piece.
fn lay(dirty: &BTreeMap<u32, Vec<u8>>, piece: u32, data: &mut [u8]) {
    let per = (PIECE / SECTOR) as u32;
    for (n, sector) in dirty.range(piece * per..(piece + 1) * per) {
        data[(n % per) as usize * SECTOR..][..SECTOR].copy_from_slice(sector);
    }
}
