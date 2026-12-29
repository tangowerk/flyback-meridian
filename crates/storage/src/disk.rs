//! What is remembered of a medium: blocks that were read, more of them than somebody asked for, and blocks that are still to be written.
//!
//! Writing goes in rounds: `barrier` ends one. The blocks of a round go to the device in any order and put together, then the device is told to
//! empty its cache, and only then the next round begins. So the medium never has something of a round without all of those before it, whatever the
//! device does with its cache, and nobody has to wait for that.

use crate::port::{BLOCK, Buffer, MOST, PAGE, pages};
use crate::Error;
use alloc::{boxed::Box, collections::{BTreeMap, VecDeque}, string::String, vec::Vec};
use core::cell::RefCell;

type Block = [u8; BLOCK];

/// Blocks of the largest and the smallest command for reading.
const LARGE: u32 = (MOST / BLOCK) as u32;
const SMALL: u32 = (PAGE / BLOCK) as u32;
/// What every device can do.
const SAFE: u32 = 128;
/// Bytes of blocks that were read. The oldest make room.
const KEPT: usize = 1 << 20;
/// Whoever writes more than this waits until some is written.
const WAITING: usize = 2048;
/// A round that nobody ended goes when nothing was added for so long.
const PATIENCE_US: u64 = 3000;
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

fn block_of(data: &mut Buffer, i: usize) -> Option<&mut Block> {
    data.get_mut(i / (PAGE / BLOCK))?.0.as_chunks_mut().0.get_mut(i % (PAGE / BLOCK))
}

#[derive(Default)]
struct Round {
    blocks: BTreeMap<u64, Box<Block>>,
    ended: bool,
    /// When the last block came.
    since: u64,
}

/// The round that is being written.
struct Flying {
    round: Round,
    /// Block from which on the rest is still to go; `None`: all are gone, the cache is next.
    next: Option<u64>,
    tries: u8,
}

/// What the device is to do next.
pub(crate) enum Order {
    Read { at: u64, count: u32, data: Buffer },
    Write { at: u64, count: u32, data: Buffer },
    Sync,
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
    /// A block that can't be read, until somebody has heard of it.
    bad: Option<u64>,
    reading: Option<(u64, u32)>,
    rounds: VecDeque<Round>,
    flying: Option<Flying>,
    waiting: usize,
    dead: Option<Error>,
    /// Somebody was told to wait.
    waits: bool,
    now: u64,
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
}

/// One medium. Shared by the drive it is in and by whoever uses its volumes.
pub struct Disk {
    pub about: About,
    state: RefCell<State>,
}

impl State {
    fn alive(&self) -> Result<(), Error> {
        self.dead.map_or(Ok(()), Err)
    }

