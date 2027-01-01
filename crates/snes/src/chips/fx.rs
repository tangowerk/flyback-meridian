//! Super FX (GSU): a processor of its own kind in the cartridge that computes pictures into the memory there. Sixteen registers, instructions of one byte with prefixes, a cache of 512 bytes
//! for its program, and one of a row of dots for its picture. Written from fullsnes.
//!
//! It runs while the console does something else, and has ROM and RAM for itself then, if the program says so. Its time is counted by the tables: what comes from the cache takes a cycle, and
//! the ROM and the RAM have a place where one access can wait while the program goes on.

use alloc::boxed::Box;

use super::{MOST, Partner};
use crate::cart::{Cart, Kind, Page};
use crate::state::kept;

const ZERO: u16 = 1 << 1;
const CARRY: u16 = 1 << 2;
const SIGN: u16 = 1 << 3;
const OVER: u16 = 1 << 4;
const GO: u16 = 1 << 5;
const ALT1: u16 = 1 << 8;
const ALT2: u16 = 1 << 9;
const WITH: u16 = 1 << 12;
const CALL: u16 = 1 << 15;

/// Who has the memory: bits of the mode of the screen.
const RAM: u8 = 8;
const ROM: u8 = 16;

#[derive(Clone)]
pub struct Fx {
    /// In clocks of the console.
    time: u64,
    /// The lower half of a register, until the console writes the upper one.
    latch: u8,
    r: [u16; 16],
    flags: u16,
    /// Of the next instruction: the registers that it takes from and gives to.
    from: u8,
    to: u8,
    /// The byte behind the one that is being done: it is always done, too, even behind a jump.
    next: u8,
    jumped: bool,

    bank: u8,
    rom_bank: u8,
    ram_bank: u8,
    config: u8,
    base: u8,
    fast: bool,
    mode: u8,
    cache_at: u16,
    cache: Box<[u8; 512]>,
    /// Which of its rows of 16 bytes are there.
    there: u32,

    colour: u8,
    plot: u8,
    /// The byte at R14, and since when it is there.
    ahead: u8,
    ahead_at: u64,
    /// Until then the RAM has something to do, and where it was last.
    ram_until: u64,
    last: u16,

    /// Eight dots that aren't in the RAM yet, and which of them there are.
    row: [u8; 8],
    row_x: u8,
    row_y: u8,
    dots: u8,

    /// What the console's memory map says: whether this has the ROM.
    taken: bool,
}
kept!(Fx {
    time latch r flags from to next jumped bank rom_bank ram_bank config base fast mode cache_at cache there colour plot ahead ahead_at ram_until last row row_x row_y dots;
    taken
});

impl Fx {
    pub fn new() -> Fx {
        Fx {
            time: 0, latch: 0, r: [0; 16], flags: 0, from: 0, to: 0, next: 1, jumped: false, bank: 0, rom_bank: 0, ram_bank: 0, config: 0, base: 0, fast: false, mode: 0, cache_at: 0, cache: Box::new([0; 512]),
            there: 0, colour: 0, plot: 0, ahead: 0, ahead_at: 0, ram_until: 0, last: 0, row: [0; 8], row_x: 0, row_y: 0, dots: 0, taken: false,
        }
    }

    /// Whether the console finds something else than memory there.
    fn has(&self, what: u8) -> bool {
        self.flags & GO != 0 && self.mode & what != 0
    }

    // The side of the console.

    // Its own side.

    /// Clocks of one of its cycles, and cycles of a byte of ROM or RAM.
    #[inline(always)]
    fn speed(&self) -> (u64, u64) {
        if self.fast { (1, 5) } else { (2, 3) }
    }

    #[inline(always)]
    fn spend(&mut self, cycles: u64) {
        self.time += cycles * self.speed().0;
    }

    fn memory(&self, bank: u8, at: u16, cart: &Cart) -> u8 {
        let at = at as usize;
        match bank {
            0..0x40 => cart.rom.get(((bank as usize) << 15 | at & 0x7FFF) % cart.rom.len().max(1)).copied().unwrap_or(0),
            0x40..0x60 => cart.rom.get(((bank as usize & 0x1F) << 16 | at) % cart.rom.len().max(1)).copied().unwrap_or(0),
            0x70..0x72 => cart.ram.get(((bank as usize & 1) << 16 | at) & cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0),
            _ => 0,
        }
    }

