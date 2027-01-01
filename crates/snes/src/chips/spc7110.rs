//! SPC7110: unpacks pictures, reads from a data ROM that the console doesn't see whole, multiplies and divides, and in one cartridge has a clock (RTC-4513) beside it. Written from fullsnes.

use alloc::boxed::Box;

use super::Partner;
use super::clock::{Clock, Date};
use crate::cart::{Cart, Kind, Page};
use crate::state::kept;

/// By the state of a place: the share of the less likely bit, and which state comes after it and after the other.
const SHARE: [u8; 53] = [
    90, 37, 17, 8, 3, 1, 90, 63, 44, 32, 23, 17, 12, 9, 7, 5, 4, 3, 2, 90, 72, 58, 46, 38, 31, 25, 21, 17, 14, 11, 9, 8, 7, 5, 4, 4, 3, 2, 2, 88, 77, 67, 59, 52, 46, 41, 37, 86, 79, 71, 65, 60, 55,
];
const LESS: [u8; 53] = [
    1, 6, 8, 10, 12, 15, 7, 19, 21, 22, 23, 25, 26, 28, 29, 31, 32, 34, 35, 20, 39, 40, 42, 44, 45, 46, 25, 26, 26, 27, 28, 29, 30, 31, 33, 33, 34, 35, 36, 39, 47, 48, 49, 50, 51, 44, 45, 47, 47, 48, 49, 50, 51,
];
const MORE: [u8; 53] = [
    1, 2, 3, 4, 5, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 5, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 5, 40, 41, 42, 43, 44, 45, 46, 24, 48, 49, 50, 51, 52, 43,
];
const THIRD: [u8; 15] = [0, 0, 0, 15, 17, 19, 21, 23, 25, 25, 25, 25, 25, 27, 29];

#[derive(Clone)]
struct Unpacks {
    /// In the data ROM.
    from: u32,
    mode: u8,
    /// Bytes since the beginning.
    at: u8,
    out: u32,
    last: u8,
    top: u8,
    value: u16,
    left: u8,
    order: [u8; 16],
    states: [u8; 32],
    turned: [u8; 32],
    /// The upper half of a tile with 16 colours.
    later: [u8; 16],
}
kept!(Unpacks { from mode at out last top value left order states turned later });

/// Brings a colour to the front.
fn front(order: &mut [u8; 16], colour: u8) {
    if let Some(at) = order.iter().position(|o| *o == colour) {
        order[..=at].rotate_right(1);
    }
}

impl Unpacks {
    fn nothing() -> Unpacks {
        Unpacks { from: 0, mode: 3, at: 0, out: 0, last: 0, top: 255, value: 0, left: 0, order: core::array::from_fn(|n| n as u8), states: [0; 32], turned: [0; 32], later: [0; 16] }
    }

    fn new(mode: u8, from: u32, rom: &impl Fn(u32) -> u8) -> Unpacks {
        Unpacks { from: from.wrapping_add(1), mode, value: (rom(from) as u16) << 8, ..Unpacks::nothing() }
    }

    /// One more bit behind those that are `known`.
    fn bit(&mut self, known: u8, place: u8, rom: &impl Fn(u32) -> u8) -> u8 {
        let place = place as usize & 31;
        let state = self.states[place] as usize % 53;
        let mut bit = self.turned[place] & 1;
        let share = SHARE[state];
        self.top = self.top.wrapping_sub(share);
        if (self.value >> 8) as u8 > self.top {
            self.value = self.value.wrapping_sub((self.top as u16 + 1) << 8);
            self.top = share - 1;
            bit ^= 1;
            if self.top > 79 {
                self.turned[place] ^= 1;
            }
            self.states[place] = LESS[state];
        } else if self.top <= 126 {
            self.states[place] = MORE[state];
        }
        while self.top <= 126 {
            if self.left == 0 {
                self.value |= rom(self.from) as u16;
                self.from = self.from.wrapping_add(1);
                self.left = 8;
            }
            (self.top, self.value, self.left) = (self.top << 1 | 1, self.value << 1, self.left - 1);
        }
        known << 1 | bit
    }

    /// How the dots around are like each other.
    fn alike(a: u8, b: u8, c: u8) -> u8 {
        if a == b && b == c { 0 } else if a == b { 1 } else if b == c { 2 } else if a == c { 3 } else { 4 }
    }

