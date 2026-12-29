//! Decoded instructions, in blocks: from one place on to the next jump, the end of the page or [`MOST`] of them. Kept until the memory
//! they came from is written.

use alloc::{vec, vec::Vec};
use core::cell::Cell;
use core::ops::Deref;

use crate::decode::{self, Decoded};
use crate::segments::CS;
use crate::{Bus, Cpu, Done, Map, ops};

pub(crate) type Run<B> = fn(&mut Cpu<B>, Step<B>) -> Done;

/// An instruction, ready to run: what to do with what.
pub(crate) struct Op<B: Bus> {
    /// Changed only when its code was overwritten.
    pub run: Cell<Run<B>>,
    pub disp: u32,
    pub imm: u32,
    /// Where the next one is, counted from the block's beginning.
    pub next: u16,
    pub len: u8,
    pub base: u8,
    pub index: u8,
    pub scale: u8,
    /// 16 for addresses of 16 bits, else 0.
    pub short: u8,
    pub reg: u8,
    pub rm: u8,
    pub seg: u8,
    pub x: u8,
}

/// The place of an instruction in the list of all.
pub(crate) struct Step<B: Bus>(*const Op<B>);

impl<B: Bus> Clone for Step<B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: Bus> Copy for Step<B> {}

impl<B: Bus> Deref for Step<B> {
    type Target = Op<B>;

    #[inline(always)]
    #[expect(unsafe_code, reason = "the only way through the list without looking up each one")]
    fn deref(&self) -> &Op<B> {
        // SAFETY: made from a block's first instruction, and `next` is only called by instructions that aren't the last of their block. The list
        // never moves (its room is taken at the start and never exceeded), and `find`, which alone empties it, isn't called while a block runs.
        unsafe { &*self.0 }
    }
}

impl<B: Bus> Step<B> {
    #[inline(always)]
    fn go(self, cpu: &mut Cpu<B>) -> Done {
        (self.run.get())(cpu, self)
    }

    /// The next instruction of the block. Every block ends with one that doesn't call this.
    #[inline(always)]
    pub fn next(self, cpu: &mut Cpu<B>) -> Done {
        Step(self.0.wrapping_add(1)).go(cpu)
    }
}

const MOST: usize = 40;
const OPS: usize = 1 << 16;
const BLOCKS: usize = 1 << 14;
const HASH: usize = 1 << 13;
/// No block has this number, and no page this place.
const NONE: u32 = !0;
const DEAD: u32 = !0;

#[derive(Clone, Copy)]
pub(crate) struct Block {
    /// Place in `mem`, twice, and one more for code of 32 bits.
    key: u32,
    /// Only one instruction, whatever comes after it.
    single: bool,
    first: u32,
    ops: u16,
    /// Instructions.
    pub count: u16,
    /// Bytes.
    len: u16,
    /// If its only instruction goes on in the next page: where that is.
    second: u32,
    /// The next ones in the lists of its pages.
    neighbours: [u32; 2],
    /// Where it went to the last times: linear address and block; and when that was so.
    links: [(u32, u32); 2],
    epoch: u32,
}

impl Block {
    /// The bytes of its first or second page that it comes from.
    fn bytes(&self, page: usize) -> (u32, u32) {
        let (at, len) = (self.key >> 1, self.len as u32);
        let here = (0x1000 - (at & 0xFFF)).min(len);
        if page == 0 { (at, at + here) } else { (self.second, self.second + len - here) }
    }
}

pub(crate) struct Blocks<B: Bus> {
    ops: Vec<Op<B>>,
    blocks: Vec<Block>,
    hash: Vec<u32>,
    /// For each page the first block in it, twice, and one more if it is that one's second page.
    pages: Vec<u32>,
    /// A bit for each byte: whether something was decoded from it. Programs of 16 bits have their data right beside their code.
    code: Vec<u64>,
    epoch: u32,
}

/// Nothing decoded: that is done again when it is needed.
impl<B: Bus> Clone for Blocks<B> {
    fn clone(&self) -> Self {
        Self::new(self.pages.len())
    }
}

impl<B: Bus> Blocks<B> {
    pub fn new(pages: usize) -> Self {
        Self { ops: Vec::with_capacity(OPS), blocks: Vec::with_capacity(BLOCKS), hash: vec![NONE; HASH], pages: vec![NONE; pages], code: vec![0; pages << 6], epoch: 0 }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.blocks.clear();
        self.hash.fill(NONE);
        self.pages.fill(NONE);
        self.code.fill(0);
    }