    /// The next byte of the program, by the cache if it is in its reach.
    #[inline(always)]
    fn fetch(&mut self, cart: &Cart) -> u8 {
        let at = self.r[15];
        let inside = at.wrapping_sub(self.cache_at);
        if inside < 512 {
            let place = at as usize & 511;
            if self.there >> (place / 16) & 1 == 0 {
                self.fill(at, cart);
            }
            self.spend(1);
            return self.cache[place];
        }
        self.spend(self.speed().1);
        self.memory(self.bank, at, cart)
    }

    #[inline(never)]
    fn fill(&mut self, at: u16, cart: &Cart) {
        let start = at & !15;
        for n in 0..16 {
            self.cache[(start + n) as usize & 511] = self.memory(self.bank, start + n, cart);
        }
        self.there |= 1 << (at >> 4 & 31);
        self.spend(16 * self.speed().1);
    }

    fn set_cache(&mut self, at: u16) {
        (self.cache_at, self.there) = (at & !15, 0);
    }

    /// The byte behind the instruction, or the one behind that.
    fn operand(&mut self, cart: &Cart) -> u8 {
        let value = self.next;
        self.r[15] = self.r[15].wrapping_add(1);
        self.next = self.fetch(cart);
        value
    }

    fn wide(&mut self, cart: &Cart) -> u16 {
        u16::from_le_bytes([self.operand(cart), self.operand(cart)])
    }

    fn look_ahead(&mut self, cart: &Cart) {
        self.ahead = self.memory(self.rom_bank, self.r[14], cart);
        self.ahead_at = self.time + self.speed().0 * self.speed().1;
    }

    fn rom_byte(&mut self) -> u8 {
        self.time = self.time.max(self.ahead_at);
        self.ahead
    }

    #[inline(always)]
    fn set(&mut self, register: u8, value: u16, cart: &Cart) {
        self.r[register as usize & 15] = value;
        match register {
            14 => self.look_ahead(cart),
            15 => self.jumped = true,
            _ => {}
        }
    }

    /// The result of an instruction.
    #[inline(always)]
    fn give(&mut self, value: u16, cart: &Cart) {
        self.set(self.to, value, cart);
    }

    #[inline(always)]
    fn give_signed(&mut self, value: u16, cart: &Cart) {
        self.signs(value);
        self.give(value, cart);
    }

    #[inline(always)]
    fn signs(&mut self, value: u16) {
        self.flags = self.flags & !(ZERO | SIGN) | if value == 0 { ZERO } else { 0 } | if value & 0x8000 != 0 { SIGN } else { 0 };
    }

    #[inline(always)]
    fn flag(&mut self, flag: u16, is: bool) {
        self.flags = self.flags & !flag | if is { flag } else { 0 };
    }

    /// Reading waits for what is still written.
    fn load(&mut self, at: u16, two: bool, cart: &Cart) -> u16 {
        self.time = self.time.max(self.ram_until);
        self.last = at;
        let bank = 0x70 | self.ram_bank;
        let low = self.memory(bank, at, cart) as u16;
        self.spend(self.speed().1 * (1 + two as u64));
        if two { low | (self.memory(bank, at ^ 1, cart) as u16) << 8 } else { low }
    }

    /// Writing is done beside the program.
    fn store(&mut self, at: u16, value: u16, two: bool, cart: &mut Cart) {
        self.time = self.time.max(self.ram_until);
        self.last = at;
        let bank = (self.ram_bank as u32) << 16;
        put(cart, bank | at as u32, value as u8);
        if two {
            put(cart, bank | (at ^ 1) as u32, (value >> 8) as u8);
        }
        let (clocks, cycles) = self.speed();
        self.ram_until = self.time + clocks * cycles * (1 + two as u64);
    }

    // The picture.

    /// Bits of a dot.
    fn deep(&self) -> usize {
        match self.mode & 3 { 0 => 2, 3 => 8, _ => 4 }
    }

    /// Where the row of a tile with this dot is in the RAM.
    fn place(&self, x: u8, y: u8) -> u32 {
        let (x, y) = (x as u32, y as u32);
        let high = if self.plot & 0x10 != 0 { 3 } else { self.mode >> 2 & 1 | self.mode >> 4 & 2 };
        let tile = match high {
            0 => (x >> 3) * 16 + (y >> 3),
            1 => (x >> 3) * 20 + (y >> 3),
            2 => (x >> 3) * 24 + (y >> 3),
            _ => (y >> 7) * 0x200 + (x >> 7) * 0x100 + (y >> 3 & 15) * 16 + (x >> 3 & 15),
        };
        tile * 8 * self.deep() as u32 + ((self.base as u32) << 10) + (y & 7) * 2
    }

