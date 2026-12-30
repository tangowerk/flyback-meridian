//! Calculations with numbers of 1, 2 or 4 bytes (S 0 to 2) and the flags they leave.

use crate::flags::Flags;

pub const fn bits(s: u8) -> u32 {
    8 << s
}

/// As 32 bits, with the sign of its size.
#[inline(always)]
pub fn signed<const S: u8>(v: u32) -> u32 {
    match S {
        0 => v as i8 as u32,
        1 => v as i16 as u32,
        _ => v,
    }
}

#[inline(always)]
pub fn cut<const S: u8>(v: u32) -> u32 {
    match S {
        0 => v & 0xFF,
        1 => v & 0xFFFF,
        _ => v,
    }
}

#[inline(always)]
fn top<const S: u8>(v: u32) -> u32 {
    v >> (bits(S) - 1) & 1
}

#[inline(always)]
pub fn add<const S: u8>(f: &mut Flags, a: u32, b: u32, carry: u32) -> u32 {
    let wide = a as u64 + b as u64 + carry as u64;
    let r = wide as u32;
    f.all(signed::<S>(r), (wide >> bits(S)) as u32 & 1, ((a ^ r) & (b ^ r)) << (32 - bits(S)), a ^ b ^ r);
    r
}

#[inline(always)]
pub fn sub<const S: u8>(f: &mut Flags, a: u32, b: u32, borrow: u32) -> u32 {
    let r = a.wrapping_sub(b).wrapping_sub(borrow);
    f.all(signed::<S>(r), ((a as u64) < b as u64 + borrow as u64) as u32, ((a ^ b) & (a ^ r)) << (32 - bits(S)), a ^ b ^ r);
    r
}

#[inline(always)]
pub fn logic<const S: u8>(f: &mut Flags, r: u32) -> u32 {
    f.logic(signed::<S>(r));
    r
}

pub const CMP: u8 = 7;

/// ADD OR ADC SBB AND SUB XOR CMP, as they are numbered in the instructions.
#[inline(always)]
pub fn alu<const O: u8, const S: u8>(f: &mut Flags, a: u32, b: u32) -> u32 {
    match O {
        0 => add::<S>(f, a, b, 0),
        1 => logic::<S>(f, a | b),
        2 => add::<S>(f, a, b, f.carry),
        3 => sub::<S>(f, a, b, f.carry),
        4 => logic::<S>(f, a & b),
        6 => logic::<S>(f, a ^ b),
        _ => sub::<S>(f, a, b, 0),
    }
}

/// ROL ROR RCL RCR SHL SHR SAL SAR by `n`, which isn't 0 and below 32.
#[inline(always)]
pub fn shift<const O: u8, const S: u8>(f: &mut Flags, a: u32, n: u32) -> u32 {
    let size = bits(S);
    match O {
        0 | 1 => {
            let k = if O == 0 { n % size } else { (size - n % size) % size };
            let r = if k == 0 { a } else { cut::<S>(a << k | a >> (size - k)) };
            if O == 0 {
                f.carry = r & 1;
                f.overflow = (top::<S>(r) ^ f.carry) << 31;
            } else {
                f.carry = top::<S>(r);
                f.overflow = (top::<S>(r) ^ top::<S>(r << 1)) << 31;
            }
            r
        }
        2 | 3 => {
            let wide = (f.carry as u64) << size | a as u64;
            let n = n % (size + 1);
            if n == 0 {
                f.overflow = if O == 2 { top::<S>(a) ^ f.carry } else { top::<S>(a) ^ top::<S>(a << 1) } << 31;
                return a;
            }
            let k = if O == 2 { n } else { size + 1 - n };
            let wide = (wide << k | wide >> (size + 1 - k)) & ((1 << (size + 1)) - 1);
            let r = cut::<S>(wide as u32);
            f.carry = (wide >> size) as u32;
            f.overflow = if O == 2 { top::<S>(r) ^ f.carry } else { top::<S>(r) ^ top::<S>(r << 1) } << 31;
            r
        }
        5 => {
            let r = a >> n;
            f.all(signed::<S>(r), a >> (n - 1) & 1, top::<S>(a) << 31, 0);
            r
        }
        7 => {
            let a = signed::<S>(a) as i32;
            let r = (a >> n) as u32;
            f.all(r, (a >> (n - 1)) as u32 & 1, 0, 0);
            r
        }
        _ => {
            let wide = (a as u64) << n;
            let (r, carry) = (wide as u32, (wide >> size) as u32 & 1);
            f.all(signed::<S>(r), carry, (top::<S>(r) ^ carry) << 31, 0);
            r
        }
    }
}

/// SHLD and SHRD of 2 or 4 bytes.
pub fn double_shift<const S: u8, const LEFT: bool>(f: &mut Flags, a: u32, b: u32, n: u32) -> u32 {
    let size = bits(S);
    // More than 16 of 16 bits: undefined; the processor goes on with the second one again.
    let (r, carry) = if S == 2 {
        if LEFT { (a << n | b >> (32 - n), a >> (32 - n)) } else { (a >> n | b << (32 - n), a >> (n - 1)) }
    } else if LEFT {
        let wide = (a as u64) << 32 | (b as u64) << 16 | b as u64;
        ((wide << n >> 32) as u32, (wide >> (48 - n)) as u32)
    } else {
        let wide = (b as u64) << 32 | (b as u64) << 16 | a as u64;
        ((wide >> n) as u32, (wide >> (n - 1)) as u32)
    };
    f.all(signed::<S>(r), carry & 1, (a ^ r) << (32 - size), 0);
    r
}
