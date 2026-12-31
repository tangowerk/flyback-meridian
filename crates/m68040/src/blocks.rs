//! Decoded instructions, in blocks: from one place on to the next jump, the next [`BORDER`] or [`MOST`] of them. Kept until the memory
//! they came from is written: a real 68040 would go on with what is in its cache, and programs that count on that would fail on others.
//!
//! What runs and what is written are two things here ([`Blocks`], [`Code`]): an instruction can't change the list it is in. It only notes
//! what it has written, and [`Cpu::see_writes`] does the rest before the next one.

use alloc::{vec, vec::Vec};

use crate::decode::{self, Decoded, Ends};
use crate::memory::Space;
use crate::native::Native;
use crate::{Bus, Cpu, Done, Map, PC};

pub(crate) type Run<B> = fn(&mut Cpu<B>, &Op<B>) -> Done;

/// Where an operand is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ea {
    /// What is added to the register; by how much the register changes ([`crate::ops::POST`], [`crate::ops::PRE`]); a value.
    pub disp: u32,
    /// What is added last, after an address was read from memory.
    pub outer: u32,
    /// Places in [`Cpu::r`].
    pub reg: u8,
    pub index: u8,
    /// One of those in ops.rs.
    pub kind: u8,
    /// Bits 0 and 1: the index times 1, 2, 4 or 8. Then [`decode::LONG`] and the like.
    pub how: u8,
}

/// An instruction, ready to run: what to do with what.
pub(crate) struct Op<B: Bus> {
    pub run: Run<B>,
    /// Where it takes from, and where it puts to.
    pub a: Ea,
    pub b: Ea,
    /// Its first word, and the second one if it has one that isn't for an address.
    pub code: u16,
    pub ext: u16,
    /// Where it is and where the next one is, counted from the block's beginning.
    pub at: u16,
    pub next: u16,
}

impl<B: Bus> Clone for Op<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: Bus> Copy for Op<B> {}

const MOST: usize = 40;
/// And no block goes on over such a border: long loops that are entered anywhere have the same blocks soon after.
const BORDER: u32 = 128;
const OPS: usize = 1 << 16;
const BLOCKS: usize = 1 << 14;
const HASH: usize = 1 << 14;
const PLACES: usize = 1 << 11;
/// No block has this number, and no page this place.
const NONE: u32 = !0;

#[derive(Clone, Copy)]
pub(crate) struct Block {
    /// Where in `mem`. [`NONE`]: it is gone.
    place: u32,
    /// Only one instruction, whatever comes after it.
    single: bool,
    /// Its last instruction says where it goes on.
    pub jumps: bool,
    /// Somebody has to look around after it.
    pub looks: bool,
    first: u32,
    count: u16,
    /// Bytes.
    pub len: u16,
    /// If its only instruction goes on in the next page: where that is.
    second: u32,
    /// The next ones in the lists of its parts, and in that of its slot.
    neighbours: [u32; 2],
    same: u32,
    /// Where it went to the last times: address and block; and when that was so.
    links: [(u32, u32); 2],
    epoch: u32,
}

impl Block {
    /// The bytes of its first or second page that it comes from.
    fn bytes(&self, page: usize) -> (u32, u32) {
        let len = self.len as u32;
        let here = (0x1000 - (self.place & 0xFFF)).min(len);
        if page == 0 { (self.place, self.place + here) } else { (self.second, self.second + len - here) }
    }
}

/// Where a program went before: so returns find their way without a look at pages.
#[derive(Clone, Copy)]
struct Place {
    pc: u32,
    user: bool,
    epoch: u32,
    block: u32,
}

pub(crate) struct Blocks<B: Bus> {
    /// Translated code has their addresses: with it the list has room for all from the beginning, and never moves.
    pub ops: Vec<Op<B>>,
    pub blocks: Vec<Block>,
    hash: Vec<u32>,
    places: Vec<Place>,
    /// Their code, for a processor that translates.
    pub native: Option<Native>,
}

