//! The memory of a tool: where it sees what, and with which rights. It gets a unit when it first touches it, so what it only reserves costs nothing.

use crate::{Host, errno};
use alloc::{vec, vec::Vec};
use core::ops::Range;

pub const UNIT: usize = 64 << 10;
/// What it sees begins here: behind all memory and devices that there are, as with apps.
pub const BASE: usize = 0x2_0000_0000;
/// Units that it can see: 512 MB.
pub const PLACES: usize = 8192;
const END: usize = PLACES * UNIT;

/// A program that doesn't mind where it is begins here. Below it is nothing, so that a wrong number doesn't hit something.
pub const PROGRAM: usize = 64;
/// It ends before this, and then comes what `brk` gives.
pub const PROGRAM_END: usize = 1024;
const HEAP_END: usize = 2560;
/// What `mmap` gives.
const MAPS: Range<usize> = HEAP_END..PLACES - STACK - 2;
/// Of its stack, with a place on each side that isn't there.
const STACK: usize = 128;
pub const STACK_TOP: u64 = (BASE + END - UNIT) as u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    pub read: bool,
    pub write: bool,
    pub run: bool,
}

impl Rights {
    pub const DATA: Rights = Rights { read: true, write: true, run: false };

    pub fn with(self, other: Rights) -> Rights {
        Rights { read: self.read || other.read, write: self.write || other.write, run: self.run || other.run }
    }

    fn allows(self, write: bool, run: bool) -> bool {
        if run { self.run } else if write { self.write } else { self.read }
    }
}

#[derive(Clone, Copy, Default)]
struct Page {
    /// It belongs to the tool, though there may be no unit yet.
    mine: bool,
    rights: Rights,
    unit: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    Nothing,
    Full,
}

pub struct Space {
    pages: Vec<Page>,
    used: usize,
    /// Where the memory of `brk` begins and ends, from `BASE` on, in bytes.
    heap: Range<usize>,
    /// Addresses in the file are so much smaller.
    pub shift: u64,
}

/// Where that is, from `BASE` on, if all of it can be seen.
fn inside(at: u64, len: usize) -> Option<usize> {
    let from = usize::try_from(at).ok()?.checked_sub(BASE)?;
    (from.checked_add(len)? <= END).then_some(from)
}

impl Space {
    pub fn new() -> Self {
        Self { pages: vec![Page::default(); PLACES], used: 0, heap: 0..0, shift: 0 }
    }

    pub fn used(&self) -> usize {
        self.used
    }

    /// Takes these places for the program, with rights that may come together.
    pub fn reserve(&mut self, places: Range<usize>, rights: Rights) {
        for page in &mut self.pages[places] {
            *page = Page { mine: true, rights: page.rights.with(rights), unit: page.unit };
        }
    }

    /// Without looking at rights, and not to be seen by the tool until `show`.
    pub fn fill(&mut self, host: &mut dyn Host, mut from: usize, mut bytes: &[u8]) -> Result<(), Wrong> {
        while !bytes.is_empty() {
            let (place, at) = (from / UNIT, from % UNIT);
            let page = self.pages.get_mut(place).ok_or(Wrong::Nothing)?;
            let unit = match page.unit {
                Some(unit) => unit,
                None => {
                    self.used += 1;
                    *page.unit.insert(host.take().ok_or(Wrong::Full)?)
                }
            };
            let (now, rest) = bytes.split_at(bytes.len().min(UNIT - at));
            host.bytes(unit)[at..at + now.len()].copy_from_slice(now);
            (from, bytes) = (from + now.len(), rest);
        }
        Ok(())
    }

    /// All that was filled.
    pub fn show(&mut self, host: &mut dyn Host) -> Result<(), Wrong> {
        for (place, page) in self.pages.iter().enumerate() {
            if let Some(unit) = page.unit
                && !host.map(place, unit, page.rights)
            {
                return Err(Wrong::Full);
            }
        }
        Ok(())
    }

    pub fn begin_heap(&mut self, place: usize) {
        self.heap = place * UNIT..place * UNIT;
    }

    pub fn begin_stack(&mut self) {
        let top = PLACES - 1;
        self.reserve(top - STACK..top, Rights::DATA);
    }

    /// The tool has touched this address.
    pub fn touch(&mut self, host: &mut dyn Host, at: u64, write: bool, run: bool) -> Result<(), Wrong> {
        self.unit(host, inside(at, 1).ok_or(Wrong::Nothing)? / UNIT, write, run).map(|_| ())
    }

