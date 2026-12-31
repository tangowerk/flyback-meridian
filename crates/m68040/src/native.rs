//! Runs what `translate.rs` made, and is the way back from there. All that is unsafe about it is here.
//!
//! A block gets code after it has run some times, and loses it when its instructions change. Whoever runs blocks asks here first; the
//! interpreter goes on with a block at any instruction.
#![expect(unsafe_code, reason = "code that no compiler has seen")]

use alloc::vec::Vec;
use core::mem::transmute;

use luneo_beam_jit::Zone;

use crate::blocks::{Blocks, Op};
use crate::translate::{self, FAULT, JUMPS, Places, STOP, Translator};
use crate::{Bus, Cpu};

/// Words that a block may take at most.
const LARGEST: usize = 16 << 10;
/// After so many times a block is translated, usually.
const HOT: u16 = 24;

/// Of a block.
#[derive(Clone, Copy)]
struct Head {
    /// Where its code begins for whoever goes on to it. 0: there is none.
    entry: usize,
    /// What it jumps to from there when its instructions are gone.
    gone: usize,
    /// Still to go before it is translated.
    left: u16,
}

pub(crate) struct Native {
    zone: Zone,
    at: Places,
    /// Where the bits of `Code` are.
    code: usize,
    hot: u16,
    /// One for each block.
    heads: Vec<Head>,
    translator: Translator,
    /// Another one whenever all code is gone: ways out that were known before aren't there any more.
    pub age: u32,
    /// Ways out that were put together with a block. For tests.
    pub links: usize,
}

/// See `translate.rs`: how, and what.
#[repr(C)]
pub(crate) struct Back {
    pub how: u64,
    pub what: u64,
}

impl Native {
    pub fn new<B: Bus>(zone: Zone, code: usize) -> Self {
        let mut new = Self { zone, at: Places::default(), code, hot: HOT, heads: Vec::new(), translator: Translator::default(), age: 0, links: 0 };
        new.empty::<B>();
        new
    }

    /// No code but the frame.
    fn empty<B: Bus>(&mut self) {
        self.zone.clear();
        self.age = self.age.wrapping_add(1);
        let places = translate::frame::<B>(&mut self.translator, self.code);
        let at = self.zone.put(self.translator.asm()).expect("a zone is larger than this");
        let [enter, out, whole, beside, second] = places.map(|p| at + 4 * p);
        let jumps = self.zone.data(4 * JUMPS).expect("and than this");
        self.at = Places { enter, out, whole, beside, second, jumps };
    }

    pub fn into_zone(self) -> Zone {
        self.zone
    }

    pub fn set_hot(&mut self, times: u16) {
        self.hot = times;
    }

    /// All blocks are gone.
    pub fn clear<B: Bus>(&mut self) {
        self.heads.clear();
        self.empty::<B>();
    }

    /// A new block.
    pub fn add(&mut self) {
        self.heads.push(Head { entry: 0, gone: 0, left: self.hot });
    }

    /// Its instructions are gone.
    pub fn forget(&mut self, block: u32) {
        let Some(head) = self.heads.get_mut(block as usize) else { return };
        if head.entry != 0 {
            // Other code still goes on to it, and finds the way back there.
            self.zone.jump(head.entry, head.gone);
            head.entry = 0;
        }
    }

    fn entry(&self, block: u32) -> Option<usize> {
        self.heads.get(block as usize).map(|h| h.entry).filter(|e| *e != 0)
    }

    /// Code came to an end at `site`, or at one of those that look where to go on, and it goes on at this block. True: that has code, too.
    pub fn link(&mut self, site: usize, stamp: u64, pc: u32, to: u32) {
        let Some(entry) = self.entry(to) else { return };
        self.links += 1;
        if site != 0 {
            return self.zone.jump(site, entry);
        }
        // The one that was found last is the first of two.
        let place = self.at.jumps + 32 * translate::jump_slot(pc);
        let first = [0, 8].map(|n| self.zone.get(place + n));
        for (n, v) in [first[0], first[1], stamp | pc as u64, entry as u64].into_iter().enumerate() {
            self.zone.set(place + (16 + 8 * n) % 32, v);
        }
    }
}

