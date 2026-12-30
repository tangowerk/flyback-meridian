//! Numbers of 80 bits, as the coprocessor calculates with them: exact to the last bit, with all its ways to round and its exceptions. Only the
//! functions beyond roots ([`crate::fpu`]) are less exact.

/// Exceptions, as in the status word.
pub const INVALID: u16 = 1;
pub const DENORMAL: u16 = 2;
pub const ZERO: u16 = 4;
pub const OVERFLOW: u16 = 8;
pub const UNDERFLOW: u16 = 0x10;
pub const INEXACT: u16 = 0x20;
/// C1: the last bit was rounded up (away from 0).
pub const UP: u16 = 0x200;

const BIAS: i32 = 0x3FFF;
const LAST: u16 = 0x7FFF;
const TOP: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Float {
    pub mant: u64,
    /// Sign and exponent.
    pub head: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Zero,
    Normal,
    Denormal,
    Infinite,
    Quiet,
    Signaling,
    /// Nothing a processor since the 387 makes.
    Unsupported,
}

/// Of a division whose rest was wanted.
pub enum Quotient {
    /// Its lowest three bits.
    Bits(u8),
    /// This was only a part of the way: once more.
    Later,
    /// These have none.
    Nothing,
}

/// What a calculation goes by, and what happened in it.
pub struct Math {
    /// The control word.
    pub control: u16,
    pub flags: u16,
}

/// Its sign, its exponent and its bits with a 1 on top.
#[derive(Clone, Copy)]
struct Parts {
    minus: bool,
    exp: i32,
    mant: u64,
}

/// How exact a result may be: bits, the smallest and the biggest exponent.
#[derive(Clone, Copy)]
struct Room {
    bits: u32,
    min: i32,
    max: i32,
    /// Goes to a register: there too big and too small ones are kept with another exponent if somebody wants to know.
    register: bool,
}

impl Room {
    const FULL: Self = Self { bits: 64, min: 1, max: 0x7FFE, register: true };
    const F64: Self = Self { bits: 53, min: BIAS - 1022, max: BIAS + 1023, register: false };
    const F32: Self = Self { bits: 24, min: BIAS - 126, max: BIAS + 127, register: false };
}

impl Float {
    pub const PLUS_ZERO: Self = Self::new(false, 0, 0);
    pub const ONE: Self = Self::new(false, BIAS as u16, TOP);
    /// The answer to what has none.
    pub const INDEFINITE: Self = Self::new(true, LAST, 3 << 62);

    const fn new(minus: bool, exp: u16, mant: u64) -> Self {
        Self { mant, head: (minus as u16) << 15 | exp }
    }

    fn infinite(minus: bool) -> Self {
        Self::new(minus, LAST, TOP)
    }

    pub fn zero(minus: bool) -> Self {
        Self::new(minus, 0, 0)
    }

    pub fn minus(self) -> bool {
        self.head >> 15 != 0
    }

    pub fn negated(self) -> Self {
        Self { head: self.head ^ 0x8000, ..self }
    }

    pub fn absolute(self) -> Self {
        Self { head: self.head & LAST, ..self }
    }

    pub fn kind(self) -> Kind {
        match (self.head & LAST, self.mant) {
            (0, 0) => Kind::Zero,
            (0, _) => Kind::Denormal,
            (_, m) if m & TOP == 0 => Kind::Unsupported,
            (LAST, TOP) => Kind::Infinite,
            (LAST, m) if m & 1 << 62 != 0 => Kind::Quiet,
            (LAST, _) => Kind::Signaling,
            _ => Kind::Normal,
        }
    }

    pub fn is_nan(self) -> bool {
        matches!(self.kind(), Kind::Quiet | Kind::Signaling | Kind::Unsupported)
    }

    pub fn is_zero(self) -> bool {
        self.kind() == Kind::Zero
    }

    pub fn is_infinite(self) -> bool {
        self.kind() == Kind::Infinite
    }

    fn quiet(self) -> Self {
        Self { mant: self.mant | 1 << 62, ..self }
    }

    /// Only for numbers that aren't 0, infinite or none.
    fn parts(self) -> Parts {
        let up = self.mant.leading_zeros();
        Parts { minus: self.minus(), exp: ((self.head & LAST) as i32).max(1) - up as i32, mant: self.mant << up }
    }

    /// The exponent of a number that isn't 0: 1.0 has 0.
    pub fn exponent(self) -> i32 {
        self.parts().exp - BIAS
    }

