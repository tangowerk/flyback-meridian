//! Instructions of any program that aren't used so often that each way to find an operand would need a function of its own.

use crate::bits::{packed, unpacked};
use crate::blocks::Op;
use crate::exceptions::{self, Fault};
use crate::ops::*;
use crate::{A7, Bus, Cpu, Done, Flags};

pub(crate) fn illegal<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.refuse(o, exceptions::ILLEGAL)
}

/// The way into the system of a Macintosh.
pub(crate) fn line_a<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.refuse(o, exceptions::LINE_A)
}

pub(crate) fn line_f<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.refuse(o, exceptions::LINE_F)
}

pub(crate) fn trap<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.fault = Fault::Trap { vector: 32 + (o.code & 15) as u8, format: 0, pc: c.behind(o), address: 0 };
    None
}

/// Also TRAPV.
pub(crate) fn trapcc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    const V_SET: u8 = 9;
    let condition = if o.code == 0x4E76 { V_SET } else { (o.code >> 8 & 15) as u8 };
    if is_true(&c.f, condition) { c.found(o, exceptions::TRAPCC) } else { Some(()) }
}

pub(crate) fn chk<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = o.ext as u8;
    let most = signed(c.take_from(&o.a, size)?, size) as i32;
    c.settle_of(&o.a);
    let v = signed(c.reg(o.b.reg), size) as i32;
    if v < 0 || v > most {
        c.f.n = v as u32;
        return c.found(o, exceptions::CHK);
    }
    Some(())
}

/// CMP2 and CHK2: between two numbers in memory.
pub(crate) fn chk2<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = (o.code >> 9 & 3) as u8;
    let at = c.place_of(&o.a)?;
    let low = signed(c.load_any(at, size)?, size);
    let high = signed(c.load_any(at.wrapping_add(1 << size), size)?, size);
    let n = (o.ext >> 12) as u8;
    let v = if n < 8 { signed(c.reg(n), size) } else { c.reg(n) };
    // The other way round, what is between them is outside: so numbers with a sign can be compared as well.
    let outside = if low <= high { v < low || v > high } else { v > high && v < low };
    c.f.z = (v != low && v != high) as u32;
    c.f.c = outside as u32;
    if outside && o.ext & 0x800 != 0 { c.found(o, exceptions::CHK) } else { Some(()) }
}

pub(crate) fn div_word<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = c.take_from(&o.a, 1)? & 0xFFFF;
    c.settle_of(&o.a);
    let d = c.reg(o.b.reg);
    c.f.c = 0;
    if s == 0 {
        return c.found(o, exceptions::DIVIDE);
    }
    let (q, r, fits) = if o.code & 0x100 == 0 {
        (d / s, d % s, d / s <= 0xFFFF)
    } else {
        let (d, s) = (d as i32 as i64, signed(s, 1) as i32 as i64);
        ((d / s) as u32, (d % s) as u32, i16::try_from(d / s).is_ok())
    };
    if fits {
        c.set::<2>(o.b.reg, r << 16 | q & 0xFFFF);
        c.see(q, 1);
    } else {
        c.f.v = !0;
    }
    Some(())
}

/// DIVU.L, DIVS.L, and with a dividend of 64 bits.
pub(crate) fn div_long<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = c.take_from(&o.a, 2)?;
    c.settle_of(&o.a);
    let (quotient, rest) = ((o.ext >> 12 & 7) as usize, o.ext as usize & 7);
    c.f.c = 0;
    if s == 0 {
        return c.found(o, exceptions::DIVIDE);
    }
    let wide = o.ext & 0x400 != 0;
    let low = c.d(quotient);
    let both = (c.d(rest) as u64) << 32 | low as u64;
    let (q, r, fits) = if o.ext & 0x800 == 0 {
        let d = if wide { both } else { low as u64 };
        let (q, r) = (d / s as u64, d % s as u64);
        (q as u32, r as u32, q >> 32 == 0)
    } else {
        let (d, s) = (if wide { both as i64 } else { low as i32 as i64 }, s as i32 as i64);
        let (q, r) = (d.wrapping_div(s), d.wrapping_rem(s));
        // The smallest number of all has no counterpart.
        (q as u32, r as u32, i32::try_from(q).is_ok() && !(d == i64::MIN && s == -1))
    };
    if fits {
        c.set_d(rest, r);
        c.set_d(quotient, q);
        c.see(q, 2);
    } else {
        c.f.v = !0;
    }
    Some(())
}

