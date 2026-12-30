//! What the graphics chip may see of the RAM while it works for an app: its own MMU, with a table of ours.
//!
//! One table for all of its 4 GB, four bytes for each page of 4 KB. Where an entry is 0 there is nothing for it. Registers and bits: Linux
//! `drivers/gpu/drm/v3d/v3d_mmu.c` and `v3d_regs.h`. Its caches lie before the MMU: they have to be empty whenever somebody else gets the chip.

use crate::{mmu, time};
use alloc::{vec, vec::Vec};
use core::ops::Range;
use core::ptr::{read_volatile, write_volatile};

const HUB: usize = 0xFEC0_0000;
const INTERRUPTS: usize = HUB + 0x50;
const INTERRUPTS_CLEAR: usize = HUB + 0x58;
const CACHE: usize = HUB + 0x1000;
const CACHE_ON: u32 = 1;
const CACHE_FLUSH: u32 = 1 << 1;
const CACHE_FLUSHING: u32 = 1 << 2;
const CONTROL: usize = HUB + 0x1200;
const ON: u32 = 1;
const FORGET: u32 = 1 << 2;
const FORGETTING: u32 = 1 << 7;
/// An access that the table doesn't allow ends there, and is noted: beyond the end of the table, to a page that isn't there, a write to one that
/// can only be read.
const STRICT: u32 = END_ABORT | END_NOTED | MISSING_CHECKED | MISSING_ABORT | MISSING_NOTED | WRITE_ABORT | WRITE_NOTED;
const END_ABORT: u32 = 1 << 26;
const END_NOTED: u32 = 1 << 25;
const MISSING_CHECKED: u32 = 1 << 16;
const MISSING_ABORT: u32 = 1 << 19;
const MISSING_NOTED: u32 = 1 << 18;
const WRITE_ABORT: u32 = 1 << 11;
const WRITE_NOTED: u32 = 1 << 10;
/// In `INTERRUPTS`, whether or not anybody listens.
const VIOLATIONS: u32 = 0b111 << 3;
const TABLE: usize = HUB + 0x1204;
const VIOLATION_BY: usize = HUB + 0x122C;
/// Where such an access goes instead.
const NOWHERE: usize = HUB + 0x1230;
const NOWHERE_ON: u32 = 1 << 31;
const VIOLATION_AT: usize = HUB + 0x1234;
const ABOUT: usize = HUB + 0x1238;

const PAGE: usize = 4096;
const VALID: u32 = 1 << 28;
const WRITEABLE: u32 = 1 << 29;
/// All entries of 64 KB or 1 MB that lie together say so.
const LARGE: [(usize, u32); 3] = [(1 << 20, 1 << 31), (64 << 10, 1 << 30), (PAGE, 0)];

fn read(address: usize) -> u32 {
    // SAFETY: only while the chip has its power: `v3d.rs` calls this.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read. What was written to RAM before is there first.
    unsafe {
        core::arch::asm!("dsb sy", options(nostack));
        write_volatile(address as *mut u32, value);
    }
}

fn wait(mut done: impl FnMut() -> bool) -> bool {
    let end = time::micros() + 10_000;
    while !done() {
        if time::micros() > end {
            return false;
        }
    }
    true
}

/// An access that wasn't allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Violation {
    pub at: u32,
    /// The part of the chip that wanted it.
    pub by: &'static str,
    pub number: u32,
    /// Bits: beyond the end, a page that isn't there, a write to one that can only be read.
    pub kind: u32,
}

pub struct Map {
    /// 4 MB from the first whole page on, and that page behind them where forbidden accesses go.
    memory: Vec<u32>,
    first: usize,
}

const ENTRIES: usize = 1 << 20;

impl Map {
    /// With nothing in it.
    pub fn new() -> Self {
        let memory = vec![0u32; ENTRIES + 2 * PAGE / 4];
        let first = (memory.as_ptr() as usize).next_multiple_of(PAGE) - memory.as_ptr() as usize;
        let map = Self { memory, first: first / 4 };
        mmu::clean(map.address(), ENTRIES * 4 + PAGE);
        map
    }

    fn address(&self) -> usize {
        self.memory.as_ptr() as usize + self.first * 4
    }

    /// The chip sees this RAM from `at` on. Whole pages, all below 4 GB.
    pub fn open(&mut self, at: usize, ram: Range<usize>, writeable: bool) {
        assert!([at, ram.start, ram.end].iter().all(|n| n.is_multiple_of(PAGE)) && ram.end <= 1 << 32 && at + ram.len() <= 1 << 32);
        let rights = VALID | if writeable { WRITEABLE } else { 0 };
        let entries = &mut self.memory[self.first..self.first + ENTRIES];
        let mut done = 0;
        while done < ram.len() {
            let (to, from) = (at + done, ram.start + done);
            let fits = |size: usize| to.is_multiple_of(size) && from.is_multiple_of(size) && ram.len() - done >= size;
            let (size, bit) = LARGE.into_iter().find(|(size, _)| fits(*size)).unwrap_or((PAGE, 0));
            for n in 0..size / PAGE {
                entries[to / PAGE + n] = (from / PAGE + n) as u32 | rights | bit;
            }
            done += size;
        }
        mmu::clean(self.address() + at / PAGE * 4, ram.len() / PAGE * 4);
    }

    /// From here on the chip only sees this. False: it doesn't answer. It must not be at work.
    pub fn enter(&self) -> bool {
        write(TABLE, (self.address() / PAGE) as u32);
        write(CONTROL, ON | STRICT);
        write(NOWHERE, ((self.address() + ENTRIES * 4) / PAGE) as u32 | NOWHERE_ON);
        write(INTERRUPTS_CLEAR, VIOLATIONS);
        write(CACHE, CACHE_ON | CACHE_FLUSH);
        wait(|| read(CACHE) & CACHE_FLUSHING == 0) && {
            write(CONTROL, read(CONTROL) | FORGET);
            wait(|| read(CONTROL) & FORGETTING == 0)
        }
    }
}

/// The chip sees all RAM where it is. It must not be at work.
pub fn leave() {
    write(CONTROL, 0);
    write(CACHE, 0);
}

/// What was forbidden since `enter` or the last question.
pub fn violation() -> Option<Violation> {
    let kind = read(INTERRUPTS) & VIOLATIONS;
    if kind == 0 {
        return None;
    }
    // Addresses are noted in units of what the chip could address at most.
    let wide = (read(ABOUT) >> 4 & 15) + 30;
    let (number, at) = (read(VIOLATION_BY) & 0xFF, read(VIOLATION_AT));
    let by = match number {
        0x00..0x20 => "L2T",
        0x20 => "PTB",
        0x40 => "PSE",
        0x60..0x80 => "TLB",
        0x80..0x88 => "CLE",
        0xC0..0xE0 => "MMU",
        _ => "?",
    };
    write(CONTROL, read(CONTROL));
    write(INTERRUPTS_CLEAR, kind);
    Some(Violation { at: at << wide.saturating_sub(32u32), by, number, kind: kind >> 3 })
}

/// For the log.
#[cfg(feature = "film-test")]
pub fn about() -> u32 {
    read(ABOUT)
}