    pub fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::PLUS_ZERO;
        }
        let m = v.unsigned_abs();
        let up = m.leading_zeros();
        Self::new(v < 0, (BIAS + 63 - up as i32) as u16, m << up)
    }

    /// Near enough for functions that aren't exact anyway.
    pub fn to_f64_near(self) -> f64 {
        f64::from_bits(Math { control: 0x37F, flags: 0 }.to_f64(self))
    }

    pub fn from_f64_exact(v: f64) -> Self {
        Math { control: 0x37F, flags: 0 }.of_f64(v.to_bits())
    }
}

impl Math {
    fn room(&self) -> Room {
        Room { bits: [24, 64, 53, 64][(self.control >> 8 & 3) as usize], ..Room::FULL }
    }

    fn unmasked(&self, what: u16) -> bool {
        self.control & what == 0
    }

    /// Whether a number with this beyond its last bit gets one more. `half`: rest compared with half of the last bit.
    fn rounds_up(&self, minus: bool, odd: bool, exact: bool, half: core::cmp::Ordering) -> bool {
        match self.control >> 10 & 3 {
            0 => half.is_gt() || half.is_eq() && odd,
            1 => minus && !exact,
            2 => !minus && !exact,
            _ => false,
        }
    }

    /// `mant` and what comes below it, without the lowest `drop` bits. Whether there was a carry out of the top, was something lost, was it raised.
    fn cut(&self, minus: bool, mant: u64, rest: u64, drop: u32) -> (u64, bool, bool, bool) {
        let wide = (mant as u128) << 64 | rest as u128;
        let unit = 1u128 << (64 + drop);
        let lost = wide & (unit - 1);
        let up = self.rounds_up(minus, wide & unit != 0, lost == 0, lost.cmp(&(unit >> 1)));
        let kept = ((wide - lost) >> 64) as u64;
        let (raised, carry) = if up { kept.overflowing_add(1 << drop) } else { (kept, false) };
        (raised, carry, lost != 0, up)
    }

    /// Rounds `mant.rest` (with a 1 on top) to what fits there. The exponent of the result is 0 for a denormal one.
    fn fit(&mut self, minus: bool, mut exp: i32, mant: u64, rest: u64, room: Room) -> (u16, u64) {
        let drop = 64 - room.bits;
        let (mut m, carry, lost, up) = self.cut(minus, mant, rest, drop);
        if carry {
            m = TOP;
        }
        let rounded = exp + carry as i32;
        if rounded < room.min {
            if self.unmasked(UNDERFLOW) {
                self.flags |= UNDERFLOW;
                if room.register && rounded + 0x6000 >= room.min {
                    exp = rounded + 0x6000;
                    self.lost(lost, up);
                    return (exp as u16, m);
                }
            }
            if self.unmasked(UNDERFLOW) && room.register {
                // Even with the other exponent it is too small.
                self.lost(true, false);
                return (0, 0);
            }
            // Too small: fewer bits, rounded only once.
            let down = (room.min - exp) as u32;
            let wide = (mant as u128) << 64 | rest as u128;
            let shifted = if down > 127 { 1 } else { wide >> down | (wide & ((1 << down) - 1) != 0) as u128 };
            let (m, _, lost, up) = self.cut(minus, (shifted >> 64) as u64, shifted as u64, drop);
            if lost {
                self.flags |= UNDERFLOW;
            }
            self.lost(lost, up);
            return (if m & TOP != 0 { room.min as u16 } else { 0 }, m);
        }
        exp = rounded;
        if exp > room.max {
            self.flags |= OVERFLOW;
            if self.unmasked(OVERFLOW) && room.register && exp - 0x6000 <= room.max {
                self.lost(lost, up);
                return ((exp - 0x6000) as u16, m);
            }
            let infinite = match self.control >> 10 & 3 {
                // Even with the other exponent it is too big.
                _ if self.unmasked(OVERFLOW) && room.register => true,
                0 => true,
                1 => minus,
                2 => !minus,
                _ => false,
            };
            self.lost(true, infinite);
            return if infinite { (LAST, TOP) } else { (room.max as u16, !0 << drop) };
        }
        self.lost(lost, up);
        (exp as u16, m)
    }

    fn lost(&mut self, lost: bool, up: bool) {
        if lost {
            self.flags |= INEXACT | if up { UP } else { 0 };
        }
    }

    fn finish(&mut self, minus: bool, exp: i32, mant: u64, rest: u64, room: Room) -> Float {
        let (exp, mant) = self.fit(minus, exp, mant, rest, room);
        Float::new(minus, exp, mant)
    }