    fn set_colour(&mut self, value: u8) {
        let value = if self.plot & 4 != 0 { value & 0xF0 | value >> 4 } else { value };
        self.colour = if self.plot & 8 != 0 { self.colour & 0xF0 | value & 15 } else { value };
    }

    fn plot(&mut self, cart: &mut Cart) {
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        self.r[1] = self.r[1].wrapping_add(1);
        let deep = self.deep();
        let mut colour = self.colour;
        if self.plot & 2 != 0 && deep != 8 && (x ^ y) & 1 != 0 {
            colour >>= 4;
        }
        let counts = match deep { 2 => 3, 8 if self.plot & 8 == 0 => 0xFF, _ => 15 };
        if self.plot & 1 == 0 && colour & counts == 0 {
            return;
        }
        if self.dots != 0 && (self.row_x, self.row_y) != (x & !7, y) {
            self.flush(cart);
        }
        (self.row_x, self.row_y) = (x & !7, y);
        self.row[x as usize & 7] = colour;
        self.dots |= 0x80 >> (x & 7);
        if self.dots == 0xFF {
            self.flush(cart);
        }
    }

    #[inline(never)]
    fn flush(&mut self, cart: &mut Cart) {
        let dots = core::mem::take(&mut self.dots);
        if dots == 0 {
            return;
        }
        self.time = self.time.max(self.ram_until);
        let (at, deep) = (self.place(self.row_x, self.row_y), self.deep());
        for plane in 0..deep {
            let at = at + (plane as u32 / 2) * 16 + (plane as u32 & 1);
            let new = self.row.iter().fold(0, |bits, dot| bits << 1 | dot >> plane & 1);
            let old = cart.ram.get(at as usize & cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0);
            put(cart, at, new & dots | old & !dots);
        }
        let (clocks, cycles) = self.speed();
        // What isn't whole has to be read before.
        self.ram_until = self.time + clocks * cycles * deep as u64 * if dots == 0xFF { 1 } else { 2 };
    }

    fn look_at_dot(&mut self, cart: &mut Cart) -> u16 {
        self.flush(cart);
        self.time = self.time.max(self.ram_until);
        let (x, y) = (self.r[1] as u8, self.r[2] as u8);
        let (at, deep) = (self.place(x, y), self.deep());
        self.spend(self.speed().1 * deep as u64);
        (0..deep as u32).fold(0, |all, plane| {
            let byte = cart.ram.get((at + plane / 2 * 16 + (plane & 1)) as usize & cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0);
            all | ((byte >> (7 - (x & 7)) & 1) as u16) << plane
        })
    }

    /// Whether the next instruction needs memory that the console has just now.
    fn waits(&self) -> bool {
        let in_ram = self.bank >= 0x70;
        let cached = self.r[15].wrapping_sub(self.cache_at) < 512 && self.there >> (self.r[15] >> 4 & 31) & 1 != 0;
        let (no_rom, no_ram) = (self.mode & ROM == 0, self.mode & RAM == 0);
        if !cached && if in_ram { no_ram } else { no_rom } {
            return true;
        }
        let alt = self.flags & (ALT1 | ALT2) != 0;
        match self.next {
            0x30..=0x3B | 0x40..=0x4B | 0x4C | 0x90 => no_ram,
            0xA0..=0xAF | 0xF0..=0xFF => no_ram && alt,
            0xEF => no_rom,
            0xDF => no_rom && !alt,
            _ => false,
        }
    }

