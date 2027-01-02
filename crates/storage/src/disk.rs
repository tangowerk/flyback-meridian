//! What is remembered of a medium: blocks that were read, more of them than somebody asked for, and blocks that are still to be written.
//!
//! Writing goes in rounds: `barrier` ends one. The blocks of a round go to the device in any order and put together, as soon as there are enough
//! for a long command. When the round is ended and all of it is gone, the device is told to empty its cache, and only then the next round
//! begins. So the medium never has something of a round without all of those before it, whatever the device does with its cache, and nobody has
//! to wait for that.
//!
//! A device may stop answering in the middle, or lose its connection for a moment. Then nothing is lost: what isn't stored waits for some seconds
//! until it is back. But nothing goes to one that isn't the same any more, so what was stored last is remembered, to be compared (`proof`).

use crate::port::{BLOCK, Buffer, PAGE, pages};
use crate::Error;
use crate::extents::Extents;
use alloc::{collections::VecDeque, rc::Rc, string::String, vec::Vec};
use core::cell::RefCell;

type Block = [u8; BLOCK];

/// Blocks of the smallest command for reading.
const SMALL: u32 = (PAGE / BLOCK) as u32;
/// What every device can do.
const SAFE: u32 = 128;
/// After a fault of a large command they are small, until so many went well. After every other one it takes four times as many.
const PROBATION: u32 = 32;
/// So many large pieces are read before somebody wants them.
const AHEAD: usize = 2;
/// Bytes of blocks that were read. The oldest make room.
const KEPT: usize = 4 << 20;
/// Whoever writes more than this waits until some is written.
const WAITING: usize = 4096;
/// So many blocks may be in the cache of the device: they are kept here until it has stored them, as it may lose them.
const CACHED: usize = 16 << 10;
/// What belongs to a round that nobody has ended goes when nothing was added for so long, and is stored after another while. Whoever wants to
/// know whether it is stored hasn't to wait for that.
const PATIENCE_US: u64 = 10_000;
const STORE_US: u64 = 200_000;
/// So many blocks of those that were stored last are remembered.
const PROOF: usize = 1024;
/// How often a round is written anew after the connection was lost.
const TRIES: u8 = 4;

/// What there is to know of a medium.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// What the device calls itself.
    pub name: String,
    pub blocks: u64,
    pub protected: bool,
}

struct Run {
    at: u64,
    count: u32,
    data: Buffer,
    used: u64,
    /// Nobody has wanted any of it yet.
    fresh: bool,
}

impl Run {
    fn get(&self, at: u64) -> Option<&Block> {
        let i = at.checked_sub(self.at).filter(|i| *i < self.count as u64)? as usize;
        self.data.get(i / (PAGE / BLOCK))?.0.as_chunks().0.get(i % (PAGE / BLOCK))
    }

    fn end(&self) -> u64 {
        self.at + self.count as u64
    }
}

/// Copies whole blocks into a buffer, from its block `i` on.
fn fill(to: &mut Buffer, i: usize, bytes: &[u8]) {
    let (mut page, mut at, mut bytes) = (i / (PAGE / BLOCK), i % (PAGE / BLOCK) * BLOCK, bytes);
    while let Some(to) = to.get_mut(page).filter(|_| !bytes.is_empty()) {
        let n = bytes.len().min(PAGE - at);
        to.0[at..at + n].copy_from_slice(&bytes[..n]);
        (page, at, bytes) = (page + 1, 0, &bytes[n..]);
    }
}

#[derive(Default)]
struct Round {
    /// Still to go to the device.
    blocks: Extents,
    /// The device has them, or is just getting them, but may not have stored them yet.
    cached: Extents,
    ended: bool,
    /// When the last block came.
    since: u64,
    /// Where the next command goes on.
    next: u64,
    tries: u8,
}

/// What the device is to do next.
pub(crate) enum Order {
    Read { at: u64, count: u32, data: Buffer },
    Write { at: u64, count: u32, data: Buffer },
    Sync,
    /// To park: see `Disk::park`.
    Stop,
    /// It did, and is needed again.
    Start,
}