impl<B: Bus> Cpu<B> {
    /// From now on blocks that run often are translated, into this memory. The results are the same.
    pub fn translate_into(&mut self, zone: Zone) {
        self.blocks = Blocks::with(Native::new::<B>(zone, self.code.place()));
    }

    /// Interprets from now on, and gives that memory back.
    pub fn give_zone(&mut self) -> Option<Zone> {
        self.blocks.native.take().map(Native::into_zone)
    }

    /// Only what has run so often. For measuring and tests.
    pub fn translate_after(&mut self, times: u16) {
        if let Some(native) = &mut self.blocks.native {
            native.set_hot(times);
        }
    }

    /// Words of code that were made since all of it was given up last, and how often one block was put behind another.
    pub fn translated(&self) -> (usize, usize) {
        self.blocks.native.as_ref().map_or((0, 0), |n| (n.zone.used(), n.links))
    }

    /// Runs the code of this block and of all that come after it, if there is some.
    #[inline(always)]
    pub(crate) fn run_native(&mut self, blocks: &mut Blocks<B>, block: u32) -> Option<Back> {
        let head = blocks.native.as_mut()?.heads.get_mut(block as usize)?;
        if head.entry == 0 {
            if head.left > 1 {
                head.left -= 1;
                return None;
            }
            // If it can't be translated, another try is far away.
            head.left = u16::MAX;
            Self::make_code(blocks, block);
        }
        let native = blocks.native.as_ref()?;
        let entry = native.entry(block)?;
        self.stamp = self.stamp_now();
        let (mem, pages) = (self.mem.as_mut_ptr(), (&raw const self.tlb[self.user]).cast::<u8>());
        // SAFETY: code of this block that is still there (`entry`), made for this type of processor. It writes to the processor's fields as the
        // functions in ops.rs do, to `mem` where the table of pages says so, whose entries are only of pages inside of it, and calls `whole`.
        Some(unsafe {
            let enter = transmute::<usize, unsafe extern "C" fn(*mut Self, usize, *mut u8, *const u8) -> Back>(native.at.enter);
            enter(self, entry, mem, pages)
        })
    }

    /// What an address means now: with that it is a number that nobody else has.
    pub(crate) fn stamp_now(&self) -> u64 {
        (self.code.epoch as u64) << 32 | (self.user != 0) as u64
    }

    #[cold]
    fn make_code(blocks: &mut Blocks<B>, block: u32) {
        let Some(native) = &mut blocks.native else { return };
        if native.zone.next(LARGEST).is_none() {
            // The zone is full: all code goes, the blocks stay. Those that are used come back soon.
            let hot = native.hot;
            native.heads.iter_mut().filter(|h| h.entry != 0).for_each(|h| (h.entry, h.left) = (0, hot));
            native.empty::<B>();
        }
        let Some(at) = native.zone.next(LARGEST) else { return };
        let Some((ops, place, len)) = Blocks::to_translate(&blocks.blocks, &blocks.ops, block) else { return };
        let made = native.translator.block(ops, place, len, native.at, at);
        if native.translator.asm().len() > LARGEST {
            return;
        }
        let Some(at) = native.zone.put(native.translator.asm()) else { return };
        let head = &mut native.heads[block as usize];
        (head.entry, head.gone) = (at + 4 * made.chained, at + 4 * made.gone);
    }
}

/// One instruction by its function: 0 if the code can go on after it.
pub(crate) unsafe extern "C" fn whole<B: Bus>(c: *mut Cpu<B>, o: *const Op<B>) -> Back {
    // SAFETY: `run_native` has lent it to the code, which does nothing else meanwhile.
    let c = unsafe { &mut *c };
    // SAFETY: an instruction of the block that runs. Those are in a list that `run` has taken out of the processor, and that never moves.
    let op = unsafe { &*o };
    let epoch = c.code.epoch;
    let done = (op.run)(c, op);
    // An address may be another one now: somebody has to look.
    c.stop |= c.code.epoch != epoch;
    let how = match done {
        None => FAULT,
        Some(()) if c.stop => STOP,
        Some(()) => 0,
    };
    Back { how, what: o as u64 }
}
