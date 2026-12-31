//! The AY-3-8912: three square waves, noise and an envelope of 16 levels, and the port with the buttons.

use crate::state::kept;

/// Half steps of 3 dB, as its data sheet draws them.
const LOUD: [i16; 16] = [0, 32, 45, 64, 91, 128, 181, 256, 362, 512, 724, 1024, 1448, 2048, 2896, 4096];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Psg {
    regs: [u8; 16],
    /// The register that is meant: more than 15 is another chip's.
    at: u8,
    /// Steps until the waves turn, and which way they are.
    left: [u16; 3],
    high: u8,
    noise_left: u8,
    noise: u32,
    shape_left: u32,
    level: u8,
    falls: bool,
    stays: bool,
}
kept!(Psg { regs at left high noise_left noise shape_left level falls stays });

impl Default for Psg {
    fn default() -> Self {
        Self { regs: [0; 16], at: 0, left: [1; 3], high: 0, noise_left: 1, noise: 1, shape_left: 1, level: 0, falls: false, stays: true }
    }
}

impl Psg {
    /// Anybody may have written it.
    pub(crate) fn is_possible(&self) -> bool {
        self.left.iter().all(|l| *l > 0) && self.noise_left > 0 && self.shape_left > 0 && self.level < 16
    }

    pub fn registers(&self) -> &[u8; 16] {
        &self.regs
    }

    pub fn choose(&mut self, at: u8) {
        self.at = at;
    }

    /// `pins`: what is at its port.
    pub fn read(&self, pins: u8) -> u8 {
        const USED: [u8; 16] = [0xFF, 15, 0xFF, 15, 0xFF, 15, 31, 0xFF, 31, 31, 31, 0xFF, 0xFF, 15, 0xFF, 0xFF];
        match self.at {
            14 if self.regs[7] & 0x40 == 0 => pins,
            14 => self.regs[14] & pins,
            at @ 0..16 => self.regs[at as usize] & USED[at as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, v: u8) {
        let Some(reg) = self.regs.get_mut(self.at as usize) else { return };
        *reg = v;
        if self.at == 13 {
            (self.falls, self.stays) = (v & 4 == 0, false);
            self.level = if self.falls { 15 } else { 0 };
            self.shape_left = self.shape_length();
        }
    }

    fn shape_length(&self) -> u32 {
        2 * (u16::from_le_bytes([self.regs[11], self.regs[12]]) as u32).max(1)
    }

    /// The end of a slope: what comes then is in the lower 4 bits of the register.
    fn turn(&mut self) {
        let shape = self.regs[13];
        if shape & 8 == 0 {
            (self.level, self.stays) = (0, true);
            return;
        }
        let (hold, alternate) = (shape & 1 != 0, shape & 2 != 0);
        if alternate {
            self.falls = !self.falls;
        }
        // Held at the end that it has reached, or at the other one.
        let top = if hold { !self.falls } else { self.falls };
        self.level = if top { 15 } else { 0 };
        self.stays = hold;
    }

    /// 8 cycles pass. How loud it is now.
    pub fn step(&mut self) -> i32 {
        for i in 0..3 {
            self.left[i] -= 1;
            if self.left[i] == 0 {
                self.left[i] = (u16::from_le_bytes([self.regs[2 * i], self.regs[2 * i + 1]]) & 0xFFF).max(1);
                self.high ^= 1 << i;
            }
        }
        self.noise_left -= 1;
        if self.noise_left == 0 {
            self.noise_left = 2 * (self.regs[6] & 31).max(1);
            // 17 bits long, from two of them.
            self.noise = (self.noise >> 1 | ((self.noise ^ self.noise >> 3) & 1) << 16) & 0x1_FFFF;
        }
        if !self.stays {
            self.shape_left -= 1;
            if self.shape_left == 0 {
                self.shape_left = self.shape_length();
                match (self.falls, self.level) {
                    (true, 0) | (false, 15) => self.turn(),
                    (true, _) => self.level -= 1,
                    _ => self.level += 1,
                }
            }
        }
        let mix = self.regs[7];
        let on = (self.high | mix) & (if self.noise & 1 != 0 { 7 } else { 0 } | mix >> 3);
        (0..3).filter(|i| on & 1 << i != 0).map(|i| {
            let v = self.regs[8 + i];
            LOUD[if v & 16 != 0 { self.level } else { v & 15 } as usize] as i32
        }).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn with(regs: &[(u8, u8)]) -> Psg {
        let mut psg = Psg::default();
        for (at, v) in regs {
            psg.choose(*at);
            psg.write(*v);
        }
        psg
    }

    /// The data sheet: clock / (16 x period).
    #[test]
    fn a_wave_is_as_long_as_it_says() {
        let mut psg = with(&[(0, 0x34), (1, 0x01), (7, 0b11_1110), (8, 15)]);
        let out: Vec<i32> = (0..200_000).map(|_| psg.step()).collect();
        let rises: Vec<usize> = (1..out.len()).filter(|i| out[*i] > out[i - 1]).collect();
        assert!(rises.len() > 100);
        assert!(rises.windows(2).all(|w| (w[1] - w[0]) * 8 == 16 * 0x134));
        assert_eq!(out.iter().max(), Some(&4096));
    }

    /// All shapes as the data sheet draws them: the first 4 slopes, by their ends.
    #[test]
    fn shapes() {
        let drawn = [
            (0, "\\___"), (4, "/___"), (8, "\\\\\\\\"), (9, "\\___"), (10, "\\/\\/"), (11, "\\^^^"), (12, "////"), (13, "/^^^"), (14, "/\\/\\"), (15, "/___"),
        ];
        for (shape, slopes) in drawn {
            let mut psg = with(&[(7, 0b11_1111), (8, 16), (11, 3), (13, shape)]);
            let levels: Vec<i32> = (0..4 * 16 * 6).map(|_| psg.step()).collect();
            for (i, slope) in slopes.chars().enumerate() {
                let (first, last) = (levels[i * 96 + 2], levels[i * 96 + 92]);
                let wanted = match slope {
                    '\\' => (4096, 0),
                    '/' => (0, 4096),
                    '_' => (0, 0),
                    _ => (4096, 4096),
                };
                assert_eq!((first, last), wanted, "shape {shape}, slope {i}");
            }
        }
    }

    #[test]
    fn buttons_are_read_at_its_port() {
        let mut psg = with(&[(7, 0x3F)]);
        psg.choose(14);
        assert_eq!(psg.read(0xA5), 0xA5);
        psg.choose(1);
        psg.write(0xFF);
        assert_eq!(psg.read(0), 15);
        psg.choose(0x1E);
        psg.write(1);
        assert_eq!(psg.read(0), 0xFF);
    }

    #[test]
    fn noise_comes_round_after_all_its_numbers() {
        let mut psg = with(&[(7, 0b11_0111), (8, 1)]);
        psg.step();
        let first = psg.noise;
        let round = (1..).find(|_| {
            psg.step();
            psg.noise == first && psg.noise_left == 2
        });
        assert_eq!(round, Some(2 * 0x1_FFFF));
    }
}
