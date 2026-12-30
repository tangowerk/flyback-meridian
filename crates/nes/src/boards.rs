//! What the boards in the cartridges do: a write to one of their registers is kept in `Cart::r`, and [`Cart::map`] says from all of them what is
//! where. So a state only needs the registers. The numbers are those of the files, "mappers".

use crate::cart::{Cart, FILL};

const K: usize = 1024;

// Registers of an MMC5, by their address: 0x5100 to 0x5107 are 0 to 7, 0x5113 to 0x5117 are 8 to 12, 0x5120 to 0x512B are 13 to 24.
const PROGRAMS5: usize = 8;
const PATTERNS5: usize = 13;
pub(crate) const UPPER: usize = 25;
const LINE5: usize = 26;
const FACTORS: usize = 27;
/// Whether the sprites are tall, and which half of the pattern registers was written last.
const TALL5: usize = 29;
const TILES_LAST: usize = 30;

/// The mode of the counter of a VRC4, 6 or 7.
const BY_CYCLES: u8 = 4;
const AGAIN: u8 = 1;

pub fn is_known(mapper: u16) -> bool {
    matches!(
        mapper,
        0..=5 | 7 | 9..=11 | 13 | 18 | 19 | 21..=26 | 28 | 30 | 32..=34 | 37 | 41 | 47 | 48 | 64..=71 | 73 | 75 | 76 | 78 | 79 | 80 | 82 | 85 | 86 | 87 | 88 | 89 | 92 | 93 | 94 | 95 | 97 | 101 | 105
            | 113 | 118 | 119 | 132 | 133 | 140 | 141 | 144 | 145 | 146 | 148 | 149 | 151 | 152 | 154 | 180 | 184 | 185 | 206 | 210 | 228 | 232 | 234
    )
}

/// The boards with a counter like that of the MMC3.
fn is_mmc3(mapper: u16) -> bool {
    matches!(mapper, 4 | 37 | 47 | 118 | 119)
}

/// Namco's older chip, of which the MMC3 was made: without a counter, and the picture memory is soldered.
fn is_namco(mapper: u16) -> bool {
    matches!(mapper, 76 | 88 | 95 | 154 | 206)
}

fn is_vrc4(mapper: u16) -> bool {
    matches!(mapper, 21..=23 | 25)
}

impl Cart {
    /// Switched on.
    pub(crate) fn begin(&mut self) {
        let mapper = self.header.mapper;
        match mapper {
            1 => self.r[0] = 0x0C,
            105 => (self.r[0], self.r[1]) = (0x0C, 0x10),
            4 | 37 | 47 | 64 | 76 | 88 | 95 | 118 | 119 | 154 | 206 => self.r[8..16].copy_from_slice(&[0, 2, 4, 5, 6, 7, 0, 1]),
            5 => {
                (self.r[0], self.r[1]) = (3, 3);
                self.r[PROGRAMS5..PROGRAMS5 + 5].fill(0xFF);
                self.r[PROGRAMS5] = 0;
            }
            28 => (self.r[4], self.r[1]) = (0, 0),
            _ => {}
        }
        if mapper == 28 {
            self.r[4] = 0xFF;
        }
        self.watches = is_mmc3(mapper) || matches!(mapper, 48 | 64);
        self.latches = matches!(mapper, 9 | 10);
        self.lines = mapper == 5;
        self.low_registers = matches!(mapper, 37 | 41 | 47 | 79 | 80 | 82 | 86 | 87 | 101 | 113 | 132 | 133 | 140 | 141 | 145 | 146 | 148 | 149 | 184) || mapper == 34 && self.has_patterns_in_rom();
    }