    fn step(&mut self, cart: &mut Cart) {
        let op = self.next;
        self.next = self.fetch(cart);
        self.jumped = false;
        let n = op & 15;
        let (alt1, alt2) = (self.flags & ALT1 != 0, self.flags & ALT2 != 0);
        let source = self.r[self.from as usize & 15];
        // Prefixes and jumps leave what was said for the instruction behind them.
        let mut keeps = false;
        match op {
            // STOP: what is still on the way comes to the RAM.
            0x00 => {
                self.flush(cart);
                self.flags = self.flags & !GO | CALL;
            }
            0x01 => {}
            0x02 => {
                if self.cache_at != self.r[15] & !15 {
                    self.set_cache(self.r[15]);
                }
            }
            0x03 => {
                self.flag(CARRY, source & 1 != 0);
                self.give_signed(source >> 1, cart);
            }
            0x04 => {
                let carry = self.flags & CARRY != 0;
                self.flag(CARRY, source & 0x8000 != 0);
                self.give_signed(source << 1 | carry as u16, cart);
            }
            0x05..=0x0F => {
                let far = self.operand(cart) as i8 as u16;
                let (zero, carry, sign, over) = (self.flags & ZERO != 0, self.flags & CARRY != 0, self.flags & SIGN != 0, self.flags & OVER != 0);
                let is = match op {
                    5 => true,
                    6 => sign == over,
                    7 => sign != over,
                    8 => !zero,
                    9 => zero,
                    10 => !sign,
                    11 => sign,
                    12 => !carry,
                    13 => carry,
                    14 => !over,
                    _ => over,
                };
                if is {
                    (self.r[15], self.jumped) = (self.r[15].wrapping_add(far), true);
                }
                keeps = true;
            }
            0x10..=0x1F => {
                if self.flags & WITH != 0 {
                    self.set(n, source, cart);
                } else {
                    (self.to, keeps) = (n, true);
                }
            }
            0x20..=0x2F => {
                (self.to, self.from, keeps) = (n, n, true);
                self.flags |= WITH;
            }
            0x30..=0x3B => self.store(self.r[n as usize], source, !alt1, cart),
            0x3C => {
                self.r[12] = self.r[12].wrapping_sub(1);
                self.signs(self.r[12]);
                if self.r[12] != 0 {
                    (self.r[15], self.jumped) = (self.r[13], true);
                }
            }
            0x3D..=0x3F => {
                self.flags |= if op & 1 != 0 { ALT1 } else { 0 } | if op & 2 != 0 { ALT2 } else { 0 };
                keeps = true;
            }
            0x40..=0x4B => {
                let value = self.load(self.r[n as usize], !alt1, cart);
                self.give(value, cart);
            }
            0x4C => {
                if alt1 {
                    let value = self.look_at_dot(cart);
                    self.give_signed(value, cart);
                } else {
                    self.plot(cart);
                }
            }
            0x4D => self.give_signed(source.rotate_left(8), cart),
            0x4E => {
                if alt1 { self.plot = source as u8 & 0x1F } else { self.set_colour(source as u8) }
            }
            0x4F => self.give_signed(!source, cart),
            0x50..=0x6F => {
                let minus = op >= 0x60;
                // CMP is where adding has an addition with a carry to a number.
                let compares = minus && alt1 && alt2;
                let with = if alt2 && !compares { n as u16 } else { self.r[n as usize] };
                let carry = self.flags & CARRY != 0;
                let b = if minus { !with } else { with };
                let more = if alt1 && !compares { carry } else { minus };
                let all = source as u32 + b as u32 + more as u32;
                let value = all as u16;
                self.flag(CARRY, all > 0xFFFF);
                self.flag(OVER, !(source ^ b) & (source ^ value) & 0x8000 != 0);
                self.signs(value);
                if !compares {
                    self.give(value, cart);
                }
            }
            0x70 => {
                let value = self.r[7] & 0xFF00 | self.r[8] >> 8;
                self.flag(SIGN, value & 0x8080 != 0);
                self.flag(OVER, value & 0xC0C0 != 0);
                self.flag(CARRY, value & 0xE0E0 != 0);
                self.flag(ZERO, value & 0xF0F0 != 0);
                self.give(value, cart);
            }
            0x71..=0x7F => {
                let with = if alt2 { n as u16 } else { self.r[n as usize] };
                self.give_signed(source & if alt1 { !with } else { with }, cart);
            }
            0x80..=0x8F => {
                let with = if alt2 { n as u16 } else { self.r[n as usize] };
                if self.config & 0x20 == 0 {
                    self.spend(1);
                }
                let value = if alt1 { (source & 0xFF) * (with & 0xFF) } else { (source as i8 as i16 * with as i8 as i16) as u16 };
                self.give_signed(value, cart);
            }
            0x90 => self.store(self.last, source, true, cart),
            0x91..=0x94 => self.r[11] = self.r[15].wrapping_add(n as u16),
            0x95 => self.give_signed(source as i8 as u16, cart),
            0x96 => {
                self.flag(CARRY, source & 1 != 0);
                // The other way to halve ends at 0.
                let value = if alt1 && source == 0xFFFF { 0 } else { (source as i16 >> 1) as u16 };
                self.give_signed(value, cart);
            }
            0x97 => {
                let carry = self.flags & CARRY != 0;
                self.flag(CARRY, source & 1 != 0);
                self.give_signed(source >> 1 | (carry as u16) << 15, cart);
            }
            0x98..=0x9D => {
                let to = self.r[n as usize];
                if alt1 {
                    self.bank = to as u8 & 0x7F;
                    self.r[15] = source;
                    self.set_cache(source);
                } else {
                    self.r[15] = to;
                }
                self.jumped = true;
            }
            0x9E => {
                let value = source & 0xFF;
                self.give(value, cart);
                self.signs(value << 8);
            }
            0x9F => {
                self.spend(if self.config & 0x20 == 0 { 7 } else { 3 });
                let all = source as i16 as i32 * self.r[6] as i16 as i32;
                if alt1 {
                    self.r[4] = all as u16;
                }
                self.flag(CARRY, all & 0x8000 != 0);
                self.give_signed((all >> 16) as u16, cart);
            }
            0xA0..=0xAF => {
                let value = self.operand(cart);
                if alt1 {
                    let value = self.load(value as u16 * 2, true, cart);
                    self.set(n, value, cart);
                } else if alt2 {
                    self.store(value as u16 * 2, self.r[n as usize], true, cart);
                } else {
                    self.set(n, value as i8 as u16, cart);
                }
            }
            0xB0..=0xBF => {
                if self.flags & WITH != 0 {
                    let value = self.r[n as usize];
                    self.flag(OVER, value & 0x80 != 0);
                    self.give_signed(value, cart);
                } else {
                    (self.from, keeps) = (n, true);
                }
            }
            0xC0 => {
                let value = source >> 8;
                self.give(value, cart);
                self.signs(value << 8);
            }
            0xC1..=0xCF => {
                let with = if alt2 { n as u16 } else { self.r[n as usize] };
                self.give_signed(if alt1 { source ^ with } else { source | with }, cart);
            }
            0xD0..=0xDE | 0xE0..=0xEE => {
                let value = self.r[n as usize].wrapping_add(if op < 0xE0 { 1 } else { 0xFFFF });
                self.signs(value);
                self.set(n, value, cart);
            }
            0xDF => match (alt2, alt1) {
                (true, true) => self.rom_bank = source as u8 & 0x7F,
                (true, false) => {
                    self.time = self.time.max(self.ram_until);
                    self.ram_bank = source as u8 & 1;
                }
                _ => {
                    let value = self.rom_byte();
                    self.set_colour(value);
                }
            },
            0xEF => {
                let byte = self.rom_byte() as u16;
                let value = match (alt2, alt1) {
                    (false, false) => byte,
                    (false, true) => byte << 8 | source & 0xFF,
                    (true, false) => source & 0xFF00 | byte,
                    _ => byte as u8 as i8 as u16,
                };
                self.give(value, cart);
            }
            0xF0..=0xFF => {
                let value = self.wide(cart);
                if alt1 {
                    let value = self.load(value, true, cart);
                    self.set(n, value, cart);
                } else if alt2 {
                    self.store(value, self.r[n as usize], true, cart);
                } else {
                    self.set(n, value, cart);
                }
            }
        }
        if !keeps {
            (self.from, self.to) = (0, 0);
            self.flags &= !(ALT1 | ALT2 | WITH);
        }
        if !self.jumped {
            self.r[15] = self.r[15].wrapping_add(1);
        }
    }
}