    fn unit(&mut self, host: &mut dyn Host, place: usize, write: bool, run: bool) -> Result<u16, Wrong> {
        let page = self.pages.get_mut(place).filter(|p| p.mine && p.rights.allows(write, run)).ok_or(Wrong::Nothing)?;
        if let Some(unit) = page.unit {
            return Ok(unit);
        }
        let unit = host.take().ok_or(Wrong::Full)?;
        if !host.map(place, unit, page.rights) {
            host.give(unit);
            return Err(Wrong::Full);
        }
        page.unit = Some(unit);
        self.used += 1;
        Ok(unit)
    }

    /// The first bytes at this address, as many as lie in one unit, and `most` at most. An error is a number for the tool.
    pub fn piece<'h>(&mut self, host: &'h mut dyn Host, at: u64, most: usize, write: bool) -> Result<&'h mut [u8], i32> {
        let from = inside(at, 1).ok_or(errno::FAULT)?;
        let unit = self.unit(host, from / UNIT, write, false).map_err(|why| if why == Wrong::Full { errno::NOMEM } else { errno::FAULT })?;
        let from = from % UNIT;
        Ok(&mut host.bytes(unit)[from..from + most.min(UNIT - from)])
    }

    pub fn read(&mut self, host: &mut dyn Host, mut at: u64, mut out: &mut [u8]) -> Result<(), i32> {
        while !out.is_empty() {
            let piece = self.piece(host, at, out.len(), false)?;
            let n = piece.len();
            out[..n].copy_from_slice(piece);
            out = &mut out[n..];
            at = at.wrapping_add(n as u64);
        }
        Ok(())
    }

    pub fn write(&mut self, host: &mut dyn Host, mut at: u64, mut bytes: &[u8]) -> Result<(), i32> {
        while !bytes.is_empty() {
            let piece = self.piece(host, at, bytes.len(), true)?;
            let (now, rest) = bytes.split_at(piece.len());
            piece.copy_from_slice(now);
            at = at.wrapping_add(now.len() as u64);
            bytes = rest;
        }
        Ok(())
    }

    /// Up to a zero, `most` bytes at most.
    pub fn text(&mut self, host: &mut dyn Host, mut at: u64, most: usize) -> Result<Vec<u8>, i32> {
        let mut text = Vec::new();
        loop {
            let piece = self.piece(host, at, most + 1 - text.len(), false)?;
            let end = piece.iter().position(|b| *b == 0);
            text.extend_from_slice(&piece[..end.unwrap_or(piece.len())]);
            at = at.wrapping_add(piece.len() as u64);
            match end {
                Some(_) => return Ok(text),
                None if text.len() > most => return Err(errno::NAMETOOLONG),
                None => (),
            }
        }
    }

    pub fn number(&mut self, host: &mut dyn Host, at: u64) -> Result<u64, i32> {
        let mut bytes = [0; 8];
        self.read(host, at, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn drop_places(&mut self, host: &mut dyn Host, places: Range<usize>) {
        for place in places {
            let page = core::mem::take(&mut self.pages[place]);
            if let Some(unit) = page.unit {
                self.used -= 1;
                host.unmap(place);
                host.give(unit);
            }
        }
    }

    /// Where its heap ends from now on; if that can't be, where it does now.
    pub fn brk(&mut self, host: &mut dyn Host, to: u64) -> u64 {
        if let Some(to) = inside(to, 0).filter(|to| (self.heap.start..=HEAP_END * UNIT).contains(to)) {
            let (before, now) = (self.heap.end.div_ceil(UNIT), to.div_ceil(UNIT));
            if now > before {
                // Something else lies there: its rights and these together would be too many.
                if self.pages[before..now].iter().any(|p| p.mine) || !self.has_room(host, now - before) {
                    return (BASE + self.heap.end) as u64;
                }
                self.reserve(before..now, Rights::DATA);
            } else {
                self.drop_places(host, now..before);
            }
            self.heap.end = to;
        }
        (BASE + self.heap.end) as u64
    }

    /// Whether so many places more could all be used, beside those that it may use already but hasn't yet. Without this question a program would hear of it
    /// only when it is too late for it.
    fn has_room(&self, host: &dyn Host, places: usize) -> bool {
        places <= self.room(host)
    }

    /// Units that it could still order.
    pub fn room(&self, host: &dyn Host) -> usize {
        let promised = self.pages[..MAPS.end].iter().filter(|p| p.mine && p.unit.is_none() && p.rights.write).count();
        host.room().saturating_sub(promised)
    }

    /// Whole places of the memory that a tool may order as it likes.
    fn places(&self, at: u64, len: u64) -> Result<Range<usize>, i32> {
        let len = usize::try_from(len).ok().filter(|len| *len > 0 && *len <= END).ok_or(errno::INVAL)?;
        let from = inside(at, len).filter(|from| from.is_multiple_of(UNIT)).ok_or(errno::INVAL)? / UNIT;
        Ok(from..from + len.div_ceil(UNIT))
    }

    /// New memory, full of zeros. `at`: exactly there, whatever was there before.
    pub fn add(&mut self, host: &mut dyn Host, at: Option<u64>, len: u64, rights: Rights) -> Result<u64, i32> {
        let places = match at {
            Some(at) => {
                let places = self.places(at, len)?;
                self.drop_places(host, places.clone());
                places
            }
            None => {
                let n = usize::try_from(len).ok().filter(|len| *len > 0).ok_or(errno::INVAL)?.div_ceil(UNIT);
                let mut from = MAPS.start;
                loop {
                    let Some(pages) = self.pages[..MAPS.end].get(from..from.saturating_add(n)) else { return Err(errno::NOMEM) };
                    match pages.iter().rposition(|p| p.mine) {
                        Some(last) => from += last + 1,
                        None => break from..from + n,
                    }
                }
            }
        };
        if rights.write && !self.has_room(host, places.len()) {
            return Err(errno::NOMEM);
        }
        let at = (BASE + places.start * UNIT) as u64;
        self.reserve(places, rights);
        Ok(at)
    }

    pub fn remove(&mut self, host: &mut dyn Host, at: u64, len: u64) -> Result<(), i32> {
        let places = self.places(at, len)?;
        self.drop_places(host, places);
        Ok(())
    }

    /// Other rights for what is there.
    pub fn change(&mut self, host: &mut dyn Host, at: u64, len: u64, rights: Rights) -> Result<(), i32> {
        if len == 0 {
            return Ok(());
        }
        let places = self.places(at, len)?;
        if self.pages[places.clone()].iter().any(|p| !p.mine) {
            return Err(errno::NOMEM);
        }
        let new = self.pages[places.clone()].iter().filter(|p| p.unit.is_none() && !p.rights.write).count();
        if rights.write && !self.has_room(host, new) {
            return Err(errno::NOMEM);
        }
        for place in places {
            let page = &mut self.pages[place];
            page.rights = rights;
            if let Some(unit) = page.unit
                && !host.map(place, unit, rights)
            {
                return Err(errno::NOMEM);
            }
        }
        Ok(())
    }

    /// As `mremap` has it: larger or smaller, at another place if it has to be and may. Its bytes move by changing the map.
    pub fn resize(&mut self, host: &mut dyn Host, at: u64, old: u64, new: u64, may_move: bool) -> Result<u64, i32> {
        let before = self.places(at, old)?;
        let n = usize::try_from(new).ok().filter(|new| *new > 0 && *new <= END).ok_or(errno::INVAL)?.div_ceil(UNIT);
        if self.pages[before.clone()].iter().any(|p| !p.mine) {
            return Err(errno::FAULT);
        }
        if n <= before.len() {
            self.drop_places(host, before.start + n..before.end);
            return Ok(at);
        }
        let rights = self.pages[before.start].rights;
        let behind = before.end..before.start + n;
        if !self.has_room(host, n - before.len()) {
            return Err(errno::NOMEM);
        }
        if behind.end <= MAPS.end && self.pages[behind.clone()].iter().all(|p| !p.mine) {
            self.reserve(behind, rights);
            return Ok(at);
        }
        if !may_move {
            return Err(errno::NOMEM);
        }
        let to = self.add(host, None, new, rights)?;
        let first = inside(to, 0).ok_or(errno::NOMEM)? / UNIT;
        for (i, place) in before.enumerate() {
            let page = core::mem::take(&mut self.pages[place]);
            if let Some(unit) = page.unit {
                host.unmap(place);
                if !host.map(first + i, unit, page.rights) {
                    host.give(unit);
                    self.used -= 1;
                    return Err(errno::NOMEM);
                }
            }
            self.pages[first + i] = page;
        }
        Ok(to)
    }
}