    /// The newest of what is still to be written.
    fn unwritten(&self, at: u64) -> Option<&Block> {
        if self.waiting == 0 {
            return None;
        }
        self.rounds.iter().rev().chain(self.flying.as_ref().map(|f| &f.round)).find_map(|r| r.blocks.get(&at)).map(|b| &**b)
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

    fn die(&mut self, why: Error) {
        self.dead.get_or_insert(why);
        self.stats.lost += self.waiting as u32;
        (self.waiting, self.flying, self.wanted, self.ahead) = (0, None, None, None);
        self.rounds.clear();
        self.runs.clear();
        self.spare.clear();
    }
}

impl Disk {
    pub fn new(about: About) -> Self {
        Self { about, state: RefCell::new(State { most: LARGE, limit: LARGE, ..State::default() }) }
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
        run.used = clock;
        // Whoever has read a small piece to its end goes on, and from then on in large ones: one of them is always on its way.
        if run.count > SMALL || at + 1 == run.end() {
            let (end, count) = (run.end(), (run.count * 4).clamp(SMALL, LARGE));
            let is_known = s.reading.is_some_and(|(from, _)| from == end) || s.runs.iter().any(|r| r.get(end).is_some());
            if !is_known && end < self.about.blocks && s.bad.is_none() {
                s.ahead = Some((end, count));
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

    /// Takes a block that is to be written.
    pub fn write(&self, at: u64, block: &Block) -> Result<(), Error> {
        let s = &mut *self.state.borrow_mut();
        s.alive()?;
        if self.about.protected {
            return Err(Error::Protected);
        }
        if at >= self.about.blocks {
            return Err(Error::Write);
        }
        if s.rounds.back().is_none_or(|r| r.ended) {
            s.rounds.push_back(Round::default());
        }
        let now = s.now;
        if let Some(round) = s.rounds.back_mut() {
            round.since = now;
            if round.blocks.insert(at, Box::new(*block)).is_none() {
                s.waiting += 1;
            }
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
        let s = self.state.borrow();
        s.alive().map(|()| s.rounds.is_empty() && s.flying.is_none())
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
        let s = &mut *self.state.borrow_mut();
        s.now = now;
        if s.dead.is_some() {
            return None;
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
        }
        let (at, count) = s.ahead.take()?;
        let count = (count as u64).min(self.about.blocks - at).min(s.most as u64) as u32;
        Some(s.read(at, count))
    }

    /// Whether nothing is to be done, not even soon.
    pub(crate) fn is_idle(&self) -> bool {
        let s = self.state.borrow();
        s.wanted.is_none() && s.ahead.is_none() && s.rounds.is_empty() && s.flying.is_none()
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
            if count > SAFE {
                s.limit = SAFE;
            }
            if count > 1 {
                // Whoever wants one of them asks for it again, and then for that one alone.
                s.most = (count / 8).max(1);
            } else {
                (s.bad, s.most) = (Some(at), s.limit);
            }
            return;
        }
        s.stats.read += count as u64 * BLOCK as u64;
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
        s.runs.push(Run { at, count, data, used });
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
            s.again();
        }
    }

    /// The device was reset, or may have been: what of this round was in its cache may be lost.
    pub(crate) fn doubt(&self) {
        if let Some(flying) = &mut self.state.borrow_mut().flying {
            flying.next = flying.round.blocks.keys().next().copied();
        }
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
        let Some(Flying { round, .. }) = s.flying.take() else { return };
        s.waiting -= round.blocks.len();
        s.stats.written += (round.blocks.len() * BLOCK) as u64;
        for (at, block) in &round.blocks {
            if let Some(run) = s.runs.iter_mut().find(|r| r.get(*at).is_some())
                && let Some(old) = block_of(&mut run.data, (*at - run.at) as usize)
            {
                *old = **block;
            }
        }
    }
}

impl State {
    fn read(&mut self, at: u64, count: u32) -> Order {
        self.reading = Some((at, count));
        self.ahead = None;
        Order::Read { at, count, data: self.buffer(count as usize * BLOCK) }
    }

    fn write(&mut self, now: u64) -> Option<Order> {
        if self.flying.is_none() {
            let first = self.rounds.front()?;
            // Alone and not ended: more of it may still come.
            if !first.ended && self.rounds.len() == 1 && first.blocks.len() < WAITING / 2 && now < first.since + PATIENCE_US {
                return None;
            }
            let round = self.rounds.pop_front()?;
            let next = round.blocks.keys().next().copied();
            self.flying = Some(Flying { round, next, tries: 0 });
        }
        let flying = self.flying.as_mut()?;
        let Some(at) = flying.next else { return Some(Order::Sync) };
        let most = self.limit as usize;
        let run = || flying.round.blocks.range(at..).zip(at..).take_while(|((a, _), b)| *a == b).take(most).map(|((_, block), _)| block);
        let count = run().count();
        let n = (count * BLOCK).div_ceil(PAGE);
        let mut data = match self.spare.iter().position(|b| b.len() == n) {
            Some(i) => self.spare.swap_remove(i),
            None => pages(count * BLOCK),
        };
        for (i, block) in run().enumerate() {
            if let Some(to) = block_of(&mut data, i) {
                *to = **block;
            }
        }
        flying.next = flying.round.blocks.range(at + count as u64..).next().map(|(at, _)| *at);
        Some(Order::Write { at, count: count as u32, data })
    }

    /// What the device had of this round may be lost: all of it again.
    fn again(&mut self) {
        let Some(flying) = &mut self.flying else { return };
        flying.tries += 1;
        self.limit = SAFE;
        flying.next = flying.round.blocks.keys().next().copied();
        if flying.tries >= TRIES {
            self.die(Error::Write);
        }
    }
}
