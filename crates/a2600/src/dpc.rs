//! The chip DPC that one cartridge has, after its patent (US 4644495): eight readers that go backwards through 2 KB of pictures, three of them can be
//! voices instead, and a register of chance.

use crate::state::kept;

/// Where the pictures begin in the file.
const PICTURES: usize = 0x2000;
/// Its own clock moves the voices, about 20000 times a second: once in so many cycles of the processor, in 1/256.
const EVERY: u32 = 1_193_182 * 256 / 20_000;

#[derive(Clone, Default)]
struct Reader {
    at: u16,
    top: u8,
    bottom: u8,
    /// Between top and bottom.
    flag: bool,
    /// It counts with the chip's clock, and is heard.
    is_voice: bool,
}
kept!(Reader { at top bottom flag is_voice });

#[derive(Clone)]
pub struct Dpc {
    readers: [Reader; 8],
    chance: u8,
    time: u32,
}
kept!(Dpc { readers chance time });

impl Default for Dpc {
    fn default() -> Self {
        Self { readers: Default::default(), chance: 1, time: 0 }
    }
}

impl Reader {
    fn step(&mut self) {
        if self.is_voice {
            // Only the lower half, from its top on.
            let low = if self.at as u8 == 0 { self.top } else { self.at as u8 - 1 };
            self.at = self.at & 0x700 | low as u16;
        } else {
            self.at = self.at.wrapping_sub(1) & 0x7FF;
        }
        self.look();
    }

    fn look(&mut self) {
        if self.at as u8 == self.top {
            self.flag = true;
        } else if self.at as u8 == self.bottom {
            self.flag = false;
        }
    }
}

impl Dpc {
    /// A cycle of the processor.
    pub fn tick(&mut self) {
        self.time += 256;
        if self.time >= EVERY {
            self.time -= EVERY;
            self.readers.iter_mut().filter(|r| r.is_voice).for_each(Reader::step);
        }
    }

    fn roll(&mut self) -> u8 {
        let c = self.chance;
        self.chance = c << 1 | (c >> 7 ^ c >> 5 ^ c >> 4 ^ c >> 3) & 1 ^ 1;
        // All bits set would stay so.
        if self.chance == 0xFF {
            self.chance = 0;
        }
        self.chance
    }

    /// `None`: nobody answers.
    pub fn read(&mut self, at: u8, rom: &[u8]) -> Option<u8> {
        let i = at as usize & 7;
        let what = at >> 3 & 7;
        if at >= 0x40 {
            return None;
        }
        if what == 0 {
            return Some(match i {
                0..=3 => self.roll(),
                // All three voices together.
                _ => {
                    const LOUD: [u8; 8] = [0, 4, 5, 9, 6, 10, 11, 15];
                    let on = |i: usize| (self.readers[i].is_voice && self.readers[i].flag) as usize;
                    LOUD[on(5) | on(6) << 1 | on(7) << 2]
                }
            });
        }
        let reader = &mut self.readers[i];
        let picture = rom.get(PICTURES + ((0x7FF - reader.at as usize) & 0x7FF)).copied().unwrap_or(0);
        let mask = if reader.flag { 0xFF } else { 0 };
        let value = match what {
            1 => picture,
            2 => picture & mask,
            3 => (picture & mask).rotate_left(4),
            4 => (picture & mask).reverse_bits(),
            5 => (picture & mask).rotate_right(1),
            6 => (picture & mask).rotate_left(1),
            _ => mask,
        };
        if !reader.is_voice {
            reader.step();
        }
        Some(value)
    }

    pub fn write(&mut self, at: u8, value: u8) {
        let i = at as usize & 7;
        let reader = &mut self.readers[i];
        match at >> 3 & 15 {
            8 => (reader.top, reader.flag) = (value, false),
            9 => reader.bottom = value,
            10 => {
                reader.at = reader.at & 0x700 | if reader.is_voice { reader.top } else { value } as u16;
                reader.look();
            }
            11 => {
                reader.at = reader.at & 0xFF | (value as u16 & 7) << 8;
                reader.is_voice = i >= 5 && value & 0x10 != 0;
            }
            14 => self.chance = 1,
            _ => {}
        }
    }

    pub fn check(&self) -> bool {
        self.time < 2 * EVERY && self.readers.iter().all(|r| r.at < 0x800)
    }
}
