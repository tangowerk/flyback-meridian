//! The coprocessor: a stack of eight numbers of 80 bits. What its arithmetic does is in [`crate::float`]; sine, logarithm and their like are
//! calculated with 53 bits only.

use core::cmp::Ordering;

use crate::blocks::Step;
use crate::float::{DENORMAL, Float, INEXACT, INVALID, Kind, Math, OVERFLOW, Quotient, UNDERFLOW, UP};
use crate::ops::ops;
use crate::{Bus, Cpu, Done, EM, MP, NE, TS};

/// Too many or too few on the stack.
const STACK: u16 = 0x40;
const ERROR: u16 = 0x80;
const C0: u16 = 0x100;
const C1: u16 = 0x200;
const C2: u16 = 0x400;
const C3: u16 = 0x4000;
const BUSY: u16 = 0x8000;
/// Exceptions that come before the result: nothing is changed then.
const BEFORE: u16 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Fpu {
    regs: [Float; 8],
    /// Which registers are in use.
    used: u8,
    top: u8,
    control: u16,
    /// Without the top.
    status: u16,
    /// Of the last instruction and its operand in memory: selector and offset.
    code: (u16, u32),
    data: (u16, u32),
    opcode: u16,
}

crate::kept!(Fpu { regs used top control status code data opcode });

impl Default for Fpu {
    fn default() -> Self {
        Self { regs: [Float::PLUS_ZERO; 8], used: 0, top: 0, control: 0x37F, status: 0, code: (0, 0), data: (0, 0), opcode: 0 }
    }
}

impl Fpu {
    pub(crate) fn is_impossible(&self) -> bool {
        self.top > 7
    }

    fn init(&mut self) {
        *self = Self { regs: self.regs, ..Self::default() };
    }

    fn place(&self, i: u8) -> usize {
        ((self.top + i) & 7) as usize
    }

    fn has(&self, i: u8) -> bool {
        self.used >> self.place(i) & 1 != 0
    }

    fn math(&self) -> Math {
        Math { control: self.control, flags: 0 }
    }

    fn status(&self) -> u16 {
        self.status | (self.top as u16) << 11
    }

    fn set_status(&mut self, v: u16) {
        self.top = (v >> 11 & 7) as u8;
        self.status = v & !(7 << 11);
        self.settle();
    }

    /// Whether an exception waits that isn't masked.
    fn settle(&mut self) {
        self.status &= !(ERROR | BUSY);
        if self.status & !self.control & 0x3F != 0 {
            self.status |= ERROR | BUSY;
        }
    }

    fn pending(&self) -> bool {
        self.status & ERROR != 0
    }

    /// Notes what happened. Whether the result may be stored.
    fn note(&mut self, mut flags: u16) -> bool {
        let ok = flags & BEFORE & !self.control == 0;
        if !ok {
            // There was no result that could be too big or not exact.
            flags &= BEFORE | STACK | if flags & STACK != 0 { C1 } else { 0 };
        }
        self.status = self.status & !C1 | flags & (0x3F | STACK | UP);
        self.settle();
        ok
    }

    /// Nothing there, or no room: if nobody wants to know, the answer is no number.
    fn stack_fault(&mut self, over: bool) -> bool {
        self.note(INVALID | STACK | if over { C1 } else { 0 })
    }

    fn put(&mut self, i: u8, v: Float) {
        let at = self.place(i);
        self.regs[at] = v;
        self.used |= 1 << at;
    }

    fn get(&self, i: u8) -> Float {
        self.regs[self.place(i)]
    }

    fn pop(&mut self) {
        self.used &= !(1 << self.top);
        self.top = (self.top + 1) & 7;
    }

    fn push(&mut self, v: Float, flags: u16) {
        let free = !self.has(7);
        let v = if free { v } else { Float::INDEFINITE };
        if if free { self.note(flags) } else { self.stack_fault(true) } {
            self.top = (self.top + 7) & 7;
            self.put(0, v);
        }
    }

    /// Both, or what to do without them.
    fn both(&mut self, a: u8, b: u8) -> Option<(Float, Float)> {
        (self.has(a) && self.has(b)).then(|| (self.get(a), self.get(b)))
    }

