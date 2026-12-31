//! Numbers with a floating point, as the registers of the 68040's FPU hold them: a sign, 15 bits of exponent, 64 bits of mantissa of
//! which the highest one is written out. Everything is calculated exactly and then rounded once.
//!
//! Other than on an x87, a normal number may have the exponent 0: it is 2^-16383 then, and only without the highest bit it is a denormal.

/// What can be wrong with a calculation, where it stands in FPSR.
pub const BSUN: u32 = 0x8000;
pub const SNAN: u32 = 0x4000;
pub const OPERR: u32 = 0x2000;
pub const OVFL: u32 = 0x1000;
pub const UNFL: u32 = 0x800;
pub const DZ: u32 = 0x400;
pub const INEX2: u32 = 0x200;
pub const INEX1: u32 = 0x100;

/// The condition codes there.
pub const N: u32 = 0x800_0000;
pub const Z: u32 = 0x400_0000;
pub const I: u32 = 0x200_0000;
pub const NAN: u32 = 0x100_0000;

const BIAS: i32 = 0x3FFF;
const TOP: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Float {
    pub sign: bool,
    pub exp: u16,
    pub man: u64,
}

/// Rounded to the next, towards zero, down, up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Near,
    Zero,
    Down,
    Up,
}

/// How exact a result may be, and how large and small.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    Extended,
    Double,
    Single,
    /// Of FSGLMUL and FSGLDIV: as few digits as in a single, but any exponent.
    Digits,
}

impl Precision {
    const fn digits(self) -> u32 {
        match self {
            Precision::Extended => 64,
            Precision::Double => 53,
            _ => 24,
        }
    }

    const fn range(self) -> (i32, i32) {
        match self {
            Precision::Double => (0x3C01, 0x43FE),
            Precision::Single => (0x3F81, 0x407E),
            _ => (0, 0x7FFE),
        }
    }
}

/// A result before it was rounded: `man` has its highest bit set, and in the lowest one is also whatever came after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exact {
    pub sign: bool,
    pub exp: i32,
    pub man: u128,
}

/// The usual case, in less than half of the time: numbers that are neither empty nor special, rounded to the next, with a result that has room. `None`: all
/// others, and it is no mistake to ask for one of them. The result is the same as without this, and true if some of its digits were lost.
pub mod quick {
    use super::{BIAS, Float, N, Precision, TOP};

    #[inline(always)]
    fn is_usual(f: Float) -> bool {
        f.man >= TOP && f.exp != 0x7FFF
    }

    /// `rest` is what comes behind `man`, whose highest bit is set; in its lowest bit is also whatever came after that.
    #[inline(always)]
    fn round(sign: bool, exp: i32, man: u64, rest: u64, precision: Precision) -> Option<(Float, bool)> {
        let (drop, (least, most)) = (64 - precision.digits(), precision.range());
        let (kept, rest, unit) = if drop == 0 { (man, rest, 1) } else { (man >> drop << drop, man << (64 - drop) | (rest != 0) as u64, 1 << drop) };
        let up = rest > TOP || rest == TOP && kept & unit != 0;
        let (new, over) = kept.overflowing_add(if up { unit } else { 0 });
        // Before it is rounded it has to have room, too.
        let after = exp + over as i32;
        (exp >= least && after <= most).then_some((Float { sign, exp: after as u16, man: if over { TOP } else { new } }, rest != 0))
    }

    #[inline(always)]
    pub fn one(f: Float, precision: Precision) -> Option<(Float, bool)> {
        if is_usual(f) { round(f.sign, f.exp as i32, f.man, 0, precision) } else { None }
    }

