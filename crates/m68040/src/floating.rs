//! The instructions of the FPU.

use crate::blocks::{Ea, Op};
use crate::exceptions::{FORMAT, Fault, LINE_F, TRAPCC};
use crate::float::{self, Exact, Float, Outcome, Precision, quick};
use crate::fpu::{DENORMAL, Frame, Fpu, ODD, SHORT_DENORMAL, tag, vector};
use crate::ops::*;
use crate::{Bus, Cpu, Done};

/// What a 68040 calculates itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Work {
    Move,
    Sqrt,
    Abs,
    Neg,
    Div,
    Add,
    Mul,
    ShortDiv,
    ShortMul,
    Sub,
    Cmp,
    Tst,
    /// A 68881 can do it, or its software.
    Missing,
    MissingOfTwo,
    /// There is no such number.
    Nothing,
}

fn work(ext: u16) -> (Work, Option<Precision>) {
    use Work::*;
    let code = ext & 0x7F;
    // With the precision in the instruction itself.
    let own = (code & 0x40 != 0).then_some(if code & 4 != 0 { Precision::Double } else { Precision::Single });
    let work = match code {
        0x00 | 0x40 | 0x44 => Move,
        0x04 | 0x41 | 0x45 => Sqrt,
        0x18 | 0x58 | 0x5C => Abs,
        0x1A | 0x5A | 0x5E => Neg,
        0x20 | 0x60 | 0x64 => Div,
        0x22 | 0x62 | 0x66 => Add,
        0x23 | 0x63 | 0x67 => Mul,
        0x24 => ShortDiv,
        0x27 => ShortMul,
        0x28 | 0x68 | 0x6C => Sub,
        0x38 => Cmp,
        0x3A => Tst,
        0x01..=0x03 | 0x06 | 0x08..=0x0A | 0x0C..=0x12 | 0x14..=0x16 | 0x19 | 0x1C..=0x1F | 0x30..=0x37 => Missing,
        0x21 | 0x25 | 0x26 => MissingOfTwo,
        _ => Nothing,
    };
    (work, own)
}

pub(crate) fn is_known(ext: u16) -> bool {
    work(ext).0 != Work::Nothing
}

/// Formats in memory.
const LONG: u16 = 0;
const SINGLE: u16 = 1;
const EXTENDED: u16 = 2;
const PACKED: u16 = 3;
const WORD: u16 = 4;
const DOUBLE: u16 = 5;
const BYTE: u16 = 6;

/// A number from outside: as it goes into a calculation, as it stands in a frame, and what kind it is.
struct Source {
    value: Float,
    seen: Float,
    tag: u8,
    /// Three long words with digits.
    packed: Option<[u32; 3]>,
}

impl Source {
    /// The frame for an exception that the first stage finds. `d`: the other number, if there is one.
    fn frame(&self, ext: u16, pc: u32, d: Option<Float>) -> Frame {
        let mut f = Frame { source: self.seen, tags: [self.tag, d.map_or(0, tag)], destination: d.unwrap_or(Float::ZERO), e1: true, ..Frame::new(ext, pc) };
        if let Some(w) = self.packed {
            f.source = Float { sign: false, exp: 0, man: (w[1] as u64) << 32 | w[2] as u64 };
            f.destination = Float { sign: false, exp: 0, man: w[0] as u64 };
            f.tags[0] = 0;
        }
        f
    }

    /// No decimal number, and nothing that the hardware leaves to software.
    #[inline(always)]
    fn is_plain(&self) -> bool {
        self.packed.is_none() && self.tag < DENORMAL
    }

    #[inline(always)]
    fn new(value: Float) -> Self {
        Self { value, seen: value, tag: tag(value), packed: None }
    }

    /// What the hardware can't take keeps its digits, and has no exponent.
    fn short(value: Float, is_denormal: bool, digits: u64) -> Self {
        if is_denormal { Self { value, seen: Float { sign: value.sign, exp: 0, man: digits }, tag: SHORT_DENORMAL, packed: None } } else { Self::new(value) }
    }

