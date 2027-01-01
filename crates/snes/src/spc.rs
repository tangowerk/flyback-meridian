//! The SPC700, processor of the sound. Like the other one: each cycle is an access or a pause, in the order in which it does them, because its ports and timers notice reads.

use crate::cpu::Bus;
use crate::state::kept;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spc {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub n: bool,
    pub v: bool,
    /// The direct page is the second one.
    pub p: bool,
    pub b: bool,
    pub h: bool,
    pub i: bool,
    pub z: bool,
    pub c: bool,
    /// SLEEP or STOP: nothing wakes it up here.
    pub stopped: bool,
}
kept!(Spc { a x y sp pc n v p b h i z c stopped });

impl Spc {
    pub fn flags(&self) -> u8 {
        (self.n as u8) << 7 | (self.v as u8) << 6 | (self.p as u8) << 5 | (self.b as u8) << 4 | (self.h as u8) << 3 | (self.i as u8) << 2 | (self.z as u8) << 1 | self.c as u8
    }

    pub fn set_flags(&mut self, p: u8) {
        let bit = |i: u8| p >> i & 1 != 0;
        (self.n, self.v, self.p, self.b, self.h, self.i, self.z, self.c) = (bit(7), bit(6), bit(5), bit(4), bit(3), bit(2), bit(1), bit(0));
    }

