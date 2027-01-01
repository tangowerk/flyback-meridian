//! The 6507: a 6502 with fewer pins, also with the opcodes that nobody documented and with decimal numbers. Every access to the bus is one cycle, also
//! those whose result nobody needs: the chips see them. What an address leads to and what else happens in a cycle is the bus's business. (The one
//! of crates/nes is the same but for interrupts, which this one has no pins for, and decimal numbers, which that one has not.)

use crate::state::kept;

/// A read and a write take one cycle each.
pub trait Bus {
    fn read(&mut self, at: u16) -> u8;
    fn write(&mut self, at: u16, value: u8);
}


/// The registers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub pc: u16,
    /// The last result: its bit 7 is N, zero is Z. Z and N can be told apart after PLP and BIT, therefore two.
    n: u8,
    z: u8,
    c: bool,
    v: bool,
    d: bool,
    i: bool,
    /// The processor has stopped for good.
    pub jammed: bool,
}
kept!(Cpu { a x y s pc n z c v d i jammed });

const C: u8 = 1;
const Z: u8 = 2;
const I: u8 = 4;
const D: u8 = 8;
const B: u8 = 16;
/// Always set on the stack.
const U: u8 = 32;
const V: u8 = 64;
const N: u8 = 128;

impl Cpu {
    pub fn new() -> Self {
        Self { s: 0xFD, i: true, z: 1, ..Self::default() }
    }

    pub fn flags(&self) -> u8 {
        let bit = |is: bool, bit: u8| if is { bit } else { 0 };
        bit(self.c, C) | bit(self.z == 0, Z) | bit(self.i, I) | bit(self.d, D) | U | bit(self.v, V) | self.n & N
    }

    pub fn set_flags(&mut self, p: u8) {
        (self.c, self.z, self.i) = (p & C != 0, (p & Z == 0) as u8, p & I != 0);
        (self.d, self.v, self.n) = (p & D != 0, p & V != 0, p);
    }

    #[inline(always)]
    fn nz(&mut self, value: u8) -> u8 {
        (self.n, self.z) = (value, value);
        value
    }

    fn adc(&mut self, value: u8) {
        if self.d {
            return self.adc_decimal(value);
        }
        let sum = self.a as u16 + value as u16 + self.c as u16;
        self.c = sum > 0xFF;
        self.v = !(self.a ^ value) & (self.a ^ sum as u8) & 0x80 != 0;
        self.a = self.nz(sum as u8);
    }

    /// Z is that of the binary sum, N and V are looked at before the upper digit is put right.
    fn adc_decimal(&mut self, value: u8) {
        let (a, carry) = (self.a, self.c as u8);
        let mut low = (a & 15) + (value & 15) + carry;
        if low > 9 {
            low = ((low + 6) & 15) + 16;
        }
        let mut all = (a & 0xF0) as u16 + (value & 0xF0) as u16 + low as u16;
        self.z = a.wrapping_add(value).wrapping_add(carry);
        self.n = all as u8;
        self.v = !(a ^ value) & (a ^ all as u8) & 0x80 != 0;
        if all > 0x9F {
            all += 0x60;
        }
        self.c = all > 0xFF;
        self.a = all as u8;
    }

    /// The flags are those of a binary one.
    fn sbc(&mut self, value: u8) {
        if !self.d {
            return self.adc(!value);
        }
        let (a, borrow) = (self.a, !self.c as u8);
        self.d = false;
        self.adc(!value);
        self.d = true;
        let mut low = (a & 15) as i16 - (value & 15) as i16 - borrow as i16;
        if low < 0 {
            low = ((low - 6) & 15) - 16;
        }
        let mut all = (a & 0xF0) as i16 - (value & 0xF0) as i16 + low;
        if all < 0 {
            all -= 0x60;
        }
        self.a = all as u8;
    }

    #[inline(always)]
    fn compare(&mut self, register: u8, value: u8) {
        self.c = register >= value;
        self.nz(register.wrapping_sub(value));
    }

