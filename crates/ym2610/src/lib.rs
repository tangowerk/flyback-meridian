//! The YM2610 as its manual and the measurements of others describe it: four FM channels of four operators, three square waves with noise and an
//! envelope, six channels of short samples at 18.5 kHz and one of long ones at any speed. It makes one sample for 144 of its clocks, 55,555 a
//! second with 8 MHz, and all that it does lies on them: both timers, too, which count nothing else.
//!
//! The samples are in ROMs that it doesn't own: they are given with every step.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fm;
mod samples;
mod square;
pub mod state;
pub mod tables;

use fm::Fm;
use samples::{Long, Short};
use square::Square;

/// Clocks of the chip for one sample.
pub const CLOCKS: u32 = 144;

/// The timers' flags and what they are for.
#[derive(Clone, Default)]
pub struct Timers {
    /// Registers 24h to 27h.
    pub a: u16,
    pub b: u8,
    control: u8,
    /// Samples until they are over.
    left: [u32; 2],
    pub flags: u8,
}

kept!(Timers { a b control left flags });

impl Timers {
    fn length(&self, i: usize) -> u32 {
        if i == 0 { 1024 - self.a as u32 } else { (256 - self.b as u32) * 16 }
    }

    pub fn set_control(&mut self, v: u8) {
        for i in 0..2 {
            if v & !self.control & 1 << i != 0 {
                self.left[i] = self.length(i);
            }
        }
        self.flags &= !(v >> 4 & 3);
        self.control = v;
    }

    /// Whether the first one is over now.
    pub fn step(&mut self) -> bool {
        let mut first = false;
        for i in 0..2 {
            if self.control & 1 << i == 0 {
                continue;
            }
            self.left[i] -= 1;
            if self.left[i] == 0 {
                self.left[i] = self.length(i);
                self.flags |= self.control >> 2 & 1 << i;
                first |= i == 0;
            }
        }
        first
    }
}

#[derive(Clone)]
pub struct Ym2610 {
    fm: Fm,
    square: Square,
    short: Short,
    long: Long,
    timers: Timers,
    /// The register that is written next, of both halves.
    at: [u8; 2],
}

kept!(Ym2610 { fm square short long timers at });

impl Default for Ym2610 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2610 {
    pub fn new() -> Self {
        Self { fm: Fm::new(), square: Square::default(), short: Short::default(), long: Long::default(), timers: Timers::default(), at: [0; 2] }
    }

    /// One of its four addresses: register and value of the first half, then of the second one.
    pub fn write(&mut self, port: u8, v: u8) {
        let half = port as usize >> 1 & 1;
        if port & 1 == 0 {
            self.at[half] = v;
            return;
        }
        let at = self.at[half];
        match (half, at) {
            (0, 0x00..=0x0F) => self.square.write(at, v),
            (0, 0x10..=0x1B) => self.long.write(at - 0x10, v),
            (0, 0x1C) => {
                self.long.mask(v >> 7 != 0);
                self.short.mask(v & 0x3F);
            }
            (0, 0x24) => self.timers.a = self.timers.a & 3 | (v as u16) << 2,
            (0, 0x25) => self.timers.a = self.timers.a & !3 | v as u16 & 3,
            (0, 0x26) => self.timers.b = v,
            (0, 0x27) => {
                self.timers.set_control(v);
                self.fm.set_mode(v >> 6);
            }
            (0, 0x22) => self.fm.set_wobble(v),
            (0, 0x28) => self.fm.keys(v),
            (1, 0x00..=0x2F) => self.short.write(at, v),
            (_, 0x30..) => self.fm.write(half, at, v),
            _ => {}
        }
    }

    pub fn read(&self, port: u8) -> u8 {
        match port & 3 {
            0 => self.timers.flags,
            1 => self.square.read(self.at[0]),
            2 => self.short.over() | (self.long.over() as u8) << 7,
            _ => 0,
        }
    }

    /// Whether it asks for an interrupt.
    pub fn asks(&self) -> bool {
        self.timers.flags != 0
    }

    /// One sample, left and right, of about 16 bits. `short` and `long`: the ROMs, often the same one.
    pub fn sample(&mut self, short: &[u8], long: &[u8]) -> [i32; 2] {
        if self.timers.step() {
            self.fm.timer();
        }
        let square = self.square.sample();
        let (fm, a, b) = (self.fm.sample(), self.short.sample(short), self.long.sample(long));
        [0, 1].map(|i| (square + fm[i] + a[i] + b[i]).clamp(-32768, 32767))
    }
}