    /// ADD MUL COM COMP SUB SUBR DIV DIVR with `b`, to register `to`. Whether it was done.
    fn calculate(&mut self, op: u8, to: u8, a: Float, b: Float, flags: u16) -> bool {
        let mut m = self.math();
        // That a number was denormal is only worth telling if there is nothing worse.
        m.flags = if a.is_nan() || a.is_zero() && op == 7 { flags & !DENORMAL } else { flags };
        let flags = m.flags;
        if op & 6 == 2 {
            return self.compare(a, b, false, flags);
        }
        let r = match op {
            0 => m.add(a, b),
            1 => m.mul(a, b),
            4 => m.sub(a, b),
            5 => m.sub(b, a),
            6 => m.div(a, b),
            _ => m.div(b, a),
        };
        let ok = self.note(m.flags);
        if ok {
            self.put(to, r);
        }
        ok
    }

    fn compare(&mut self, a: Float, b: Float, quiet: bool, flags: u16) -> bool {
        let mut m = self.math();
        let order = m.compare(a, b, quiet);
        let ok = self.note(m.flags | flags);
        self.set_order(order);
        ok
    }

    fn set_order(&mut self, order: Option<Ordering>) {
        self.status = self.status & !(C0 | C2 | C3)
            | match order {
                None => C0 | C2 | C3,
                Some(Ordering::Less) => C0,
                Some(Ordering::Equal) => C3,
                Some(Ordering::Greater) => 0,
            };
    }

    /// An instruction of the first group with an operand from memory.
    fn with(&mut self, op: u8, b: Float, flags: u16) {
        let done = if self.has(0) {
            self.calculate(op, 0, self.get(0), b, flags)
        } else {
            let ok = self.stack_fault(false);
            self.nothing(op, 0, ok);
            ok
        };
        if op == 3 && done {
            self.pop();
        }
    }

    /// The answer if an operand was missing.
    fn nothing(&mut self, op: u8, to: u8, ok: bool) {
        if op & 6 == 2 {
            self.set_order(None);
        } else if ok {
            self.put(to, Float::INDEFINITE);
        }
    }

    /// The same with two registers.
    fn between(&mut self, op: u8, i: u8, to: u8, pops: u8) {
        let done = match self.both(to, if to == 0 { i } else { 0 }) {
            Some((a, b)) => self.calculate(op, to, a, b, 0),
            None => {
                let ok = self.stack_fault(false);
                self.nothing(op, to, ok);
                ok
            }
        };
        if done {
            for _ in 0..pops {
                self.pop();
            }
        }
    }

    /// The tags as an old program wants to see them: valid, 0, special, empty.
    fn tags(&self) -> u16 {
        (0..8)
            .map(|i| {
                let tag = match self.regs[i].kind() {
                    _ if self.used >> i & 1 == 0 => 3,
                    Kind::Zero => 1,
                    Kind::Normal => 0,
                    _ => 2,
                };
                tag << (2 * i)
            })
            .sum()
    }

    fn set_tags(&mut self, tags: u16) {
        self.used = (0..8).filter(|i| tags >> (2 * i) & 3 != 3).map(|i| 1 << i).sum();
    }

