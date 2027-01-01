//! The 65C816: every cycle of it is an access to the bus or a pause of one, in the right order. Written from the data sheet; what it leaves out (decimal numbers,
//! wrapping around in the mode of the 6502) is as the public tests of single instructions have it.
//!
//! Not only the console's own processor is one, also some cartridges have it: so the bus is somebody else's.

use crate::state::kept;

pub trait Bus {
    fn read(&mut self, at: u32) -> u8;
    fn write(&mut self, at: u32, value: u8);
    /// A cycle without an access.
    fn idle(&mut self);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    /// Where the direct page is.
    pub d: u16,
    pub pc: u16,
    /// Banks of the program and of the data.
    pub pb: u8,
    pub db: u8,
    pub n: bool,
    pub v: bool,
    /// A has 8 bits, X and Y have 8 bits.
    pub m: bool,
    pub xb: bool,
    pub dec: bool,
    pub i: bool,
    pub z: bool,
    pub c: bool,
    /// As a 6502.
    pub e: bool,
    /// It waits for an interrupt, or for the end of time.
    pub waits: bool,
    pub stopped: bool,
    /// Whether interrupts were off when it looked at their lines the last time, before the last cycle of the instruction.
    pub i_then: bool,
}
kept!(Cpu { a x y s d pc pb db n v m xb dec i z c e waits stopped i_then });

/// The four ways to be interrupted, by the place of their vector in the mode of the 65816.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Cop,
    Brk,
    Nmi,
    Irq,
}

/// An address, and how far the one behind it goes: in the direct page and on the stack it stays in the first bank.
#[derive(Clone, Copy)]
struct At(u32, u32);

const NEAR: u32 = 0xFFFF;
const FAR: u32 = 0xFF_FFFF;

impl At {
    #[inline(always)]
    fn next(self) -> u32 {
        self.0.wrapping_add(1) & self.1
    }
}

impl Cpu {
    pub fn flags(&self) -> u8 {
        (self.n as u8) << 7 | (self.v as u8) << 6 | ((self.m | self.e) as u8) << 5 | ((self.xb | self.e) as u8) << 4 | (self.dec as u8) << 3 | (self.i as u8) << 2 | (self.z as u8) << 1 | self.c as u8
    }

    pub fn set_flags(&mut self, p: u8) {
        let bit = |i: u8| p >> i & 1 != 0;
        (self.n, self.v, self.dec, self.i, self.z, self.c) = (bit(7), bit(6), bit(3), bit(2), bit(1), bit(0));
        (self.m, self.xb) = (bit(5) | self.e, bit(4) | self.e);
        self.narrow();
    }

    /// What follows from its modes.
    fn narrow(&mut self) {
        if self.xb {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
        if self.e {
            self.s = self.s & 0xFF | 0x100;
        }
    }

    /// Switched on, or the button was pressed.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        *self = Cpu { a: self.a, x: self.x & 0xFF, y: self.y & 0xFF, s: self.s & 0xFF | 0x100, e: true, m: true, xb: true, i: true, i_then: true, ..Cpu::default() };
        for _ in 0..2 {
            bus.idle();
        }
        for _ in 0..3 {
            bus.read(self.s as u32);
            self.s = self.s.wrapping_sub(1) & 0xFF | 0x100;
        }
        self.pc = self.word(bus, At(0xFFFC, NEAR));
    }

    /// An interrupt from outside instead of the next instruction.
    pub fn interrupt<B: Bus>(&mut self, bus: &mut B, cause: Cause) {
        bus.read(self.here());
        bus.idle();
        self.enter(bus, cause, false);
        self.i_then = true;
    }

    fn enter<B: Bus>(&mut self, bus: &mut B, cause: Cause, by_program: bool) {
        if !self.e {
            self.push(bus, self.pb);
        }
        self.push(bus, (self.pc >> 8) as u8);
        self.push(bus, self.pc as u8);
        // A 6502 says there whether it was a BRK.
        let p = if self.e && !by_program { self.flags() & !0x10 } else { self.flags() };
        self.push(bus, p);
        (self.i, self.dec, self.pb) = (true, false, 0);
        let vector = match (cause, self.e) {
            (Cause::Cop, false) => 0xFFE4,
            (Cause::Brk, false) => 0xFFE6,
            (Cause::Nmi, false) => 0xFFEA,
            (Cause::Irq, false) => 0xFFEE,
            (Cause::Cop, true) => 0xFFF4,
            (Cause::Nmi, true) => 0xFFFA,
            (Cause::Brk | Cause::Irq, true) => 0xFFFE,
        };
        self.pc = self.word(bus, At(vector, NEAR));
    }