    /// Any 128 bits with this exponent for the topmost.
    fn finish_wide(&mut self, minus: bool, exp: i32, wide: u128, room: Room) -> Float {
        let up = wide.leading_zeros();
        let wide = wide << up;
        self.finish(minus, exp - up as i32, (wide >> 64) as u64, wide as u64, room)
    }

    pub fn invalid(&mut self) -> Float {
        self.flags |= INVALID;
        Float::INDEFINITE
    }

    /// What comes out if one of them isn't a number; and notes denormal ones.
    fn special(&mut self, a: Float, b: Float) -> Option<Float> {
        let (ka, kb) = (a.kind(), b.kind());
        if ka == Kind::Unsupported || kb == Kind::Unsupported {
            return Some(self.invalid());
        }
        if ka == Kind::Signaling || kb == Kind::Signaling {
            self.flags |= INVALID;
        }
        let nan = |k| matches!(k, Kind::Quiet | Kind::Signaling);
        Some(match (nan(ka), nan(kb)) {
            (true, true) => match (ka, kb) {
                (Kind::Quiet, Kind::Signaling) => a,
                (Kind::Signaling, Kind::Quiet) => b,
                _ => {
                    // The one with more bits; of equal ones the positive one.
                    let first = a.quiet().mant.cmp(&b.quiet().mant).then(b.head.cmp(&a.head)).is_ge();
                    (if first { a } else { b }).quiet()
                }
            },
            (true, false) => a.quiet(),
            (false, true) => b.quiet(),
            _ => {
                self.note_denormal(a);
                self.note_denormal(b);
                return None;
            }
        })
    }

    fn note_denormal(&mut self, a: Float) {
        if a.kind() == Kind::Denormal {
            self.flags |= DENORMAL;
        }
    }

    /// A number that is only loaded.
    pub fn loaded(&mut self, a: Float) -> Float {
        if a.kind() == Kind::Signaling {
            self.flags |= INVALID;
            return a.quiet();
        }
        a
    }

    /// The same for one number.
    fn special_one(&mut self, a: Float) -> Option<Float> {
        self.special(a, Float::PLUS_ZERO)
    }

    pub fn add(&mut self, a: Float, b: Float) -> Float {
        if let Some(r) = self.special(a, b) {
            return r;
        }
        match (a.kind(), b.kind()) {
            (Kind::Infinite, Kind::Infinite) if a.minus() != b.minus() => return self.invalid(),
            (Kind::Infinite, _) => return a,
            (_, Kind::Infinite) => return b,
            (Kind::Zero, Kind::Zero) => return Float::zero(if a.minus() == b.minus() { a.minus() } else { self.control >> 10 & 3 == 1 }),
            (Kind::Zero, _) => return self.again(b),
            (_, Kind::Zero) => return self.again(a),
            _ => {}
        }
        let (a, b) = (a.parts(), b.parts());
        let (a, b) = if (a.exp, a.mant) >= (b.exp, b.mant) { (a, b) } else { (b, a) };
        let (big, small, down) = ((a.mant as u128) << 63, (b.mant as u128) << 63, (a.exp - b.exp) as u32);
        let small = if down > 126 { 1 } else { small >> down | (small & ((1 << down) - 1) != 0) as u128 };
        let sum = if a.minus == b.minus { big + small } else { big - small };
        if sum == 0 {
            return Float::zero(self.control >> 10 & 3 == 1);
        }
        self.finish_wide(a.minus, a.exp + 1, sum, self.room())
    }

    /// The number itself, as exact as results are now.
    fn again(&mut self, a: Float) -> Float {
        let p = a.parts();
        self.finish(p.minus, p.exp, p.mant, 0, self.room())
    }

    pub fn sub(&mut self, a: Float, b: Float) -> Float {
        self.add(a, if b.is_nan() { b } else { b.negated() })
    }

    pub fn mul(&mut self, a: Float, b: Float) -> Float {
        if let Some(r) = self.special(a, b) {
            return r;
        }
        let minus = a.minus() != b.minus();
        match (a.kind(), b.kind()) {
            (Kind::Infinite, Kind::Zero) | (Kind::Zero, Kind::Infinite) => return self.invalid(),
            (Kind::Infinite, _) | (_, Kind::Infinite) => return Float::infinite(minus),
            (Kind::Zero, _) | (_, Kind::Zero) => return Float::zero(minus),
            _ => {}
        }
        let (a, b) = (a.parts(), b.parts());
        self.finish_wide(minus, a.exp + b.exp - BIAS + 1, a.mant as u128 * b.mant as u128, self.room())
    }

