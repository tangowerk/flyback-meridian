//! Decoded instructions, in blocks: from one place on to the next jump, the next [`BORDER`] or [`MOST`] of them. Kept until the memory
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
    /// These change when its code is overwritten.
    pub run: Cell<Run<B>>,
    pub disp: Cell<u32>,
    pub imm: Cell<u32>,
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
    /// The block ends with it.
    pub ends: bool,
}

/// The place of an instruction in the list of all.
pub(crate) struct Step<B: Bus>(*const Op<B>);

impl<B: Bus> Op<B> {
    /// All but what may change in place.
    fn shape(&self) -> [u8; 11] {
        let [low, high] = self.next.to_le_bytes();
        [low, high, self.len, self.base, self.index, self.scale, self.short, self.reg, self.rm, self.seg, self.x]
    }
}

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
        // SAFETY: made from a block's first instruction, and `next` is only called by instructions that aren't the last of their block. Of the
        // block that runs only what is in a `Cell` is ever changed (`patch`). The list never moves (its room is taken at the start and never exceeded), and `find`, which alone empties it, isn't called while a block runs.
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
/// And no block goes on over such a border: long loops that are entered anywhere have the same blocks soon after.
const BORDER: u32 = 128;
const OPS: usize = 1 << 16;
const BLOCKS: usize = 1 << 14;
const HASH: usize = 1 << 14;
const PLACES: usize = 1 << 11;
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
    /// Instructions up to the first one that ends it.
    pub count: u16,
    /// All that were decoded: programs put a RET into their loops and take it out again.
    whole: u16,
    /// Bytes.
    len: u16,
    /// If its only instruction goes on in the next page: where that is.
    second: u32,
    /// The next ones in the lists of its parts.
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

/// Where a program went before: so returns find their way without a look at pages.
#[derive(Clone, Copy)]
struct Place {
    linear: u32,
    /// Size of the code, and who runs it.
    kind: u32,
    epoch: u32,
    block: u32,
}

pub(crate) struct Blocks<B: Bus> {
    ops: Vec<Op<B>>,
    blocks: Vec<Block>,
    hash: Vec<u32>,
    /// For each part of memory between two borders the first block that begins in it, twice, and one more if it is where that one goes on in
    /// its second page.
    parts: Vec<u32>,
    /// Blocks in each page.
    pages: Vec<u16>,
    /// A bit for each byte: whether something was decoded from it. Programs of 16 bits have their data right beside their code.
    code: Vec<u64>,
    places: Vec<Place>,
    epoch: u32,
    /// The block that runs.
    current: Cell<u32>,
}

/// Nothing decoded: that is done again when it is needed.
impl<B: Bus> Clone for Blocks<B> {
    fn clone(&self) -> Self {
        Self::new(self.pages.len())
    }
}

impl<B: Bus> Blocks<B> {
    pub fn new(pages: usize) -> Self {
        Self { ops: Vec::with_capacity(OPS), blocks: Vec::with_capacity(BLOCKS), hash: vec![NONE; HASH], parts: vec![NONE; pages * (0x1000 / BORDER as usize)], pages: vec![0; pages], code: vec![0; pages << 6], places: vec![Place { linear: 0, kind: NONE, epoch: 0, block: 0 }; PLACES], epoch: 0, current: Cell::new(NONE) }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.blocks.clear();
        self.hash.fill(NONE);
        self.parts.fill(NONE);
        self.pages.fill(0);
        self.code.fill(0);
        // The numbers of blocks are given again.
        self.unlink();
    }

    fn place(linear: u32) -> usize {
        (linear ^ linear >> 11) as usize & (PLACES - 1)
    }

