//! An Intel 486 for the PC: real, protected and virtual 8086 mode, paging, tasks. Plain computation: no clock, no files; the same input always
//! gives the same.
//!
//! Instructions are decoded once, in blocks up to the next jump ([`blocks`]), and each one goes straight on to the next. What a block is
//! depends only on where it begins, never on what was decoded before: interrupts come between blocks, so a machine that goes on from a
//! state does the same as the one it was taken from. Time is the number of instructions ([`Cpu::count`]).
//!
//! The processor knows the rest of the PC as a [`Bus`], and all memory as one piece, [`Cpu::mem`].
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod alu;
mod blocks;
mod bytes;
mod decode;
pub mod flags;
pub mod float;
mod fpu;
pub mod keep;
mod memory;
mod native;
mod ops;
mod segments;
mod strings;
mod system;
mod tasks;
mod translate;
mod waiting;

use alloc::{vec, vec::Vec};

pub use luneo_beam_jit::Zone;
pub use luneo_beam_keep::kept;

pub use memory::Map;
pub use segments::{CS, DS, ES, FS, GS, SS, Segment};

use blocks::Blocks;
use keep::{KeepAll, Keeper};
use memory::Entry;

/// Memory of a graphics card where a byte goes to the same place in several planes: at physical address `first` + n, for n below `len`, it is
/// put into those of the four bytes at `to` + 4 n of [`Cpu::mem`] that `mask` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Planes {
    pub first: u32,
    pub len: u32,
    pub to: u32,
    pub mask: u32,
    /// What 1 or 2 bytes cost; 4 are twice as much.
    pub wait: u32,
}

/// What is around the processor.
pub trait Bus: Sized {
    /// What is at this page (4 KB) of the physical addresses. After a change: [`Cpu::remap`].
    fn map(&self, page: u32) -> Map;
    /// Memory that isn't plain, `size` 0 to 2 for 1, 2 or 4 bytes, never over the end of a page. `now` is [`Cpu::count`]: what lets
    /// the processor wait adds to it.
    fn read(&mut self, mem: &mut [u8], at: u32, size: u8, now: &mut u64) -> u32;
    fn write(&mut self, mem: &mut [u8], at: u32, size: u8, value: u32, now: &mut u64);
    fn input(&mut self, port: u16, size: u8, now: &mut u64) -> u32;
    /// Reading this port does nothing, and gives the same until something is written or [`Cpu::run`] is over.
    fn is_steady(&self, _port: u16) -> bool {
        false
    }
    /// For so long after `now` reading a byte from this port again gives the same, and does nothing else. 0: who knows.
    fn steady_for(&self, _port: u16, _now: u64) -> u64 {
        0
    }
    /// How writes to the memory of a graphics card can be done without asking for each one. Asked again after every output.
    fn planes(&self) -> Option<Planes> {
        None
    }
    /// True: the processor comes back from [`Cpu::run`], as somebody has to look at the devices now. `mem` is there for a graphics card that draws.
    fn output(&mut self, mem: &mut [u8], port: u16, size: u8, value: u32, now: &mut u64) -> bool;
    /// The number of the interrupt that is asked for by [`Cpu::intr`].
    fn acknowledge(&mut self) -> u8;
}

/// `None`: the instruction isn't done, or it is and the block ends here. `Cpu::fault` says which.
type Done = Option<()>;

/// An exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    vector: u8,
    code: Option<u16>,
}

/// EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI.
pub const ESP: usize = 4;