    pub fn div(&mut self, a: Float, b: Float) -> Float {
        if let Some(r) = self.special(a, b) {
            return r;
        }
        let minus = a.minus() != b.minus();
        match (a.kind(), b.kind()) {
            (Kind::Infinite, Kind::Infinite) | (Kind::Zero, Kind::Zero) => return self.invalid(),
            (Kind::Infinite, _) => return Float::infinite(minus),
            (_, Kind::Infinite) | (Kind::Zero, _) => return Float::zero(minus),
            (_, Kind::Zero) => {
                self.flags = self.flags & !DENORMAL | ZERO;
                return Float::infinite(minus);
            }
            _ => {}
        }
        let (a, b) = (a.parts(), b.parts());
        let less = a.mant < b.mant;
        let n = (a.mant as u128) << (63 + less as u32);
        let (q, r) = ((n / b.mant as u128) as u64, n % b.mant as u128);
        self.finish(minus, a.exp - b.exp + BIAS - less as i32, q, rest(r, b.mant as u128 - r), self.room())
    }

    pub fn sqrt(&mut self, a: Float) -> Float {
        if let Some(r) = self.special_one(a) {
            return r;
        }
        match a.kind() {
            Kind::Zero => return a,
            _ if a.minus() => {
                self.flags &= !DENORMAL;
                return self.invalid();
            }
            Kind::Infinite => return a,
            _ => {}
        }
        let p = a.parts();
        let exp = p.exp - BIAS;
        let n = (p.mant as u128) << (63 + (exp & 1));
        let root = n.isqrt();
        let r = n - root * root;
        // Half a bit more squared would be root * root + root + 1/4.
        self.finish(false, (exp >> 1) + BIAS, root as u64, if r == 0 { 0 } else if r > root { TOP | 1 } else { 1 }, self.room())
    }

    /// FPREM (`nearest`: FPREM1): the rest, and what is known of the quotient.
    pub fn rem(&mut self, a: Float, b: Float, nearest: bool) -> (Float, Quotient) {
        if let Some(r) = self.special(a, b) {
            return (r, Quotient::Nothing);
        }
        match (a.kind(), b.kind()) {
            (Kind::Infinite, _) | (_, Kind::Zero) => {
                self.flags &= !DENORMAL;
                return (self.invalid(), Quotient::Nothing);
            }
            (Kind::Zero, _) => return (a, Quotient::Bits(0)),
            (_, Kind::Infinite) => {
                let p = a.parts();
                return (self.finish(p.minus, p.exp, p.mant, 0, Room::FULL), Quotient::Bits(0));
            }
            _ => {}
        }
        let (pa, pb) = (a.parts(), b.parts());
        let far = pa.exp - pb.exp;
        if far < -1 || far == -1 && !nearest {
            return (self.exact(pa.minus, pa.exp, pa.mant as u128), Quotient::Bits(0));
        }
        if far > 63 {
            // Some of the way; the program comes again.
            let n = 32 + far % 32;
            let r = ((pa.mant as u128) << n) % pb.mant as u128;
            return (if r == 0 { Float::zero(pa.minus) } else { self.exact(pa.minus, pb.exp + far - n, r) }, Quotient::Later);
        }
        let (n, d) = if far < 0 { (pa.mant as u128, (pb.mant as u128) << 1) } else { ((pa.mant as u128) << far, pb.mant as u128) };
        let exp = pb.exp - (far < 0) as i32;
        let (mut q, mut r, mut minus) = ((n / d) as u8, n % d, pa.minus);
        if nearest && (r > d - r || r == d - r && q & 1 != 0) {
            (q, r, minus) = (q.wrapping_add(1), d - r, !minus);
        }
        (if r == 0 { Float::zero(pa.minus) } else { self.exact(minus, exp, r) }, Quotient::Bits(q & 7))
    }

    /// Bits that don't begin at the top: `exp` is for the 64th from below.
    fn exact(&mut self, minus: bool, exp: i32, wide: u128) -> Float {
        self.finish_wide(minus, exp + 64, wide, Room::FULL)
    }