    /// Addresses mean something else now.
    pub fn unlink(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    #[inline(always)]
    pub fn enter(&self, at: u32) -> (Step<B>, u64) {
        let b = &self.blocks[at as usize];
        self.current.set(at);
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
        self.pages.get(page as usize).is_some_and(|p| *p != 0)
    }

    /// Whether something was decoded from one of these bytes, 8 at most.
    #[inline(always)]
    pub fn is_code(&self, at: u32, bytes: u32) -> bool {
        let word = |i: u32| self.code.get(i as usize).copied().unwrap_or(0);
        let both = word(at >> 6) as u128 | (word((at >> 6) + 1) as u128) << 64;
        (both >> (at & 63)) as u64 & ((1 << bytes) - 1) != 0
    }

    fn mark(&mut self, from: u32, to: u32, on: bool) {
        let mut at = from;
        while at < to {
            let end = to.min((at | 63) + 1);
            if let Some(word) = self.code.get_mut((at >> 6) as usize) {
                let bits = !0 >> (64 - (end - at)) << (at & 63);
                *word = if on { *word | bits } else { *word & !bits };
            }
            at = end;
        }
    }

    /// Somebody has written there, and `mem` is as it is now: whatever was decoded from it may no longer be true.
    pub fn written(&mut self, mem: &[u8], at: u32, bytes: u32) {
        let end = at + bytes;
        let mut from = at;
        while from < end {
            let to = end.min((from | 0xFFF) + 1);
            if self.page_has_code(from >> 12) && (from..to).step_by(4).any(|a| self.is_code(a, (to - a).min(4))) {
                self.kill(from, to, Some(mem));
            }
            from = to;
        }
    }

    /// Programs that change their own instructions, as the drawing of DOOM does: other numbers in them, or a RET in the middle of a loop that is
    /// taken out again. The block stays if it is afterwards as if it were decoded anew. False: it can't, or it is the one that runs and more
    /// than a number has changed. That goes by the old and the new bytes alone, and is the same whatever else was decoded.
    fn patch(&mut self, at: usize, mem: &[u8], from: u32, to: u32) -> bool {
        let b = self.blocks[at];
        let (begin, runs) = (b.key >> 1, self.current.get() as usize == at);
        if b.single || b.second != NONE {
            return false;
        }
        let first = b.first as usize;
        let mut whole = b.whole as usize;
        for i in 0..whole {
            let op = &self.ops[first + i];
            let place = begin + op.next as u32 - op.len as u32;
            if place >= to || begin + op.next as u32 <= from {
                continue;
            }
            let have = ((place | 0xFFF) + 1 - place).min(decode::LONGEST as u32) as usize;
            let new = match mem.get(place as usize..place as usize + have).map(|bytes| decode::decode::<B>(bytes, b.key & 1 != 0, op.next - op.len as u16)) {
                Some(Decoded::Op(new, ends)) => Some(Op { ends, ..new }),
                _ => None,
            };
            if let Some(new) = new.as_ref().filter(|new| new.shape() == op.shape() && new.ends == op.ends) {
                op.run.swap(&new.run);
                op.disp.swap(&new.disp);
                op.imm.swap(&new.imm);
                continue;
            }
            // Where the next one begins that is there already.
            let next = self.ops.get(first + i + 1).filter(|_| i + 1 < b.ops as usize).map(|n| n.next - n.len as u16);
            let active = i < b.count as usize;
            match new {
                // Nor may it have more bytes than are known to be code.
                Some(new) if !(runs && active) && new.next <= b.len && (new.ends || next == Some(new.next)) => self.ops[first + i] = new,
                _ if active => return false,
                // What is behind the end was only kept for later.
                _ => {
                    whole = b.count as usize;
                    break;
                }
            }
        }
        let end = self.ops[first..][..whole].iter().position(|op| op.ends);
        let last = &self.ops[first + whole - 1];
        if !last.ends && to > begin + last.next as u32 {
            // The beginning of one that didn't fit into the page: perhaps it does now.
            let Some(end) = end else { return false };
            whole = end + 1;
        }
        let block = &mut self.blocks[at];
        if whole < b.whole as usize {
            let Some(end) = end else { return false };
            (block.whole, block.ops) = (end as u16 + 1, end as u16 + 1);
        }
        block.count = end.map_or(b.whole, |i| i as u16 + 1);
        true
    }

    /// The parts where blocks may begin that have something of these bytes, all in one page: the last instruction may go over a border.
    fn parts(from: u32, to: u32) -> core::ops::RangeInclusive<usize> {
        let before = from.saturating_sub(decode::LONGEST as u32).max(from & !0xFFF);
        (before / BORDER) as usize..=((to - 1) / BORDER) as usize
    }

    /// Only what was made of these bytes, all in one page: whether the block that runs is among them must not depend on others near it.
    #[cold]
    fn kill(&mut self, from: u32, to: u32, mem: Option<&[u8]>) {
        // What is no longer code in this page.
        let (mut low, mut high) = (NONE, 0);
        for part in Self::parts(from, to) {
            let mut entry = core::mem::replace(&mut self.parts[part], NONE);
            let mut kept = NONE;
            while entry != NONE {
                let (at, which) = ((entry >> 1) as usize, (entry & 1) as usize);
                let b = self.blocks[at];
                let (begin, end) = b.bytes(which);
                if b.key != DEAD && (begin >= to || end <= from || mem.is_some_and(|mem| self.patch(at, mem, from, to))) {
                    match kept {
                        NONE => self.parts[part] = entry,
                        before => self.blocks[(before >> 1) as usize].neighbours[(before & 1) as usize] = entry,
                    }
                    kept = entry;
                } else if b.key != DEAD {
                    // If it is the one that runs, it ends after the instruction that wrote.
                    self.ops[b.first as usize..][..b.ops as usize].iter().for_each(|op| op.run.set(ops::stale));
                    self.mark(begin, end, false);
                    (low, high) = (low.min(begin), high.max(end));
                    self.pages[(begin >> 12) as usize] -= 1;
                    if b.second != NONE {
                        let (begin, end) = b.bytes(1 - which);
                        self.mark(begin, end, false);
                        self.mark_again(begin, end);
                        self.pages[(begin >> 12) as usize] -= 1;
                    }
                    self.blocks[at].key = DEAD;
                }
                entry = b.neighbours[which];
            }
            if kept != NONE {
                self.blocks[(kept >> 1) as usize].neighbours[(kept & 1) as usize] = NONE;
            }
        }
        if low < high {
            self.mark_again(low, high);
        }
    }

    /// Blocks may lie over each other: those that are left say again what is theirs there, all in one page.
    fn mark_again(&mut self, low: u32, high: u32) {
        for part in Self::parts(low, high) {
            let mut entry = self.parts[part];
            while entry != NONE {
                let b = &self.blocks[(entry >> 1) as usize];
                let (from, to) = b.bytes((entry & 1) as usize);
                let (alive, next) = (b.key != DEAD, b.neighbours[(entry & 1) as usize]);
                if alive && from < high && to > low {
                    self.mark(from, to, true);
                }
                entry = next;
            }
        }
    }

    fn known(&self, key: u32, single: bool) -> Option<u32> {
        let slot = Self::slot(key, single);
        let at = self.hash[slot];
        let fits = |b: &Block| b.key == key && b.single == single;
        if self.blocks.get(at as usize).is_some_and(fits) {
            return Some(at);
        }
        // Another one has its place: decoded again it is the same.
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
                self.pages[(place >> 12) as usize] += 1;
                let part = &mut self.parts[(place / BORDER) as usize];
                self.blocks[at as usize].neighbours[which] = *part;
                *part = at << 1 | which as u32;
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
        let kind = cs.big() as u32 | (self.user as u32) << 1;
        let was = self.blocks.places[Blocks::<B>::place(linear)];
        if !single && (was.linear, was.kind, was.epoch) == (linear, kind, self.blocks.epoch) && self.blocks.blocks[was.block as usize].key != DEAD {
            return Some(was.block);
        }
        let at = self.find_block(cs.big(), linear, single)?;
        // Over the end of the segment, or around it. The block may have been made for another one.
        if single && self.eip as u64 + self.blocks.blocks[at as usize].len as u64 - 1 > cs.limit as u64 {
            return self.gp(0);
        }
        if !single {
            self.blocks.places[Blocks::<B>::place(linear)] = Place { linear, kind, epoch: self.blocks.epoch, block: at };
        }
        Some(at)
    }

    fn find_block(&mut self, big: bool, linear: u32, single: bool) -> Option<u32> {
        let place = self.code_place(linear)?;
        let key = place << 1 | big as u32;
        if let Some(at) = self.blocks.known(key, single) {
            let second = self.blocks.blocks[at as usize].second;
            if second == NONE || self.code_place((linear | 0xFFF).wrapping_add(1))? == second {
                return Some(at);
            }
            // The next page is another one now.
            self.blocks.kill(place, place + 1, None);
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
                    // The block depends on these bytes too.
                    self.blocks.ops.push(decode::end(at as u16));
                    let ops = self.blocks.ops.len() - first;
                    return Some(self.keep(key, single, first, ops, count, page_end - place, NONE));
                }
                second = self.code_place((linear | 0xFFF).wrapping_add(1))?;
                bytes[have..].copy_from_slice(&self.mem[second as usize..][..decode::LONGEST - have]);
                decoded = decode::decode(&bytes, big, 0);
            }
            let Decoded::Op(op, ends) = decoded else {
                // Longer than any may be.
                return self.gp(0);
            };
            at = op.next as u32;
            count += 1;
            self.blocks.ops.push(Op { ends, ..op });
            if ends {
                let ops = self.blocks.ops.len() - first;
                return Some(self.keep(key, single, first, ops, count, at, second));
            }
            if single || count as usize == MOST || place + at >= page_end || (here ^ (place + at)) & !(BORDER - 1) != 0 {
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
        self.blocks.add(Block { key, single, first: first as u32, ops: ops as u16, count, whole: count, len: len as u16, second, neighbours: [NONE; 2], links: [(0, NONE); 2], epoch: self.blocks.epoch })
    }

    /// So near the end of the code segment that a block might go over it: there instructions run one by one, and each is looked at.
    #[inline(always)]
    pub(crate) fn near_end(&self) -> bool {
        self.eip.saturating_add(BORDER + decode::LONGEST as u32) > self.seg[CS].limit
    }

    /// Behind a block's last instruction: on to the block that came next the last times, if nobody has to look around before. Else its end.
    #[inline(always)]
    pub(crate) fn follow(&mut self) -> Done {
        if !self.follows || self.count >= self.until || self.near_end() {
            return Some(());
        }
        let linear = self.seg[CS].base.wrapping_add(self.eip);
        let blocks = &self.blocks;
        let Some(b) = blocks.blocks.get(blocks.current.get() as usize) else { return Some(()) };
        let to = if b.links[0].0 == linear { b.links[0].1 } else if b.links[1].0 == linear { b.links[1].1 } else { return Some(()) };
        let Some(next) = blocks.blocks.get(to as usize) else { return Some(()) };
        let Some(first) = blocks.ops.get(next.first as usize) else { return Some(()) };
        if b.epoch != blocks.epoch || next.key == DEAD {
            return Some(());
        }
        blocks.current.set(to);
        self.count += next.count as u64;
        Step(&raw const *first).go(self)
    }

    /// The last one that ran.
    pub(crate) fn current_block(&self) -> u32 {
        self.blocks.current.get()
    }

    /// Runs a block to its end, and perhaps others after it.
    #[inline(always)]
    pub(crate) fn run_block(&mut self, at: u32) -> Done {
        let (step, count) = self.blocks.enter(at);
        self.count += count;
        step.go(self)
    }
}