    /// D9 E0 to FF and what else works on the top alone.
    fn function(&mut self, n: u8) {
        if matches!(n, 0x28..=0x2E) {
            const NUMBERS: [(i32, u64, u64); 7] = [
                (0, 1 << 63, 0),
                (1, 0xD49A_784B_CD1B_8AFE, 0x492B_F6FF_4DAF_DB4D),
                (0, 0xB8AA_3B29_5C17_F0BB, 0xBE87_FED0_691D_3E89),
                (1, 0xC90F_DAA2_2168_C234, 0xC4C6_628B_80DC_1CD1),
                (-2, 0x9A20_9A84_FBCF_F798, 0x8F89_59AC_0B7C_9178),
                (-1, 0xB172_17F7_D1CF_79AB, 0xC9E3_B398_03F2_F6AF),
                (0, 0, 0),
            ];
            let (exp, mant, rest) = NUMBERS[n as usize - 0x28];
            let v = if mant == 0 { Float::PLUS_ZERO } else { self.math().constant(exp, mant, rest) };
            return self.push(v, 0);
        }
        match n {
            // FINCSTP and FDECSTP.
            0x36 | 0x37 => {
                self.top = (self.top + if n == 0x37 { 1 } else { 7 }) & 7;
                self.status &= !C1;
                return;
            }
            0x25 => return self.examine(),
            _ => {}
        }
        let two = matches!(n, 0x31 | 0x33 | 0x35 | 0x38 | 0x39 | 0x3D);
        if !self.has(0) || two && !self.has(1) {
            let ok = self.stack_fault(false);
            if matches!(n, 0x35 | 0x38) {
                self.status &= !C2;
            }
            match n {
                0x24 => self.set_order(None),
                // These leave their result one below.
                0x31 | 0x33 | 0x39 if ok => {
                    self.put(1, Float::INDEFINITE);
                    self.pop();
                }
                0x32 | 0x34 | 0x3B if ok => {
                    self.put(0, Float::INDEFINITE);
                    self.top = (self.top + 7) & 7;
                    self.put(0, Float::INDEFINITE);
                }
                _ if ok => self.put(0, Float::INDEFINITE),
                _ => {}
            }
            return;
        }
        let a = self.get(0);
        let b = self.get(1);
        let mut m = self.math();
        match n {
            0x20 | 0x21 => {
                self.status &= !C1;
                self.put(0, if n == 0x20 { a.negated() } else { a.absolute() });
            }
            0x24 => {
                self.compare(a, Float::PLUS_ZERO, false, 0);
            }
            0x30 => {
                let r = m.power(a);
                self.replace(r, m.flags);
            }
            0x31 | 0x39 | 0x33 => {
                let r = match n {
                    0x31 => m.logarithm(a, b, false),
                    0x39 => m.logarithm(a, b, true),
                    _ => m.angle(b, a),
                };
                if self.note(m.flags) {
                    self.put(1, r);
                    self.pop();
                }
            }
            0x32 | 0x3B | 0x3E | 0x3F => {
                let turned = m.turned(a);
                self.status &= !C2;
                let Some((sin, cos)) = turned else {
                    // Too far: the program has to make it smaller first.
                    self.status = self.status & !C1 | C2;
                    return;
                };
                match n {
                    0x3E | 0x3F => {
                        self.replace(if n == 0x3E { sin } else { cos }, m.flags);
                    }
                    _ => {
                        if self.has(7) {
                            if self.stack_fault(true) {
                                self.put(0, Float::INDEFINITE);
                                self.top = (self.top + 7) & 7;
                                self.put(0, Float::INDEFINITE);
                            }
                            return;
                        }
                        let (first, second) = if n == 0x3B {
                            (sin, cos)
                        } else if sin.is_nan() {
                            (sin, sin)
                        } else {
                            (m.tangent(sin, cos), Float::ONE)
                        };
                        if self.note(m.flags) {
                            self.put(0, first);
                            self.push(second, m.flags);
                        }
                    }
                }
            }
            0x34 => {
                if self.has(7) {
                    if self.stack_fault(true) {
                        self.put(0, Float::INDEFINITE);
                        self.top = (self.top + 7) & 7;
                        self.put(0, Float::INDEFINITE);
                    }
                    return;
                }
                let (exp, rest) = m.split(a);
                if self.note(m.flags) {
                    self.put(0, exp);
                    self.push(rest, m.flags);
                }
            }
            0x35 | 0x38 => {
                let (r, q) = m.rem(a, b, n == 0x35);
                let ok = self.replace(r, m.flags);
                self.status &= !C2;
                match q {
                    _ if !ok => {}
                    Quotient::Nothing => {}
                    Quotient::Later => self.status = self.status & !(C0 | C1 | C3) | C2,
                    Quotient::Bits(q) => {
                        let q = q as u16;
                        self.status = self.status & !(C0 | C1 | C3) | ((q & 1) * C1) | ((q >> 1 & 1) * C3) | ((q >> 2) * C0);
                    }
                }
            }
            0x3A => {
                let r = m.sqrt(a);
                self.replace(r, m.flags);
            }
            0x3C => {
                let r = m.round(a);
                self.replace(r, m.flags);
            }
            _ => {
                let r = m.scale(a, b);
                self.replace(r, m.flags);
            }
        }
    }

    fn replace(&mut self, r: Float, flags: u16) -> bool {
        let ok = self.note(flags);
        if ok {
            self.put(0, r);
        }
        ok
    }