    /// FRNDINT.
    pub fn round(&mut self, a: Float) -> Float {
        if let Some(r) = self.special_one(a) {
            return r;
        }
        if matches!(a.kind(), Kind::Zero | Kind::Infinite) {
            return a;
        }
        let p = a.parts();
        if p.exp >= BIAS + 63 {
            return a;
        }
        let (n, lost, up) = self.whole(p);
        self.lost(lost, up);
        if n == 0 {
            return Float::zero(p.minus);
        }
        let zeros = (n as u64).leading_zeros();
        Float::new(p.minus, (BIAS + 63 - zeros as i32) as u16, (n as u64) << zeros)
    }

    /// Without its fraction: at most 2^64.
    fn whole(&self, p: Parts) -> (u128, bool, bool) {
        let down = BIAS + 63 - p.exp;
        let wide = (p.mant as u128) << 63;
        // The point is above bit 63 + down.
        let point = (63 + down).min(127) as u32;
        let (n, lost) = if down > 64 { (0, 1) } else { (wide >> point, wide & ((1 << point) - 1)) };
        let up = self.rounds_up(p.minus, n & 1 != 0, lost == 0, lost.cmp(&(1 << (point - 1))));
        (n + up as u128, lost != 0, up)
    }

    /// Whole numbers of 16, 32 or 64 bits.
    pub fn to_int(&mut self, a: Float, bits: u32) -> i64 {
        let none = i64::MIN >> (64 - bits);
        match a.kind() {
            Kind::Zero => return 0,
            Kind::Normal | Kind::Denormal if a.exponent() < 64 => {}
            _ => {
                self.flags |= INVALID;
                return none;
            }
        }
        let p = a.parts();
        let (n, lost, up) = self.whole(p);
        if n > (1u128 << (bits - 1)) - !p.minus as u128 {
            self.flags |= INVALID;
            return none;
        }
        self.lost(lost, up);
        if p.minus { (n as i64).wrapping_neg() } else { n as i64 }
    }

    pub fn of_f32(&mut self, v: u32) -> Float {
        self.of_small((v >> 31) != 0, (v >> 23 & 0xFF) as i32, (v as u64) << 40, 0xFF, 127)
    }

    pub fn of_f64(&mut self, v: u64) -> Float {
        self.of_small((v >> 63) != 0, (v >> 52 & 0x7FF) as i32, v << 11, 0x7FF, 1023)
    }

    /// `mant`: its bits below the first, which isn't written; whatever is above them.
    fn of_small(&mut self, minus: bool, exp: i32, mant: u64, last: i32, bias: i32) -> Float {
        let mant = mant & !TOP;
        if exp == last {
            if mant == 0 {
                return Float::infinite(minus);
            }
            // Whether it signals is looked at by whoever takes it.
            return Float::new(minus, LAST, mant | TOP);
        }
        if exp == 0 {
            if mant == 0 {
                return Float::zero(minus);
            }
            self.flags |= DENORMAL;
            let up = mant.leading_zeros();
            return Float::new(minus, (BIAS - bias + 1 - up as i32) as u16, mant << up);
        }
        Float::new(minus, (exp - bias + BIAS) as u16, mant | TOP)
    }

    fn packed(&mut self, a: Float, room: Room, places: u32, last: u64) -> u64 {
        let sign = (a.minus() as u64) << 63;
        let (exp, mant) = match a.kind() {
            Kind::Zero => (0, 0),
            Kind::Infinite => (last, 0),
            Kind::Unsupported => {
                self.flags |= INVALID;
                return 1 << 63 | last << places | 1 << (places - 1);
            }
            Kind::Quiet | Kind::Signaling => {
                if a.kind() == Kind::Signaling {
                    self.flags |= INVALID;
                }
                (last, a.quiet().mant)
            }
            Kind::Normal | Kind::Denormal => {
                let p = a.parts();
                let (exp, mant) = self.fit(p.minus, p.exp, p.mant, 0, room);
                (if exp == 0 { 0 } else if exp == LAST { last } else { (exp as i32 - room.min + 1) as u64 }, mant)
            }
        };
        sign | exp << places | (mant & !TOP) >> (63 - places)
    }

    pub fn to_f64(&mut self, a: Float) -> u64 {
        self.packed(a, Room::F64, 52, 0x7FF)
    }

    pub fn to_f32(&mut self, a: Float) -> u32 {
        let v = self.packed(a, Room::F32, 23, 0xFF);
        (v >> 32) as u32 & 1 << 31 | v as u32
    }