    fn from_words(format: u16, w: [u32; 3]) -> Self {
        match format {
            LONG => Self::new(Float::from_int(w[0] as i32)),
            WORD => Self::new(Float::from_int(w[0] as i16 as i32)),
            BYTE => Self::new(Float::from_int(w[0] as i8 as i32)),
            SINGLE => Self::short(Float::from_single(w[0]), w[0] & 0x7F80_0000 == 0 && w[0] << 1 != 0, (w[0] as u64) << 41 >> 1),
            DOUBLE => {
                let bits = (w[0] as u64) << 32 | w[1] as u64;
                Self::short(Float::from_double(bits), bits >> 52 & 0x7FF == 0 && bits << 1 != 0, bits << 12 >> 1)
            }
            EXTENDED => Self::new(Float::from_words(w)),
            _ => Self { packed: Some(w), ..Self::new(Float::ZERO) },
        }
    }
}

impl<B: Bus> Cpu<B> {
    /// Before anything of the FPU: an exception that waited is taken now, by an instruction that has nothing to do with it.
    #[inline(always)]
    fn ready(&mut self, o: &Op<B>) -> Done {
        if self.fpu.waits != 0 { self.refuse(o, self.fpu.waits) } else { Some(()) }
    }

    /// The long words of an operand.
    fn many(&mut self, e: &Ea, rest: &Ea, count: u32) -> Option<[u32; 3]> {
        if e.kind == IMM {
            return Some([e.disp, e.outer, rest.disp]);
        }
        let at = self.place_of(e)?;
        let mut words = [0; 3];
        for i in 0..count.min(3) {
            words[i as usize] = self.load::<2>(at.wrapping_add(4 * i))?;
        }
        Some(words)
    }

    /// Of FMOVEM: which registers, maybe in a data register.
    fn list(&self, ext: u16) -> u32 {
        if ext & 0x800 != 0 { self.d((ext >> 4) as usize) & 0xFF } else { ext as u32 & 0xFF }
    }