    /// Addresses mean something else now.
    pub fn unlink(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    #[inline(always)]
    pub fn enter(&self, at: u32) -> (Step<B>, u64) {
        let b = &self.blocks[at as usize];
        (Step(&raw const self.ops[b.first as usize..][0]), b.count as u64)
    }

    #[inline(always)]
    pub fn linked(&self, at: u32, linear: u32) -> Option<u32> {
        let b = &self.blocks[at as usize];
        let to = if b.links[0].0 == linear { b.links[0].1 } else if b.links[1].0 == linear { b.links[1].1 } else { NONE };
        (b.epoch == self.epoch && self.blocks.get(to as usize)?.key != DEAD).then_some(to)
    }

    /// Whichever block this is: at that address the other one follows.
    pub fn link(&mut self, at: u32, linear: u32, to: u32) {
        let epoch = self.epoch;
        let Some(b) = self.blocks.get_mut(at as usize) else { return };
        if b.epoch != epoch {
            (b.epoch, b.links) = (epoch, [(0, NONE); 2]);
        }
        b.links = [(linear, to), b.links[0]];
    }

    pub fn page_has_code(&self, page: u32) -> bool {
        self.pages.get(page as usize).is_some_and(|p| *p != NONE)
    }

    /// Whether something was decoded from one of these bytes, 8 at most.
    #[inline(always)]
    pub fn is_code(&self, at: u32, bytes: u32) -> bool {
        let word = |i: u32| self.code.get(i as usize).copied().unwrap_or(0);
        let both = word(at >> 6) as u128 | (word((at >> 6) + 1) as u128) << 64;
        (both >> (at & 63)) as u64 & ((1 << bytes) - 1) != 0
    }

    fn mark(&mut self, from: u32, to: u32, on: bool) {
        for at in from..to {
            if let Some(word) = self.code.get_mut((at >> 6) as usize) {
                *word = *word & !(1 << (at & 63)) | (on as u64) << (at & 63);
            }
        }
    }

    /// Somebody writes there: whatever was decoded from it is no longer true.
    pub fn written(&mut self, at: u32, bytes: u32) {
        let end = at + bytes;
        let mut from = at;
        while from < end {
            let to = end.min((from | 0xFFF) + 1);
            if self.page_has_code(from >> 12) && (from..to).step_by(4).any(|a| self.is_code(a, (to - a).min(4))) {
                self.kill(from, to);
            }
            from = to;
        }
    }

    /// Only what was made of these bytes, all in one page: whether the block that runs is among them must not depend on others in the page.
    #[cold]
    fn kill(&mut self, from: u32, to: u32) {
        let page = (from >> 12) as usize;
        let mut entry = core::mem::replace(&mut self.pages[page], NONE);
        let first = entry;
        let mut kept = NONE;
        while entry != NONE {
            let (at, which) = ((entry >> 1) as usize, (entry & 1) as usize);
            let b = self.blocks[at];
            let (begin, end) = b.bytes(which);
            if b.key != DEAD && (begin >= to || end <= from) {
                match kept {
                    NONE => self.pages[page] = entry,
                    before => self.blocks[(before >> 1) as usize].neighbours[(before & 1) as usize] = entry,
                }
                kept = entry;
            } else if b.key != DEAD {
                // If it is the one that runs, it ends after the instruction that wrote.
                for op in &self.ops[b.first as usize..][..b.ops as usize] {
                    op.run.set(ops::stale);
                }
                self.mark(begin, end, false);
                if b.second != NONE {
                    let (begin, end) = b.bytes(1 - which);
                    self.mark(begin, end, false);
                }
                self.blocks[at].key = DEAD;
            }
            entry = b.neighbours[which];
        }
        if kept != NONE {
            self.blocks[(kept >> 1) as usize].neighbours[(kept & 1) as usize] = NONE;
        }
        // Blocks may lie over each other: those that are left say again what is theirs.
        if first != NONE {
            self.mark_page(page);
        }
    }

    fn mark_page(&mut self, page: usize) {
        let mut entry = self.pages[page];
        while entry != NONE {
            let b = self.blocks[(entry >> 1) as usize];
            if b.key != DEAD {
                let (from, to) = b.bytes((entry & 1) as usize);
                self.mark(from, to, true);
            }
            entry = b.neighbours[(entry & 1) as usize];
        }
    }

    fn known(&mut self, key: u32, single: bool) -> Option<u32> {
        let slot = Self::slot(key, single);
        let at = self.hash[slot];
        let fits = |b: &Block| b.key == key && b.single == single;
        if self.blocks.get(at as usize).is_some_and(fits) {
            return Some(at);
        }
        let mut entry = *self.pages.get((key >> 13) as usize)?;
        while entry != NONE {
            let b = &self.blocks[(entry >> 1) as usize];
            if fits(b) {
                self.hash[slot] = entry >> 1;
                return Some(entry >> 1);
            }
            entry = b.neighbours[(entry & 1) as usize];
        }
        None
    }

    fn slot(key: u32, single: bool) -> usize {
        ((key ^ key >> 13) as usize ^ single as usize) & (HASH - 1)
    }

    /// The instructions are already at the end of `ops`.
    fn add(&mut self, block: Block) -> u32 {
        let at = self.blocks.len() as u32;
        self.hash[Self::slot(block.key, block.single)] = at;
        self.blocks.push(block);
        for (which, place) in [block.key >> 1, block.second].into_iter().enumerate() {
            if place != NONE {
                let (from, to) = block.bytes(which);
                self.mark(from, to, true);
                let page = &mut self.pages[(place >> 12) as usize];
                self.blocks[at as usize].neighbours[which] = *page;
                *page = at << 1 | which as u32;
            }
        }
        at
    }
}

impl<B: Bus> Cpu<B> {
    /// The block at CS:EIP.
    #[inline(never)]
    pub(crate) fn find(&mut self, single: bool) -> Option<u32> {
        self.back = 0;
        let cs = self.seg[CS];
        if self.eip > cs.limit {
            return self.gp(0);
        }
        let linear = cs.base.wrapping_add(self.eip);
        let place = self.code_place(linear)?;
        let key = place << 1 | cs.big() as u32;
        if let Some(at) = self.blocks.known(key, single) {
            let second = self.blocks.blocks[at as usize].second;
            if second == NONE || self.code_place((linear | 0xFFF).wrapping_add(1))? == second {
                return Some(at);
            }
            // The next page is another one now.
            self.blocks.kill(place, place + 1);
        }
        self.decode(key, linear, single)
    }

