//! Bit fields: up to 32 bits that begin anywhere, counted from the highest one on.

use crate::blocks::Op;
use crate::{Bus, Cpu, Done};

/// Lowest three bits of the upper byte: which of the eight.
const EXTU: u16 = 1;
const CHG: u16 = 2;
const EXTS: u16 = 3;
const CLR: u16 = 4;
const FFO: u16 = 5;
const SET: u16 = 6;
const INS: u16 = 7;

/// Offset and width: numbers, or in registers.
fn field<B: Bus>(c: &Cpu<B>, ext: u16) -> (u32, u32) {
    let offset = if ext & 0x800 != 0 { c.d((ext >> 6) as usize) } else { ext as u32 >> 6 & 31 };
    let width = if ext & 0x20 != 0 { c.d(ext as usize) } else { ext as u32 };
    (offset, (width.wrapping_sub(1) & 31) + 1)
}

/// What becomes of a field, that is at the top of `value`. The new one is there, too, and only for those that change it.
fn deal<B: Bus>(c: &mut Cpu<B>, o: &Op<B>, value: u32, offset: u32, width: u32) -> Option<u32> {
    let field = !0 << (32 - width);
    let (value, n) = (value & field, (o.ext >> 12 & 7) as usize);
    let mut new = None;
    let mut seen = value;
    match o.code >> 8 & 7 {
        EXTU => c.set_d(n, value >> (32 - width)),
        EXTS => c.set_d(n, (value as i32 >> (32 - width)) as u32),
        FFO => c.set_d(n, offset.wrapping_add(value.leading_zeros().min(width))),
        CHG => new = Some(!value & field),
        CLR => new = Some(0),
        SET => new = Some(field),
        INS => {
            seen = c.d(n) << (32 - width);
            new = Some(seen);
        }
        _ => {}
    }
    c.see(seen, 2);
    new
}

pub(crate) fn in_register<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let (offset, width) = field(c, o.ext);
    // It goes round the end.
    let turned = c.reg(o.b.reg).rotate_left(offset & 31);
    if let Some(new) = deal(c, o, turned, offset, width) {
        let field = !0 << (32 - width);
        c.set::<2>(o.b.reg, (turned & !field | new).rotate_right(offset & 31));
    }
    Some(())
}

pub(crate) fn in_memory<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let (offset, width) = field(c, o.ext);
    let at = c.place_of(&o.b)?.wrapping_add((offset as i32 >> 3) as u32);
    let first = offset & 7;
    // Up to five bytes: no more are read than it has something in.
    let bytes = (first + width).div_ceil(8);
    let mut all = 0u64;
    for i in 0..bytes {
        all = all << 8 | c.load::<0>(at.wrapping_add(i))? as u64;
    }
    let all = all << (64 - 8 * bytes);
    let before = c.f;
    if let Some(new) = deal(c, o, ((all << first) >> 32) as u32, offset, width) {
        let field = (!0u64 << (64 - width)) >> first;
        let changed = all & !field | (new as u64) << 32 >> first;
        for i in 0..bytes {
            if c.store::<0>(at.wrapping_add(i), (changed >> (56 - 8 * i)) as u32 & 0xFF).is_none() {
                c.f = before;
                return None;
            }
        }
    }
    Some(())
}

/// PACK and UNPK only take digits apart, and don't belong anywhere else either.
pub(crate) fn packed(value: u32, add: u32) -> u32 {
    let sum = value.wrapping_add(add);
    sum >> 4 & 0xF0 | sum & 15
}

pub(crate) fn unpacked(value: u32, add: u32) -> u32 {
    ((value & 0xF0) << 4 | value & 15).wrapping_add(add) & 0xFFFF
}

#[test]
fn digits() {
    assert_eq!((packed(0x3132, 0), unpacked(0x42, 0x3030)), (0x12, 0x3432));
}
