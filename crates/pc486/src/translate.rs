//! Makes ARM code of a block that was decoded, exactly as `ops.rs` does it. What isn't here is run by its function there, from within the code.
//!
//! The eight registers are in registers for as long as blocks go on to one another. Flags are only worked out where somebody might see them:
//! until then it is noted what they come from ([`State`]). Everything that goes wrong is done again, or to the end, by the interpreter.

use alloc::vec::Vec;
use core::mem::{offset_of, size_of};

use luneo_beam_jit::{Asm, Cond, Label, Reg, Shift, Size::*, ZR};

use crate::blocks::{Blocks, Op, Run};
use crate::flags::{DF, Flags, IF};
use crate::memory::{self, Entry, WRITE};
use crate::segments::{CS, ES, SS, Segment};
use crate::strings::{LODS, MOVS, ONCE, STOS};
use crate::{Bus, Cpu, Planes, native};

/// How code comes back; see `native.rs`.
pub(crate) const RUN: u64 = 0;
pub(crate) const PLAIN: u64 = 1;
pub(crate) const FOLLOW: u64 = 2;
pub(crate) const DONE: u64 = 3;
pub(crate) const FAULT: u64 = 4;

/// Numbers of eight bytes that a way out has: the linear address of the next block, and above it the stamp of when that was true; the place
/// of the address of its code.
pub(crate) const WAY: usize = 2;

/// Room on the stack: twelve registers, and what has to outlive a call.
const FRAME: u32 = 128;
const KEPT: isize = 96;

const CPU: Reg = Reg(27);
const MEM: Reg = Reg(28);
/// The part of the table of pages for who runs now.
const PAGES: Reg = Reg(29);

/// The operands and the result that flags come from.
const FA: Reg = Reg(13);
const FB: Reg = Reg(14);
const FR: Reg = Reg(15);
/// Between two blocks: how the flags come from those three ([`held`]); 0: they are in `Cpu::flags`.
const FK: Reg = Reg(18);
/// Where a call goes, while its way back is stored.
const TO: Reg = Reg(6);
/// An offset in a segment; what is loaded and stored. Everything else up to 12, 16 and 17 is free at any time.
const AT: Reg = Reg(0);
const VALUE: Reg = Reg(10);

macro_rules! field {
    ($($f:tt)*) => { offset_of!(Cpu<B>, $($f)*) };
}

const fn guest(n: u8) -> Reg {
    Reg(19 + (n & 7))
}

/// A number that flags come from.
#[derive(Clone, Copy, PartialEq)]
enum V {
    Guest(u8),
    Temp(Reg),
    Num(u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Add,
    Sub,
    Logic,
}

/// Where the flags are.
#[derive(Clone, Copy, PartialEq)]
enum State {
    /// In `Cpu::flags`.
    Memory,
    /// As the block before has left them: FK says how.
    Held,
    /// Nobody will ask before they are set again.
    Dead,
    /// To be worked out. `keeps`: the carry isn't of this, and in `Cpu::flags`. Of Logic only `r` counts; without `r` it is a - b.
    From { kind: Kind, size: u8, a: V, b: V, r: Option<V>, keeps: bool },
}

/// For FK.
const fn held(kind: Kind, size: u8, result: bool, keeps: bool) -> usize {
    1 | (kind as usize) << 1 | (size as usize) << 3 | (result as usize) << 5 | (keeps as usize) << 6
}
const HELD: usize = 128;

/// What an instruction is.
#[derive(Clone, Copy, PartialEq)]
enum What {
    /// Operand in memory or register; the other one.
    AluRmReg(u8),
    AluRegRm(u8),
    AluRmImm(u8),
    TestReg,
    TestImm,
    MovRmReg,
    MovRegRm,
    MovImm,
    /// From this size.
    MovZero(u8),
    MovSign(u8),
    Lea,
    Inc,
    Dec,
    Not,
    Neg,
    /// SHL, SHR, SAR by a number (4, 5, 7).
    Shift(u8),
    ShiftDouble(bool),
    ImulReg,
    ImulImm,
    Mul(bool),
    XchgReg,
    Push,
    PushImm,
    Pop,
    Widen,
    WidenTwice,
    SetIf(u8),
    /// By CL.
    ShiftBy(u8),
    /// ROL, ROR, RCL, RCR (0 to 3) by one.
    Turn(u8),
    /// AL, AX times the operand; signed.
    MulSmall(bool),
    PushMem,
    PopMem,
    PushSeg,
    PopSeg,
    /// From and to a segment register.
    MovRmSeg,
    MovSegRm,
    LoadPointer,
    Enter,
    Leave,
    Xlat,
    /// Of the carry: 0, 1, the other one (2). Of the direction: 3 up, 4 down.
    Flag(u8),
    Nop,
    JumpIf(u8),
    Jump,
    JumpRm,
    Call,
    CallRm,
    Ret,
    /// To another segment: a call or a jump, its operand in memory or not.
    Far { call: bool },
    RetFar,
    /// LOOP; JCXZ.
    Loop(bool),
    Cli,
    /// One MOVS, STOS or LODS.
    Once(u8),
    /// Of a block without a jump.
    End,
    /// Its function does it.
    Other,
}
use What::*;

/// Bits of `Flags::kept`.
const DIRECTION: u8 = DF.trailing_zeros() as u8;
const INTERRUPTS: u8 = IF.trailing_zeros() as u8;

/// Of `Op::code`: what `decode` saw. 0: nothing that is known here.
pub(crate) const fn code(b: u8, two: bool, long: bool, memory: bool) -> u16 {
    b as u16 | (two as u16) << 8 | (long as u16) << 9 | (memory as u16) << 10 | 1 << 15
}
pub(crate) const END: u16 = 1 << 14;

struct Insn {
    what: What,
    size: u8,
    memory: bool,
}

fn look<B: Bus>(o: &Op<B>) -> Insn {
    let code = o.code.get();
    let (b, two, long, m) = (code as u8, code >> 8 & 1 != 0, code >> 9 & 1 != 0, code >> 10 & 1 != 0);
    let z = if long { 2 } else { 1 };
    let s = if b & 1 == 0 { 0 } else { z };
    let of = |what, size, memory| Insn { what, size, memory };
    if code == END {
        return of(End, 2, false);
    }
    if code == 0 {
        return of(Other, 2, false);
    }
    if two {
        return match b {
            0x80..=0x8F => of(JumpIf(b & 15), z, false),
            0xA0 | 0xA8 if z == 1 => of(PushSeg, z, false),
            0xA1 | 0xA9 => of(PopSeg, z, false),
            0xB4 | 0xB5 => of(LoadPointer, z, true),
            0x90..=0x9F => of(SetIf(b & 15), 0, m),
            0xA4 | 0xAC if !m && z == 2 && !o.loose.get() && o.imm.get() & 31 != 0 => of(ShiftDouble(b == 0xA4), 2, false),
            0xAF => of(ImulReg, z, m),
            0xB6 | 0xB7 => of(MovZero(b & 1), z, m),
            0xBE | 0xBF => of(MovSign(b & 1), z, m),
            _ => of(Other, z, m),
        };
    }
    let fixed = |least: u32| !o.loose.get() && o.imm.get() & 31 >= least;
    match b {
        0x06 | 0x0E | 0x16 | 0x1E if z == 1 => of(PushSeg, z, false),
        0x07 | 0x1F => of(PopSeg, z, false),
        0x06 | 0x0E | 0x16 | 0x1E | 0x17 | 0x27 | 0x2F | 0x37 | 0x3F => of(Other, z, false),
        0x00..=0x3F if b & 7 < 2 => of(AluRmReg(b >> 3), s, m),
        0x00..=0x3F if b & 7 < 4 => of(AluRegRm(b >> 3), s, m),
        0x00..=0x3F if b & 7 < 6 => of(AluRmImm(b >> 3), s, false),
        0x40..=0x47 => of(Inc, z, false),
        0x48..=0x4F => of(Dec, z, false),
        0x50..=0x57 => of(Push, z, false),
        0x58..=0x5F => of(Pop, z, false),
        0x68 | 0x6A => of(PushImm, z, false),
        0x69 | 0x6B => of(ImulImm, z, m),
        0x70..=0x7F => of(JumpIf(b & 15), z, false),
        0x80..=0x83 => of(AluRmImm(o.reg), s, m),
        0x84 | 0x85 => of(TestReg, s, m),
        0x86 | 0x87 if !m => of(XchgReg, s, false),
        0x88 | 0x89 => of(MovRmReg, s, m),
        0x8A | 0x8B => of(MovRegRm, s, m),
        0x8D => of(Lea, z, true),
        0x8C => of(MovRmSeg, z, m),
        0x8E if o.reg != SS as u8 => of(MovSegRm, 1, m),
        0x8F if !m => of(Pop, z, false),
        0x8F if o.base != 4 => of(PopMem, z, true),
        0x90 => of(Nop, z, false),
        0x91..=0x97 => of(XchgReg, z, false),
        0x98 => of(Widen, z, false),
        0x99 => of(WidenTwice, z, false),
        0xA0 | 0xA1 => of(MovRegRm, s, true),
        0xA2 | 0xA3 => of(MovRmReg, s, true),
        0xA8 | 0xA9 => of(TestImm, s, false),
        0xB0..=0xB7 => of(MovImm, 0, false),
        0xB8..=0xBF => of(MovImm, z, false),
        0xA4 | 0xA5 | 0xAA..=0xAD if o.x == ONCE => of(Once(match b & 0xFE { 0xA4 => MOVS, 0xAA => STOS, _ => LODS }), s, false),
        0xC0 | 0xC1 | 0xD0 | 0xD1 if matches!(o.reg, 4 | 5 | 7) && fixed(1) => of(Shift(o.reg), s, m),
        0xC0 | 0xC1 | 0xD0 | 0xD1 if o.reg < 2 && fixed(1) || o.reg < 4 && fixed(1) && o.imm.get() & 31 == 1 => of(Turn(o.reg), s, m),
        0xD2 | 0xD3 if matches!(o.reg, 4 | 5 | 7) && !m => of(ShiftBy(o.reg), s, false),
        0xC4 | 0xC5 => of(LoadPointer, z, true),
        0xC8 if !o.loose.get() && o.imm.get() >> 16 & 31 == 0 => of(Enter, z, false),
        0xC9 => of(Leave, z, false),
        0x9A if z == 1 => of(Far { call: true }, z, false),
        0xEA if z == 1 => of(Far { call: false }, z, false),
        0xCA | 0xCB => of(RetFar, z, false),
        0xD7 => of(Xlat, 0, true),
        0xE2 | 0xE3 => of(Loop(b == 0xE3), z, false),
        0xF8 | 0xF9 => of(Flag(b & 1), z, false),
        0xF5 => of(Flag(2), z, false),
        0xFC | 0xFD => of(Flag(3 + (b & 1)), z, false),
        0xFA => of(Cli, z, false),
        0xC2 | 0xC3 => of(Ret, z, false),
        0xC6 | 0xC7 => of(MovImm, s, m),
        0xE8 => of(Call, z, false),
        0xE9 | 0xEB => of(Jump, z, false),
        0xF6 | 0xF7 => match o.reg {
            0 | 1 => of(TestImm, s, m),
            2 => of(Not, s, m),
            3 => of(Neg, s, m),
            4 | 5 if s == 2 => of(Mul(o.reg == 5), 2, m),
            4 | 5 => of(MulSmall(o.reg == 5), s, m),
            _ => of(Other, s, m),
        },
        0xFE | 0xFF => match o.reg {
            0 => of(Inc, s, m),
            1 => of(Dec, s, m),
            2 if b == 0xFF => of(CallRm, z, m),
            4 if b == 0xFF => of(JumpRm, z, m),
            3 | 5 if b == 0xFF && z == 1 && m => of(Far { call: o.reg == 3 }, z, true),
            6 if b == 0xFF && m => of(PushMem, z, true),
            _ => of(Other, s, m),
        },
        _ => of(Other, z, m),
    }
}

/// Whether the ARM's flags after a comparison tell this condition.
fn can_compare(state: State, c: u8) -> bool {
    let State::From { kind, keeps, .. } = state else { return false };
    match c >> 1 {
        5 => false,
        1 | 3 => !keeps && kind != Kind::Add,
        _ => true,
    }
}

impl Insn {
    /// Somebody else than the code may see the flags as they are before it, or it needs them.
    fn needs_flags(&self) -> bool {
        self.memory && self.what != Lea || matches!(self.what, AluRmReg(2 | 3) | AluRegRm(2 | 3) | AluRmImm(2 | 3) | Inc | Dec | Push | PushImm | Pop | SetIf(_) | JumpIf(_) | Jump | JumpRm | Call | CallRm | Ret | Far { .. } | RetFar | End | Other
            | ShiftBy(_) | Turn(_) | PushSeg | PopSeg | MovRmSeg | MovSegRm | Enter | Leave | Flag(_) | Loop(_) | Cli | Once(_))
    }

