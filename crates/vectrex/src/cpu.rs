//! The 6809: every instruction as the row of bus cycles that its data sheet shows, so that whatever is on the bus sees each access in its own
//! cycle. Cycles in which it only computes are [`Bus::idle`].
//!
//! Instructions that no data sheet has do what the chip was seen to do, as far as programs could want it: the second names of others, and a
//! prefix that nothing belongs to does nothing. Those that stop the real chip until it is reset stop this one, too.

use crate::state::kept;

pub trait Bus {
    fn read(&mut self, at: u16) -> u8;
    fn write(&mut self, at: u16, v: u8);
    fn idle(&mut self);
    /// Whether somebody holds these lines down now. Asked between two instructions.
    fn irq(&mut self) -> bool;
    fn firq(&mut self) -> bool;
}

pub mod flag {
    pub const C: u8 = 1;
    pub const V: u8 = 2;
    pub const Z: u8 = 4;
    pub const N: u8 = 8;
    pub const I: u8 = 16;
    pub const H: u8 = 32;
    pub const F: u8 = 64;
    /// The whole machine is on the stack, not only the way back.
    pub const E: u8 = 128;
}
use flag::*;

/// What it waits for.
const RUNS: u8 = 0;
/// An interrupt, with everything on the stack already (CWAI).
const HOLDS: u8 = 1;
/// Any interrupt line, taken or not (SYNC).
const SYNC: u8 = 2;
/// Nothing but a reset helps.
const STUCK: u8 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub a: u8,
    pub b: u8,
    pub dp: u8,
    pub cc: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub pc: u16,
    waits: u8,
    /// The prefix of an instruction that has more of them than one step takes: it goes on with the next one. 0: none.
    page: u8,
}
kept!(Cpu { a b dp cc x y u s pc waits page });

/// Prefixes that one step takes. A whole cartridge may be full of them.
const PREFIXES: usize = 16;

const RESET: u16 = 0xFFFE;
const SWI: u16 = 0xFFFA;
const IRQ: u16 = 0xFFF8;
const FIRQ: u16 = 0xFFF6;
const SWI2: u16 = 0xFFF4;
const SWI3: u16 = 0xFFF2;

fn sign(v: u8) -> u16 {
    v as i8 as u16
}

impl Cpu {
    pub fn reset(&mut self, bus: &mut impl Bus) {
        (self.dp, self.waits) = (0, RUNS);
        self.cc |= I | F;
        self.pc = self.word(bus, RESET);
        bus.idle();
    }

    /// Whether it does nothing until somebody calls: time can go on in larger steps.
    pub fn waits(&self) -> bool {
        self.waits != RUNS
    }

    pub fn d(&self) -> u16 {
        u16::from_be_bytes([self.a, self.b])
    }