impl<B: Bus> Default for Blocks<B> {
    /// Takes no room until something is decoded.
    fn default() -> Self {
        Self { ops: Vec::new(), blocks: Vec::new(), hash: Vec::new(), places: Vec::new(), native: None }
    }
}

/// Nothing decoded: that is done again when it is needed.
impl<B: Bus> Clone for Blocks<B> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// What was decoded, as far as whoever writes to memory has to know it.
#[derive(Clone)]
pub(crate) struct Code {
    /// A bit for each word of memory, so many as one part has in each: whether something was decoded from it.
    bits: Vec<u64>,
    /// For each part of memory between two borders the first block that begins in it, twice, and one more if it is where that one goes on
    /// in its second page.
    parts: Vec<u32>,
    /// Blocks in each page.
    pages: Vec<u16>,
    /// Another one whenever addresses mean something else, or all blocks are gone: what was found before has to be looked for again.
    pub epoch: u32,
    /// Code that was written: where, and how many bytes.
    written: Vec<(u32, u32)>,
}

impl Code {
    pub fn new(bytes: usize) -> Self {
        let parts = bytes.div_ceil(BORDER as usize);
        Self { bits: vec![0; parts], parts: vec![NONE; parts], pages: vec![0; bytes.div_ceil(0x1000)], epoch: 1, written: Vec::new() }
    }

    /// Where the bits are: they never move.
    pub fn place(&self) -> usize {
        self.bits.as_ptr() as usize
    }

    pub fn new_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub fn page_has_code(&self, page: u32) -> bool {
        self.pages.get(page as usize).is_some_and(|p| *p != 0)
    }

    /// Whether something was decoded from one of these bytes, 16 at most.
    #[inline(always)]
    pub fn is_code(&self, at: u32, bytes: u32) -> bool {
        let word = |i: u32| self.bits.get(i as usize).copied().unwrap_or(0);
        let (first, last) = (at >> 1 & 63, (at + bytes - 1) >> 1);
        let bits = word(at >> 7) >> first;
        let count = last - (at >> 1) + 1;
        bits & ((1 << count) - 1) != 0 || last >> 6 != at >> 7 && word(last >> 6) & ((2 << (last & 63)) - 1) != 0
    }

    pub fn note(&mut self, at: u32, bytes: u32) {
        self.written.push((at, bytes));
    }

    fn mark(&mut self, from: u32, to: u32, on: bool) {
        let (mut at, end) = (from >> 1, to.div_ceil(2));
        while at < end {
            let stop = end.min((at | 63) + 1);
            if let Some(word) = self.bits.get_mut((at >> 6) as usize) {
                let bits = !0 >> (64 - (stop - at)) << (at & 63);
                *word = if on { *word | bits } else { *word & !bits };
            }
            at = stop;
        }
    }

    /// The parts where blocks may begin that have something of these bytes, all in one page: the last instruction may go over a border.
    fn parts(from: u32, to: u32) -> core::ops::RangeInclusive<usize> {
        let before = from.saturating_sub(decode::LONGEST as u32 * 2).max(from & !0xFFF);
        (before / BORDER) as usize..=((to - 1) / BORDER) as usize
    }
}

impl<B: Bus> Blocks<B> {
    pub fn with(native: Native) -> Self {
        Self { native: Some(native), ..Self::default() }
    }

    /// See [`Native::age`].
    pub fn age(&self) -> u32 {
        self.native.as_ref().map_or(0, |n| n.age)
    }

    pub fn link_native(&mut self, site: usize, stamp: u64, pc: u32, to: u32) {
        if let Some(native) = &mut self.native {
            native.link(site, stamp, pc, to);
        }
    }