    /// A write that no memory took, from 0x4020 on.
    pub fn write(&mut self, at: u16, value: u8, cycle: u64) {
        self.clock_to(cycle);
        let v = value as usize;
        let mapper = self.header.mapper;
        match mapper {
            1 | 105 if at >= 0x8000 => self.write_mmc1(at, value, cycle),
            5 => return self.write_mmc5(at, value, cycle),
            _ if is_mmc3(mapper) || is_namco(mapper) || matches!(mapper, 48 | 64) => return self.write_mmc3(at, value),
            _ if is_vrc4(mapper) => self.write_vrc4(at, value),
            24 | 26 | 85 | 73 | 75 => self.write_vrc(at, value, cycle),
            // The ROM answers at the same time: its lowest bit wins, the others are 1 only if both say so.
            144 if at >= 0x8000 => {
                let rom = self.read(at).unwrap_or(0xFF);
                self.r[0] = rom & (value | 1);
            }
            // The same for boards that say so; games are written so that it doesn't matter.
            2 | 3 | 7 if at >= 0x8000 && self.header.sub == 2 => self.r[0] = value & self.read(at).unwrap_or(0xFF),
            // One register, wherever.
            2 | 3 | 7 | 11 | 13 | 30 | 66 | 70 | 78 | 89 | 93 | 94 | 97 | 151 | 152 | 180 | 185 if at >= 0x8000 => self.r[0] = value,
            71 if at >= 0xC000 => self.r[0] = value,
            71 if at & 0xF000 == 0x9000 => self.r[1] = value & 0x10 | 1,
            232 if at >= 0x8000 => self.r[(at >= 0xC000) as usize] = value,
            9 | 10 if at >= 0xA000 => self.r[(at as usize >> 12) - 0xA] = value,
            18 if at >= 0x8000 => self.write_jaleco(at, value),
            19 | 210 => self.write_namco163(at, value, cycle),
            28 => match at {
                0x5000..=0x5FFF => self.r[5] = value & 0x81,
                0x8000.. => {
                    let register = (self.r[5] & 1 | self.r[5] >> 6 & 2) as usize;
                    self.r[if register == 3 { 4 } else { register }] = value;
                    if register < 2 && self.r[2] & 2 == 0 {
                        self.r[2] = self.r[2] & !1 | value >> 4 & 1;
                    }
                }
                _ => {}
            },
            32 => match at & 0xF007 {
                0x8000..=0x8007 => self.r[0] = value,
                0x9000..=0x9007 => self.r[1] = value,
                0xA000..=0xA007 => self.r[2] = value,
                0xB000..=0xB007 => self.r[8 + (at as usize & 7)] = value,
                _ => {}
            },
            33 => match at & 0xA003 {
                a @ 0x8000..=0x8003 => self.r[a as usize & 3] = value,
                a @ 0xA000..=0xA003 => self.r[4 + (a as usize & 3)] = value,
                _ => {}
            },
            34 if self.has_patterns_in_rom() => {
                if (0x7FFD..0x8000).contains(&at) {
                    self.r[at as usize - 0x7FFD] = value;
                }
                // They are in the memory, too.
                if (0x6000..0x8000).contains(&at) {
                    let to = 0x1000 + (at as usize & 0x1FFF);
                    if self.wram_size() > 0 {
                        self.mem[to] = value;
                    }
                }
            }
            34 if at >= 0x8000 => self.r[0] = value,
            41 if (0x6000..0x6800).contains(&at) => self.r[0] = at as u8,
            41 if at >= 0x8000 && self.r[0] & 4 != 0 => self.r[1] = value,
            65 => match at & 0xF007 {
                0x8000..=0x8007 => self.r[0] = value,
                0x9001 => self.r[3] = value,
                0x9003 => (self.enabled, self.irq) = (value & 0x80 != 0, false),
                0x9004 => (self.count, self.irq) = (self.latch, false),
                0x9005 => self.latch = self.latch & 0xFF | (v as u32) << 8,
                0x9006 => self.latch = self.latch & 0xFF00 | v as u32,
                0xA000..=0xA007 => self.r[1] = value,
                0xB000..=0xB007 => self.r[8 + (at as usize & 7)] = value,
                0xC000..=0xC007 => self.r[2] = value,
                _ => {}
            },
            67 => match at & 0xF800 {
                0x8800 | 0x9800 | 0xA800 | 0xB800 => self.r[(at as usize >> 12) - 8] = value,
                0xC800 => {
                    self.count = if self.reload { self.count & 0xFF00 | v as u32 } else { self.count & 0xFF | (v as u32) << 8 };
                    self.reload = !self.reload;
                }
                0xD800 => (self.enabled, self.reload, self.irq) = (value & 0x10 != 0, false, false),
                0xE800 => self.r[4] = value,
                0xF800 => self.r[5] = value,
                _ => {}
            },
            68 if at >= 0x8000 => self.r[(at as usize >> 12) - 8] = value,
            69 => match at & 0xE000 {
                0x8000 => self.r[16] = value & 15,
                0xA000 => match self.r[16] {
                    13 => (self.r[13], self.enabled, self.reload, self.irq) = (value, value & 0x80 != 0, value & 1 != 0, false),
                    14 => self.count = self.count & 0xFF00 | v as u32,
                    15 => self.count = self.count & 0xFF | (v as u32) << 8,
                    n => self.r[n as usize] = value,
                },
                0xC000 | 0xE000 => return self.extra.write(at, value, cycle),
                _ => {}
            },
            // Their registers are where memory usually is.
            79 | 113 | 146 if (0x4100..0x6000).contains(&at) && at & 0x100 != 0 => self.r[0] = value,
            80 => match at {
                0x7EF0..=0x7EF7 => self.r[at as usize & 7] = value,
                0x7EFA..=0x7EFF => self.r[at as usize & 15] = value,
                _ => {}
            },
            82 => if let 0x7EF0..=0x7EFC = at { self.r[at as usize & 15] = value },
            86 if at & 0xF000 == 0x6000 => self.r[0] = value,
            87 | 101 | 140 | 184 if (0x6000..0x8000).contains(&at) => self.r[0] = value,
            92 if at >= 0x8000 => {
                if value & 0x80 != 0 {
                    self.r[0] = value & 15;
                }
                if value & 0x40 != 0 {
                    self.r[1] = value & 15;
                }
            }
            132 if at & 0x4100 == 0x4100 && at < 0x8000 => match at & 3 {
                2 => self.r[2] = value & 15,
                0 => self.r[1] = if self.r[3] & 0x10 != 0 { self.r[1].wrapping_add(1) } else { self.r[2] },
                3 => self.r[3] = value,
                _ => {}
            },
            132 if at >= 0x8000 => self.r[0] = self.r[1],
            133 | 145 | 148 | 149 if at & 0x4100 == 0x4100 || at >= 0x8000 => self.r[0] = value,
            141 if at & 0x4100 == 0x4100 && at < 0x8000 => if at & 1 == 0 { self.r[8] = value & 7 } else { self.r[self.r[8] as usize & 7] = value & 7 },
            228 if at >= 0x8000 => [self.r[0], self.r[1], self.r[2]] = [at as u8, (at >> 8) as u8, value],
            _ => {}
        }
        self.map();
    }

    /// From 0x4020 to 0x5FFF, and what a board has in the place of memory. `None`: nobody answers.
    pub fn read_register(&mut self, at: u16, cycle: u64) -> Option<u8> {
        self.clock_to(cycle);
        match self.header.mapper {
            5 => match at {
                0x5204 => {
                    let status = (self.irq_pending() as u8) << 7 | (self.in_picture as u8) << 6;
                    self.set_pending(false);
                    Some(status)
                }
                0x5205 | 0x5206 => {
                    let product = self.r[FACTORS] as u16 * self.r[FACTORS + 1] as u16;
                    Some(product.to_le_bytes()[at as usize - 0x5205])
                }
                0x5C00..=0x5FFF if self.r[4] & 3 >= 2 => Some(self.mem[self.own() + (at as usize & 0x3FF)]),
                0x5000..=0x5015 => self.extra.read(at),
                _ => None,
            },
            19 => match at {
                0x4800..=0x4FFF => self.extra.read(at),
                0x5000..=0x57FF => Some(self.count as u8),
                0x5800..=0x5FFF => Some((self.count >> 8) as u8 & 0x7F | (self.enabled as u8) << 7),
                _ => None,
            },
            // Four nibbles.
            228 if at & 0x5FFC == 0x5FFC => Some(self.r[4 + (at as usize & 3)] & 15),
            132 if at & 0x4103 == 0x4100 => Some(self.r[1] & 15),
            _ => None,
        }
    }

