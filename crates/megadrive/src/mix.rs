//! Both chips of the sound together, as the console mixes them.

use flyback_ym2610::kept;

/// A tone of the small chip is a quarter as high as one of the large chip: 131 of 512 steps for 4096 of its own.
const SMALL: i32 = 131;
/// All six channels at their loudest just fit.
const LOUD: i32 = 20;

#[derive(Clone)]
pub struct Mix {
    /// The mean, which no capacitor lets through; in 1/65536.
    mean: [i32; 2],
    low: [i32; 2],
    /// Without this the chips' resting level would be a knock at the start.
    begun: bool,
    /// The first consoles have a filter that takes away all above 3.4 kHz bit by bit.
    pub dull: bool,
}

kept!(Mix { mean low begun ; dull });

impl Default for Mix {
    fn default() -> Self {
        Self { mean: [0; 2], low: [0; 2], begun: false, dull: true }
    }
}

impl Mix {
    #[inline]
    pub fn sum(&mut self, fm: [i32; 2], small: i32) -> [i16; 2] {
        let mut out = [0; 2];
        for (side, out) in out.iter_mut().enumerate() {
            let v = (fm[side] * LOUD).saturating_add(((small * SMALL) >> 12) * LOUD);
            if !self.begun {
                self.mean[side] = v << 16;
            }
            // 20 Hz.
            self.mean[side] = (self.mean[side] as i64 + ((((v as i64) << 16) - self.mean[side] as i64) >> 9)).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            let v = v - (self.mean[side] >> 16);
            // 1 - exp(-2 pi 3390 / 53267), of 65536.
            self.low[side] = (self.low[side] as i64 + (((v as i64 * 256 - self.low[side] as i64) * 21_600) >> 16)).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            *out = if self.dull { self.low[side] >> 8 } else { v }.clamp(-32768, 32767) as i16;
        }
        self.begun = true;
        out
    }
}