    /// The dot with this number in the order of those that are likely here.
    fn dot(&mut self, a: u8, b: u8, number: u8, bits: u32) {
        front(&mut self.order, a);
        let mut order = self.order;
        for colour in [self.last, b, a] {
            front(&mut order, colour);
        }
        self.out = self.out << bits | order[number as usize & 15] as u32;
        self.last = b;
    }

    /// Every `of`th bit of the dots, from this one on.
    fn plane(&self, first: u32, of: u32) -> u8 {
        (0..8).fold(0, |all, n| all | ((self.out >> (first + n * of) & 1) as u8) << n)
    }

    fn next(&mut self, rom: impl Fn(u32) -> u8) -> u8 {
        let at = self.at;
        self.at = self.at.wrapping_add(1);
        match self.mode {
            0 => {
                for base in [0, 15] {
                    let mut known = 0;
                    for n in 0..4 {
                        known = self.bit(known, base + (1 << n) - 1 + known, &rom);
                    }
                    self.out = self.out << 4 ^ (self.out >> 12 ^ known as u32) & 15;
                }
                self.out as u8
            }
            1 => {
                if at & 1 == 0 {
                    for _ in 0..8 {
                        let (a, b) = ((self.out >> 2) as u8 & 3, (self.out >> 14) as u8 & 3);
                        let place = Self::alike(a, b, self.last);
                        let known = self.bit(0, place, &rom);
                        let known = self.bit(known, place * 2 + 5 + known, &rom);
                        self.dot(a, b, known, 2);
                    }
                }
                self.plane(!at as u32 & 1, 2)
            }
            2 => {
                if at & 0x11 == 0 {
                    for _ in 0..8 {
                        let (a, b) = (self.out as u8 & 15, (self.out >> 28) as u8 & 15);
                        let known = self.bit(0, 0, &rom);
                        let known = self.bit(known, known + 1, &rom);
                        let place = if known >= 2 { known + 11 } else { Self::alike(a, b, self.last) + 3 + known * 5 };
                        let known = self.bit(known, place, &rom);
                        let known = self.bit(known, THIRD[place as usize] + (known & 1), &rom);
                        self.dot(a, b, known, 4);
                    }
                    (self.later[at as usize & 14], self.later[at as usize & 14 | 1]) = (self.plane(1, 4), self.plane(0, 4));
                }
                match at & 0x11 {
                    0 => self.plane(3, 4),
                    1 => self.plane(2, 4),
                    _ => self.later[at as usize & 15],
                }
            }
            _ => 0,
        }
    }
}

/// Where the data begins in the file: behind a megabyte of program.
const DATA: usize = 1 << 20;

#[derive(Clone)]
pub struct Spc7110 {
    regs: [u8; 0x40],
    unpacks: Unpacks,
    /// Something is unpacked and nobody has looked yet.
    ready: bool,
    /// The data ROM says nothing before it is asked for a place.
    awake: bool,
    /// Which halves of the offset were written.
    halves: u8,
    clock: Clock,
    /// Of the clock's chip: it is selected, what it was told to do, where it is, and its digits. The last three say how it runs.
    selected: bool,
    order: u8,
    place: u8,
    set: bool,
    digits: [u8; 16],
    remap: bool,
}
kept!(Spc7110 { regs unpacks ready awake halves clock selected order place set digits; remap });

fn data(cart: &Cart, at: u32) -> u8 {
    let size = cart.rom.len().saturating_sub(DATA);
    if size == 0 { 0 } else { cart.rom.get(DATA + at as usize % size).copied().unwrap_or(0) }
}

