//! What comes out of the loudspeaker, of steps at any clock (crates/ay).

use alloc::vec::Vec;

use flyback_ay::steps::Steps;

use crate::state::{Keep, Keeper};

/// The 16 levels of an AY-3-8912 as they were measured (Matthew Westcott, comp.sys.sinclair, December 2001, as Russell Marks made them fit what a Spectrum does behind the chip): not as far apart as the data sheet says. One voice at its
/// loudest is a bit less than the square wave of a 48K.
pub const LOUD: [i32; 16] = {
    const MEASURED: [i32; 16] = [0, 137, 205, 291, 423, 618, 847, 1369, 1691, 2647, 3527, 4499, 5704, 6873, 8482, 10000];
    let (mut all, mut i) = ([0; 16], 0);
    while i < 16 {
        all[i] = MEASURED[i] * 7 / 10;
        i += 1;
    }
    all
};

#[derive(Clone)]
pub struct Sound {
    steps: Steps,
    /// What went in and came out last where the middle is taken away.
    high: [f32; 2],
}

impl Keep for Sound {
    fn keep(&mut self, k: &mut Keeper) {
        let mut rate = self.steps.rate();
        rate.keep(k);
        self.steps.at.keep(k);
        self.steps.sum.keep(k);
        self.steps.level.keep(k);
        self.high.keep(k);
        self.steps.open().iter_mut().for_each(|b| b.keep(k));
        if let Keeper::In { .. } = k {
            let is_possible = self.steps.resume(rate);
            k.refuse_if(!is_possible);
        }
    }
}

impl Sound {
    pub fn new(clock: u32) -> Self {
        Self { steps: Steps::new(clock), high: [0.0; 2] }
    }

    /// Another rate begins anew.
    pub fn set_rate(&mut self, rate: u32) {
        if self.steps.set_rate(rate) {
            self.high = [self.steps.level as f32, 0.0];
        }
    }

    #[inline]
    pub fn pass(&mut self, clocks: u32) {
        self.steps.pass(clocks);
    }

    #[inline]
    pub fn set(&mut self, level: i32) {
        self.steps.set(level);
    }

    /// All that is complete, the same for both ears: the machine has one line.
    pub fn take(&mut self, out: &mut Vec<[i16; 2]>) {
        let rate = self.steps.rate() as f32;
        // A capacitor before the TV set's amplifier.
        let keeps = if rate > 0.0 { libm::expf(-core::f32::consts::TAU * 20.0 / rate) } else { 0.0 };
        let high = &mut self.high;
        self.steps.take(|now| {
            let out_now = keeps * (high[1] + now - high[0]);
            *high = [now, if out_now.abs() < 1e-6 { 0.0 } else { out_now }];
            out.push([out_now.clamp(-32767.0, 32767.0) as i16; 2]);
        });
    }
}
