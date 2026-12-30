//! Voices in the cartridge: MMC5, VRC6, Sunsoft 5B and Namco 163. How loud they are beside those of the console is what people measured, more or less.

use crate::apu::Pulse;
use crate::sound::Sound;
use crate::state::{Keep, Keeper};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    None,
    Mmc5,
    Vrc6,
    Sunsoft,
    Namco,
}

#[derive(Clone)]
pub struct Extra {
    kind: Kind,
    /// An MMC5's, which are like the console's, and its samples.
    pulses: [Pulse; 2],
    sample: u8,
    quarters: u8,
    /// The registers of the others, and a Namco's memory.
    r: [u8; 128],
    register: u8,
    /// Of up to three voices: where they are, and when they go on.
    places: [u8; 3],
    next: [u64; 3],
    sum: u8,
    noise: u32,
    which: u8,
    level: i32,
    /// Of each of a Namco's voices.
    heights: [i32; 8],
    on: bool,
}

impl Keep for Extra {
    fn keep(&mut self, k: &mut Keeper) {
        if self.kind == Kind::None {
            return;
        }
        let Self { kind: _, pulses, sample, quarters, r, register, places, next, sum, noise, which, level, heights, on } = self;
        k.bytes(r);
        macro_rules! all { ($($f:ident)*) => { $($f.keep(k);)* } }
        all!(pulses sample quarters register places next sum noise which level heights on);
        k.refuse_if(*register > 127 || *which > 7 || level.unsigned_abs() > 1 << 18 || heights.iter().any(|h| h.unsigned_abs() > 1 << 12));
    }
}

/// Loudness of a Sunsoft's voice: three decibels a step.
const LOUD: [i32; 16] = [0, 55, 78, 110, 155, 219, 309, 437, 618, 874, 1236, 1748, 2472, 3496, 4944, 6992];

impl Extra {
    pub fn new(mapper: u16) -> Self {
        let kind = match mapper { 5 => Kind::Mmc5, 24 | 26 => Kind::Vrc6, 69 => Kind::Sunsoft, 19 => Kind::Namco, _ => Kind::None };
        Self {
            kind, pulses: Default::default(), sample: 0, quarters: 0, r: [0; 128], register: 0, places: [0; 3], next: [0; 3], sum: 0, noise: 1, which: 0, level: 0, heights: [0; 8], on: false,
        }
    }

    pub fn is_there(&self) -> bool {
        self.kind != Kind::None
    }

    pub fn write(&mut self, at: u16, value: u8, cycle: u64) {
        if !self.on {
            // Silent until a program knows of them.
            self.on = true;
            self.next = [cycle; 3];
            self.pulses.iter_mut().for_each(|p| p.skip(cycle));
        }
        match self.kind {
            Kind::None => {}
            Kind::Mmc5 => match at {
                0x5000..=0x5007 if at & 3 != 1 => self.pulses[at as usize >> 2 & 1].write(at, value, cycle),
                0x5011 => self.sample = value,
                0x5015 => (0..2).for_each(|i| self.pulses[i].switch(value >> i & 1 != 0)),
                _ => {}
            },
            Kind::Vrc6 => self.r[(at as usize >> 12) % 4 * 4 + (at as usize & 3)] = value,
            Kind::Sunsoft => if at < 0xE000 { self.register = value & 15 } else { self.r[self.register as usize & 15] = value },
            Kind::Namco => match at {
                0xF800.. => self.register = value & 0x7F,
                0x4800..=0x4FFF => {
                    self.r[self.register as usize & 127] = value;
                    self.move_on();
                }
                _ => {}
            },
        }
        if self.kind == Kind::Namco && at >= 0xF800 {
            // Whether the address goes on by itself.
            self.sum = value >> 7;
        }
    }

    fn move_on(&mut self) {
        if self.sum != 0 {
            self.register = (self.register + 1) & 127;
        }
    }

    pub fn read(&mut self, at: u16) -> Option<u8> {
        match self.kind {
            Kind::Mmc5 if at == 0x5015 => Some(self.pulses[0].is_on() as u8 | (self.pulses[1].is_on() as u8) << 1),
            Kind::Namco => {
                let value = self.r[self.register as usize & 127];
                self.move_on();
                Some(value)
            }
            _ => None,
        }
    }

    fn come_out(&mut self, level: i32, cycle: u64, sound: &mut Sound) {
        if level != self.level {
            sound.add(cycle, level - self.level);
            self.level = level;
        }
    }