    /// The instructions of a block, where it is in `mem`, and its bytes.
    pub fn to_translate<'a>(blocks: &[Block], ops: &'a [Op<B>], at: u32) -> Option<(&'a [Op<B>], u32, u32)> {
        let b = blocks.get(at as usize).filter(|b| b.place != NONE)?;
        Some((&ops[b.first as usize..][..b.count as usize], b.place, b.len as u32))
    }

    /// The block with the instruction at this address, and which of its instructions that is.
    pub fn whose(&self, op: usize) -> (u32, usize) {
        let op = (op - self.ops.as_ptr() as usize) / size_of::<Op<B>>();
        // They come one after the other.
        let at = self.blocks.partition_point(|b| b.first as usize <= op) - 1;
        (at as u32, op - self.blocks[at].first as usize)
    }

    /// All are gone.
    fn clear(&mut self, code: &mut Code) {
        code.bits.fill(0);
        code.parts.fill(NONE);
        code.pages.fill(0);
        self.ops.clear();
        if let Some(native) = &mut self.native {
            self.ops.reserve_exact(OPS);
            native.clear::<B>();
        }
        self.blocks.clear();
        self.hash.clear();
        self.hash.resize(HASH, NONE);
        self.places.clear();
        self.places.resize(PLACES, Place { pc: 0, user: false, epoch: 0, block: NONE });
        code.new_epoch();
    }

    /// The same, as soon as something is decoded: until then nobody finds one.
    pub fn forget_all(&mut self) {
        self.hash.clear();
        self.places.clear();
    }

    #[inline(always)]
    pub fn enter(&self, at: u32) -> (&Block, &[Op<B>]) {
        let b = &self.blocks[at as usize];
        (b, &self.ops[b.first as usize..][..b.count as usize])
    }

    /// What came after this block at that address the last times, if it is still there.
    #[inline(always)]
    pub fn linked(&self, at: u32, pc: u32, epoch: u32) -> Option<u32> {
        let b = &self.blocks[at as usize];
        let to = if b.links[0].0 == pc {
            b.links[0].1
        } else if b.links[1].0 == pc {
            b.links[1].1
        } else {
            NONE
        };
        (b.epoch == epoch && self.blocks.get(to as usize)?.place != NONE).then_some(to)
    }

    /// After this block the other one follows at that address.
    pub fn link(&mut self, at: u32, pc: u32, to: u32, epoch: u32) {
        let Some(b) = self.blocks.get_mut(at as usize) else { return };
        if b.epoch != epoch {
            (b.epoch, b.links) = (epoch, [(0, NONE); 2]);
        }
        b.links = [(pc, to), b.links[0]];
    }

    fn slot(place: u32, single: bool) -> usize {
        ((place >> 1 ^ place >> 14) as usize ^ single as usize) & (HASH - 1)
    }

    fn place(pc: u32) -> usize {
        (pc >> 1 ^ pc >> 12) as usize & (PLACES - 1)
    }

    fn known(&self, place: u32, single: bool) -> Option<u32> {
        let mut at = *self.hash.get(Self::slot(place, single))?;
        while let Some(b) = self.blocks.get(at as usize) {
            if b.place == place && b.single == single {
                return Some(at);
            }
            at = b.same;
        }
        None
    }

    /// Nobody finds this block any more.
    fn forget(&mut self, at: u32) {
        let Block { place, single, same, .. } = self.blocks[at as usize];
        let slot = Self::slot(place, single);
        if self.hash[slot] == at {
            self.hash[slot] = same;
            return;
        }
        let mut before = self.hash[slot];
        while let Some(b) = self.blocks.get_mut(before as usize) {
            if b.same == at {
                b.same = same;
                return;
            }
            before = b.same;
        }
    }

    /// Whatever was decoded from these bytes, all in one page, is gone.
    #[cold]
    fn kill(&mut self, code: &mut Code, from: u32, to: u32) {
        let (mut low, mut high) = (NONE, 0);
        for part in Code::parts(from, to) {
            let Some(first) = code.parts.get_mut(part) else { return };
            let mut entry = core::mem::replace(first, NONE);
            let mut kept = NONE;
            while entry != NONE {
                let (at, which) = (entry >> 1, (entry & 1) as usize);
                let b = self.blocks[at as usize];
                let next = b.neighbours[which];
                // One that is gone already has lost its place, and is only taken off the list.
                if b.place != NONE {
                    let (begin, end) = b.bytes(which);
                    if begin >= to || end <= from {
                        self.blocks[at as usize].neighbours[which] = kept;
                        kept = entry;
                    } else {
                        for (which, place) in [b.place, b.second].into_iter().enumerate().filter(|(_, p)| *p != NONE) {
                            let (begin, end) = b.bytes(which);
                            code.mark(begin, end, false);
                            code.pages[(place >> 12) as usize] -= 1;
                        }
                        (low, high) = (low.min(begin), high.max(end));
                        self.forget(at);
                        if let Some(native) = &mut self.native {
                            native.forget(at);
                        }
                        self.blocks[at as usize].place = NONE;
                        if b.second != NONE {
                            let (begin, end) = b.bytes(1 - which);
                            self.mark_again(code, begin, end);
                        }
                    }
                }
                entry = next;
            }
            code.parts[part] = kept;
        }
        if low < high {
            self.mark_again(code, low, high);
        }
    }

    /// Blocks may lie over each other: those that are left say again what is theirs there, all in one page.
    fn mark_again(&self, code: &mut Code, low: u32, high: u32) {
        for part in Code::parts(low, high) {
            let mut entry = code.parts.get(part).copied().unwrap_or(NONE);
            while entry != NONE {
                let (b, which) = (&self.blocks[(entry >> 1) as usize], (entry & 1) as usize);
                if b.place != NONE {
                    let (from, to) = b.bytes(which);
                    if from < high && to > low {
                        code.mark(from, to, true);
                    }
                }
                entry = b.neighbours[which];
            }
        }
    }

    /// The instructions are already at the end of `ops`.
    fn add(&mut self, code: &mut Code, block: Block) -> u32 {
        let slot = Self::slot(block.place, block.single);
        let at = self.blocks.len() as u32;
        if let Some(native) = &mut self.native {
            native.add();
        }
        self.blocks.push(Block { same: self.hash[slot], ..block });
        self.hash[slot] = at;
        for (which, place) in [block.place, block.second].into_iter().enumerate().filter(|(_, p)| *p != NONE) {
            let (from, to) = block.bytes(which);
            code.mark(from, to, true);
            code.pages[(place >> 12) as usize] += 1;
            let part = &mut code.parts[(place / BORDER) as usize];
            self.blocks[at as usize].neighbours[which] = *part;
            *part = at << 1 | which as u32;
        }
        at
    }
}