    pub fn set_d(&mut self, v: u16) {
        [self.a, self.b] = v.to_be_bytes();
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch_word(&mut self, bus: &mut impl Bus) -> u16 {
        let high = self.fetch(bus);
        u16::from_be_bytes([high, self.fetch(bus)])
    }

    fn word(&mut self, bus: &mut impl Bus, at: u16) -> u16 {
        let high = bus.read(at);
        u16::from_be_bytes([high, bus.read(at.wrapping_add(1))])
    }

    fn idle(&self, bus: &mut impl Bus, n: u32) {
        (0..n).for_each(|_| bus.idle());
    }

    fn is(&self, flags: u8) -> bool {
        self.cc & flags != 0
    }

    fn set(&mut self, flags: u8, on: bool) {
        if on { self.cc |= flags } else { self.cc &= !flags }
    }

    fn nz8(&mut self, v: u8) {
        self.cc = self.cc & !(N | Z) | if v == 0 { Z } else { v >> 4 & N };
    }

    fn nz16(&mut self, v: u16) {
        self.cc = self.cc & !(N | Z) | if v == 0 { Z } else { (v >> 12) as u8 & N };
    }

    /// One of the two stacks: the other one's pointer lies on it.
    fn stack(&mut self, user: bool) -> &mut u16 {
        if user { &mut self.u } else { &mut self.s }
    }

    fn push(&mut self, bus: &mut impl Bus, user: bool, v: u8) {
        let sp = self.stack(user);
        *sp = sp.wrapping_sub(1);
        let at = *sp;
        bus.write(at, v);
    }

    fn push_word(&mut self, bus: &mut impl Bus, user: bool, v: u16) {
        let [high, low] = v.to_be_bytes();
        self.push(bus, user, low);
        self.push(bus, user, high);
    }

    fn pull(&mut self, bus: &mut impl Bus, user: bool) -> u8 {
        let sp = self.stack(user);
        let at = *sp;
        *sp = at.wrapping_add(1);
        bus.read(at)
    }

    fn pull_word(&mut self, bus: &mut impl Bus, user: bool) -> u16 {
        let high = self.pull(bus, user);
        u16::from_be_bytes([high, self.pull(bus, user)])
    }

    /// What `which` names, a bit for each: CC, A, B, DP, X, Y, the other stack pointer, PC.
    fn push_all(&mut self, bus: &mut impl Bus, user: bool, which: u8) {
        let other = if user { self.s } else { self.u };
        for (bit, v) in [(0x80, self.pc), (0x40, other), (0x20, self.y), (0x10, self.x)] {
            if which & bit != 0 {
                self.push_word(bus, user, v);
            }
        }
        for (bit, v) in [(8, self.dp), (4, self.b), (2, self.a), (1, self.cc)] {
            if which & bit != 0 {
                self.push(bus, user, v);
            }
        }
    }

    fn pull_all(&mut self, bus: &mut impl Bus, user: bool, which: u8) {
        if which & 1 != 0 {
            self.cc = self.pull(bus, user);
        }
        if which & 2 != 0 {
            self.a = self.pull(bus, user);
        }
        if which & 4 != 0 {
            self.b = self.pull(bus, user);
        }
        if which & 8 != 0 {
            self.dp = self.pull(bus, user);
        }
        if which & 0x10 != 0 {
            self.x = self.pull_word(bus, user);
        }
        if which & 0x20 != 0 {
            self.y = self.pull_word(bus, user);
        }
        if which & 0x40 != 0 {
            let v = self.pull_word(bus, user);
            *self.stack(!user) = v;
        }
        if which & 0x80 != 0 {
            self.pc = self.pull_word(bus, user);
        }
    }

    /// Where an interrupt goes on, with what is on the stack already.
    fn enter(&mut self, bus: &mut impl Bus, vector: u16, mask: u8) {
        bus.idle();
        self.cc |= mask;
        self.pc = self.word(bus, vector);
        bus.idle();
        self.waits = RUNS;
    }

    /// Takes an interrupt if there is one, or a cycle of waiting. True: that was all for now.
    fn interrupts(&mut self, bus: &mut impl Bus) -> bool {
        let (firq, irq) = (bus.firq(), bus.irq());
        if self.waits == RUNS && !firq && !irq {
            return false;
        }
        if self.waits == SYNC {
            bus.idle();
            if !firq && !irq {
                return true;
            }
            self.waits = RUNS;
        }
        if self.waits == STUCK {
            bus.idle();
            return true;
        }
        let holds = self.waits == HOLDS;
        if firq && !self.is(F) {
            if !holds {
                self.idle(bus, 3);
                self.set(E, false);
                self.push_all(bus, false, 0x81);
            }
            self.enter(bus, FIRQ, I | F);
            return true;
        }
        if irq && !self.is(I) {
            if !holds {
                self.idle(bus, 3);
                self.set(E, true);
                self.push_all(bus, false, 0xFF);
            }
            self.enter(bus, IRQ, I);
            return true;
        }
        if holds {
            bus.idle();
        }
        holds
    }

    fn direct(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.fetch(bus);
        bus.idle();
        u16::from_be_bytes([self.dp, low])
    }

    fn extended(&mut self, bus: &mut impl Bus) -> u16 {
        let at = self.fetch_word(bus);
        bus.idle();
        at
    }

    fn indexed(&mut self, bus: &mut impl Bus) -> u16 {
        let post = self.fetch(bus);
        let base = match post >> 5 & 3 {
            0 => self.x,
            1 => self.y,
            2 => self.u,
            _ => self.s,
        };
        let change = |cpu: &mut Self, by: i16| {
            let v = base.wrapping_add_signed(by);
            match post >> 5 & 3 {
                0 => cpu.x = v,
                1 => cpu.y = v,
                2 => cpu.u = v,
                _ => cpu.s = v,
            }
            v
        };
        if post & 0x80 == 0 {
            self.idle(bus, 2);
            return base.wrapping_add_signed(((post & 31) as i16 ^ 16) - 16);
        }
        let at = match post & 15 {
            0 => {
                change(self, 1);
                self.idle(bus, 3);
                base
            }
            1 => {
                change(self, 2);
                self.idle(bus, 4);
                base
            }
            2 => {
                self.idle(bus, 3);
                change(self, -1)
            }
            3 => {
                self.idle(bus, 4);
                change(self, -2)
            }
            4 => {
                self.idle(bus, 1);
                base
            }
            5 => {
                self.idle(bus, 2);
                base.wrapping_add(sign(self.b))
            }
            6 => {
                self.idle(bus, 2);
                base.wrapping_add(sign(self.a))
            }
            // Meant for a second accumulator that there is none of.
            7 | 10 | 14 => {
                self.idle(bus, 2);
                base
            }
            8 => {
                let by = self.fetch(bus);
                self.idle(bus, 1);
                base.wrapping_add(sign(by))
            }
            9 => {
                let by = self.fetch_word(bus);
                self.idle(bus, 3);
                base.wrapping_add(by)
            }
            11 => {
                self.idle(bus, 5);
                base.wrapping_add(self.d())
            }
            12 => {
                let by = self.fetch(bus);
                self.idle(bus, 1);
                self.pc.wrapping_add(sign(by))
            }
            13 => {
                let by = self.fetch_word(bus);
                self.idle(bus, 4);
                self.pc.wrapping_add(by)
            }
            _ => {
                let at = self.fetch_word(bus);
                self.idle(bus, 1);
                at
            }
        };
        if post & 0x10 == 0 {
            return at;
        }
        let at = self.word(bus, at);
        bus.idle();
        at
    }

    fn add8(&mut self, a: u8, b: u8, carry: u8) -> u8 {
        let sum = a as u16 + b as u16 + carry as u16;
        let v = sum as u8;
        self.nz8(v);
        self.set(C, sum > 0xFF);
        self.set(V, (a ^ v) & (b ^ v) & 0x80 != 0);
        self.set(H, (a ^ b ^ v) & 0x10 != 0);
        v
    }

    fn sub8(&mut self, a: u8, b: u8, carry: u8) -> u8 {
        let v = a.wrapping_sub(b).wrapping_sub(carry);
        self.nz8(v);
        self.set(C, (a as u16) < b as u16 + carry as u16);
        self.set(V, (a ^ b) & (a ^ v) & 0x80 != 0);
        v
    }

    fn sub16(&mut self, a: u16, b: u16) -> u16 {
        let v = a.wrapping_sub(b);
        self.nz16(v);
        self.set(C, a < b);
        self.set(V, (a ^ b) & (a ^ v) & 0x8000 != 0);
        v
    }

    fn add16(&mut self, a: u16, b: u16) -> u16 {
        let (v, carry) = a.overflowing_add(b);
        self.nz16(v);
        self.set(C, carry);
        self.set(V, (a ^ v) & (b ^ v) & 0x8000 != 0);
        v
    }

    fn logic(&mut self, v: u8) -> u8 {
        self.nz8(v);
        self.cc &= !V;
        v
    }

    /// Those with one operand, by the lower half of the opcode. `None`: it only looked.
    fn change(&mut self, what: u8, v: u8) -> Option<u8> {
        let carry = self.cc & C;
        let out = match what {
            // The second one is there twice: it is the one or the other.
            0 | 1 => self.sub8(0, v, 0),
            2 if carry == 0 => self.sub8(0, v, 0),
            2 | 3 => {
                let v = self.logic(!v);
                self.cc |= C;
                v
            }
            4 | 5 => {
                self.nz8(v >> 1);
                self.set(C, v & 1 != 0);
                v >> 1
            }
            6 => {
                let out = v >> 1 | carry << 7;
                self.nz8(out);
                self.set(C, v & 1 != 0);
                out
            }
            7 => {
                let out = v >> 1 | v & 0x80;
                self.nz8(out);
                self.set(C, v & 1 != 0);
                out
            }
            8 | 9 => {
                let out = v << 1 | if what == 9 { carry } else { 0 };
                self.nz8(out);
                self.set(C, v & 0x80 != 0);
                self.set(V, (v ^ v << 1) & 0x80 != 0);
                out
            }
            10 | 11 => {
                let out = v.wrapping_sub(1);
                self.nz8(out);
                self.set(V, v == 0x80);
                out
            }
            12 => {
                let out = v.wrapping_add(1);
                self.nz8(out);
                self.set(V, v == 0x7F);
                out
            }
            13 => {
                self.logic(v);
                return None;
            }
            _ => {
                self.cc = self.cc & !(N | V | C) | Z;
                0
            }
        };
        Some(out)
    }

    fn change_at(&mut self, bus: &mut impl Bus, what: u8, at: u16) {
        // Also what is only to be 0 is read before.
        let v = bus.read(at);
        bus.idle();
        match self.change(what, v) {
            Some(v) => bus.write(at, v),
            None => bus.idle(),
        }
    }

    /// Whether a branch is taken, by the lower half of the opcode.
    fn holds(&self, which: u8) -> bool {
        let (c, v, z, n) = (self.is(C), self.is(V), self.is(Z), self.is(N));
        let is = match which >> 1 {
            0 => true,
            1 => !(c || z),
            2 => !c,
            3 => !z,
            4 => !v,
            5 => !n,
            6 => n == v,
            _ => !z && n == v,
        };
        is != (which & 1 != 0)
    }

    /// A register by its number in EXG and TFR, as wide as the other one wants it.
    fn named(&self, which: u8) -> u16 {
        match which {
            0 => self.d(),
            1 => self.x,
            2 => self.y,
            3 => self.u,
            4 => self.s,
            5 => self.pc,
            // Into a wide one: nobody drives the upper half, or both halves are the same.
            8 => 0xFF00 | self.a as u16,
            9 => 0xFF00 | self.b as u16,
            10 => self.cc as u16 * 0x101,
            11 => self.dp as u16 * 0x101,
            _ => 0xFFFF,
        }
    }

    fn set_named(&mut self, which: u8, v: u16) {
        match which {
            0 => self.set_d(v),
            1 => self.x = v,
            2 => self.y = v,
            3 => self.u = v,
            4 => self.s = v,
            5 => self.pc = v,
            8 => self.a = v as u8,
            9 => self.b = v as u8,
            10 => self.cc = v as u8,
            11 => self.dp = v as u8,
            _ => {}
        }
    }

    fn decimal(&mut self) {
        let (low, high) = (self.a & 15, self.a >> 4);
        let mut by = 0;
        if low > 9 || self.is(H) {
            by |= 6;
        }
        if high > 9 || self.is(C) || high > 8 && low > 9 {
            by |= 0x60;
        }
        let sum = self.a as u16 + by as u16;
        self.a = sum as u8;
        self.nz8(self.a);
        // A carry that is there already stays. The data sheet leaves V open; it was seen to go.
        self.cc = self.cc & !V | if sum > 0xFF { C } else { 0 };
    }

    fn software(&mut self, bus: &mut impl Bus, vector: u16, mask: u8) {
        self.idle(bus, 2);
        self.set(E, true);
        self.push_all(bus, false, 0xFF);
        self.enter(bus, vector, mask);
    }

    fn jump_to(&mut self, bus: &mut impl Bus, at: u16) {
        self.idle(bus, 2);
        self.push_word(bus, false, self.pc);
        self.pc = at;
    }

    /// One instruction, an interrupt, or a cycle of waiting.
    pub fn step(&mut self, bus: &mut impl Bus) {
        // Of several prefixes the first one counts, and nothing comes between them and their instruction.
        let mut page = core::mem::take(&mut self.page);
        if page == 0 && self.interrupts(bus) {
            return;
        }
        let mut op = self.fetch(bus);
        for _ in 0..PREFIXES {
            if op != 0x10 && op != 0x11 {
                break;
            }
            if page == 0 {
                page = op;
            }
            op = self.fetch(bus);
        }
        if op == 0x10 || op == 0x11 {
            self.page = page;
            return;
        }
        match op >> 4 {
            0 | 6 | 7 => {
                let at = match op >> 4 {
                    0 => self.direct(bus),
                    6 => self.indexed(bus),
                    _ => self.extended(bus),
                };
                if op & 15 == 14 { self.pc = at } else { self.change_at(bus, op & 15, at) }
            }
            4 | 5 => {
                bus.idle();
                let to = if op & 0x10 == 0 { self.a } else { self.b };
                if let Some(v) = self.change(op & 15, to) {
                    *if op & 0x10 == 0 { &mut self.a } else { &mut self.b } = v;
                }
            }
            1 => self.others(bus, op),
            2 if page == 0 => {
                let by = self.fetch(bus);
                bus.idle();
                if self.holds(op & 15) {
                    self.pc = self.pc.wrapping_add(sign(by));
                }
            }
            2 => {
                let by = self.fetch_word(bus);
                bus.idle();
                if self.holds(op & 15) {
                    bus.idle();
                    self.pc = self.pc.wrapping_add(by);
                }
            }
            3 => self.stacks(bus, op, page),
            _ => self.accumulate(bus, op, page),
        }
    }

    fn others(&mut self, bus: &mut impl Bus, op: u8) {
        match op {
            0x13 => {
                bus.idle();
                self.waits = SYNC;
            }
            0x14 | 0x15 => self.waits = STUCK,
            0x16 => {
                let by = self.fetch_word(bus);
                self.idle(bus, 2);
                self.pc = self.pc.wrapping_add(by);
            }
            0x17 => {
                let by = self.fetch_word(bus);
                self.idle(bus, 2);
                self.jump_to(bus, self.pc.wrapping_add(by));
            }
            0x19 => {
                bus.idle();
                self.decimal();
            }
            0x1A => {
                self.cc |= self.fetch(bus);
                bus.idle();
            }
            0x1C => {
                self.cc &= self.fetch(bus);
                bus.idle();
            }
            0x1D => {
                bus.idle();
                self.a = if self.b & 0x80 != 0 { 0xFF } else { 0 };
                self.nz16(self.d());
            }
            0x1E => {
                let post = self.fetch(bus);
                self.idle(bus, 6);
                let (one, other) = (self.named(post >> 4), self.named(post & 15));
                self.set_named(post & 15, one);
                self.set_named(post >> 4, other);
            }
            0x1F => {
                let post = self.fetch(bus);
                self.idle(bus, 4);
                self.set_named(post & 15, self.named(post >> 4));
            }
            // NOP, and what has no name.
            _ => bus.idle(),
        }
    }

    fn stacks(&mut self, bus: &mut impl Bus, op: u8, page: u8) {
        match op {
            0x30..=0x33 => {
                let at = self.indexed(bus);
                bus.idle();
                match op & 3 {
                    0 => {
                        self.x = at;
                        self.set(Z, at == 0);
                    }
                    1 => {
                        self.y = at;
                        self.set(Z, at == 0);
                    }
                    2 => self.s = at,
                    _ => self.u = at,
                }
            }
            0x34 | 0x36 => {
                let which = self.fetch(bus);
                self.idle(bus, 3);
                self.push_all(bus, op & 2 != 0, which);
            }
            0x35 | 0x37 => {
                let which = self.fetch(bus);
                self.idle(bus, 2);
                self.pull_all(bus, op & 2 != 0, which);
                bus.idle();
            }
            0x39 => {
                bus.idle();
                self.pc = self.pull_word(bus, false);
                bus.idle();
            }
            0x3A => {
                self.idle(bus, 2);
                self.x = self.x.wrapping_add(self.b as u16);
            }
            0x3B => {
                bus.idle();
                self.cc = self.pull(bus, false);
                let rest = if self.is(E) { 0xFE } else { 0x80 };
                self.pull_all(bus, false, rest);
                bus.idle();
            }
            // The other one is the first without a word in the data sheet.
            0x38 | 0x3C => {
                self.cc &= self.fetch(bus);
                self.idle(bus, 1);
                if op == 0x3C {
                    self.set(E, true);
                    self.push_all(bus, false, 0xFF);
                    bus.idle();
                    self.waits = HOLDS;
                }
            }
            0x3D => {
                self.idle(bus, 10);
                let v = self.a as u16 * self.b as u16;
                self.set_d(v);
                self.set(Z, v == 0);
                self.set(C, v & 0x80 != 0);
            }
            0x3E => {
                self.software(bus, RESET, I | F);
            }
            _ => match page {
                0x10 => self.software(bus, SWI2, 0),
                0x11 => self.software(bus, SWI3, 0),
                _ => self.software(bus, SWI, I | F),
            },
        }
    }

    /// The upper half of all opcodes: a register and an operand.
    fn accumulate(&mut self, bus: &mut impl Bus, op: u8, page: u8) {
        let (what, second) = (op & 15, op & 0x40 != 0);
        let immediate = op & 0x30 == 0;
        if immediate && what == 13 {
            if second {
                self.waits = STUCK;
                return;
            }
            let by = self.fetch(bus);
            bus.idle();
            return self.jump_to(bus, self.pc.wrapping_add(sign(by)));
        }
        let wide = matches!(what, 3 | 12..=15);
        // Behind the opcode, or where it says.
        let at = match op >> 4 & 3 {
            0 => {
                let at = self.pc;
                self.pc = at.wrapping_add(1 + wide as u16);
                at
            }
            1 => self.direct(bus),
            2 => self.indexed(bus),
            _ => self.extended(bus),
        };
        if wide {
            return self.wide(bus, (what, second, page), at);
        }
        let to = if second { self.b } else { self.a };
        if what == 7 {
            // What is behind the opcode can't be written: it reads there.
            if immediate { bus.read(at); } else { bus.write(at, to) }
            self.logic(to);
            return;
        }
        let v = bus.read(at);
        let carry = self.cc & C;
        let out = match what {
            0 => self.sub8(to, v, 0),
            1 => {
                self.sub8(to, v, 0);
                return;
            }
            2 => self.sub8(to, v, carry),
            4 => self.logic(to & v),
            5 => {
                self.logic(to & v);
                return;
            }
            6 => self.logic(v),
            8 => self.logic(to ^ v),
            9 => self.add8(to, v, carry),
            10 => self.logic(to | v),
            _ => self.add8(to, v, 0),
        };
        *if second { &mut self.b } else { &mut self.a } = out;
    }

    fn wide(&mut self, bus: &mut impl Bus, (what, second, page): (u8, bool, u8), at: u16) {
        match (what, second) {
            (3, _) | (12, false) => {
                let v = self.word(bus, at);
                bus.idle();
                match (what, second, page) {
                    (3, false, 0) => {
                        let v = self.sub16(self.d(), v);
                        self.set_d(v);
                    }
                    (3, true, _) => {
                        let v = self.add16(self.d(), v);
                        self.set_d(v);
                    }
                    (3, _, 0x10) => _ = self.sub16(self.d(), v),
                    (3, ..) => _ = self.sub16(self.u, v),
                    (_, _, 0x10) => _ = self.sub16(self.y, v),
                    (_, _, 0x11) => _ = self.sub16(self.s, v),
                    _ => _ = self.sub16(self.x, v),
                }
            }
            (12, true) => {
                let v = self.word(bus, at);
                self.set_d(v);
                self.load(v);
            }
            (13, false) => self.jump_to(bus, at),
            (13, true) => {
                self.store(bus, at, self.d());
            }
            (14, _) => {
                let v = self.word(bus, at);
                self.load(v);
                *self.pointer(second, page) = v;
            }
            _ => {
                let v = *self.pointer(second, page);
                self.store(bus, at, v);
            }
        }
    }

    fn pointer(&mut self, second: bool, page: u8) -> &mut u16 {
        match (second, page) {
            (false, 0) => &mut self.x,
            (false, _) => &mut self.y,
            (true, 0) => &mut self.u,
            (true, _) => &mut self.s,
        }
    }

    fn load(&mut self, v: u16) {
        self.nz16(v);
        self.cc &= !V;
    }

    fn store(&mut self, bus: &mut impl Bus, at: u16, v: u16) {
        let [high, low] = v.to_be_bytes();
        bus.write(at, high);
        bus.write(at.wrapping_add(1), low);
        self.load(v);
    }
}