impl Spc7110 {
    pub fn new() -> Spc7110 {
        let mut regs = [0; 0x40];
        (regs[0x32], regs[0x33]) = (1, 2);
        Spc7110 { regs, unpacks: Unpacks::nothing(), ready: false, awake: false, halves: 0, clock: Clock::new(), selected: false, order: 0, place: 0, set: false, digits: [0; 16], remap: false }
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.regs[at], self.regs[at + 1]])
    }

    fn set_word(&mut self, at: usize, value: u16) {
        self.regs[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn base(&self) -> u32 {
        self.word(0x11) as u32 | (self.regs[0x13] as u32) << 16
    }

    fn set_base(&mut self, value: u32) {
        self.set_word(0x11, value as u16);
        self.regs[0x13] = (value >> 16) as u8;
    }

    fn has(&self, bit: u8) -> bool {
        self.regs[0x18] & bit != 0
    }

    /// A register of 16 bits for an address of 24.
    fn wide(&self, at: usize, signed: bool) -> u32 {
        if signed { self.word(at) as i16 as u32 } else { self.word(at) as u32 }
    }

    fn unpacked(&mut self, cart: &Cart) -> u8 {
        self.set_word(0x09, self.word(0x09).wrapping_sub(1));
        self.unpacks.next(|at| data(cart, at))
    }

    /// An entry of the table of contents says where and how.
    fn begin(&mut self, cart: &Cart) {
        let entry = (self.word(1) as u32 | (self.regs[3] as u32) << 16).wrapping_add(self.regs[4] as u32 * 4);
        let [mode, high, middle, low] = [0, 1, 2, 3].map(|n| data(cart, entry.wrapping_add(n)));
        self.unpacks = Unpacks::new(mode, u32::from_be_bytes([0, high, middle, low]), &|at| data(cart, at));
        for _ in 0..self.word(5) {
            self.unpacks.next(|at| data(cart, at));
        }
        self.ready = true;
    }

    /// By the offset: the next one, or a step.
    fn data_read(&mut self, cart: &Cart) -> u8 {
        let base = self.base();
        let value = data(cart, if self.has(2) { base.wrapping_add(self.wide(0x14, self.has(8))) } else { base });
        let step = if self.has(1) { self.wide(0x16, self.has(4)) } else { 1 };
        if self.has(0x10) {
            self.set_word(0x14, self.word(0x14).wrapping_add(step as u16));
        } else {
            self.set_base(base.wrapping_add(step));
        }
        value
    }

    fn multiply(&mut self) {
        let (a, b) = (self.word(0x20), self.word(0x24));
        let all = if self.regs[0x2E] & 1 != 0 { (a as i16 as i32 * b as i16 as i32) as u32 } else { a as u32 * b as u32 };
        self.regs[0x28..0x2C].copy_from_slice(&all.to_le_bytes());
    }

    fn divide(&mut self) {
        let (a, b) = (self.word(0x20) as u32 | (self.word(0x22) as u32) << 16, self.word(0x26));
        let (all, rest) = match b {
            0 => (0, a as u16),
            _ if self.regs[0x2E] & 1 != 0 => ((a as i32).wrapping_div(b as i16 as i32) as u32, (a as i32).wrapping_rem(b as i16 as i32) as u16),
            _ => (a / b as u32, (a % b as u32) as u16),
        };
        self.regs[0x28..0x2C].copy_from_slice(&all.to_le_bytes());
        self.set_word(0x2C, rest);
    }

    fn take_time(&mut self) {
        let d = self.clock.date();
        let year = (d.year % 100) as u8;
        for (n, two) in [d.second, d.minute, d.hour, d.day, d.month, year].into_iter().enumerate() {
            (self.digits[n * 2], self.digits[n * 2 + 1]) = (two % 10, two / 10);
        }
        self.digits[12] = d.week;
    }

    fn select(&mut self, is: bool) {
        if self.selected && !is && self.set {
            let two = |n: usize, mask: u8| (self.digits[n + 1] & mask) * 10 + self.digits[n];
            let year = two(10, 15) as u16;
            self.clock.set(Date { year: if year < 70 { 2000 } else { 1900 } + year, month: two(8, 1), day: two(6, 3), week: self.digits[12] & 7, hour: two(4, 3), minute: two(2, 7), second: two(0, 7) });
        }
        if is && !self.selected {
            (self.order, self.place, self.set) = (0, 16, false);
            self.take_time();
        }
        self.selected = is;
    }

    /// Four bits for the clock: an order, a place, and then the digits from there on.
    fn digit(&mut self, value: u8) {
        if !self.selected {
            return;
        }
        if self.order == 0 {
            self.order = value;
        } else if self.place > 15 {
            self.place = value;
        } else {
            if self.order == 3 {
                self.digits[self.place as usize & 15] = value;
                self.set |= self.place < 13;
                if self.place == 15 {
                    self.clock.stop(value & 3 != 0);
                }
            }
            self.place = (self.place + 1) & 15;
        }
    }
}

impl Partner for Spc7110 {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(self.clone())
    }

    fn reset(&mut self, _: &Cart) {
        *self = Spc7110 { clock: self.clock.clone(), digits: self.digits, remap: true, ..Spc7110::new() };
    }

    fn is_sound(&self) -> bool {
        self.place <= 16 && self.unpacks.left <= 8 && self.digits.iter().all(|d| *d < 16)
    }

    fn run(&mut self, until: u64, _: &mut Cart) {
        self.clock.run(until);
    }

    fn clock(&mut self) -> Option<&mut Clock> {
        Some(&mut self.clock)
    }

    fn wants_map(&mut self) -> bool {
        core::mem::take(&mut self.remap)
    }

    fn page(&self, cart: &Cart, number: usize) -> Page {
        let (bank, part) = (number >> 3 & 0xFF, number & 7);
        let rom = |at: usize| Page { at: (at % cart.rom.len().max(1)) as u32, kind: Kind::Rom, clocks: 8 };
        let program = rom((bank & 15) << 16 | part << 13);
        match (bank, part) {
            (0..0x40 | 0x80..0xC0, 3) if self.regs[0x30] & 0x80 != 0 && !cart.ram.is_empty() => Page { at: 0, kind: Kind::Save, clocks: 8 },
            (0..0x40 | 0x80..0xC0, 3) => Page { clocks: 8, ..Page::default() },
            (0..0x40 | 0x80..0xC0, 4..) | (0x40..0x50 | 0xC0..0xD0, _) => program,
            (0x50, _) => Page { at: 0, kind: Kind::Shared, clocks: 8 },
            (0xD0.., _) => {
                let size = cart.rom.len().saturating_sub(DATA).max(1);
                let megabyte = self.regs[0x30 + (bank >> 4 & 3)] as usize & 7;
                rom(DATA + (megabyte << 20 | (bank & 15) << 16 | part << 13) % size)
            }
            _ => cart.page(number),
        }
    }

    /// In bank 50 there is what is unpacked, too, one byte after the other.
    fn look(&mut self, _: u32, _: bool, cart: &Cart) -> Option<u8> {
        Some(self.unpacked(cart))
    }

    fn read(&mut self, at: u16, cart: &Cart) -> Option<u8> {
        Some(match at {
            0x4800 => self.unpacked(cart),
            0x480C => (core::mem::take(&mut self.ready) as u8) << 7,
            0x4810 | 0x481A if !self.awake => 0,
            0x4810 => self.data_read(cart),
            0x481A => {
                let at = self.base().wrapping_add(self.wide(0x14, self.has(8)));
                if self.regs[0x18] & 0x60 == 0x60 {
                    self.set_base(at);
                }
                data(cart, at)
            }
            // Always ready.
            0x482F => 0,
            0x4801..=0x4834 => self.regs[at as usize & 0x3F],
            0x4840 => self.selected as u8,
            0x4841 if self.selected && self.place < 16 => {
                let digit = self.digits[self.place as usize];
                self.place = (self.place + 1) & 15;
                digit
            }
            0x4841 => 0,
            0x4842 => 0x80,
            _ => return None,
        })
    }

    fn write(&mut self, at: u16, value: u8, cart: &mut Cart) {
        match at {
            0x4801..=0x4834 => self.regs[at as usize & 0x3F] = value,
            0x4840 => return self.select(value & 1 != 0),
            0x4841 => return self.digit(value & 15),
            _ => return,
        }
        match at {
            0x4806 => self.begin(cart),
            0x4813 => self.awake = true,
            0x4814 | 0x4815 => {
                self.halves |= 1 << (at & 1);
                if self.halves == 3 {
                    self.halves = 0;
                    let signed = self.has(8);
                    let low = self.regs[0x14];
                    match self.regs[0x18] >> 5 & 3 {
                        1 => self.set_base(self.base().wrapping_add(if signed { low as i8 as u32 } else { low as u32 })),
                        2 => self.set_base(self.base().wrapping_add(self.wide(0x14, signed))),
                        _ => {}
                    }
                }
            }
            0x4825 => self.multiply(),
            0x4827 => self.divide(),
            0x482E => self.regs[0x20..0x2E].fill(0),
            0x4830..=0x4833 => self.remap = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::with_header;

    /// The examples of the document.
    #[test]
    fn unpacks() {
        let packed: [&[u8]; 3] = [
            &[
                0x68, 0x91, 0x36, 0x15, 0xF8, 0xBF, 0x42, 0x35, 0x2F, 0x67, 0x3D, 0xB7, 0xAA, 0x05, 0xB4, 0xF7, 0x70, 0x7A, 0x26, 0x20, 0xEA, 0x58, 0x2C, 0x09, 0x61, 0x00, 0xC5, 0x00, 0x8C, 0x6F, 0xFF, 0xD1,
                0x42, 0x9D, 0xEE, 0x7F, 0x72, 0x87, 0xDF, 0xD6, 0x5F, 0x92, 0x65,
            ],
            &[
                0x4B, 0xF6, 0x80, 0x1E, 0x3A, 0x4C, 0x42, 0x6C, 0xDA, 0x16, 0x0F, 0xC6, 0x44, 0xED, 0x64, 0x10, 0x77, 0xAF, 0x50, 0x00, 0x05, 0xC0, 0x01, 0x27, 0x22, 0xB0, 0x83, 0x51, 0x05, 0x32, 0x4A, 0x1E,
                0x74, 0x93, 0x08, 0x76, 0x07, 0xE5, 0x32, 0x12, 0xB4, 0x99, 0x9E, 0x55, 0xA3, 0xF8,
            ],
            &[
                0x13, 0xB3, 0x27, 0xA6, 0xF4, 0x5C, 0xD8, 0xED, 0x6C, 0x6D, 0xF8, 0x76, 0x80, 0xA7, 0x87, 0x20, 0x39, 0x4B, 0x37, 0x1A, 0xCC, 0x3F, 0xE4, 0x3D, 0xBE, 0x65, 0x2D, 0x89, 0x7E, 0x0B, 0x0A, 0xD3,
                0x46, 0xD5, 0x0C, 0x1F, 0xD3, 0x81, 0xF3, 0xAD, 0xDD, 0xE8, 0x5C, 0xC0, 0xBD, 0x62, 0xAA, 0xCB, 0xF8, 0xB5, 0x38,
            ],
        ];
        for (mode, packed) in packed.iter().enumerate() {
            let rom = |at| packed.get(at as usize).copied().unwrap_or(0);
            let mut unpacks = Unpacks::new(mode as u8, 0, &rom);
            let out: alloc::vec::Vec<u8> = (0..64).map(|_| unpacks.next(rom)).collect();
            assert_eq!(alloc::string::String::from_utf8_lossy(&out), "Test123.ABCDABCDAAAAAAAAaaaabbbbccccdddd7654321076543210.Test123", "{mode}");
        }
    }

    #[test]
    fn reads_and_computes() {
        let mut rom = with_header(0x20_0000, 0xFFC0, 0x3A, 0xF5, 3);
        (0..0x1000).for_each(|n| rom[DATA + n] = n as u8);
        let mut cart = Cart::new(&rom).unwrap();
        let mut chip = Spc7110::new();
        let mut set = |chip: &mut Spc7110, all: &[(u16, u8)]| all.iter().for_each(|(at, value)| chip.write(*at, *value, &mut cart));
        set(&mut chip, &[(0x4811, 0x10), (0x4812, 1), (0x4813, 0), (0x4814, 0xFE), (0x4815, 0xFF), (0x4816, 3), (0x4817, 0), (0x4818, 0x0B)]);
        set(&mut chip, &[(0x4820, 0x45), (0x4821, 0x23), (0x4822, 1), (0x4823, 0), (0x4826, 0x34), (0x4827, 0x12)]);
        let cart = Cart::new(&rom).unwrap();
        assert_eq!([0; 3].map(|_| chip.read(0x4810, &cart)), [Some(0x0E), Some(0x11), Some(0x14)]);
        assert_eq!((chip.word(0x28), chip.word(0x2C)), (16, 5));
    }

    #[test]
    fn tells_the_time() {
        let mut cart = Cart::new(&with_header(0x20_0000, 0xFFC0, 0x3A, 0xF9, 3)).unwrap();
        let mut chip = Spc7110::new();
        chip.write(0x4840, 1, &mut cart);
        for value in [3, 0, 1, 2, 3, 4, 5, 1, 9, 2, 2, 0, 6, 9, 6] {
            chip.write(0x4841, value, &mut cart);
        }
        for value in [0, 1] {
            chip.write(0x4840, value, &mut cart);
        }
        chip.write(0x4841, 12, &mut cart);
        chip.write(0x4841, 4, &mut cart);
        assert_eq!([0; 9].map(|_| chip.read(0x4841, &cart).unwrap()), [5, 1, 9, 2, 2, 0, 6, 9, 6]);
    }
}