impl<B: Bus> Cpu<B> {
    /// The block at the program counter.
    #[inline(never)]
    pub(crate) fn find(&mut self, blocks: &mut Blocks<B>, single: bool) -> Option<u32> {
        let (pc, user, epoch) = (self.r[PC], self.user != 0, self.code.epoch);
        if pc & 1 != 0 {
            return self.odd(pc, pc);
        }
        if !single
            && let Some(was) = blocks.places.get(Blocks::<B>::place(pc))
            && (was.pc, was.user, was.epoch) == (pc, user, epoch)
            && blocks.blocks[was.block as usize].place != NONE
        {
            return Some(was.block);
        }
        let place = self.code_place(pc, pc)?;
        let at = match blocks.known(place, single) {
            Some(at) => {
                let second = blocks.blocks[at as usize].second;
                if second == NONE || self.code_place((pc | 0xFFF).wrapping_add(1), pc)? == second {
                    at
                } else {
                    // The next page is another one now.
                    blocks.kill(&mut self.code, place, place + 1);
                    self.decode(blocks, place, single)?
                }
            }
            None => self.decode(blocks, place, single)?,
        };
        if !single {
            blocks.places[Blocks::<B>::place(pc)] = Place { pc, user, epoch: self.code.epoch, block: at };
        }
        Some(at)
    }

    /// Where the code at this address is in `mem`. The instruction begins at `pc`.
    fn code_place(&mut self, at: u32, pc: u32) -> Option<u32> {
        let space = Space { user: self.user != 0, code: true };
        let real = self.translate_or_fail(at, false, space, 4, pc)?;
        match self.bus.map(real >> 12) {
            Map::Ram(to) | Map::Rom(to) if to as usize + 0x1000 <= self.mem.len() => Some(to + (real & 0xFFF)),
            // Nobody runs programs in the memory of a device.
            _ => self.no_answer(at, false, space, 4),
        }
    }

