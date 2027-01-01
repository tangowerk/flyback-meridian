//! CX4: a small processor for 24 bits that turns points and stretches pictures. Its program is in the cartridge, so nothing has to be brought for it; what the chip itself has is a table of
//! sines, roots and the like, which is calculated here. Written from fullsnes.
//!
//! How long an instruction takes nobody has written down: one clock here.

use alloc::{boxed::Box, vec::Vec};

use super::{MOST, Partner};
use crate::cart::{Cart, Kind, Page};
use crate::state::kept;

const RAM: usize = 0xC00;
/// Of its registers that the console sees, at 7F40.
const REGS: usize = 0x40;
const WIDE: u32 = 0xFF_FFFF;
/// What an instruction can name from 50 on.
const CONSTANTS: [u32; 16] =
    [0, 0xFF_FFFF, 0x00_FF00, 0xFF_0000, 0x00_FFFF, 0xFF_FF00, 0x80_0000, 0x7F_FFFF, 0x00_8000, 0x00_7FFF, 0xFF_7FFF, 0xFF_FF7F, 0x01_0000, 0xFE_FFFF, 0x00_0100, 0x00_FEFF];

const ZERO: u8 = 1;
const CARRY: u8 = 2;
const SIGN: u8 = 4;

#[derive(Clone)]
pub struct Cx4 {
    time: u64,
    busy: bool,
    page: u16,
    pc: u8,
    next_page: u16,
    stack: [u32; 8],
    depth: u8,
    flags: u8,
    a: u32,
    product: u64,
    from_rom: u32,
    from_table: u32,
    from_ram: u32,
    rom_at: u32,
    ram_at: u32,
    r: [u32; 16],
    regs: [u8; REGS],
    ram: Box<[u8; RAM]>,
    table: Vec<u32>,
}
kept!(Cx4 { time busy page pc next_page stack depth flags a product from_rom from_table from_ram rom_at ram_at r regs ram; table });

/// Sine and cosine, up to a right angle.
fn turn(x: f64) -> (f64, f64) {
    let (mut sine, mut cosine, mut term) = (0.0, 0.0, 1.0);
    for n in 0..24 {
        let sign = if n & 2 == 0 { term } else { -term };
        if n & 1 == 0 { cosine += sign } else { sine += sign }
        term *= x / (n + 1) as f64;
    }
    (sine, cosine)
}

/// 1024 numbers: reciprocals, roots, and then sine, arc sine, tangent and cosine of a quarter of a circle.
fn table() -> Vec<u32> {
    const RIGHT: f64 = core::f64::consts::FRAC_PI_2;
    let whole = |x: f64| (x + 1e-5) as u32;
    (0..1024u32).map(|n| {
        let part = (n & 127) as f64 / 128.0;
        let (sine, cosine) = turn(part * RIGHT);
        match n >> 7 {
            0 | 1 => 0x80_0000u32.checked_div(n).unwrap_or(WIDE),
            2 | 3 => ((n as u64 & 255) << 40).isqrt() as u32,
            4 => whole(sine * 16_777_216.0),
            5 => {
                // By Newton, from below.
                let angle = (0..40).fold(part, |x, _| { let (s, c) = turn(x); x - (s - part) / c });
                whole(angle / RIGHT * 8_388_608.0)
            }
            6 => whole(sine / cosine * 65_536.0),
            _ => whole(cosine * 16_777_216.0),
        }.min(WIDE)
    }).collect()
}

fn rom(cart: &Cart, at: u32) -> u8 {
    let at = (at as usize >> 1 & 0x3F_8000) | at as usize & 0x7FFF;
    cart.rom.get(cart.mirrored(at)).copied().unwrap_or(0)
}

impl Cx4 {
    pub fn new() -> Cx4 {
        Cx4 {
            time: 0, busy: false, page: 0, pc: 0, next_page: 0, stack: [0; 8], depth: 0, flags: 0, a: 0, product: 0, from_rom: 0, from_table: 0, from_ram: 0, rom_at: 0, ram_at: 0, r: [0; 16], regs: [0; REGS],
            ram: Box::new([0; RAM]), table: table(),
        }
    }