/// In this order: what is used all the time is near the beginning, where one instruction reaches it.
#[derive(Clone)]
#[repr(C)]
pub struct Cpu<B: Bus> {
    /// The eight registers; number 8 is always 0, for addresses without a base or index.
    pub r: [u32; 16],
    /// Of the block that runs.
    pub eip: u32,
    flags: flags::Flags,
    /// Which part of ESP counts.
    stack: u32,
    /// Where the entries of the current privilege begin.
    user: usize,
    pub(crate) seg: [Segment; 8],
    cpl: u8,
    /// All memory that the [`Map`] of the bus points into: RAM, ROM, that of the graphics card.
    pub mem: Vec<u8>,
    /// Instructions so far. The only clock.
    pub count: u64,
    until: u64,
    /// Blocks go on to the next one by themselves while `count` is less than this: `until`, or 0 if somebody has to look around after each.
    chain: u64,
    planes: Planes,
    /// A bit for each segment that is all of the 4 GB: for these nothing has to be added or compared.
    flat: u32,
    /// Something else than memory was asked or changed.
    touched: bool,
    /// The line of the interrupt controller.
    pub intr: bool,
    /// No interrupt before the next instruction is done: after STI and a load of SS.
    shadow: bool,
    pub halted: bool,
    /// It has given up after three faults in a row: the PC resets then.
    pub shut_down: bool,
    /// The bus was written to: whoever runs the processor wants to know.
    away: bool,
    fault: Option<Fault>,
    /// How far the end of the instruction that ended a block early is behind its beginning.
    back: u32,
    /// A task was changed: a fault from then on belongs to the new one, which hasn't begun.
    switched: bool,
    /// No single step after this instruction.
    quiet: bool,
    pub cr0: u32,
    pub cr2: u32,
    pub cr3: u32,
    pub dr: [u32; 8],
    tr: [u32; 8],
    gdt: (u32, u32),
    idt: (u32, u32),
    ldt: Segment,
    task: Segment,
    /// Of 32 bits.
    task_is_wide: bool,
    a20: u32,
    pub fpu: fpu::Fpu,
    /// The coprocessor asks for an interrupt (13 of a PC): whoever answers it takes this back.
    pub fpu_error: bool,
    pub(crate) blocks: Blocks<B>,
    tlb: [Entry; memory::ENTRIES],
    /// Descriptors that were loaded a moment ago.
    loaded: [segments::Loaded; segments::LOADED],
    /// Every write is noted, to find out whether a program only waits.
    watching: bool,
    patience: waiting::Patience,
    pub bus: B,
}

pub const PE: u32 = 1;
const MP: u32 = 2;
const EM: u32 = 4;
const TS: u32 = 8;
const NE: u32 = 0x20;
const WP: u32 = 1 << 16;
pub const PG: u32 = 1 << 31;

impl<B: Bus> Cpu<B> {
    /// Switched on. `mem` is as it will stay.
    pub fn new(bus: B, mem: Vec<u8>) -> Self {
        let pages = mem.len() >> 12;
        let mut cpu = Self {
            r: [0; 16],
            eip: 0,
            flags: Default::default(),
            seg: [Segment::default(); 8],
            stack: 0xFFFF,
            user: 0,
            cpl: 0,
            tlb: [Entry::NONE; memory::ENTRIES],
            count: 0,
            until: 0,
            chain: 0,
            planes: Planes::default(),
            flat: 0,
            intr: false,
            shadow: false,
            halted: false,
            shut_down: false,
            away: false,
            fault: None,
            back: 0,
            switched: false,
            quiet: false,
            cr0: 0,
            cr2: 0,
            cr3: 0,
            dr: [0; 8],
            tr: [0; 8],
            gdt: (0, 0xFFFF),
            idt: (0, 0x3FF),
            ldt: Segment::default(),
            task: Segment::default(),
            task_is_wide: true,
            a20: !0,
            fpu: Default::default(),
            fpu_error: false,
            blocks: Blocks::new(pages),
            loaded: Default::default(),
            watching: false,
            touched: false,
            patience: Default::default(),
            mem,
            bus,
        };
        cpu.reset();
        cpu
    }

    /// The line or the keyboard's reset: memory stays.
    pub fn reset(&mut self) {
        self.wake_for_good();
        self.r = [0; 16];
        // A 486 DX2.
        self.r[2] = 0x432;
        self.eip = 0xFFF0;
        self.flags.set(0);
        self.seg = [Segment::real(0); 8];
        self.seg[CS] = Segment { base: 0xFFFF_0000, ..Segment::real(0xF000) };
        (self.stack, self.user, self.cpl) = (0xFFFF, 0, 0);
        (self.intr, self.shadow, self.halted, self.shut_down, self.away, self.fault) = (false, false, false, false, false, None);
        // Caches off, extension type.
        (self.cr0, self.cr2, self.cr3) = (0x6000_0010, 0, 0);
        (self.dr, self.tr) = ([0, 0, 0, 0, 0, 0, 0xFFFF_0FF0, 0], [0; 8]);
        (self.gdt, self.idt) = ((0, 0xFFFF), (0, 0x3FF));
        (self.ldt, self.task) = (Segment::default(), Segment::default());
        (self.fpu, self.fpu_error) = (Default::default(), false);
        self.blocks.clear();
        self.remap();
    }