    #[inline(always)]
    pub fn sum(d: Float, s: Float, precision: Precision) -> Option<(Float, bool)> {
        if !is_usual(d) || !is_usual(s) {
            return None;
        }
        let (large, small) = if (d.exp, d.man) >= (s.exp, s.man) { (d, s) } else { (s, d) };
        let (high, low) = match (large.exp - small.exp) as u32 {
            0 => (small.man, 0),
            by @ 1..64 => (small.man >> by, small.man << (64 - by)),
            64 => (0, small.man),
            by @ 65..128 => (0, small.man >> (by - 64) | (small.man << (128 - by) != 0) as u64),
            _ => (0, 1),
        };
        let exp = large.exp as i32;
        if d.sign == s.sign {
            let (man, over) = large.man.overflowing_add(high);
            return if over { round(d.sign, exp + 1, man >> 1 | TOP, low >> 1 | low & 1 | man << 63, precision) } else { round(d.sign, exp, man, low, precision) };
        }
        let (low, less) = 0u64.overflowing_sub(low);
        let man = large.man - high - less as u64;
        if man >= TOP {
            return round(large.sign, exp, man, low, precision);
        }
        if man == 0 {
            return None;
        }
        let up = man.leading_zeros();
        round(large.sign, exp - up as i32, man << up | low >> (64 - up), low << up, precision)
    }

    #[inline(always)]
    pub fn product(d: Float, s: Float, precision: Precision) -> Option<(Float, bool)> {
        if !is_usual(d) || !is_usual(s) {
            return None;
        }
        let all = d.man as u128 * s.man as u128;
        let (high, low, exp) = ((all >> 64) as u64, all as u64, d.exp as i32 + s.exp as i32 - BIAS);
        let sign = d.sign != s.sign;
        if high >= TOP { round(sign, exp + 1, high, low, precision) } else { round(sign, exp, high << 1 | low >> 63, low << 1, precision) }
    }

    /// The condition codes for two numbers that aren't the same.
    #[inline(always)]
    pub fn order(d: Float, s: Float) -> Option<u32> {
        if !is_usual(d) || !is_usual(s) || d == s {
            return None;
        }
        let less = if d.sign != s.sign { d.sign } else { ((d.exp, d.man) < (s.exp, s.man)) != d.sign };
        Some(if less { N } else { 0 })
    }
}

/// What a calculation gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to be rounded, and what was wrong.
    Done(Float, u32),
    Exact(Exact),
}

use Outcome::{Done, Exact as Unrounded};

/// To the right, with everything that falls out in the lowest bit.
fn down(man: u128, by: u32) -> u128 {
    if by == 0 {
        man
    } else if by > 127 {
        (man != 0) as u128
    } else {
        man >> by | (man << (128 - by) != 0) as u128
    }
}

impl Exact {
    /// `man` isn't 0.
    fn new(sign: bool, exp: i32, man: u128) -> Self {
        let up = man.leading_zeros();
        Self { sign, exp: exp - up as i32, man: man << up }
    }

    /// Only the digits; the exponent may be any afterwards. Whether something was lost.
    fn cut(self, digits: u32, mode: Mode) -> (Self, bool) {
        let drop = 128 - digits;
        let (rest, half) = (self.man << digits, 1u128 << 127);
        let kept = self.man >> drop;
        let up = match mode {
            Mode::Near => rest > half || rest == half && kept & 1 != 0,
            Mode::Zero => false,
            Mode::Down => rest != 0 && self.sign,
            Mode::Up => rest != 0 && !self.sign,
        };
        let new = kept + up as u128;
        // One digit more than there is room for: it was all ones.
        let over = new >> digits != 0;
        (Self { exp: self.exp + over as i32, man: if over { 1 << 127 } else { new << drop }, ..self }, rest != 0)
    }

