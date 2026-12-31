//! A Motorola 68040 for the Macintosh: all its instructions, exceptions with their stack frames, the MMU, and the FPU as far as it is in
//! hardware ([`fpu`]). Plain computation: no clock, no files; the same input always gives the same.
//!
//! Instructions are decoded once, in blocks up to the next jump ([`blocks`]). What a block is depends only on where it begins, never on what
//! was decoded before; interrupts come between blocks. Time is the number of instructions ([`Cpu::count`]).
//!
//! An instruction that can't be done, because a page isn't there or a device doesn't answer, leaves all registers as they were, and is done
//! again from its beginning after the exception. The real one keeps writes that are still to be done in the stack frame instead
//! ("write-backs"); here none is ever pending, which is one of the cases that every handler has to know.
//!
//! The processor knows the rest of the computer as a [`Bus`], and all memory as one piece, [`Cpu::mem`], as the bytes lie in a Macintosh:
//! the highest one first.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod bits;
mod blocks;
mod decode;
mod exceptions;
pub mod float;
mod floating;
pub mod fpu;
mod memory;
mod native;
mod ops;
mod rare;
mod state;
mod system;
mod translate;

use alloc::vec::Vec;

pub use luneo_beam_jit::Zone;
pub use memory::Map;

use blocks::Blocks;
use exceptions::Fault;
use memory::Entry;
use native::Back;

/// What is around the processor.
pub trait Bus: Sized {
    /// What is at this page (4 KB) of the physical addresses. After a change: [`Cpu::remap`].
    fn map(&self, page: u32) -> Map;
    /// Memory that isn't plain, `size` 0 to 2 for 1, 2 or 4 bytes, at a multiple of its size. `now` is [`Cpu::count`]: what lets the
    /// processor wait adds to it. `None`: nobody answers, a bus error.
    fn read(&mut self, mem: &mut [u8], at: u32, size: u8, now: &mut u64) -> Option<u32>;
    fn write(&mut self, mem: &mut [u8], at: u32, size: u8, value: u32, now: &mut u64) -> Option<()>;
    /// After an access to a device: what it has changed for the processor.
    fn after(&mut self) -> After;
    /// The number of the exception for an interrupt of this level, 1 to 7. That of a Macintosh is always this one.
    fn acknowledge(&mut self, level: u8) -> u8 {
        24 + level
    }
    /// The RESET instruction.
    fn reset(&mut self) {}
}

/// See [`Bus::after`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct After {
    /// The level at the interrupt pins, 0 to 7.
    pub level: u8,
    /// The processor comes back from [`Cpu::run`], as somebody has to look at the devices now.
    pub away: bool,
}

/// `None`: the instruction isn't done, and `Cpu::fault` says why.
type Done<T = ()> = Option<T>;

/// Of [`Cpu::r`]: the stack pointer in use.
pub const A7: usize = 15;
/// Where the block that runs begins.
const PC: usize = 16;
/// Always 0, for addresses without a base or an index.
const ZERO: usize = 17;

/// The condition codes, each as it falls off when a result is calculated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
struct Flags {
    /// Bit 31.
    n: u32,
    /// Set if this is 0.
    z: u32,
    /// Bit 31.
    v: u32,
    /// 0 or 1.
    c: u32,
    x: u32,
}

/// Of the status register.
const S: u16 = 1 << 13;
const M: u16 = 1 << 12;

/// Translated code reaches the first fields with the numbers in its instructions: they stay in front.
#[derive(Clone)]
#[repr(C)]
pub struct Cpu<B: Bus> {
    /// D0 to D7, A0 to A7, and a few more for addresses.
    r: [u32; 32],
    f: Flags,
    /// Where the entries of the current privilege begin.
    user: usize,
    /// Somebody has to look around after this instruction, before the next one of the block: code was written, a device was asked.
    stop: bool,
    /// All memory that the [`Map`] of the bus points into: RAM, ROM, that of the graphics card.
    pub mem: Vec<u8>,
    /// Instructions so far. The only clock.
    pub count: u64,
    until: u64,
    /// For translated code: see `stamp_now`.
    stamp: u64,
    /// The upper byte of the status register.
    sr: u16,
    /// The stack pointers that aren't in use: of the user, for interrupts, of the master.
    stacks: [u32; 3],
    pub vbr: u32,
    sfc: u32,
    dfc: u32,
    cacr: u32,
    mmu: memory::Mmu,
    level: u8,
    /// Level 7 has come and nobody has looked yet: that one can't be forbidden.
    nmi: bool,
    /// STOP: only an interrupt goes on.
    stopped: bool,
    /// An exception while it dealt with one: only a reset helps.
    halted: bool,
    away: bool,
    /// See [`Cpu::step`].
    single: bool,
    fault: Fault,
    pub fpu: fpu::Fpu,
    tlb: Vec<Entry>,
    /// Where something was decoded from, and what was written there since.
    code: blocks::Code,
    blocks: Blocks<B>,
    pub bus: B,
}