    /// Up to this cycle.
    pub fn run(&mut self, to: u64, sound: &mut Sound) {
        if !self.on || self.next[0] > to {
            return;
        }
        match self.kind {
            Kind::None => {}
            Kind::Mmc5 => {
                // Next[0] is that of its own round, 240 a second.
                loop {
                    let at = self.next[0].min(self.pulses[0].next()).min(self.pulses[1].next()).min(to + 1);
                    if at > to {
                        break;
                    }
                    if self.next[0] == at {
                        self.next[0] += 7457;
                        self.quarters ^= 1;
                        self.pulses.iter_mut().for_each(Pulse::quarter);
                        if self.quarters == 0 {
                            self.pulses.iter_mut().for_each(|p| p.half_plain(at));
                        }
                    }
                    self.pulses.iter_mut().filter(|p| p.next() <= at).for_each(Pulse::step);
                    let sum: i32 = self.pulses.iter().map(|p| p.level(p.volume()) as i32).sum();
                    self.come_out(sum * 330 + self.sample as i32 * 60, at, sound);
                }
            }
            Kind::Vrc6 => {
                let halted = self.r[4 + 3] & 1 != 0;
                loop {
                    let i = (0..3).min_by_key(|i| self.next[*i]).unwrap_or(0);
                    let at = self.next[i];
                    if at > to {
                        break;
                    }
                    let voice = 4 * (i + 1);
                    let shift = if self.r[7] & 4 != 0 { 8 } else if self.r[7] & 2 != 0 { 4 } else { 0 };
                    let period = (self.r[voice % 16 + 1] as u32 | (self.r[voice % 16 + 2] as u32 & 15) << 8) >> shift;
                    self.next[i] += period as u64 + 1;
                    if !halted {
                        if i < 2 {
                            self.places[i] = (self.places[i] + 1) & 15;
                        } else {
                            self.places[2] += 1;
                            if self.places[2] >= 14 {
                                (self.places[2], self.sum) = (0, 0);
                            } else if self.places[2] & 1 == 0 {
                                self.sum = self.sum.wrapping_add(self.r[12] & 0x3F);
                            }
                        }
                    }
                    let mut all = 0;
                    for i in 0..2 {
                        let r = &self.r[4 * (i + 1)..];
                        if r[2] & 0x80 != 0 && (r[0] & 0x80 != 0 || self.places[i] <= r[0] >> 4 & 7) {
                            all += r[0] as i32 & 15;
                        }
                    }
                    if self.r[14] & 0x80 != 0 {
                        all += self.sum as i32 >> 3;
                    } else {
                        self.sum = 0;
                    }
                    self.come_out(all * 330, at, sound);
                }
            }
            Kind::Sunsoft => loop {
                let i = (0..3).min_by_key(|i| self.next[*i]).unwrap_or(0);
                let at = self.next[i];
                if at > to {
                    break;
                }
                let period = (self.r[2 * i] as u64 | (self.r[2 * i + 1] as u64 & 15) << 8).max(1);
                self.next[i] += period * 16;
                self.places[i] ^= 1;
                let level = (0..3).filter(|v| self.r[7] >> v & 1 != 0 || self.places[*v] != 0).filter(|v| self.r[7] >> v & 9 != 9).map(|v| LOUD[self.r[8 + v] as usize & 15]).sum();
                self.come_out(level, at, sound);
            },
            Kind::Namco => while self.next[0] <= to {
                let at = self.next[0];
                self.next[0] += 15;
                let voices = (self.r[0x7F] >> 4 & 7) + 1;
                let voice = 7 - self.which as usize;
                let r = 0x40 + 8 * voice;
                let step = self.r[r] as u32 | (self.r[r + 2] as u32) << 8 | (self.r[r + 4] as u32 & 3) << 16;
                let long = (256 - (self.r[r + 4] as u32 & 0xFC)) << 16;
                let mut phase = self.r[r + 1] as u32 | (self.r[r + 3] as u32) << 8 | (self.r[r + 5] as u32) << 16;
                phase = (phase + step) % long;
                [self.r[r + 1], self.r[r + 3], self.r[r + 5]] = [phase as u8, (phase >> 8) as u8, (phase >> 16) as u8];
                let place = ((phase >> 16) as u8).wrapping_add(self.r[r + 6]);
                let height = self.r[place as usize >> 1] >> (4 * (place & 1)) & 15;
                self.heights[voice] = (height as i32 - 8) * (self.r[r + 7] as i32 & 15);
                self.which = if self.which + 1 >= voices { 0 } else { self.which + 1 };
                let sum: i32 = self.heights[8 - voices as usize..].iter().sum();
                self.come_out(sum * 100 / voices as i32, at, sound);
            },
        }
    }
}