    /// The bus has other memory at some page than before.
    pub fn remap(&mut self) {
        self.tlb = [Entry::NONE; memory::ENTRIES];
        self.blocks.unlink();
        self.see_planes();
        self.see_flat();
    }

    /// In real mode segments change all the time, and code doesn't look at more than their base then.
    pub(crate) fn see_flat(&mut self) {
        self.flat = if self.protected() { (0..6).map(|i| (self.is_flat(i) as u32) << i).sum() } else { 0 };
        self.see_mode();
    }

    /// Only this one has changed.
    #[inline(always)]
    pub(crate) fn see_flat_one(&mut self, i: usize) {
        if self.protected() {
            self.flat = self.flat & !(1 << i) | (self.is_flat(i) as u32) << i;
        }
        self.see_mode();
    }

    #[inline(always)]
    fn is_flat(&self, i: usize) -> bool {
        let s = &self.seg[i];
        // CS is only read, all others may be written, too.
        s.base == 0 && s.limit == !0 && s.readable == !0 - 2 && if i == CS { s.is_code() } else { s.writable == s.readable }
    }

    #[inline(always)]
    fn see_mode(&mut self) {
        self.blocks.set_mode(self.flat | (self.seg[CS].big() as u32) << 6);
    }

    /// Only where addresses are what they are on the bus.
    fn see_planes(&mut self) {
        let fits = |p: &Planes| p.to as usize + 4 * p.len as usize <= self.mem.len();
        self.planes = if self.cr0 & PG == 0 { self.bus.planes().filter(fits).unwrap_or_default() } else { Planes::default() };
    }

    pub fn set_a20(&mut self, on: bool) {
        let mask = if on { !0 } else { !(1 << 20) };
        if self.a20 != mask {
            self.a20 = mask;
            self.remap();
        }
    }

    pub fn eflags(&self) -> u32 {
        self.flags.get()
    }

    pub fn set_eflags(&mut self, value: u32) {
        self.flags.set(value);
    }

    pub fn selector(&self, segment: usize) -> u16 {
        self.seg[segment & 7].selector
    }

    /// Goes to an address of real mode, as a boot loader is started.
    pub fn set_real(&mut self, segment: usize, selector: u16) {
        self.seg[segment & 7] = Segment::real(selector);
    }

    /// Runs until `count` is at least `until`, or a port that was written to says so. Interrupts are looked for before every block.
    pub fn run(&mut self, until: u64) {
        (self.until, self.away) = (until, false);
        self.see_planes();
        if self.naps() || self.sleeps() {
            return;
        }
        self.wait();
        while self.turn::<false>() {}
    }

    /// Up to the next thing that has to be looked at, or with ONE only a block. False: `run` is over.
    fn turn<const ONE: bool>(&mut self) -> bool {
        if self.shut_down || self.away {
            return false;
        }
        if self.intr && !self.shadow && self.flags.interrupts() {
            self.halted = false;
            self.touched = true;
            let vector = self.bus.acknowledge();
            self.intr = false;
            self.interrupt(vector, None, false);
            return true;
        }
        if self.count >= self.until {
            return false;
        }
        if self.halted {
            self.count = self.until;
            return false;
        }
        self.go::<ONE>();
        true
    }

    /// All but the memory and the bus, between two calls of [`Cpu::run`]. What is only remembered to be quicker is forgotten here, in the one
    /// that is kept as well: so both do the same from now on.
    pub fn keep_state(&mut self, k: &mut Keeper) {
        self.wake_for_good();
        let Self {
            seg, r, eip, flags, stack, user, cpl, mem: _, count, until, chain: _, planes: _, flat: _, intr, shadow, halted, shut_down, away, fault, back, switched, quiet, cr0, cr2, cr3, dr, tr, gdt, idt, ldt, task,
            task_is_wide, a20, fpu, fpu_error, blocks: _, tlb: _, loaded: _, watching: _, touched: _, patience: _, bus: _,
        } = self;
        k.refuse_if(fault.is_some());
        (seg, r, eip, flags, stack).keep_all(k);
        (user, cpl, count, until, intr).keep_all(k);
        (shadow, halted, shut_down, away, back).keep_all(k);
        (switched, quiet, cr0, cr2, cr3).keep_all(k);
        (dr, tr, gdt, idt, ldt).keep_all(k);
        (task, task_is_wide, a20, fpu, fpu_error).keep_all(k);
        k.refuse_if(self.user != 0 && self.user != memory::USER || self.cpl > 3 || self.fpu.is_impossible());
        // A register that is always 0.
        self.r[8..].fill(0);
        if k.is_reading() {
            self.blocks.clear();
        }
        self.remap();
    }