#[derive(Default)]
struct State {
    runs: Vec<Run>,
    clock: u64,
    /// Somebody waits for this block, and what was asked for ahead of anybody: where, and how many.
    wanted: Option<u64>,
    ahead: Option<(u64, u32)>,
    /// So many blocks at most in one command, for now and at all.
    most: u32,
    limit: u32,
    /// How many have to go well until the limit is raised, and how many it takes the next time.
    probation: (u32, u32),
    /// A block that can't be read, until somebody has heard of it.
    bad: Option<u64>,
    reading: Option<(u64, u32)>,
    /// The first one is being written.
    rounds: VecDeque<Round>,
    /// Blocks in all rounds that are still to go to the device, and those that it has in its cache.
    waiting: usize,
    cached: usize,
    /// Somebody waits until everything is stored.
    hurry: bool,
    /// Blocks of the last command for writing.
    writing: u32,
    /// It is to park when it has nothing else to do, and it has.
    park: bool,
    parked: bool,
    /// Blocks that were read to find out what is on the medium, and those that were stored last, the newest at the end.
    marks: Extents,
    stored: VecDeque<Extents>,
    /// The device isn't there. So long everybody waits for it.
    away: Option<u64>,
    dead: Option<Error>,
    /// Somebody was told to wait.
    waits: bool,
    now: u64,
    /// What the device was told to do last (see `Stats::us`), and when.
    busy: Option<(usize, u64)>,
    /// Buffers to be used again.
    spare: Vec<Buffer>,
    stats: Stats,
}

/// For the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub read: u64,
    pub written: u64,
    pub commands: u32,
    pub syncs: u32,
    /// Blocks that were lost, as the medium went away before they were stored.
    pub lost: u32,
    /// How long the device was busy with reading, with writing and with emptying its cache.
    pub us: [u64; 3],
    /// How many commands that were.
    pub each: [u32; 3],
}

/// One medium. Shared by the drive it is in and by whoever uses its volumes.
pub struct Disk {
    pub about: About,
    /// Blocks of the largest command.
    large: u32,
    state: RefCell<State>,
}

impl State {
    fn alive(&self) -> Result<(), Error> {
        self.dead.map_or(Ok(()), Err)
    }

    /// The newest of what is still to be written.
    fn unwritten(&self, at: u64) -> Option<&Block> {
        self.rounds.iter().rev().find_map(|r| r.blocks.get(at).or_else(|| r.cached.get(at)))
    }

    fn buffer(&mut self, bytes: usize) -> Buffer {
        let n = bytes.div_ceil(PAGE);
        match self.spare.iter().position(|b| b.len() == n) {
            Some(i) => self.spare.swap_remove(i),
            None => pages(bytes),
        }
    }

    fn give_back(&mut self, data: Buffer) {
        if self.spare.len() < 4 && !data.is_empty() {
            self.spare.push(data);
        }
    }

    /// A command for so many blocks went wrong.
    fn shrink(&mut self, count: u32) {
        if count > SAFE {
            self.limit = SAFE;
            let (_, needs) = self.probation;
            self.probation = (needs, needs.saturating_mul(4));
        }
    }

    /// One went well.
    fn grow(&mut self, large: u32) {
        if self.limit < large {
            self.probation.0 = self.probation.0.saturating_sub(1);
            if self.probation.0 == 0 {
                self.limit = large;
            }
        }
    }

    fn die(&mut self, why: Error) {
        self.dead.get_or_insert(why);
        self.stats.lost += (self.waiting + self.cached) as u32;
        (self.waiting, self.cached, self.wanted, self.ahead) = (0, 0, None, None);
        self.rounds.clear();
        self.runs.clear();
        self.spare.clear();
        self.stored.clear();
    }

    /// The newest that is on the medium, as far as the device has said the truth.
    fn remember(&mut self, stored: Extents) {
        for (at, block) in self.marks.clone().blocks() {
            if let Some(new) = stored.get(at).filter(|new| *new != block) {
                self.marks.put(at, 1, Rc::from(&new[..]), 0);
            }
        }
        self.stored.push_back(stored);
        let mut more = self.stored.iter().map(Extents::len).sum::<usize>().saturating_sub(PROOF);
        while more > 0
            && let Some(oldest) = self.stored.front_mut()
        {
            if oldest.len() <= more {
                more -= oldest.len();
                self.stored.pop_front();
            } else if let Some((at, count)) = oldest.run(0, more as u32) {
                more -= count as usize;
                oldest.take(at, count);
            }
        }
    }
}

