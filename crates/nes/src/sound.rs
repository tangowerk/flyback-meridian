//! From steps at any cycle to samples: each step is laid into the samples around it without the frequencies that they can't have, then
//! come the filters behind the chip.

use alloc::{sync::Arc, vec::Vec};

use crate::state::{Keep, Keeper};

/// Samples that a step reaches, and places between two samples.
const TAPS: usize = 32;
const PLACES: usize = 128;
/// The sum of the parts of a step.
const WHOLE: i32 = 1 << 14;
/// More than a picture has, at 96 kHz.
const SIZE: usize = 2100;

type Steps = Vec<[i16; TAPS]>;

#[derive(Clone)]
pub struct Sound {
    /// Samples a second; 0: none are made.
    rate: u32,
    /// Samples a cycle, and the place in the buffer at the cycle `from`; the point is between the halves.
    step: u64,
    at: u64,
    from: u64,
    buffer: [i32; SIZE],
    sum: i32,
    /// Of each filter what went in and came out last.
    filters: [[f32; 2]; 3],
    amounts: [f32; 3],
    famicom: bool,
    steps: Arc<Steps>,
}

impl Keep for Sound {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { rate, step, at, from, buffer, sum, filters, amounts: _, famicom: _, steps: _ } = self;
        rate.keep(k);
        at.keep(k);
        from.keep(k);
        sum.keep(k);
        filters.keep(k);
        // Between two pictures the rest is empty.
        buffer[..TAPS + 1].iter_mut().for_each(|b| b.keep(k));
        buffer[TAPS + 1..].fill(0);
        *at &= u32::MAX as u64;
        filters.iter_mut().flatten().filter(|f| !f.is_finite() || f.abs() > 1e6).for_each(|f| *f = 0.0);
        k.refuse_if(*rate > 96_000 || *from > 1 << 60);
        *rate = (*rate).min(96_000);
        let _ = step;
    }
}

/// Each place between two samples: how much of a step is in each of the samples around it.
fn steps() -> Steps {
    let pi = core::f64::consts::PI;
    (0..PLACES).map(|place| {
        let middle = (TAPS / 2) as f64 - 1.0 + place as f64 / PLACES as f64;
        let parts: [f64; TAPS] = core::array::from_fn(|i| {
            let x = i as f64 - middle;
            // Up to 0.45 of the rate, under a Blackman window.
            let wave = if x.abs() < 1e-9 { 0.9 } else { libm::sin(pi * 0.9 * x) / (pi * x) };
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
    pub fn new(famicom: bool) -> Self {
        Self { rate: 0, step: 0, at: 0, from: 0, buffer: [0; SIZE], sum: 0, filters: [[0.0; 2]; 3], amounts: [0.0; 3], famicom, steps: Arc::new(steps()) }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// `clock` is that of the processor, `per` seconds of it. Begins anew.
    pub fn set_rate(&mut self, rate: u32, clock: u32, per: u32, cycle: u64) {
        let rate = rate.min(96_000);
        self.rate = rate;
        (self.at, self.from, self.sum, self.filters) = (0, cycle, 0, [[0.0; 2]; 3]);
        self.buffer.fill(0);
        self.follow(clock, per);
    }

    /// What follows from the rate, also from that of a state.
    pub fn follow(&mut self, clock: u32, per: u32) {
        self.step = ((self.rate as u64 * per as u64) << 32) / clock as u64;
        let rate = self.rate.max(1) as f32;
        // Two that take away what is low, and one for what is high. The Famicom has only one, a deeper one; what follows is the TV set's.
        let low = |hz: f32| libm::expf(-core::f32::consts::TAU * hz / rate);
        self.amounts = if self.famicom { [low(37.0), 1.0, 1.0] } else { [low(90.0), low(440.0), 1.0 - low(14_000.0)] };
    }

    #[inline(always)]
    pub fn add(&mut self, cycle: u64, by: i32) {
        if self.rate == 0 {
            return;
        }
        let at = self.at + (cycle - self.from.min(cycle)) * self.step;
        let (sample, place) = ((at >> 32) as usize, (at >> 25) as usize % PLACES);
        let Some(to) = self.buffer.get_mut(sample..sample + TAPS).and_then(|b| b.first_chunk_mut::<TAPS>()) else { return };
        to.iter_mut().zip(&self.steps[place]).for_each(|(to, part)| *to += *part as i32 * by);
    }

    /// All that is complete at this cycle, the same for both ears.
    pub fn take(&mut self, cycle: u64, out: &mut Vec<[i16; 2]>) {
        if self.rate == 0 {
            self.from = cycle;
            return;
        }
        let at = self.at + (cycle - self.from.min(cycle)) * self.step;
        let ready = ((at >> 32) as usize).min(SIZE - TAPS - 1);
        for by in &self.buffer[..ready] {
            self.sum = self.sum.wrapping_add(*by);
            let mut now = self.sum as f32 * (1.0 / WHOLE as f32);
            for (filter, amount) in self.filters.iter_mut().zip(self.amounts).take(if self.famicom { 1 } else { 2 }) {
                let out = amount * (filter[1] + now - filter[0]);
                *filter = [now, if out.abs() < 1e-6 { 0.0 } else { out }];
                now = out;
            }
            if !self.famicom {
                let last = &mut self.filters[2][1];
                *last += (now - *last) * self.amounts[2];
                now = *last;
            }
            // As loud as the other machines, as far as there is room: the loudest games come near the end.
            let sample = (now * 1.5).clamp(-32767.0, 32767.0) as i16;
            out.push([sample; 2]);
        }
        self.buffer.copy_within(ready..ready + TAPS + 1, 0);
        self.buffer[TAPS + 1..ready + TAPS + 1].fill(0);
        (self.at, self.from) = (at & u32::MAX as u64, cycle);
    }
}
