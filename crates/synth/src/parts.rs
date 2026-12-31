//! What sounds are made of.

use crate::RATE;

/// Of 0 to 1 turns, within 0.1 %.
pub fn sine(turns: f32) -> f32 {
    let x = if turns < 0.5 { turns } else { turns - 1.0 } * 2.0;
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

pub fn triangle(turns: f32) -> f32 {
    1.0 - 4.0 * (turns - 0.5).abs()
}

pub fn saw(turns: f32) -> f32 {
    2.0 * turns - 1.0
}

/// `wide`: how much of a turn it is up.
pub fn square(turns: f32, wide: f32) -> f32 {
    if turns < wide { 1.0 } else { -1.0 }
}

/// Two to the power of this, within 0.3 %: for octaves, and for how loud something is.
pub fn power(x: f32) -> f32 {
    let x = x.clamp(-60.0, 60.0);
    let mut whole = x as i32;
    if (whole as f32) > x {
        whole -= 1;
    }
    let part = x - whole as f32;
    let bits = ((whole + 127) as u32) << 23;
    f32::from_bits(bits) * (1.0 + part * (0.6565 + part * 0.3435))
}

/// With this as a factor in every sample something falls to a thousandth in so many seconds.
pub fn fade(seconds: f32) -> f32 {
    power(-9.966 / (seconds.max(0.001) * RATE as f32))
}

/// Where a wave is, from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Phase(f32);

impl Phase {
    pub const fn new() -> Self {
        Self(0.0)
    }

    /// One sample on. True: a new turn has begun.
    pub fn go(&mut self, hz: f32) -> bool {
        self.0 += (hz / RATE as f32).clamp(0.0, 0.5);
        let is_over = self.0 >= 1.0;
        if is_over {
            self.0 -= 1.0;
        }
        is_over
    }

    pub fn at(self) -> f32 {
        self.0
    }
}

/// The same row of numbers each time.
#[derive(Clone, Copy, Debug)]
pub struct Noise(u32);

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

impl Noise {
    pub const fn new() -> Self {
        Self(0x2545_F491)
    }

    /// From -1 to 1.
    #[expect(clippy::should_implement_trait, reason = "it never ends, and nobody collects it")]
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / 2_147_483_648.0
    }
}

/// Lets through what is below, around or above a frequency.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    low: f32,
    band: f32,
}

impl Filter {
    pub const fn new() -> Self {
        Self { low: 0.0, band: 0.0 }
    }

    /// Low, band, high. `narrow`: from 0 (it rings) to 1 (it doesn't at all). Up to 7 kHz.
    pub fn go(&mut self, sample: f32, hz: f32, narrow: f32) -> [f32; 3] {
        let f = 2.0 * sine((hz / RATE as f32 / 2.0).clamp(0.0, 0.073));
        let damp = 2.0 * narrow.clamp(0.02, 1.0);
        self.low += f * self.band;
        let high = sample - self.low - damp.min(1.8) * self.band;
        self.band += f * high;
        [self.low, self.band, high]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_well_enough() {
        for i in 0..1000 {
            let t = i as f32 / 1000.0;
            assert!((sine(t) - (t * std::f32::consts::TAU).sin()).abs() < 0.002, "{t}");
            let x = i as f32 / 25.0 - 20.0;
            assert!((power(x) / x.exp2() - 1.0).abs() < 0.004, "{x} {}", power(x));
        }
        let left = (0..RATE / 2).fold(1.0, |level, _| level * fade(0.5));
        assert!((0.0007..0.0014).contains(&left), "{left}");
    }

    #[test]
    fn filters_let_through_what_they_should() {
        let loud = |hz: f32, at: f32, which: usize| {
            let (mut phase, mut filter) = (Phase::default(), Filter::default());
            (0..9600).map(|i| {
                phase.go(hz);
                let out = filter.go(sine(phase.at()), at, 0.7)[which].abs();
                if i > 4800 { out } else { 0.0 }
            }).fold(0.0, f32::max)
        };
        assert!(loud(200.0, 2000.0, 0) > 0.9 && loud(8000.0, 500.0, 0) < 0.02);
        assert!(loud(8000.0, 1000.0, 2) > 0.8 && loud(100.0, 2000.0, 2) < 0.02);
        assert!(loud(1000.0, 1000.0, 1) > 0.5 && loud(60.0, 1000.0, 1) < 0.1 && loud(12000.0, 1000.0, 1) < 0.15);
    }

    #[test]
    fn noise_has_no_middle_of_its_own() {
        let mut noise = Noise::default();
        let sum: f32 = (0..100_000).map(|_| noise.next()).sum();
        assert!(sum.abs() < 1000.0);
    }
}