    /// The number as it goes into a register, and what was wrong. A result that is too large or too small is what the software that
    /// comes with a 68040 would make of it.
    pub fn round(self, precision: Precision, mode: Mode) -> (Float, u32) {
        let (least, most) = precision.range();
        if self.exp < least {
            // Smaller than there are normal ones: fewer digits are left.
            let small = down(self.man, (least - self.exp).min(200) as u32);
            let drop = 128 - precision.digits();
            let (rest, half, kept) = (small << precision.digits(), 1u128 << 127, small >> drop);
            let up = match mode {
                Mode::Near => rest > half || rest == half && kept & 1 != 0,
                Mode::Zero => false,
                Mode::Down => rest != 0 && self.sign,
                Mode::Up => rest != 0 && !self.sign,
            };
            let man = (((kept + up as u128) << drop) >> 64) as u64;
            let bits = UNFL | if rest != 0 { INEX2 } else { 0 };
            // In a register it has an exponent that suits it, if there is one.
            let up = if man == 0 { least as u32 } else { man.leading_zeros().min(least as u32) };
            return (Float { sign: self.sign, exp: if man == 0 { 0 } else { (least as u32 - up) as u16 }, man: man << (up & 63) }, bits);
        }
        let (cut, lost) = self.cut(precision.digits(), mode);
        let bits = if lost { INEX2 } else { 0 };
        if cut.exp <= most {
            return (Float { sign: self.sign, exp: cut.exp as u16, man: (cut.man >> 64) as u64 }, bits);
        }
        let away = match mode {
            Mode::Near => true,
            Mode::Zero => false,
            Mode::Down => self.sign,
            Mode::Up => !self.sign,
        };
        let largest = Float { sign: self.sign, exp: most as u16, man: !0 << (64 - precision.digits()) };
        (if away { Float::infinity(self.sign) } else { largest }, bits | OVFL)
    }

    /// With 15 bits of exponent, whatever it was, and 64 digits.
    pub fn cropped(self) -> Float {
        Float { sign: self.sign, exp: self.exp as u16 & 0x7FFF, man: (self.man >> 64) as u64 }
    }

    /// The same as the hardware leaves it in its state frame: with the digits of the precision, but any exponent. And whether some were lost.
    pub fn cut_to(self, precision: Precision, mode: Mode) -> (Self, bool) {
        self.cut(precision.digits(), mode)
    }
}

impl Float {
    /// What a register holds before anything was put into it, and what comes of a calculation that has no result.
    pub const NOTHING: Self = Self { sign: false, exp: 0x7FFF, man: !0 };
    pub const ZERO: Self = Self { sign: false, exp: 0, man: 0 };

    pub const fn infinity(sign: bool) -> Self {
        Self { sign, exp: 0x7FFF, man: 0 }
    }

    pub const fn zero(sign: bool) -> Self {
        Self { sign, exp: 0, man: 0 }
    }

    /// From three long words, as it is in memory. The second half of the first one is empty.
    pub const fn from_words(words: [u32; 3]) -> Self {
        Self { sign: words[0] >> 31 != 0, exp: (words[0] >> 16) as u16 & 0x7FFF, man: (words[1] as u64) << 32 | words[2] as u64 }
    }

    pub const fn to_words(self) -> [u32; 3] {
        [(self.sign as u32) << 31 | (self.exp as u32) << 16, (self.man >> 32) as u32, self.man as u32]
    }

    pub const fn is_nan(self) -> bool {
        self.exp == 0x7FFF && self.man << 1 != 0
    }

    /// One that reports itself.
    pub const fn is_signalling(self) -> bool {
        self.is_nan() && self.man >> 62 & 1 == 0
    }

    pub const fn is_infinite(self) -> bool {
        self.exp == 0x7FFF && self.man << 1 == 0
    }

    pub const fn is_zero(self) -> bool {
        self.exp != 0x7FFF && self.man == 0
    }

    /// Without the highest bit, though it isn't 0 in the usual way: the hardware leaves such numbers to software.
    pub const fn is_unusual(self) -> bool {
        self.exp != 0x7FFF && self.man >> 63 == 0 && (self.exp != 0 || self.man != 0)
    }

    pub const fn quiet(self) -> Self {
        Self { man: self.man | 1 << 62, ..self }
    }

    pub const fn condition(self) -> u32 {
        let kind = if self.is_nan() {
            NAN
        } else if self.is_infinite() {
            I
        } else if self.is_zero() {
            Z
        } else {
            0
        };
        kind | if self.sign { N } else { 0 }
    }

    /// The exact value of a finite number that isn't 0.
    fn exact(self) -> Exact {
        Exact::new(self.sign, self.exp as i32, (self.man as u128) << 64)
    }

