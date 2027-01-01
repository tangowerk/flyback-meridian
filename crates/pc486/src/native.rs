//! Runs what `translate.rs` made, and is the way back from there. All that is unsafe about it is here.
//!
//! Code takes the place of the function of a block's first instruction, so whoever runs a block needn't know of it. It is there after the
//! block has run some times, and gone when its instructions change; the interpreter goes on with a block at any instruction.
#![expect(unsafe_code, reason = "code that no compiler has seen")]

use alloc::vec::Vec;
use core::mem::transmute;

use flyback_jit::Zone;

use crate::blocks::{Op, Run, Step};
use crate::translate::{self, DONE, FAULT, FOLLOW, JUMPS, PLAIN, Pair, Places, RUN, Translator, WAY};
use crate::{Bus, Cpu, Done, ops};

/// Words that a block may take at most.
const LARGEST: usize = 16 << 10;
/// And its data.
const DATA: usize = 16;
/// Instructions that are run by their functions from within code: more than these take a little longer.
const PAIRS: usize = 1 << 13;
/// After so many times a block is translated, usually.
const HOT: u16 = 24;

/// After so many times with other segments it is made again for those.
const OTHERS: u16 = 200;

/// Of a block's first instruction.
pub(crate) struct Head<B: Bus> {
    /// Its function, which `Op::run` isn't any more.
    pub plain: Run<B>,
    /// Where its code is for whoever has counted its instructions. 0: there is none.
    entry: usize,
    /// For other code, while there is some.
    chained: usize,
    /// Segments that it takes for flat ones: only while they are, it may run.
    flat: u32,
    /// Still to go before it is translated.
    left: u16,
}

pub(crate) struct Native<B: Bus> {
    zone: Zone,
    /// Of the frame.
    at: Places,
    /// The bits of `Blocks::code`, which stay where they are.
    code: usize,
    hot: u16,
    /// One for each of `Blocks::blocks`.
    pub heads: Vec<Head<B>>,
    translator: Translator,
    /// Code has their addresses: the list never moves.
    pairs: Vec<Pair<B>>,
    /// Jumps from block to block that were put there.
    jumps: usize,
}

#[repr(C)]
struct Back {
    at: u64,
    what: u64,
}

impl<B: Bus> Native<B> {
    pub fn new(zone: Zone, blocks: usize, code: &[u64]) -> Self {
        let mut new = Self { zone, at: Places::default(), code: code.as_ptr() as usize, hot: HOT, heads: Vec::with_capacity(blocks), translator: Translator::default(), pairs: Vec::with_capacity(PAIRS), jumps: 0 };
        new.empty();
        new
    }

    /// No code but the frame.
    fn empty(&mut self) {
        self.zone.clear();
        self.pairs.clear();
        let begin = self.zone.next(1).expect("a zone isn't empty");
        let places = translate::frame::<B>(&mut self.translator, begin, self.code);
        let at = self.zone.put(self.translator.asm()).expect("a zone is larger than this");
        let [enter, out, gone, beside, planes, flags] = places.map(|p| at + 4 * p);
        let jumps = self.zone.data(JUMPS * WAY).expect("and than this");
        self.at = Places { enter, out, gone, beside, planes, flags, jumps, ..Places::default() };
    }

    pub fn into_zone(self) -> Zone {
        self.zone
    }

    pub fn set_hot(&mut self, times: u16) {
        self.hot = times;
    }

    pub fn clear(&mut self) {
        // Code that still knows them has another stamp than the blocks from now on.
        self.heads.clear();
        self.empty();
    }

    /// No way out knows another block any more.
    pub fn forget_ways(&mut self) {
        self.zone.clear_data();
    }

    /// A new block, whose first instruction this is.
    pub fn add(&mut self, first: &Op<B>) {
        self.heads.push(Head { plain: first.run.get(), entry: 0, chained: 0, flat: 0, left: self.hot });
        first.run.set(warm::<B>);
    }

    /// Its instructions change. True: it had code, which is gone. Then it has to run longer than before to get some again.
    pub fn give_up(&mut self, block: usize, first: &Op<B>, times: u16) -> bool {
        let Some(head) = self.heads.get_mut(block) else { return false };
        let had = head.entry != 0;
        if had {
            // Other code still goes on to it, and finds the way back there.
            self.zone.jump(head.chained, self.at.gone);
            head.entry = 0;
            first.run.set(warm::<B>);
        }
        head.left = head.left.max(self.hot.saturating_mul(times));
        had
    }

    /// The function of its first instruction is another one now.
    pub fn renew(&mut self, block: usize, first: &Op<B>) {
        if let Some(head) = self.heads.get_mut(block) {
            head.plain = first.run.get();
            first.run.set(warm::<B>);
        }
    }
}

