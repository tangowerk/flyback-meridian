//! From bytes to instructions that are ready to run.

use core::cell::Cell;

use crate::blocks::{Op, Run};
use crate::segments::{CS, DS, ES, FS, GS, SS};
use crate::strings::{CMPS, INS, LODS, MOVS, ONCE, OUTS, SCAS, STOS, WHILE_EQUAL, WHILE_OTHER, string};
use crate::{Bus, alu, fpu::*, ops::*, system::*};

/// No instruction may be longer.
pub const LONGEST: usize = 15;

pub(crate) enum Decoded<B: Bus> {
    /// And whether the block ends with it.
    Op(Op<B>, bool),
    /// The bytes weren't enough.
    More,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u32> {
        let v = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(v as u32)
    }

    fn signed_byte(&mut self) -> Option<u32> {
        Some(self.byte()? as i8 as u32)
    }

    fn word(&mut self) -> Option<u32> {
        Some(self.byte()? | self.byte()? << 8)
    }

    fn long(&mut self) -> Option<u32> {
        Some(self.word()? | self.word()? << 16)
    }

    /// A number of this size.
    fn number(&mut self, size: u8) -> Option<u32> {
        match size {
            0 => self.byte(),
            1 => self.word(),
            _ => self.long(),
        }
    }
}

/// The one behind the last instruction of a block without a jump.
pub(crate) fn end<B: Bus>(next: u16) -> Op<B> {
    Op { next, code: Cell::new(crate::translate::END), ..empty(end_run::<B>) }
}

fn end_run<B: Bus>(c: &mut crate::Cpu<B>, o: crate::blocks::Step<B>) -> crate::Done {
    crate::ops::end::<B>(c, o)
}

fn empty<B: Bus>(run: Run<B>) -> Op<B> {
    Op { run: Cell::new(run), disp: Cell::new(0), imm: Cell::new(0), next: 0, len: 0, base: 8, index: 8, scale: 0, short: 0, reg: 0, rm: 0, seg: DS as u8, x: 0, ends: false, code: Cell::new(0), loose: Cell::new(false) }
}