impl Disk {
    pub fn new(about: About, most: usize) -> Self {
        let large = (most / BLOCK) as u32;
        Self { about, large, state: RefCell::new(State { most: large, limit: large, probation: (0, PROBATION), ..State::default() }) }
    }

    /// Whether this block can be read at once. If not it will be, some time after.
    pub fn is_there(&self, at: u64) -> Result<bool, Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        if at >= self.about.blocks {
            return Err(Error::Read);
        }
        if s.bad.take_if(|b| *b == at).is_some() {
            return Err(Error::Read);
        }
        if s.unwritten(at).is_some() {
            return Ok(true);
        }
        s.clock += 1;
        let clock = s.clock;
        let Some(run) = s.runs.iter_mut().find(|r| r.get(at).is_some()) else {
            // One waits at a time; whoever is forgotten asks again.
            if s.reading.is_none_or(|(from, count)| !(from..from + count as u64).contains(&at)) {
                s.wanted = Some(at);
            }
            s.waits = true;
            return Ok(false);
        };
        (run.used, run.fresh) = (clock, false);
        // Whoever has read a small piece to its end goes on, and from then on in large ones: one of them is always on its way, and one more is
        // there already, so that the device needn't wait while somebody copies what came.
        let is_large = run.count > SMALL;
        if is_large && (at - run.at).is_multiple_of(64) || at + 1 == run.end() {
            let (mut end, count) = (run.end(), (run.count * 4).clamp(SMALL, self.large));
            for _ in 0..if is_large { AHEAD } else { 1 } {
                if s.reading.is_some_and(|(from, _)| from == end) {
                    break;
                }
                let Some(next) = s.runs.iter_mut().find(|r| r.get(end).is_some()) else {
                    if end < self.about.blocks && s.bad.is_none() {
                        s.ahead = Some((end, count));
                    }
                    break;
                };
                // It is needed soon.
                next.used = clock;
                end = next.end();
            }
        }
        Ok(true)
    }

    /// False: it isn't there, see `is_there`.
    pub fn read(&self, at: u64, to: &mut Block) -> Result<bool, Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        let found = match s.unwritten(at) {
            Some(block) => Some(block),
            None => s.runs.iter().find_map(|r| r.get(at)),
        };
        if let Some(block) = found {
            *to = *block;
        }
        Ok(found.is_some())
    }

    /// Blocks in one piece; `None`: some of them aren't there yet, see `is_there`.
    pub fn several(&self, at: u64, count: u32) -> Result<Option<Vec<u8>>, Error> {
        for i in 0..count as u64 {
            if !self.is_there(at.saturating_add(i))? {
                return Ok(None);
            }
        }
        let mut all = alloc::vec![0; count as usize * BLOCK];
        for (i, block) in all.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            if !self.read(at + i as u64, block)? {
                return Ok(None);
            }
        }
        Ok(Some(all))
    }

    /// Takes a block that is to be written.
    pub fn write(&self, at: u64, block: &Block) -> Result<(), Error> {
        self.write_many(at, 1, &Rc::from(&block[..]), 0)
    }

    /// Takes blocks that follow each other: `count` of them, from byte `from` of `data` on.
    pub fn write_many(&self, at: u64, count: u32, data: &Rc<[u8]>, from: usize) -> Result<(), Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        if self.about.protected {
            return Err(Error::Protected);
        }
        if at.checked_add(count as u64).is_none_or(|end| end > self.about.blocks) || data.len() < from + count as usize * BLOCK {
            return Err(Error::Write);
        }
        if s.rounds.back().is_none_or(|r| r.ended) {
            s.rounds.push_back(Round::default());
        }
        let now = s.now;
        if let Some(round) = s.rounds.back_mut() {
            round.since = now;
            let before = round.blocks.len();
            round.blocks.put(at, count, data.clone(), from);
            s.waiting += round.blocks.len() - before;
        }
        Ok(())
    }

    /// Whether more may be written.
    pub fn has_room(&self) -> Result<bool, Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        s.waits |= s.waiting >= WAITING;
        Ok(s.waiting < WAITING)
    }

    /// Whether somebody had to wait for the device since this was asked: then it is no use to ask again in the same turn.
    pub fn take_waits(&self) -> bool {
        core::mem::take(&mut self.state.borrow_mut().waits)
    }

    /// Ends a round: what was written before is on the medium before what will be written after.
    pub fn barrier(&self) {
        if let Some(round) = self.state.borrow_mut().rounds.back_mut() {
            round.ended = true;
        }
    }

    /// Whether everything is on the medium that was written.
    pub fn is_stored(&self) -> Result<bool, Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        s.hurry = s.waiting + s.cached > 0;
        Ok(!s.hurry)
    }

    /// Before the power may go: stores everything and tells the device to stop, true when it has. There are some that say at once that they
    /// have stored their cache, and lose it when the power goes right after; stopping is what they take seriously. Whoever writes afterwards
    /// has to ask again.
    pub fn park(&self) -> bool {
        let s = &mut *self.state.borrow_mut();
        s.hurry = s.waiting + s.cached > 0;
        // Not for later, if it has stopped already: it would stop again after whatever is written next.
        s.park = !s.parked || s.hurry;
        s.dead.is_some() || !s.park
    }

    /// By what is in this block the medium is known again. It was just read.
    pub(crate) fn mark(&self, at: u64) {
        let s = &mut *self.state.borrow_mut();
        if let Some(block) = s.runs.iter().find_map(|r| r.get(at)).copied() {
            s.marks.put(at, 1, Rc::from(&block[..]), 0);
        }
    }

    /// The device doesn't answer any more, or isn't there: whoever uses this waits until then, if they don't wait already.
    pub(crate) fn leave(&self, until: u64) {
        let s = &mut *self.state.borrow_mut();
        if s.dead.is_some() || s.away.is_some() {
            return;
        }
        (s.reading, s.busy, s.parked, s.away) = (None, None, false, Some(until));
        // One that vanishes whenever it is to write something is as bad as one that says no.
        if s.cached > 0 { s.again() } else { s.doubt() }
    }

    /// What has to be there if it is the same medium and nobody else has written to it. Empty: nothing is known.
    pub(crate) fn proof(&self) -> Extents {
        let s = self.state.borrow();
        let mut all = s.marks.clone();
        s.stored.iter().for_each(|new| all.cover(new.clone()));
        // Of these nobody knows whether they are there.
        if let Some(round) = s.rounds.front() {
            all.remove(&round.blocks);
            all.remove(&round.cached);
        }
        all
    }

    /// It is there again, and the same.
    pub(crate) fn come_back(&self) {
        let s = &mut *self.state.borrow_mut();
        (s.away, s.ahead) = (None, None);
        s.runs.clear();
    }

    pub(crate) fn is_overdue(&self, now: u64) -> bool {
        self.state.borrow().away.is_some_and(|until| now > until)
    }

    /// Blocks that would be lost if it didn't come back.
    pub(crate) fn unsaved(&self) -> usize {
        let s = self.state.borrow();
        s.waiting + s.cached
    }

    pub fn why_dead(&self) -> Option<Error> {
        self.state.borrow().dead
    }

    pub fn stats(&self) -> Stats {
        self.state.borrow().stats
    }

    /// Nothing of it can be used any more.
    pub(crate) fn die(&self, why: Error) {
        self.state.borrow_mut().die(why);
    }

    /// What to do next. After it comes `has_read`, `has_written` or `has_stored`, before anything else is asked for.
    pub(crate) fn next(&self, now: u64) -> Option<Order> {
        let order = self.choose(now);
        let s = &mut *self.state.borrow_mut();
        if let Some((what, since)) = s.busy.take() {
            s.stats.us[what] += now - since;
            s.stats.each[what] += 1;
        }
        s.busy = order.as_ref().map(|o| (match o { Order::Read { .. } => 0, Order::Write { .. } => 1, Order::Sync | Order::Stop | Order::Start => 2 }, now));
        order
    }

    fn choose(&self, now: u64) -> Option<Order> {
        let s = &mut *self.state.borrow_mut();
        s.now = now;
        if s.dead.is_some() {
            return None;
        }
        // Some do nothing more until they are told to start again.
        if s.parked && (s.wanted.is_some() || s.waiting > 0) {
            return Some(Order::Start);
        }
        if let Some(at) = s.wanted.take() {
            // If it follows what was read before, that is known already; else only a little.
            let count = (self.about.blocks - at).min(SMALL as u64) as u32;
            let count = count.min(s.most);
            if s.ahead.is_none_or(|(from, _)| from != at) {
                return Some(s.read(at, count));
            }
        } else if let Some(order) = s.write(now) {
            return Some(order);
        } else if s.park && !s.parked && s.waiting + s.cached == 0 {
            return Some(Order::Stop);
        }
        let (at, count) = s.ahead.take()?;
        let count = (count as u64).min(self.about.blocks - at).min(s.most as u64) as u32;
        Some(s.read(at, count))
    }

    /// Whether nothing is to be done, not even soon.
    pub(crate) fn is_idle(&self) -> bool {
        let s = self.state.borrow();
        s.wanted.is_none() && s.ahead.is_none() && s.reading.is_none() && s.waiting + s.cached == 0
    }

    pub(crate) fn has_read(&self, at: u64, count: u32, data: Buffer, ok: bool) {
        let s = &mut *self.state.borrow_mut();
        s.reading = None;
        if s.dead.is_some() {
            return;
        }
        s.stats.commands += 1;
        if !ok {
            s.give_back(data);
            s.shrink(count);
            if count > 1 {
                // Whoever wants one of them asks for it again, and then for that one alone.
                s.most = (count / 8).max(1);
            } else {
                (s.bad, s.most) = (Some(at), s.limit);
            }
            return;
        }
        s.stats.read += count as u64 * BLOCK as u64;
        s.grow(self.large);
        // Smaller ones for a while after a fault, then larger again.
        s.most = (s.most * 2).min(s.limit);
        s.clock += 1;
        let (end, used) = (at + count as u64, s.clock);
        let mut i = 0;
        while i < s.runs.len() {
            // The new one is at least as good as those that it covers.
            if s.runs[i].at < end && at < s.runs[i].end() {
                let old = s.runs.swap_remove(i);
                s.give_back(old.data);
            } else {
                i += 1;
            }
        }
        s.runs.push(Run { at, count, data, used, fresh: true });
        // The device goes on at once while somebody reads: see `is_there`.
        if count > SMALL && s.ahead.is_none() && end < self.about.blocks && s.runs.iter().filter(|r| r.fresh).count() < AHEAD && !s.runs.iter().any(|r| r.get(end).is_some()) {
            s.ahead = Some((end, (count * 4).min(self.large)));
        }
        while s.runs.iter().map(|r| r.data.len() * PAGE).sum::<usize>() > KEPT {
            let Some(oldest) = (0..s.runs.len()).min_by_key(|i| s.runs[*i].used) else { break };
            let old = s.runs.swap_remove(oldest);
            s.give_back(old.data);
        }
    }

    pub(crate) fn has_written(&self, data: Buffer, ok: bool) {
        let s = &mut *self.state.borrow_mut();
        if s.dead.is_some() {
            return;
        }
        s.give_back(data);
        s.stats.commands += 1;
        if !ok {
            s.shrink(s.writing);
            s.again();
        } else {
            s.grow(self.large);
        }
    }

    /// Reads again from the device what it is asked for from now on. For whoever wants to know what it has kept; false while something is still
    /// to be written, which would come from here.
    pub fn forget(&self) -> bool {
        let s = &mut *self.state.borrow_mut();
        if s.waiting + s.cached > 0 || s.reading.is_some() {
            return false;
        }
        (s.wanted, s.ahead) = (None, None);
        s.runs.clear();
        true
    }

    /// It was told to stop, and not to start again yet: some say then that they have no medium.
    pub(crate) fn is_parked(&self) -> bool {
        self.state.borrow().parked
    }

    /// By which it is the same medium, whatever it has lost of what was written last.
    pub(crate) fn marks(&self) -> Extents {
        self.state.borrow().marks.clone()
    }

    pub(crate) fn has_started(&self) {
        let s = &mut *self.state.borrow_mut();
        (s.parked, s.park) = (false, false);
    }

    pub(crate) fn has_stopped(&self) {
        // What is written from now on stops it only if somebody asks again: some take a second for it each time.
        let s = &mut *self.state.borrow_mut();
        (s.parked, s.park) = (true, false);
    }

    /// The device was reset, or may have been: what of this round was in its cache may be lost.
    pub(crate) fn doubt(&self) {
        self.state.borrow_mut().doubt();
    }

    pub(crate) fn has_stored(&self, ok: bool) {
        let s = &mut *self.state.borrow_mut();
        if s.dead.is_some() {
            return;
        }
        if !ok {
            return s.again();
        }
        s.stats.syncs += 1;
        let Some(round) = s.rounds.front_mut() else { return };
        round.tries = 0;
        let stored = core::mem::take(&mut round.cached);
        s.cached -= stored.len();
        s.stats.written += (stored.len() * BLOCK) as u64;
        for run in &mut s.runs {
            let (at, end) = (run.at, run.end());
            for (first, bytes) in stored.between(at, end) {
                fill(&mut run.data, (first - at) as usize, bytes);
            }
        }
        s.remember(stored);
    }
}