    // Fetching.

    #[inline(always)]
    fn here(&self) -> u32 {
        (self.pb as u32) << 16 | self.pc as u32
    }

    #[inline(always)]
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let value = bus.read(self.here());
        self.pc = self.pc.wrapping_add(1);
        value
    }

    #[inline(always)]
    fn fetch_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let low = self.fetch(bus);
        u16::from_le_bytes([low, self.fetch(bus)])
    }

    #[inline(always)]
    fn word<B: Bus>(&mut self, bus: &mut B, at: At) -> u16 {
        let low = bus.read(at.0);
        u16::from_le_bytes([low, bus.read(at.next())])
    }

    // The stack. What the 65816 has more than a 6502 leaves the page of a 6502's stack, and only then the pointer comes back: `far`.

    #[inline(always)]
    fn push<B: Bus>(&mut self, bus: &mut B, value: u8) {
        bus.write(self.s as u32, value);
        self.s = self.s.wrapping_sub(1);
        if self.e {
            self.s = self.s & 0xFF | 0x100;
        }
    }

    #[inline(always)]
    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        if self.e {
            self.s = self.s & 0xFF | 0x100;
        }
        bus.read(self.s as u32)
    }

    fn push_far<B: Bus>(&mut self, bus: &mut B, value: u16) {
        let [low, high] = value.to_le_bytes();
        for byte in [high, low] {
            bus.write(self.s as u32, byte);
            self.s = self.s.wrapping_sub(1);
        }
        self.narrow();
    }

    fn pull_far<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read(self.s as u32)
    }

    // Where an operand is.

    /// The direct page: a cycle more if it doesn't begin with a page.
    #[inline(always)]
    fn direct<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let offset = self.fetch(bus);
        if self.d & 0xFF != 0 {
            bus.idle();
        }
        offset
    }

    #[inline(always)]
    fn dp<B: Bus>(&mut self, bus: &mut B) -> At {
        At(self.d.wrapping_add(self.direct(bus) as u16) as u32, NEAR)
    }

    #[inline(always)]
    fn dp_by<B: Bus>(&mut self, bus: &mut B, by: u16) -> At {
        let offset = self.direct(bus);
        bus.idle();
        At(self.indexed(offset, by), NEAR)
    }

    /// As a 6502 it stays in the page, if the direct page is one.
    #[inline(always)]
    fn indexed(&self, offset: u8, by: u16) -> u32 {
        if self.e && self.d & 0xFF == 0 { (self.d | offset.wrapping_add(by as u8) as u16) as u32 } else { self.d.wrapping_add(offset as u16).wrapping_add(by) as u32 }
    }

    #[inline(always)]
    fn in_data(&self, at: u16) -> u32 {
        (self.db as u32) << 16 | at as u32
    }

    /// (dp)
    fn indirect<B: Bus>(&mut self, bus: &mut B) -> At {
        let offset = self.direct(bus);
        let low = bus.read(self.d.wrapping_add(offset as u16) as u32);
        let high = bus.read(self.indexed(offset, 1));
        At(self.in_data(u16::from_le_bytes([low, high])), FAR)
    }

    /// (dp,X)
    fn indirect_x<B: Bus>(&mut self, bus: &mut B) -> At {
        let offset = self.direct(bus);
        bus.idle();
        let at = self.indexed(offset, self.x);
        let low = bus.read(at);
        // As a 6502 the second byte stays in the page of the first, also if the direct page begins elsewhere: so say the tests that were written on a console, others don't.
        let next = if self.e { at & 0xFF00 | (at + 1) & 0xFF } else { (at + 1) & NEAR };
        let high = bus.read(next);
        At(self.in_data(u16::from_le_bytes([low, high])), FAR)
    }

    /// Adds an index: a cycle more if another page is reached, if the index has 16 bits, or if something is written.
    #[inline(always)]
    fn plus<B: Bus>(&mut self, bus: &mut B, base: u32, by: u16, writes: bool) -> At {
        let at = base.wrapping_add(by as u32) & FAR;
        if writes || !self.xb || (base ^ at) & 0xFF00 != 0 {
            bus.idle();
        }
        At(at, FAR)
    }

    /// (dp),Y
    fn indirect_y<B: Bus>(&mut self, bus: &mut B, writes: bool) -> At {
        let At(base, _) = self.indirect(bus);
        self.plus(bus, base, self.y, writes)
    }

    /// [dp], [dp],Y
    fn indirect_long<B: Bus>(&mut self, bus: &mut B, by: u16) -> At {
        let at = At(self.d.wrapping_add(self.direct(bus) as u16) as u32, NEAR);
        let low = self.word(bus, at);
        let bank = bus.read(at.0.wrapping_add(2) & NEAR);
        At(((bank as u32) << 16 | low as u32).wrapping_add(by as u32) & FAR, FAR)
    }

    #[inline(always)]
    fn absolute<B: Bus>(&mut self, bus: &mut B) -> At {
        let at = self.fetch_word(bus);
        At(self.in_data(at), FAR)
    }

    fn absolute_by<B: Bus>(&mut self, bus: &mut B, by: u16, writes: bool) -> At {
        let at = self.fetch_word(bus);
        self.plus(bus, self.in_data(at), by, writes)
    }

    fn long<B: Bus>(&mut self, bus: &mut B, by: u16) -> At {
        let low = self.fetch_word(bus);
        let bank = self.fetch(bus);
        At(((bank as u32) << 16 | low as u32).wrapping_add(by as u32) & FAR, FAR)
    }

    fn on_stack<B: Bus>(&mut self, bus: &mut B) -> At {
        let offset = self.fetch(bus);
        bus.idle();
        At(self.s.wrapping_add(offset as u16) as u32, NEAR)
    }

    /// (sr,S),Y
    fn on_stack_y<B: Bus>(&mut self, bus: &mut B) -> At {
        let at = self.on_stack(bus);
        let base = self.word(bus, at);
        bus.idle();
        At(self.in_data(base).wrapping_add(self.y as u32) & FAR, FAR)
    }

    /// One of the fifteen ways that the eight large instructions have in common.
    #[inline(always)]
    fn operand<B: Bus>(&mut self, bus: &mut B, how: u8, writes: bool) -> At {
        match how & 0x1F {
            0x01 => self.indirect_x(bus),
            0x03 => self.on_stack(bus),
            0x05 => self.dp(bus),
            0x07 => self.indirect_long(bus, 0),
            0x0D => self.absolute(bus),
            0x0F => self.long(bus, 0),
            0x11 => self.indirect_y(bus, writes),
            0x12 => self.indirect(bus),
            0x13 => self.on_stack_y(bus),
            0x15 => self.dp_by(bus, self.x),
            0x17 => self.indirect_long(bus, self.y),
            0x19 => self.absolute_by(bus, self.y, writes),
            0x1D => self.absolute_by(bus, self.x, writes),
            _ => self.long(bus, self.x),
        }
    }

    // Moving bytes and words.

    #[inline(always)]
    fn load<B: Bus>(&mut self, bus: &mut B, at: At, byte: bool) -> u16 {
        let low = bus.read(at.0);
        if byte { low as u16 } else { u16::from_le_bytes([low, bus.read(at.next())]) }
    }

    #[inline(always)]
    fn store<B: Bus>(&mut self, bus: &mut B, at: At, value: u16, byte: bool) {
        bus.write(at.0, value as u8);
        if !byte {
            bus.write(at.next(), (value >> 8) as u8);
        }
    }

    #[inline(always)]
    fn immediate<B: Bus>(&mut self, bus: &mut B, byte: bool) -> u16 {
        if byte { self.fetch(bus) as u16 } else { self.fetch_word(bus) }
    }

    #[inline(always)]
    fn nz(&mut self, value: u16, byte: bool) {
        if byte {
            (self.n, self.z) = (value & 0x80 != 0, value & 0xFF == 0);
        } else {
            (self.n, self.z) = (value & 0x8000 != 0, value == 0);
        }
    }

    #[inline(always)]
    fn set_a(&mut self, value: u16) {
        self.a = if self.m { self.a & 0xFF00 | value & 0xFF } else { value };
        self.nz(value, self.m);
    }

    #[inline(always)]
    fn a(&self) -> u16 {
        if self.m { self.a & 0xFF } else { self.a }
    }

    // Computing.

    #[inline(always)]
    fn add(&mut self, value: u16) {
        if self.dec {
            return self.decimal(value, false);
        }
        self.sum(value);
    }

    #[inline(always)]
    fn sum(&mut self, value: u16) {
        let (a, bits) = (self.a() as u32, if self.m { 8 } else { 16 });
        let sum = a + value as u32 + self.c as u32;
        self.c = sum >> bits != 0;
        self.v = (a ^ sum) & (value as u32 ^ sum) & 1 << (bits - 1) != 0;
        self.set_a(sum as u16);
    }

    #[inline(always)]
    fn subtract(&mut self, value: u16) {
        let value = if self.m { !value & 0xFF } else { !value };
        if self.dec {
            return self.decimal(value, true);
        }
        self.sum(value);
    }

    /// Digit by digit. The value of a subtraction is turned round already.
    #[cold]
    fn decimal(&mut self, value: u16, minus: bool) {
        let (a, value, digits) = (self.a() as i32, value as i32, if self.m { 2 } else { 4 });
        let (mut result, mut carry) = (0, self.c as i32);
        for digit in 0..digits {
            let shift = 4 * digit;
            let mut sum = (a >> shift & 15) + (value >> shift & 15) + carry;
            if digit == digits - 1 {
                // The overflow is that of the sum before its last digit is put right.
                let all = result | sum << shift;
                self.v = !(a ^ value) & (a ^ all) & 8 << shift != 0;
            }
            if minus {
                if sum < 16 {
                    sum = (sum - 6) & if digit == digits - 1 { 0xFFFF } else { 15 };
                    carry = 0;
                } else {
                    carry = 1;
                }
            } else {
                if sum > 9 {
                    sum += 6;
                }
                carry = (sum > 15) as i32;
            }
            result |= (sum & 15) << shift;
        }
        self.c = carry != 0;
        self.set_a(result as u16);
    }

    #[inline(always)]
    fn compare(&mut self, with: u16, value: u16, byte: bool) {
        self.c = with >= value;
        self.nz(with.wrapping_sub(value), byte);
    }

    fn test(&mut self, value: u16) {
        let top = if self.m { 7 } else { 15 };
        (self.n, self.v, self.z) = (value >> top & 1 != 0, value >> (top - 1) & 1 != 0, value & self.a() == 0);
    }

    /// The instructions that change a value where it is, by the upper three bits of theirs; 8 and 9 set and clear bits.
    #[inline(always)]
    fn change(&mut self, what: u8, value: u16, byte: bool) -> u16 {
        let top = if byte { 7 } else { 15 };
        let result = match what {
            0 | 1 => {
                let new = value << 1 | (what == 1 && self.c) as u16;
                self.c = value >> top & 1 != 0;
                new
            }
            2 | 3 => {
                let new = value >> 1 | ((what == 3 && self.c) as u16) << top;
                self.c = value & 1 != 0;
                new
            }
            6 => value.wrapping_sub(1),
            7 => value.wrapping_add(1),
            _ => {
                self.z = value & self.a() == 0;
                return if what == 8 { value | self.a() } else { value & !self.a() };
            }
        };
        self.nz(result, byte);
        result
    }

    fn modify<B: Bus>(&mut self, bus: &mut B, at: At, what: u8) {
        let value = self.load(bus, at, self.m);
        bus.idle();
        let value = self.change(what, value, self.m);
        // The upper byte comes first.
        if !self.m {
            bus.write(at.next(), (value >> 8) as u8);
        }
        bus.write(at.0, value as u8);
    }

    #[inline(always)]
    fn branch<B: Bus>(&mut self, bus: &mut B, when: bool) {
        let by = self.fetch(bus) as i8;
        if when {
            let to = self.pc.wrapping_add_signed(by as i16);
            bus.idle();
            if self.e && (to ^ self.pc) & 0xFF00 != 0 {
                bus.idle();
            }
            self.pc = to;
        }
    }

    fn push_wide<B: Bus>(&mut self, bus: &mut B, value: u16, byte: bool) {
        bus.idle();
        if !byte {
            self.push(bus, (value >> 8) as u8);
        }
        self.push(bus, value as u8);
    }

    fn pull_wide<B: Bus>(&mut self, bus: &mut B, byte: bool) -> u16 {
        bus.idle();
        bus.idle();
        let low = self.pull(bus);
        let value = if byte { low as u16 } else { u16::from_le_bytes([low, self.pull(bus)]) };
        self.nz(value, byte);
        value
    }

    /// Moves one byte, and is begun again as long as there are more.
    fn move_block<B: Bus>(&mut self, bus: &mut B, by: u16) {
        let to = self.fetch(bus);
        let from = self.fetch(bus);
        self.db = to;
        let value = bus.read((from as u32) << 16 | self.x as u32);
        bus.write((to as u32) << 16 | self.y as u32, value);
        bus.idle();
        bus.idle();
        let mask = if self.xb { 0xFF } else { 0xFFFF };
        self.x = self.x.wrapping_add(by) & mask;
        self.y = self.y.wrapping_add(by) & mask;
        self.a = self.a.wrapping_sub(1);
        if self.a != 0xFFFF {
            self.pc = self.pc.wrapping_sub(3);
        }
    }

    /// One instruction. While it waits, a cycle.
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.waits | self.stopped {
            return bus.idle();
        }
        let i = self.i;
        let op = self.fetch(bus);
        self.run(bus, op);
        // These change the flag in their last cycle: too late for a look at the lines.
        self.i_then = if matches!(op, 0x58 | 0x78 | 0x28 | 0xC2 | 0xE2) { i } else { self.i };
    }

    #[inline(always)]
    fn run<B: Bus>(&mut self, bus: &mut B, op: u8) {
        // The large ones: the operation is in the upper three bits, the way to the operand in the lower five.
        macro_rules! large {
            ($how:expr) => {{
                let what = op >> 5;
                let at = self.operand(bus, $how, what == 4);
                if what == 4 { self.store(bus, at, self.a, self.m) } else { let value = self.load(bus, at, self.m); self.compute(what, value) }
            }};
        }
        match op {
            0x01 | 0x21 | 0x41 | 0x61 | 0x81 | 0xA1 | 0xC1 | 0xE1 => large!(0x01),
            0x03 | 0x23 | 0x43 | 0x63 | 0x83 | 0xA3 | 0xC3 | 0xE3 => large!(0x03),
            0x05 | 0x25 | 0x45 | 0x65 | 0x85 | 0xA5 | 0xC5 | 0xE5 => large!(0x05),
            0x07 | 0x27 | 0x47 | 0x67 | 0x87 | 0xA7 | 0xC7 | 0xE7 => large!(0x07),
            0x0D | 0x2D | 0x4D | 0x6D | 0x8D | 0xAD | 0xCD | 0xED => large!(0x0D),
            0x0F | 0x2F | 0x4F | 0x6F | 0x8F | 0xAF | 0xCF | 0xEF => large!(0x0F),
            0x11 | 0x31 | 0x51 | 0x71 | 0x91 | 0xB1 | 0xD1 | 0xF1 => large!(0x11),
            0x12 | 0x32 | 0x52 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => large!(0x12),
            0x13 | 0x33 | 0x53 | 0x73 | 0x93 | 0xB3 | 0xD3 | 0xF3 => large!(0x13),
            0x15 | 0x35 | 0x55 | 0x75 | 0x95 | 0xB5 | 0xD5 | 0xF5 => large!(0x15),
            0x17 | 0x37 | 0x57 | 0x77 | 0x97 | 0xB7 | 0xD7 | 0xF7 => large!(0x17),
            0x19 | 0x39 | 0x59 | 0x79 | 0x99 | 0xB9 | 0xD9 | 0xF9 => large!(0x19),
            0x1D | 0x3D | 0x5D | 0x7D | 0x9D | 0xBD | 0xDD | 0xFD => large!(0x1D),
            0x1F | 0x3F | 0x5F | 0x7F | 0x9F | 0xBF | 0xDF | 0xFF => large!(0x1F),
            0x09 | 0x29 | 0x49 | 0x69 | 0xA9 | 0xC9 | 0xE9 => {
                let value = self.immediate(bus, self.m);
                self.compute(op >> 5, value);
            }
            // Changing in memory.
            0x06 | 0x26 | 0x46 | 0x66 | 0xC6 | 0xE6 => { let at = self.dp(bus); self.modify(bus, at, op >> 5) }
            0x16 | 0x36 | 0x56 | 0x76 | 0xD6 | 0xF6 => { let at = self.dp_by(bus, self.x); self.modify(bus, at, op >> 5) }
            0x0E | 0x2E | 0x4E | 0x6E | 0xCE | 0xEE => { let at = self.absolute(bus); self.modify(bus, at, op >> 5) }
            0x1E | 0x3E | 0x5E | 0x7E | 0xDE | 0xFE => { let at = self.absolute_by(bus, self.x, true); self.modify(bus, at, op >> 5) }
            // TSB and TRB
            0x04 | 0x14 => { let at = self.dp(bus); self.modify(bus, at, 8 + (op >> 4)) }
            0x0C | 0x1C => { let at = self.absolute(bus); self.modify(bus, at, 8 + (op >> 4)) }
            // In A.
            0x0A | 0x2A | 0x4A | 0x6A => { bus.idle(); let value = self.change(op >> 5, self.a(), self.m); self.set_a(value) }
            0x1A => { bus.idle(); self.set_a(self.a().wrapping_add(1)) }
            0x3A => { bus.idle(); self.set_a(self.a().wrapping_sub(1)) }
            // BIT
            0x24 => { let at = self.dp(bus); let value = self.load(bus, at, self.m); self.test(value) }
            0x2C => { let at = self.absolute(bus); let value = self.load(bus, at, self.m); self.test(value) }
            0x34 => { let at = self.dp_by(bus, self.x); let value = self.load(bus, at, self.m); self.test(value) }
            0x3C => { let at = self.absolute_by(bus, self.x, false); let value = self.load(bus, at, self.m); self.test(value) }
            0x89 => { let value = self.immediate(bus, self.m); self.z = value & self.a() == 0 }
            // LDX, LDY
            0xA2 => { let value = self.immediate(bus, self.xb); self.load_x(value) }
            0xA6 => { let at = self.dp(bus); let value = self.load(bus, at, self.xb); self.load_x(value) }
            0xAE => { let at = self.absolute(bus); let value = self.load(bus, at, self.xb); self.load_x(value) }
            0xB6 => { let at = self.dp_by(bus, self.y); let value = self.load(bus, at, self.xb); self.load_x(value) }
            0xBE => { let at = self.absolute_by(bus, self.y, false); let value = self.load(bus, at, self.xb); self.load_x(value) }
            0xA0 => { let value = self.immediate(bus, self.xb); self.load_y(value) }
            0xA4 => { let at = self.dp(bus); let value = self.load(bus, at, self.xb); self.load_y(value) }
            0xAC => { let at = self.absolute(bus); let value = self.load(bus, at, self.xb); self.load_y(value) }
            0xB4 => { let at = self.dp_by(bus, self.x); let value = self.load(bus, at, self.xb); self.load_y(value) }
            0xBC => { let at = self.absolute_by(bus, self.x, false); let value = self.load(bus, at, self.xb); self.load_y(value) }
            // STX, STY, STZ
            0x86 => { let at = self.dp(bus); self.store(bus, at, self.x, self.xb) }
            0x8E => { let at = self.absolute(bus); self.store(bus, at, self.x, self.xb) }
            0x96 => { let at = self.dp_by(bus, self.y); self.store(bus, at, self.x, self.xb) }
            0x84 => { let at = self.dp(bus); self.store(bus, at, self.y, self.xb) }
            0x8C => { let at = self.absolute(bus); self.store(bus, at, self.y, self.xb) }
            0x94 => { let at = self.dp_by(bus, self.x); self.store(bus, at, self.y, self.xb) }
            0x64 => { let at = self.dp(bus); self.store(bus, at, 0, self.m) }
            0x74 => { let at = self.dp_by(bus, self.x); self.store(bus, at, 0, self.m) }
            0x9C => { let at = self.absolute(bus); self.store(bus, at, 0, self.m) }
            0x9E => { let at = self.absolute_by(bus, self.x, true); self.store(bus, at, 0, self.m) }
            // CPX, CPY
            0xE0 => { let value = self.immediate(bus, self.xb); self.compare(self.x, value, self.xb) }
            0xE4 => { let at = self.dp(bus); let value = self.load(bus, at, self.xb); self.compare(self.x, value, self.xb) }
            0xEC => { let at = self.absolute(bus); let value = self.load(bus, at, self.xb); self.compare(self.x, value, self.xb) }
            0xC0 => { let value = self.immediate(bus, self.xb); self.compare(self.y, value, self.xb) }
            0xC4 => { let at = self.dp(bus); let value = self.load(bus, at, self.xb); self.compare(self.y, value, self.xb) }
            0xCC => { let at = self.absolute(bus); let value = self.load(bus, at, self.xb); self.compare(self.y, value, self.xb) }
            // Counting and moving in the registers.
            0xE8 => { bus.idle(); self.load_x(self.x.wrapping_add(1)) }
            0xCA => { bus.idle(); self.load_x(self.x.wrapping_sub(1)) }
            0xC8 => { bus.idle(); self.load_y(self.y.wrapping_add(1)) }
            0x88 => { bus.idle(); self.load_y(self.y.wrapping_sub(1)) }
            0xAA => { bus.idle(); self.load_x(self.a) }
            0xA8 => { bus.idle(); self.load_y(self.a) }
            0xBA => { bus.idle(); self.load_x(self.s) }
            0xBB => { bus.idle(); self.load_x(self.y) }
            0x9B => { bus.idle(); self.load_y(self.x) }
            0x8A => { bus.idle(); self.set_a(self.x) }
            0x98 => { bus.idle(); self.set_a(self.y) }
            0x9A => { bus.idle(); self.s = self.x; self.narrow() }
            0x1B => { bus.idle(); self.s = self.a; self.narrow() }
            0x3B => { bus.idle(); self.a = self.s; self.nz(self.a, false) }
            0x5B => { bus.idle(); self.d = self.a; self.nz(self.a, false) }
            0x7B => { bus.idle(); self.a = self.d; self.nz(self.a, false) }
            0xEB => { bus.idle(); bus.idle(); self.a = self.a.swap_bytes(); self.nz(self.a, true) }
            // Flags.
            0x18 => { bus.idle(); self.c = false }
            0x38 => { bus.idle(); self.c = true }
            0x58 => { bus.idle(); self.i = false }
            0x78 => { bus.idle(); self.i = true }
            0xB8 => { bus.idle(); self.v = false }
            0xD8 => { bus.idle(); self.dec = false }
            0xF8 => { bus.idle(); self.dec = true }
            0xC2 => { let bits = self.fetch(bus); bus.idle(); self.set_flags(self.flags() & !bits) }
            0xE2 => { let bits = self.fetch(bus); bus.idle(); self.set_flags(self.flags() | bits) }
            0xFB => {
                bus.idle();
                (self.c, self.e) = (self.e, self.c);
                (self.m, self.xb) = (self.m | self.e, self.xb | self.e);
                self.narrow();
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
            0x80 => self.branch(bus, true),
            0x82 => { let by = self.fetch_word(bus); bus.idle(); self.pc = self.pc.wrapping_add(by) }
            0x4C => self.pc = self.fetch_word(bus),
            0x5C => { let to = self.fetch_word(bus); self.pb = self.fetch(bus); self.pc = to }
            0x6C => { let at = self.fetch_word(bus); self.pc = self.word(bus, At(at as u32, NEAR)) }
            0x7C => { let at = self.table(bus); self.pc = self.word(bus, at) }
            0xDC => {
                let at = self.fetch_word(bus) as u32;
                let to = self.word(bus, At(at, NEAR));
                (self.pb, self.pc) = (bus.read((at + 2) & NEAR), to);
            }
            0x20 => {
                let to = self.fetch_word(bus);
                bus.idle();
                let back = self.pc.wrapping_sub(1);
                self.push(bus, (back >> 8) as u8);
                self.push(bus, back as u8);
                self.pc = to;
            }
            0xFC => {
                // The address of the way back is pushed before the last byte is read.
                let low = self.fetch(bus);
                self.push_far(bus, self.pc);
                let at = u16::from_le_bytes([low, self.fetch(bus)]);
                bus.idle();
                let at = at.wrapping_add(self.x);
                self.pc = self.word(bus, At((self.pb as u32) << 16 | at as u32, FAR));
            }
            0x22 => {
                let to = self.fetch_word(bus);
                bus.write(self.s as u32, self.pb);
                self.s = self.s.wrapping_sub(1);
                bus.idle();
                let bank = self.fetch(bus);
                self.push_far(bus, self.pc.wrapping_sub(1));
                (self.pb, self.pc) = (bank, to);
            }
            0x60 => {
                bus.idle();
                bus.idle();
                let low = self.pull(bus);
                self.pc = u16::from_le_bytes([low, self.pull(bus)]).wrapping_add(1);
                bus.idle();
            }
            0x6B => {
                bus.idle();
                bus.idle();
                let low = self.pull_far(bus);
                self.pc = u16::from_le_bytes([low, self.pull_far(bus)]).wrapping_add(1);
                self.pb = self.pull_far(bus);
                self.narrow();
            }
            0x40 => {
                bus.idle();
                bus.idle();
                let p = self.pull(bus);
                self.set_flags(p);
                let low = self.pull(bus);
                self.pc = u16::from_le_bytes([low, self.pull(bus)]);
                if !self.e {
                    self.pb = self.pull(bus);
                }
            }
            0x00 | 0x02 => {
                self.fetch(bus);
                self.enter(bus, if op == 0 { Cause::Brk } else { Cause::Cop }, true);
            }
            // The stack.
            0x48 => self.push_wide(bus, self.a, self.m),
            0xDA => self.push_wide(bus, self.x, self.xb),
            0x5A => self.push_wide(bus, self.y, self.xb),
            0x08 => self.push_wide(bus, self.flags() as u16, true),
            0x8B => self.push_wide(bus, self.db as u16, true),
            0x4B => self.push_wide(bus, self.pb as u16, true),
            0x0B => { bus.idle(); self.push_far(bus, self.d) }
            0x68 => { let value = self.pull_wide(bus, self.m); self.set_a(value) }
            0xFA => { let value = self.pull_wide(bus, self.xb); self.load_x(value) }
            0x7A => { let value = self.pull_wide(bus, self.xb); self.load_y(value) }
            0x28 => { bus.idle(); bus.idle(); let p = self.pull(bus); self.set_flags(p) }
            0xAB => { bus.idle(); bus.idle(); self.db = self.pull_far(bus); self.narrow(); self.nz(self.db as u16, true) }
            0x2B => {
                bus.idle();
                bus.idle();
                let low = self.pull_far(bus);
                self.d = u16::from_le_bytes([low, self.pull_far(bus)]);
                self.narrow();
                self.nz(self.d, false);
            }
            0xF4 => { let value = self.fetch_word(bus); self.push_far(bus, value) }
            0xD4 => { let at = self.dp(bus); let value = self.word(bus, at); self.push_far(bus, value) }
            0x62 => { let by = self.fetch_word(bus); bus.idle(); self.push_far(bus, self.pc.wrapping_add(by)) }
            0x54 => self.move_block(bus, 1),
            0x44 => self.move_block(bus, 0xFFFF),
            0xEA => bus.idle(),
            0x42 => { self.fetch(bus); }
            0xCB => { bus.idle(); bus.idle(); self.waits = true }
            0xDB => { bus.idle(); bus.idle(); self.stopped = true }
        }
    }

    /// (abs,X), in the bank of the program.
    fn table<B: Bus>(&mut self, bus: &mut B) -> At {
        let at = self.fetch_word(bus);
        bus.idle();
        At((self.pb as u32) << 16 | at.wrapping_add(self.x) as u32, FAR)
    }

    #[inline(always)]
    fn compute(&mut self, what: u8, value: u16) {
        match what {
            0 => self.set_a(self.a | value),
            1 => self.set_a(self.a & value),
            2 => self.set_a(self.a ^ value),
            3 => self.add(value),
            5 => self.set_a(value),
            6 => self.compare(self.a(), value, self.m),
            _ => self.subtract(value),
        }
    }

    #[inline(always)]
    fn load_x(&mut self, value: u16) {
        self.x = if self.xb { value & 0xFF } else { value };
        self.nz(value, self.xb);
    }

    #[inline(always)]
    fn load_y(&mut self, value: u16) {
        self.y = if self.xb { value & 0xFF } else { value };
        self.nz(value, self.xb);
    }
}