    /// `None`: there is no order. `quiet`: that isn't an error by itself.
    pub fn compare(&mut self, a: Float, b: Float, quiet: bool) -> Option<core::cmp::Ordering> {
        if a.is_nan() || b.is_nan() {
            let bad = |k| matches!(k, Kind::Signaling | Kind::Unsupported);
            if !quiet || bad(a.kind()) || bad(b.kind()) {
                self.flags |= INVALID;
            }
            return None;
        }
        self.note_denormal(a);
        self.note_denormal(b);
        let size = |f: Float| if f.is_zero() { (i32::MIN, 0) } else if f.is_infinite() { (i32::MAX, 0) } else { (f.parts().exp, f.parts().mant) };
        let order = size(a).cmp(&size(b));
        Some(match (a.minus(), b.minus()) {
            _ if a.is_zero() && b.is_zero() => core::cmp::Ordering::Equal,
            (false, false) => order,
            (true, true) => order.reverse(),
            (true, false) => core::cmp::Ordering::Less,
            (false, true) => core::cmp::Ordering::Greater,
        })
    }

    /// FSCALE: a * 2^b, b without its fraction.
    pub fn scale(&mut self, a: Float, b: Float) -> Float {
        if let Some(r) = self.special(a, b) {
            return r;
        }
        match (a.kind(), b.kind()) {
            (Kind::Infinite, Kind::Infinite) if b.minus() => return self.invalid(),
            (Kind::Zero, Kind::Infinite) if !b.minus() => return self.invalid(),
            (Kind::Zero | Kind::Infinite, _) => return a,
            (_, Kind::Infinite) => return if b.minus() { Float::zero(a.minus()) } else { Float::infinite(a.minus()) },
            _ => {}
        }
        let by = if b.is_zero() || b.exponent() < 0 {
            0
        } else {
            let n = if b.exponent() > 16 { 1 << 17 } else { (b.parts().mant >> (63 - b.exponent())) as i32 };
            if b.minus() { -n } else { n }
        };
        let p = a.parts();
        self.finish(p.minus, p.exp + by, p.mant, 0, Room::FULL)
    }

    /// FXTRACT: the exponent as a number, and the rest.
    pub fn split(&mut self, a: Float) -> (Float, Float) {
        if let Some(r) = self.special_one(a) {
            return (r, r);
        }
        match a.kind() {
            Kind::Infinite => (Float::infinite(false), a),
            Kind::Zero => {
                self.flags |= ZERO;
                (Float::infinite(true), a)
            }
            _ => (Float::from_i64(a.exponent() as i64), Float::new(a.minus(), BIAS as u16, a.parts().mant)),
        }
    }

    /// One of the numbers it knows, with the bits below its last.
    pub fn constant(&self, exp: i32, mant: u64, rest: u64) -> Float {
        let mut quiet = Self { control: self.control, flags: 0 };
        quiet.finish(false, exp + BIAS, mant, rest, Room::FULL)
    }

    /// The result of a function that is known only nearly.
    pub fn near(&mut self, v: f64) -> Float {
        self.flags |= INEXACT;
        Float::from_f64_exact(v)
    }

    /// FBLD: 18 decimal digits.
    pub fn of_bcd(low: u64, high: u16) -> Float {
        let mut n = (high as u64 >> 4 & 15) * 10 + (high as u64 & 15);
        for i in (0..16).rev() {
            n = n * 10 + (low >> (4 * i) & 15);
        }
        let f = Float::from_i64(n as i64);
        if high >> 15 != 0 { f.negated() } else { f }
    }

    /// FBSTP.
    pub fn to_bcd(&mut self, a: Float) -> (u64, u16) {
        let old = self.flags;
        let n = if a.is_zero() { 0 } else { self.to_int(a, 64) };
        if n.unsigned_abs() >= 1_000_000_000_000_000_000 {
            self.flags = old | INVALID;
            return (0xC000_0000_0000_0000, 0xFFFF);
        }
        let (mut n, mut low) = (n.unsigned_abs(), 0);
        for i in 0..16 {
            low |= (n % 10) << (4 * i);
            n /= 10;
        }
        (low, ((n % 10) | ((n / 10) << 4)) as u16 | a.head & 0x8000)
    }
}

/// What a rest of a division is, compared with half of the divisor: `other` is the divisor less the rest.
fn rest(r: u128, other: u128) -> u64 {
    if r == 0 {
        return 0;
    }
    match r.cmp(&other) {
        core::cmp::Ordering::Less => 1,
        core::cmp::Ordering::Equal => TOP,
        core::cmp::Ordering::Greater => TOP | 1,
    }
}