    /// All of them are others after it.
    fn sets_flags(&self) -> bool {
        matches!(self.what, AluRmReg(_) | AluRegRm(_) | AluRmImm(_) | TestReg | TestImm | Neg | Shift(_) | ShiftDouble(_) | ImulReg | ImulImm | Mul(_) | MulSmall(_))
    }

    fn ends(&self) -> bool {
        matches!(self.what, JumpIf(_) | Jump | JumpRm | Call | CallRm | Ret | Far { .. } | RetFar | End | Loop(_) | Cli | Once(_))
    }
}

/// What is put behind the code, as it is seldom needed.
struct Cold {
    from: Label,
    back: Label,
    state: State,
    op: usize,
    /// Its size, and more by what it is.
    size: u8,
    job: Job,
}

/// A place to write to that the table doesn't have: perhaps it is in a page with code, but beside it.
struct Seek {
    from: Label,
    found: Label,
    other: Label,
    seg: u8,
    size: u8,
}

#[derive(Clone, Copy)]
enum Job {
    /// To VALUE.
    Load(u8),
    /// VALUE. `push`: the stack pointer is still to be set.
    Store { seg: u8, push: bool },
    /// The whole instruction, by its function.
    Whole,
    /// It is the last one and doesn't work, or isn't known here: the interpreter does it.
    Fail,
    /// Nothing is known about the next block yet, or somebody has to look around.
    Follow,
}

/// Where a block goes on.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// In the same page of `mem`: by a jump that `native::go_on` puts there. It stays right whatever happens to pages and addresses.
    Near,
    /// Always to the same address, as long as the block begins at the same one.
    Fixed,
    Any,
}

pub(crate) struct Made {
    /// In words: where the code begins when it is called for the block, and when another block goes on to it.
    pub entry: usize,
    pub chained: usize,
}

/// Addresses of what all code has in common.
#[derive(Clone, Copy, Default)]
pub(crate) struct Places {
    /// The way in; the way out; what is there instead of a block whose code is gone; [`Seek`]'s part.
    pub enter: usize,
    pub out: usize,
    pub gone: usize,
    pub beside: usize,
    pub planes: usize,
    /// Brings the flags that FK tells of to `Cpu::flags`.
    pub flags: usize,
    /// `Cpu::flat` now.
    pub flat: u32,
    /// A [`WAY`] for each number of [`JUMPS`]: for jumps that don't always go to the same place.
    pub jumps: usize,
    /// Only for this block: a [`WAY`] for each of two ways out.
    pub exits: usize,
    /// Where its code will be, and what it is made of in `Cpu::mem`.
    pub here: usize,
    pub place: u32,
}

/// A power of 2.
pub(crate) const JUMPS: usize = 1 << 11;

/// An instruction that its function does, and one that does nothing: what `native::whole` calls.
pub(crate) type Pair<B> = [Op<B>; 2];

pub(crate) struct Translator {
    a: Asm,
    state: State,
    cold: Vec<Cold>,
    seeks: Vec<Seek>,
    /// Where the next way out has its [`WAY`].
    exits: usize,
    at: Places,
    /// `Cpu::flat` when this was made.
    flat: u32,
}

impl Default for Translator {
    fn default() -> Self {
        Self { a: Asm::default(), state: State::Memory, cold: Vec::new(), seeks: Vec::new(), exits: 0, at: Places::default(), flat: 0 }
    }
}

const RESULT: usize = offset_of!(Flags, result);
const CARRY: usize = offset_of!(Flags, carry);
const OVERFLOW: usize = offset_of!(Flags, overflow);
const ADJUST: usize = offset_of!(Flags, adjust);

/// Everything that code of all blocks has in common, as places in it: the first six of [`Places`]. `code`: the bits of `Blocks::code`.
pub(crate) fn frame<B: Bus>(t: &mut Translator, at: usize, code: usize) -> [usize; 6] {
    t.a.clear();
    let table = t.a.label();
    // First, as the rest needs it.
    let flags = t.a.len();
    t.a.adr(Reg(16), table);
    t.a.add_by(X, Reg(16), Reg(16), FK, Shift::Lsl(2));
    t.a.br(Reg(16));
    let mut ways = [None; HELD];
    for kind in [Kind::Add, Kind::Sub, Kind::Logic] {
        for (size, more) in (0..3).flat_map(|size| (0..4).map(move |more| (size, more))) {
            let (result, keeps) = (more & 1 != 0, more & 2 != 0);
            let label = t.a.label();
            t.a.place(label);
            t.work_out::<B>(State::From { kind, size, a: V::Temp(FA), b: V::Temp(FB), r: result.then_some(V::Temp(FR)), keeps });
            t.a.ret();
            ways[held(kind, size, result, keeps)] = Some(label);
        }
    }
    t.a.place(table);
    for way in ways {
        match way {
            Some(way) => t.a.b(way),
            None => t.a.ret(),
        }
    }
    let a = &mut t.a;
    let enter = a.len();
    a.sub_num(X, ZR, ZR, FRAME);
    let saved = |i: u8| (Reg(19 + 2 * i), Reg(20 + 2 * i), 16 * i as isize);
    for (x, y, at) in (0..6).map(saved) {
        a.stp(X, x, y, ZR, at);
    }
    a.mov(X, CPU, Reg(0));
    a.mov(X, MEM, Reg(2));
    a.mov(X, PAGES, Reg(3));
    registers::<B>(a, true);
    a.mov_num(W, FK, 0);
    a.br(Reg(1));
    // As if the other block had found nobody: register 9 is still from there.
    let gone = a.len();
    a.mov(X, Reg(0), Reg(9));
    a.mov_num(X, Reg(1), FOLLOW);
    let out = a.len();
    a.mov(X, Reg(9), Reg(0));
    a.mov(X, Reg(10), Reg(1));
    a.mov_num(X, Reg(16), (at + 4 * flags) as u64);
    a.blr(Reg(16));
    a.mov(X, Reg(0), Reg(9));
    a.mov(X, Reg(1), Reg(10));
    registers::<B>(a, false);
    for (x, y, at) in (0..6).map(saved) {
        a.ldp(X, x, y, ZR, at);
    }
    a.add_num(X, ZR, ZR, FRAME);
    a.ret();
    let beside = a.len();
    beside_code::<B>(a, code);
    let planes = a.len();
    planes_code::<B>(a);
    [enter, out, gone, beside, planes, flags]
}

/// As [`beside_code`], but writes VALUE itself, to where `Cpu::planes` is. Changes 1 to 5, 9, 11, 16 and 17.
fn planes_code<B: Bus>(a: &mut Asm) {
    let (x, p) = (|n| Reg(n), field!(planes));
    let no = a.label();
    a.ldr(2, x(2), x(12), offset_of!(Segment, writable));
    a.ldr(2, x(3), x(12), offset_of!(Segment, base));
    a.cmp(W, AT, x(2));
    a.b_if(Cond::Hs, no);
    a.add(W, x(1), AT, x(3));
    a.ldr(2, x(2), CPU, p + offset_of!(Planes, first));
    a.ldr(2, x(3), CPU, p + offset_of!(Planes, len));
    a.sub(W, x(2), x(1), x(2));
    a.add(X, x(4), x(2), x(11));
    a.cmp(X, x(4), x(3));
    a.b_if(Cond::Hi, no);
    a.ldr(2, x(5), CPU, p + offset_of!(Planes, wait));
    a.lsr_num(W, x(4), x(11), 2);
    a.lsl(X, x(5), x(5), x(4));
    a.ldr(3, x(4), CPU, field!(count));
    a.add(X, x(4), x(4), x(5));
    a.str(3, x(4), CPU, field!(count));
    a.mov_num(W, x(4), 1);
    a.str(0, x(4), CPU, field!(touched));
    a.ldr(2, x(5), CPU, p + offset_of!(Planes, to));
    a.ldr(2, x(16), CPU, p + offset_of!(Planes, mask));
    a.add_by(X, x(5), x(5), x(2), Shift::Lsl(2));
    a.add(X, x(5), x(5), MEM);
    a.mov(W, x(4), VALUE);
    a.mov_num(W, x(17), 0x0101_0101);
    let each = a.label();
    a.place(each);
    a.ubfx(W, x(3), x(4), 0, 8);
    a.mul(W, x(3), x(3), x(17));
    a.ldr(2, x(2), x(5), 0);
    a.eor(W, x(3), x(3), x(2));
    a.and(W, x(3), x(3), x(16));
    a.eor(W, x(2), x(2), x(3));
    a.str(2, x(2), x(5), 0);
    a.add_num(X, x(5), x(5), 4);
    a.lsr_num(W, x(4), x(4), 8);
    a.sub_num(W, x(11), x(11), 1);
    a.cbnz(W, x(11), each);
    a.mov_num(X, x(9), 0);
    a.ret();
    a.place(no);
    a.mov_num(W, x(9), 1);
    a.ret();
}

/// Register 12: a segment; AT: an offset in it; 11: how many bytes, 17: the same as bits. Register 9 is 0 afterwards if they can simply be
/// written and nothing was decoded from them, and register 1 is their place. Changes 1 to 5, 9 and 16.
fn beside_code<B: Bus>(a: &mut Asm, code: usize) {
    let x = |n| Reg(n);
    let no = a.label();
    a.ldr(2, x(2), x(12), offset_of!(Segment, writable));
    a.ldr(2, x(3), x(12), offset_of!(Segment, base));
    a.cmp(W, AT, x(2));
    a.b_if(Cond::Hs, no);
    a.add(W, x(1), AT, x(3));
    // `PLAIN + user / 2` of the table.
    a.ldr(3, x(4), CPU, field!(user));
    a.mov_num(X, x(5), (field!(tlb) + memory::PLAIN * size_of::<Entry>()) as u64);
    a.add(X, x(5), x(5), CPU);
    a.add_by(X, x(5), x(5), x(4), Shift::Lsl(2));
    a.ubfx(W, x(3), x(1), 12, 8);
    a.add_by(X, x(5), x(5), x(3), Shift::Lsl(3));
    a.ldr(3, x(4), x(5), 0);
    a.add(W, x(5), x(1), x(11));
    a.sub_num(W, x(5), x(5), 1);
    a.and_ones(x(5), x(5), 12, 20);
    a.cmp(W, x(5), x(4));
    a.b_if(Cond::Ne, no);
    a.add_by(X, x(1), x(1), x(4), Shift::Lsr(32));
    a.mov(W, x(1), x(1));
    // All in one word of 64 bits.
    a.and_ones(x(2), x(1), 0, 6);
    a.add(W, x(2), x(2), x(11));
    a.cmp_num(W, x(2), 64);
    a.b_if(Cond::Hi, no);
    a.mov_num(X, x(3), code as u64);
    a.lsr_num(W, x(2), x(1), 6);
    a.lsl_num(W, x(2), x(2), 3);
    a.ldr_at(3, x(3), x(3), x(2));
    a.lsr(X, x(3), x(3), x(1));
    a.and(X, x(9), x(3), x(17));
    a.ret();
    a.place(no);
    a.mov_num(W, x(9), 1);
    a.ret();
}