    #[inline(always)]
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let value = bus.read(self.pc as u32);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    #[inline(always)]
    fn fetch_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let low = self.fetch(bus);
        u16::from_le_bytes([low, self.fetch(bus)])
    }

    #[inline(always)]
    fn page(&self, at: u8) -> u32 {
        (self.p as u32) << 8 | at as u32
    }

    fn page_word<B: Bus>(&mut self, bus: &mut B, at: u8) -> u16 {
        let low = bus.read(self.page(at));
        u16::from_le_bytes([low, bus.read(self.page(at.wrapping_add(1)))])
    }

    fn word<B: Bus>(&mut self, bus: &mut B, at: u16) -> u16 {
        let low = bus.read(at as u32);
        u16::from_le_bytes([low, bus.read(at.wrapping_add(1) as u32)])
    }

    #[inline(always)]
    fn push<B: Bus>(&mut self, bus: &mut B, value: u8) {
        bus.write(0x100 | self.sp as u32, value);
        self.sp = self.sp.wrapping_sub(1);
    }

    #[inline(always)]
    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x100 | self.sp as u32)
    }

    fn push_word<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.push(bus, (value >> 8) as u8);
        self.push(bus, value as u8);
    }

    fn pull_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let low = self.pull(bus);
        u16::from_le_bytes([low, self.pull(bus)])
    }

    #[inline(always)]
    fn nz(&mut self, value: u8) -> u8 {
        (self.n, self.z) = (value & 0x80 != 0, value == 0);
        value
    }

    /// Where the operand is, by the lower five bits of an instruction, for those that have eight in a row. With all pauses before the access.
    #[inline(always)]
    fn operand<B: Bus>(&mut self, bus: &mut B, how: u8) -> u32 {
        match how & 0x1F {
            0x04 => { let at = self.fetch(bus); self.page(at) }
            0x05 => self.fetch_word(bus) as u32,
            0x06 => { bus.idle(); self.page(self.x) }
            0x07 => { let at = self.fetch(bus); bus.idle(); self.page_word(bus, at.wrapping_add(self.x)) as u32 }
            0x14 => { let at = self.fetch(bus); bus.idle(); self.page(at.wrapping_add(self.x)) }
            0x15 => { let at = self.fetch_word(bus); bus.idle(); at.wrapping_add(self.x as u16) as u32 }
            0x16 => { let at = self.fetch_word(bus); bus.idle(); at.wrapping_add(self.y as u16) as u32 }
            // Storing adds up after it has the address, loading before.
            _ => {
                let at = self.fetch(bus);
                if how != 0xD7 {
                    bus.idle();
                }
                let base = self.page_word(bus, at);
                if how == 0xD7 {
                    bus.idle();
                }
                base.wrapping_add(self.y as u16) as u32
            }
        }
    }

    /// OR AND EOR CMP ADC SBC, by their upper three bits. `None`: only the flags change.
    #[inline(always)]
    fn compute(&mut self, what: u8, a: u8, b: u8) -> Option<u8> {
        Some(match what {
            0 => self.nz(a | b),
            1 => self.nz(a & b),
            2 => self.nz(a ^ b),
            3 => {
                self.c = a >= b;
                self.nz(a.wrapping_sub(b));
                return None;
            }
            4 => self.add(a, b),
            _ => self.add(a, !b),
        })
    }

    fn add(&mut self, a: u8, b: u8) -> u8 {
        let sum = a as u32 + b as u32 + self.c as u32;
        self.c = sum > 0xFF;
        self.h = (a ^ b ^ sum as u8) & 0x10 != 0;
        self.v = (a ^ sum as u8) & (b ^ sum as u8) & 0x80 != 0;
        self.nz(sum as u8)
    }

    /// ASL ROL LSR ROR DEC INC
    #[inline(always)]
    fn change(&mut self, what: u8, value: u8) -> u8 {
        let carry = self.c as u8;
        let new = match what {
            0 | 1 => { self.c = value & 0x80 != 0; value << 1 | if what == 1 { carry } else { 0 } }
            2 | 3 => { self.c = value & 1 != 0; value >> 1 | if what == 3 { carry << 7 } else { 0 } }
            4 => value.wrapping_sub(1),
            _ => value.wrapping_add(1),
        };
        self.nz(new)
    }

    #[inline(always)]
    fn modify<B: Bus>(&mut self, bus: &mut B, at: u32, what: u8) {
        let value = bus.read(at);
        let new = self.change(what, value);
        bus.write(at, new);
    }

    /// Reads before it writes, as nearly all do.
    #[inline(always)]
    fn store<B: Bus>(&mut self, bus: &mut B, at: u32, value: u8) {
        bus.read(at);
        bus.write(at, value);
    }

    #[inline(always)]
    fn branch<B: Bus>(&mut self, bus: &mut B, when: bool) {
        let by = self.fetch(bus) as i8;
        if when {
            bus.idle();
            bus.idle();
            self.pc = self.pc.wrapping_add_signed(by as i16);
        }
    }

    fn call<B: Bus>(&mut self, bus: &mut B, to: u16) {
        bus.idle();
        self.push_word(bus, self.pc);
        bus.idle();
        self.pc = to;
    }

    /// Address of 13 bits and the number of a bit.
    fn bit<B: Bus>(&mut self, bus: &mut B) -> (u32, u8) {
        let at = self.fetch_word(bus);
        ((at & 0x1FFF) as u32, (at >> 13) as u8)
    }

    fn sum_wide(&mut self, a: u16, b: u16) -> u16 {
        let low = self.add(a as u8, b as u8);
        let high = self.add((a >> 8) as u8, (b >> 8) as u8);
        let sum = u16::from_le_bytes([low, high]);
        self.z = sum == 0;
        sum
    }

    /// One instruction. Stopped: a cycle.
    #[inline(always)]
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.stopped {
            return bus.idle();
        }
        let op = self.fetch(bus);
        match op {
            // With A. In the last but one row A is stored, in the last one loaded.
            0x04 | 0x24 | 0x44 | 0x64 | 0x84 | 0xA4 => self.with_a(bus, op, 0x04),
            0x05 | 0x25 | 0x45 | 0x65 | 0x85 | 0xA5 => self.with_a(bus, op, 0x05),
            0x06 | 0x26 | 0x46 | 0x66 | 0x86 | 0xA6 => self.with_a(bus, op, 0x06),
            0x07 | 0x27 | 0x47 | 0x67 | 0x87 | 0xA7 => self.with_a(bus, op, 0x07),
            0x14 | 0x34 | 0x54 | 0x74 | 0x94 | 0xB4 => self.with_a(bus, op, 0x14),
            0x15 | 0x35 | 0x55 | 0x75 | 0x95 | 0xB5 => self.with_a(bus, op, 0x15),
            0x16 | 0x36 | 0x56 | 0x76 | 0x96 | 0xB6 => self.with_a(bus, op, 0x16),
            0x17 | 0x37 | 0x57 | 0x77 | 0x97 | 0xB7 => self.with_a(bus, op, 0x17),
            0xC4..=0xC7 | 0xD4..=0xD7 => { let at = self.operand(bus, op); self.store(bus, at, self.a) }
            0xE4..=0xE7 | 0xF4..=0xF7 => { let at = self.operand(bus, op); let value = bus.read(at); self.a = self.nz(value) }
            0x08 | 0x28 | 0x48 | 0x68 | 0x88 | 0xA8 => { let b = self.fetch(bus); if let Some(a) = self.compute(op >> 5, self.a, b) { self.a = a } }
            // In memory.
            0x09 | 0x29 | 0x49 | 0x69 | 0x89 | 0xA9 => {
                let from = self.fetch(bus);
                let b = bus.read(self.page(from));
                let to = self.fetch(bus);
                self.compute_in(bus, op, self.page(to), b);
            }
            0x18 | 0x38 | 0x58 | 0x78 | 0x98 | 0xB8 => {
                let b = self.fetch(bus);
                let to = self.fetch(bus);
                self.compute_in(bus, op, self.page(to), b);
            }
            0x19 | 0x39 | 0x59 | 0x79 | 0x99 | 0xB9 => {
                bus.idle();
                let b = bus.read(self.page(self.y));
                self.compute_in(bus, op, self.page(self.x), b);
            }
            0x0B | 0x2B | 0x4B | 0x6B | 0x8B | 0xAB => { let at = self.fetch(bus); self.modify(bus, self.page(at), op >> 5) }
            0x1B | 0x3B | 0x5B | 0x7B | 0x9B | 0xBB => { let at = self.operand(bus, 0x14); self.modify(bus, at, op >> 5) }
            0x0C | 0x2C | 0x4C | 0x6C | 0x8C | 0xAC => { let at = self.fetch_word(bus) as u32; self.modify(bus, at, op >> 5) }
            0x1C | 0x3C | 0x5C | 0x7C | 0x9C | 0xBC => { bus.idle(); self.a = self.change(op >> 5, self.a) }
            0x1D | 0x3D => { bus.idle(); self.x = self.change(4 + (op >> 5), self.x) }
            0xDC | 0xFC => { bus.idle(); self.y = self.change((op >> 5) - 2, self.y) }
            // Moving.
            0xE8 => { let value = self.fetch(bus); self.a = self.nz(value) }
            0xCD => { let value = self.fetch(bus); self.x = self.nz(value) }
            0x8D => { let value = self.fetch(bus); self.y = self.nz(value) }
            0x7D => { bus.idle(); self.a = self.nz(self.x) }
            0x5D => { bus.idle(); self.x = self.nz(self.a) }
            0xDD => { bus.idle(); self.a = self.nz(self.y) }
            0xFD => { bus.idle(); self.y = self.nz(self.a) }
            0x9D => { bus.idle(); self.x = self.nz(self.sp) }
            0xBD => { bus.idle(); self.sp = self.x }
            0xBF => { bus.idle(); let value = bus.read(self.page(self.x)); bus.idle(); self.x = self.x.wrapping_add(1); self.a = self.nz(value) }
            0xAF => { bus.idle(); bus.idle(); bus.write(self.page(self.x), self.a); self.x = self.x.wrapping_add(1) }
            0xF8 => { let at = self.operand(bus, 0x04); let value = bus.read(at); self.x = self.nz(value) }
            0xE9 => { let at = self.operand(bus, 0x05); let value = bus.read(at); self.x = self.nz(value) }
            0xF9 => { let at = self.page_y(bus); let value = bus.read(at); self.x = self.nz(value) }
            0xEB => { let at = self.operand(bus, 0x04); let value = bus.read(at); self.y = self.nz(value) }
            0xEC => { let at = self.operand(bus, 0x05); let value = bus.read(at); self.y = self.nz(value) }
            0xFB => { let at = self.operand(bus, 0x14); let value = bus.read(at); self.y = self.nz(value) }
            0xD8 => { let at = self.operand(bus, 0x04); self.store(bus, at, self.x) }
            0xC9 => { let at = self.operand(bus, 0x05); self.store(bus, at, self.x) }
            0xD9 => { let at = self.page_y(bus); self.store(bus, at, self.x) }
            0xCB => { let at = self.operand(bus, 0x04); self.store(bus, at, self.y) }
            0xCC => { let at = self.operand(bus, 0x05); self.store(bus, at, self.y) }
            0xDB => { let at = self.operand(bus, 0x14); self.store(bus, at, self.y) }
            0x8F => { let value = self.fetch(bus); let at = self.fetch(bus); self.store(bus, self.page(at), value) }
            0xFA => {
                let from = self.fetch(bus);
                let value = bus.read(self.page(from));
                let to = self.fetch(bus);
                bus.write(self.page(to), value);
            }
            // X and Y compared.
            0xC8 => { let b = self.fetch(bus); self.compute(3, self.x, b); }
            0x3E => { let at = self.operand(bus, 0x04); let b = bus.read(at); self.compute(3, self.x, b); }
            0x1E => { let at = self.operand(bus, 0x05); let b = bus.read(at); self.compute(3, self.x, b); }
            0xAD => { let b = self.fetch(bus); self.compute(3, self.y, b); }
            0x7E => { let at = self.operand(bus, 0x04); let b = bus.read(at); self.compute(3, self.y, b); }
            0x5E => { let at = self.operand(bus, 0x05); let b = bus.read(at); self.compute(3, self.y, b); }
            // Words.
            0xBA | 0x7A | 0x9A | 0x5A => {
                let at = self.fetch(bus);
                let low = bus.read(self.page(at));
                if op != 0x5A {
                    bus.idle();
                }
                let b = u16::from_le_bytes([low, bus.read(self.page(at.wrapping_add(1)))]);
                let a = u16::from_le_bytes([self.a, self.y]);
                let result = match op {
                    0xBA => b,
                    0x7A => { self.c = false; self.sum_wide(a, b) }
                    0x9A => { self.c = true; self.sum_wide(a, !b) }
                    _ => {
                        self.c = a >= b;
                        a.wrapping_sub(b)
                    }
                };
                (self.n, self.z) = (result & 0x8000 != 0, result == 0);
                if op != 0x5A {
                    [self.a, self.y] = result.to_le_bytes();
                }
            }
            0xDA => {
                let at = self.fetch(bus);
                self.store(bus, self.page(at), self.a);
                bus.write(self.page(at.wrapping_add(1)), self.y);
            }
            0x3A | 0x1A => {
                let at = self.fetch(bus);
                let low = bus.read(self.page(at));
                let by = if op == 0x3A { 1u16 } else { 0xFFFF };
                let new = (low as u16).wrapping_add(by);
                bus.write(self.page(at), new as u8);
                let next = self.page(at.wrapping_add(1));
                let high = bus.read(next).wrapping_add((new >> 8) as u8);
                bus.write(next, high);
                (self.n, self.z) = (high & 0x80 != 0, high == 0 && new as u8 == 0);
            }
            0xCF => {
                (0..8).for_each(|_| bus.idle());
                [self.a, self.y] = (self.y as u16 * self.a as u16).to_le_bytes();
                self.nz(self.y);
            }
            0x9E => {
                (0..11).for_each(|_| bus.idle());
                self.divide();
            }
            0xDF => {
                bus.idle();
                bus.idle();
                if self.c || self.a > 0x99 {
                    (self.a, self.c) = (self.a.wrapping_add(0x60), true);
                }
                if self.h || self.a & 15 > 9 {
                    self.a = self.a.wrapping_add(6);
                }
                self.nz(self.a);
            }
            0xBE => {
                bus.idle();
                bus.idle();
                if !self.c || self.a > 0x99 {
                    (self.a, self.c) = (self.a.wrapping_sub(0x60), false);
                }
                if !self.h || self.a & 15 > 9 {
                    self.a = self.a.wrapping_sub(6);
                }
                self.nz(self.a);
            }
            0x9F => { (0..4).for_each(|_| bus.idle()); self.a = self.nz(self.a.rotate_left(4)) }
            // Bits.
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xA2 | 0xC2 | 0xE2 => { let at = self.operand(bus, 0x04); let value = bus.read(at); bus.write(at, value | 1 << (op >> 5)) }
            0x12 | 0x32 | 0x52 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => { let at = self.operand(bus, 0x04); let value = bus.read(at); bus.write(at, value & !(1 << (op >> 5))) }
            0x03 | 0x23 | 0x43 | 0x63 | 0x83 | 0xA3 | 0xC3 | 0xE3 | 0x13 | 0x33 | 0x53 | 0x73 | 0x93 | 0xB3 | 0xD3 | 0xF3 => {
                let at = self.operand(bus, 0x04);
                let value = bus.read(at);
                bus.idle();
                self.branch(bus, (value >> (op >> 5) & 1 != 0) == (op & 0x10 == 0));
            }
            0x0E | 0x4E => {
                let at = self.fetch_word(bus) as u32;
                let value = bus.read(at);
                bus.read(at);
                self.nz(self.a.wrapping_sub(value));
                bus.write(at, if op == 0x0E { value | self.a } else { value & !self.a });
            }
            0x0A | 0x2A | 0x4A | 0x6A | 0x8A | 0xAA => {
                let (at, bit) = self.bit(bus);
                let value = bus.read(at) >> bit & 1 != 0;
                if matches!(op, 0x0A | 0x2A | 0x8A) {
                    bus.idle();
                }
                self.c = match op { 0x0A => self.c | value, 0x2A => self.c | !value, 0x4A => self.c & value, 0x6A => self.c & !value, 0x8A => self.c ^ value, _ => value };
            }
            0xCA => {
                let (at, bit) = self.bit(bus);
                let value = bus.read(at);
                bus.idle();
                bus.write(at, value & !(1 << bit) | (self.c as u8) << bit);
            }
            0xEA => {
                let (at, bit) = self.bit(bus);
                let value = bus.read(at);
                bus.write(at, value ^ 1 << bit);
            }
            // Branches.
            0x10 => self.branch(bus, !self.n),
            0x30 => self.branch(bus, self.n),
            0x50 => self.branch(bus, !self.v),
            0x70 => self.branch(bus, self.v),
            0x90 => self.branch(bus, !self.c),
            0xB0 => self.branch(bus, self.c),
            0xD0 => self.branch(bus, !self.z),
            0xF0 => self.branch(bus, self.z),
            0x2F => self.branch(bus, true),
            0x2E | 0xDE => {
                let at = self.operand(bus, if op == 0x2E { 0x04 } else { 0x14 });
                let value = bus.read(at);
                bus.idle();
                self.branch(bus, value != self.a);
            }
            0x6E => {
                let at = self.operand(bus, 0x04);
                let value = bus.read(at).wrapping_sub(1);
                bus.write(at, value);
                self.branch(bus, value != 0);
            }
            0xFE => { bus.idle(); bus.idle(); self.y = self.y.wrapping_sub(1); self.branch(bus, self.y != 0) }
            0x5F => self.pc = self.fetch_word(bus),
            0x1F => { let at = self.fetch_word(bus); bus.idle(); self.pc = self.word(bus, at.wrapping_add(self.x as u16)) }
            0x3F => { let to = self.fetch_word(bus); self.call(bus, to); bus.idle() }
            0x4F => { let low = self.fetch(bus); self.call(bus, 0xFF00 | low as u16) }
            0x01 | 0x11 | 0x21 | 0x31 | 0x41 | 0x51 | 0x61 | 0x71 | 0x81 | 0x91 | 0xA1 | 0xB1 | 0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                bus.idle();
                self.call(bus, 0);
                self.pc = self.word(bus, 0xFFDE - 2 * (op >> 4) as u16);
            }
            0x0F => {
                bus.idle();
                self.push_word(bus, self.pc);
                self.push(bus, self.flags());
                bus.idle();
                (self.b, self.i) = (true, false);
                self.pc = self.word(bus, 0xFFDE);
            }
            0x6F => { bus.idle(); bus.idle(); self.pc = self.pull_word(bus) }
            0x7F => { bus.idle(); bus.idle(); let p = self.pull(bus); self.set_flags(p); self.pc = self.pull_word(bus) }
            // The stack.
            0x0D => self.put(bus, self.flags()),
            0x2D => self.put(bus, self.a),
            0x4D => self.put(bus, self.x),
            0x6D => self.put(bus, self.y),
            0x8E => { bus.idle(); bus.idle(); let p = self.pull(bus); self.set_flags(p) }
            0xAE => { bus.idle(); bus.idle(); self.a = self.pull(bus) }
            0xCE => { bus.idle(); bus.idle(); self.x = self.pull(bus) }
            0xEE => { bus.idle(); bus.idle(); self.y = self.pull(bus) }
            // Flags.
            0x00 => bus.idle(),
            0x20 => { bus.idle(); self.p = false }
            0x40 => { bus.idle(); self.p = true }
            0x60 => { bus.idle(); self.c = false }
            0x80 => { bus.idle(); self.c = true }
            0xE0 => { bus.idle(); (self.v, self.h) = (false, false) }
            0xED => { bus.idle(); bus.idle(); self.c = !self.c }
            0xA0 => { bus.idle(); bus.idle(); self.i = true }
            0xC0 => { bus.idle(); bus.idle(); self.i = false }
            0xEF | 0xFF => { bus.idle(); bus.idle(); self.stopped = true }
        }
    }

    #[inline(always)]
    fn with_a<B: Bus>(&mut self, bus: &mut B, op: u8, how: u8) {
        let at = self.operand(bus, how);
        let b = bus.read(at);
        if let Some(a) = self.compute(op >> 5, self.a, b) {
            self.a = a;
        }
    }

    #[inline(always)]
    fn compute_in<B: Bus>(&mut self, bus: &mut B, op: u8, at: u32, b: u8) {
        let a = bus.read(at);
        match self.compute(op >> 5, a, b) {
            Some(value) => bus.write(at, value),
            None => bus.idle(),
        }
    }

    fn page_y<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let at = self.fetch(bus);
        bus.idle();
        self.page(at.wrapping_add(self.y))
    }

    fn put<B: Bus>(&mut self, bus: &mut B, value: u8) {
        bus.idle();
        self.push(bus, value);
        bus.idle();
    }

    /// As the chip does it, bit by bit in 17 of them: so also what is too large for A comes out as there.
    fn divide(&mut self) {
        self.h = self.y & 15 >= self.x & 15;
        let by = (self.x as u32) << 9;
        let mut rest = (self.y as u32) << 8 | self.a as u32;
        for _ in 0..9 {
            rest <<= 1;
            if rest & 0x2_0000 != 0 {
                rest = rest & 0x1_FFFF | 1;
            }
            if rest >= by {
                rest ^= 1;
            }
            if rest & 1 != 0 {
                rest = rest.wrapping_sub(by) & 0x1_FFFF;
            }
        }
        (self.a, self.y, self.v) = (rest as u8, (rest >> 9) as u8, rest & 0x100 != 0);
        self.nz(self.a);
    }
}