    #[inline(always)]
    fn asl(&mut self, value: u8) -> u8 {
        self.c = value & 0x80 != 0;
        self.nz(value << 1)
    }

    #[inline(always)]
    fn lsr(&mut self, value: u8) -> u8 {
        self.c = value & 1 != 0;
        self.nz(value >> 1)
    }

    #[inline(always)]
    fn rol(&mut self, value: u8) -> u8 {
        let c = self.c as u8;
        self.c = value & 0x80 != 0;
        self.nz(value << 1 | c)
    }

    #[inline(always)]
    fn ror(&mut self, value: u8) -> u8 {
        let c = self.c as u8;
        self.c = value & 1 != 0;
        self.nz(value >> 1 | c << 7)
    }
}

/// How an access goes to an address with an index: only a read may be done after four cycles, if no page is crossed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Read,
    Write,
}

impl Cpu {
    #[inline(always)]
    fn next<M: Bus>(&mut self, bus: &mut M) -> u8 {
        let value = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    fn next_word<M: Bus>(&mut self, bus: &mut M) -> u16 {
        let low = self.next(bus);
        u16::from_le_bytes([low, self.next(bus)])
    }

    fn push<M: Bus>(&mut self, bus: &mut M, value: u8) {
        bus.write(0x100 | self.s as u16, value);
        self.s = self.s.wrapping_sub(1);
    }

    fn pop<M: Bus>(&mut self, bus: &mut M) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read(0x100 | self.s as u16)
    }

    // Addresses.

    #[inline(never)]
    fn zp<M: Bus>(&mut self, bus: &mut M) -> u16 {
        self.next(bus) as u16
    }

    fn zp_at<M: Bus>(&mut self, bus: &mut M, index: u8) -> u16 {
        let base = self.next(bus);
        bus.read(base as u16);
        base.wrapping_add(index) as u16
    }

    fn indexed<M: Bus>(&mut self, bus: &mut M, base: u16, index: u8, what: For) -> u16 {
        let to = base.wrapping_add(index as u16);
        let halfway = base & 0xFF00 | to & 0xFF;
        if what == For::Write || halfway != to {
            bus.read(halfway);
        }
        to
    }

    fn abs_at<M: Bus>(&mut self, bus: &mut M, index: u8, what: For) -> u16 {
        let base = self.next_word(bus);
        self.indexed(bus, base, index, what)
    }

    fn word_in_zp<M: Bus>(&mut self, bus: &mut M, at: u8) -> u16 {
        let low = bus.read(at as u16);
        u16::from_le_bytes([low, bus.read(at.wrapping_add(1) as u16)])
    }

    /// (zp,X)
    fn izx<M: Bus>(&mut self, bus: &mut M) -> u16 {
        let at = self.zp_at(bus, self.x) as u8;
        self.word_in_zp(bus, at)
    }

    /// (zp),Y
    fn izy<M: Bus>(&mut self, bus: &mut M, what: For) -> u16 {
        let at = self.next(bus);
        let base = self.word_in_zp(bus, at);
        self.indexed(bus, base, self.y, what)
    }

    /// Reads, writes the same back, and writes what comes out.
    #[inline(always)]
    fn change<M: Bus>(&mut self, bus: &mut M, at: u16, how: impl FnOnce(&mut Cpu, u8) -> u8) -> u8 {
        let old = bus.read(at);
        bus.write(at, old);
        let new = how(self, old);
        bus.write(at, new);
        new
    }

    #[inline(never)]
    fn branch<M: Bus>(&mut self, bus: &mut M, taken: bool) {
        let by = self.next(bus) as i8;
        if !taken {
            return;
        }
        bus.read(self.pc);
        let to = self.pc.wrapping_add_signed(by as i16);
        if to & 0xFF00 != self.pc & 0xFF00 {
            bus.read(self.pc & 0xFF00 | to & 0xFF);
        }
        self.pc = to;
    }