fn registers<B: Bus>(a: &mut Asm, load: bool) {
    for i in (0..8).step_by(2) {
        let at = (field!(r) + 4 * i as usize) as isize;
        if load { a.ldp(W, guest(i), guest(i + 1), CPU, at) } else { a.stp(W, guest(i), guest(i + 1), CPU, at) }
    }
}

const fn bits(size: u8) -> u8 {
    8 << size
}

impl Translator {
    pub fn asm(&mut self) -> &mut Asm {
        &mut self.a
    }

    /// `ops`: with the one behind the last. `plain`: what the first one's function is.
    pub fn block<B: Bus>(&mut self, ops: &[Op<B>], plain: Run<B>, pairs: &mut Vec<Pair<B>>, number: u32, places: Places) -> Made {
        self.a.clear();
        self.cold.clear();
        self.seeks.clear();
        self.exits = places.exits;
        self.at = places;
        let at = places.here;
        self.flat = places.flat;
        self.state = State::Held;
        let insns: Vec<Insn> = ops.iter().map(look).collect();
        let count = insns.iter().zip(ops).position(|(i, o)| i.ends() || o.ends).unwrap_or(ops.len() - 1);
        // The end of a block without a jump isn't an instruction.
        let counted = count + (insns[count].what != End) as usize;
        let chained = self.a.len();
        // Whether it is time to stop is looked at here, once for all who come. The first instruction becomes a jump when the block is given up.
        let stop = self.a.label();
        self.a.ldr(3, Reg(2), CPU, field!(count));
        self.a.ldr(3, Reg(3), CPU, field!(chain));
        self.a.cmp(X, Reg(2), Reg(3));
        self.a.b_if(Cond::Hs, stop);
        self.a.mov_num(W, Reg(1), number as u64);
        self.a.add_num(X, Reg(2), Reg(2), counted as u32);
        self.a.str(2, Reg(1), CPU, field!(blocks) + offset_of!(Blocks<B>, current));
        self.a.str(3, Reg(2), CPU, field!(count));
        let entry = self.a.len();
        for k in 0..=count {
            let needed = insns[k + 1..=count].iter().find(|i| i.needs_flags() || i.sets_flags()).is_none_or(|i| i.needs_flags());
            if !self.one(ops, k, &insns[k], needed) {
                break;
            }
        }
        self.cold_ones(ops, plain, pairs, at);
        self.a.place(stop);
        self.a.b_far(at, places.gone);
        Made { entry, chained }
    }

    // The operands of an instruction.

    /// A register's number of this size, perhaps in `free`.
    fn reg(&mut self, n: u8, size: u8, free: Reg) -> Reg {
        match size {
            0 => {
                self.a.ubfx(W, free, guest(n & 3), (n & 4) * 2, 8);
                free
            }
            1 => {
                self.a.and_ones(free, guest(n), 0, 16);
                free
            }
            _ => guest(n),
        }
    }

    /// Before this register changes: the flags may come from it.
    fn touch(&mut self, n: u8) {
        let State::From { a, b, r, .. } = &mut self.state else { return };
        for (v, to) in [(Some(a), FA), (Some(b), FB), (r.as_mut(), FR)] {
            if let Some(v) = v
                && *v == V::Guest(n)
            {
                self.a.mov(W, to, guest(n));
                *v = V::Temp(to);
            }
        }
    }

    fn set_reg(&mut self, n: u8, size: u8, from: Reg) {
        let whole = if size == 0 { n & 3 } else { n };
        self.touch(whole);
        match size {
            0 => self.a.bfi(W, guest(whole), from, (n & 4) * 2, 8),
            1 => self.a.bfi(W, guest(whole), from, 0, 16),
            _ if from == guest(n) => {}
            _ => self.a.mov(W, guest(n), from),
        }
    }

    /// The number in the instruction. If the program has changed it before, it is looked up each time.
    fn number<B: Bus>(&mut self, o: &Op<B>, disp: bool, free: Reg) -> V {
        let cell = if disp { &o.disp } else { &o.imm };
        if !o.loose.get() {
            return V::Num(cell.get());
        }
        self.a.mov_num(X, free, cell.as_ptr() as u64);
        self.a.ldr(2, free, free, 0);
        V::Temp(free)
    }

    fn in_reg(&mut self, v: V, free: Reg) -> Reg {
        match v {
            V::Guest(n) => guest(n),
            V::Temp(r) => r,
            V::Num(0) => ZR,
            V::Num(n) => {
                self.a.mov_num(W, free, n as u64);
                free
            }
        }
    }

    /// Where the operand is in its segment.
    fn address<B: Bus>(&mut self, o: &Op<B>) -> Reg {
        let disp = self.number(o, true, Reg(9));
        let mut at = None;
        if o.base < 8 {
            at = Some(guest(o.base));
        }
        if o.index < 8 {
            match at {
                Some(base) => self.a.add_by(W, AT, base, guest(o.index), Shift::Lsl(o.scale)),
                None => self.a.lsl_num(W, AT, guest(o.index), o.scale),
            }
            at = Some(AT);
        }
        let mut at = match (at, disp) {
            (None, V::Num(0)) => {
                self.a.mov_num(W, AT, 0);
                AT
            }
            (None, v) => self.in_reg(v, AT),
            (Some(r), V::Num(0)) => r,
            (Some(r), V::Num(n)) => {
                self.a.add_any(AT, r, n, Reg(9));
                AT
            }
            (Some(r), v) => {
                let v = self.in_reg(v, Reg(9));
                self.a.add(W, AT, r, v);
                AT
            }
        };
        if o.short != 0 {
            self.a.and_ones(AT, at, 0, 16);
            at = AT;
        }
        at
    }

    // Memory.

    /// This segment is all there is of addresses. While that is so, this code is used.
    fn is_flat(&self, seg: u8) -> bool {
        self.flat >> (seg & 7) & 1 != 0
    }

    /// Register 1 becomes the place in memory; everything that isn't usual goes to the label.
    fn find<B: Bus>(&mut self, seg: u8, at: Reg, size: u8, write: bool, cold: Label) {
        let s = field!(seg) + (seg & 7) as usize * size_of::<Segment>();
        let (place, x) = (Reg(1), |n| Reg(n));
        let end = if write { offset_of!(Segment, writable) } else { offset_of!(Segment, readable) };
        let mut cold = cold;
        let found = write.then(|| {
            let (from, found) = (self.a.label(), self.a.label());
            self.seeks.push(Seek { from, found, other: core::mem::replace(&mut cold, from), seg, size });
            found
        });
        let flat = self.is_flat(seg) && !(write && (seg & 7) as usize == CS);
        if !flat {
            self.a.ldr(2, x(2), CPU, s + end);
            self.a.ldr(2, x(3), CPU, s + offset_of!(Segment, base));
            self.a.cmp(W, at, x(2));
            self.a.b_if(Cond::Hs, cold);
            self.a.add(W, place, at, x(3));
        }
        let linear = if flat { at } else { place };
        self.a.ubfx(W, x(3), linear, 12, 8);
        self.a.add_by(X, x(3), PAGES, x(3), Shift::Lsl(3));
        self.a.ldr(3, x(4), x(3), if write { WRITE * size_of::<Entry>() } else { 0 });
        let last = if size == 0 {
            linear
        } else {
            self.a.add_num(W, x(5), linear, (1 << size) - 1);
            x(5)
        };
        self.a.and_ones(x(5), last, 12, 20);
        self.a.cmp(W, x(5), x(4));
        self.a.b_if(Cond::Ne, cold);
        self.a.add_by(X, place, linear, x(4), Shift::Lsr(32));
        if let Some(found) = found {
            self.a.place(found);
        }
    }

    /// Into VALUE, or to the label.
    fn load_or<B: Bus>(&mut self, seg: u8, at: Reg, size: u8, cold: Label) {
        if at != AT {
            self.a.mov(W, AT, at);
        }
        self.find::<B>(seg, AT, size, false, cold);
        self.a.ldr_at(size, VALUE, MEM, Reg(1));
    }

    /// The place of a segment register's field.
    fn segment<B: Bus>(n: usize, f: usize) -> usize {
        field!(seg) + (n & 7) * size_of::<Segment>() + f
    }

    /// To the label unless loading this segment register only changes its selector and its base, as it does in real mode.
    fn is_real<B: Bus>(&mut self, n: usize, cold: Label) {
        self.a.ldr(2, Reg(1), CPU, field!(cr0));
        self.a.tbnz(Reg(1), 0, cold);
        self.a.ldr(1, Reg(1), CPU, Self::segment::<B>(n, offset_of!(Segment, access)));
        // Whether it is one of 32 bits makes no difference.
        self.a.bfi(W, Reg(1), ZR, 14, 1);
        self.a.cmp_num(W, Reg(1), 0x93);
        self.a.b_if(Cond::Ne, cold);
    }

    /// `selector`: 16 bits.
    fn set_segment<B: Bus>(&mut self, n: usize, selector: Reg) {
        self.a.str(1, selector, CPU, Self::segment::<B>(n, offset_of!(Segment, selector)));
        self.a.lsl_num(W, Reg(1), selector, 4);
        self.a.str(2, Reg(1), CPU, Self::segment::<B>(n, offset_of!(Segment, base)));
    }

    fn cold(&mut self, op: usize, size: u8, job: Job) -> (Label, Label) {
        let (from, back) = (self.a.label(), self.a.label());
        self.cold.push(Cold { from, back, state: self.state, op, size, job });
        (from, back)
    }

    /// Into VALUE.
    fn load<B: Bus>(&mut self, op: usize, seg: u8, at: Reg, size: u8) {
        if at != AT {
            self.a.mov(W, AT, at);
        }
        let (cold, back) = self.cold(op, size, Job::Load(seg));
        self.find::<B>(seg, AT, size, false, cold);
        self.a.ldr_at(size, VALUE, MEM, Reg(1));
        self.a.place(back);
    }

    /// Of VALUE. AT is the same afterwards.
    fn store<B: Bus>(&mut self, op: usize, seg: u8, at: Reg, size: u8, push: bool) {
        if at != AT {
            self.a.mov(W, AT, at);
        }
        let (cold, back) = self.cold(op, size, Job::Store { seg, push });
        self.find::<B>(seg, AT, size, true, cold);
        self.a.str_at(size, VALUE, MEM, Reg(1));
        self.a.place(back);
    }

