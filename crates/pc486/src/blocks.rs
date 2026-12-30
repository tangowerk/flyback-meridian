//! Decoded instructions, in blocks: from one place on to the next jump, the next [`BORDER`] or [`MOST`] of them. Kept until the memory
//! they came from is written.

use alloc::{vec, vec::Vec};
use core::cell::Cell;
use core::ops::Deref;

use crate::decode::{self, Decoded};
use crate::segments::CS;
use crate::native::{Head, Native};
use crate::{Bus, Cpu, Done, Map, Zone, ops};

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
    /// Its numbers have changed before: whoever translates it must not take them for what they are now.
    pub loose: Cell<bool>,
    /// What it was decoded from, for `translate.rs`.
    pub code: Cell<u16>,
}

/// The place of an instruction in the list of all.
pub(crate) struct Step<B: Bus>(*const Op<B>);

impl<B: Bus> Op<B> {
    pub fn copy(&self, run: Run<B>) -> Self {
        let cell = |c: &Cell<u32>| Cell::new(c.get());
        Self { run: Cell::new(run), disp: cell(&self.disp), imm: cell(&self.imm), loose: Cell::new(false), code: Cell::new(0), ..*self }
    }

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
        // block that runs only what is in a `Cell` is ever changed (`patch`). The list never moves (its room is taken at the start and never exceeded), and `find`, which alone empties it and puts others in the place of dead ones, isn't called while a block runs.
        unsafe { &*self.0 }
    }
}

impl<B: Bus> Step<B> {
    /// An instruction in the list, or one that lives as long as it runs.
    pub fn at(op: *const Op<B>) -> Self {
        Self(op)
    }