    /// Stores to an address whose high byte takes part in the value; if a page is crossed, also in the address.
    fn store_high<M: Bus>(&mut self, bus: &mut M, base: u16, index: u8, value: u8) {
        let to = base.wrapping_add(index as u16);
        bus.read(base & 0xFF00 | to & 0xFF);
        let value = value & ((base >> 8) as u8).wrapping_add(1);
        let to = if base & 0xFF00 != to & 0xFF00 { (value as u16) << 8 | to & 0xFF } else { to };
        bus.write(to, value);
    }

    fn enter<M: Bus>(&mut self, bus: &mut M, flags: u8) {
        let [low, high] = self.pc.to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
        self.push(bus, self.flags() | flags);
        self.i = true;
        let low = bus.read(0xFFFE);
        self.pc = u16::from_le_bytes([low, bus.read(0xFFFF)]);
    }

    /// Switched on: it begins where the cartridge says.
    pub fn start(&mut self, bus: &mut impl Bus) {
        let low = bus.read(0xFFFC);
        self.pc = u16::from_le_bytes([low, bus.read(0xFFFD)]);
    }

    /// One instruction. A processor that has stopped only lets time pass.
    pub fn step(&mut self, bus: &mut impl Bus) {
        if self.jammed {
            bus.read(0xFFFF);
            return;
        }
        let op = self.next(bus);
        self.run(bus, op);
    }