    /// The operand that may be in memory.
    fn read<B: Bus>(&mut self, o: &Op<B>, k: usize, i: &Insn, size: u8, free: Reg) -> Reg {
        if !i.memory {
            return self.reg(o.rm, size, free);
        }
        let at = self.address(o);
        self.load::<B>(k, o.seg, at, size);
        VALUE
    }

    // Flags.

    /// They are in `Cpu::flags` from here on. Leaves AT, VALUE and the flags' own registers as they are.
    fn settle<B: Bus>(&mut self) {
        self.work_out::<B>(self.state);
        self.state = State::Memory;
    }

    fn work_out<B: Bus>(&mut self, state: State) {
        if state == State::Held {
            return self.call(self.at.flags);
        }
        let State::From { kind, size, a, b, r, keeps } = state else { return };
        let f = field!(flags);
        let x = |n| Reg(n);
        let up = 32 - bits(size);
        if kind == Kind::Logic {
            let r = self.in_reg(r.unwrap_or(a), x(8));
            let r = self.with_sign(r, size, x(8));
            self.a.stp(W, r, ZR, CPU, (f + RESULT) as isize);
            self.a.stp(W, ZR, ZR, CPU, (f + CARRY) as isize);
            self.a.str(2, ZR, CPU, f + ADJUST);
            return;
        }
        let (a, b) = (self.in_reg(a, x(6)), self.in_reg(b, x(7)));
        let r = match r {
            Some(r) => self.in_reg(r, x(8)),
            None => {
                self.a.sub(W, x(8), a, b);
                x(8)
            }
        };
        let result = self.with_sign(r, size, x(11));
        self.a.stp(W, result, ZR, CPU, (f + RESULT) as isize);
        self.a.eor(W, x(1), a, r);
        if kind == Kind::Add {
            self.a.eor(W, x(2), b, r);
            self.a.eor(W, x(3), x(1), b);
        } else {
            self.a.eor(W, x(2), a, b);
            self.a.eor(W, x(3), x(1), b);
        }
        self.a.and(W, x(2), x(1), x(2));
        if up != 0 {
            self.a.lsl_num(W, x(2), x(2), up);
        }
        if keeps {
            self.a.str(2, x(2), CPU, f + OVERFLOW);
        } else {
            self.carry(kind, size, a, b, r, x(12));
            self.a.stp(W, x(12), x(2), CPU, (f + CARRY) as isize);
        }
        self.a.str(2, x(3), CPU, f + ADJUST);
    }

    fn with_sign(&mut self, r: Reg, size: u8, free: Reg) -> Reg {
        if size == 2 {
            return r;
        }
        self.a.sbfx(W, free, r, 0, bits(size));
        free
    }

    fn carry(&mut self, kind: Kind, size: u8, a: Reg, b: Reg, r: Reg, to: Reg) {
        match kind {
            Kind::Sub => {
                self.a.cmp(W, a, b);
                self.a.cset(to, Cond::Lo);
            }
            Kind::Add if size == 2 => {
                self.a.adds_by(W, ZR, a, b, Shift::Lsl(0));
                self.a.cset(to, Cond::Hs);
            }
            _ => self.a.ubfx(W, to, r, bits(size), 1),
        }
    }

    /// The end of a block: they stay as they are, and FK says it.
    fn hold(&mut self) {
        let k = match self.state {
            State::Held => return,
            State::From { kind, size, a, b, r, keeps } => {
                // Each of them is in its own register already, or in none of the three.
                let list = if kind == Kind::Logic { [(None, FA), (None, FB), (Some(r.unwrap_or(a)), FR)] } else { [(Some(a), FA), (Some(b), FB), (r, FR)] };
                for (v, to) in list {
                    match v {
                        Some(V::Num(n)) => self.a.mov_num(W, to, n as u64),
                        Some(V::Guest(n)) => self.a.mov(W, to, guest(n)),
                        Some(V::Temp(from)) if from != to => self.a.mov(W, to, from),
                        _ => {}
                    }
                }
                held(kind, size, kind == Kind::Logic || r.is_some(), keeps)
            }
            State::Memory | State::Dead => 0,
        };
        self.a.mov_num(W, FK, k as u64);
        self.state = State::Held;
    }

    /// Only the carry goes to `Cpu::flags`: what comes next leaves it as it is.
    fn settle_carry<B: Bus>(&mut self) {
        if self.state == State::Held {
            return self.settle::<B>();
        }
        let State::From { kind, size, a, b, r, keeps: false } = self.state else { return };
        self.state = State::From { kind, size, a, b, r, keeps: true };
        let to = field!(flags) + CARRY;
        if kind == Kind::Logic {
            self.a.str(2, ZR, CPU, to);
            return;
        }
        let (a, b) = (self.in_reg(a, Reg(6)), self.in_reg(b, Reg(7)));
        let r = match r {
            Some(r) => self.in_reg(r, Reg(8)),
            None => {
                self.a.sub(W, Reg(8), a, b);
                Reg(8)
            }
        };
        self.carry(kind, size, a, b, r, Reg(12));
        self.a.str(2, Reg(12), CPU, to);
    }

    /// The five at once, of a result with its sign.
    fn set_all<B: Bus>(&mut self, result: Reg, carry: Reg, overflow: Reg) {
        let f = field!(flags);
        self.a.stp(W, result, ZR, CPU, (f + RESULT) as isize);
        self.a.stp(W, carry, overflow, CPU, (f + CARRY) as isize);
        self.a.str(2, ZR, CPU, f + ADJUST);
        self.state = State::Memory;
    }

    /// Goes there if the condition of a Jcc is true.
    fn jump_when<B: Bus>(&mut self, c: u8, to: Label) {
        if can_compare(self.state, c) {
            self.compare(self.state, c);
            use Cond::*;
            let cond = [Vs, Vc, Lo, Hs, Eq, Ne, Ls, Hi, Mi, Pl, Vs, Vc, Lt, Ge, Le, Gt][c as usize & 15];
            return self.a.b_if(cond, to);
        }
        debug_assert!(self.state == State::Memory);
        let f = field!(flags);
        let (x, y, z) = (Reg(1), Reg(2), Reg(3));
        let no = c & 1 != 0;
        let mut bit = None;
        match c >> 1 {
            0 => {
                self.a.ldr(2, x, CPU, f + OVERFLOW);
                bit = Some((31, true));
            }
            1 => self.a.ldr(2, x, CPU, f + CARRY),
            2 => {
                self.a.ldr(2, x, CPU, f + RESULT);
                return if no { self.a.cbnz(W, x, to) } else { self.a.cbz(W, x, to) };
            }
            3 => {
                self.a.ldr(2, x, CPU, f + CARRY);
                self.a.ldr(2, y, CPU, f + RESULT);
                self.a.cmp_num(W, y, 0);
                self.a.cset(y, Cond::Eq);
                self.a.orr(W, x, x, y);
            }
            4 => {
                self.a.ldp(W, x, y, CPU, (f + RESULT) as isize);
                self.a.eor(W, x, x, y);
                bit = Some((31, true));
            }
            5 => {
                self.a.ldp(W, x, y, CPU, (f + RESULT) as isize);
                for by in [4, 2, 1] {
                    // Only the lowest byte counts.
                    if by == 4 {
                        self.a.and_ones(x, x, 0, 8);
                    }
                    self.a.eor_by(W, x, x, x, Shift::Lsr(by));
                }
                self.a.eor(W, x, x, y);
                bit = Some((0, false));
            }
            _ => {
                self.a.ldp(W, x, y, CPU, (f + RESULT) as isize);
                self.a.ldr(2, z, CPU, f + OVERFLOW);
                self.a.eor(W, y, x, y);
                self.a.eor(W, y, y, z);
                if c >> 1 == 6 {
                    self.a.mov(W, x, y);
                    bit = Some((31, true));
                } else {
                    self.a.cmp_num(W, x, 0);
                    self.a.cset(z, Cond::Eq);
                    self.a.orr_by(W, x, z, y, Shift::Lsr(31));
                }
            }
        }
        match bit {
            Some((bit, one)) if one != no => self.a.tbnz(x, bit, to),
            Some((bit, _)) => self.a.tbz(x, bit, to),
            None if no => self.a.cbz(W, x, to),
            None => self.a.cbnz(W, x, to),
        }
    }

    /// Lets the processor compare what the flags come from, if it can.
    fn compare(&mut self, state: State, c: u8) {
        let State::From { kind, size, a, b, r, .. } = state else { return };
        let (which, up) = (c >> 1, 32 - bits(size));
        let x = |n| Reg(n);
        if kind == Kind::Logic || matches!(which, 2 | 4) && r.is_some() {
            // Nothing is carried and nothing overflows when 0 is taken away; that there is no borrow is so in both.
            let mut r = self.in_reg(r.unwrap_or(a), x(1));
            if up != 0 {
                self.a.lsl_num(W, x(1), r, up);
                r = x(1);
            }
            if r == ZR {
                r = x(1);
                self.a.mov_num(W, r, 0);
            }
            return self.a.cmp_num(W, r, 0);
        }
        let (mut a, b) = (self.in_reg(a, x(1)), self.in_reg(b, x(2)));
        if up != 0 {
            self.a.lsl_num(W, x(1), a, up);
            a = x(1);
        }
        if kind == Kind::Add {
            self.a.adds_by(W, ZR, a, b, Shift::Lsl(up));
        } else {
            self.a.subs_by(W, ZR, a, b, Shift::Lsl(up));
        }
    }

    // Instructions.

    /// a op b, to where `to` says (a register's number), or VALUE. Leaves the new state in `self.state`.
    fn alu<B: Bus>(&mut self, o: u8, size: u8, a: V, b: V, to: Option<u8>, needed: bool) {
        if matches!(o, 2 | 3) {
            return self.with_carry::<B>(o == 3, size, a, b, to, needed);
        }
        let kind = match o {
            0 => Kind::Add,
            5 | 7 => Kind::Sub,
            _ => Kind::Logic,
        };
        // Whatever they came from before is gone.
        self.state = State::Dead;
        if o == 7 {
            if needed {
                let (a, b) = (self.keep(a, FA), self.keep(b, FB));
                self.state = State::From { kind, size, a, b, r: None, keeps: false };
            }
            return;
        }
        let whole = to.filter(|_| size == 2);
        let (mut ka, mut kb) = (a, b);
        if needed && kind != Kind::Logic {
            // The target may be one of them.
            let lost = |v: V| whole.is_some_and(|n| v == V::Guest(n)) || matches!(v, V::Temp(_));
            if lost(a) {
                let r = self.in_reg(a, FA);
                if r != FA {
                    self.a.mov(W, FA, r);
                }
                ka = V::Temp(FA);
            }
            if b == a && ka != a {
                kb = ka;
            } else if lost(b) {
                let r = self.in_reg(b, FB);
                if r != FB {
                    self.a.mov(W, FB, r);
                }
                kb = V::Temp(FB);
            }
        }
        let r = whole.map_or(FR, guest);
        match (o, b) {
            (0, V::Num(n)) => {
                let a = self.in_reg(a, Reg(6));
                self.a.add_any(r, a, n, Reg(7));
            }
            (5, V::Num(n)) => {
                let a = self.in_reg(a, Reg(6));
                self.a.add_any(r, a, n.wrapping_neg(), Reg(7));
            }
            _ => {
                let (a, b) = (self.in_reg(a, Reg(6)), self.in_reg(b, Reg(7)));
                match o {
                    0 => self.a.add(W, r, a, b),
                    1 => self.a.orr(W, r, a, b),
                    4 => self.a.and(W, r, a, b),
                    5 => self.a.sub(W, r, a, b),
                    _ => self.a.eor(W, r, a, b),
                }
            }
        }
        if let Some(n) = to.filter(|_| size != 2) {
            self.set_reg(n, size, r);
        } else if to.is_none() {
            self.a.mov(W, VALUE, r);
        }
        if needed {
            let r = whole.map_or(V::Temp(FR), V::Guest);
            self.state = State::From { kind, size, a: ka, b: kb, r: Some(r), keeps: false };
        }
    }