    /// Where the code at this address is in `mem`.
    fn code_place(&mut self, linear: u32) -> Option<u32> {
        let at = self.translate(linear, false, self.user != 0)?;
        match self.bus.map(at >> 12) {
            Map::Ram(to) | Map::Rom(to) if to as usize + 0x1000 <= self.mem.len() => Some(to + (at & 0xFFF)),
            // Nobody runs programs in the memory of a device.
            _ => self.undefined(),
        }
    }

    fn decode(&mut self, key: u32, linear: u32, single: bool) -> Option<u32> {
        if self.blocks.ops.len() + MOST + 1 > OPS || self.blocks.blocks.len() == BLOCKS {
            self.blocks.clear();
        }
        let (place, big) = (key >> 1, key & 1 != 0);
        let first = self.blocks.ops.len();
        let page_end = (place | 0xFFF) + 1;
        let (mut at, mut count, mut second) = (0, 0, NONE);
        loop {
            let here = place + at;
            let mut bytes = [0; decode::LONGEST];
            let have = (page_end - here).min(bytes.len() as u32) as usize;
            bytes[..have].copy_from_slice(&self.mem[here as usize..][..have]);
            let mut decoded = decode::decode(&bytes[..have], big, at as u16);
            if matches!(decoded, Decoded::More) {
                // It goes on in the next page: a block of its own.
                if count > 0 {
                    break;
                }
                second = self.code_place((linear | 0xFFF).wrapping_add(1))?;
                bytes[have..].copy_from_slice(&self.mem[second as usize..][..decode::LONGEST - have]);
                decoded = decode::decode(&bytes, big, 0);
            }
            let Decoded::Op(op, ends) = decoded else {
                // Longer than any may be.
                return self.gp(0);
            };
            // Over the end of the segment, or around it.
            if self.eip as u64 + op.next as u64 - 1 > self.seg[CS].limit as u64 {
                if count > 0 {
                    break;
                }
                return self.gp(0);
            }
            at = op.next as u32;
            count += 1;
            self.blocks.ops.push(op);
            if ends {
                let ops = self.blocks.ops.len() - first;
                return Some(self.keep(key, single, first, ops, count, at, second));
            }
            if single || count as usize == MOST || place + at >= page_end {
                break;
            }
        }
        self.blocks.ops.push(decode::end(at as u16));
        let ops = self.blocks.ops.len() - first;
        Some(self.keep(key, single, first, ops, count, at, second))
    }

    #[expect(clippy::too_many_arguments, reason = "all there is to know about a block")]
    fn keep(&mut self, key: u32, single: bool, first: usize, ops: usize, count: u16, len: u32, second: u32) -> u32 {
        let second = if (key >> 1 & 0xFFF) + len > 0x1000 { second } else { NONE };
        for place in [key >> 1, second] {
            if place != NONE && !self.blocks.page_has_code(place >> 12) {
                self.forget_writes(place >> 12);
            }
        }
        self.blocks.add(Block { key, single, first: first as u32, ops: ops as u16, count, len: len as u16, second, neighbours: [NONE; 2], links: [(0, NONE); 2], epoch: self.blocks.epoch })
    }

    /// Runs a block to its end.
    #[inline(always)]
    pub(crate) fn run_block(&mut self, at: u32) -> Done {
        let (step, count) = self.blocks.enter(at);
        self.count += count;
        step.go(self)
    }
}