    pub fn from_int(v: i32) -> Self {
        if v == 0 {
            return Self::ZERO;
        }
        let man = v.unsigned_abs();
        let up = man.leading_zeros();
        Self { sign: v < 0, exp: (BIAS + 31 - up as i32) as u16, man: (man as u64) << (32 + up) }
    }

    /// Also denormals: with more exponent they are numbers as any others.
    pub fn from_single(bits: u32) -> Self {
        Self::unpack(bits >> 31 != 0, bits >> 23 & 0xFF, (bits as u64) << 40 & !TOP, 0xFF, 0x7F)
    }

    pub fn from_double(bits: u64) -> Self {
        Self::unpack(bits >> 63 != 0, (bits >> 52) as u32 & 0x7FF, bits << 11 & !TOP, 0x7FF, 0x3FF)
    }

    fn unpack(sign: bool, exp: u32, man: u64, most: u32, bias: i32) -> Self {
        if exp == most {
            // Nobody asks for the highest bit then, but one that is stored whole shows it.
            Self { sign, exp: 0x7FFF, man: if man == 0 { 0 } else { man | TOP } }
        } else if exp != 0 {
            Self { sign, exp: (exp as i32 - bias + BIAS) as u16, man: man | TOP }
        } else if man == 0 {
            Self::zero(sign)
        } else {
            let up = man.leading_zeros();
            Self { sign, exp: (1 - bias + BIAS - up as i32) as u16, man: man << up }
        }
    }

    /// A single or a double, from a number that was rounded for it.
    fn pack(self, digits: u32, most: u32) -> u64 {
        let (bits, bias) = (digits - 1, (most / 2) as i32);
        let man = self.man << 1 >> (64 - bits);
        let sign = (self.sign as u64) << (if digits == 24 { 31 } else { 63 });
        if self.exp == 0x7FFF {
            return sign | (most as u64) << bits | man;
        }
        let exp = self.exp as i32 - BIAS + bias;
        if self.man == 0 {
            sign
        } else if exp > 0 {
            sign | (exp as u64) << bits | man
        } else {
            sign | self.man >> (64 - digits as i32 + 1 - exp).min(63)
        }
    }

    pub fn to_single(self) -> u32 {
        self.pack(24, 0xFF) as u32
    }

    pub fn to_double(self) -> u64 {
        self.pack(53, 0x7FF)
    }

    /// To an integer of so many bits: OPERR if there is none for it, and then the nearest one.
    pub fn to_int(self, bits: u32, mode: Mode) -> (i32, u32) {
        let least = i32::MIN >> (32 - bits);
        if self.is_nan() {
            return (((self.quiet().man >> 32) as i32) >> (32 - bits), if self.is_signalling() { SNAN } else { OPERR });
        }
        let edge = if self.sign { least } else { !least };
        if self.is_infinite() {
            return (edge, OPERR);
        }
        if self.is_zero() {
            return (0, 0);
        }
        let e = self.exact();
        if e.exp > BIAS + 40 {
            return (edge, OPERR);
        }
        // 64 bits behind the point.
        let fixed = down(e.man, (63 + BIAS - e.exp).min(200) as u32);
        let (whole, rest, half) = ((fixed >> 64) as i64, fixed as u64, TOP);
        let up = match mode {
            Mode::Near => rest > half || rest == half && whole & 1 != 0,
            Mode::Zero => false,
            Mode::Down => rest != 0 && self.sign,
            Mode::Up => rest != 0 && !self.sign,
        };
        let v = (whole + up as i64) * if self.sign { -1 } else { 1 };
        if v < least as i64 || v > !least as i64 { (edge, OPERR) } else { (v as i32, if rest != 0 { INEX2 } else { 0 }) }
    }

    /// FMOVE, FABS and FNEG: only rounded.
    pub fn as_it_is(self) -> Outcome {
        if self.exp == 0x7FFF || self.man == 0 { Done(if self.is_zero() { Self::zero(self.sign) } else { self }, 0) } else { Unrounded(self.exact()) }
    }