impl State {
    fn read(&mut self, at: u64, count: u32) -> Order {
        self.reading = Some((at, count));
        self.ahead = None;
        Order::Read { at, count, data: self.buffer(count as usize * BLOCK) }
    }

    fn write(&mut self, now: u64) -> Option<Order> {
        let limit = self.limit;
        loop {
            let round = self.rounds.front_mut()?;
            // What isn't ended may still get more.
            let over = round.ended || self.hurry;
            let quiet = over || now >= round.since + PATIENCE_US;
            // Also while somebody always has more to write: else all of that would be kept here until the end.
            if round.cached.len() >= CACHED {
                return Some(Order::Sync);
            }
            if let Some((at, count)) = round.blocks.run(round.next, limit) {
                if count < limit && !quiet && round.blocks.len() < WAITING / 2 {
                    return None;
                }
                let taken = round.blocks.take(at, count);
                round.next = at + count as u64;
                let n = (count as usize * BLOCK).div_ceil(PAGE);
                let mut data = match self.spare.iter().position(|b| b.len() == n) {
                    Some(i) => self.spare.swap_remove(i),
                    None => pages(count as usize * BLOCK),
                };
                for (first, bytes) in taken.between(at, at + count as u64) {
                    fill(&mut data, (first - at) as usize, bytes);
                }
                // Some may be there already, from before they came anew.
                let before = round.cached.len();
                round.cached.cover(taken);
                self.waiting -= count as usize;
                self.cached += round.cached.len() - before;
                self.writing = count;
                self.parked = false;
                return Some(Order::Write { at, count, data });
            }
            if !round.cached.is_empty() {
                // A round may take several of these, but the next one begins only after its last.
                return (over || now >= round.since + STORE_US).then_some(Order::Sync);
            }
            // Nothing is left of it. If it isn't ended, whoever writes next begins a new one.
            self.rounds.pop_front();
            self.hurry &= !self.rounds.is_empty();
        }
    }

    /// What the device had in its cache may be lost: all of it again.
    fn again(&mut self) {
        let Some(round) = self.rounds.front_mut() else { return };
        round.tries += 1;
        let tries = round.tries;
        self.doubt();
        if tries >= TRIES {
            self.die(Error::Write);
        }
    }

    fn doubt(&mut self) {
        let Some(round) = self.rounds.front_mut() else { return };
        let before = round.blocks.len();
        // Some may have been written anew meanwhile.
        let mut all = core::mem::take(&mut round.cached);
        all.cover(core::mem::take(&mut round.blocks));
        round.blocks = all;
        round.next = 0;
        self.waiting += round.blocks.len() - before;
        self.cached = 0;
    }
}