impl<B: Bus> Cpu<B> {
    /// From now on blocks that run often are translated, into this memory. The results are the same.
    pub fn translate_into(&mut self, zone: Zone) {
        self.blocks.use_native(zone);
    }

    /// Interprets from now on, and gives that memory back.
    pub fn give_zone(&mut self) -> Option<Zone> {
        self.blocks.leave_native()
    }

    /// Its memory, and that for code. All else that it had is given back: nothing can run any more, but another one finds room now.
    pub fn take_apart(&mut self) -> (Vec<u8>, Option<Zone>) {
        let zone = self.give_zone();
        self.blocks.give_back();
        (core::mem::take(&mut self.mem), zone)
    }

    /// Only what has run so often. For measuring.
    pub fn translate_after(&mut self, times: u16) {
        self.blocks.set_hot(times);
    }

    /// Words of code that were made since all of it was given up last.
    pub fn translated(&self) -> usize {
        self.blocks.native().map_or(0, |n| n.zone.used())
    }

    /// How often a block was made to jump to another one. For tests.
    pub fn linked(&self) -> usize {
        self.blocks.native().map_or(0, |n| n.jumps)
    }

    fn translate_block(&mut self, block: u32) {
        if self.blocks.with_native(block).1.is_some_and(|n| n.zone.next(LARGEST + DATA).is_none()) {
            self.blocks.drop_code();
        }
        let flat = self.flat;
        let place = self.blocks.place_of(block);
        let (ops, Some(native)) = self.blocks.with_native(block) else { return };
        let Some(at) = native.zone.next(LARGEST + DATA) else { return };
        let Some(data) = native.zone.data(2 * translate::WAY) else { return };
        let made = native.translator.block(ops, native.heads[block as usize].plain, &mut native.pairs, block, Places { exits: data, flat, here: at, place, ..native.at });
        if native.translator.asm().len() > LARGEST {
            return;
        }
        let Some(at) = native.zone.put(native.translator.asm()) else { return };
        let head = &mut native.heads[block as usize];
        (head.entry, head.chained, head.flat) = (at + 4 * made.entry, at + 4 * made.chained, flat);
        head.left = OTHERS;
        ops[0].run.set(translated::<B>);
    }
}

/// The first instruction of a block that has no code yet.
fn warm<B: Bus>(c: &mut Cpu<B>, o: Step<B>) -> Done {
    let block = c.current_block();
    let head = c.blocks.head(block)?;
    if head.left > 1 {
        head.left -= 1;
        let plain = head.plain;
        return plain(c, o);
    }
    // If it can't be translated, another try is far away.
    head.left = u16::MAX;
    let plain = head.plain;
    c.translate_block(block);
    if c.blocks.head(block).is_some_and(|h| h.entry != 0) { translated(c, o) } else { plain(c, o) }
}

/// The same with code: runs it, and all that it goes on to.
fn translated<B: Bus>(c: &mut Cpu<B>, o: Step<B>) -> Done {
    let block = c.current_block();
    let flat = c.flat;
    if let Some(head) = c.blocks.head(block)
        && head.flat & !flat != 0
    {
        let plain = head.plain;
        head.left -= 1;
        if head.left == 0 {
            c.blocks.give_up_code(block);
        }
        return plain(c, o);
    }
    let user = c.user;
    let (enter, entry) = c.blocks.ways(block);
    let (mem, pages) = (c.mem.as_mut_ptr(), (&raw const c.tlb[user]).cast::<u8>());
    // SAFETY: code of this block that is still there (`ways`), made for this type of processor. It writes to the processor's fields as the
    // functions in ops.rs do, to `mem` where the table of pages says so, whose entries are only of pages inside of it, and calls the functions below.
    let back = unsafe {
        let enter = transmute::<usize, unsafe extern "C" fn(*mut Cpu<B>, usize, *mut u8, *const u8) -> Back>(enter);
        enter(c, entry, mem, pages)
    };
    let step = |at: u64| Step::at(at as usize as *const Op<B>);
    match back.what {
        RUN => step(back.at).go(c),
        PLAIN => {
            let o = step(back.at);
            c.blocks.plain(&o)(c, o)
        }
        FOLLOW => {
            // Near the end of its segment code comes here without having looked for a way.
            let (linear, from, has_way) = (c.linear(), c.current_block(), !c.near_end());
            match c.following() {
                Some(next) => {
                    let to = c.current_block();
                    if has_way {
                        c.blocks.go_on(back.at as usize, linear, c.flat, from, to);
                    }
                    next.go(c)
                }
                None => {
                    if c.count < c.chain
                        && let Some(to) = c.find(false)
                    {
                        // Not one of the last two: whoever comes here again finds it at once.
                        c.blocks.link(c.current_block(), linear, to);
                        if has_way {
                            c.blocks.go_on(back.at as usize, linear, c.flat, from, to);
                        }
                    }
                    Some(())
                }
            }
        }
        FAULT => ops::stop(c, step(back.at)),
        _ => {
            debug_assert_eq!(back.what, DONE);
            None
        }
    }
}