pub(crate) fn mul_long<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = c.take_from(&o.a, 2)?;
    c.settle_of(&o.a);
    let (low, high) = ((o.ext >> 12 & 7) as usize, o.ext as usize & 7);
    let d = c.d(low);
    let is_signed = o.ext & 0x800 != 0;
    let r = if is_signed { (d as i32 as i64 * s as i32 as i64) as u64 } else { d as u64 * s as u64 };
    let (upper, lower) = ((r >> 32) as u32, r as u32);
    c.set_d(low, lower);
    if o.ext & 0x400 != 0 {
        c.set_d(high, upper);
        c.f = Flags { n: upper, z: upper | lower, v: 0, c: 0, x: c.f.x };
    } else {
        let expected = if is_signed { (lower as i32 >> 31) as u32 } else { 0 };
        c.f = Flags { n: lower, z: lower, v: if upper == expected { 0 } else { !0 }, c: 0, x: c.f.x };
    }
    Some(())
}

/// Every second byte.
pub(crate) fn movep<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.reg(o.a.reg).wrapping_add(o.ext as i16 as u32);
    let bytes = if o.code & 0x40 == 0 { 2 } else { 4 };
    if o.code & 0x80 == 0 {
        let mut v = 0;
        for i in 0..bytes {
            v = v << 8 | c.load::<0>(at.wrapping_add(2 * i))?;
        }
        c.set_any(o.b.reg, (bytes / 2) as u8, v);
        return Some(());
    }
    let v = c.reg(o.b.reg);
    (0..bytes).try_for_each(|i| c.store::<0>(at.wrapping_add(2 * i), v >> (8 * (bytes - 1 - i)) & 0xFF))
}

/// The two of -(Ay),-(Ax) or Dy,Dx, and what to do with them.
fn both<B: Bus>(c: &mut Cpu<B>, o: &Op<B>, size: u8, work: impl Fn(Flags, u32, u32) -> (u32, Flags)) -> Done {
    if o.a.kind == REG {
        let (r, f) = work(c.f, c.reg(o.b.reg) & mask(size), c.reg(o.a.reg) & mask(size));
        c.set_any(o.b.reg, size, r);
        c.f = f;
        return Some(());
    }
    let s = c.take_from(&o.a, size)?;
    c.settle_of(&o.a);
    let rest = |c: &mut Cpu<B>| {
        let at = c.place_of(&o.b)?;
        let (r, f) = work(c.f, c.load_any(at, size)?, s);
        c.store_any(at, size, r)?;
        c.settle_of(&o.b);
        c.f = f;
        Some(())
    };
    let done = rest(c);
    if done.is_none() {
        c.unsettle_of(&o.a);
    }
    done
}

/// With X, and Z only says that something isn't 0.
fn add_with(old: Flags, d: u32, s: u32, size: u8) -> (u32, Flags) {
    let sum = d as u64 + s as u64 + old.x as u64;
    let r = sum as u32 & mask(size);
    let c = (sum >> (8 << size)) as u32 & 1;
    (r, Flags { n: r << up(size), z: old.z | r, v: ((d ^ r) & (s ^ r)) << up(size), c, x: c })
}

fn sub_with(old: Flags, d: u32, s: u32, size: u8) -> (u32, Flags) {
    let rest = (d as u64).wrapping_sub(s as u64).wrapping_sub(old.x as u64);
    let r = rest as u32 & mask(size);
    let c = (rest >> 63) as u32;
    (r, Flags { n: r << up(size), z: old.z | r, v: ((d ^ s) & (d ^ r)) << up(size), c, x: c })
}

