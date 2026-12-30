//! Three square waves, noise and an envelope, as the YM2149 has them.

use crate::kept;
use crate::tables::LOUD;

#[derive(Clone)]
pub(crate) struct Square {
    regs: [u8; 16],
    /// Steps until the waves turn, and which way they are.
    left: [u16; 3],
    high: u8,
    noise_left: u16,
    noise: u32,
    /// The envelope: steps until the next level, the level, and whether it goes down, or stays.
    shape_left: u32,
    level: u8,
    falls: bool,
    stays: bool,
    /// It takes 4.5 steps for a sample: the half one.
    half: bool,
}

kept!(Square { regs left high noise_left noise shape_left level falls stays half });

impl Default for Square {
    fn default() -> Self {
        Self { regs: [0; 16], left: [1; 3], high: 0, noise_left: 1, noise: 1, shape_left: 1, level: 0, falls: false, stays: true, half: false }
    }
}

impl Square {
    pub(crate) fn write(&mut self, at: u8, v: u8) {
        self.regs[at as usize & 15] = v;
        if at == 13 {
            self.falls = v & 4 == 0;
            self.level = if self.falls { 31 } else { 0 };
            self.stays = false;
            self.shape_left = self.shape_length();
        }
    }

    pub(crate) fn read(&self, at: u8) -> u8 {
        self.regs.get(at as usize).copied().unwrap_or(0)
    }

    fn shape_length(&self) -> u32 {
        (u16::from_le_bytes([self.regs[11], self.regs[12]]) as u32).max(1)
    }

    /// The end of a slope: what comes then is in the lower 4 bits of the register.
    fn turn(&mut self) {
        let shape = self.regs[13];
        // Without the first of them it is quiet from now on.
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
        self.level = if top { 31 } else { 0 };
        self.stays = hold;
    }

    fn step(&mut self) {
        for i in 0..3 {
            self.left[i] -= 1;
            if self.left[i] == 0 {
                self.left[i] = (u16::from_le_bytes([self.regs[2 * i], self.regs[2 * i + 1]]) & 0xFFF).max(1);
                self.high ^= 1 << i;
            }
        }
        self.noise_left -= 1;
        if self.noise_left == 0 {
            self.noise_left = 2 * (self.regs[6] as u16 & 31).max(1);
            self.noise = self.noise >> 1 | ((self.noise ^ self.noise >> 3) & 1) << 16;
        }
        if !self.stays {
            self.shape_left -= 1;
            if self.shape_left == 0 {
                self.shape_left = self.shape_length();
                match (self.falls, self.level) {
                    (true, 0) | (false, 31) => self.turn(),
                    (true, _) => self.level -= 1,
                    _ => self.level += 1,
                }
            }
        }
    }

    pub(crate) fn sample(&mut self) -> i32 {
        let steps = 4 + self.half as i32;
        self.half = !self.half;
        let (mix, mut sum) = (self.regs[7], 0);
        let quiet = self.regs[8..11].iter().all(|v| v & 31 == 0);
        for _ in 0..steps {
            self.step();
            if quiet {
                continue;
            }
            let noise = if self.noise & 1 != 0 { 7 } else { 0 };
            let on = (self.high | mix) & (noise | mix >> 3);
            for i in 0..3 {
                if on & 1 << i != 0 {
                    let v = self.regs[8 + i];
                    sum += LOUD[if v & 16 != 0 { self.level as usize } else if v & 15 == 0 { 0 } else { v as usize % 16 * 2 + 1 }];
                }
            }
        }
        // All three at their loudest are a bit more than a quarter of all: the board mixes them like this.
        sum / steps * 3 / 32
    }
}