    /// FXAM: what kind of number it is.
    fn examine(&mut self) {
        let a = self.get(0);
        let kind = if !self.has(0) {
            C3 | C0
        } else {
            match a.kind() {
                Kind::Unsupported => 0,
                Kind::Quiet | Kind::Signaling => C0,
                Kind::Normal => C2,
                Kind::Infinite => C2 | C0,
                Kind::Zero => C3,
                Kind::Denormal => C3 | C2,
            }
        };
        self.status = self.status & !(C0 | C1 | C2 | C3) | kind | if a.minus() { C1 } else { 0 };
    }

    /// Everything that only knows registers. `op`: the lowest bits of the first byte, `n` the second one without its top bits. `false`: there
    /// is no such instruction.
    fn registers(&mut self, op: u8, n: u8) -> bool {
        let (g, i) = (n >> 3, n & 7);
        match (op, g) {
            (0, _) => self.between(g, i, 0, (g == 3) as u8),
            (4 | 6, 2 | 3) if !(op == 6 && g == 3) => {
                // Other codes for FCOM and FCOMP.
                self.between(g, i, 0, (g == 3 || op == 6) as u8);
            }
            (6, 3) if i == 1 => self.between(3, 1, 0, 2),
            (4 | 6, 0 | 1) => self.between(g, i, i, (op == 6) as u8),
            // Here the two ways round are named the other way round.
            (4 | 6, 4..) => self.between(g ^ 1, i, i, (op == 6) as u8),
            (1, 0) => {
                if self.has(i) {
                    let v = self.get(i);
                    self.push(v, 0);
                } else if self.stack_fault(false) {
                    self.top = (self.top + 7) & 7;
                    self.put(0, Float::INDEFINITE);
                }
            }
            (1, 1) | (5 | 7, 1) => {
                let ok = (self.has(0) && self.has(i)) || self.stack_fault(false);
                if ok {
                    let of = |f: &Self, i| if f.has(i) { f.get(i) } else { Float::INDEFINITE };
                    let (a, b) = (of(self, 0), of(self, i));
                    if self.has(0) && self.has(i) {
                        self.status &= !C1;
                    }
                    self.put(0, b);
                    self.put(i, a);
                }
            }
            (1, 2) if i == 0 => {}
            (1, 4..) if !matches!(n, 0x22 | 0x23 | 0x26 | 0x27 | 0x2F) => self.function(n),
            (5, 2 | 3) | (1, 3) | (7, 2 | 3) => {
                let ok = self.has(0) || self.stack_fault(false);
                if ok {
                    let v = if self.has(0) { self.status &= !C1; self.get(0) } else { Float::INDEFINITE };
                    self.put(i, v);
                    if (op, g) != (5, 2) {
                        self.pop();
                    }
                }
            }
            (5 | 7, 0) => {
                let at = self.place(i);
                self.used &= !(1 << at);
                self.status &= !C1;
                if op == 7 {
                    self.pop();
                }
            }
            (5, 4 | 5) => self.quiet_compare(i, g - 4),
            (2, 5) if i == 1 => self.quiet_compare(1, 2),
            _ => return false,
        }
        true
    }

    fn quiet_compare(&mut self, i: u8, pops: u8) {
        let done = match self.both(0, i) {
            Some((a, b)) => self.compare(a, b, true, 0),
            None => {
                let ok = self.stack_fault(false);
                self.set_order(None);
                ok
            }
        };
        if done {
            for _ in 0..pops {
                self.pop();
            }
        }
    }
}

/// The functions that are only nearly right.
impl Math {
    /// F2XM1.
    fn power(&mut self, a: Float) -> Float {
        if a.is_nan() {
            return self.add(a, a);
        }
        if a.is_zero() {
            return a;
        }
        if a.exponent() < -60 {
            // So near to 0 it is a line.
            let ln2 = self.constant(-1, 0xB172_17F7_D1CF_79AB, 0);
            return self.mul(a, ln2);
        }
        let x = a.to_f64_near();
        if x == 1.0 || x == -1.0 { self.near(if x > 0.0 { 1.0 } else { -0.5 }) } else { self.near(libm::expm1(x * core::f64::consts::LN_2)) }
    }

