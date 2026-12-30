//! Samples of 4 bits, each of which says how far the wave goes from here: six short ones of 12 bits, one long one of 16.

use crate::kept;
use crate::tables::STEPS;

#[derive(Clone, Copy, Default)]
struct Voice {
    start: u16,
    end: u16,
    /// Sides (bits 7 and 6) and level.
    level: u8,
    on: bool,
    /// The next 4 bits, counted in them.
    at: u32,
    wave: i16,
    step: u8,
    out: i32,
}

kept!(Voice { start end level on at wave step out });

#[derive(Clone, Default)]
pub(crate) struct Short {
    voices: [Voice; 6],
    level: u8,
    over: u8,
    mask: u8,
    /// One step for three samples of the chip.
    third: u8,
}

kept!(Short { voices level over mask third });

impl Short {
    pub(crate) fn write(&mut self, at: u8, v: u8) {
        let i = at as usize & 7;
        match at {
            0 => {
                for (i, voice) in self.voices.iter_mut().enumerate().filter(|(i, _)| v & 1 << i != 0) {
                    voice.on = v & 0x80 == 0;
                    if voice.on {
                        (voice.at, voice.wave, voice.step) = ((voice.start as u32) << 9, 0, 0);
                        self.over &= !(1 << i);
                    }
                    voice.out = 0;
                }
            }
            1 => self.level = v & 0x3F,
            _ if i > 5 => {}
            0x08..=0x0D => self.voices[i].level = v,
            0x10..=0x15 => self.voices[i].start = self.voices[i].start & 0xFF00 | v as u16,
            0x18..=0x1D => self.voices[i].start = self.voices[i].start & 0xFF | (v as u16) << 8,
            0x20..=0x25 => self.voices[i].end = self.voices[i].end & 0xFF00 | v as u16,
            0x28..=0x2D => self.voices[i].end = self.voices[i].end & 0xFF | (v as u16) << 8,
            _ => {}
        }
    }

    pub(crate) fn mask(&mut self, v: u8) {
        self.mask = v;
        self.over &= !v;
    }

    pub(crate) fn over(&self) -> u8 {
        self.over
    }

    pub(crate) fn sample(&mut self, rom: &[u8]) -> [i32; 2] {
        self.third += 1;
        let step = self.third == 3;
        if step {
            self.third = 0;
        }
        let mut sum = [0; 2];
        for (i, v) in self.voices.iter_mut().enumerate().filter(|(_, v)| v.on) {
            if step {
                // Only the lower 20 bits of the address are compared: both have the same ones above.
                if v.at >> 1 & 0xF_FFFF == (((v.end as u32) << 8 | 0xFF) + 1) & 0xF_FFFF {
                    (v.on, v.out) = (false, 0);
                    self.over |= 1 << i & !self.mask;
                    continue;
                }
                let two = rom.get(v.at as usize >> 1).copied().unwrap_or(0);
                let n = if v.at & 1 == 0 { two >> 4 } else { two & 15 };
                v.at += 1;
                let by = (2 * (n as i16 & 7) + 1) * STEPS[v.step as usize] as i16 / 8;
                // 12 bits that aren't stopped at their ends.
                v.wave = (v.wave + if n & 8 == 0 { by } else { -by }) << 4 >> 4;
                v.step = (v.step as i8 + [-1, -1, -1, -1, 2, 5, 7, 9][n as usize & 7]).clamp(0, 48) as u8;
                // Both levels are attenuations in steps of 0.75 dB.
                let less = (self.level ^ 63) as i32 + (v.level & 31 ^ 31) as i32;
                v.out = if less >= 63 { 0 } else { (v.wave as i32 * 16 * (15 - (less & 7))) >> (5 + (less >> 3)) };
            }
            for (side, sum) in sum.iter_mut().enumerate() {
                if v.level << side & 0x80 != 0 {
                    *sum += v.out;
                }
            }
        }
        sum
    }
}

#[derive(Clone)]
pub(crate) struct Long {
    /// Registers 10h to 1Bh.
    regs: [u8; 12],
    on: bool,
    over: bool,
    masked: bool,
    at: u32,
    /// How far between two values, of 65536.
    part: u32,
    wave: i32,
    before: i32,
    step: i32,
}

kept!(Long { regs on over masked at part wave before step });

impl Default for Long {
    fn default() -> Self {
        Self { regs: [0; 12], on: false, over: false, masked: false, at: 0, part: 0, wave: 0, before: 0, step: 127 }
    }
}

impl Long {
    fn word(&self, at: usize) -> u32 {
        u16::from_le_bytes([self.regs[at], self.regs[at + 1]]) as u32
    }

    pub(crate) fn write(&mut self, at: u8, v: u8) {
        self.regs[at as usize] = v;
        if at != 0 {
            return;
        }
        if v & 0x80 != 0 {
            (self.on, self.over, self.part) = (true, false, 0);
            self.start();
        }
        if v & 1 != 0 {
            (self.on, self.wave, self.before) = (false, 0, 0);
        }
    }

    fn start(&mut self) {
        (self.at, self.wave, self.before, self.step) = (self.word(2) << 9, 0, 0, 127);
    }

    pub(crate) fn mask(&mut self, is: bool) {
        self.masked = is;
        self.over &= !is;
    }

    pub(crate) fn over(&self) -> bool {
        self.over
    }

    pub(crate) fn sample(&mut self, rom: &[u8]) -> [i32; 2] {
        if !self.on {
            return [0; 2];
        }
        self.part += self.word(9);
        if self.part > 0xFFFF {
            self.part &= 0xFFFF;
            self.next(rom);
        }
        let v = (self.before * (0x1_0000 - self.part as i32) / 256 + self.wave * self.part as i32 / 256) / 256;
        let v = (v * self.regs[11] as i32) >> 9;
        [0, 1].map(|side| if self.regs[1] << side & 0x80 != 0 { v } else { 0 })
    }

    fn next(&mut self, rom: &[u8]) {
        if self.at >> 9 > self.word(4) {
            if self.regs[0] & 0x10 == 0 {
                (self.on, self.over) = (false, !self.masked);
                (self.wave, self.before) = (0, 0);
                return;
            }
            self.start();
        }
        let two = rom.get(self.at as usize >> 1).copied().unwrap_or(0);
        let n = if self.at & 1 == 0 { two >> 4 } else { two & 15 };
        self.at += 1;
        self.before = self.wave;
        let by = (2 * (n as i32 & 7) + 1) * self.step / 8;
        self.wave = (self.wave + if n & 8 == 0 { by } else { -by }).clamp(-32768, 32767);
        self.step = (self.step * [57, 57, 57, 57, 77, 102, 128, 153][n as usize & 7] / 64).clamp(127, 24576);
    }
}