// What code calls.

/// Bits 0 to 31: what is there. Bit 32: an exception.
pub(crate) unsafe extern "C" fn load<B: Bus>(c: *mut Cpu<B>, offset: u32, how: u32) -> u64 {
    // SAFETY: `translated` has lent it to the code, which does nothing else meanwhile.
    let c = unsafe { &mut *c };
    let seg = how as u8 & 7;
    let v = match how >> 4 {
        0 => c.load::<0>(seg, offset),
        1 => c.load::<1>(seg, offset),
        _ => c.load::<2>(seg, offset),
    };
    v.map_or(1 << 32, |v| v as u64)
}

/// 0: done. 1: an exception. 2: done, and instructions have changed, perhaps those that run.
pub(crate) unsafe extern "C" fn store<B: Bus>(c: *mut Cpu<B>, offset: u32, how: u32, value: u32) -> u64 {
    // SAFETY: as above.
    let c = unsafe { &mut *c };
    let (seg, lost) = (how as u8 & 7, c.blocks.lost);
    let done = match how >> 4 {
        0 => c.store::<0>(seg, offset, value),
        1 => c.store::<1>(seg, offset, value),
        _ => c.store::<2>(seg, offset, value),
    };
    match done {
        None => 1,
        Some(()) if c.blocks.lost != lost => 2,
        Some(()) => 0,
    }
}

/// An instruction by itself.
pub(crate) fn pair<B: Bus>(o: &Op<B>, run: Run<B>) -> Pair<B> {
    fn enough<B: Bus>(_: &mut Cpu<B>, _: Step<B>) -> Done {
        Some(())
    }
    // Its function goes on to the next one: that is one that does nothing.
    [o.copy(run), o.copy(enough::<B>)]
}

/// The same for one that may have changed since.
pub(crate) unsafe extern "C" fn whole_anew<B: Bus>(c: *mut Cpu<B>, o: *const Op<B>) -> u64 {
    // SAFETY: as above, and it is an instruction of the block that runs, which stays where it is.
    let two = unsafe { pair(&*o, (*c).blocks.plain(&*o)) };
    // SAFETY: as here.
    unsafe { whole(c, two.as_ptr()) }
}

/// One instruction by its function, not the last of its block. Bit 0: the block is over, as after its function has said so. Bit 1: as above.
pub(crate) unsafe extern "C" fn whole<B: Bus>(c: *mut Cpu<B>, o: *const Op<B>) -> u64 {
    // SAFETY: as above; `o` is the first of a pair.
    let c = unsafe { &mut *c };
    let (lost, flat) = (c.blocks.lost, c.flat);
    let done = Step::at(o).go(c);
    match done {
        None => 1,
        Some(()) if c.blocks.lost != lost || c.flat != flat => 2,
        Some(()) => 0,
    }
}

impl<B: Bus> Native<B> {
    /// Of a block with code: the function of its first instruction.
    pub fn plain(&self, block: u32) -> Option<Run<B>> {
        self.heads.get(block as usize).filter(|h| h.entry != 0).map(|h| h.plain)
    }

    pub fn ways(&self, block: u32) -> (usize, usize) {
        (self.at.enter, self.heads[block as usize].entry)
    }

    /// Code that comes to its end at `way` goes on to this block next time: from a [`WAY`] if it is the same address and nothing has changed,
    /// or always, from a jump. Then the other one may take no more segments for flat ones than this. `whole`: it lies in one page.
    pub fn go_on(&mut self, way: usize, (linear, stamp): (u32, u32), flat: u32, from: u32, to: u32, whole: bool) {
        let Some((entry, chained, needs)) = self.heads.get(to as usize).map(|h| (h.entry, h.chained, h.flat)) else { return };
        if entry == 0 {
        } else if self.zone.is_data(way) {
            if needs & !flat == 0 {
                self.zone.set(way + 8, chained as u64);
                self.zone.set(way, linear as u64 | (stamp as u64) << 32);
            }
        } else if whole && self.heads.get(from as usize).is_some_and(|h| h.entry != 0 && needs & !h.flat == 0) {
            self.zone.jump(way, chained);
            self.jumps += 1;
        }
    }

    /// The zone is full: all code goes, the blocks stay. Those that are used come back soon.
    pub fn drop_code(&mut self, first: impl Fn(usize) -> Option<*const Op<B>>) {
        for (i, head) in self.heads.iter_mut().enumerate() {
            if core::mem::take(&mut head.entry) != 0
                && let Some(op) = first(i)
            {
                head.left = self.hot;
                // SAFETY: an instruction in the list, of a block that is still valid.
                unsafe { (*op).run.set(warm::<B>) };
            }
        }
        self.empty();
    }
}

const _: () = assert!(RUN == 0);