    fn three(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.regs[at], self.regs[at + 1], self.regs[at + 2], 0])
    }

    fn get(&self, what: u8) -> u32 {
        match what {
            0x00 => self.a,
            0x01 => (self.product >> 24) as u32 & WIDE,
            0x02 => self.product as u32 & WIDE,
            0x03 => self.from_rom,
            0x08 => self.from_table,
            0x0C => self.from_ram,
            0x13 => self.rom_at,
            0x1C => self.ram_at,
            0x50..=0x5F => CONSTANTS[what as usize & 15],
            0x60..=0x6F => self.r[what as usize & 15],
            _ => 0,
        }
    }

    fn set(&mut self, what: u8, value: u32) {
        let value = value & WIDE;
        match what {
            0x00 => self.a = value,
            0x01 => self.product = self.product & WIDE as u64 | (value as u64) << 24,
            0x02 => self.product = self.product & !(WIDE as u64) | value as u64,
            0x03 => self.from_rom = value,
            0x08 => self.from_table = value,
            0x0C => self.from_ram = value,
            0x13 => self.rom_at = value,
            0x1C => self.ram_at = value,
            0x60..=0x6F => self.r[what as usize & 15] = value,
            _ => {}
        }
    }

    fn signs(&mut self, value: u32) {
        self.flags = self.flags & CARRY | if value & WIDE == 0 { ZERO } else { 0 } | if value & 0x80_0000 != 0 { SIGN } else { 0 };
    }

    fn give(&mut self, value: u32) {
        self.a = value & WIDE;
        self.signs(value);
    }

    /// The carry says that nothing had to be borrowed.
    fn minus(&mut self, a: u32, b: u32) -> u32 {
        self.flags = self.flags & !CARRY | if a >= b { CARRY } else { 0 };
        let value = a.wrapping_sub(b) & WIDE;
        self.signs(value);
        value
    }

    fn go(&mut self, far: bool, to: u8) {
        if far {
            self.page = self.next_page;
        }
        self.pc = to;
    }

    fn step(&mut self, cart: &Cart) {
        let at = self.three(0x09).wrapping_add(self.page as u32 * 512 + self.pc as u32 * 2);
        let op = u16::from_le_bytes([rom(cart, at), rom(cart, at.wrapping_add(1))]);
        self.pc = self.pc.wrapping_add(1);
        if self.pc == 0 {
            self.page = self.page.wrapping_add(1) & 0x7FFF;
        }
        let (what, part) = (op as u8, op as usize >> 8 & 3);
        // Of two the second one takes the number that is in the instruction itself.
        let value = if op & 0x400 != 0 { what as u32 } else { self.get(what) };
        let moved = self.a << [0, 1, 8, 16][part] & WIDE;
        let is = |flag| self.flags & flag != 0;
        let signed = |x: u32| (x << 8) as i32 >> 8;
        match op >> 10 {
            0x02 => self.go(part & 2 != 0, what),
            n @ 0x03..=0x05 => if is([ZERO, CARRY, SIGN][n as usize - 3]) { self.go(part & 2 != 0, what) },
            0x09 => if part != 0 && is([0, CARRY, ZERO, SIGN][part]) == (what & 1 != 0) { self.pc = self.pc.wrapping_add(1) },
            n @ 0x0A..=0x0D => if n == 0x0A || is([0, ZERO, CARRY, SIGN][n as usize - 0x0A]) {
                self.stack[self.depth as usize & 7] = (self.page as u32) << 8 | self.pc as u32;
                self.depth = (self.depth + 1) & 7;
                self.go(part & 2 != 0, what);
            },
            0x0F => {
                self.depth = self.depth.wrapping_sub(1) & 7;
                let back = self.stack[self.depth as usize];
                (self.page, self.pc) = ((back >> 8) as u16 & 0x7FFF, back as u8);
            }
            0x10 => self.rom_at = (self.rom_at + 1) & WIDE,
            0x12 | 0x13 => _ = self.minus(value, moved),
            0x14 | 0x15 => _ = self.minus(moved, value),
            0x16 => self.give(match part { 1 => self.a as u8 as i8 as u32, 2 => self.a as u16 as i16 as u32, _ => self.a }),
            0x18 | 0x19 => match part {
                0 => self.a = value,
                // A byte of the ROM.
                1 => self.from_rom = if what == 0x2E { rom(cart, self.rom_at) as u32 } else { value },
                3 => self.next_page = value as u16 & 0x7FFF,
                _ => {}
            },
            n @ (0x1A | 0x1B) if part < 3 => {
                let byte = self.ram.get((value + if n == 0x1B { self.ram_at } else { 0 }) as usize & 0xFFF).copied().unwrap_or(0);
                self.from_ram = self.from_ram & !(0xFF << (part * 8)) | (byte as u32) << (part * 8);
            }
            0x1C | 0x1D => self.from_table = self.table.get(value as usize & 1023).copied().unwrap_or(0),
            0x1E | 0x1F => self.next_page = if part & 1 == 0 { self.next_page & 0x7F00 | value as u16 & 0xFF } else { self.next_page & 0xFF | (value as u16 & 0x7F) << 8 },
            0x20 | 0x21 => {
                let all = moved + value;
                self.flags = self.flags & !CARRY | if all > WIDE { CARRY } else { 0 };
                self.give(all);
            }
            0x22 | 0x23 => self.a = self.minus(value, moved),
            0x24 | 0x25 => self.a = self.minus(moved, value),
            0x26 | 0x27 => self.product = (signed(self.a) as i64 * signed(value) as i64) as u64 & 0xFFFF_FFFF_FFFF,
            0x2A | 0x2B => self.give(moved ^ value),
            0x2C | 0x2D => self.give(moved & value),
            0x2E | 0x2F => self.give(moved | value),
            0x30 | 0x31 => self.give(self.a >> (value & 31)),
            0x32 | 0x33 => self.give((signed(self.a) >> (value & 31)) as u32),
            0x34 | 0x35 => {
                let by = (value & 31) % 24;
                self.give(self.a >> by | self.a << (24 - by));
            }
            0x36 | 0x37 => self.give(self.a << (value & 31)),
            0x38 => self.set(what, self.a),
            n @ (0x3A | 0x3B) if part < 3 => {
                let at = (value + if n == 0x3B { self.ram_at } else { 0 }) as usize & 0xFFF;
                if let Some(byte) = self.ram.get_mut(at) {
                    *byte = (self.from_ram >> (part * 8)) as u8;
                }
            }
            0x3C => {
                let old = self.a;
                self.a = self.get(what);
                self.set(what, old);
            }
            0x3F => self.busy = false,
            _ => {}
        }
    }
}