    /// With at least one that is no number: which one goes on.
    fn neither(d: Self, s: Self) -> Option<Outcome> {
        let bits = if d.is_signalling() || s.is_signalling() { SNAN } else { 0 };
        if d.is_nan() {
            Some(Done(d.quiet(), bits))
        } else if s.is_nan() {
            Some(Done(s.quiet(), bits))
        } else {
            None
        }
    }

    /// The same for a calculation with one number.
    pub fn alone(self) -> Option<Outcome> {
        self.is_nan().then(|| Done(self.quiet(), if self.is_signalling() { SNAN } else { 0 }))
    }

    pub fn add(d: Self, s: Self, mode: Mode) -> Outcome {
        if let Some(n) = Self::neither(d, s) {
            return n;
        }
        match (d.is_infinite(), s.is_infinite()) {
            (true, true) if d.sign != s.sign => return Done(Self::NOTHING, OPERR),
            (true, _) => return Done(Self::infinity(d.sign), 0),
            (_, true) => return Done(Self::infinity(s.sign), 0),
            _ => {}
        }
        let empty = Self::zero(if d.sign == s.sign && d.is_zero() && s.is_zero() { d.sign } else { mode == Mode::Down });
        match (d.is_zero(), s.is_zero()) {
            (true, true) => return Done(empty, 0),
            (true, _) => return s.as_it_is(),
            (_, true) => return d.as_it_is(),
            _ => {}
        }
        let (d, s) = (d.exact(), s.exact());
        let (large, small) = if (d.exp, d.man) >= (s.exp, s.man) { (d, s) } else { (s, d) };
        // Room for a carry at the top.
        let (a, b) = (large.man >> 1, down(small.man >> 1, (large.exp - small.exp) as u32));
        let sum = if d.sign == s.sign { a + b } else { a - b };
        if sum == 0 { Done(empty, 0) } else { Unrounded(Exact::new(large.sign, large.exp + 1, sum)) }
    }

    pub fn sub(d: Self, s: Self, mode: Mode) -> Outcome {
        if s.is_nan() { Self::add(d, s, mode) } else { Self::add(d, Self { sign: !s.sign, ..s }, mode) }
    }

    pub fn product(d: Self, s: Self) -> Outcome {
        if let Some(n) = Self::neither(d, s) {
            return n;
        }
        let sign = d.sign != s.sign;
        if d.is_infinite() || s.is_infinite() {
            return if d.is_zero() || s.is_zero() { Done(Self::NOTHING, OPERR) } else { Done(Self::infinity(sign), 0) };
        }
        if d.is_zero() || s.is_zero() {
            return Done(Self::zero(sign), 0);
        }
        let (d, s) = (d.exact(), s.exact());
        Unrounded(Exact::new(sign, d.exp + s.exp - BIAS + 1, (d.man >> 64) * (s.man >> 64)))
    }

    /// FSGLMUL and FSGLDIV: of both numbers only the digits of a single count.
    pub fn short(self) -> Self {
        if self.exp == 0x7FFF { self } else { Self { man: self.man & !0 << 40, ..self } }
    }

    pub fn quotient(d: Self, s: Self) -> Outcome {
        if let Some(n) = Self::neither(d, s) {
            return n;
        }
        let sign = d.sign != s.sign;
        match (d.is_infinite(), s.is_infinite()) {
            (true, true) => return Done(Self::NOTHING, OPERR),
            (true, _) => return Done(Self::infinity(sign), 0),
            (_, true) => return Done(Self::zero(sign), 0),
            _ => {}
        }
        match (d.is_zero(), s.is_zero()) {
            (true, true) => return Done(Self::NOTHING, OPERR),
            (true, _) => return Done(Self::zero(sign), 0),
            (_, true) => return Done(Self::infinity(sign), DZ),
            _ => {}
        }
        let (d, s) = (d.exact(), s.exact());
        // 128 digits, in two halves.
        let (a, b) = (d.man >> 1, s.man >> 64);
        let (high, rest) = (a / b, a % b);
        let (low, rest) = ((rest << 64) / b, (rest << 64) % b);
        Unrounded(Exact::new(sign, d.exp - s.exp + BIAS, high << 64 | low | (rest != 0) as u128))
    }