/// The function for these numbers, which are known only now: $f::<B, ..., S, M>.
macro_rules! by_size {
    ($f:ident[$($g:tt),*], $s:expr) => {
        match $s { 0 => $f::<B, $($g,)* 0> as Run<B>, 1 => $f::<B, $($g,)* 1>, _ => $f::<B, $($g,)* 2> }
    };
}
macro_rules! by_size_and_memory {
    ($f:ident[$($g:tt),*], $s:expr, $m:expr) => {
        match ($s, $m) {
            (0, false) => $f::<B, $($g,)* 0, REG> as Run<B>, (1, false) => $f::<B, $($g,)* 1, REG>, (_, false) => $f::<B, $($g,)* 2, REG>,
            (0, true) => $f::<B, $($g,)* 0, ANY>, (1, true) => $f::<B, $($g,)* 1, ANY>, (_, true) => $f::<B, $($g,)* 2, ANY>,
        }
    };
}
/// The same, and near memory apart.
macro_rules! by_size_and_place {
    ($f:ident[$($g:tt),*], $s:expr, $m:expr, $near:expr) => {
        match $s {
            _ if !$near => by_size_and_memory!($f[$($g),*], $s, $m),
            0 => $f::<B, $($g,)* 0, NEAR>, 1 => $f::<B, $($g,)* 1, NEAR>, _ => $f::<B, $($g,)* 2, NEAR>,
        }
    };
}
/// 2 or 4 bytes only.
macro_rules! by_width {
    (@k $f:ident, $s:expr, $k:literal) => { if $s == 2 { $f::<B, $k, 2> as Run<B> } else { $f::<B, $k, 1> } };
    ($f:ident[$($g:tt),*], $s:expr) => { if $s == 2 { $f::<B, 2, $($g),*> as Run<B> } else { $f::<B, 1, $($g),*> } };
}
macro_rules! by_width_and_memory {
    ($f:ident[$($g:tt),*], $s:expr, $m:expr, [$($h:tt),*]) => {
        match ($s, $m) {
            (2, false) => $f::<B, $($g,)* 2, REG, $($h),*> as Run<B>, (2, true) => $f::<B, $($g,)* 2, ANY, $($h),*>,
            (_, false) => $f::<B, $($g,)* 1, REG, $($h),*>, (_, true) => $f::<B, $($g,)* 1, ANY, $($h),*>,
        }
    };
}
macro_rules! by_memory {
    ($f:ident[$($g:tt),*], $m:expr) => { if $m { $f::<B, $($g,)* ANY> as Run<B> } else { $f::<B, $($g,)* REG> } };
}
macro_rules! by_place {
    ($f:ident[$($g:tt),*], $m:expr, $near:expr) => { if $near { $f::<B, $($g,)* NEAR> as Run<B> } else { by_memory!($f[$($g),*], $m) } };
}
macro_rules! doubles {
    ($left:tt, $s:expr, $m:expr, $cl:tt) => {
        match ($s, $m) {
            (2, false) => double_shift::<B, 2, $left, REG, $cl> as Run<B>, (2, true) => double_shift::<B, 2, $left, ANY, $cl>,
            (_, false) => double_shift::<B, 1, $left, REG, $cl>, (_, true) => double_shift::<B, 1, $left, ANY, $cl>,
        }
    };
}
macro_rules! alu_table {
    ($f:ident, $o:expr, $s:expr, $m:expr, $near:expr, $($n:literal)*) => { match $o { $($n => by_size_and_place!($f[$n], $s, $m, $near),)* _ => undefined::<B> } };
}
macro_rules! conditions {
    (jump, $c:expr, $s:expr, $($n:literal)*) => { match $c { $($n => if $s == 2 { jump_if::<B, $n, 2> as Run<B> } else { jump_if::<B, $n, 1> },)* _ => undefined::<B> } };
    (set, $c:expr, $m:expr, $($n:literal)*) => { match $c { $($n => if $m { set_if::<B, $n, ANY> as Run<B> } else { set_if::<B, $n, REG> },)* _ => undefined::<B> } };
}
macro_rules! shifts {
    ($o:expr, $s:expr, $m:expr, $cl:tt, $($n:literal)*) => {
        match $o { $($n => match ($s, $m) {
            (0, false) => shift::<B, $n, 0, REG, $cl> as Run<B>, (1, false) => shift::<B, $n, 1, REG, $cl>, (_, false) => shift::<B, $n, 2, REG, $cl>,
            (0, true) => shift::<B, $n, 0, ANY, $cl>, (1, true) => shift::<B, $n, 1, ANY, $cl>, (_, true) => shift::<B, $n, 2, ANY, $cl>,
        },)* _ => undefined::<B> }
    };
}

/// The instruction at the beginning of `bytes`; `big`: in code of 32 bits; `start`: how far into the block.
pub(crate) fn decode<B: Bus>(bytes: &[u8], big: bool, start: u16) -> Decoded<B> {
    let mut code = Reader { bytes, at: 0 };
    let Some((mut op, ends)) = instruction(&mut code, big) else { return Decoded::More };
    (op.len, op.next) = (code.at as u8, start + code.at as u16);
    Decoded::Op(op, ends)
}