    #[inline(always)]
    pub fn go(self, cpu: &mut Cpu<B>) -> Done {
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
/// So near the end of a segment instructions run one by one.
pub(crate) const NEAR_END: u32 = BORDER + decode::LONGEST as u32;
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
    /// The next ones in the lists of its parts, and in that of its slot.
    neighbours: [u32; 2],
    same: u32,
    /// Where it went to the last times: linear address and block; and when that was so.
    links: [(u32, u32); 2],
    epoch: u32,
    /// How often its instructions have changed, and code of it was lost.
    changes: u16,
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

/// Four bytes that are a number of one instruction, or of the same one in two blocks, and nothing else. Programs that draw with such numbers
/// write them for each column anew.
#[derive(Clone, Copy)]
struct Number {
    at: u32,
    /// Places in the list of all, twice, and one more if it is `imm` and not `disp`.
    ops: [u32; 2],
}

const NUMBERS: usize = 64;

pub(crate) struct Blocks<B: Bus> {
    ops: Vec<Op<B>>,
    blocks: Vec<Block>,
    hash: Vec<u32>,
    /// For each slot the last block that was killed, and its key: when there is one at that place again, it takes the same room. Programs that
    /// change themselves all the time would fill the list.
    killed: Vec<(u32, u32)>,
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
    pub current: Cell<u32>,
    /// Another one whenever addresses mean something else, or all code is gone. Never 0.
    pub stamp: u32,
    /// Blocks that have lost their code so far.
    pub lost: u32,
    numbers: [Number; NUMBERS],
    native: Option<Native<B>>,
}

/// Nothing decoded: that is done again when it is needed.
impl<B: Bus> Clone for Blocks<B> {
    fn clone(&self) -> Self {
        Self::new(self.pages.len())
    }
}

impl<B: Bus> Blocks<B> {
    pub fn new(pages: usize) -> Self {
        Self { ops: Vec::with_capacity(OPS), blocks: Vec::with_capacity(BLOCKS), hash: vec![NONE; HASH], killed: vec![(DEAD, NONE); HASH], parts: vec![NONE; pages * (0x1000 / BORDER as usize)], pages: vec![0; pages], code: vec![0; pages << 6], places: vec![Place { linear: 0, kind: NONE, epoch: 0, block: 0 }; PLACES], epoch: 0, current: Cell::new(NONE), stamp: 1, lost: 0, numbers: [Number { at: NONE, ops: [NONE; 2] }; NUMBERS], native: None }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.blocks.clear();
        self.hash.fill(NONE);
        self.killed.fill((DEAD, NONE));
        self.parts.fill(NONE);
        self.pages.fill(0);
        self.code.fill(0);
        self.numbers.iter_mut().for_each(|n| n.at = NONE);
        if let Some(native) = &mut self.native {
            native.clear();
        }
        // The numbers of blocks are given again.
        self.unlink();
    }

    /// Without its tables it is good for nothing.
    pub fn give_back(&mut self) {
        (self.ops, self.blocks, self.hash, self.killed) = Default::default();
        (self.parts, self.pages, self.code, self.places) = Default::default();
    }

    fn place(linear: u32) -> usize {
        (linear ^ linear >> 11) as usize & (PLACES - 1)
    }

    /// Addresses mean something else now.
    pub fn unlink(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.new_stamp();
    }

    pub fn new_stamp(&mut self) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
    }

    pub fn use_native(&mut self, zone: Zone) {
        self.native = Some(Native::new(zone, BLOCKS, &self.code));
        self.clear();
    }

    pub fn leave_native(&mut self) -> Option<Zone> {
        let native = self.native.take()?;
        // Their first instructions still lead there.
        self.clear();
        Some(native.into_zone())
    }

    pub fn set_hot(&mut self, times: u16) {
        if let Some(native) = &mut self.native {
            native.set_hot(times);
        }
    }

    pub fn native(&self) -> Option<&Native<B>> {
        self.native.as_ref()
    }

    pub fn head(&mut self, block: u32) -> Option<&mut Head<B>> {
        self.native.as_mut()?.heads.get_mut(block as usize)
    }

    /// What the interpreter does for this instruction of the block that runs, also if there is code in its place.
    pub fn plain(&self, op: &Op<B>) -> Run<B> {
        let block = self.current.get();
        let first = self.blocks.get(block as usize).and_then(|b| self.ops.get(b.first as usize));
        let code = first.filter(|first| core::ptr::eq(*first, op)).and(self.native.as_ref()).and_then(|n| n.plain(block));
        code.unwrap_or(op.run.get())
    }

    pub fn ways(&self, block: u32) -> (usize, usize) {
        self.native.as_ref().expect("code runs").ways(block)
    }

    /// Its instructions, with the one behind the last.
    pub fn with_native(&mut self, block: u32) -> (&[Op<B>], Option<&mut Native<B>>) {
        let b = &self.blocks[block as usize];
        (&self.ops[b.first as usize..][..b.ops as usize], self.native.as_mut())
    }

    /// Where its instructions are in `mem`.
    pub fn place_of(&self, block: u32) -> u32 {
        self.blocks[block as usize].key >> 1
    }

    pub fn go_on(&mut self, way: usize, linear: u32, flat: u32, from: u32, to: u32) {
        let (stamp, whole) = (self.stamp, self.blocks[to as usize].second == NONE);
        if let Some(native) = &mut self.native {
            native.go_on(way, (linear, stamp), flat, from, to, whole);
        }
    }

    pub fn drop_code(&mut self) {
        let (blocks, ops) = (&self.blocks, &self.ops);
        if let Some(native) = &mut self.native {
            native.drop_code(|i| blocks.get(i).filter(|b| b.key != DEAD).and_then(|b| ops.get(b.first as usize)).map(|op| op as *const _));
        }
        self.new_stamp();
    }

    /// Its code was made for something else than what there is now.
    pub fn give_up_code(&mut self, block: u32) {
        let first = self.blocks[block as usize].first as usize;
        if let Some(native) = &mut self.native {
            native.give_up(block as usize, &self.ops[first], 1);
        }
    }

    /// Before the instructions of this block change.
    fn give_up(&mut self, at: usize) {
        let b = &mut self.blocks[at];
        if let Some(native) = &mut self.native
            && native.give_up(at, &self.ops[b.first as usize], 1 << b.changes.min(12))
        {
            b.changes += 1;
            self.lost = self.lost.wrapping_add(1);
        }
    }

    #[inline(always)]
    pub fn enter(&self, at: u32) -> (Step<B>, u64) {
        let b = &self.blocks[at as usize];
        self.current.set(at);
        (Step(&raw const self.ops[b.first as usize..][0]), b.count as u64)
    }

    /// Of the block that runs: where in `mem` it begins, and how many instructions it has.
    pub fn now(&self) -> Option<(usize, u64)> {
        self.blocks.get(self.current.get() as usize).map(|b| ((b.key >> 1) as usize, b.count as u64))
    }

    #[inline(always)]
    pub fn linked(&self, at: u32, linear: u32) -> Option<u32> {
        // It may be gone, when all blocks were given up after it ran.
        let b = self.blocks.get(at as usize)?;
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
        let number = self.numbers[Self::number(at)];
        if bytes == 4
            && number.at == at
            && let Some(value) = mem.get(at as usize..).and_then(|m| m.first_chunk()).map(|v| u32::from_le_bytes(*v))
        {
            for i in number.ops.into_iter().filter(|i| *i != NONE) {
                let op = &self.ops[(i >> 1) as usize];
                if i & 1 != 0 { &op.imm } else { &op.disp }.set(value);
            }
            return;
        }
        let end = at + bytes;
        let mut from = at;
        while from < end {
            let to = end.min((from | 0xFFF) + 1);
            if self.page_has_code(from >> 12) && (from..to).step_by(4).any(|a| self.is_code(a, (to - a).min(4))) {
                self.kill(from, to, Some(mem));
            }
            from = to;
        }
        if bytes == 4
            && let Some(ops) = self.find_number(mem, at)
        {
            self.numbers[Self::number(at)] = Number { at, ops };
        }
    }

    fn number(at: u32) -> usize {
        (at ^ at >> 6) as usize & (NUMBERS - 1)
    }

    /// Whether these four bytes are what [`Number`] says, in all blocks there are, and nothing has to be done but to change them.
    fn find_number(&self, mem: &[u8], at: u32) -> Option<[u32; 2]> {
        let mut found = [NONE; 2];
        for part in Self::parts(at, at + 4) {
            let mut entry = self.parts[part];
            while entry != NONE {
                let b = &self.blocks[(entry >> 1) as usize];
                entry = b.neighbours[(entry & 1) as usize];
                let begin = b.key >> 1;
                if b.key == DEAD || begin >= at + 4 || begin + b.len as u32 <= at {
                    continue;
                }
                if b.single || b.second != NONE {
                    return None;
                }
                for i in b.first as usize..b.first as usize + b.whole as usize {
                    let op = &self.ops[i];
                    let (place, end) = (begin + op.next as u32 - op.len as u32, begin + op.next as u32);
                    if place >= at + 4 || end <= at {
                        continue;
                    }
                    if place > at || end < at + 4 || self.native.is_some() && !op.loose.get() {
                        return None;
                    }
                    // Two numbers without a bit in common, each of which is seen as it is, while all else stays: then it is one of four bytes.
                    let mut bytes = [0; decode::LONGEST];
                    bytes[..op.len as usize].copy_from_slice(mem.get(place as usize..end as usize)?);
                    let mut try_it = |value: u32| {
                        bytes[(at - place) as usize..][..4].copy_from_slice(&value.to_le_bytes());
                        let Decoded::Op(new, ends) = decode::decode::<B>(&bytes[..op.len as usize], b.key & 1 != 0, op.next - op.len as u16) else { return None };
                        let same = new.shape() == op.shape() && ends == op.ends && new.code.get() == op.code.get();
                        // Of a block's first instruction the function may be another one by now.
                        let runs = self.native.is_some() || core::ptr::fn_addr_eq(new.run.get(), op.run.get());
                        match (new.imm.get() == value, new.disp.get() == value) {
                            _ if !same || !runs => None,
                            (true, false) if new.disp.get() == op.disp.get() => Some(1),
                            (false, true) if new.imm.get() == op.imm.get() => Some(0),
                            _ => None,
                        }
                    };
                    let which = try_it(0x1234_5678)?;
                    if try_it(!0x1234_5678) != Some(which) {
                        return None;
                    }
                    *found.iter_mut().find(|f| **f == NONE)? = (i as u32) << 1 | which;
                }
            }
        }
        (found[0] != NONE).then_some(found)
    }

    /// There are other instructions now.
    fn forget_numbers(&mut self, from: u32, to: u32) {
        self.numbers.iter_mut().filter(|n| n.at < to && n.at.saturating_add(4) > from).for_each(|n| n.at = NONE);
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
                let numbers = (new.disp.get(), new.imm.get()) != (op.disp.get(), op.imm.get());
                let (same, known) = (op.code.get() == new.code.get(), op.loose.get());
                op.disp.swap(&new.disp);
                op.imm.swap(&new.imm);
                if self.native.is_none() {
                    op.run.swap(&new.run);
                } else if !same || numbers && !known {
                    op.loose.set(known || numbers);
                    op.code.swap(&new.code);
                    let run = new.run.get();
                    self.give_up(at);
                    self.set_run(at, first + i, run);
                }
                continue;
            }
            // Where the next one begins that is there already.
            let next = self.ops.get(first + i + 1).filter(|_| i + 1 < b.ops as usize).map(|n| n.next - n.len as u16);
            let active = i < b.count as usize;
            match new {
                // Nor may it have more bytes than are known to be code.
                Some(new) if !(runs && active) && new.next <= b.len && (new.ends || next == Some(new.next)) => {
                    self.give_up(at);
                    self.forget_numbers(begin, begin + b.len as u32);
                    self.ops[first + i] = new;
                    let run = self.ops[first + i].run.get();
                    self.set_run(at, first + i, run);
                }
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

    /// The function of an instruction of this block.
    fn set_run(&mut self, at: usize, op: usize, run: Run<B>) {
        let first = self.blocks[at].first as usize;
        self.ops[op].run.set(run);
        if op == first
            && let Some(native) = &mut self.native
        {
            native.renew(at, &self.ops[op]);
        }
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
                    self.give_up(at);
                    // If it is the one that runs, it ends after the instruction that wrote.
                    self.ops[b.first as usize..][..b.ops as usize].iter().for_each(|op| op.run.set(ops::stale));
                    self.mark(begin, end, false);
                    self.forget_numbers(begin, end);
                    (low, high) = (low.min(begin), high.max(end));
                    self.pages[(begin >> 12) as usize] -= 1;
                    if b.second != NONE {
                        let (begin, end) = b.bytes(1 - which);
                        self.mark(begin, end, false);
                        self.mark_again(begin, end);
                        self.pages[(begin >> 12) as usize] -= 1;
                    }
                    self.forget(at);
                    if b.second == NONE {
                        self.killed[Self::slot(b.key, b.single)] = (b.key, at as u32);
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
        let mut at = self.hash[Self::slot(key, single)];
        while let Some(b) = self.blocks.get(at as usize) {
            if b.key == key && b.single == single {
                return Some(at);
            }
            at = b.same;
        }
        None
    }

    /// Nobody finds this block any more.
    fn forget(&mut self, at: usize) {
        let Block { key, single, same, .. } = self.blocks[at];
        let slot = &mut self.hash[Self::slot(key, single)];
        if *slot == at as u32 {
            *slot = same;
            return;
        }
        let mut before = *slot;
        while let Some(b) = self.blocks.get_mut(before as usize) {
            if b.same == at as u32 {
                b.same = same;
                return;
            }
            before = b.same;
        }
    }

    fn slot(key: u32, single: bool) -> usize {
        ((key ^ key >> 13) as usize ^ single as usize) & (HASH - 1)
    }

    /// Puts a new block where the one before it at the same place was. Nobody runs that one now, and whoever still goes on to it means this place.
    fn again(&mut self, block: &Block, slot: usize) -> Option<u32> {
        let (key, at) = self.killed[slot];
        let old = *self.blocks.get(at as usize)?;
        if key != block.key || old.key != DEAD || old.single != block.single || old.ops < block.ops || block.second != NONE {
            return None;
        }
        (0..block.ops as usize).for_each(|i| self.ops.swap(old.first as usize + i, block.first as usize + i));
        self.ops.truncate(block.first as usize);
        self.blocks[at as usize] = Block { first: old.first, changes: old.changes, ..*block };
        if let Some(native) = &mut self.native {
            native.renew(at as usize, &self.ops[old.first as usize]);
        }
        Some(at)
    }

    /// The instructions are already at the end of `ops`.
    fn add(&mut self, block: Block) -> u32 {
        let slot = Self::slot(block.key, block.single);
        let same = self.hash[slot];
        let at = match self.again(&block, slot) {
            Some(at) => {
                self.blocks[at as usize].same = same;
                at
            }
            None => {
                if let Some(native) = &mut self.native {
                    native.add(&self.ops[block.first as usize]);
                }
                self.blocks.push(Block { same, ..block });
                self.blocks.len() as u32 - 1
            }
        };
        self.hash[slot] = at;
        for (which, place) in [block.key >> 1, block.second].into_iter().enumerate() {
            if place != NONE {
                let (from, to) = block.bytes(which);
                self.mark(from, to, true);
                self.forget_numbers(from, to);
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
        self.blocks.add(Block { key, single, first: first as u32, ops: ops as u16, count, whole: count, len: len as u16, second, neighbours: [NONE; 2], same: NONE, links: [(0, NONE); 2], epoch: self.blocks.epoch, changes: 0 })
    }

    /// So near the end of the code segment that a block might go over it: there instructions run one by one, and each is looked at.
    #[inline(always)]
    pub(crate) fn near_end(&self) -> bool {
        self.eip.saturating_add(NEAR_END) > self.seg[CS].limit
    }

    /// Behind a block's last instruction: on to the block that came next the last times, if nobody has to look around before. Else its end.
    #[inline(always)]
    pub(crate) fn follow(&mut self) -> Done {
        match self.following() {
            Some(next) => next.go(self),
            None => Some(()),
        }
    }

    /// Its first instruction. The block counts as begun.
    #[inline(always)]
    pub(crate) fn following(&mut self) -> Option<Step<B>> {
        if self.count >= self.chain || self.near_end() {
            return None;
        }
        let linear = self.linear();
        let blocks = &self.blocks;
        let b = blocks.blocks.get(blocks.current.get() as usize)?;
        let to = if b.links[0].0 == linear { b.links[0].1 } else if b.links[1].0 == linear { b.links[1].1 } else { return None };
        let next = blocks.blocks.get(to as usize)?;
        let first = blocks.ops.get(next.first as usize)?;
        if b.epoch != blocks.epoch || next.key == DEAD {
            return None;
        }
        blocks.current.set(to);
        self.count += next.count as u64;
        Some(Step(&raw const *first))
    }

    /// Where the program is.
    #[inline(always)]
    pub(crate) fn linear(&self) -> u32 {
        self.seg[CS].base.wrapping_add(self.eip)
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
