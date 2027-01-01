//! The SN76489 as Sega has it in the video chips of its consoles: three square waves and noise, each with 16 steps of loudness, 2 dB apart. Its counters
//! go on with every 16th clock. What comes out is exact in between: the mean of its level over whatever time somebody asks for, so that nothing of it folds back into what is heard.
//!
//! Against the chip by Texas Instruments the noise has 16 bits and not 15, and a tone of 0 or 1 doesn't swing: it is a level, which programs play samples with.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate alloc;
#[cfg(test)]
use alloc::vec::Vec;

use flyback_ym2610::kept;

/// Clocks of the chip for a step of its counters.
pub const CLOCKS: u32 = 16;

/// What one channel gives at most.
pub const MOST: i32 = 1 << 12;

/// 2 dB less for each, and nothing in the end.
const LOUD: [i32; 16] = [4096, 3254, 2584, 2053, 1631, 1295, 1029, 817, 649, 516, 410, 325, 258, 205, 163, 0];

#[derive(Clone, Debug)]
pub struct Sn76489 {
    /// Of the three tones, and the register of the noise.
    tones: [u16; 4],
    /// 15 is silent.
    quiet: [u8; 4],
    /// The register that the next byte without a number belongs to: channel, and whether it is its loudness.
    at: u8,
    left: [u16; 4],
    /// Which way each of them is now; of the fourth the clock of the noise.
    high: u8,
    noise: u16,
    /// Who hears which channel, as the Game Gear can set it: right in the lower half.
    pub sides: u8,
    /// Of a step, in the units of whoever asks.
    rest: u32,
}

kept!(Sn76489 { tones quiet at left high noise sides rest });

impl Default for Sn76489 {
    fn default() -> Self {
        Self { tones: [0; 4], quiet: [15; 4], at: 0, left: [1; 4], high: 0, noise: 0x8000, sides: 0xFF, rest: 0 }
    }
}

impl Sn76489 {
    pub fn write(&mut self, v: u8) {
        if v & 0x80 != 0 {
            self.at = v >> 4 & 7;
        }
        let (i, low) = (self.at as usize >> 1 & 3, v as u16 & 15);
        if self.at & 1 != 0 {
            self.quiet[i] = low as u8;
        } else if i == 3 {
            self.tones[3] = low & 7;
            self.noise = 0x8000;
        } else if v & 0x80 != 0 {
            self.tones[i] = self.tones[i] & 0x3F0 | low;
        } else {
            self.tones[i] = self.tones[i] & 15 | (v as u16 & 0x3F) << 4;
        }
    }

    /// How loud each of them is, 0 to 15.
    pub fn loudness(&self) -> [u8; 4] {
        self.quiet.map(|q| 15 - (q & 15))
    }

    pub fn tone(&self, i: usize) -> u16 {
        self.tones[i & 3]
    }

    fn step(&mut self) {
        for i in 0..3 {
            self.left[i] = self.left[i].saturating_sub(1);
            if self.left[i] == 0 {
                self.left[i] = self.tones[i].max(1);
                // So quick that it is a level.
                self.high = if self.tones[i] < 2 { self.high | 1 << i } else { self.high ^ 1 << i };
            }
        }
        self.left[3] = self.left[3].saturating_sub(1);
        if self.left[3] == 0 {
            self.left[3] = match self.tones[3] & 3 {
                3 => self.tones[2].max(1),
                n => 0x10 << n,
            };
            self.high ^= 8;
            if self.high & 8 != 0 {
                let back = if self.tones[3] & 4 != 0 { self.noise ^ self.noise >> 3 } else { self.noise } & 1;
                self.noise = self.noise >> 1 | back << 15;
            }
        }
    }

    fn level(&self) -> [i32; 2] {
        let on = self.high & 7 | (self.noise as u8 & 1) << 3;
        let mut sum = [0; 2];
        for i in (0..4).filter(|i| on >> i & 1 != 0) {
            let v = LOUD[self.quiet[i] as usize & 15];
            sum[0] += v * (self.sides as i32 >> (4 + i) & 1);
            sum[1] += v * (self.sides as i32 >> i & 1);
        }
        sum
    }

    /// Goes on for `time`, of which `step` are one step of its counters: the mean of its level, left and right, 0 to four times [`MOST`].
    pub fn run(&mut self, time: u32, step: u32) -> [i32; 2] {
        let (mut left, mut sum) = (time, [0i32; 2]);
        let mut level = self.level();
        // Whoever asks again with another measure of time, or a damaged state.
        self.rest = self.rest.min(step);
        while left > 0 {
            if self.rest == 0 {
                self.step();
                (self.rest, level) = (step, self.level());
            }
            let now = self.rest.min(left);
            sum = [sum[0] + level[0] * now as i32, sum[1] + level[1] * now as i32];
            (self.rest, left) = (self.rest - now, left - now);
        }
        sum.map(|s| s / time.max(1) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(chip: &mut Sn76489, i: u8, tone: u16, quiet: u8) {
        chip.write(0x80 | i << 5 | tone as u8 & 15);
        chip.write((tone >> 4) as u8);
        chip.write(0x90 | i << 5 | quiet);
    }

    #[test]
    fn a_tone_has_its_length() {
        let mut chip = Sn76489::default();
        tone(&mut chip, 1, 0x123, 0);
        let steps: Vec<bool> = (0..0x123 * 20).map(|_| chip.run(1, 1)[0] > 0).collect();
        let ups: Vec<usize> = (1..steps.len()).filter(|i| steps[*i] && !steps[i - 1]).collect();
        assert!(ups.len() >= 9 && ups.windows(2).all(|w| w[1] - w[0] == 2 * 0x123), "{ups:?}");
        // A level: that is how samples are played.
        tone(&mut chip, 1, 0, 3);
        chip.run(0x200, 1);
        assert_eq!(chip.run(1000, 1), [LOUD[3]; 2]);
    }

    #[test]
    fn noise_repeats_as_it_should() {
        for (register, length) in [(0xE4, 57337), (0xE0, 16)] {
            let mut chip = Sn76489::default();
            chip.write(register);
            let first = chip.noise;
            let mut n = 0;
            loop {
                let before = chip.noise;
                while chip.noise == before {
                    chip.step();
                }
                n += 1;
                if chip.noise == first {
                    break;
                }
            }
            assert_eq!(n, length, "{register:x}");
        }
    }

    #[test]
    fn in_pieces_it_is_the_same() {
        let (mut a, mut b) = (Sn76489::default(), Sn76489::default());
        for chip in [&mut a, &mut b] {
            tone(chip, 0, 5, 0);
            tone(chip, 2, 77, 4);
            chip.write(0xE7);
            chip.write(0xF2);
        }
        let whole: i32 = (0..100).map(|_| a.run(1000, 240)[0]).sum();
        let parts: i32 = (0..200).map(|_| b.run(500, 240)[0]).sum::<i32>() / 2;
        assert!((whole - parts).abs() <= 200, "{whole} {parts}");
        assert_eq!((a.left, a.noise, a.rest), (b.left, b.noise, b.rest));
    }
}
