//! The AY-3-8912: three square waves, noise and an envelope of 16 levels, and a port. [`steps`] makes samples of what changes at any clock.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod steps;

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

impl Default for Psg {
    fn default() -> Self {
        Self { regs: [0; 16], at: 0, left: [1; 3], high: 0, noise_left: 1, noise: 1, shape_left: 1, level: 0, falls: false, stays: true }
    }
}

impl Psg {
    /// Bytes of [`Psg::to_bytes`].
    pub const SIZE: usize = 36;

    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut out = [0; Self::SIZE];
        let Self { regs, at, left, high, noise_left, noise, shape_left, level, falls, stays } = self;
        let all = regs.iter().copied().chain([*at]).chain(left.iter().flat_map(|l| l.to_le_bytes())).chain([*high, *noise_left]);
        let all = all.chain(noise.to_le_bytes()).chain(shape_left.to_le_bytes()).chain([*level, *falls as u8, *stays as u8]);
        out.iter_mut().zip(all).for_each(|(out, b)| *out = b);
        out
    }

    /// Anybody may have written it. `None`: no chip is ever like that.
    pub fn from_bytes(all: &[u8; Self::SIZE]) -> Option<Self> {
        let number = |at: usize| u32::from_le_bytes([all[at], all[at + 1], all[at + 2], all[at + 3]]);
        let new = Self {
            regs: core::array::from_fn(|i| all[i]), at: all[16], left: core::array::from_fn(|i| u16::from_le_bytes([all[17 + 2 * i], all[18 + 2 * i]])), high: all[23], noise_left: all[24], noise: number(25), shape_left: number(29),
            level: all[33], falls: all[34] != 0, stays: all[35] != 0,
        };
        (new.left.iter().all(|l| *l > 0) && new.noise_left > 0 && new.shape_left > 0 && new.level < 16).then_some(new)
    }

    pub fn registers(&self) -> &[u8; 16] {
        &self.regs
    }

    /// The one that is meant.
    pub fn chosen(&self) -> u8 {
        self.at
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

    /// 8 cycles pass. How loud it is now, by the data sheet.
    #[inline]
    pub fn step(&mut self) -> i32 {
        self.pass();
        self.levels().iter().map(|l| LOUD[*l as usize & 15] as i32).sum()
    }

    /// How loud each voice is, of 16 levels.
    #[inline]
    pub fn levels(&self) -> [u8; 3] {
        let mix = self.regs[7];
        let on = (self.high | mix) & (if self.noise & 1 != 0 { 7 } else { 0 } | mix >> 3);
        core::array::from_fn(|i| match self.regs[8 + i] {
            _ if on & 1 << i == 0 => 0,
            v if v & 16 != 0 => self.level,
            v => v & 15,
        })
    }

    /// 8 cycles pass.
    #[inline]
    pub fn pass(&mut self) {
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
    fn goes_on_from_its_bytes() {
        let mut psg = with(&[(0, 0x34), (2, 5), (6, 3), (7, 0b01_1000), (8, 15), (9, 16), (11, 3), (13, 14)]);
        (0..1000).for_each(|_| psg.pass());
        assert_eq!(Psg::from_bytes(&psg.to_bytes()), Some(psg.clone()));
        let mut bad = psg.to_bytes();
        bad[33] = 16;
        assert_eq!(Psg::from_bytes(&bad), None);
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