    /// Something that flags come from stays where it is, or goes to the register for that.
    fn keep(&mut self, v: V, to: Reg) -> V {
        match v {
            V::Temp(r) if r != to => {
                self.a.mov(W, to, r);
                V::Temp(to)
            }
            v => v,
        }
    }

    /// ADC and SBB: their flags are worked out at once.
    fn with_carry<B: Bus>(&mut self, minus: bool, size: u8, a: V, b: V, to: Option<u8>, needed: bool) {
        let x = |n| Reg(n);
        let (ra, rb) = (self.in_reg(a, FA), self.in_reg(b, FB));
        self.a.ldr(2, x(9), CPU, field!(flags) + CARRY);
        // With 64 bits the carry is a bit of the result.
        self.a.mov(W, x(6), ra);
        self.a.mov(W, x(7), rb);
        if minus {
            self.a.sub(X, x(8), x(6), x(7));
            self.a.sub(X, x(8), x(8), x(9));
        } else {
            self.a.add(X, x(8), x(6), x(7));
            self.a.add(X, x(8), x(8), x(9));
        }
        self.state = State::Dead;
        if needed {
            let f = field!(flags);
            let result = self.with_sign(x(8), size, x(11));
            self.a.stp(W, result, ZR, CPU, (f + RESULT) as isize);
            // For SBB bit 63 says whether it was less than nothing.
            self.a.ubfx(X, x(12), x(8), if minus { 63 } else { bits(size) }, 1);
            self.a.eor(W, x(1), x(6), x(8));
            self.a.eor(W, x(2), if minus { x(6) } else { x(8) }, x(7));
            self.a.eor(W, x(3), x(1), x(7));
            self.a.and(W, x(2), x(1), x(2));
            if size != 2 {
                self.a.lsl_num(W, x(2), x(2), 32 - bits(size));
            }
            self.a.stp(W, x(12), x(2), CPU, (f + CARRY) as isize);
            self.a.str(2, x(3), CPU, f + ADJUST);
            self.state = State::Memory;
        }
        match to {
            Some(n) => self.set_reg(n, size, x(8)),
            None => self.a.mov(W, VALUE, x(8)),
        }
    }

    /// As a source for flags: registers of 4 bytes stay where they are.
    fn value(&mut self, n: u8, size: u8, free: Reg) -> V {
        if size == 2 { V::Guest(n) } else { V::Temp(self.reg(n, size, free)) }
    }

    /// To the first label if its function has to do it after all, which comes back at the second one. The flags are in `Cpu::flags` in both.
    fn whole<B: Bus>(&mut self, k: usize, size: u8) -> (Label, Label) {
        self.settle::<B>();
        self.cold(k, size, Job::Whole)
    }

    /// Something that becomes something else, in a register or in memory. `f` gets the old value and leaves the new one in the register, or in VALUE.
    fn modify<B: Bus>(&mut self, o: &Op<B>, k: usize, i: &Insn, f: impl FnOnce(&mut Self, V, Option<u8>)) {
        if !i.memory {
            let a = self.value(o.rm, i.size, FA);
            return f(self, a, Some(o.rm));
        }
        let at = self.address(o);
        if at != AT {
            self.a.mov(W, AT, at);
        }
        let (cold, back) = self.cold(k, i.size, Job::Whole);
        self.find::<B>(o.seg, AT, i.size, true, cold);
        self.a.mov(W, Reg(16), Reg(1));
        self.a.ldr_at(i.size, FA, MEM, Reg(1));
        f(self, V::Temp(FA), None);
        self.a.str_at(i.size, VALUE, MEM, Reg(16));
        // The other way leaves them there, too.
        self.settle::<B>();
        self.a.place(back);
    }

    /// The stack pointer less `down`, in AT: only the part of it that counts.
    fn top<B: Bus>(&mut self, down: u32) {
        self.a.ldr(2, Reg(11), CPU, field!(stack));
        self.a.add_any(AT, guest(4), down.wrapping_neg(), Reg(9));
        self.a.and(W, AT, AT, Reg(11));
    }

    fn set_sp<B: Bus>(&mut self, from: Reg) {
        self.a.ldr(2, Reg(11), CPU, field!(stack));
        self.touch(4);
        self.a.and(W, Reg(12), from, Reg(11));
        self.a.bic(W, Reg(8), guest(4), Reg(11));
        self.a.orr(W, guest(4), Reg(8), Reg(12));
    }