fn instruction<B: Bus>(code: &mut Reader, big: bool) -> Option<(Op<B>, bool)> {
    let mut o = empty(undefined::<B>);
    let (mut z, mut wide) = (if big { 2 } else { 1 }, big);
    let (mut rep, mut seg, mut lock) = (ONCE, None, false);
    let mut b;
    loop {
        b = code.byte()? as u8;
        match b {
            0x66 => z = if big { 1 } else { 2 },
            0x67 => wide = !big,
            0xF0 => lock = true,
            0xF2 => rep = WHILE_OTHER,
            0xF3 => rep = WHILE_EQUAL,
            0x26 => seg = Some(ES),
            0x2E => seg = Some(CS),
            0x36 => seg = Some(SS),
            0x3E => seg = Some(DS),
            0x64 => seg = Some(FS),
            0x65 => seg = Some(GS),
            _ => break,
        }
    }
    o.short = if wide { 0 } else { 16 };
    let two = b == 0x0F;
    if two {
        b = code.byte()? as u8;
    }
    // Size of the operands: the lowest bit of most instructions says byte or not.
    let s = if b & 1 == 0 { 0 } else { z };
    let has_operand = if two {
        matches!(b, 0x00..=0x03 | 0x20..=0x26 | 0x90..=0x9F | 0xA3..=0xA5 | 0xAB..=0xAD | 0xAF..=0xB7 | 0xBA..=0xC1)
    } else {
        matches!(b, 0x00..=0x3F if b & 7 < 4) || matches!(b, 0x62 | 0x63 | 0x69 | 0x6B | 0x80..=0x8F | 0xC0 | 0xC1 | 0xC4..=0xC7 | 0xD0..=0xD3 | 0xD8..=0xDF | 0xF6 | 0xF7 | 0xFE | 0xFF)
    };
    let at = code.at;
    let (mut m, mut g) = (false, 0);
    if has_operand {
        let modes = code.byte()? as u8;
        (g, o.reg, o.rm, m) = (modes >> 3 & 7, modes >> 3 & 7, modes & 7, modes < 0xC0);
        if m {
            address(code, &mut o, modes, wide)?;
        }
    }
    if let Some(seg) = seg {
        o.seg = seg as u8;
    }
    let near = m && o.index == 8 && o.short == 0;
    let mut ends = false;
    let run: Run<B> = if two {
        match b {
            0x00 => match g {
                0 => by_width_and_memory!(store_selector[false], z, m, []),
                1 => by_width_and_memory!(store_selector[true], z, m, []),
                2 => by_memory!(lldt[], m),
                3 => by_memory!(ltr[], m),
                4 => by_memory!(verify[false], m),
                5 => by_memory!(verify[true], m),
                _ => undefined::<B>,
            },
            0x01 => match (g, m) {
                (0, true) => store_table::<B, false>,
                (1, true) => store_table::<B, true>,
                (2, true) => if z == 2 { load_table::<B, false, 2> } else { load_table::<B, false, 1> },
                (3, true) => if z == 2 { load_table::<B, true, 2> } else { load_table::<B, true, 1> },
                (4, _) => by_width_and_memory!(smsw[], z, m, []),
                (6, _) => { ends = true; by_memory!(lmsw[], m) }
                (7, true) => invlpg::<B>,
                _ => undefined::<B>,
            },
            0x02 => by_width_and_memory!(lar[], z, m, []),
            0x03 => by_width_and_memory!(lsl[], z, m, []),
            0x06 => clts::<B>,
            0x08 | 0x09 => no_cache::<B>,
            0x20 if matches!(g, 0 | 2 | 3) => mov_from_control::<B>,
            0x22 if matches!(g, 0 | 2 | 3) => { ends = true; mov_to_control::<B> }
            0x21 => mov_debug::<B, false>,
            0x23 => mov_debug::<B, true>,
            0x24 => mov_test::<B, false>,
            0x26 => mov_test::<B, true>,
            0x80..=0x8F => {
                o.imm = Cell::new(if z == 2 { code.long()? } else { code.word()? as i16 as u32 });
                ends = true;
                conditions!(jump, b & 15, z, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15)
            }
            0x90..=0x9F => conditions!(set, b & 15, m, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15),
            0xA0 | 0xA8 => { o.reg = if b == 0xA0 { FS } else { GS } as u8; by_width!(push_seg[], z) }
            0xA1 | 0xA9 => { o.reg = if b == 0xA1 { FS } else { GS } as u8; by_width!(pop_seg[], z) }
            0xA3 | 0xAB | 0xB3 | 0xBB => {
                let k = b >> 3 & 3;
                if m {
                    match k { 0 => by_width!(@k bit_far, z, 0), 1 => by_width!(@k bit_far, z, 1), 2 => by_width!(@k bit_far, z, 2), _ => by_width!(@k bit_far, z, 3) }
                } else {
                    match k { 0 => by_width_and_memory!(bit[0], z, m, [false]), 1 => by_width_and_memory!(bit[1], z, m, [false]), 2 => by_width_and_memory!(bit[2], z, m, [false]), _ => by_width_and_memory!(bit[3], z, m, [false]) }
                }
            }
            0xBA => {
                o.imm = Cell::new(code.byte()?);
                match g { 4 => by_width_and_memory!(bit[0], z, m, [true]), 5 => by_width_and_memory!(bit[1], z, m, [true]), 6 => by_width_and_memory!(bit[2], z, m, [true]), 7 => by_width_and_memory!(bit[3], z, m, [true]), _ => undefined::<B> }
            }
            0xA4 | 0xAC => {
                o.imm = Cell::new(code.byte()?);
                if b == 0xA4 { doubles!(true, z, m, false) } else { doubles!(false, z, m, false) }
            }
            0xA5 => doubles!(true, z, m, true),
            0xAD => doubles!(false, z, m, true),
            0xAF => by_width_and_memory!(imul_reg[], z, m, [false]),
            0xB0 | 0xB1 => by_size_and_memory!(cmpxchg[], s, m),
            0xC0 | 0xC1 => by_size_and_memory!(xadd[], s, m),
            0xB2 | 0xB4 | 0xB5 if m => { o.x = match b { 0xB2 => SS, 0xB4 => FS, _ => GS } as u8; by_width!(load_pointer[], z) }
            0xB6 => if z == 2 { by_place!(mov_zero[0, 2], m, near) } else { by_place!(mov_zero[0, 1], m, near) },
            0xB7 => if z == 2 { by_place!(mov_zero[1, 2], m, near) } else { by_place!(mov_zero[1, 1], m, near) },
            0xBE => if z == 2 { by_place!(mov_sign[0, 2], m, near) } else { by_place!(mov_sign[0, 1], m, near) },
            0xBF => if z == 2 { by_place!(mov_sign[1, 2], m, near) } else { by_place!(mov_sign[1, 1], m, near) },
            0xBC => by_width_and_memory!(bit_first[], z, m, []),
            0xBD => by_width_and_memory!(bit_last[], z, m, []),
            0xC8..=0xCF => { o.reg = b & 7; bswap::<B> }
            _ => undefined::<B>,
        }
    } else {
        match b {
            0x06 | 0x0E | 0x16 | 0x1E => { o.reg = b >> 3; by_width!(push_seg[], z) }
            0x07 | 0x1F => { o.reg = b >> 3; by_width!(pop_seg[], z) }
            0x17 => { ends = true; by_width!(pop_ss[], z) }
            0x27 => daa::<B>,
            0x2F => das::<B>,
            0x37 => aaa::<B>,
            0x3F => aas::<B>,
            0x00..=0x3F => {
                let k = b >> 3;
                match b & 7 {
                    0 | 1 => alu_table!(alu_rm_reg, k, s, m, near, 0 1 2 3 4 5 6 7),
                    2 | 3 => alu_table!(alu_reg_rm, k, s, m, near, 0 1 2 3 4 5 6 7),
                    _ => { o.imm = Cell::new(code.number(s)?); alu_table!(alu_rm_imm, k, s, false, false, 0 1 2 3 4 5 6 7) }
                }
            }
            0x40..=0x47 => { o.rm = b & 7; by_size_and_memory!(inc[], z, false) }
            0x48..=0x4F => { o.rm = b & 7; by_size_and_memory!(dec[], z, false) }
            0x50..=0x57 => { o.reg = b & 7; by_width!(push_reg[], z) }
            0x58..=0x5F => { o.reg = b & 7; by_width!(pop_reg[], z) }
            0x60 => by_width!(pusha[], z),
            0x61 => by_width!(popa[], z),
            0x62 if m => by_width!(bound[], z),
            0x63 => by_memory!(arpl[], m),
            0x68 => { o.imm = Cell::new(code.number(z)?); by_width!(push_imm[], z) }
            0x6A => { o.imm = Cell::new(code.signed_byte()?); by_width!(push_imm[], z) }
            0x69 | 0x6B => {
                o.imm = Cell::new(if b == 0x6B { code.signed_byte()? } else if z == 2 { code.long()? } else { alu::signed::<1>(code.word()?) });
                by_width_and_memory!(imul_reg[], z, m, [true])
            }
            0x6C | 0x6D => { o.x = rep; ends = true; by_size!(string[INS], s) }
            0x6E | 0x6F => { o.x = rep; ends = true; by_size!(string[OUTS], s) }
            0x70..=0x7F => { o.imm = Cell::new(code.signed_byte()?); ends = true; conditions!(jump, b & 15, z, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15) }
            0x80..=0x83 => {
                o.imm = Cell::new(if b == 0x83 { let v = code.signed_byte()?; if z == 2 { v } else { v & 0xFFFF } } else { code.number(s)? });
                alu_table!(alu_rm_imm, g, s, m, near, 0 1 2 3 4 5 6 7)
            }
            0x84 | 0x85 => by_size_and_memory!(test_reg[], s, m),
            0x86 | 0x87 => by_size_and_memory!(xchg[], s, m),
            0x88 | 0x89 => by_size_and_place!(mov_rm_reg[], s, m, near),
            0x8A | 0x8B => by_size_and_place!(mov_reg_rm[], s, m, near),
            0x8C if g < 6 => by_width_and_memory!(mov_rm_seg[], z, m, []),
            0x8D if m => by_size!(lea[], z),
            0x8E if g == 2 => { ends = true; by_memory!(mov_ss_rm[], m) }
            0x8E if g < 6 && g != 1 => by_memory!(mov_seg_rm[], m),
            0x8F if g == 0 => if m { by_width!(pop_mem[], z) } else { o.reg = o.rm; by_width!(pop_reg[], z) },
            0x90 => nop::<B>,
            0x91..=0x97 => { o.rm = b & 7; by_size_and_memory!(xchg[], z, false) }
            0x98 => by_width!(widen[], z),
            0x99 => by_width!(widen_twice[], z),
            0x9A | 0xEA => {
                (o.imm, o.disp) = (Cell::new(code.number(z)?), Cell::new(code.word()?));
                ends = true;
                if b == 0x9A { by_width!(call_far[], z) } else { by_width!(jump_far[], z) }
            }
            0x9B => wait::<B>,
            0x9C => by_width!(push_flags[], z),
            0x9D => { ends = true; by_width!(pop_flags[], z) }
            0x9E => sahf::<B>,
            0x9F => lahf::<B>,
            0xA0..=0xA3 => {
                o.disp = Cell::new(if wide { code.long()? } else { code.word()? });
                if b < 0xA2 { by_size_and_memory!(mov_reg_rm[], s, true) } else { by_size_and_memory!(mov_rm_reg[], s, true) }
            }
            0xA4..=0xA7 | 0xAA..=0xAF => {
                (o.x, ends) = (rep, true);
                match b & 0xFE {
                    0xA4 => by_size!(string[MOVS], s),
                    0xA6 => by_size!(string[CMPS], s),
                    0xAA => by_size!(string[STOS], s),
                    0xAC => by_size!(string[LODS], s),
                    _ => by_size!(string[SCAS], s),
                }
            }
            0xA8 | 0xA9 => { o.imm = Cell::new(code.number(s)?); by_size_and_memory!(test_imm[], s, false) }
            0xB0..=0xB7 => { (o.rm, o.imm) = (b & 7, Cell::new(code.byte()?)); mov_imm::<B, 0, REG> }
            0xB8..=0xBF => { (o.rm, o.imm) = (b & 7, Cell::new(code.number(z)?)); by_size_and_memory!(mov_imm[], z, false) }
            0xC0 | 0xC1 => { o.imm = Cell::new(code.byte()?); shifts!(g, s, m, false, 0 1 2 3 4 5 6 7) }
            0xD0 | 0xD1 => { o.imm = Cell::new(1); shifts!(g, s, m, false, 0 1 2 3 4 5 6 7) }
            0xD2 | 0xD3 => shifts!(g, s, m, true, 0 1 2 3 4 5 6 7),
            0xC2 => { o.imm = Cell::new(code.word()?); ends = true; by_width!(ret[], z) }
            0xC3 => { ends = true; by_width!(ret[], z) }
            0xC4 | 0xC5 if m => { o.x = if b == 0xC4 { ES } else { DS } as u8; by_width!(load_pointer[], z) }
            0xC6 | 0xC7 if g == 0 => { o.imm = Cell::new(code.number(s)?); by_size_and_place!(mov_imm[], s, m, near) }
            0xC8 => { o.imm = Cell::new(code.word()? | code.byte()? << 16); by_width!(enter[], z) }
            0xC9 => by_width!(leave[], z),
            0xCA => { o.imm = Cell::new(code.word()?); ends = true; by_width!(return_far[], z) }
            0xCB => { ends = true; by_width!(return_far[], z) }
            0xCC => { (o.imm, ends) = (Cell::new(3), true); software_interrupt::<B, true> }
            0xCD => { (o.imm, ends) = (Cell::new(code.byte()?), true); software_interrupt::<B, false> }
            0xCE => { ends = true; into::<B> }
            0xCF => { ends = true; by_width!(interrupt_return[], z) }
            0xD4 => { o.imm = Cell::new(code.byte()?); aam::<B> }
            0xD5 => { o.imm = Cell::new(code.byte()?); aad::<B> }
            0xD6 => carry_to_al::<B>,
            0xD7 => xlat::<B>,
            0xD8..=0xDF => {
                // The instruction itself, for whoever asks what the last one was; and its size.
                (o.x, o.imm) = (b & 7 | if z == 2 { 0x80 } else { 0 }, Cell::new(code.bytes[at] as u32));
                match b & 7 {
                    _ if !m => fpu_register::<B>,
                    0 => fpu_memory::<B, 0>,
                    1 => fpu_memory::<B, 1>,
                    2 => fpu_memory::<B, 2>,
                    3 => fpu_memory::<B, 3>,
                    4 => fpu_memory::<B, 4>,
                    5 => fpu_memory::<B, 5>,
                    6 => fpu_memory::<B, 6>,
                    _ => fpu_memory::<B, 7>,
                }
            }
            0xE0..=0xE3 => {
                (o.imm, ends) = (Cell::new(code.signed_byte()?), true);
                match b & 3 { 0 => by_width!(@k count_down, z, 0), 1 => by_width!(@k count_down, z, 1), 2 => by_width!(@k count_down, z, 2), _ => by_width!(@k count_down, z, 3) }
            }
            0xE4 | 0xE5 => { o.imm = Cell::new(code.byte()?); match s { 0 => input::<B, 0, true>, 1 => input::<B, 1, true>, _ => input::<B, 2, true> } }
            0xEC | 0xED => match s { 0 => input::<B, 0, false>, 1 => input::<B, 1, false>, _ => input::<B, 2, false> },
            0xE6 | 0xE7 => { (o.imm, ends) = (Cell::new(code.byte()?), true); match s { 0 => output::<B, 0, true>, 1 => output::<B, 1, true>, _ => output::<B, 2, true> } }
            0xEE | 0xEF => { ends = true; match s { 0 => output::<B, 0, false>, 1 => output::<B, 1, false>, _ => output::<B, 2, false> } }
            0xE8 | 0xE9 => {
                (o.imm, ends) = (Cell::new(if z == 2 { code.long()? } else { alu::signed::<1>(code.word()?) }), true);
                if b == 0xE8 { by_width!(call[], z) } else { by_width!(jump_to[], z) }
            }
            0xEB => { (o.imm, ends) = (Cell::new(code.signed_byte()?), true); by_width!(jump_to[], z) }
            0xF1 => { ends = true; trap::<B> }
            0xF4 => { ends = true; halt::<B> }
            0xF5 => turn_carry::<B>,
            0xF8 => clear_carry::<B>,
            0xF9 => set_carry::<B>,
            0xFA => { ends = true; cli::<B> }
            0xFB => { ends = true; sti::<B> }
            0xFC => up::<B>,
            0xFD => down::<B>,
            0xF6 | 0xF7 => match g {
                0 | 1 => { o.imm = Cell::new(code.number(s)?); by_size_and_place!(test_imm[], s, m, near) }
                2 => by_size_and_memory!(not[], s, m),
                3 => by_size_and_memory!(neg[], s, m),
                4 => by_size_and_memory!(mul[], s, m),
                5 => by_size_and_memory!(imul[], s, m),
                6 => by_size_and_memory!(div[], s, m),
                _ => by_size_and_memory!(idiv[], s, m),
            },
            0xFE | 0xFF => match (g, m) {
                (0, _) => by_size_and_place!(inc[], s, m, near),
                (1, _) => by_size_and_place!(dec[], s, m, near),
                _ if b == 0xFE => undefined::<B>,
                (2, _) => { ends = true; by_width_and_memory!(call_rm[], z, m, []) }
                (4, _) => { ends = true; by_width_and_memory!(jump_rm[], z, m, []) }
                (3, true) => { ends = true; by_width!(call_far_mem[], z) }
                (5, true) => { ends = true; by_width!(jump_far_mem[], z) }
                (6, true) => by_width!(push_mem[], z),
                (6, false) => { o.reg = o.rm; by_width!(push_reg[], z) }
                _ => undefined::<B>,
            },
            _ => undefined::<B>,
        }
    };
    // Only what reads, changes and writes memory may lock the bus.
    let lockable = m
        && if two {
            matches!(b, 0xAB | 0xB3 | 0xBB | 0xB0 | 0xB1 | 0xC0 | 0xC1) || b == 0xBA && g > 4
        } else {
            matches!(b, 0x00..=0x37 if b & 7 < 2) || matches!(b, 0x80..=0x83) && g != alu::CMP || matches!(b, 0x86 | 0x87) || matches!(b, 0xF6 | 0xF7) && matches!(g, 2 | 3) || matches!(b, 0xFE | 0xFF) && g < 2
        };
    let bad = lock && !lockable || run as usize == undefined::<B> as Run<B> as usize;
    o.run = Cell::new(if bad { undefined::<B> } else { run });
    // The long form of PUSH: `reg` isn't which of its group it is any more.
    let b = if !two && b == 0xFF && g == 6 && !m { 0x50 | o.reg } else { b };
    o.code = Cell::new(if bad { 0 } else { crate::translate::code(b, two, z == 2, m) });
    Some((o, ends || bad))
}