fn size_of(code: u16) -> u8 {
    (code >> 6 & 3) as u8
}

pub(crate) fn add_x<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = size_of(o.code);
    both(c, o, size, |f, d, s| add_with(f, d, s, size))
}

pub(crate) fn sub_x<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = size_of(o.code);
    both(c, o, size, |f, d, s| sub_with(f, d, s, size))
}

/// One operand, changed where it is.
fn change<B: Bus>(c: &mut Cpu<B>, o: &Op<B>, size: u8, work: impl Fn(Flags, u32) -> (u32, Flags)) -> Done {
    if o.b.kind == REG {
        let (r, f) = work(c.f, c.reg(o.b.reg) & mask(size));
        c.set_any(o.b.reg, size, r);
        c.f = f;
        return Some(());
    }
    let at = c.place_of(&o.b)?;
    let (r, f) = work(c.f, c.load_any(at, size)?);
    c.store_any(at, size, r)?;
    c.settle_of(&o.b);
    c.f = f;
    Some(())
}

pub(crate) fn neg_x<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = size_of(o.code);
    change(c, o, size, |f, d| sub_with(f, 0, d, size))
}

/// Two digits each. N and V have no meaning in the manual; here they are as on a 68000.
fn add_digits(old: Flags, a: u32, b: u32) -> (u32, Flags) {
    let low = (a & 15) + (b & 15) + old.x;
    let plain = (a & 0xF0) + (b & 0xF0) + low;
    let mut sum = plain + if low > 9 { 6 } else { 0 };
    let c = sum & 0x3F0 > 0x90;
    if c {
        sum += 0x60;
    }
    let r = sum & 0xFF;
    (r, Flags { n: r << 24, z: old.z | r, v: (!plain & sum) << 24, c: c as u32, x: c as u32 })
}

fn sub_digits(old: Flags, a: u32, b: u32) -> (u32, Flags) {
    let low = (a & 15).wrapping_sub(b & 15).wrapping_sub(old.x);
    let plain = (a & 0xF0).wrapping_sub(b & 0xF0).wrapping_add(low);
    let fix = if low & 0xF0 != 0 { 6 } else { 0 };
    let all = a.wrapping_sub(b).wrapping_sub(old.x);
    let mut rest = plain.wrapping_sub(fix);
    if all & 0x100 != 0 {
        rest = rest.wrapping_sub(0x60);
    }
    let c = all.wrapping_sub(fix) & 0x300 > 0xFF;
    let r = rest & 0xFF;
    (r, Flags { n: r << 24, z: old.z | r, v: (plain & !rest) << 24, c: c as u32, x: c as u32 })
}

pub(crate) fn abcd<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    both(c, o, 0, add_digits)
}

pub(crate) fn sbcd<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    both(c, o, 0, sub_digits)
}

pub(crate) fn nbcd<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    change(c, o, 0, |f, d| sub_digits(f, 0, d))
}

/// From a word to a byte, or from a byte to a word.
fn repack<B: Bus>(c: &mut Cpu<B>, o: &Op<B>, from: u8, work: fn(u32, u32) -> u32) -> Done {
    let v = work(c.take_from(&o.a, from)?, o.ext as u32);
    c.settle_of(&o.a);
    if c.put_to(&o.b, 1 - from, v).is_none() {
        c.unsettle_of(&o.a);
        return None;
    }
    Some(())
}

pub(crate) fn pack<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    repack(c, o, 1, packed)
}

pub(crate) fn unpk<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    repack(c, o, 0, unpacked)
}

pub(crate) fn cmpm<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = size_of(o.code);
    let s = c.take_from(&o.a, size)?;
    c.settle_of(&o.a);
    let Some(d) = c.take_from(&o.b, size) else {
        c.unsettle_of(&o.a);
        return None;
    };
    c.settle_of(&o.b);
    c.f = calc::<CMP>(c.f, d, s, size).1;
    Some(())
}