    /// Returns false behind the last one.
    fn one<B: Bus>(&mut self, ops: &[Op<B>], k: usize, i: &Insn, needed: bool) -> bool {
        let o = &ops[k];
        let size = i.size;
        if matches!(i.what, AluRmReg(2 | 3) | AluRegRm(2 | 3) | AluRmImm(2 | 3) | Inc | Dec) {
            // It outlives the rest, before their registers are used again.
            if needed || !matches!(i.what, Inc | Dec) {
                self.settle_carry::<B>();
            }
        }
        match i.what {
            AluRmReg(7) => {
                let a = self.read(o, k, i, size, FA);
                let a = if !i.memory && size == 2 { V::Guest(o.rm) } else { V::Temp(a) };
                let b = self.value(o.reg, size, FB);
                self.alu::<B>(7, size, a, b, None, needed);
            }
            AluRmImm(7) => {
                let a = self.read(o, k, i, size, FA);
                let a = if !i.memory && size == 2 { V::Guest(o.rm) } else { V::Temp(a) };
                let b = self.number(o, false, FB);
                self.alu::<B>(7, size, a, b, None, needed);
            }
            AluRmReg(op) => self.modify(o, k, i, |t, a, to| {
                let b = t.value(o.reg, size, FB);
                t.alu::<B>(op, size, a, b, to, needed);
            }),
            AluRmImm(op) => self.modify(o, k, i, |t, a, to| {
                let b = t.number(o, false, FB);
                t.alu::<B>(op, size, a, b, to, needed);
            }),
            AluRegRm(op) => {
                let b = self.read(o, k, i, size, FB);
                let b = if !i.memory && size == 2 { V::Guest(o.rm) } else { V::Temp(b) };
                let a = self.value(o.reg, size, FA);
                self.alu::<B>(op, size, a, b, Some(o.reg), needed);
            }
            TestReg | TestImm => {
                let a = self.read(o, k, i, size, FA);
                let b = if i.what == TestReg { self.reg(o.reg, size, FB) } else { let n = self.number(o, false, FB); self.in_reg(n, FB) };
                self.state = State::Dead;
                if needed {
                    self.a.and(W, FR, a, b);
                    let r = V::Temp(FR);
                    self.state = State::From { kind: Kind::Logic, size, a: r, b: r, r: Some(r), keeps: false };
                }
            }
            MovRmReg if i.memory => {
                let at = self.address(o);
                let v = self.reg(o.reg, size, VALUE);
                if v != VALUE {
                    self.a.mov(W, VALUE, v);
                }
                self.store::<B>(k, o.seg, at, size, false);
            }
            MovRmReg => {
                let v = self.reg(o.reg, size, VALUE);
                self.set_reg(o.rm, size, v);
            }
            MovRegRm => {
                let v = self.read(o, k, i, size, VALUE);
                self.set_reg(o.reg, size, v);
            }
            MovImm if i.memory => {
                let at = self.address(o);
                let v = self.number(o, false, VALUE);
                let v = self.in_reg(v, VALUE);
                if v != VALUE {
                    self.a.mov(W, VALUE, v);
                }
                self.store::<B>(k, o.seg, at, size, false);
            }
            MovImm => {
                let v = self.number(o, false, VALUE);
                if let (V::Num(n), 2) = (v, size) {
                    self.touch(o.rm);
                    self.a.mov_num(W, guest(o.rm), n as u64);
                } else {
                    let v = self.in_reg(v, VALUE);
                    self.set_reg(o.rm, size, v);
                }
            }
            MovZero(from) => {
                let v = self.read(o, k, i, from, VALUE);
                self.set_reg(o.reg, size, v);
            }
            MovSign(from) => {
                let v = self.read(o, k, i, from, VALUE);
                self.a.sbfx(W, VALUE, v, 0, bits(from));
                self.set_reg(o.reg, size, VALUE);
            }
            Lea => {
                let at = self.address(o);
                self.set_reg(o.reg, size, at);
            }
            Inc | Dec => {
                let kind = if i.what == Inc { Kind::Add } else { Kind::Sub };
                self.modify(o, k, i, |t, a, to| {
                    t.alu::<B>(if kind == Kind::Add { 0 } else { 5 }, size, a, V::Num(1), to, needed);
                    if let State::From { keeps, .. } = &mut t.state {
                        *keeps = true;
                    }
                });
            }
            Not if i.memory => {
                self.settle::<B>();
                self.modify(o, k, i, |t, a, _| {
                    let a = t.in_reg(a, FA);
                    t.a.mvn(W, VALUE, a);
                });
            }
            Not => {
                let a = self.reg(o.rm, size, VALUE);
                self.a.mvn(W, VALUE, a);
                self.set_reg(o.rm, size, VALUE);
            }
            Neg => self.modify(o, k, i, |t, a, to| t.alu::<B>(5, size, V::Num(0), a, to, needed)),
            Shift(op) if i.memory => self.modify(o, k, i, |t, a, _| {
                let a = t.in_reg(a, FA);
                t.shift::<B>(o, op, size, a, needed);
                t.a.mov(W, VALUE, Reg(8));
            }),
            Shift(op) => {
                let a = self.reg(o.rm, size, FA);
                self.shift::<B>(o, op, size, a, needed);
                self.set_reg(o.rm, size, Reg(8));
            }
            ShiftBy(op) => self.shift_by::<B>(o, op, size),
            Turn(op) => {
                self.settle::<B>();
                self.modify(o, k, i, |t, a, to| {
                    let a = t.in_reg(a, FA);
                    t.turn::<B>(op, size, a, (o.imm.get() & 31) as u8);
                    match to {
                        Some(n) => t.set_reg(n, size, Reg(8)),
                        None => t.a.mov(W, VALUE, Reg(8)),
                    }
                });
            }
            MulSmall(signed) => {
                let a = self.read(o, k, i, size, VALUE);
                if signed {
                    self.a.sbfx(X, Reg(6), a, 0, bits(size));
                    self.a.sbfx(X, Reg(7), guest(0), 0, bits(size));
                } else {
                    self.a.ubfx(X, Reg(6), a, 0, bits(size));
                    self.a.ubfx(X, Reg(7), guest(0), 0, bits(size));
                }
                self.a.mul(X, Reg(8), Reg(6), Reg(7));
                self.state = State::Dead;
                if needed && signed {
                    self.product::<B>(size);
                } else if needed {
                    self.a.lsr_num(W, Reg(6), Reg(8), bits(size));
                    self.a.cmp_num(W, Reg(6), 0);
                    self.a.cset(Reg(6), Cond::Ne);
                    self.a.lsl_num(W, Reg(7), Reg(6), 31);
                    let r = self.with_sign(Reg(8), size, Reg(11));
                    self.set_all::<B>(r, Reg(6), Reg(7));
                }
                self.set_reg(0, 1, Reg(8));
                if size == 1 {
                    self.a.lsr_num(X, Reg(8), Reg(8), 16);
                    self.set_reg(2, 1, Reg(8));
                }
            }
            PushMem => {
                self.read(o, k, i, size, VALUE);
                self.top::<B>(1 << size);
                self.store::<B>(k, SS as u8, AT, size, true);
                self.set_sp::<B>(AT);
            }
            PopMem => {
                let (cold, back) = self.whole::<B>(k, size);
                self.top::<B>(0);
                self.load_or::<B>(SS as u8, AT, size, cold);
                let at = self.address(o);
                if at != AT {
                    self.a.mov(W, AT, at);
                }
                self.find::<B>(o.seg, AT, size, true, cold);
                self.a.str_at(size, VALUE, MEM, Reg(1));
                self.a.add_num(W, Reg(9), guest(4), 1 << size);
                self.set_sp::<B>(Reg(9));
                self.a.place(back);
            }
            PushSeg => {
                let (cold, back) = self.whole::<B>(k, size);
                self.top::<B>(1 << size);
                self.find::<B>(SS as u8, AT, size, true, cold);
                self.a.ldr(1, VALUE, CPU, Self::segment::<B>(o.reg as usize, offset_of!(Segment, selector)));
                self.a.str_at(size, VALUE, MEM, Reg(1));
                self.set_sp::<B>(AT);
                self.a.place(back);
            }
            PopSeg => {
                let (cold, back) = self.whole::<B>(k, size);
                self.is_real::<B>(o.reg as usize, cold);
                self.top::<B>(0);
                self.load_or::<B>(SS as u8, AT, 1, cold);
                self.set_segment::<B>(o.reg as usize, VALUE);
                self.a.add_num(W, Reg(9), guest(4), 1 << size);
                self.set_sp::<B>(Reg(9));
                self.a.place(back);
            }
            MovRmSeg => {
                self.settle::<B>();
                let from = Self::segment::<B>(o.reg as usize, offset_of!(Segment, selector));
                if i.memory {
                    let at = self.address(o);
                    self.a.ldr(1, VALUE, CPU, from);
                    self.store::<B>(k, o.seg, at, 1, false);
                } else {
                    self.a.ldr(1, VALUE, CPU, from);
                    self.set_reg(o.rm, size, VALUE);
                }
            }
            MovSegRm => {
                let (cold, back) = self.whole::<B>(k, size);
                self.is_real::<B>(o.reg as usize, cold);
                if i.memory {
                    let at = self.address(o);
                    self.load_or::<B>(o.seg, at, 1, cold);
                } else {
                    self.reg(o.rm, 1, VALUE);
                }
                self.set_segment::<B>(o.reg as usize, VALUE);
                self.a.place(back);
            }
            LoadPointer => {
                let (cold, back) = self.whole::<B>(k, size);
                if o.x == SS as u8 {
                    self.a.b(cold);
                } else {
                    self.is_real::<B>(o.x as usize, cold);
                    let at = self.address(o);
                    self.load_or::<B>(o.seg, at, size, cold);
                    self.a.mov(W, Reg(6), VALUE);
                    self.a.add_num(W, AT, AT, 1 << size);
                    if o.short != 0 {
                        self.a.and_ones(AT, AT, 0, 16);
                    }
                    self.load_or::<B>(o.seg, AT, 1, cold);
                    self.set_segment::<B>(o.x as usize, VALUE);
                    self.set_reg(o.reg, size, Reg(6));
                }
                self.a.place(back);
            }
            Enter => {
                let (cold, back) = self.whole::<B>(k, size);
                let room = o.imm.get() & 0xFFFF;
                // The new top has to be there, too.
                self.top::<B>((1 << size) + room);
                self.find::<B>(SS as u8, AT, size, true, cold);
                self.top::<B>(1 << size);
                self.find::<B>(SS as u8, AT, size, true, cold);
                self.a.str_at(size, guest(5), MEM, Reg(1));
                self.a.add_any(Reg(6), AT, room.wrapping_neg(), Reg(9));
                self.set_sp::<B>(Reg(6));
                if size == 2 {
                    self.a.bic(W, Reg(8), guest(4), Reg(11));
                    self.a.orr(W, guest(5), Reg(8), AT);
                } else {
                    self.set_reg(5, 1, AT);
                }
                self.a.place(back);
            }
            Leave => {
                let (cold, back) = self.whole::<B>(k, size);
                self.a.ldr(2, Reg(11), CPU, field!(stack));
                self.a.and(W, AT, guest(5), Reg(11));
                self.load_or::<B>(SS as u8, AT, size, cold);
                self.a.add_num(W, Reg(9), guest(5), 1 << size);
                self.set_sp::<B>(Reg(9));
                self.set_reg(5, size, VALUE);
                self.a.place(back);
            }
            Xlat => {
                self.a.ubfx(W, AT, guest(0), 0, 8);
                self.a.add(W, AT, AT, guest(3));
                if o.short != 0 {
                    self.a.and_ones(AT, AT, 0, 16);
                }
                self.load::<B>(k, o.seg, AT, 0);
                self.set_reg(0, 0, VALUE);
            }
            Flag(what) => {
                self.settle::<B>();
                let place = field!(flags) + if what < 3 { CARRY } else { offset_of!(Flags, kept) };
                if what != 0 {
                    self.a.ldr(2, Reg(1), CPU, place);
                }
                let v = match what {
                    0 => ZR,
                    1 => {
                        self.a.mov_num(W, Reg(1), 1);
                        Reg(1)
                    }
                    2 => {
                        self.a.eor_ones(Reg(1), Reg(1), 0, 1);
                        Reg(1)
                    }
                    3 => {
                        self.a.bfi(W, Reg(1), ZR, DIRECTION, 1);
                        Reg(1)
                    }
                    _ => {
                        self.a.orr_ones(Reg(1), Reg(1), DIRECTION, 1);
                        Reg(1)
                    }
                };
                self.a.str(2, v, CPU, place);
            }
            Loop(zero) => {
                self.settle::<B>();
                let n = Reg(6);
                if zero { self.a.mov(W, n, guest(1)) } else { self.a.sub_num(W, n, guest(1), 1) }
                if o.short != 0 {
                    self.a.and_ones(n, n, 0, 16);
                }
                self.hold();
                let taken = self.a.label();
                if zero { self.a.cbz(W, n, taken) } else { self.a.cbnz(W, n, taken) }
                let count = |t: &mut Self| {
                    if !zero {
                        t.set_reg(1, if o.short != 0 { 1 } else { 2 }, n);
                    }
                };
                count(self);
                self.eip::<B>(o, V::Num(0));
                self.leave::<B>(self.way(o.next as u32));
                self.a.place(taken);
                let way = self.target(o, k, size);
                count(self);
                self.leave::<B>(way);
                return false;
            }
            Cli => {
                self.settle::<B>();
                let (cold, _) = self.cold(k, size, Job::Fail);
                self.a.ldr(2, Reg(1), CPU, field!(cr0));
                self.a.tbnz(Reg(1), 0, cold);
                let kept = field!(flags) + offset_of!(Flags, kept);
                self.a.ldr(2, Reg(1), CPU, kept);
                self.a.bfi(W, Reg(1), ZR, INTERRUPTS, 1);
                self.a.str(2, Reg(1), CPU, kept);
                self.eip::<B>(o, V::Num(0));
                self.leave::<B>(self.way(o.next as u32));
                return false;
            }
            Once(what) => {
                self.settle::<B>();
                let at = |t: &mut Self, n: u8| if o.short != 0 { t.a.and_ones(AT, guest(n), 0, 16) } else { t.a.mov(W, AT, guest(n)) };
                if what == STOS {
                    let v = self.reg(0, size, VALUE);
                    if v != VALUE {
                        self.a.mov(W, VALUE, v);
                    }
                } else {
                    at(self, 6);
                    self.load::<B>(k, o.seg, AT, size);
                }
                if what != LODS {
                    at(self, 7);
                    self.store::<B>(k, ES as u8, AT, size, false);
                }
                // Up or down.
                self.a.ldr(2, Reg(6), CPU, field!(flags) + offset_of!(Flags, kept));
                self.a.ubfx(W, Reg(6), Reg(6), DIRECTION, 1);
                self.a.lsl_num(W, Reg(6), Reg(6), size + 1);
                self.a.mov_num(W, Reg(7), 1 << size);
                self.a.sub(W, Reg(7), Reg(7), Reg(6));
                for (n, moves) in [(6, what != STOS), (7, what != LODS)] {
                    if moves {
                        self.a.add(W, Reg(8), guest(n), Reg(7));
                        self.set_reg(n, if o.short != 0 { 1 } else { 2 }, Reg(8));
                    }
                }
                if what == LODS {
                    self.set_reg(0, size, VALUE);
                }
                self.eip::<B>(o, V::Num(0));
                self.leave::<B>(self.way(o.next as u32));
                return false;
            }
            ShiftDouble(left) => self.shift_double::<B>(o, left, needed),
            ImulReg | ImulImm => {
                let a = self.read(o, k, i, size, VALUE);
                self.a.sbfx(X, Reg(6), a, 0, bits(size));
                let b = if i.what == ImulImm { let n = self.number(o, false, Reg(7)); self.in_reg(n, Reg(7)) } else { self.reg(o.reg, size, Reg(7)) };
                // The number has its sign already.
                self.a.sbfx(X, Reg(7), b, 0, if i.what == ImulImm { 32 } else { bits(size) });
                self.a.mul(X, Reg(8), Reg(6), Reg(7));
                self.state = State::Dead;
                if needed {
                    self.product::<B>(size);
                }
                self.set_reg(o.reg, size, Reg(8));
            }
            Mul(signed) => {
                let a = self.read(o, k, i, 2, VALUE);
                if signed { self.a.smull(Reg(8), a, guest(0)) } else { self.a.umull(Reg(8), a, guest(0)) }
                self.state = State::Dead;
                if needed && signed {
                    self.product::<B>(2);
                } else if needed {
                    self.a.lsr_num(X, Reg(6), Reg(8), 32);
                    self.a.cmp_num(W, Reg(6), 0);
                    self.a.cset(Reg(6), Cond::Ne);
                    self.a.lsl_num(W, Reg(7), Reg(6), 31);
                    self.set_all::<B>(Reg(8), Reg(6), Reg(7));
                }
                self.a.mov(W, guest(0), Reg(8));
                self.a.lsr_num(X, guest(2), Reg(8), 32);
            }
            XchgReg => {
                let a = self.reg(o.rm, size, Reg(6));
                let b = self.reg(o.reg, size, Reg(7));
                if size == 2 {
                    self.touch(o.rm);
                    self.touch(o.reg);
                }
                self.a.mov(W, Reg(8), a);
                self.set_reg(o.rm, size, b);
                self.set_reg(o.reg, size, Reg(8));
            }
            Push | PushImm => {
                if i.what == Push {
                    let v = self.reg(o.reg, size, VALUE);
                    if v != VALUE {
                        self.a.mov(W, VALUE, v);
                    }
                } else {
                    let v = self.number(o, false, VALUE);
                    let v = self.in_reg(v, VALUE);
                    if v != VALUE {
                        self.a.mov(W, VALUE, v);
                    }
                }
                self.top::<B>(1 << size);
                self.store::<B>(k, SS as u8, AT, size, true);
                self.set_sp::<B>(AT);
            }
            Pop => {
                self.top::<B>(0);
                self.load::<B>(k, SS as u8, AT, size);
                self.a.add_num(W, Reg(9), guest(4), 1 << size);
                self.set_sp::<B>(Reg(9));
                self.set_reg(o.reg, size, VALUE);
            }
            Widen => {
                self.a.sbfx(W, VALUE, guest(0), 0, if size == 2 { 16 } else { 8 });
                self.set_reg(0, size, VALUE);
            }
            WidenTwice => {
                self.a.sbfx(W, VALUE, guest(0), bits(size) - 1, 1);
                self.set_reg(2, size, VALUE);
            }
            SetIf(c) => {
                if !can_compare(self.state, c) {
                    self.settle::<B>();
                }
                let yes = self.a.label();
                let done = self.a.label();
                self.jump_when::<B>(c, yes);
                self.a.mov_num(W, VALUE, 0);
                self.a.b(done);
                self.a.place(yes);
                self.a.mov_num(W, VALUE, 1);
                self.a.place(done);
                if i.memory {
                    let at = self.address(o);
                    self.store::<B>(k, o.seg, at, 0, false);
                } else {
                    self.set_reg(o.rm, 0, VALUE);
                }
            }
            Nop => {}
            JumpIf(c) => {
                if !can_compare(self.state, c) {
                    self.settle::<B>();
                }
                let (state, taken) = (self.state, self.a.label());
                self.jump_when::<B>(c, taken);
                self.eip::<B>(o, V::Num(0));
                self.leave::<B>(self.way(o.next as u32));
                self.a.place(taken);
                self.state = state;
                self.jump(o, k, size);
                return false;
            }
            Jump => {
                self.jump(o, k, size);
                return false;
            }
            End => {
                self.eip::<B>(o, V::Num(0));
                self.leave::<B>(self.way(o.next as u32));
                return false;
            }
            JumpRm => {
                let v = self.read(o, k, i, size, VALUE);
                self.a.mov(W, AT, v);
                self.in_bounds::<B>(k);
                self.leave::<B>(Way::Any);
                return false;
            }
            Call | CallRm => {
                // Where to, which outlives the store on the stack.
                let way = if i.what == Call {
                    self.target(o, k, size)
                } else {
                    let v = self.read(o, k, i, size, VALUE);
                    self.a.mov(W, AT, v);
                    self.in_bounds::<B>(k);
                    Way::Any
                };
                self.a.mov(W, TO, AT);
                self.eip::<B>(o, V::Num(0));
                self.a.mov(W, VALUE, AT);
                self.top::<B>(1 << size);
                self.store::<B>(k, SS as u8, AT, size, false);
                self.set_sp::<B>(AT);
                self.a.mov(W, AT, TO);
                self.leave::<B>(way);
                return false;
            }
            Ret => {
                self.top::<B>(0);
                self.load::<B>(k, SS as u8, AT, size);
                self.a.mov(W, AT, VALUE);
                self.in_bounds::<B>(k);
                let more = self.number(o, false, Reg(7));
                match more {
                    V::Num(n) => self.a.add_any(Reg(9), guest(4), (1 << size) + n, Reg(7)),
                    v => {
                        let v = self.in_reg(v, Reg(7));
                        self.a.add(W, Reg(9), guest(4), v);
                        self.a.add_num(W, Reg(9), Reg(9), 1 << size);
                    }
                }
                self.set_sp::<B>(Reg(9));
                self.leave::<B>(Way::Any);
                return false;
            }
            Far { call } => {
                self.settle::<B>();
                let (cold, _) = self.cold(k, size, Job::Fail);
                self.is_real::<B>(CS, cold);
                // Where to: FA in the segment FB, which nothing needs now.
                if i.memory {
                    let at = self.address(o);
                    self.load_or::<B>(o.seg, at, 1, cold);
                    self.a.mov(W, FA, VALUE);
                    self.a.add_num(W, AT, AT, 2);
                    if o.short != 0 {
                        self.a.and_ones(AT, AT, 0, 16);
                    }
                    self.load_or::<B>(o.seg, AT, 1, cold);
                    self.a.mov(W, FB, VALUE);
                } else {
                    for (disp, to) in [(false, FA), (true, FB)] {
                        let v = self.number(o, disp, to);
                        let v = self.in_reg(v, to);
                        if v != to {
                            self.a.mov(W, to, v);
                        }
                    }
                }
                self.a.ldr(2, Reg(1), CPU, Self::segment::<B>(CS, offset_of!(Segment, limit)));
                self.a.cmp(W, FA, Reg(1));
                self.a.b_if(Cond::Hi, cold);
                if call {
                    // Both at once.
                    self.eip::<B>(o, V::Num(0));
                    self.a.mov(W, VALUE, AT);
                    self.a.ldr(1, Reg(1), CPU, Self::segment::<B>(CS, offset_of!(Segment, selector)));
                    self.a.bfi(W, VALUE, Reg(1), 16, 16);
                    self.top::<B>(4);
                    self.find::<B>(SS as u8, AT, 2, true, cold);
                    self.a.str_at(2, VALUE, MEM, Reg(1));
                    self.set_sp::<B>(AT);
                }
                self.set_segment::<B>(CS, FB);
                self.a.mov(W, AT, FA);
                self.leave::<B>(if i.memory { Way::Any } else { Way::Fixed });
                return false;
            }
            RetFar => {
                self.settle::<B>();
                let (cold, _) = self.cold(k, size, Job::Fail);
                self.is_real::<B>(CS, cold);
                self.top::<B>(0);
                self.load_or::<B>(SS as u8, AT, size, cold);
                self.a.mov(W, FA, VALUE);
                self.a.ldr(2, Reg(1), CPU, Self::segment::<B>(CS, offset_of!(Segment, limit)));
                self.a.cmp(W, FA, Reg(1));
                self.a.b_if(Cond::Hi, cold);
                self.top::<B>(0u32.wrapping_sub(1 << size));
                self.load_or::<B>(SS as u8, AT, size, cold);
                self.a.and_ones(VALUE, VALUE, 0, 16);
                self.set_segment::<B>(CS, VALUE);
                let more = self.number(o, false, Reg(7));
                let more = self.in_reg(more, Reg(7));
                self.a.add(W, Reg(9), guest(4), more);
                self.a.add_num(W, Reg(9), Reg(9), 2 << size);
                self.set_sp::<B>(Reg(9));
                self.a.mov(W, AT, FA);
                self.leave::<B>(Way::Any);
                return false;
            }
            Other => {
                self.settle::<B>();
                if o.ends {
                    let (cold, _) = self.cold(k, size, Job::Fail);
                    self.a.b(cold);
                    return false;
                }
                let (cold, back) = self.whole::<B>(k, size);
                self.a.b(cold);
                self.a.place(back);
            }
        }
        true
    }

