//! What comes out of the machine's loudspeaker, of steps at any cycle (crates/ay).

use alloc::vec::Vec;

use flyback_ay::steps::Steps;

use crate::CLOCK;
use crate::state::{Keep, Keeper};

pub use flyback_ay::steps::FASTEST;

#[derive(Clone)]
pub struct Sound {
    steps: Steps,
    /// What went in and came out last where the middle is taken away, and what comes out of the loudspeaker.
    high: [f32; 2],
    low: f32,
}

impl Keep for Sound {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { steps, high, low } = self;
        let mut rate = steps.rate();
        rate.keep(k);
        steps.at.keep(k);
        steps.sum.keep(k);
        steps.level.keep(k);
        high.keep(k);
        low.keep(k);
        steps.open().iter_mut().for_each(|b| b.keep(k));
        if let Keeper::In { .. } = k {
            let is_possible = steps.resume(rate);
            k.refuse_if(!is_possible);
        }
    }
}

impl Sound {
    pub fn new() -> Self {
        Self { steps: Steps::new(CLOCK), high: [0.0; 2], low: 0.0 }
    }

    pub fn rate(&self) -> u32 {
        self.steps.rate()
    }

    /// Another rate begins anew.
    pub fn set_rate(&mut self, rate: u32) {
        if self.steps.set_rate(rate) {
            (self.high, self.low) = ([self.steps.level as f32, 0.0], 0.0);
        }
    }

    /// Cycles pass.
    #[inline]
    pub fn pass(&mut self, cycles: u32) {
        self.steps.pass(cycles);
    }

    /// It is as loud as this now.
    #[inline]
    pub fn set(&mut self, level: i32) {
        self.steps.set(level);
    }

    /// All that is complete, the same for both ears.
    pub fn take(&mut self, out: &mut Vec<[i16; 2]>) {
        let rate = self.steps.rate() as f32;
        // A small loudspeaker behind a capacitor.
        let (keeps, follows) = if rate > 0.0 { (libm::expf(-core::f32::consts::TAU * 40.0 / rate), 1.0 - libm::expf(-core::f32::consts::TAU * 9_000.0 / rate)) } else { (0.0, 0.0) };
        let (high, low) = (&mut self.high, &mut self.low);
        self.steps.take(|now| {
            let out_now = keeps * (high[1] + now - high[0]);
            *high = [now, if out_now.abs() < 1e-6 { 0.0 } else { out_now }];
            *low += (out_now - *low) * follows;
            if low.abs() < 1e-6 {
                *low = 0.0;
            }
            let sample = (*low * 2.2).clamp(-32767.0, 32767.0) as i16;
            out.push([sample; 2]);
        });
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self::new()
    }
}