    fn decode(&mut self, blocks: &mut Blocks<B>, place: u32, single: bool) -> Option<u32> {
        if blocks.hash.is_empty() || blocks.ops.len() + MOST > OPS || blocks.blocks.len() == BLOCKS {
            blocks.clear(&mut self.code);
        }
        let first = blocks.ops.len();
        let page_end = (place | 0xFFF) + 1;
        let (mut at, mut second, mut ends) = (0, NONE, Ends::Not);
        loop {
            let here = place + at;
            let mut words = [0; decode::LONGEST];
            let have = ((page_end - here) / 2).min(words.len() as u32) as usize;
            let copy = |mem: &[u8], to: &mut [u16], at: u32| {
                to.iter_mut().zip(mem[at as usize..].as_chunks().0).for_each(|(w, b)| *w = u16::from_be_bytes(*b));
            };
            copy(&self.mem, &mut words[..have], here);
            let mut decoded = decode::decode(&words[..have], at as u16);
            if matches!(decoded, Decoded::More) {
                // It goes on in the next page: a block of its own.
                if at > 0 {
                    break;
                }
                let pc = self.r[PC];
                let next = self.code_place((pc | 0xFFF).wrapping_add(1), pc)?;
                copy(&self.mem, &mut words[have..], next);
                decoded = decode::decode(&words, 0);
                second = next;
            }
            let Decoded::Op(op, end) = decoded else { unreachable!("no instruction is longer than all words") };
            at = op.next as u32;
            blocks.ops.push(op);
            if end != Ends::Not {
                ends = end;
                break;
            }
            if single || blocks.ops.len() - first == MOST || place + at >= page_end || (here ^ (place + at)) & !(BORDER - 1) != 0 {
                break;
            }
        }
        let count = (blocks.ops.len() - first) as u16;
        for page in [place, second].into_iter().filter(|p| *p != NONE) {
            if !self.code.page_has_code(page >> 12) {
                self.forget_writes(page >> 12);
            }
        }
        let block = Block { place, single, jumps: matches!(ends, Ends::Jump | Ends::Both), looks: matches!(ends, Ends::Look | Ends::Both), first: first as u32, count, len: at as u16, second, neighbours: [NONE; 2], same: NONE, links: [(0, NONE); 2], epoch: 0 };
        Some(blocks.add(&mut self.code, block))
    }

    /// Code was written: whatever was made of it is gone.
    #[inline(always)]
    pub(crate) fn see_writes(&mut self, blocks: &mut Blocks<B>) {
        if !self.code.written.is_empty() {
            self.kill_written(blocks);
        }
    }

    #[cold]
    fn kill_written(&mut self, blocks: &mut Blocks<B>) {
        if blocks.hash.is_empty() {
            // Those of a copy are still to be made, and what is marked as code belongs to the other one: `decode` begins with clearing it.
            return self.code.written.clear();
        }
        while let Some((at, bytes)) = self.code.written.pop() {
            let end = at + bytes;
            let mut from = at;
            while from < end {
                let to = end.min((from | 0xFFF) + 1);
                if self.code.page_has_code(from >> 12) {
                    blocks.kill(&mut self.code, from, to);
                }
                from = to;
            }
        }
    }
}

#[test]
fn bits_say_what_is_code() {
    let mut code = Code::new(0x1000);
    code.mark(0x7E, 0x84, true);
    let at = |at, bytes| code.is_code(at, bytes);
    assert_eq!((at(0x7C, 2), at(0x7C, 4), at(0x7D, 1), at(0x7F, 1), at(0x83, 1), at(0x84, 4)), (false, true, false, true, true, false));
    assert_eq!((at(0x70, 16), at(0x70, 14), at(0x82, 16), at(0x7A, 8), at(0xFFC, 4)), (true, false, true, true, false));
}