    /// Where everything is now.
    pub(crate) fn map(&mut self) {
        let r = self.r;
        let bank = |i: usize| r[i] as i32;
        let mapper = self.header.mapper;
        // What most of them have.
        self.wram8(0, 0);
        match mapper {
            0 => {
                self.prg32(0);
                self.chr8(0);
                self.soldered();
            }
            1 | 105 => self.map_mmc1(),
            2 | 30 | 71 | 93 | 94 | 97 | 180 | 232 => {
                let last = self.programs() as i32 / 2 - 1;
                let (first, second) = match mapper {
                    30 => (bank(0) & 31, last),
                    93 => (bank(0) >> 4 & 7, last),
                    94 => (bank(0) >> 2 & 7, last),
                    97 => (last, bank(0) & 15),
                    180 => (0, bank(0)),
                    232 => ((bank(0) >> 1 & 0xC) | bank(1) & 3, bank(0) >> 1 & 0xC | 3),
                    _ => (bank(0), last),
                };
                self.prg16(0, first);
                self.prg16(1, second);
                self.chr8(if mapper == 30 { bank(0) >> 5 & 3 } else { 0 });
                match mapper {
                    71 if r[1] & 1 != 0 => self.single(r[1] >> 4),
                    97 => self.vertical(r[0] & 0x80 != 0),
                    30 if self.header.four => self.single(r[0] >> 7),
                    _ => self.soldered(),
                }
            }
            3 | 87 | 101 | 185 | 145 | 149 | 148 => {
                self.prg32(if mapper == 148 { bank(0) >> 3 & 1 } else { 0 });
                self.chr8(match mapper {
                    87 => bank(0) >> 1 & 1 | bank(0) << 1 & 2,
                    145 | 149 => bank(0) >> 7,
                    148 => bank(0) & 7,
                    // What they write is a key and no bank.
                    185 => 0,
                    _ => bank(0),
                });
                self.soldered();
            }
            5 => self.map_mmc5(),
            7 => {
                self.prg32(bank(0) & 15);
                self.chr8(0);
                self.single(r[0] >> 4);
            }
            9 | 10 => {
                if mapper == 9 {
                    self.prg8(1, bank(0) & 15);
                    (2..5).for_each(|slot| self.prg8(slot, slot as i32 - 5));
                } else {
                    self.prg16(0, bank(0) & 15);
                    self.prg16(1, -1);
                }
                // Which of two banks each half has was decided by the last tile of a certain kind.
                self.chr4(0, bank(1 + (r[6] & 1) as usize) & 31);
                self.chr4(1, bank(3 + (r[7] & 1) as usize) & 31);
                self.vertical(r[5] & 1 == 0);
            }
            11 | 66 | 79 | 113 | 133 | 140 | 144 | 146 | 132 => {
                let (program, patterns) = match mapper {
                    11 | 144 => (bank(0) & 3, bank(0) >> 4),
                    66 => (bank(0) >> 4 & 3, bank(0) & 3),
                    140 => (bank(0) >> 4 & 3, bank(0) & 15),
                    133 => (bank(0) >> 2 & 1, bank(0) & 3),
                    113 => (bank(0) >> 3 & 7, bank(0) & 7 | bank(0) >> 3 & 8),
                    132 => (bank(0) >> 2 & 1, bank(0) & 3),
                    _ => (bank(0) >> 3 & 1, bank(0) & 7),
                };
                self.prg32(program);
                self.chr8(patterns);
                if mapper == 113 { self.vertical(r[0] & 0x80 != 0) } else { self.soldered() }
            }
            13 => {
                self.prg32(0);
                self.chr4(0, 0);
                self.chr4(1, bank(0) & 3);
                self.soldered();
            }
            18 => {
                (0..3).for_each(|i| self.prg8(1 + i, bank(i)));
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(8 + i)));
                match r[3] & 3 { 0 => self.vertical(false), 1 => self.vertical(true), n => self.single(n) }
            }
            19 | 210 => self.map_namco163(),
            21..=23 | 25 => {
                let (first, second) = if mapper != 22 && r[2] & 2 != 0 { (-2, bank(0)) } else { (bank(0), -2) };
                self.prg8(1, first & 31 | if first < 0 { !31 } else { 0 });
                self.prg8(2, bank(1) & 31);
                self.prg8(3, second & 31 | if second < 0 { !31 } else { 0 });
                self.prg8(4, -1);
                for i in 0..8 {
                    let page = bank(16 + 2 * i) & 15 | (bank(17 + 2 * i) & 31) << 4;
                    self.chr1(i, if mapper == 22 { page >> 1 } else { page });
                }
                match r[3] & if mapper == 22 { 1 } else { 3 } { 0 => self.vertical(true), 1 => self.vertical(false), n => self.single(n) }
            }
            24 | 26 => {
                self.prg16(0, bank(0) & 15);
                self.prg8(3, bank(1) & 31);
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(8 + i)));
                match r[2] >> 2 & 3 { 0 => self.vertical(true), 1 => self.vertical(false), n => self.single(n) }
            }
            28 => {
                // Outer and inner banks, by the size of the game.
                let (inner, outer, mode) = (bank(1) & 15, bank(4) << 1, r[2] >> 2 & 3);
                let size = (r[2] >> 4 & 3) as i32;
                let keep = (2 << size) - 1;
                let at = |upper: i32| match (mode, upper) {
                    (0 | 1, _) => outer & !keep | (inner << 1 | upper) & keep,
                    (2, 0) => outer,
                    (3, 1) => outer | 1,
                    _ => outer & !keep | inner & keep,
                };
                self.prg16(0, at(0));
                self.prg16(1, at(1));
                self.chr8(bank(0) & 3);
                match r[2] & 3 { 2 => self.vertical(true), 3 => self.vertical(false), n => self.single(n) }
            }
            32 => {
                let swapped = r[1] & 2 != 0;
                self.prg8(1, if swapped { -2 } else { bank(0) & 31 });
                self.prg8(2, bank(2) & 31);
                self.prg8(3, if swapped { bank(0) & 31 } else { -2 });
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(8 + i)));
                self.vertical(r[1] & 1 == 0);
            }
            33 | 48 => {
                self.prg8(1, bank(0) & 63);
                self.prg8(2, bank(1) & 63);
                self.prg16(1, -1);
                self.chr2(0, bank(2));
                self.chr2(1, bank(3));
                (0..4).for_each(|i| self.chr1(4 + i, bank(4 + i)));
                self.vertical(if mapper == 33 { r[0] & 0x40 == 0 } else { r[16] & 0x40 == 0 });
            }
            34 => {
                if self.has_patterns_in_rom() {
                    self.prg32(bank(0) & 1);
                    self.chr4(0, bank(1) & 15);
                    self.chr4(1, bank(2) & 15);
                } else {
                    self.prg32(bank(0));
                    self.chr8(0);
                }
                self.soldered();
            }
            41 => {
                self.prg32(bank(0) & 7);
                self.chr8(bank(0) >> 1 & 0xC | bank(1) & 3);
                self.vertical(r[0] & 0x20 == 0);
            }
            4 | 37 | 47 | 118 | 119 | 76 | 88 | 95 | 154 | 206 => self.map_mmc3(),
            64 => self.map_rambo(),
            65 => {
                (0..3).for_each(|i| self.prg8(1 + i, bank(i)));
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(8 + i)));
                self.vertical(r[3] & 0x80 == 0);
            }
            67 => {
                (0..4).for_each(|i| self.chr2(i, bank(i)));
                self.prg16(0, bank(5) & 15);
                self.prg16(1, -1);
                match r[4] & 3 { 0 => self.vertical(true), 1 => self.vertical(false), n => self.single(n) }
            }
            68 => {
                (0..4).for_each(|i| self.chr2(i, bank(i)));
                self.prg16(0, bank(7) & 15);
                self.prg16(1, -1);
                let pages: [usize; 4] = match r[6] & 3 { 0 => [0, 1, 0, 1], 1 => [0, 0, 1, 1], 2 => [0; 4], _ => [1; 4] };
                if r[6] & 0x10 != 0 {
                    (0..4).for_each(|i| self.names_from_chr(i, bank(4 + pages[i]) | 0x80));
                } else {
                    self.names(pages.map(|p| p as u8));
                }
            }
            69 => {
                match r[8] >> 6 {
                    0 | 2 => self.prg8(0, bank(8) & 63),
                    3 => {}
                    _ => self.no_program(0),
                }
                (0..3).for_each(|i| self.prg8(1 + i, bank(9 + i) & 63));
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(i)));
                match r[12] & 3 { 0 => self.vertical(true), 1 => self.vertical(false), n => self.single(n) }
            }
            70 | 152 | 78 | 89 => {
                let (program, patterns) = match mapper {
                    78 => (bank(0) & 7, bank(0) >> 4),
                    89 => (bank(0) >> 4 & 7, bank(0) & 7 | bank(0) >> 4 & 8),
                    _ => (bank(0) >> 4 & 7, bank(0) & 15),
                };
                self.prg16(0, program);
                self.prg16(1, -1);
                self.chr8(patterns);
                match mapper {
                    152 => self.single(r[0] >> 7),
                    89 => self.single(r[0] >> 3),
                    // Two boards have this number: one of them says so with the bit for four pages.
                    78 if self.header.sub == 3 || self.header.four => self.vertical(r[0] & 8 != 0),
                    78 => self.single(r[0] >> 3),
                    _ => self.soldered(),
                }
            }
            73 => {
                self.prg16(0, bank(0) & 15);
                self.prg16(1, -1);
                self.chr8(0);
                self.soldered();
            }
            75 | 151 => {
                (0..3).for_each(|i| self.prg8(1 + i, bank(2 * i) & 15));
                self.prg8(4, -1);
                self.chr4(0, bank(6) & 15 | (bank(1) & 2) << 3);
                self.chr4(1, bank(7) & 15 | (bank(1) & 4) << 2);
                if self.header.four { self.soldered() } else { self.vertical(r[1] & 1 == 0) }
            }
            80 | 82 => {
                let (programs, wide) = if mapper == 80 { ([10, 12, 14], false) } else { ([7, 8, 9], r[6] & 2 != 0) };
                for (i, from) in programs.into_iter().enumerate() {
                    self.prg8(1 + i, if mapper == 80 { bank(from) } else { bank(from + 3) >> 2 });
                }
                self.prg8(4, -1);
                for i in 0..2 {
                    self.chr2(if wide { 2 + i } else { i }, bank(i) >> 1);
                }
                for i in 0..4 {
                    self.chr1(if wide { i } else { 4 + i }, bank(2 + i));
                }
                self.vertical(r[6] & 1 != 0);
            }
            85 => {
                (0..3).for_each(|i| self.prg8(1 + i, bank(i) & 63));
                self.prg8(4, -1);
                (0..8).for_each(|i| self.chr1(i, bank(8 + i)));
                match r[3] & 3 { 0 => self.vertical(true), 1 => self.vertical(false), n => self.single(n) }
            }
            86 => {
                self.prg32(bank(0) >> 4 & 3);
                self.chr8(bank(0) & 3 | bank(0) >> 4 & 4);
                self.soldered();
            }
            92 => {
                self.prg16(0, 0);
                self.prg16(1, bank(0));
                self.chr8(bank(1));
                self.soldered();
            }
            141 => {
                self.prg32(bank(5));
                for i in 0..4 {
                    let from = if r[7] & 1 != 0 { 0 } else { i };
                    self.chr2(i, bank(from) | (bank(4) << 3 & 0x38));
                }
                match r[7] >> 1 & 3 { 0 => self.names([0, 1, 1, 1]), 1 => self.vertical(false), 2 => self.vertical(true), _ => self.single(0) }
            }
            184 => {
                self.prg32(0);
                self.chr4(0, bank(0) & 7);
                self.chr4(1, bank(0) >> 4 & 3 | 4);
                self.soldered();
            }
            228 => {
                let at = u16::from_le_bytes([r[0], r[1]]);
                // The third of four chips isn't there.
                let chip = (at >> 11 & 3) as i32;
                let bank16 = (at >> 6 & 31) as i32 | (if chip == 3 { 2 } else { chip }) << 5;
                if at & 0x20 != 0 {
                    self.prg16(0, bank16);
                    self.prg16(1, bank16);
                } else {
                    self.prg32(bank16 >> 1);
                }
                self.chr8((at as i32 & 15) << 2 | r[2] as i32 & 3);
                self.vertical(at & 0x2000 == 0);
            }
            234 => {
                let small = r[0] & 0x40 != 0;
                let (outer, inner) = (bank(0) & 15, bank(1));
                self.prg32(if small { outer & 14 | inner & 1 } else { outer });
                self.chr8(if small { (outer & 14) << 2 | inner >> 4 & 7 } else { outer << 2 | inner >> 4 & 3 });
                self.vertical(r[0] & 0x80 == 0);
            }
            _ => {}
        }
    }

    /// A read that a board notices.
    pub(crate) fn saw(&mut self, at: u16, value: u8) {
        if self.header.mapper == 234 {
            match at {
                0xFF80..=0xFF9F if self.r[0] & 0x3F == 0 => self.r[0] = value,
                0xFFE8..=0xFFF7 => self.r[1] = value,
                _ => return,
            }
            self.map();
        }
    }

    // MMC1.

    fn write_mmc1(&mut self, at: u16, value: u8, cycle: u64) {
        // Of two writes in a row it only sees the first. Of a time long ago is as good as never.
        let follows = u64::from_le_bytes(*self.r[16..24].first_chunk().unwrap_or(&[0; 8])) + 1 == cycle;
        self.r[16..24].copy_from_slice(&cycle.to_le_bytes());
        if value & 0x80 != 0 {
            (self.r[5], self.r[6]) = (0, 0);
            self.r[0] |= 0x0C;
        } else if !follows {
            self.r[5] |= (value & 1) << self.r[6];
            self.r[6] += 1;
            if self.r[6] >= 5 {
                self.r[at as usize >> 13 & 3] = self.r[5];
                (self.r[5], self.r[6]) = (0, 0);
                if self.header.mapper == 105 && self.r[1] & 0x10 != 0 {
                    (self.count, self.irq) = (0, false);
                }
            }
        }
    }

    fn map_mmc1(&mut self) {
        let r = self.r;
        let bank = |i: usize| r[i] as i32;
        match r[0] & 3 { 0 => self.single(0), 1 => self.single(1), 2 => self.vertical(true), _ => self.vertical(false) }
        if self.header.mapper == 105 {
            self.chr8(0);
            // Switched to the second half only after the first program has been there.
            if r[1] & 8 == 0 {
                return self.prg32(if r[1] & 0x10 != 0 && !self.enabled_once() { 0 } else { bank(1) >> 1 & 3 });
            }
            return self.programs_mmc1(8 | bank(3) & 7, 8);
        }
        if r[0] & 0x10 != 0 {
            self.chr4(0, bank(1));
            self.chr4(1, bank(2));
        } else {
            self.chr8(bank(1) >> 1);
        }
        // Boards with memory for patterns have lines left over: for more memory, and for programs of 512 KB.
        let ram = !self.has_patterns_in_rom();
        self.wram8(0, if ram && self.wram_size() > 16 * K { bank(1) as usize >> 2 & 3 } else if ram { bank(1) as usize >> 3 & 1 } else { 0 });
        let outer = if self.programs() > 32 { bank(1) & 0x10 } else { 0 };
        if self.programs() <= 4 {
            return self.prg32(0);
        }
        self.programs_mmc1(outer | bank(3) & 15, outer);
    }

    fn enabled_once(&self) -> bool {
        self.r[7] != 0
    }

    fn programs_mmc1(&mut self, bank: i32, outer: i32) {
        // Within the 256 KB, or as many as there are.
        let last = if self.header.mapper == 105 { 15 } else { outer | ((self.programs() as i32 / 2 - 1) & 15) };
        match self.r[0] >> 2 & 3 {
            2 => {
                self.prg16(0, outer);
                self.prg16(1, bank);
            }
            3 => {
                self.prg16(0, bank);
                self.prg16(1, last);
            }
            _ => self.prg32(bank >> 1),
        }
    }

    // MMC3 and its relatives. r[0] is what 0x8000 selects, r[1] the mirroring, r[8] to r[15] (and more) the banks.

    fn write_mmc3(&mut self, at: u16, value: u8) {
        let mapper = self.header.mapper;
        if mapper == 48 {
            match at & 0xE003 {
                a @ 0x8000..=0x8003 => self.r[a as usize & 3] = value,
                a @ 0xA000..=0xA003 => self.r[4 + (a as usize & 3)] = value,
                0xC000 => self.latch = !value as u32 & 0xFF,
                0xC001 => (self.count, self.reload) = (0, true),
                0xC002 => self.enabled = true,
                0xC003 => (self.enabled, self.irq) = (false, false),
                0xE000 => self.r[16] = value,
                _ => {}
            }
            return self.map();
        }
        if at < 0x8000 {
            if self.low_registers && at >= 0x6000 {
                self.r[2] = value;
                self.map();
            }
            return;
        }
        if is_namco(mapper) {
            if mapper == 154 {
                self.r[1] = value;
            }
            if at < 0xA000 {
                if at & 1 == 0 { self.r[0] = value & 7 } else { self.r[8 + (self.r[0] as usize & 7)] = value }
            }
            return self.map();
        }
        match at & 0xE001 {
            0x8000 => self.r[0] = value,
            0x8001 => {
                let bank = self.r[0] as usize & if mapper == 64 { 15 } else { 7 };
                self.r[8 + bank] = value;
            }
            0xA000 => self.r[1] = value,
            0xA001 => {}
            0xC000 => self.latch = value as u32,
            0xC001 => {
                self.reload = true;
                if mapper == 64 {
                    (self.r[3], self.scale) = (value & 1, 4);
                } else {
                    self.count = 0;
                }
            }
            0xE000 => (self.enabled, self.irq) = (false, false),
            _ => self.enabled = true,
        }
        self.map();
    }

    fn map_mmc3(&mut self) {
        let r = self.r;
        let bank = |i: usize| r[8 + i] as i32;
        let mapper = self.header.mapper;
        // The second half of the programs and patterns, for boards with more than one game.
        let (programs, outer_program, patterns, outer_pattern) = match mapper {
            37 => match r[2] & 7 {
                0..=2 => (7, 0, 0x7F, 0),
                3 => (7, 8, 0x7F, 0),
                7 => (7, 0x18, 0x7F, 0x80),
                _ => (15, 0x10, 0x7F, 0x80),
            },
            47 => (15, (r[2] as i32 & 1) << 4, 0x7F, (r[2] as i32 & 1) << 7),
            _ if is_namco(mapper) => (15, 0, 0x3F, 0),
            _ => (0xFF, 0, 0xFF, 0),
        };
        let last = (self.programs() as i32 - 1) & programs | outer_program;
        let (a, b) = (bank(6) & programs | outer_program, bank(7) & programs | outer_program);
        let swapped = r[0] & 0x40 != 0 && !is_namco(mapper);
        self.prg8(1, if swapped { last - 1 } else { a });
        self.prg8(2, b);
        self.prg8(3, if swapped { a } else { last - 1 });
        self.prg8(4, last);
        if mapper == 76 {
            (0..4).for_each(|i| self.chr2(i, bank(2 + i)));
            return self.soldered();
        }
        let turned = if r[0] & 0x80 != 0 && !is_namco(mapper) { 4 } else { 0 };
        for slot in 0..8 {
            let register = bank(if slot < 4 { slot >> 1 } else { slot - 2 });
            let mut page = if slot < 4 { register & !1 | slot as i32 & 1 } else { register };
            if matches!(mapper, 88 | 154) {
                // The sprites have the second 64 KB.
                page = page & 0x3F | if slot >= 4 { 0x40 } else { 0 };
            } else {
                page = page & patterns | outer_pattern;
            }
            let slot = slot ^ turned;
            if mapper == 119 && page & 0x40 != 0 { self.chr_ram1(slot, page & 7) } else { self.chr1(slot, page & if mapper == 119 { 0x3F } else { !0 }) }
        }
        match mapper {
            // The top bit of a pattern's bank is a line of the picture memory.
            118 => {
                let page = |slot: usize| (if turned == 0 { r[8 + (slot >> 1)] } else { r[10 + slot] }) >> 7;
                self.names([0, 1, 2, 3].map(page));
            }
            95 => self.names([0, 1, 2, 3].map(|slot| r[8 + (slot >> 1)] >> 5 & 1)),
            154 => self.single(r[1] >> 6),
            _ if is_namco(mapper) || self.header.four => self.soldered(),
            _ => self.vertical(r[1] & 1 == 0),
        }
    }

    fn map_rambo(&mut self) {
        let r = self.r;
        let bank = |i: usize| r[8 + i] as i32;
        let third = bank(15);
        let [a, b, c] = if r[0] & 0x40 != 0 { [third, bank(6), bank(7)] } else { [bank(6), bank(7), third] };
        [a, b, c, -1].into_iter().enumerate().for_each(|(i, bank)| self.prg8(1 + i, bank));
        let turned = if r[0] & 0x80 != 0 { 4 } else { 0 };
        for slot in 0..8 {
            let page = match slot {
                0..=3 if r[0] & 0x20 != 0 => bank([0, 8, 1, 9][slot]),
                0..=3 => bank(slot >> 1) & !1 | slot as i32 & 1,
                _ => bank(slot - 2),
            };
            self.chr1(slot ^ turned, page);
        }
        self.vertical(r[1] & 1 == 0);
    }

    /// A12 has gone up after some time.
    pub(crate) fn rise(&mut self) {
        if self.header.mapper == 64 {
            if self.r[3] == 0 {
                self.tick_rambo();
            }
            return;
        }
        let was = self.count > 0 || self.reload;
        self.count = if self.count == 0 || self.reload { self.latch } else { self.count - 1 };
        self.reload = false;
        // Some makers' chips interrupt only when it has become 0.
        if self.count == 0 && self.enabled && (was || self.header.sub != 4) {
            self.irq = true;
        }
    }

    fn tick_rambo(&mut self) {
        if self.reload {
            self.count = self.latch + if self.latch > 0 { 1 } else { 0 };
            self.reload = false;
        } else if self.count == 0 {
            self.count = self.latch;
        } else {
            self.count -= 1;
        }
        if self.count == 0 && self.enabled {
            self.irq = true;
        }
    }

    /// Whether the next times that A12 goes up may be the one that interrupts: the picture unit must not be behind then.
    pub fn is_near(&self) -> bool {
        self.watches && self.enabled && !self.irq && (self.reload || self.count <= self.near())
    }

    /// With tall sprites it may go up more than once in a line.
    fn near(&self) -> u32 {
        if self.r[TALL5] != 0 { 6 } else { 1 }
    }

    /// Lines until that may be so. 0: it is, or nothing will come.
    pub fn quiet_lines(&self) -> u32 {
        if !self.watches || !self.enabled || self.irq || self.is_near() { 0 } else if self.r[TALL5] != 0 { 1 } else { self.count - self.near() }
    }

    pub fn sprites_are(&mut self, tall: bool) {
        if self.watches || self.lines {
            self.r[TALL5] = tall as u8;
            if self.lines {
                self.map();
            }
        }
    }

    // MMC2 and MMC4.

    /// The picture unit has fetched the second byte of a line of a pattern.
    pub fn fetched(&mut self, at: u16) {
        let exact = self.header.mapper == 9 && at < 0x1000;
        let (half, latch) = match if exact { at } else { at & 0x1FF8 } {
            0x0FD8 => (6, 0),
            0x0FE8 => (6, 1),
            0x1FD8 => (7, 0),
            0x1FE8 => (7, 1),
            _ => return,
        };
        if self.r[half] != latch {
            self.r[half] = latch;
            self.map();
        }
    }

    // MMC5.

    fn write_mmc5(&mut self, at: u16, value: u8, cycle: u64) {
        match at {
            0x5000..=0x5015 => return self.extra.write(at, value, cycle),
            0x5100..=0x5107 => self.r[at as usize & 7] = value,
            0x5113..=0x5117 => self.r[PROGRAMS5 + at as usize - 0x5113] = value,
            0x5120..=0x512B => {
                self.r[PATTERNS5 + at as usize - 0x5120] = value;
                self.r[TILES_LAST] = (at >= 0x5128) as u8;
            }
            0x5130 => self.r[UPPER] = value,
            0x5203 => self.r[LINE5] = value,
            0x5204 => self.enabled = value & 0x80 != 0,
            0x5205 | 0x5206 => self.r[FACTORS + at as usize - 0x5205] = value,
            0x5C00..=0x5FFF if self.r[4] & 3 != 3 => {
                let to = self.own() + (at as usize & 0x3FF);
                self.mem[to] = value;
            }
            _ => {}
        }
        self.irq = self.enabled && self.irq_pending();
        if (0x5106..=0x5107).contains(&at) {
            let fill = self.own() + FILL;
            let colours = (self.r[7] & 3) * 0x55;
            self.mem[fill..fill + 960].fill(self.r[6]);
            self.mem[fill + 960..fill + 1024].fill(colours);
        }
        if (0x5100..0x5200).contains(&at) {
            self.map();
        }
    }

    fn irq_pending(&self) -> bool {
        self.reload
    }

    fn set_pending(&mut self, is: bool) {
        self.reload = is;
        self.irq = is && self.enabled;
    }

    fn map_mmc5(&mut self) {
        let r = self.r;
        self.wram8(0, r[PROGRAMS5] as usize & 7);
        // Banks of 32, 16 or 8 KB: each place has a register, the low bits come from the place.
        for slot in 1..5 {
            let (register, low) = match r[0] & 3 {
                0 => (4, 3),
                1 => (if slot < 3 { 2 } else { 4 }, 1),
                2 => match slot { 1 | 2 => (2, 1), 3 => (3, 0), _ => (4, 0) },
                _ => (slot, 0),
            };
            let bank = r[PROGRAMS5 + register];
            let page = bank as usize & 0x7F & !low | (slot - 1) & low;
            if bank & 0x80 != 0 || register == 4 { self.prg8(slot, page as i32) } else { self.wram8(slot, page & 7) }
        }
        let pattern = |i: usize| r[PATTERNS5 + i] as i32;
        // The number is that of the last page of its size.
        let step = 8 >> (r[1] & 3);
        let of_sprites = |slot: usize| pattern(slot | (step - 1)) * step as i32 + (slot & (step - 1)) as i32;
        let of_tiles = |slot: usize| pattern(8 + ((slot & 3) | (step - 1) & 3)) * step as i32 + (slot & (step - 1)) as i32;
        let upper = (r[UPPER] as i32 & 3) << 8;
        for slot in 0..8 {
            let (sprites, tiles) = (of_sprites(slot), of_tiles(slot));
            let more = if step == 1 { upper } else { 0 };
            self.sprites1(slot, sprites + more);
            // Only with tall sprites the tiles have banks of their own.
            let tiles = if r[TALL5] != 0 { tiles } else { sprites };
            self.chr1(slot, tiles + more);
        }
        for slot in 0..4 {
            match r[5] >> (2 * slot) & 3 {
                n @ (0 | 1) => self.names_from_page(slot, n),
                2 => self.names_from_own(slot, 0),
                _ => self.names_from_own(slot, FILL),
            }
        }
        self.own_attributes = r[4] & 3 == 1;
    }

    /// A line begins. `None`: the one before the picture, or the picture is over.
    pub fn line(&mut self, line: Option<u16>) {
        let Some(line) = line else {
            self.in_picture = false;
            return;
        };
        if !self.in_picture {
            self.in_picture = true;
            self.set_pending(false);
        } else if line == self.r[LINE5] as u16 && line != 0 {
            self.set_pending(true);
        }
        self.line = line;
    }

    // Jaleco SS88006: every register has half a byte.

    fn write_jaleco(&mut self, at: u16, value: u8) {
        let value = value & 15;
        let half = |old: u8, high: bool| if high { old & 0x0F | value << 4 } else { old & 0xF0 | value };
        let place = (at as usize >> 12) - 8;
        let register = at as usize & 3;
        let high = register & 1 != 0;
        match place {
            0 | 1 if place * 4 + register < 6 => {
                let to = place * 2 + register / 2;
                self.r[to] = half(self.r[to], high);
            }
            2..=5 => {
                let to = 8 + (place - 2) * 2 + register / 2;
                self.r[to] = half(self.r[to], high);
            }
            6 => self.latch = self.latch & !(15 << (4 * register)) | (value as u32) << (4 * register),
            7 => match register {
                0 => (self.count, self.irq) = (self.latch, false),
                1 => (self.enabled, self.r[4], self.irq) = (value & 1 != 0, value, false),
                2 => self.r[3] = value,
                _ => {}
            },
            _ => {}
        }
    }

    /// How many of the 16 bits of its counter count.
    fn width_jaleco(&self) -> u32 {
        match self.r[4] {
            r if r & 8 != 0 => 0x000F,
            r if r & 4 != 0 => 0x00FF,
            r if r & 2 != 0 => 0x0FFF,
            _ => 0xFFFF,
        }
    }

    // Namco 163.

    fn write_namco163(&mut self, at: u16, value: u8, cycle: u64) {
        match at {
            0x4800..=0x4FFF => self.extra.write(at, value, cycle),
            0x5000..=0x57FF => (self.count, self.irq) = (self.count & 0x7F00 | value as u32, false),
            0x5800..=0x5FFF => (self.count, self.enabled, self.irq) = (self.count & 0xFF | (value as u32 & 0x7F) << 8, value & 0x80 != 0, false),
            0x8000.. => {
                self.r[(at as usize - 0x8000) >> 11] = value;
                if at >= 0xF800 || at & 0xF800 == 0xE000 {
                    self.extra.write(at, value, cycle);
                }
            }
            _ => {}
        }
    }

    fn map_namco163(&mut self) {
        let r = self.r;
        let bank = |i: usize| r[i] as i32;
        (0..3).for_each(|i| self.prg8(1 + i, bank(12 + i) & 63));
        self.prg8(4, -1);
        for i in 0..8 {
            // From 0xE0 on it can be the console's picture memory, if that isn't forbidden for this half.
            let forbidden = self.header.mapper == 210 || r[13] & if i < 4 { 0x40 } else { 0x80 } != 0;
            if r[i] >= 0xE0 && !forbidden { self.tiles_from_page(i, r[i] & 1) } else { self.chr1(i, bank(i)) }
        }
        if self.header.mapper == 210 {
            match r[12] >> 6 {
                _ if self.header.sub == 1 => self.soldered(),
                0 => self.single(0),
                1 => self.vertical(true),
                2 => self.vertical(false),
                _ => self.single(1),
            }
            return;
        }
        for i in 0..4 {
            if r[8 + i] >= 0xE0 { self.names_from_page(i, r[8 + i] & 1) } else { self.names_from_chr(i, bank(8 + i)) }
        }
    }

    // Konami's boards.

    /// The same chip with its address lines in other places: the two lowest bits of a register's number.
    fn write_vrc4(&mut self, at: u16, value: u8) {
        let mapper = self.header.mapper;
        let bit = |a: u16, b: u16| (at >> a | at >> b) as usize & 1;
        let (low, high) = match mapper {
            21 => (bit(1, 6), bit(2, 7)),
            22 => (bit(1, 1), bit(0, 0)),
            23 => (bit(0, 2), bit(1, 3)),
            _ => (bit(1, 3), bit(0, 2)),
        };
        let register = high << 1 | low;
        match at >> 12 {
            8 => self.r[0] = value,
            9 if register < 2 || mapper == 22 => self.r[3] = value,
            9 => self.r[2] = value,
            10 => self.r[1] = value,
            n @ 11..=14 => self.r[16 + (n as usize - 11) * 4 + register] = value,
            15 => match register {
                0 => self.latch = self.latch & 0xF0 | value as u32 & 15,
                1 => self.latch = self.latch & 0x0F | (value as u32 & 15) << 4,
                2 => self.control_vrc(value),
                _ => self.acknowledge_vrc(),
            },
            _ => {}
        }
    }

    fn control_vrc(&mut self, value: u8) {
        (self.r[40], self.enabled, self.irq) = (value & 7, value & 2 != 0, false);
        if self.enabled {
            (self.count, self.scale) = (self.latch, 341);
        }
    }

    fn acknowledge_vrc(&mut self) {
        (self.enabled, self.irq) = (self.r[40] & AGAIN != 0, false);
    }

    fn write_vrc(&mut self, at: u16, value: u8, cycle: u64) {
        match self.header.mapper {
            // VRC6
            mapper @ (24 | 26) => {
                let register = if mapper == 26 { at & 0xF000 | at >> 1 & 1 | at << 1 & 2 } else { at & 0xF003 };
                match register {
                    0x8000..=0x8003 => self.r[0] = value,
                    0x9000..=0xB002 => self.extra.write(register, value, cycle),
                    0xB003 => self.r[2] = value,
                    0xC000..=0xC003 => self.r[1] = value,
                    0xD000..=0xE003 => self.r[8 + ((register >> 12) as usize - 13) * 4 + (register as usize & 3)] = value,
                    0xF000 => self.latch = value as u32,
                    0xF001 => self.control_vrc(value),
                    0xF002 => self.acknowledge_vrc(),
                    _ => {}
                }
            }
            // VRC7, without its sound.
            85 => {
                let second = (at >> 3 | at >> 4) as usize & 1;
                match at >> 12 {
                    8 => self.r[second] = value,
                    9 if second == 0 => self.r[2] = value,
                    n @ 10..=13 => self.r[8 + (n as usize - 10) * 2 + second] = value,
                    14 if second == 0 => self.r[3] = value,
                    14 => self.latch = value as u32,
                    15 if second == 0 => self.control_vrc(value),
                    15 => self.acknowledge_vrc(),
                    _ => {}
                }
            }
            // VRC3: a counter of 16 bits.
            73 => match at >> 12 {
                n @ 8..=11 => {
                    let shift = 4 * (n as u32 - 8);
                    self.latch = self.latch & !(15 << shift) | (value as u32 & 15) << shift;
                }
                12 => {
                    (self.r[40], self.enabled, self.irq) = (value & 7, value & 2 != 0, false);
                    if self.enabled {
                        self.count = self.latch;
                    }
                }
                13 => self.acknowledge_vrc(),
                15 => self.r[0] = value,
                _ => {}
            },
            // VRC1
            _ if at >= 0x8000 => self.r[(at as usize >> 12) - 8] = value,
            _ => {}
        }
    }

    // Counters that count cycles.

    /// Whether it can't be of a machine that is at this cycle.
    pub(crate) fn is_far(&self, cycle: u64) -> bool {
        self.clock.abs_diff(cycle) > 1 << 17
    }

    /// Up to this cycle.
    pub fn clock_to(&mut self, cycle: u64) {
        let n = cycle.saturating_sub(self.clock).min(1 << 24) as u32;
        self.clock = cycle;
        if n == 0 {
            return;
        }
        match self.header.mapper {
            21 | 23..=26 | 85 if self.enabled => {
                let ticks = if self.r[40] & BY_CYCLES != 0 {
                    n
                } else {
                    // Three for each cycle, 341 a line.
                    let left = self.scale - 3 * n as i32;
                    if left > 0 {
                        self.scale = left;
                        0
                    } else {
                        let lines = -left / 341 + 1;
                        self.scale = left + 341 * lines;
                        lines as u32
                    }
                };
                self.count += ticks;
                if self.count > 0xFF {
                    self.irq = true;
                    self.count = self.latch + (self.count - 0x100) % (0x100 - self.latch.min(0xFF));
                }
            }
            73 if self.enabled => {
                let end = if self.r[40] & BY_CYCLES != 0 { 0x100 } else { 0x1_0000 };
                let (upper, mut low) = (self.count & !(end - 1), self.count % end + n);
                if low >= end {
                    self.irq = true;
                    let from = self.latch % end;
                    low = from + (low - end) % (end - from);
                }
                self.count = upper | low;
            }
            69 if self.reload => {
                if n > self.count && self.enabled {
                    self.irq = true;
                }
                self.count = self.count.wrapping_sub(n) & 0xFFFF;
            }
            18 if self.enabled => {
                let bits = self.width_jaleco();
                let now = self.count & bits;
                if n > now {
                    self.irq = true;
                }
                self.count = self.count & !bits | now.wrapping_sub(n) & bits;
            }
            19 if self.enabled => {
                self.count = (self.count + n).min(0x7FFF);
                self.irq |= self.count == 0x7FFF;
            }
            65 if self.enabled => {
                if self.count > 0 && n >= self.count {
                    self.irq = true;
                }
                self.count = self.count.saturating_sub(n);
            }
            67 if self.enabled => {
                if n > self.count {
                    (self.irq, self.enabled, self.count) = (true, false, 0xFFFF);
                } else {
                    self.count -= n;
                }
            }
            64 if self.r[3] != 0 => {
                self.scale -= n as i32;
                while self.scale <= 0 {
                    self.scale += 4;
                    self.tick_rambo();
                }
            }
            105 if self.r[1] & 0x10 == 0 => {
                self.r[7] = 1;
                self.count = self.count.saturating_add(n);
                // The four switches at the cabinet as in the finals: 6 min 15 s.
                self.irq |= self.count >= 0x2800_0000;
            }
            _ => {}
        }
        if self.header.mapper == 105 && self.r[1] & 0x10 == 0 {
            self.r[7] = 1;
        }
    }

    /// The cycle in which its counter interrupts, at the latest: before that nobody needs to look. As long as it waits for an answer: none.
    pub fn next(&self) -> u64 {
        if self.irq {
            return u64::MAX;
        }
        let cycles = match self.header.mapper {
            21 | 23..=26 | 85 if self.enabled => {
                let ticks = 0x100 - self.count.min(0xFF);
                if self.r[40] & BY_CYCLES != 0 { ticks } else { (self.scale.max(0) as u32 + 341 * (ticks - 1)).div_ceil(3) }
            }
            73 if self.enabled => {
                let end = if self.r[40] & BY_CYCLES != 0 { 0x100 } else { 0x1_0000 };
                end - self.count % end
            }
            69 if self.enabled && self.reload => self.count + 1,
            18 if self.enabled => (self.count & self.width_jaleco()) + 1,
            19 if self.enabled => 0x7FFF - self.count.min(0x7FFE),
            65 if self.enabled && self.count > 0 => self.count,
            67 if self.enabled => self.count + 1,
            64 if self.r[3] != 0 && self.enabled => self.scale.max(1) as u32,
            105 if self.r[1] & 0x10 == 0 => 0x2800_0000 - self.count.min(0x27FF_FFFF),
            _ => return u64::MAX,
        };
        self.clock + cycles.max(1) as u64
    }
}
