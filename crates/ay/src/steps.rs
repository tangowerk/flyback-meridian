//! From steps at any clock to samples: each step is laid into the samples around it without the frequencies that they can't have.

use alloc::{sync::Arc, vec::Vec};

/// Samples that a step reaches, and places between two samples.
pub const TAPS: usize = 24;
const PLACES: usize = 64;
/// The sum of the parts of a step.
pub const WHOLE: i32 = 1 << 12;
/// More than a picture has, at 96 kHz.
const SIZE: usize = 2100;
pub const FASTEST: u32 = 96_000;

type Table = Vec<[i16; TAPS]>;

/// What is open is what a state has to know, and what may come back from one.
#[derive(Clone)]
pub struct Steps {
    /// Clocks a second.
    clock: u32,
    /// Samples a second; 0: none are made.
    rate: u32,
    /// Samples a clock, and the place in the buffer; the point is between the halves.
    step: u64,
    pub at: u64,
    buffer: Vec<i32>,
    pub sum: i32,
    pub level: i32,
    table: Arc<Table>,
}

/// Each place between two samples: how much of a step is in each of the samples around it.
fn table() -> Table {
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

impl Steps {
    pub fn new(clock: u32) -> Self {
        Self { clock: clock.max(1), rate: 0, step: 0, at: 0, buffer: alloc::vec![0; SIZE], sum: 0, level: 0, table: Arc::new(table()) }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Another rate begins anew. Whether it is another one.
    pub fn set_rate(&mut self, rate: u32) -> bool {
        let rate = rate.min(FASTEST);
        let is_new = rate != self.rate;
        if is_new {
            (self.rate, self.at) = (rate, 0);
            self.sum = self.level.wrapping_mul(WHOLE);
            self.buffer.fill(0);
        }
        self.follow();
        is_new
    }

    fn follow(&mut self) {
        self.step = ((self.rate as u64) << 32) / self.clock as u64;
    }

    /// What of the buffer isn't empty between two pictures. The rest is made so.
    pub fn open(&mut self) -> &mut [i32] {
        self.buffer[TAPS + 1..].fill(0);
        &mut self.buffer[..TAPS + 1]
    }

    /// Goes on from a state, whose rate may be another one. False: no state has such numbers.
    pub fn resume(&mut self, rate: u32) -> bool {
        self.rate = rate.min(FASTEST);
        self.follow();
        rate <= FASTEST && self.at <= u32::MAX as u64 && self.level.abs() <= 1 << 20
    }

    /// Clocks pass.
    #[inline]
    pub fn pass(&mut self, clocks: u32) {
        self.at += self.step * clocks as u64;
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
        to.iter_mut().zip(&self.table[place]).for_each(|(to, part)| *to += *part as i32 * by);
    }

    /// All that is complete, one after the other, as loud as it was set.
    pub fn take(&mut self, mut each: impl FnMut(f32)) {
        if self.rate == 0 {
            self.at = 0;
            return;
        }
        let ready = ((self.at >> 32) as usize).min(SIZE - TAPS - 1);
        for by in &self.buffer[..ready] {
            self.sum = self.sum.wrapping_add(*by);
            each(self.sum as f32 * (1.0 / WHOLE as f32));
        }
        self.buffer.copy_within(ready..ready + TAPS + 1, 0);
        self.buffer[TAPS + 1..ready + TAPS + 1].fill(0);
        self.at &= u32::MAX as u64;
    }
}