    /// FYL2X and FYL2XP1 (`more`): y * log2(x), or of x + 1.
    fn logarithm(&mut self, x: Float, y: Float, more: bool) -> Float {
        if x.is_nan() || y.is_nan() {
            return self.add(y, x);
        }
        if more {
            let l = if x.is_zero() {
                x
            } else if x.exponent() < -60 {
                let log2e = self.constant(0, 0xB8AA_3B29_5C17_F0BB, 0);
                self.mul(x, log2e)
            } else {
                let v = libm::log1p(x.to_f64_near());
                if v.is_nan() {
                    return self.invalid();
                }
                Float::from_f64_exact(v * core::f64::consts::LOG2_E)
            };
            return self.mul(y, l);
        }
        if x.is_zero() {
            if y.is_zero() {
                return self.invalid();
            }
            if !y.is_infinite() {
                self.flags |= crate::float::ZERO;
            }
            return self.mul(y, Float::from_f64_exact(f64::NEG_INFINITY));
        }
        if x.minus() {
            return self.invalid();
        }
        if x.is_infinite() {
            return self.mul(y, x);
        }
        let exp = x.exponent();
        let mant = Float { head: 0x3FFF, ..self.split(x).1 }.to_f64_near();
        // Near 1 the exponent mustn't take the exactness away.
        let (exp, mant) = if mant > core::f64::consts::SQRT_2 { (exp + 1, mant / 2.0) } else { (exp, mant) };
        let mut quiet = Math { control: 0x37F, flags: 0 };
        let part = if exp == 0 {
            let more = quiet.sub(x, Float::ONE);
            Float::from_f64_exact(libm::log1p(more.to_f64_near()) * core::f64::consts::LOG2_E)
        } else {
            Float::from_f64_exact(libm::log2(mant))
        };
        let l = quiet.add(Float::from_i64(exp as i64), part);
        if mant != 1.0 {
            self.flags |= INEXACT;
        }
        self.mul(y, l)
    }

    /// FPATAN: the angle of y over x.
    fn angle(&mut self, y: Float, x: Float) -> Float {
        if x.is_nan() || y.is_nan() {
            return self.add(y, x);
        }
        if y.is_zero() && !x.minus() {
            return y;
        }
        // Both nearer to 1, so that none falls out of what 64 bits can say.
        let (mut a, mut b) = (y, x);
        if !y.is_zero() && !x.is_zero() && !y.is_infinite() && !x.is_infinite() {
            let far = (y.exponent() - x.exponent()).clamp(-1000, 1000);
            let mut quiet = Math { control: 0x37F, flags: 0 };
            a = Float { head: y.head & 0x8000 | (0x3FFF + far) as u16, ..quiet.split(y).1 };
            b = Float { head: x.head & 0x8000 | 0x3FFF, ..quiet.split(x).1 };
            if far == -1000 && !x.minus() {
                return self.div(y, x);
            }
        }
        self.near(libm::atan2(a.to_f64_near(), b.to_f64_near()))
    }

    /// Sine and cosine. `None`: 2^63 or more.
    fn turned(&mut self, a: Float) -> Option<(Float, Float)> {
        if a.is_nan() {
            let r = self.add(a, a);
            return Some((r, r));
        }
        if a.is_infinite() {
            let r = self.invalid();
            return Some((r, r));
        }
        if a.is_zero() {
            return Some((a, Float::ONE));
        }
        let exp = a.exponent();
        if exp >= 63 {
            return None;
        }
        if exp < -32 {
            // The sine is the number itself, nearly.
            self.flags |= INEXACT;
            return Some((a, Float::ONE));
        }
        // Units of 2^-66: a quarter of the circle, as exact as the 387 knows it, is this many.
        const QUARTER: u128 = 0x6_487E_D511_0B46_11A6;
        let mant = Math { control: 0x37F, flags: 0 }.split(a).1.mant as u128;
        // mant * 2^(exp - 63) = mant * 2^(exp + 3) units.
        let (mut r, mut q) = (mant, 0u32);
        if exp + 3 >= 0 {
            q = (r / QUARTER) as u32;
            r %= QUARTER;
            for _ in 0..exp + 3 {
                (r, q) = (r << 1, q << 1);
                if r >= QUARTER {
                    (r, q) = (r - QUARTER, q + 1);
                }
            }
        } else {
            // Below an eighth: what falls off the end is less than the function's own error.
            r = 0;
        }
        let x = if exp + 3 >= 0 {
            // Nearest quarter, so that small rests stay exact.
            let mut signed = r as i128;
            if r > QUARTER / 2 {
                signed -= QUARTER as i128;
                q += 1;
            }
            signed as f64 / (1u128 << 66) as f64
        } else {
            a.absolute().to_f64_near()
        };
        let (s, c) = (libm::sin(x), libm::cos(x));
        let (s, c) = match q & 3 {
            0 => (s, c),
            1 => (c, -s),
            2 => (-s, -c),
            _ => (-c, s),
        };
        Some((self.near(if a.minus() { -s } else { s }), self.near(c)))
    }