impl Partner for Fx {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(self.clone())
    }

    fn reset(&mut self, _: &Cart) {
        *self = Fx { time: self.time, ..Fx::new() };
    }

    fn is_sound(&self) -> bool {
        let soon = self.time.saturating_add(0x1_0000);
        self.time < 1 << 50 && self.from < 16 && self.to < 16 && self.ahead_at < soon && self.ram_until < soon
    }

    fn takes_rom(&mut self) -> Option<bool> {
        let has = self.has(ROM);
        (core::mem::replace(&mut self.taken, has) != has).then_some(has)
    }

    fn settle(&mut self, _: &Cart) {
        self.taken = self.has(ROM);
    }

    fn calls(&self) -> bool {
        self.flags & CALL != 0 && self.config & 0x80 == 0
    }

    fn read(&mut self, at: u16, _: &Cart) -> Option<u8> {
        if !(0x3000..0x3500).contains(&at) {
            return None;
        }
        if let 0x3100..=0x32FF = at {
            return Some(self.cache[(at.wrapping_sub(0x3100).wrapping_add(self.cache_at)) as usize & 511]);
        }
        Some(match at & 0x3F {
            n @ 0..0x20 => self.r[n as usize / 2].to_le_bytes()[n as usize & 1],
            0x20 | 0x30 => self.flags as u8,
            0x21 | 0x31 => {
                let value = (self.flags >> 8) as u8;
                self.flags &= !CALL;
                value
            }
            0x24 | 0x34 => self.bank,
            0x26 | 0x36 => self.rom_bank,
            0x2B | 0x3B => 4,
            0x2C | 0x3C => self.ram_bank,
            0x2E | 0x3E => self.cache_at as u8,
            0x2F | 0x3F => (self.cache_at >> 8) as u8,
            _ => 0,
        })
    }

    fn write(&mut self, at: u16, value: u8, cart: &mut Cart) {
        if !(0x3000..0x3500).contains(&at) {
            return;
        }
        if let 0x3100..=0x32FF = at {
            let at = at.wrapping_sub(0x3100).wrapping_add(self.cache_at) as usize & 511;
            self.cache[at] = value;
            if at & 15 == 15 {
                self.there |= 1 << (at / 16);
            }
            return;
        }
        match at & 0x3F {
            n @ 0..0x20 => {
                let register = n as usize / 2;
                if n & 1 == 0 {
                    self.latch = value;
                    return;
                }
                self.r[register] = u16::from_le_bytes([self.latch, value]);
                if register == 14 {
                    self.look_ahead(cart);
                }
                if register == 15 {
                    (self.flags, self.next, self.jumped) = (self.flags | GO, 1, false);
                }
            }
            0x20 | 0x30 => {
                let went = self.flags & GO != 0;
                self.flags = self.flags & 0xFF00 | value as u16 & 0x3E;
                if went && value & GO as u8 == 0 || value & GO as u8 == 0 {
                    (self.cache_at, self.there) = (0, 0);
                }
            }
            0x24 | 0x34 => self.bank = value & 0x7F,
            0x27 | 0x37 => self.config = value,
            0x28 | 0x38 => self.base = value,
            0x29 | 0x39 => self.fast = value & 1 != 0,
            0x2A | 0x3A => self.mode = value,
            _ => {}
        }
    }

    fn look(&mut self, at: u32, _: bool, cart: &Cart) -> Option<u8> {
        if self.has(RAM) { None } else { cart.ram.get(at as usize & cart.ram.len().wrapping_sub(1)).copied() }
    }

    fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        if !self.has(RAM) {
            put(cart, at, value);
        }
    }

    fn vector(&self, at: u32) -> Option<u8> {
        Some(if at & 1 != 0 { 1 } else { match at & 15 { 4 => 4, 10 => 8, 14 => 12, _ => 0 } })
    }

    fn page(&self, cart: &Cart, number: usize) -> Page {
        let (bank, part) = (number >> 3 & 0xFF, number & 7);
        let rom = |at: usize| Page { at: cart.mirrored(at) as u32, kind: if self.has(ROM) { Kind::Vectors } else { Kind::Rom }, clocks: 8 };
        let ram = |at: usize| Page { at: at as u32, kind: Kind::Shared, clocks: 8 };
        match (bank & 0x7F, part) {
            (0..0x40, 3) => ram(0),
            (0..0x40, 4..) => rom((bank & 0x3F) << 15 | (part & 3) << 13),
            (0x40..0x60, _) => rom((bank & 0x1F) << 16 | part << 13),
            (0x60..0x7E, _) => ram((bank & 1) << 16 | part << 13),
            (0x7E.., _) if bank >= 0x80 => ram((bank & 1) << 16 | part << 13),
            _ => cart.page(number),
        }
    }

    fn run(&mut self, until: u64, cart: &mut Cart) {
        if self.flags & GO == 0 || self.time >= until {
            self.time = self.time.max(until);
            return;
        }
        self.time = self.time.max(until.saturating_sub(MOST));
        let free = self.mode & (ROM | RAM) == ROM | RAM;
        while self.time < until && self.flags & GO != 0 {
            if !free && self.waits() {
                self.time = until;
                return;
            }
            self.step(cart);
        }
        if self.flags & GO == 0 {
            self.time = self.time.max(until);
        }
    }
}