    /// From block to block, until something has to be looked at.
    fn go<const ONE: bool>(&mut self) {
        // An interrupt comes between two blocks: only if one waits already, the next instruction has to be alone.
        let single = self.shadow && self.intr || self.flags.trap() || self.near_end();
        self.shadow = false;
        let trap = self.flags.trap();
        let Some(mut at) = self.find(single) else { return self.no_code() };
        // An interrupt that isn't allowed can wait: `see_interrupts` tells when it is.
        self.chain = if ONE || single { 0 } else { self.until };
        loop {
            if self.run_block(at).is_none() {
                if self.fault.is_some() {
                    return self.trouble();
                }
                // An INT has taken the flag away before it could trap.
                if !core::mem::take(&mut self.quiet) && trap {
                    self.debug_trap();
                }
                return;
            }
            if single {
                if trap {
                    self.debug_trap();
                }
                return;
            }
            if ONE || self.count >= self.until || self.intr && self.flags.interrupts() || self.near_end() {
                return;
            }
            at = self.current_block();
            let linear = self.seg[CS].base.wrapping_add(self.eip);
            at = match self.blocks.linked(at, linear) {
                Some(next) => next,
                None => match self.find(false) {
                    Some(next) => {
                        self.blocks.link(at, linear, next);
                        next
                    }
                    None => return self.no_code(),
                },
            };
        }
    }

    /// The flag may be set now. Whoever sets it and ends the run of blocks anyway, as STI does, needn't say so.
    pub(crate) fn see_interrupts(&mut self) {
        if self.intr {
            self.chain = 0;
        }
    }

    fn debug_trap(&mut self) {
        self.dr[6] |= 1 << 14;
        self.halted = false;
        self.interrupt(1, None, false);
    }

    /// Something couldn't be done: its exception, and if that isn't possible either the next worse one.
    #[cold]
    fn trouble(&mut self) {
        self.eip = self.eip.wrapping_add(self.back);
        self.back = 0;
        if let Some(fault) = self.fault.take() {
            self.raise(fault);
        }
    }

    /// There is no instruction to run. That takes time as well: else a handler without code would hold the clock forever.
    #[cold]
    fn no_code(&mut self) {
        self.count += 1;
        self.trouble();
    }

    fn raise(&mut self, fault: Fault) {
        // Both of a kind that can't follow each other: divide, 10 to 13, page.
        let heavy = |v: u8| matches!(v, 0 | 10..=13);
        if self.deliver(fault.vector, fault.code, false).is_some() {
            return;
        }
        let Some(next) = self.fault.take() else { return };
        let double = heavy(fault.vector) && heavy(next.vector) || fault.vector == 14 && (heavy(next.vector) || next.vector == 14);
        if fault.vector == 8 {
            self.shut_down = true;
        } else if double {
            self.raise(Fault { vector: 8, code: Some(0) });
        } else {
            self.raise(next);
        }
    }

    fn interrupt(&mut self, vector: u8, code: Option<u16>, soft: bool) {
        self.back = 0;
        if self.deliver(vector, code, soft).is_none() {
            self.trouble();
        }
    }

    /// An exception of the instruction that runs.
    #[cold]
    #[inline(never)]
    fn fail<T>(&mut self, vector: u8, code: Option<u16>) -> Option<T> {
        self.fault = Some(Fault { vector, code });
        None
    }

    /// General protection.
    fn gp<T>(&mut self, code: u16) -> Option<T> {
        self.fail(13, Some(code))
    }

    fn undefined<T>(&mut self) -> Option<T> {
        self.fail(6, None)
    }

    fn protected(&self) -> bool {
        self.cr0 & PE != 0
    }

    fn virtual_8086(&self) -> bool {
        self.flags.vm()
    }

    /// Protected mode with descriptors.
    fn descriptors(&self) -> bool {
        self.protected() && !self.virtual_8086()
    }
}

/// Some memory of plain bytes.
pub fn memory(size: usize) -> Vec<u8> {
    vec![0; size]
}