    fn tangent(&mut self, sin: Float, cos: Float) -> Float {
        let mut full = Math { control: 0x37F, flags: 0 };
        let r = full.div(sin, cos);
        self.flags |= full.flags;
        r
    }
}

impl<B: Bus> Cpu<B> {
    /// Before every instruction that waits.
    fn may_calculate(&mut self, o: Step<B>, waits: bool) -> Done {
        if self.cr0 & (EM | TS) != 0 {
            return self.fail(7, None);
        }
        if waits {
            self.fpu_waits()?;
            self.fpu.opcode = (o.x as u16 & 7) << 8 | o.imm.get() as u16;
            self.fpu.code = (self.selector(1), self.after(o).wrapping_sub(o.len as u32));
        }
        Some(())
    }

    /// An error of the last calculation is told now.
    fn fpu_waits(&mut self) -> Done {
        if !self.fpu.pending() {
            return Some(());
        }
        if self.cr0 & NE != 0 {
            return self.fail(16, None);
        }
        // As in a PC: by an interrupt. Until that one has come and quieted it, the processor goes on.
        self.fpu_error = true;
        Some(())
    }

    fn at(&mut self, o: Step<B>) -> u32 {
        let at = self.address(o);
        self.fpu.data = (self.selector(o.seg as usize), at);
        at
    }

    fn beside(at: u32, by: u32, o: Step<B>) -> u32 {
        at.wrapping_add(by) & !0 >> (o.short & 31)
    }

    fn load_long(&mut self, o: Step<B>, at: u32) -> Option<u64> {
        let low = self.load::<2>(o.seg, at)? as u64;
        Some((self.load::<2>(o.seg, Self::beside(at, 4, o))? as u64) << 32 | low)
    }

    fn store_long(&mut self, o: Step<B>, at: u32, v: u64) -> Done {
        self.may_store(o.seg, at, 8)?;
        self.store::<2>(o.seg, at, v as u32)?;
        self.store::<2>(o.seg, Self::beside(at, 4, o), (v >> 32) as u32)
    }

    fn load_float(&mut self, o: Step<B>, at: u32) -> Option<Float> {
        let mant = self.load_long(o, at)?;
        Some(Float { mant, head: self.load::<1>(o.seg, Self::beside(at, 8, o))? as u16 })
    }

    fn store_float(&mut self, o: Step<B>, at: u32, v: Float) -> Done {
        self.may_store(o.seg, at, 10)?;
        self.store_long(o, at, v.mant)?;
        self.store::<1>(o.seg, Self::beside(at, 8, o), v.head as u32)
    }

    /// The operand of the arithmetic: float 32, whole 32, float 64, whole 16 (first byte D8, DA, DC, DE; loads: one more).
    fn operand(&mut self, kind: u8, o: Step<B>, m: &mut Math) -> Option<Float> {
        let at = self.at(o);
        Some(match kind {
            0 => m.of_f32(self.load::<2>(o.seg, at)?),
            1 => Float::from_i64(self.load::<2>(o.seg, at)? as i32 as i64),
            2 => m.of_f64(self.load_long(o, at)?),
            _ => Float::from_i64(self.load::<1>(o.seg, at)? as i16 as i64),
        })
    }