    /// A calculation with a number from `address`, or from a register.
    fn calculate(&mut self, o: &Op<B>, s: Source, address: u32) -> Done {
        let (work, own) = work(o.ext);
        let n = (o.ext >> 7 & 7) as usize;
        let here = self.here(o);
        if self.fpu.is_usual() && s.is_plain() {
            let (d, v, precision) = (self.fpu.r[n], s.value, own.unwrap_or(self.fpu.precision()));
            let done = match work {
                Work::Move => quick::one(v, precision),
                Work::Abs => quick::one(Float { sign: false, ..v }, precision),
                Work::Neg => quick::one(Float { sign: !v.sign, ..v }, precision),
                Work::Add => quick::sum(d, v, precision),
                Work::Sub => quick::sum(d, Float { sign: !v.sign, ..v }, precision),
                Work::Mul => quick::product(d, v, precision),
                Work::Cmp => {
                    if let Some(codes) = quick::order(d, v) {
                        (self.fpu.fpiar, self.fpu.empty, self.fpu.frame) = (here, false, None);
                        self.fpu.note(codes, false);
                        return Some(());
                    }
                    None
                }
                _ => None,
            };
            if let Some((value, lost)) = done {
                (self.fpu.fpiar, self.fpu.empty, self.fpu.frame) = (here, false, None);
                self.fpu.r[n] = value;
                self.fpu.note(if value.sign { float::N } else { 0 }, lost);
                return Some(());
            }
        }
        let d = match work {
            Work::Move | Work::Sqrt | Work::Abs | Work::Neg | Work::Tst | Work::Missing => None,
            _ => Some(self.fpu.r[n]),
        };
        (self.fpu.fpiar, self.fpu.empty, self.fpu.frame) = (here, false, None);
        if matches!(work, Work::Missing | Work::MissingOfTwo) {
            // The mark of the first stage only says here that it was a decimal number.
            self.fpu.frame = Some(Frame { e1: s.packed.is_some(), ..s.frame(o.ext, here, d) });
            self.fault = Fault::Trap { vector: LINE_F, format: 2, pc: self.behind(o), address };
            return None;
        }
        if s.packed.is_some() || !self.fpu.whole && (s.tag >= DENORMAL || d.is_some_and(Float::is_unusual)) {
            self.fpu.report(0);
            self.fpu.frame = Some(Frame { busy: true, ..s.frame(o.ext, here, d) });
            self.fpu.waits = ODD;
            return Some(());
        }
        let (v, d, mode) = (s.value, d.unwrap_or(Float::ZERO), self.fpu.mode());
        let one = |f: Float| v.alone().unwrap_or_else(|| f.as_it_is());
        let outcome = match work {
            Work::Move => one(v),
            Work::Abs => one(Float { sign: false, ..v }),
            Work::Neg => one(Float { sign: !v.sign, ..v }),
            Work::Sqrt => v.sqrt(),
            Work::Add => Float::add(d, v, mode),
            Work::Sub => Float::sub(d, v, mode),
            Work::Mul => Float::product(d, v),
            Work::ShortMul => Float::product(d.short(), v.short()),
            Work::Div => Float::quotient(d, v),
            Work::ShortDiv => Float::quotient(d.short(), v.short()),
            _ => {
                let (codes, bits) = match work {
                    Work::Cmp => Float::compare(d, v),
                    _ => (v.condition(), if v.is_signalling() { float::SNAN } else { 0 }),
                };
                self.fpu.fpsr = self.fpu.fpsr & 0x00FF_FFFF | codes;
                self.fpu.report(bits);
                if bits & self.fpu.fpcr != 0 {
                    self.fpu.frame = Some(s.frame(o.ext, here, Some(d)));
                    self.fpu.waits = vector(bits & self.fpu.fpcr);
                }
                return Some(());
            }
        };
        let precision = match work {
            Work::ShortDiv | Work::ShortMul => Precision::Digits,
            _ => own.unwrap_or(self.fpu.precision()),
        };
        let (value, mut bits) = match outcome {
            Outcome::Done(value, bits) => (value, bits),
            Outcome::Exact(e) => e.round(precision, mode),
        };
        let left = self.left(bits);
        if left != 0 {
            let mut f = s.frame(o.ext, here, Some(d));
            if let Outcome::Exact(e) = outcome {
                let e = self.unfinished(e, precision, &mut bits);
                if matches!(work, Work::Move | Work::Abs | Work::Neg) {
                    (f.destination, f.tags) = (e.cropped(), [0; 2]);
                } else {
                    (f.e1, f.e3, f.busy, f.result) = (false, true, true, e);
                }
            }
            self.fpu.frame = Some(f);
            self.fpu.waits = vector(left);
        }
        self.fpu.report(bits);
        // Not exact is still a result.
        if left & !float::INEX2 == 0 {
            self.fpu.r[n] = value;
            self.fpu.fpsr = self.fpu.fpsr & 0x00FF_FFFF | value.condition();
        }
        Some(())
    }

    /// Of what was wrong, that which becomes an exception.
    fn left(&self, bits: u32) -> u32 {
        bits & (self.fpu.fpcr | if self.fpu.whole { 0 } else { float::OVFL | float::UNFL })
    }

    /// A result as the frame has it: rounded if it is too large, but not if it is too small or only not exact. The hardware doesn't see
    /// what else will be lost when software makes a denormal of it.
    fn unfinished(&self, e: Exact, precision: Precision, bits: &mut u32) -> Exact {
        let (cut, lost) = e.cut_to(precision, self.fpu.mode());
        if !self.fpu.whole {
            *bits = *bits & !float::INEX2 | if lost { float::INEX2 } else { 0 };
        }
        if *bits & float::OVFL != 0 { cut } else { e }
    }
}

/// From a register to a register.
pub(crate) fn between<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let s = Source::new(c.fpu.r[(o.ext >> 10 & 7) as usize]);
    c.calculate(o, s, 0)
}