    pub fn sqrt(self) -> Outcome {
        if let Some(n) = self.alone() {
            return n;
        }
        if self.is_zero() {
            return Done(Self::zero(self.sign), 0);
        }
        if self.sign {
            return Done(Self::NOTHING, OPERR);
        }
        if self.is_infinite() {
            return Done(self, 0);
        }
        let e = self.exact();
        let power = e.exp - BIAS;
        let square = e.man >> (power & 1 == 0) as u32;
        let root = square.isqrt();
        let rest = square - root * root;
        // The 65th digit, and whether there are more.
        Unrounded(Exact { sign: false, exp: (power >> 1) + BIAS, man: root << 64 | ((rest > root) as u128) << 63 | (rest != 0) as u128 })
    }

    /// FCMP: the condition codes, and SNAN.
    pub fn compare(d: Self, s: Self) -> (u32, u32) {
        if let Some(Done(nan, bits)) = Self::neither(d, s) {
            return (nan.condition(), bits);
        }
        let size = |f: Self| {
            if f.is_infinite() {
                (i32::MAX, 0)
            } else if f.is_zero() {
                (i32::MIN, 0)
            } else {
                let e = f.exact();
                (e.exp, e.man)
            }
        };
        let (a, b) = (size(d), size(s));
        let both_empty = d.is_zero() && s.is_zero();
        if both_empty || d.sign == s.sign && a == b {
            return (Z | if d.sign { N } else { 0 }, 0);
        }
        let less = match (d.sign, s.sign) {
            (true, false) => true,
            (false, true) => false,
            (false, _) => a < b,
            _ => a > b,
        };
        (if less { N } else { 0 }, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn double(v: f64) -> Float {
        Float::from_double(v.to_bits())
    }

    fn rounded(o: Outcome, p: Precision) -> f64 {
        match o {
            Done(f, _) => f64::from_bits(f.to_double()),
            Unrounded(e) => f64::from_bits(e.round(p, Mode::Near).0.to_double()),
        }
    }

    /// With the numbers of the PC as a reference: rounded to 53 digits both are the same, also where numbers become very small.
    #[test]
    fn doubles_as_the_pc_has_them() {
        let mut seed = 1u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..200_000 {
            let (mut a, mut b) = (next(), next());
            if i % 3 == 0 {
                // Near each other, so that much cancels out.
                b = a ^ (b & 0x8000_0000_0000_0000 | b >> (12 + i % 50));
            }
            if i % 7 == 0 {
                a &= !(!0 >> 12 >> (i % 50));
            }
            let (x, y) = (f64::from_bits(a), f64::from_bits(b));
            if x.is_nan() || y.is_nan() {
                continue;
            }
            let (p, q) = (double(x), double(y));
            let same = |ours: f64, theirs: f64, what: &str| assert!(ours.to_bits() == theirs.to_bits() || ours.is_nan() && theirs.is_nan(), "{x:e} {what} {y:e}: {ours:e}, not {theirs:e}");
            same(rounded(p.as_it_is(), Precision::Double), x, "is");
            same(rounded(Float::add(p, q, Mode::Near), Precision::Double), x + y, "+");
            same(rounded(Float::sub(p, q, Mode::Near), Precision::Double), x - y, "-");
            same(rounded(Float::product(p, q), Precision::Double), x * y, "*");
            same(rounded(Float::quotient(p, q), Precision::Double), x / y, "/");
            let (cc, _) = Float::compare(p, q);
            // Of two that are the same the sign is told as well.
            assert_eq!((cc & N != 0, cc & Z != 0), (x < y || x == y && x.is_sign_negative(), x == y), "{x:e} {y:e}");
            let single = x as f32;
            if let Unrounded(e) = p.as_it_is() {
                assert_eq!(e.round(Precision::Single, Mode::Near).0.to_single(), single.to_bits(), "{x:e}");
            }
            assert_eq!(p.to_int(32, Mode::Zero).0, x as i32);
            assert_eq!(p.to_int(16, Mode::Zero).0, x as i16 as i32);
        }
    }

    /// The usual case is the same as the general one, wherever it has an answer; and it has one nearly always.
    #[test]
    fn quick_ones() {
        let mut seed = 5u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut done = [0; 4];
        for round in 0..400_000 {
            // Few bits, long rows of ones, or anything; exponents that are near each other or at the ends.
            let mut one = |near: u16| {
                let (a, b, c) = (random(), random(), random());
                let man = match a % 5 {
                    0 => b,
                    1 => !0 << (b % 64),
                    2 => 1 << (b % 64) | 1 << (c % 64),
                    3 => !(1 << (b % 64)),
                    _ => b & !0 << (c % 64) | (a >> 8 & 1),
                };
                let exp = match a >> 16 & 15 {
                    0 => [0, 1, 0x7FFE, 0x7FFF, 0x3C00, 0x3C01, 0x43FE, 0x43FF, 0x3F80, 0x3F81, 0x407E, 0x407F][(a >> 20) as usize % 12],
                    1..=9 => near + (a >> 20) as u16 % 4,
                    _ => near + (a >> 20) as u16 % 140,
                };
                Float { sign: a >> 40 & 1 != 0, exp, man: if a >> 41 & 31 == 0 { man } else { man | TOP } }
            };
            let (d, s) = (one(0x3FF0), one(0x3FF0));
            for precision in [Precision::Extended, Precision::Double, Precision::Single] {
                let slow = |o: Outcome| match o {
                    Done(f, bits) => (f, bits),
                    Unrounded(e) => e.round(precision, Mode::Near),
                };
                let all = [
                    (quick::one(s, precision), slow(s.alone().unwrap_or_else(|| s.as_it_is()))),
                    (quick::sum(d, s, precision), slow(Float::add(d, s, Mode::Near))),
                    (quick::product(d, s, precision), slow(Float::product(d, s))),
                ];
                for (i, (quick, (f, bits))) in all.into_iter().enumerate() {
                    if let Some((value, lost)) = quick {
                        assert_eq!((value, if lost { INEX2 } else { 0 }), (f, bits), "{round}: {i} of {d:?} {s:?} {precision:?}");
                        assert!(value.condition() & !N == 0);
                        done[i] += 1;
                    }
                }
            }
            if let Some(codes) = quick::order(d, s) {
                assert_eq!((codes, 0), Float::compare(d, s), "{d:?} {s:?}");
                done[3] += 1;
            }
        }
        assert!(done[..3].iter().all(|n| *n > 900_000) && done[3] > 300_000, "{done:?}");
    }

    #[test]
    fn roots() {
        for v in [2.0f64, 3.0, 4.0, 0.5, 1e300, 1.7e-308, 5e-324, 1e10 / 3.0] {
            assert_eq!(rounded(double(v).sqrt(), Precision::Double), v.sqrt_by_steps());
        }
        // To all 64 digits.
        let Unrounded(two) = Float::from_int(2).sqrt() else { panic!() };
        assert_eq!(two.round(Precision::Extended, Mode::Near).0, Float { sign: false, exp: 0x3FFF, man: 0xB504_F333_F9DE_6484 });
    }

    trait Steps {
        fn sqrt_by_steps(self) -> Self;
    }

    impl Steps for f64 {
        fn sqrt_by_steps(self) -> f64 {
            extern crate std;
            self.sqrt()
        }
    }

    #[test]
    fn whole_numbers_of_all_modes() {
        let v = double(-2.5);
        assert_eq!([Mode::Near, Mode::Zero, Mode::Down, Mode::Up].map(|m| v.to_int(8, m)), [(-2, INEX2), (-2, INEX2), (-3, INEX2), (-2, INEX2)]);
        assert_eq!(double(128.0).to_int(8, Mode::Near), (127, OPERR));
        assert_eq!(double(-128.0).to_int(8, Mode::Near), (-128, 0));
        for v in [0, 1, -1, i32::MIN, i32::MAX, 12345] {
            assert_eq!(Float::from_int(v).to_int(32, Mode::Near), (v, 0));
        }
    }
}
