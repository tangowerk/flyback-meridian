//! From steps at any cycle to samples: each step is laid into the samples around it without the frequencies that they can't have.

use alloc::{sync::Arc, vec::Vec};

use crate::CLOCK;
use crate::state::{Keep, Keeper};

/// Samples that a step reaches, and places between two samples.
const TAPS: usize = 24;
const PLACES: usize = 64;
/// The sum of the parts of a step.
const WHOLE: i32 = 1 << 12;
/// More than a picture has, at 96 kHz.
const SIZE: usize = 2100;
pub const FASTEST: u32 = 96_000;

type Steps = Vec<[i16; TAPS]>;

#[derive(Clone)]
pub struct Sound {
    /// Samples a second; 0: none are made.
    rate: u32,
    /// Samples a cycle, and the place in the buffer; the point is between the halves.
    step: u64,
    at: u64,
    buffer: Vec<i32>,
    sum: i32,
    level: i32,
    /// What went in and came out last where the middle is taken away, and what comes out of the loudspeaker.
    high: [f32; 2],
    low: f32,
    steps: Arc<Steps>,
}

impl Keep for Sound {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { rate, step: _, at, buffer, sum, level, high, low, steps: _ } = self;
        rate.keep(k);
        at.keep(k);
        sum.keep(k);
        level.keep(k);
        high.keep(k);
        low.keep(k);
        // Between two pictures the rest is empty.
        buffer[..TAPS + 1].iter_mut().for_each(|b| b.keep(k));
        buffer[TAPS + 1..].fill(0);
        k.refuse_if(*rate > FASTEST || *at > u32::MAX as u64 || level.abs() > 1 << 20);
    }
}

/// Each place between two samples: how much of a step is in each of the samples around it.
fn steps() -> Steps {
    let pi = core::f64::consts::PI;
    (0..PLACES).map(|place| {
        let middle = (TAPS / 2) as f64 - 1.0 + place as f64 / PLACES as f64;
        let parts: [f64; TAPS] = core::array::from_fn(|i| {
            let x = i as f64 - middle;
            // Up to 0.42 of the rate, under a Blackman window.
            let wave = if x.abs() < 1e-9 { 0.84 } else { libm::sin(pi * 0.84 * x) / (pi * x) };
            let at = (x / (TAPS / 2) as f64).clamp(-1.0, 1.0);
            wave * (0.42 + 0.5 * libm::cos(pi * at) + 0.08 * libm::cos(2.0 * pi * at))
        });
        let sum: f64 = parts.iter().sum();
        let mut whole = parts.map(|p| libm::round(p / sum * WHOLE as f64) as i16);
        // Rounding must not leave anything behind.
        whole[TAPS / 2 - 1] += (WHOLE - whole.iter().map(|w| *w as i32).sum::<i32>()) as i16;
        whole
    }).collect()
}

impl Sound {
    pub fn new() -> Self {
        Self { rate: 0, step: 0, at: 0, buffer: alloc::vec![0; SIZE], sum: 0, level: 0, high: [0.0; 2], low: 0.0, steps: Arc::new(steps()) }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Another rate begins anew.
    pub fn set_rate(&mut self, rate: u32) {
        let rate = rate.min(FASTEST);
        if rate != self.rate {
            (self.rate, self.at, self.high, self.low) = (rate, 0, [0.0; 2], 0.0);
            self.sum = self.level.wrapping_mul(WHOLE);
            self.high[0] = self.level as f32;
            self.buffer.fill(0);
        }
        self.follow();
    }

    /// What follows from the rate, also from that of a state.
    pub fn follow(&mut self) {
        self.step = ((self.rate as u64) << 32) / CLOCK as u64;
    }

    /// Cycles pass.
    #[inline]
    pub fn pass(&mut self, cycles: u32) {
        self.at += self.step * cycles as u64;
    }

    /// It is as loud as this now.
    #[inline]
    pub fn set(&mut self, level: i32) {
        let by = level - self.level;
        if by == 0 {
            return;
        }
        self.level = level;
        if self.rate == 0 {
            return;
        }
        let (sample, place) = ((self.at >> 32) as usize, (self.at >> 26) as usize % PLACES);
        let Some(to) = self.buffer.get_mut(sample..sample + TAPS) else { return };
        to.iter_mut().zip(&self.steps[place]).for_each(|(to, part)| *to += *part as i32 * by);
    }

    /// All that is complete, the same for both ears.
    pub fn take(&mut self, out: &mut Vec<[i16; 2]>) {
        if self.rate == 0 {
            self.at = 0;
            return;
        }
        let ready = ((self.at >> 32) as usize).min(SIZE - TAPS - 1);
        let rate = self.rate as f32;
        // A small loudspeaker behind a capacitor.
        let (keeps, follows) = (libm::expf(-core::f32::consts::TAU * 40.0 / rate), 1.0 - libm::expf(-core::f32::consts::TAU * 9_000.0 / rate));
        for by in &self.buffer[..ready] {
            self.sum = self.sum.wrapping_add(*by);
            let now = self.sum as f32 * (1.0 / WHOLE as f32);
            let out_now = keeps * (self.high[1] + now - self.high[0]);
            self.high = [now, if out_now.abs() < 1e-6 { 0.0 } else { out_now }];
            self.low += (out_now - self.low) * follows;
            if self.low.abs() < 1e-6 {
                self.low = 0.0;
            }
            let sample = (self.low * 2.2).clamp(-32767.0, 32767.0) as i16;
            out.push([sample; 2]);
        }
        self.buffer.copy_within(ready..ready + TAPS + 1, 0);
        self.buffer[TAPS + 1..ready + TAPS + 1].fill(0);
        self.at &= u32::MAX as u64;
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self::new()
    }
}