pub(crate) fn from_memory<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let format = o.ext >> 10 & 7;
    let address = if matches!(o.a.kind, REG | IMM) { 0 } else { c.place_of(&o.a)? };
    let words = match format {
        LONG | SINGLE => [c.take_from(&o.a, 2)?, 0, 0],
        WORD => [c.take_from(&o.a, 1)?, 0, 0],
        BYTE => [c.take_from(&o.a, 0)?, 0, 0],
        DOUBLE => c.many(&o.a, &o.b, 2)?,
        _ => c.many(&o.a, &o.b, 3)?,
    };
    c.settle_of(&o.a);
    c.calculate(o, Source::from_words(format, words), address)
}

/// FMOVECR: the constants are in software, too.
pub(crate) fn constant<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let here = c.here(o);
    (c.fpu.fpiar, c.fpu.empty) = (here, false);
    c.fpu.frame = Some(Frame::new(o.ext, here));
    c.fault = Fault::Trap { vector: LINE_F, format: 2, pc: c.behind(o), address: 0 };
    None
}

pub(crate) fn to_memory<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let format = o.ext >> 10 & 7;
    let (v, mode) = (c.fpu.r[(o.ext >> 7 & 7) as usize], c.fpu.mode());
    let here = c.here(o);
    let address = if o.b.kind == REG { 0 } else { c.place_of(&o.b)? };
    if c.fpu.is_usual() && matches!(format, SINGLE | DOUBLE) {
        let precision = if format == SINGLE { Precision::Single } else { Precision::Double };
        if let Some((value, lost)) = quick::one(v, precision) {
            if format == SINGLE {
                c.put_to(&o.b, 2, value.to_single())?;
                c.unsettle_of(&o.b);
            } else {
                let bits = value.to_double();
                c.store::<2>(address, (bits >> 32) as u32)?;
                c.store::<2>(address.wrapping_add(4), bits as u32)?;
            }
            c.settle_of(&o.b);
            (c.fpu.fpiar, c.fpu.empty, c.fpu.frame) = (here, false, None);
            c.fpu.note(c.fpu.fpsr & 0xFF00_0000, lost);
            return Some(());
        }
    }
    let mut f = Frame { source: v, tags: [tag(v), 0], e1: true, out: true, ..Frame::new(o.ext, here) };
    let mut vector_now = 0;
    let mut bits = 0;
    if format & 3 == PACKED || !c.fpu.whole && f.tags[0] >= DENORMAL {
        f.busy = true;
        vector_now = ODD;
    } else {
        let snan = if v.is_signalling() { float::SNAN } else { 0 };
        let put = |c: &mut Cpu<B>, words: &[u32]| match words {
            [one] => c.put_to(&o.b, 2, *one).map(|()| c.unsettle_of(&o.b)),
            _ => words.iter().enumerate().try_for_each(|(i, w)| c.store::<2>(address.wrapping_add(4 * i as u32), *w)),
        };
        match format {
            EXTENDED => {
                bits = snan;
                put(c, &(if snan != 0 { v.quiet() } else { v }).to_words())?;
            }
            SINGLE | DOUBLE => {
                let precision = if format == SINGLE { Precision::Single } else { Precision::Double };
                let value = match v.alone().unwrap_or_else(|| v.as_it_is()) {
                    Outcome::Done(value, b) => {
                        bits = b;
                        value
                    }
                    Outcome::Exact(e) => {
                        let (value, b) = e.round(precision, mode);
                        bits = b;
                        if c.left(b) != 0 {
                            (f.destination, f.tags[0]) = (c.unfinished(e, precision, &mut bits).cropped(), 0);
                        }
                        value
                    }
                };
                if format == SINGLE {
                    put(c, &[value.to_single()])?;
                } else {
                    let d = value.to_double();
                    put(c, &[(d >> 32) as u32, d as u32])?;
                }
            }
            _ => {
                let size = [2, 2, 2, 2, 1, 1, 0, 0][format as usize];
                let (n, b) = v.to_int(8 << size, mode);
                bits = b;
                c.put_to(&o.b, size, n as u32)?;
                c.unsettle_of(&o.b);
                // The hardware takes the smallest number for one too many.
                if !c.fpu.whole && n == i32::MIN >> (32 - (8 << size)) && b & float::SNAN == 0 {
                    bits |= float::OPERR;
                }
                if !c.fpu.whole && bits & (float::OPERR | float::SNAN) != 0 {
                    vector_now = vector(bits);
                    (f.busy, f.result.man) = (true, (n as i64 as u64 as u128) << 64);
                }
            }
        }
        if snan != 0 {
            f.source = v.quiet();
        }
        if vector_now == 0 {
            vector_now = vector(c.left(bits));
        }
    }
    c.settle_of(&o.b);
    (c.fpu.fpiar, c.fpu.empty, c.fpu.frame) = (here, false, None);
    c.fpu.report(bits);
    if vector_now == 0 {
        return Some(());
    }
    c.fpu.frame = Some(f);
    c.fpu.waits = vector_now;
    c.fault = Fault::Trap { vector: vector_now, format: 3, pc: c.behind(o), address };
    None
}