    /// Behind this instruction, and so much further: to AT.
    fn eip<B: Bus>(&mut self, o: &Op<B>, further: V) {
        self.a.ldr(2, AT, CPU, field!(eip));
        match further {
            V::Num(n) => self.a.add_any(AT, AT, n.wrapping_add(o.next as u32), Reg(9)),
            v => {
                self.a.add_any(AT, AT, o.next as u32, Reg(9));
                let v = self.in_reg(v, Reg(9));
                self.a.add(W, AT, AT, v);
            }
        }
    }

    fn jump<B: Bus>(&mut self, o: &Op<B>, k: usize, size: u8) {
        let way = self.target(o, k, size);
        self.leave::<B>(way);
    }

    /// AT: where the jump goes.
    fn target<B: Bus>(&mut self, o: &Op<B>, k: usize, size: u8) -> Way {
        let by = self.number(o, false, Reg(7));
        self.eip::<B>(o, by);
        let way = if let V::Num(n) = by { self.way(n.wrapping_add(o.next as u32)) } else { Way::Fixed };
        if size != 2 && way == Way::Near {
            // Around the end of 64 KB it isn't near.
            let (cold, _) = self.cold(k, 0, Job::Fail);
            self.a.lsr_num(W, Reg(1), AT, 16);
            self.a.cbnz(W, Reg(1), cold);
        } else if size != 2 {
            self.a.and_ones(AT, AT, 0, 16);
        }
        self.in_bounds::<B>(k);
        way
    }

    /// AT is in the code's segment, or the interpreter does it.
    fn in_bounds<B: Bus>(&mut self, k: usize) {
        if self.is_flat(CS as u8) {
            return;
        }
        let (cold, _) = self.cold(k, 0, Job::Fail);
        self.a.ldr(2, Reg(1), CPU, field!(seg) + CS * size_of::<Segment>() + offset_of!(Segment, limit));
        self.a.cmp(W, AT, Reg(1));
        self.a.b_if(Cond::Hi, cold);
    }

    /// The block is over, and AT is the new EIP: to the code of the next one if it was here the last time. That one looks whether somebody
    /// has to look around, as `Cpu::follow` does it.
    fn leave<B: Bus>(&mut self, way: Way) {
        let x = |n| Reg(n);
        let (cs, out) = (field!(seg) + CS * size_of::<Segment>(), self.a.label());
        self.hold();
        self.a.str(2, AT, CPU, field!(eip));
        let flat = self.is_flat(CS as u8);
        if !flat {
            self.a.ldr(2, x(3), CPU, cs + offset_of!(Segment, limit));
            self.a.add_num(X, x(5), AT, crate::blocks::NEAR_END);
            self.a.cmp(X, x(5), x(3));
            self.a.b_if(Cond::Hi, out);
        }
        if way == Way::Near {
            let jump = self.a.label();
            self.a.adr(x(9), jump);
            self.a.place(jump);
            // Until `native::go_on` knows better.
            self.a.b_far(self.at.here, self.at.gone);
        } else {
            if flat {
                self.a.mov(W, x(4), AT);
            } else {
                self.a.ldr(2, x(4), CPU, cs + offset_of!(Segment, base));
                self.a.add(W, x(4), x(4), AT);
            }
            if way == Way::Any {
                self.a.eor_by(W, x(3), x(4), x(4), Shift::Lsr(11));
                self.a.and_ones(x(3), x(3), 0, JUMPS.trailing_zeros() as u8);
                self.a.mov_num(X, x(9), self.at.jumps as u64);
                self.a.add_by(X, x(9), x(9), x(3), Shift::Lsl(4));
            } else {
                self.a.mov_num(X, x(9), self.exits as u64);
                self.exits += 8 * WAY;
            }
            self.a.ldr(2, x(6), CPU, field!(blocks) + offset_of!(Blocks<B>, stamp));
            self.a.ldp(X, x(7), x(16), x(9), 0);
            self.a.add_by(X, x(4), x(4), x(6), Shift::Lsl(32));
            self.a.cmp(X, x(7), x(4));
            self.a.b_if(Cond::Ne, out);
            self.a.br(x(16));
        }
        if way != Way::Near || !flat {
            // The rest is the same for all of them.
            self.a.place(out);
            let (cold, _) = self.cold(0, 0, Job::Follow);
            self.a.b(cold);
        }
    }

    /// Of a way out to so many bytes behind the block's beginning. In the same page it is the same place in `mem` for whoever comes here.
    fn way(&self, to: u32) -> Way {
        if self.at.place.wrapping_add(to) >> 12 == self.at.place >> 12 { Way::Near } else { Way::Fixed }
    }


    /// Carry and overflow of a product in register 8.
    fn product<B: Bus>(&mut self, size: u8) {
        let x = |n| Reg(n);
        self.a.sbfx(X, x(11), x(8), 0, bits(size));
        self.a.cmp(X, x(11), x(8));
        self.a.cset(x(6), Cond::Ne);
        self.a.lsl_num(W, x(7), x(6), 31);
        self.set_all::<B>(x(11), x(6), x(7));
    }