    /// FST, FIST and their like.
    fn store_top(&mut self, kind: u8, o: Step<B>, pop: bool) -> Done {
        let at = self.at(o);
        let mut m = self.fpu.math();
        let there = self.fpu.has(0);
        let v = if there {
            self.fpu.get(0)
        } else {
            m.flags = INVALID | STACK;
            Float::INDEFINITE
        };
        // Even if it isn't stored: a bad address comes first.
        let bytes = [4, 4, 8, 2, 8, 10, 10][kind as usize];
        self.may_store(o.seg, at, bytes)?;
        let old = m.flags;
        let (long, high) = match kind {
            0 => (m.to_f32(v) as u64, 0),
            1 => (m.to_int(v, 32) as u64, 0),
            2 => (m.to_f64(v), 0),
            3 => (m.to_int(v, 16) as u64, 0),
            4 => (m.to_int(v, 64) as u64, 0),
            5 => (v.mant, v.head),
            _ => m.to_bcd(v),
        };
        m.flags |= old;
        // Too big or too small for memory isn't stored either if somebody wants to know.
        let refused = m.flags & (OVERFLOW | UNDERFLOW) & !self.fpu.control != 0;
        if refused {
            m.flags &= !(INEXACT | UP);
        }
        if !self.fpu.note(m.flags) || refused {
            return Some(());
        }
        match bytes {
            2 => self.store::<1>(o.seg, at, long as u32)?,
            4 => self.store::<2>(o.seg, at, long as u32)?,
            8 => self.store_long(o, at, long)?,
            _ => self.store_float(o, at, Float { mant: long, head: high })?,
        }
        if pop {
            self.fpu.pop();
        }
        Some(())
    }

    /// Control, status and where it was: 14 or 28 bytes, in two ways each.
    fn store_environment(&mut self, o: Step<B>, at: u32) -> Done {
        let f = &self.fpu;
        let real = !self.descriptors();
        let (control, status, tags) = (f.control as u32, f.status() as u32, f.tags() as u32);
        let ((cs, ip), (ds, dp), opcode) = (f.code, f.data, f.opcode as u32 & 0x7FF);
        let (ip, dp) = if real { (ip.wrapping_add((cs as u32) << 4), dp.wrapping_add((ds as u32) << 4)) } else { (ip, dp) };
        if o.disp_is_wide() {
            let v = if real {
                [control, status, tags, ip & 0xFFFF, (ip >> 16) << 12 | opcode, dp & 0xFFFF, (dp >> 16) << 12]
            } else {
                [control, status, tags, ip, cs as u32 | opcode << 16, dp, ds as u32]
            };
            for (i, v) in v.into_iter().enumerate() {
                // Bits nobody uses are ones.
                self.store::<2>(o.seg, Self::beside(at, 4 * i as u32, o), if i < 3 || i == 6 && !real { v | 0xFFFF_0000 } else { v })?;
            }
        } else {
            let v = if real { [control, status, tags, ip, ip >> 16 << 12 | opcode, dp, dp >> 16 << 12] } else { [control, status, tags, ip, cs as u32, dp, ds as u32] };
            for (i, v) in v.into_iter().enumerate() {
                self.store::<1>(o.seg, Self::beside(at, 2 * i as u32, o), v)?;
            }
        }
        Some(())
    }

    fn load_environment(&mut self, o: Step<B>, at: u32) -> Done {
        let mut v = [0; 7];
        let wide = o.disp_is_wide();
        for (i, v) in v.iter_mut().enumerate() {
            *v = if wide { self.load::<2>(o.seg, Self::beside(at, 4 * i as u32, o))? } else { self.load::<1>(o.seg, Self::beside(at, 2 * i as u32, o))? };
        }
        let real = !self.descriptors();
        let f = &mut self.fpu;
        f.control = v[0] as u16 & 0x1F7F | 0x40;
        f.set_status(v[1] as u16);
        f.set_tags(v[2] as u16);
        if real {
            let high = |low: u32, v: u32| low & 0xFFFF | (v >> 12 & 0xFFFF) << 16;
            f.code = (0, high(v[3], v[4]));
            f.data = (0, high(v[5], v[6]));
            f.opcode = v[4] as u16 & 0x7FF;
        } else {
            f.code = (v[4] as u16, v[3]);
            f.data = (v[6] as u16, v[5]);
            f.opcode = if wide { (v[4] >> 16) as u16 & 0x7FF } else { 0 };
        }
        Some(())
    }
}

impl<B: Bus> crate::blocks::Op<B> {
    /// Operands of 32 bits, for the two instructions that care.
    fn disp_is_wide(&self) -> bool {
        self.x & 0x80 != 0
    }
}