/// FMOVE and FMOVEM of FPCR, FPSR and FPIAR.
pub(crate) fn control_in<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let list = o.ext >> 10 & 7;
    let words = if o.a.kind == REG { [c.reg(o.a.reg), 0, 0] } else { c.many(&o.a, &o.b, list.count_ones())? };
    let mut next = words.into_iter();
    if list & 4 != 0 {
        c.fpu.fpcr = next.next().unwrap_or(0) & 0xFFF0;
    }
    if list & 2 != 0 {
        c.fpu.fpsr = next.next().unwrap_or(0) & 0x0FFF_FFF8;
    }
    if list & 1 != 0 {
        c.fpu.fpiar = next.next().unwrap_or(0);
    }
    c.fpu.empty = false;
    c.settle_of(&o.a);
    Some(())
}

pub(crate) fn control_out<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let list = o.ext >> 10 & 7;
    let all = [(4, c.fpu.fpcr), (2, c.fpu.fpsr), (1, c.fpu.fpiar)];
    let these = all.into_iter().filter(|(bit, _)| list & bit != 0);
    if o.b.kind == REG {
        these.for_each(|(_, v)| c.set::<2>(o.b.reg, v));
    } else {
        let at = c.place_of(&o.b)?;
        for (i, (_, v)) in these.enumerate() {
            c.store::<2>(at.wrapping_add(4 * i as u32), v)?;
        }
        c.settle_of(&o.b);
    }
    c.fpu.empty = false;
    Some(())
}

/// FMOVEM: registers as they are.
pub(crate) fn many_in<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let list = c.list(o.ext);
    let at = c.place_of(&o.a)?;
    let mut new = c.fpu.r;
    let mut n = 0;
    for (i, r) in new.iter_mut().enumerate().filter(|(i, _)| list & 0x80 >> i != 0) {
        let _ = i;
        let mut words = [0; 3];
        for w in &mut words {
            *w = c.load::<2>(at.wrapping_add(n))?;
            n += 4;
        }
        *r = Float::from_words(words);
    }
    c.fpu.r = new;
    c.fpu.empty = false;
    if o.a.kind == POST {
        c.r[(o.a.reg & 31) as usize] = at.wrapping_add(n);
    }
    Some(())
}

pub(crate) fn many_out<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.ready(o)?;
    let mut list = c.list(o.ext);
    let bytes = 12 * list.count_ones();
    let mut at = if o.b.kind == PRE { c.reg(o.b.reg).wrapping_sub(bytes) } else { c.place_of(&o.b)? };
    let begin = at;
    if o.ext & 0x1000 == 0 {
        // The list for downwards has its bits the other way round.
        list = (list as u8).reverse_bits() as u32;
    }
    for i in (0..8).filter(|i| list & 0x80 >> i != 0) {
        for w in c.fpu.r[i].to_words() {
            c.store::<2>(at, w)?;
            at = at.wrapping_add(4);
        }
    }
    c.fpu.empty = false;
    if o.b.kind == PRE {
        c.r[(o.b.reg & 31) as usize] = begin;
    }
    Some(())
}