fn put(cart: &mut Cart, at: u32, value: u8) {
    let at = at as usize & cart.ram.len().wrapping_sub(1);
    if let Some(byte) = cart.ram.get_mut(at) {
        cart.written |= *byte != value;
        *byte = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::with_header;
    use alloc::vec::Vec;

    fn with(program: &[u8]) -> (Fx, Cart) {
        let mut rom = with_header(0x8_0000, 0x7FC0, 0x20, 0x15, 0);
        rom[0x1000..][..program.len()].copy_from_slice(program);
        rom[0x1_2345] = 0x9A;
        let mut cart = Cart::new(&rom).unwrap();
        let mut fx = Fx::new();
        // 16 colours, 128 lines, all memory for it, from 0x400 on.
        for (at, value) in [(0x3034, 0), (0x3038, 1), (0x3039, 1), (0x303A, 0x19), (0x301E, 0x00), (0x301F, 0x90)] {
            fx.write(at, value, &mut cart);
        }
        (fx, cart)
    }

    #[test]
    fn computes_and_draws() {
        let (mut fx, mut cart) = with(&[
            0xA0, 0x25, 0x4E, // R0 = 25, the colour is that
            0xF1, 0x08, 0x00, 0xA2, 0x0B, // dot 8 in line 11
            0xAC, 0x08, 0x2F, 0x1D, // 8 times, from here on: R13 = R15
            0x3C, 0x4C, // once more, and behind the jump the dot
            0xF6, 0x00, 0xC0, 0xF5, 0x34, 0x12, // R6 = C000, R5 = 1234
            0xB5, 0x17, 0x3D, 0x9F, // R7 and R4 = R5 * R6
            0xA0, 0x02, 0x3F, 0xDF, 0xFE, 0x45, 0xA3, 0x18, 0xEF, // bank 2, R14 = A345, R8 = the byte there
            0xF3, 0x01, 0x01, 0x28, 0x33, // R3 = 0101, the word there = R8
            0xB8, 0x19, 0x3E, 0x69, // R9 = R8 - 9
            0x00, 0x01,
        ]);
        fx.run(100_000, &mut cart);
        assert!(fx.calls() && !fx.has(ROM));
        assert_eq!((fx.r[1], fx.r[12]), (16, 0));
        // The second tile of the second row, its fourth line: 5 is planes 0 and 2.
        let at = 0x400 + (16 + 1) * 32 + 3 * 2;
        assert_eq!([0, 1, 16, 17].map(|n| cart.ram[at + n]), [0xFF, 0, 0xFF, 0]);
        let product = (0x1234 * -0x4000i32) as u32;
        assert_eq!((fx.r[7], fx.r[4]), ((product >> 16) as u16, product as u16));
        assert_eq!((fx.r[8], fx.r[9]), (0x9A, 0x91));
        // At an odd address the halves are the other way round.
        assert_eq!(cart.ram[0x100..0x102], [0, 0x9A]);
        fx.read(0x3031, &cart);
        assert!(!fx.calls());
    }

    #[test]
    fn nonsense_does_no_harm() {
        let mut x = 0x2545_F491u32;
        let mut random = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for _ in 0..40 {
            let program: Vec<u8> = (0..0x6000).map(|_| match random() as u8 { 0 => 1, n => n }).collect();
            let (mut fx, mut cart) = with(&program);
            for now in 1..3000u64 {
                match random() % 8 {
                    0 => fx.write(0x3000 + (random() % 0x500) as u16, random() as u8, &mut cart),
                    1 => _ = fx.read(0x3000 + (random() % 0x500) as u16, &cart),
                    2 => fx.write(0x303A, 0x18 | random() as u8, &mut cart),
                    3 => fx.write(0x301F, random() as u8, &mut cart),
                    _ => {}
                }
                fx.run(now * 200, &mut cart);
                assert!(fx.is_sound());
            }
        }
    }
}