impl<B: Bus> Cpu<B> {
    /// Switched on, but not yet begun: see [`Cpu::reset`]. `mem` is as large as it will stay.
    pub fn new(bus: B, mem: Vec<u8>) -> Self {
        Self {
            r: [0; 32],
            f: Flags { z: 1, ..Flags::default() },
            user: 0,
            stop: false,
            count: 0,
            until: 0,
            stamp: 0,
            sr: S | 0x700,
            stacks: [0; 3],
            vbr: 0,
            sfc: 0,
            dfc: 0,
            cacr: 0,
            mmu: memory::Mmu::default(),
            level: 0,
            nmi: false,
            stopped: false,
            halted: false,
            away: false,
            single: false,
            fault: Fault::None,
            fpu: fpu::Fpu::default(),
            tlb: (0..memory::ENTRIES).map(Entry::none).collect(),
            code: blocks::Code::new(mem.len()),
            blocks: Blocks::default(),
            mem,
            bus,
        }
    }

    /// The line, or switched on: begins where the first two long words say. Memory and the registers stay.
    pub fn reset(&mut self) {
        self.set_sr(0x2700 | self.ccr());
        (self.stopped, self.halted, self.away, self.nmi) = (false, false, false, false);
        (self.vbr, self.cacr) = (0, 0);
        self.mmu.reset();
        self.fpu = fpu::Fpu::default();
        self.remap();
        let begin = |c: &mut Self| {
            c.r[A7] = c.load::<2>(0)?;
            c.r[PC] = c.load::<2>(4)?;
            Some(())
        };
        self.halted = begin(self).is_none() || self.r[PC] & 1 != 0;
        self.fault = Fault::None;
    }

    /// The bus has other memory at some page than before.
    pub fn remap(&mut self) {
        Entry::clear(&mut self.tlb);
        self.code.new_epoch();
    }

    pub fn d(&self, n: usize) -> u32 {
        self.r[n & 7]
    }

    pub fn a(&self, n: usize) -> u32 {
        self.r[8 + (n & 7)]
    }

    pub fn set_d(&mut self, n: usize, value: u32) {
        self.r[n & 7] = value;
    }

    pub fn set_a(&mut self, n: usize, value: u32) {
        self.r[8 + (n & 7)] = value;
    }

    /// Between two calls of [`Cpu::run`]: the instruction to be done next.
    pub fn pc(&self) -> u32 {
        self.r[PC]
    }

    pub fn set_pc(&mut self, at: u32) {
        self.r[PC] = at;
    }

    fn ccr(&self) -> u16 {
        let f = &self.f;
        (f.x << 4 | f.n >> 31 << 3 | ((f.z == 0) as u32) << 2 | f.v >> 31 << 1 | f.c) as u16
    }

    fn set_ccr(&mut self, ccr: u16) {
        let bit = |n: u32| (ccr >> n & 1) as u32;
        self.f = Flags { x: bit(4), n: bit(3) << 31, z: 1 - bit(2), v: bit(1) << 31, c: bit(0) };
    }

    pub fn sr(&self) -> u16 {
        self.sr | self.ccr()
    }