/// One of the 32 conditions.
fn holds(fpsr: u32, condition: u16) -> bool {
    let (n, z, nan) = (fpsr & float::N != 0, fpsr & float::Z != 0, fpsr & float::NAN != 0);
    match condition & 15 {
        0 => false,
        1 => z,
        2 => !(nan || z || n),
        3 => z || !(nan || n),
        4 => n && !(nan || z),
        5 => z || n && !nan,
        6 => !(nan || z),
        7 => !nan,
        8 => nan,
        9 => nan || z,
        10 => nan || !(n || z),
        11 => nan || z || !n,
        12 => nan || n && !z,
        13 => nan || z || n,
        14 => !z,
        _ => true,
    }
}

impl<B: Bus> Cpu<B> {
    /// FBcc and the others: whether it is true, unless that is an exception.
    #[inline(always)]
    fn asks(&mut self, o: &Op<B>, condition: u16) -> Option<bool> {
        self.ready(o)?;
        if condition & 0x10 != 0 && self.fpu.fpsr & float::NAN != 0 {
            self.fpu.fpsr |= float::BSUN | 0x80;
            if self.fpu.fpcr & float::BSUN != 0 {
                return self.refuse(o, vector(float::BSUN));
            }
        }
        Some(holds(self.fpu.fpsr, condition))
    }
}

/// Also FNOP.
pub(crate) fn fbcc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let to = c.r[crate::PC].wrapping_add(o.a.disp);
    if c.asks(o, o.code)? { c.jump(o, to) } else if to & 1 != 0 { c.odd(c.here(o), to) } else { c.jump(o, c.behind(o)) }
}

pub(crate) fn fdbcc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let to = c.r[crate::PC].wrapping_add(o.a.disp);
    if c.asks(o, o.ext)? {
        return c.jump(o, c.behind(o));
    }
    if to & 1 != 0 {
        return c.odd(c.here(o), to);
    }
    let left = (c.reg(o.b.reg) as u16).wrapping_sub(1);
    c.set::<1>(o.b.reg, left as u32);
    c.jump(o, if left != 0xFFFF { to } else { c.behind(o) })
}

pub(crate) fn fscc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let yes = c.asks(o, o.ext)?;
    c.put_to(&o.b, 0, if yes { 0xFF } else { 0 })
}

pub(crate) fn ftrapcc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    if c.asks(o, o.ext)? { c.found(o, TRAPCC) } else { Some(()) }
}

pub(crate) fn fsave<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let (words, count) = c.fpu.state();
    let bytes = 4 * count as u32;
    let at = if o.b.kind == PRE { c.reg(o.b.reg).wrapping_sub(bytes) } else { c.place_of(&o.b)? };
    for (i, w) in words[..count].iter().enumerate() {
        c.store::<2>(at.wrapping_add(4 * i as u32), *w)?;
    }
    if o.b.kind == PRE {
        c.set::<2>(o.b.reg, at);
    }
    (c.fpu.waits, c.fpu.frame) = (0, None);
    Some(())
}

pub(crate) fn frestore<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let at = c.place_of(&o.a)?;
    let mut words = [0; 25];
    words[0] = c.load::<2>(at)?;
    let Some(count) = Fpu::size(words[0]) else { return c.refuse(o, FORMAT) };
    for (i, w) in words.iter_mut().enumerate().take(count).skip(1) {
        *w = c.load::<2>(at.wrapping_add(4 * i as u32))?;
    }
    c.fpu.restore(&words);
    if o.a.kind == POST {
        c.set::<2>(o.a.reg, at.wrapping_add(4 * count as u32));
    }
    Some(())
}
