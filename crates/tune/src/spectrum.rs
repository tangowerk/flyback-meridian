//! How loud the music is from the low to the high notes, for the bars of the start screen: what is heard now, not what the
//! player means to play. A Fourier transform of the last 43 ms, once per picture.

use crate::keep::{Keep, keep};

/// Bars side by side.
pub const BARS: usize = 32;

/// Samples of one look, at half the rate of the output.
const N: usize = 1024;
/// The first step of the transform in each bar, and the end of the last: 47 Hz to 10 kHz, equal steps for the ear as far as the steps
/// are fine enough.
const EDGES: [usize; BARS + 1] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 18, 21, 25, 29, 35, 41, 49, 57, 68, 80, 95, 112, 133, 157, 186, 220, 260, 307, 364, 430];
/// What a bar shows, in powers of two of the power (3 dB each).
const RANGE: f32 = 11.0;
/// Music has less in the high notes: so much is added from bar to bar.
const TILT: f32 = 0.18;
/// Below that there is silence.
const QUIET: f32 = 21.0;

/// Height of a bar, and of the mark that stays above it for a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    pub now: u8,
    pub peak: u8,
}

/// All zero at first, so that it takes no space in the kernel file.
#[derive(Clone)]
pub struct Spectrum {
    samples: [f32; N],
    at: usize,
    /// Half of the next sample.
    half: Option<i32>,
    /// Cosine and sine of a whole turn, once `ready`.
    turn: [(f32, f32); N],
    ready: bool,
    work: [(f32, f32); N],
    bars: [Bar; BARS],
    /// Pictures since the mark was reached.
    held: [u8; BARS],
    /// The loudest lately: a quiet song fills the bars, too.
    top: f32,
}

impl Spectrum {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self { samples: [0.0; N], at: 0, half: None, turn: [(0.0, 0.0); N], ready: false, work: [(0.0, 0.0); N], bars: [Bar { now: 0, peak: 0 }; BARS], held: [0; BARS], top: 0.0 }
    }

    /// Every sample that goes to the output.
    pub fn push(&mut self, [l, r]: [i16; 2]) {
        let sum = l as i32 + r as i32;
        match self.half.take() {
            None => self.half = Some(sum),
            Some(before) => {
                self.samples[self.at] = (before + sum) as f32 / 4.0;
                self.at = (self.at + 1) % N;
            }
        }
    }

    /// Call once per picture.
    pub fn look(&mut self) -> [Bar; BARS] {
        self.transform();
        let mut loud = [0.0f32; BARS];
        for (i, loud) in loud.iter_mut().enumerate() {
            let most = self.work[EDGES[i]..EDGES[i + 1]].iter().map(|(a, b)| a * a + b * b).fold(0.0, f32::max);
            *loud = log2(most) + i as f32 * TILT;
        }
        // Up at once, down by 3 dB in a second.
        self.top = loud.iter().copied().fold(self.top - 1.0 / 50.0, f32::max).max(QUIET + RANGE);
        for ((bar, held), loud) in self.bars.iter_mut().zip(&mut self.held).zip(loud) {
            let height = ((loud - self.top + RANGE) / RANGE * 255.0) as u8;
            bar.now = height.max(bar.now.saturating_sub(14));
            if bar.now >= bar.peak {
                (bar.peak, *held) = (bar.now, 0);
            } else {
                *held = held.saturating_add(1);
                if *held > 14 {
                    bar.peak = bar.peak.saturating_sub(5).max(bar.now);
                }
            }
        }
        self.bars
    }

    /// All that the next pictures depend on.
    pub fn keep(&mut self, to: &mut dyn Keep) {
        keep!(to; self.samples, self.at, self.half, self.held, self.top);
        for bar in &mut self.bars {
            keep!(to; bar.now, bar.peak);
        }
        self.at %= N;
        self.half = self.half.map(|h| h.clamp(-65_536, 65_536));
    }

    /// The samples into `work`, as a spectrum.
    fn transform(&mut self) {
        if !self.ready {
            // 2 pi / N is small: a few terms are exact.
            let step = core::f64::consts::TAU / N as f64;
            let (cos, sin) = (1.0 - step * step / 2.0 + step * step * step * step / 24.0, step - step * step * step / 6.0);
            let mut now = (1.0, 0.0);
            for turn in &mut self.turn {
                *turn = (now.0 as f32, now.1 as f32);
                now = (now.0 * cos - now.1 * sin, now.0 * sin + now.1 * cos);
            }
            self.ready = true;
        }
        for i in 0..N {
            // Faded in and out (Hann), or the ends would sound like a crack.
            let sample = self.samples[(self.at + i) % N] * (0.5 - self.turn[i].0 * 0.5);
            self.work[i.reverse_bits() >> (usize::BITS - N.ilog2())] = (sample, 0.0);
        }
        let mut half = 1;
        while half < N {
            for block in self.work.chunks_exact_mut(half * 2) {
                let (low, high) = block.split_at_mut(half);
                for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let (cos, sin) = self.turn[i * (N / 2 / half)];
                    let turned = (b.0 * cos + b.1 * sin, b.1 * cos - b.0 * sin);
                    (*a, *b) = ((a.0 + turned.0, a.1 + turned.1), (a.0 - turned.0, a.1 - turned.1));
                }
            }
            half *= 2;
        }
    }
}

/// Good to a tenth: the exponent, and the rest as a straight line.
fn log2(value: f32) -> f32 {
    if value < 1.0 { 0.0 } else { value.to_bits() as f32 / (1 << 23) as f32 - 127.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32) -> [Bar; BARS] {
        let mut spectrum = Box::new(Spectrum::new());
        for i in 0..4800 {
            spectrum.push([((i as f32 * hz / 48_000.0 * core::f32::consts::TAU).sin() * 8000.0) as i16; 2]);
        }
        spectrum.look()
    }

    /// The bar with this note is the highest, and those far away stay down.
    #[test]
    fn finds_a_tone() {
        for hz in [100.0, 440.0, 2000.0, 8000.0] {
            let step = (hz / (24_000.0 / N as f32)).round() as usize;
            let bar = EDGES.windows(2).position(|e| (e[0]..e[1]).contains(&step)).unwrap();
            let bars = tone(hz);
            assert_eq!(bars[bar].now, 255, "{hz} Hz: {bars:?}");
            assert!(bars.iter().enumerate().all(|(i, b)| i.abs_diff(bar) < 6 || b.now < 60), "{hz} Hz: {bars:?}");
        }
    }

    #[test]
    fn silence_has_no_bars() {
        let mut spectrum = Box::new(Spectrum::new());
        assert_eq!(spectrum.look(), [Bar::default(); BARS]);
        (0..4800).for_each(|i| spectrum.push([if i % 200 < 100 { 9000 } else { -9000 }; 2]));
        assert!(spectrum.look().iter().any(|b| b.now > 200));
        (0..4800).for_each(|_| spectrum.push([0; 2]));
        assert_eq!((0..200).map(|_| spectrum.look()).last(), Some([Bar::default(); BARS]));
    }
}