    /// Which of `stacks` belongs to a status register.
    fn stack_of(sr: u16) -> usize {
        match (sr & S != 0, sr & M != 0) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        }
    }

    pub fn set_sr(&mut self, sr: u16) {
        self.set_ccr(sr);
        self.set_system(sr);
    }

    /// Its upper byte.
    fn set_system(&mut self, sr: u16) {
        self.stacks[Self::stack_of(self.sr)] = self.r[A7];
        self.sr = sr & 0xF700;
        self.r[A7] = self.stacks[Self::stack_of(sr)];
        self.user = if sr & S == 0 { memory::USER } else { 0 };
    }

    fn is_supervisor(&self) -> bool {
        self.sr & S != 0
    }

    /// The level at the interrupt pins, 0 to 7.
    pub fn set_level(&mut self, level: u8) {
        self.nmi |= level == 7 && self.level != 7;
        self.level = level & 7;
    }

    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// It waits for an interrupt.
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Runs until `count` is at least `until`, or the bus says so. Interrupts are looked for before every block.
    pub fn run(&mut self, until: u64) {
        (self.until, self.away) = (until, false);
        // The instructions that run are in there, and mustn't change while they do: this way the compiler sees to it.
        let mut blocks = core::mem::take(&mut self.blocks);
        while self.turn(&mut blocks) {}
        self.blocks = blocks;
    }

    /// One instruction, or one exception.
    pub fn step(&mut self) {
        self.single = true;
        self.run(self.count + 1);
        self.single = false;
    }

    /// Up to the next thing that has to be looked at. False: `run` is over.
    fn turn(&mut self, blocks: &mut Blocks<B>) -> bool {
        self.see_writes(blocks);
        if self.away {
            return false;
        }
        if self.halted {
            self.count = self.count.max(self.until);
            return false;
        }
        if self.interrupts() {
            self.interrupt();
            return true;
        }
        if self.count >= self.until {
            return false;
        }
        if self.stopped {
            self.count = self.until;
            return false;
        }
        self.go(blocks);
        true
    }

    fn interrupts(&self) -> bool {
        self.level as u16 > self.sr >> 8 & 7 || self.nmi
    }

    /// From block to block, until something has to be looked at.
    fn go(&mut self, blocks: &mut Blocks<B>) {
        let trace = self.sr >> 14;
        // Whatever an exception has written into the program was looked at just now.
        self.stop = false;
        let Some(mut at) = self.find(blocks, trace != 0 || self.single) else {
            // That takes time as well: else a handler without code would hold the clock forever.
            self.count += 1;
            return self.trouble(self.r[PC]);
        };
        loop {
            // The instruction where the interpreter begins, and what is known of that one already.
            let (mut first, mut said) = (0, None);
            if trace == 0
                && !self.single
                && let Some(Back { how, what }) = self.run_native(blocks, at)
            {
                match how {
                    translate::OVER => return,
                    translate::FOLLOW if self.count >= self.until => return,
                    translate::FOLLOW => {
                        let (site, age) = (what as usize, blocks.age());
                        // As below: it is found out again.
                        let Some(next) = self.find(blocks, false) else {
                            self.fault = Fault::None;
                            return;
                        };
                        at = next;
                        if blocks.age() == age {
                            blocks.link_native(site, self.stamp_now(), self.r[PC], at);
                        }
                        continue;
                    }
                    how => {
                        (at, first) = blocks.whose(what as usize);
                        said = match how {
                            translate::PLAIN => None,
                            translate::FAULT => Some(None),
                            _ => Some(Some(())),
                        };
                    }
                }
            } else {
                self.count += blocks.enter(at).1.len() as u64;
            }
            let (block, ops) = blocks.enter(at);
            let begin = self.r[PC];
            for (i, op) in ops.iter().enumerate().skip(first) {
                let done = said.take().unwrap_or_else(|| (op.run)(self, op));
                if done.is_some() && !self.stop {
                    continue;
                }
                self.count -= (ops.len() - 1 - i) as u64;
                if done.is_none() {
                    self.stop = false;
                    return self.trouble(self.r[PC].wrapping_add(op.at as u32));
                }
                if i + 1 < ops.len() {
                    self.stop = false;
                    self.r[PC] = self.r[PC].wrapping_add(op.next as u32);
                    return;
                }
            }
            if !block.jumps {
                self.r[PC] = begin.wrapping_add(block.len as u32);
            }
            if trace != 0 {
                self.stop = false;
                return self.trace(trace, &ops[0], begin, begin.wrapping_add(block.len as u32));
            }
            if core::mem::take(&mut self.stop) || block.looks || self.single || self.count >= self.until {
                return;
            }
            let pc = self.r[PC];
            at = match blocks.linked(at, pc, self.code.epoch) {
                Some(next) => next,
                None => match self.find(blocks, false) {
                    Some(next) => {
                        blocks.link(at, pc, next, self.code.epoch);
                        next
                    }
                    // Found out again, and dealt with, in the next turn.
                    None => {
                        self.fault = Fault::None;
                        return;
                    }
                },
            };
        }
    }
}