    /// Register 8 becomes the result.
    fn shift<B: Bus>(&mut self, o: &Op<B>, op: u8, size: u8, a: Reg, needed: bool) {
        // Its number may be 0 when the program has changed it; `look` has seen to it that it isn't now.
        let (n, x) = ((o.imm.get() & 31) as u8, |n| Reg(n));
        self.state = State::Dead;
        let top = bits(size) - 1;
        match op {
            4 => {
                self.a.mov(W, x(6), a);
                self.a.lsl_num(X, x(8), x(6), n);
                if needed {
                    self.a.ubfx(X, x(12), x(8), bits(size), 1);
                    self.a.eor_by(W, x(2), x(12), x(8), Shift::Lsr(top));
                    self.a.lsl_num(W, x(2), x(2), 31);
                }
            }
            5 => {
                if needed {
                    self.a.ubfx(W, x(12), a, n - 1, 1);
                    self.a.ubfx(W, x(2), a, top, 1);
                    self.a.lsl_num(W, x(2), x(2), 31);
                }
                self.a.lsr_num(W, x(8), a, n);
            }
            _ => {
                let a = self.with_sign(a, size, x(6));
                if needed {
                    self.a.ubfx(W, x(12), a, n - 1, 1);
                }
                self.a.asr_num(W, x(8), a, n);
            }
        }
        if needed {
            let r = self.with_sign(x(8), size, x(11));
            self.set_all::<B>(r, x(12), if op == 7 { ZR } else { x(2) });
        }
    }

    /// By CL. By nothing the flags stay as they are.
    fn shift_by<B: Bus>(&mut self, o: &Op<B>, op: u8, size: u8) {
        self.settle::<B>();
        let x = |n| Reg(n);
        let (n, less, done) = (x(9), x(7), self.a.label());
        self.a.and_ones(n, guest(1), 0, 5);
        self.a.cbz(W, n, done);
        let a = self.reg(o.rm, size, FA);
        let top = bits(size) - 1;
        if op == 4 {
            self.a.mov(W, x(6), a);
            self.a.lsl(X, x(8), x(6), n);
            self.a.ubfx(X, x(12), x(8), bits(size), 1);
            self.a.eor_by(W, x(2), x(12), x(8), Shift::Lsr(top));
            self.a.lsl_num(W, x(2), x(2), 31);
        } else {
            self.a.sub_num(W, less, n, 1);
            let a = if op == 7 { self.with_sign(a, size, x(6)) } else { a };
            if op == 7 {
                self.a.asr(W, x(12), a, less);
                self.a.asr(W, x(8), a, n);
            } else {
                self.a.lsr(W, x(12), a, less);
                self.a.ubfx(W, x(2), a, top, 1);
                self.a.lsl_num(W, x(2), x(2), 31);
                self.a.lsr(W, x(8), a, n);
            }
            self.a.and_ones(x(12), x(12), 0, 1);
        }
        let r = self.with_sign(x(8), size, x(11));
        self.set_all::<B>(r, x(12), if op == 7 { ZR } else { x(2) });
        self.set_reg(o.rm, size, x(8));
        self.a.place(done);
    }

    /// By a number, through the carry only by one: only carry and overflow change, which are in `Cpu::flags`. Register 8 becomes the result.
    fn turn<B: Bus>(&mut self, op: u8, size: u8, a: Reg, by: u8) {
        let (x, top, f) = (|n| Reg(n), bits(size) - 1, field!(flags));
        if by > 1 {
            // To the right by this. The shorter ones are twice in the register for it.
            let right = if op == 0 { (32 - by) % bits(size) } else { by % bits(size) };
            if size == 2 {
                self.a.extr(W, x(8), a, a, right);
            } else {
                self.a.ubfx(W, x(6), a, 0, bits(size));
                self.a.orr_by(W, x(6), x(6), x(6), Shift::Lsl(bits(size)));
                self.a.lsr_num(W, x(8), x(6), right);
            }
            if op == 0 {
                self.a.ubfx(W, x(12), x(8), 0, 1);
                self.a.eor_by(W, x(2), x(12), x(8), Shift::Lsr(top));
            } else {
                self.a.ubfx(W, x(12), x(8), top, 1);
                self.a.eor_by(W, x(2), x(12), x(8), Shift::Lsr(top - 1));
            }
            self.a.lsl_num(W, x(2), x(2), 31);
            self.a.stp(W, x(12), x(2), CPU, (f + CARRY) as isize);
            return;
        }
        // What comes in at the other end.
        if op > 1 {
            self.a.ldr(2, x(6), CPU, f + CARRY);
        } else {
            self.a.ubfx(W, x(6), a, if op == 0 { top } else { 0 }, 1);
        }
        self.a.ubfx(W, x(12), a, if op & 1 == 0 { top } else { 0 }, 1);
        if op & 1 == 0 {
            self.a.orr_by(W, x(8), x(6), a, Shift::Lsl(1));
            self.a.eor_by(W, x(2), x(12), x(8), Shift::Lsr(top));
        } else {
            self.a.lsr_num(W, x(8), a, 1);
            self.a.orr_by(W, x(8), x(8), x(6), Shift::Lsl(top));
            self.a.lsr_num(W, x(2), x(8), top - 1);
            self.a.eor_by(W, x(2), x(2), x(8), Shift::Lsr(top));
        }
        self.a.lsl_num(W, x(2), x(2), 31);
        self.a.stp(W, x(12), x(2), CPU, (f + CARRY) as isize);
    }

    fn shift_double<B: Bus>(&mut self, o: &Op<B>, left: bool, needed: bool) {
        let (n, x) = ((o.imm.get() & 31) as u8, |n| Reg(n));
        let (a, b) = (guest(o.rm), guest(o.reg));
        self.state = State::Dead;
        if left {
            self.a.extr(W, x(8), a, b, 32 - n);
        } else {
            self.a.extr(W, x(8), b, a, n);
        }
        if needed {
            self.a.ubfx(W, x(12), a, if left { 32 - n } else { n - 1 }, 1);
            self.a.eor(W, x(2), a, x(8));
            self.set_all::<B>(x(8), x(12), x(2));
        }
        self.set_reg(o.rm, 2, x(8));
    }

    // Behind the code.

    fn cold_ones<B: Bus>(&mut self, ops: &[Op<B>], plain: Run<B>, pairs: &mut Vec<Pair<B>>, at: usize) {
        let out = self.at.out;
        let x = |n| Reg(n);
        let cpu = |t: &mut Self| t.a.mov(X, x(0), CPU);
        let mut seeks = core::mem::take(&mut self.seeks);
        for s in seeks.drain(..) {
            self.a.place(s.from);
            self.a.mov_num(X, x(12), Self::segment::<B>(s.seg as usize, 0) as u64);
            self.a.add(X, x(12), x(12), CPU);
            self.a.mov_num(W, x(11), 1 << s.size);
            self.a.mov_num(W, x(17), (1 << (1 << s.size)) - 1);
            self.call(self.at.beside);
            self.a.cbz(X, x(9), s.found);
            self.a.b(s.other);
        }
        self.seeks = seeks;
        let mut list = core::mem::take(&mut self.cold);
        for c in list.drain(..) {
            self.a.place(c.from);
            let op = &raw const ops[c.op];
            let finish = |t: &mut Self, what: u64, op: Option<*const Op<B>>| {
                if let Some(op) = op {
                    t.a.mov_num(X, x(0), op as u64);
                }
                if what != FOLLOW {
                    // They are where the interpreter looks for them.
                    t.a.mov_num(W, FK, 0);
                }
                t.a.mov_num(X, x(1), what);
                t.a.b_far(at, out);
            };
            match c.job {
                Job::Fail => {
                    self.work_out::<B>(c.state);
                    finish(self, PLAIN, Some(op));
                }
                Job::Follow => {
                    // Register 9 is where the next block belongs.
                    self.a.mov(X, x(0), x(9));
                    finish(self, FOLLOW, None);
                }
                Job::Whole => {
                    self.work_out::<B>(c.state);
                    registers::<B>(&mut self.a, false);
                    cpu(self);
                    // What may change in it isn't copied beforehand.
                    if !ops[c.op].loose.get() && pairs.len() < pairs.capacity() {
                        let run = if c.op == 0 { plain } else { ops[c.op].run.get() };
                        pairs.push(native::pair(&ops[c.op], run));
                        self.a.mov_num(X, x(1), pairs[pairs.len() - 1].as_ptr() as u64);
                        self.call(native::whole::<B> as *const () as usize);
                    } else {
                        self.a.mov_num(X, x(1), op as u64);
                        self.call(native::whole_anew::<B> as *const () as usize);
                    }
                    self.a.mov(X, x(9), x(0));
                    registers::<B>(&mut self.a, true);
                    self.a.cbz(W, x(9), c.back);
                    // Not done, or the block isn't the same any more.
                    let done = self.a.label();
                    self.a.tbnz(x(9), 0, done);
                    finish(self, RUN, Some(op.wrapping_add(1)));
                    self.a.place(done);
                    finish(self, DONE, None);
                }
                Job::Load(seg) | Job::Store { seg, .. } => {
                    if matches!(c.job, Job::Store { .. }) {
                        self.a.mov_num(X, x(12), Self::segment::<B>(seg as usize, 0) as u64);
                        self.a.add(X, x(12), x(12), CPU);
                        self.a.mov_num(W, x(11), 1 << c.size);
                        self.call(self.at.planes);
                        self.a.cbz(X, x(9), c.back);
                    }
                    self.a.stp(W, FA, FB, ZR, KEPT);
                    self.a.stp(W, FR, AT, ZR, KEPT + 8);
                    self.a.stp(W, TO, FK, ZR, KEPT + 16);
                    self.work_out::<B>(c.state);
                    self.a.mov(W, x(1), AT);
                    self.a.mov_num(W, x(2), (seg | c.size << 4) as u64);
                    self.a.mov(W, x(3), VALUE);
                    cpu(self);
                    let loads = matches!(c.job, Job::Load(_));
                    self.call(if loads { native::load::<B> as *const () as usize } else { native::store::<B> as *const () as usize });
                    self.a.mov(X, x(9), x(0));
                    self.a.ldp(W, FA, FB, ZR, KEPT);
                    self.a.ldp(W, FR, AT, ZR, KEPT + 8);
                    self.a.ldp(W, TO, FK, ZR, KEPT + 16);
                    if loads {
                        self.a.mov(W, VALUE, x(9));
                        self.a.lsr_num(X, x(9), x(9), 32);
                    }
                    self.a.cbz(W, x(9), c.back);
                    let changed = self.a.label();
                    self.a.tbz(x(9), 0, changed);
                    finish(self, FAULT, Some(op));
                    self.a.place(changed);
                    if let Job::Store { push, .. } = c.job {
                        if ops[c.op].ends {
                            // It is over anyway, and whoever looks for the next block sees what has changed.
                            self.a.b(c.back);
                        } else {
                            if push {
                                self.state = State::Dead;
                                self.set_sp::<B>(AT);
                            }
                            finish(self, RUN, Some(op.wrapping_add(1)));
                        }
                    }
                }
            }
        }
        self.cold = list;
    }

    fn call(&mut self, to: usize) {
        self.a.mov_num(X, Reg(16), to as u64);
        self.a.blr(Reg(16));
    }
}