impl Partner for Cx4 {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(self.clone())
    }

    fn reset(&mut self, _: &Cart) {
        (self.busy, self.regs, self.depth) = (false, [0; REGS], 0);
    }

    fn run(&mut self, until: u64, cart: &mut Cart) {
        self.time = self.time.max(until.saturating_sub(MOST));
        while self.busy && self.time < until {
            self.step(cart);
            self.time += 1;
        }
        self.time = self.time.max(until);
    }

    fn page(&self, cart: &Cart, number: usize) -> Page {
        if number >> 3 & 0x7F < 0x40 && number & 7 == 3 { Page { at: 0, kind: Kind::Shared, clocks: 8 } } else { cart.page(number) }
    }

    fn look(&mut self, at: u32, _: bool, _: &Cart) -> Option<u8> {
        Some(match at as usize & 0x1FFF {
            at @ 0..RAM => self.ram[at],
            0x1F5E => (self.busy as u8) << 6,
            at @ 0x1F40..0x1F80 => self.regs[at - 0x1F40],
            at @ 0x1F80..0x1FB0 => self.r[(at - 0x1F80) / 3].to_le_bytes()[(at - 0x1F80) % 3],
            _ => 0,
        })
    }

    fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        match at as usize & 0x1FFF {
            at @ 0..RAM => self.ram[at] = value,
            at @ 0x1F80..0x1FB0 => {
                let (r, up) = (&mut self.r[(at - 0x1F80) / 3], (at - 0x1F80) % 3 * 8);
                *r = *r & !(0xFF << up) | (value as u32) << up;
            }
            at @ 0x1F40..0x1F80 => {
                self.regs[at - 0x1F40] = value;
                let word = |at: usize| u16::from_le_bytes([self.regs[at], self.regs[at + 1]]);
                match at {
                    0x1F47 => {
                        let (from, to) = (self.three(0), word(5) as usize);
                        for n in 0..word(3) as usize {
                            if let Some(byte) = self.ram.get_mut((to + n) & 0xFFF) {
                                *byte = rom(cart, from.wrapping_add(n as u32));
                            }
                        }
                    }
                    0x1F4F if !self.busy => (self.page, self.pc, self.busy) = (word(0x0D) & 0x7FFF, value, true),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::with_header;

    fn with(program: &[u16]) -> (Cx4, Cart) {
        let mut file = with_header(0x8_0000, 0x7FC0, 0x20, 0xF3, 0);
        file[0x7FBF] = 0x10;
        for (n, op) in program.iter().enumerate() {
            file[0x1_0000 + n * 2..][..2].copy_from_slice(&op.to_le_bytes());
        }
        let mut cart = Cart::new(&file).unwrap();
        let mut chip = Cx4::new();
        for (at, value) in [(0x1F49, 0), (0x1F4A, 0x80), (0x1F4B, 2), (0x1F4D, 0), (0x1F4E, 0)] {
            chip.put(at, value, &mut cart);
        }
        (chip, cart)
    }

    /// The first and the last of each, as the document has them.
    #[test]
    fn its_table() {
        let t = table();
        let ends = [(0, 0xFF_FFFF, 0xFF, 0x00_8080), (0x100, 0, 0x1FF, 0xFF_7FDF), (0x200, 0, 0x27F, 0xFF_FB10), (0x280, 0, 0x2FF, 0x75_CEB4), (0x300, 0, 0x37F, 0x51_7BB5), (0x380, 0xFF_FFFF, 0x3FF, 0x03_243A)];
        for (first, one, last, other) in ends {
            assert_eq!((t[first], t[last]), (one, other), "{first:x}");
        }
        assert_eq!((t[0x240], t[0x340], t[0x2C0]), (0xB5_04F3, 0x1_0000, 0x2A_AAAA));
    }

    #[test]
    fn computes() {
        let (mut chip, mut cart) = with(&[
            0x6461, 0x8605, // A = 61, A = A * 100 + 5
            0xE061, 0xDC0B, 0x9861, // R1 = A, A = A << 11, times R1
            0x0000, 0x6001, 0xE062, 0x6002, 0xE063, // R2 and R3 are the product
            0x6406, 0xE01C, 0x6061, 0xE00C, 0xEC02, 0xED03, // at 8 and 9 the word in R1
            0x2812, 0xFC00, // calls what follows: A = 7
            0x6407, 0x3C00,
        ]);
        chip.put(0x1F4F, 0, &mut cart);
        chip.run(40, &mut cart);
        let product = (0x6105i64 * ((0x6105i32 << 19) >> 8) as i64) as u64;
        assert_eq!(chip.r[1..4], [0x6105, (product >> 24) as u32 & WIDE, product as u32 & WIDE]);
        assert_eq!(chip.ram[8..10], [0x05, 0x61]);
        assert_eq!((chip.a, chip.busy), (7, false));
    }

    #[test]
    fn nonsense_does_no_harm() {
        let mut seed = 1u32;
        for _ in 0..30 {
            let program: Vec<u16> = (0..4096).map(|_| { seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F); (seed >> 16) as u16 }).collect();
            let (mut chip, mut cart) = with(&program);
            for n in 0..200u64 {
                chip.put(0x1F40 + (seed.rotate_left(n as u32) & 63), n as u8, &mut cart);
                chip.put(0x1F4F, n as u8, &mut cart);
                chip.run(n * 500, &mut cart);
            }
        }
    }
}