    #[inline(always)]
    fn run<M: Bus>(&mut self, bus: &mut M, op: u8) {
        use For::{Read, Write};
        // What is done with a value of memory, for all ways to get there.
        macro_rules! with {
            ($at:expr, |$c:ident, $v:ident| $do:expr) => {{
                let at = $at;
                let $v = bus.read(at);
                let $c = &mut *self;
                $do;
            }};
        }
        macro_rules! ora { ($at:expr) => { with!($at, |c, v| { let r = c.a | v; c.a = c.nz(r) }) } }
        macro_rules! and { ($at:expr) => { with!($at, |c, v| { let r = c.a & v; c.a = c.nz(r) }) } }
        macro_rules! eor { ($at:expr) => { with!($at, |c, v| { let r = c.a ^ v; c.a = c.nz(r) }) } }
        macro_rules! adc { ($at:expr) => { with!($at, |c, v| c.adc(v)) } }
        macro_rules! sbc { ($at:expr) => { with!($at, |c, v| c.sbc(v)) } }
        macro_rules! cmp { ($at:expr) => { with!($at, |c, v| c.compare(c.a, v)) } }
        macro_rules! cpx { ($at:expr) => { with!($at, |c, v| c.compare(c.x, v)) } }
        macro_rules! cpy { ($at:expr) => { with!($at, |c, v| c.compare(c.y, v)) } }
        macro_rules! lda { ($at:expr) => { with!($at, |c, v| c.a = c.nz(v)) } }
        macro_rules! ldx { ($at:expr) => { with!($at, |c, v| c.x = c.nz(v)) } }
        macro_rules! ldy { ($at:expr) => { with!($at, |c, v| c.y = c.nz(v)) } }
        macro_rules! lax { ($at:expr) => { with!($at, |c, v| { c.a = c.nz(v); c.x = v }) } }
        macro_rules! bit { ($at:expr) => { with!($at, |c, v| { c.z = c.a & v; c.n = v; c.v = v & 0x40 != 0 }) } }
        macro_rules! nop { ($at:expr) => { with!($at, |_c, _v| {}) } }
        macro_rules! sta { ($at:expr) => {{ let at = $at; bus.write(at, self.a) }} }
        macro_rules! stx { ($at:expr) => {{ let at = $at; bus.write(at, self.x) }} }
        macro_rules! sty { ($at:expr) => {{ let at = $at; bus.write(at, self.y) }} }
        macro_rules! sax { ($at:expr) => {{ let at = $at; bus.write(at, self.a & self.x) }} }
        macro_rules! asl { ($at:expr) => {{ let at = $at; self.change(bus, at, Cpu::asl); }} }
        macro_rules! lsr { ($at:expr) => {{ let at = $at; self.change(bus, at, Cpu::lsr); }} }
        macro_rules! rol { ($at:expr) => {{ let at = $at; self.change(bus, at, Cpu::rol); }} }
        macro_rules! ror { ($at:expr) => {{ let at = $at; self.change(bus, at, Cpu::ror); }} }
        macro_rules! inc { ($at:expr) => {{ let at = $at; self.change(bus, at, |c, v| c.nz(v.wrapping_add(1))); }} }
        macro_rules! dec { ($at:expr) => {{ let at = $at; self.change(bus, at, |c, v| c.nz(v.wrapping_sub(1))); }} }
        macro_rules! slo { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, Cpu::asl); let c = &mut *self; let r = c.a | v; c.a = c.nz(r) }} }
        macro_rules! rla { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, Cpu::rol); let c = &mut *self; let r = c.a & v; c.a = c.nz(r) }} }
        macro_rules! sre { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, Cpu::lsr); let c = &mut *self; let r = c.a ^ v; c.a = c.nz(r) }} }
        macro_rules! rra { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, Cpu::ror); self.adc(v) }} }
        macro_rules! dcp { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, |_, v| v.wrapping_sub(1)); let c = &mut *self; c.compare(c.a, v) }} }
        macro_rules! isc { ($at:expr) => {{ let at = $at; let v = self.change(bus, at, |_, v| v.wrapping_add(1)); self.sbc(v) }} }
        // The byte behind the opcode.
        macro_rules! imm { () => {{ let at = self.pc; self.pc = at.wrapping_add(1); at }} }
        // Without anything behind the opcode: the next byte is read and thrown away.
        macro_rules! implied { (|$c:ident| $do:expr) => {{ bus.read(self.pc); let $c = &mut *self; $do; }} }
        macro_rules! zp { () => { self.zp(bus) } }
        macro_rules! zpx { () => { self.zp_at(bus, self.x) } }
        macro_rules! zpy { () => { self.zp_at(bus, self.y) } }
        macro_rules! abs { () => { self.next_word(bus) } }
        macro_rules! abx { ($what:expr) => { self.abs_at(bus, self.x, $what) } }
        macro_rules! aby { ($what:expr) => { self.abs_at(bus, self.y, $what) } }
        macro_rules! izx { () => { self.izx(bus) } }
        macro_rules! izy { ($what:expr) => { self.izy(bus, $what) } }

        match op {
            0x00 => {
                // BRK. The byte behind it is skipped.
                self.next(bus);
                self.enter(bus, B);
            }
            0x01 => ora!(izx!()), 0x05 => ora!(zp!()), 0x09 => ora!(imm!()), 0x0D => ora!(abs!()),
            0x11 => ora!(izy!(Read)), 0x15 => ora!(zpx!()), 0x19 => ora!(aby!(Read)), 0x1D => ora!(abx!(Read)),
            0x21 => and!(izx!()), 0x25 => and!(zp!()), 0x29 => and!(imm!()), 0x2D => and!(abs!()),
            0x31 => and!(izy!(Read)), 0x35 => and!(zpx!()), 0x39 => and!(aby!(Read)), 0x3D => and!(abx!(Read)),
            0x41 => eor!(izx!()), 0x45 => eor!(zp!()), 0x49 => eor!(imm!()), 0x4D => eor!(abs!()),
            0x51 => eor!(izy!(Read)), 0x55 => eor!(zpx!()), 0x59 => eor!(aby!(Read)), 0x5D => eor!(abx!(Read)),
            0x61 => adc!(izx!()), 0x65 => adc!(zp!()), 0x69 => adc!(imm!()), 0x6D => adc!(abs!()),
            0x71 => adc!(izy!(Read)), 0x75 => adc!(zpx!()), 0x79 => adc!(aby!(Read)), 0x7D => adc!(abx!(Read)),
            0xE1 => sbc!(izx!()), 0xE5 => sbc!(zp!()), 0xE9 | 0xEB => sbc!(imm!()), 0xED => sbc!(abs!()),
            0xF1 => sbc!(izy!(Read)), 0xF5 => sbc!(zpx!()), 0xF9 => sbc!(aby!(Read)), 0xFD => sbc!(abx!(Read)),
            0xC1 => cmp!(izx!()), 0xC5 => cmp!(zp!()), 0xC9 => cmp!(imm!()), 0xCD => cmp!(abs!()),
            0xD1 => cmp!(izy!(Read)), 0xD5 => cmp!(zpx!()), 0xD9 => cmp!(aby!(Read)), 0xDD => cmp!(abx!(Read)),
            0xE0 => cpx!(imm!()), 0xE4 => cpx!(zp!()), 0xEC => cpx!(abs!()),
            0xC0 => cpy!(imm!()), 0xC4 => cpy!(zp!()), 0xCC => cpy!(abs!()),
            0xA1 => lda!(izx!()), 0xA5 => lda!(zp!()), 0xA9 => lda!(imm!()), 0xAD => lda!(abs!()),
            0xB1 => lda!(izy!(Read)), 0xB5 => lda!(zpx!()), 0xB9 => lda!(aby!(Read)), 0xBD => lda!(abx!(Read)),
            0xA2 => ldx!(imm!()), 0xA6 => ldx!(zp!()), 0xAE => ldx!(abs!()), 0xB6 => ldx!(zpy!()), 0xBE => ldx!(aby!(Read)),
            0xA0 => ldy!(imm!()), 0xA4 => ldy!(zp!()), 0xAC => ldy!(abs!()), 0xB4 => ldy!(zpx!()), 0xBC => ldy!(abx!(Read)),
            0x24 => bit!(zp!()), 0x2C => bit!(abs!()),
            0x81 => sta!(izx!()), 0x85 => sta!(zp!()), 0x8D => sta!(abs!()),
            0x91 => sta!(izy!(Write)), 0x95 => sta!(zpx!()), 0x99 => sta!(aby!(Write)), 0x9D => sta!(abx!(Write)),
            0x86 => stx!(zp!()), 0x8E => stx!(abs!()), 0x96 => stx!(zpy!()),
            0x84 => sty!(zp!()), 0x8C => sty!(abs!()), 0x94 => sty!(zpx!()),

            0x0A => implied!(|c| c.a = c.asl(c.a)), 0x06 => asl!(zp!()), 0x0E => asl!(abs!()), 0x16 => asl!(zpx!()), 0x1E => asl!(abx!(Write)),
            0x2A => implied!(|c| c.a = c.rol(c.a)), 0x26 => rol!(zp!()), 0x2E => rol!(abs!()), 0x36 => rol!(zpx!()), 0x3E => rol!(abx!(Write)),
            0x4A => implied!(|c| c.a = c.lsr(c.a)), 0x46 => lsr!(zp!()), 0x4E => lsr!(abs!()), 0x56 => lsr!(zpx!()), 0x5E => lsr!(abx!(Write)),
            0x6A => implied!(|c| c.a = c.ror(c.a)), 0x66 => ror!(zp!()), 0x6E => ror!(abs!()), 0x76 => ror!(zpx!()), 0x7E => ror!(abx!(Write)),
            0xE6 => inc!(zp!()), 0xEE => inc!(abs!()), 0xF6 => inc!(zpx!()), 0xFE => inc!(abx!(Write)),
            0xC6 => dec!(zp!()), 0xCE => dec!(abs!()), 0xD6 => dec!(zpx!()), 0xDE => dec!(abx!(Write)),
            0xE8 => implied!(|c| c.x = c.nz(c.x.wrapping_add(1))),
            0xC8 => implied!(|c| c.y = c.nz(c.y.wrapping_add(1))),
            0xCA => implied!(|c| c.x = c.nz(c.x.wrapping_sub(1))),
            0x88 => implied!(|c| c.y = c.nz(c.y.wrapping_sub(1))),
            0xAA => implied!(|c| c.x = c.nz(c.a)),
            0x8A => implied!(|c| c.a = c.nz(c.x)),
            0xA8 => implied!(|c| c.y = c.nz(c.a)),
            0x98 => implied!(|c| c.a = c.nz(c.y)),
            0xBA => implied!(|c| c.x = c.nz(c.s)),
            0x9A => implied!(|c| c.s = c.x),
            0x18 => implied!(|c| c.c = false),
            0x38 => implied!(|c| c.c = true),
            0x58 => implied!(|c| c.i = false),
            0x78 => implied!(|c| c.i = true),
            0xB8 => implied!(|c| c.v = false),
            0xD8 => implied!(|c| c.d = false),
            0xF8 => implied!(|c| c.d = true),

            0x10 => self.branch(bus, self.n & 0x80 == 0),
            0x30 => self.branch(bus, self.n & 0x80 != 0),
            0x50 => self.branch(bus, !self.v),
            0x70 => self.branch(bus, self.v),
            0x90 => self.branch(bus, !self.c),
            0xB0 => self.branch(bus, self.c),
            0xD0 => self.branch(bus, self.z != 0),
            0xF0 => self.branch(bus, self.z == 0),

            0x4C => self.pc = self.next_word(bus),
            0x6C => {
                // It doesn't carry within the address.
                let at = self.next_word(bus);
                let low = bus.read(at);
                let high = bus.read(at & 0xFF00 | (at as u8).wrapping_add(1) as u16);
                self.pc = u16::from_le_bytes([low, high]);
            }
            0x20 => {
                let low = self.next(bus);
                bus.read(0x100 | self.s as u16);
                let [back_low, back_high] = self.pc.to_le_bytes();
                self.push(bus, back_high);
                self.push(bus, back_low);
                self.pc = u16::from_le_bytes([low, bus.read(self.pc)]);
            }
            0x60 => {
                bus.read(self.pc);
                bus.read(0x100 | self.s as u16);
                let low = self.pop(bus);
                self.pc = u16::from_le_bytes([low, self.pop(bus)]);
                self.next(bus);
            }
            0x40 => {
                bus.read(self.pc);
                bus.read(0x100 | self.s as u16);
                let flags = self.pop(bus);
                self.set_flags(flags);
                let low = self.pop(bus);
                self.pc = u16::from_le_bytes([low, self.pop(bus)]);
            }
            0x48 => {
                bus.read(self.pc);
                self.push(bus, self.a);
            }
            0x08 => {
                bus.read(self.pc);
                self.push(bus, self.flags() | B);
            }
            0x68 => {
                bus.read(self.pc);
                bus.read(0x100 | self.s as u16);
                let value = self.pop(bus);
                self.a = self.nz(value);
            }
            0x28 => {
                bus.read(self.pc);
                bus.read(0x100 | self.s as u16);
                let flags = self.pop(bus);
                self.set_flags(flags);
            }

            // Nobody documented these.
            0x1A | 0x3A | 0x5A | 0x7A | 0xDA | 0xEA | 0xFA => implied!(|_c| {}),
            0x80 | 0x82 | 0x89 | 0xC2 | 0xE2 => nop!(imm!()),
            0x04 | 0x44 | 0x64 => nop!(zp!()),
            0x14 | 0x34 | 0x54 | 0x74 | 0xD4 | 0xF4 => nop!(zpx!()),
            0x0C => nop!(abs!()),
            0x1C | 0x3C | 0x5C | 0x7C | 0xDC | 0xFC => nop!(abx!(Read)),
            0x07 => slo!(zp!()), 0x17 => slo!(zpx!()), 0x0F => slo!(abs!()), 0x1F => slo!(abx!(Write)), 0x1B => slo!(aby!(Write)), 0x03 => slo!(izx!()), 0x13 => slo!(izy!(Write)),
            0x27 => rla!(zp!()), 0x37 => rla!(zpx!()), 0x2F => rla!(abs!()), 0x3F => rla!(abx!(Write)), 0x3B => rla!(aby!(Write)), 0x23 => rla!(izx!()), 0x33 => rla!(izy!(Write)),
            0x47 => sre!(zp!()), 0x57 => sre!(zpx!()), 0x4F => sre!(abs!()), 0x5F => sre!(abx!(Write)), 0x5B => sre!(aby!(Write)), 0x43 => sre!(izx!()), 0x53 => sre!(izy!(Write)),
            0x67 => rra!(zp!()), 0x77 => rra!(zpx!()), 0x6F => rra!(abs!()), 0x7F => rra!(abx!(Write)), 0x7B => rra!(aby!(Write)), 0x63 => rra!(izx!()), 0x73 => rra!(izy!(Write)),
            0xC7 => dcp!(zp!()), 0xD7 => dcp!(zpx!()), 0xCF => dcp!(abs!()), 0xDF => dcp!(abx!(Write)), 0xDB => dcp!(aby!(Write)), 0xC3 => dcp!(izx!()), 0xD3 => dcp!(izy!(Write)),
            0xE7 => isc!(zp!()), 0xF7 => isc!(zpx!()), 0xEF => isc!(abs!()), 0xFF => isc!(abx!(Write)), 0xFB => isc!(aby!(Write)), 0xE3 => isc!(izx!()), 0xF3 => isc!(izy!(Write)),
            0xA7 => lax!(zp!()), 0xB7 => lax!(zpy!()), 0xAF => lax!(abs!()), 0xBF => lax!(aby!(Read)), 0xA3 => lax!(izx!()), 0xB3 => lax!(izy!(Read)),
            0x87 => sax!(zp!()), 0x97 => sax!(zpy!()), 0x8F => sax!(abs!()), 0x83 => sax!(izx!()),
            // ANC, ALR, ARR, LXA, AXS
            0x0B | 0x2B => with!(imm!(), |c, v| { let r = c.a & v; c.a = c.nz(r); c.c = r & 0x80 != 0 }),
            0x4B => with!(imm!(), |c, v| { let r = c.a & v; c.a = c.lsr(r) }),
            0x6B => with!(imm!(), |c, v| {
                let both = c.a & v;
                let r = both >> 1 | (c.c as u8) << 7;
                c.a = c.nz(r);
                (c.c, c.v) = (r & 0x40 != 0, (r >> 6 ^ r >> 5) & 1 != 0);
                if c.d {
                    // Each digit is put right by what it was before the shift.
                    c.v = (r ^ both) & 0x40 != 0;
                    if (both & 15) + (both & 1) > 5 {
                        c.a = c.a & 0xF0 | c.a.wrapping_add(6) & 15;
                    }
                    c.c = (both as u16 & 0xF0) + (both as u16 & 0x10) > 0x50;
                    if c.c {
                        c.a = c.a.wrapping_add(0x60);
                    }
                }
            }),
            0xAB => with!(imm!(), |c, v| { let r = (c.a | 0xEE) & v; c.a = c.nz(r); c.x = r }),
            0xCB => with!(imm!(), |c, v| { let r = c.a & c.x; c.c = r >= v; c.x = c.nz(r.wrapping_sub(v)) }),
            // XAA: what comes out differs from chip to chip.
            0x8B => with!(imm!(), |c, v| { let r = (c.a | 0xEE) & c.x & v; c.a = c.nz(r) }),
            // LAS
            0xBB => with!(aby!(Read), |c, v| { let r = c.s & v; c.a = c.nz(r); (c.x, c.s) = (r, r) }),
            // SHY, SHX, SHA, TAS
            0x9C => { let base = self.next_word(bus); self.store_high(bus, base, self.x, self.y) }
            0x9E => { let base = self.next_word(bus); self.store_high(bus, base, self.y, self.x) }
            0x9F => { let base = self.next_word(bus); self.store_high(bus, base, self.y, self.a & self.x) }
            0x93 => { let at = self.next(bus); let base = self.word_in_zp(bus, at); self.store_high(bus, base, self.y, self.a & self.x) }
            0x9B => { let base = self.next_word(bus); self.s = self.a & self.x; self.store_high(bus, base, self.y, self.s) }
            0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => self.jammed = true,
        }
    }
}