/// ORI, ANDI, EORI and MOVE to CCR.
pub(crate) fn to_ccr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = c.take_from(&o.a, 1)? as u16;
    c.settle_of(&o.a);
    let old = c.ccr();
    c.set_ccr(match o.code {
        0x003C => old | v,
        0x023C => old & v,
        0x0A3C => old ^ v,
        _ => v,
    });
    Some(())
}

pub(crate) fn from_ccr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.put_to(&o.b, 1, c.ccr() as u32)
}

pub(crate) fn rtr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let sp = c.r[A7];
    let (ccr, to) = (c.load::<1>(sp)?, c.load::<2>(sp.wrapping_add(2))?);
    c.set_ccr(ccr as u16);
    c.r[A7] = sp.wrapping_add(6);
    c.jump(o, to)
}

pub(crate) fn tas<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    if o.b.kind == REG {
        let v = c.reg(o.b.reg);
        c.set::<0>(o.b.reg, v | 0x80);
        c.see(v, 0);
        return Some(());
    }
    let at = c.place_of(&o.b)?;
    c.may_store(at, 1)?;
    let v = c.load::<0>(at)?;
    c.store::<0>(at, v | 0x80)?;
    c.settle_of(&o.b);
    c.see(v, 0);
    Some(())
}

pub(crate) fn cas<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = (o.code >> 9 & 3) as u8 - 1;
    let (compare, update) = (o.ext as u8 & 7, (o.ext >> 6 & 7) as u8);
    let at = c.place_of(&o.b)?;
    c.may_store(at, 1 << size)?;
    let v = c.load_any(at, size)?;
    let f = calc::<CMP>(c.f, v, c.reg(compare), size).1;
    if f.z == 0 {
        c.store_any(at, size, c.reg(update))?;
    } else {
        c.set_any(compare, size, v);
    }
    c.settle_of(&o.b);
    c.f = f;
    Some(())
}

pub(crate) fn cas2<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = (o.code >> 9 & 3) as u8 - 1;
    let words = [o.ext, o.a.disp as u16];
    let at = words.map(|w| c.reg((w >> 12) as u8));
    let mut found = [0; 2];
    for (at, v) in at.into_iter().zip(&mut found) {
        c.may_store(at, 1 << size)?;
        *v = c.load_any(at, size)?;
    }
    let mut f = c.f;
    for (w, v) in words.into_iter().zip(found) {
        f = calc::<CMP>(c.f, v, c.reg(w as u8 & 7), size).1;
        if f.z != 0 {
            break;
        }
    }
    if f.z == 0 {
        for (w, at) in words.into_iter().zip(at) {
            c.store_any(at, size, c.reg((w >> 6 & 7) as u8))?;
        }
    } else {
        // Of two operands for the same register the first one is left.
        words.into_iter().zip(found).rev().for_each(|(w, v)| c.set_any(w as u8 & 7, size, v));
    }
    c.f = f;
    Some(())
}

/// 16 bytes at a border of 16.
pub(crate) fn move16<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let copy = |c: &mut Cpu<B>| {
        let (from, to) = (c.reg(o.a.reg).wrapping_add(if o.a.kind == POST { 0 } else { o.a.disp }) & !15, c.reg(o.b.reg).wrapping_add(if o.b.kind == POST { 0 } else { o.b.disp }) & !15);
        let mut line = [0; 4];
        for (i, v) in line.iter_mut().enumerate() {
            *v = c.load::<2>(from + 4 * i as u32)?;
        }
        line.into_iter().enumerate().try_for_each(|(i, v)| c.store::<2>(to + 4 * i as u32, v))
    };
    if copy(c).is_none() {
        if let Fault::Access { status, .. } = &mut c.fault {
            // A transfer of a line.
            *status = *status & !0x78 | 0x68;
        }
        return None;
    }
    c.settle_of(&o.a);
    // The same register only counts once.
    if o.a.reg != o.b.reg || o.a.kind != o.b.kind {
        c.settle_of(&o.b);
    }
    Some(())
}