/// Where the operand in memory is.
fn address<B: Bus>(code: &mut Reader, o: &mut Op<B>, modes: u8, wide: bool) -> Option<()> {
    let (kind, rm) = (modes >> 6, modes & 7);
    if wide {
        let mut base = rm;
        if rm == 4 {
            let sib = code.byte()? as u8;
            base = sib & 7;
            if sib >> 3 & 7 != 4 {
                (o.index, o.scale) = (sib >> 3 & 7, sib >> 6);
            }
        }
        if base == 5 && kind == 0 {
            o.disp = Cell::new(code.long()?);
        } else {
            o.base = base;
            if base == 4 || base == 5 {
                o.seg = SS as u8;
            }
        }
    } else {
        const NONE: u8 = 8;
        let (base, index, stack) = [(3, 6, false), (3, 7, false), (5, 6, true), (5, 7, true), (6, NONE, false), (7, NONE, false), (5, NONE, true), (3, NONE, false)][rm as usize];
        if kind == 0 && rm == 6 {
            o.disp = Cell::new(code.word()?);
        } else {
            (o.base, o.index) = (base, index);
            if stack {
                o.seg = SS as u8;
            }
        }
    }
    match kind {
        1 => o.disp = Cell::new(code.signed_byte()?),
        2 => o.disp = Cell::new(if wide { code.long()? } else { code.word()? }),
        _ => {}
    }
    Some(())
}