ops! {
    /// With an operand in memory. K: the lowest bits of the first byte.
    fn fpu_memory[K: u8](c, o) {
        // FNSTENV, FNSTCW, FNSAVE, FNSTSW don't wait, and leave the note of the last calculation alone.
        let quiet = matches!((K, o.reg), (1, 4..) | (5, 4..));
        let (code, opcode) = (c.fpu.code, c.fpu.opcode);
        c.may_calculate(o, !(matches!((K, o.reg), (1, 6 | 7) | (5, 6 | 7))))?;
        if quiet {
            (c.fpu.code, c.fpu.opcode) = (code, opcode);
        }
        if K & 1 == 0 {
            let mut m = c.fpu.math();
            let v = c.operand(K >> 1, o, &mut m)?;
            c.fpu.with(o.reg, v, m.flags);
            return Some(());
        }
        match (K, o.reg) {
            (1 | 3 | 5 | 7, 0) => {
                let mut m = c.fpu.math();
                let v = c.operand(K >> 1, o, &mut m)?;
                let v = m.loaded(v);
                c.fpu.push(v, m.flags);
                Some(())
            }
            (1 | 3 | 5 | 7, 2 | 3) => c.store_top(K >> 1, o, o.reg == 3),
            (3, 5) => { let at = c.at(o); let v = c.load_float(o, at)?; c.fpu.push(v, 0); Some(()) }
            (3, 7) => c.store_top(5, o, true),
            (7, 4) => {
                let at = c.at(o);
                let low = c.load_long(o, at)?;
                let high = c.load::<1>(o.seg, Cpu::<B>::beside(at, 8, o))?;
                c.fpu.push(Math::of_bcd(low, high as u16), 0);
                Some(())
            }
            (7, 5) => { let at = c.at(o); let v = c.load_long(o, at)?; c.fpu.push(Float::from_i64(v as i64), 0); Some(()) }
            (7, 6) => c.store_top(6, o, true),
            (7, 7) => c.store_top(4, o, true),
            (1, 4) => { let at = c.address(o); c.load_environment(o, at) }
            (1, 5) => {
                let at = c.address(o);
                c.fpu.control = c.load::<1>(o.seg, at)? as u16 & 0x1F7F | 0x40;
                c.fpu.settle();
                Some(())
            }
            (1, 6) => {
                let at = c.address(o);
                c.may_store(o.seg, at, if o.disp_is_wide() { 28 } else { 14 })?;
                c.store_environment(o, at)?;
                c.fpu.control |= 0x3F;
                c.fpu.settle();
                Some(())
            }
            (1, 7) => { let (at, v) = (c.address(o), c.fpu.control); c.store::<1>(o.seg, at, v as u32) }
            (5, 4) => {
                let at = c.address(o);
                let head = if o.disp_is_wide() { 28 } else { 14 };
                let mut regs = [Float::PLUS_ZERO; 8];
                for (i, r) in regs.iter_mut().enumerate() {
                    *r = c.load_float(o, Cpu::<B>::beside(at, head + 10 * i as u32, o))?;
                }
                c.load_environment(o, at)?;
                for (i, r) in regs.into_iter().enumerate() {
                    let place = c.fpu.place(i as u8);
                    c.fpu.regs[place] = r;
                }
                Some(())
            }
            (5, 6) => {
                let at = c.address(o);
                let head = if o.disp_is_wide() { 28 } else { 14 };
                c.may_store(o.seg, at, head + 80)?;
                c.store_environment(o, at)?;
                for i in 0..8 {
                    let v = c.fpu.get(i);
                    c.store_float(o, Cpu::<B>::beside(at, head + 10 * i as u32, o), v)?;
                }
                c.fpu.init();
                Some(())
            }
            (5, 7) => { let (at, v) = (c.address(o), c.fpu.status()); c.store::<1>(o.seg, at, v as u32) }
            _ => c.undefined(),
        }
    }
    fn fpu_register[](c, o) {
        let (op, n) = (o.x & 7, o.imm.get() as u8 & 0x3F);
        // FNSTSW AX, FNCLEX, FNINIT and three of older ones that do nothing now.
        let quiet = op == 7 && n == 0x20 || op == 3 && matches!(n, 0x20..=0x24);
        c.may_calculate(o, !quiet)?;
        if !quiet {
            return if c.fpu.registers(op, n) { Some(()) } else { c.undefined() };
        }
        match (op, n) {
            (7, _) => { let v = c.fpu.status(); c.set_reg::<1>(0, v as u32) }
            (_, 0x22) => c.fpu.status &= !0x80FF,
            (_, 0x23) => c.fpu.init(),
            _ => {}
        }
        Some(())
    }
    fn wait[](c, _o) {
        if c.cr0 & (MP | TS) == MP | TS { return c.fail(7, None); }
        c.fpu_waits()
    }
}
