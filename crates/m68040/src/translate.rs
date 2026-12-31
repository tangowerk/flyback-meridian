//! Makes ARM code of a block that was decoded, exactly as `ops.rs` does it. What isn't here is run by its function there, from within the code.
//!
//! All sixteen registers of the 68040 are in registers for as long as blocks go on to one another, and so are the condition codes, as the ARM has
//! them: N, Z, C and V in bits 31 to 28 of FL, X in FX. They are only worked out if somebody might see them ([`State`], `needs`).
//!
//! An instruction with an operand in memory looks into the table of pages. Whatever isn't usual there happens before anything has changed: so its
//! function does all of it, or says why not, and the code goes on behind it.

use alloc::vec::Vec;
use core::mem::{offset_of, size_of};

use luneo_beam_jit::{Asm, Cond, Label, Reg, Shift, Size::*, ZR};

use crate::blocks::{Ea, Op};
use crate::decode::{AFTER, BEFORE, LONG, NOTHING};
use crate::memory::{Entry, WRITE};
use crate::ops::*;
use crate::{A7, Bus, Cpu, Flags, PC, ZERO, native};

/// How code comes back, in register 0. In register 1: the place of the way out, or 0 (FOLLOW); the instruction (all that come after it).
/// The time is over, at the beginning of the next block.
pub(crate) const OVER: u64 = 0;
/// A block is done, and nobody knows the next one yet.
pub(crate) const FOLLOW: u64 = 1;
/// This instruction is for its function.
pub(crate) const PLAIN: u64 = 2;
/// It wasn't possible.
pub(crate) const FAULT: u64 = 3;
/// It is done, and somebody has to look around.
pub(crate) const STOP: u64 = 4;

/// Room on the stack: twelve registers, and where a call comes back to.
const FRAME: u32 = 112;
const BACK: usize = 96;

/// 0 to 6 and 30 are free at any time.
const AT: Reg = Reg(0);
/// The place in memory after `find`, which also changes 2 and 3.
const PLACE: Reg = Reg(1);
const VALUE: Reg = Reg(4);
const X5: Reg = Reg(5);
const X6: Reg = Reg(6);
const X30: Reg = Reg(30);
/// Instructions until somebody has to look: 64 bits, with a sign.
const LEFT: Reg = Reg(7);
const FL: Reg = Reg(16);
const FX: Reg = Reg(17);
/// Where the block begins.
const PCR: Reg = Reg(18);
const CPU: Reg = Reg(27);
const MEM: Reg = Reg(28);
/// The part of the table of pages for who runs now.
const PAGES: Reg = Reg(29);

/// Bits of FL.
const N: u8 = 31;
const Z: u8 = 30;
const C: u8 = 29;
const V: u8 = 28;

/// D0 to D7, A0 to A7.
const fn guest(n: u8) -> Reg {
    let n = n & 15;
    Reg(if n < 8 { 19 + n } else { n })
}

macro_rules! field {
    ($($f:tt)*) => { offset_of!(Cpu<B>, $($f)*) };
}

/// Where the condition codes are. X is always in FX.
#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Held,
    /// Those of a number of this size in a register of the 68040: C and V are 0.
    Logic(u8, u8),
    /// Always the same.
    Known(u32),
    /// Nobody asks before they are set again.
    Dead,
}

/// What the ARM's own flags are at the moment.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fresh {
    No,
    /// The same as FL.
    Same,
    /// The same but for C, which is the other way round after a subtraction.
    Borrow,
}

/// What an instruction is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    /// Also to memory; and of an address register.
    Alu(u8),
    AluA(u8),
    Mov,
    MovA,
    Tst,
    Clr,
    Neg,
    Not,
    Lea,
    Pea,
    Jmp,
    Jsr,
    Rts,
    Bra,
    Bcc(u8),
    Dbcc(u8),
    Scc(u8),
    Shift(u8),
    /// From this size.
    Ext(u8),
    Swap,
    Exg,
    Link,
    Unlk,
    Mul(bool),
    Bit(u8),
    MovemOut,
    MovemIn,
    Nop,
    /// Its function does it.
    Other,
}
use What::*;

#[derive(Clone, Copy)]
struct Insn {
    what: What,
    size: u8,
}

fn look<B: Bus>(o: &Op<B>) -> Insn {
    let code = o.code;
    let size = (code >> 6 & 3) as u8;
    let (high, way, mode) = (code >> 9 & 7, code >> 6 & 7, code >> 3 & 7);
    let wide = if way == 3 { 1 } else { 2 };
    let of = |what, size| Insn { what, size };
    let other = of(Other, 2);
    if o.a.kind == NOTHING || o.a.kind == FULL || o.b.kind == FULL {
        return other;
    }
    match code >> 12 {
        0 if code & 0x138 == 0x108 => other,
        0 if code & 0x100 != 0 || high == 4 => of(Bit(size), 0),
        0 if size == 3 || high == 7 || code & 0x3F == 0x3C => other,
        0 => of(Alu([OR, AND, SUB, ADD, OR, EOR, CMP, CMP][high as usize]), size),
        // The second address comes from a register that the first one changes.
        1..=3 if way != 1 && matches!(o.a.kind, POST | PRE) && is_memory(&o.b) && (o.b.reg == o.a.reg || o.b.index == o.a.reg) => other,
        n @ 1..=3 => of(if way == 1 { MovA } else { Mov }, [0, 0, 2, 1][n as usize]),
        4 => match code {
            _ if code & 0xFF8 == 0x9C0 => of(Ext(0), 2),
            _ if way == 7 => of(Lea, 2),
            _ if code & 0x100 != 0 => other,
            0x4E50..=0x4E57 => of(Link, 2),
            0x4E58..=0x4E5F => of(Unlk, 2),
            0x4E71 => of(Nop, 2),
            0x4E74 | 0x4E75 => of(Rts, 2),
            _ => match (high, size) {
                (0..=3 | 5, 3) => other,
                (1, _) => of(Clr, size),
                (2, _) => of(Neg, size),
                (3, _) => of(Not, size),
                (4, 0) if mode == 1 => of(Link, 2),
                (4, 1) if mode == 0 => of(Swap, 2),
                (4, 1) => of(Pea, 2),
                (4, 2) if mode == 0 => of(Ext(0), 1),
                (4, 3) if mode == 0 => of(Ext(1), 2),
                (4, 2 | 3) => of(MovemOut, size - 1),
                (5, _) => of(Tst, size),
                (6, 2 | 3) => of(MovemIn, size - 1),
                (7, 2) => of(Jsr, 2),
                (7, 3) => of(Jmp, 2),
                _ => other,
            },
        },
        5 if size == 3 && mode == 1 => if o.a.disp & 1 != 0 { other } else { of(Dbcc((code >> 8 & 15) as u8), 1) },
        5 if size == 3 && mode == 7 && code & 7 > 1 => other,
        5 if size == 3 => of(Scc((code >> 8 & 15) as u8), 0),
        5 => {
            let f = if code & 0x100 == 0 { ADD } else { SUB };
            if o.b.kind == REG && o.b.reg >= 8 { of(AluA(f), 2) } else { of(Alu(f), size) }
        }
        6 => match (code >> 8 & 15) as u8 {
            1 => of(Jsr, 2),
            _ if o.a.disp & 1 != 0 => other,
            0 => of(Bra, 2),
            condition => of(Bcc(condition), 2),
        },
        7 => of(Mov, 2),
        8 if matches!(way, 3 | 7) || matches!(way, 4..=6) && mode < 2 => other,
        8 => of(Alu(OR), size),
        12 if matches!(way, 3 | 7) => of(Mul(way == 7), 1),
        12 if way == 4 && mode < 2 => other,
        12 if matches!(way, 5 | 6) && mode < 2 => of(Exg, 2),
        12 => of(Alu(AND), size),
        n @ (9 | 11 | 13) if matches!(way, 3 | 7) => of(AluA([SUB, CMP, ADD][(n as usize - 9) / 2]), wide),
        9 | 13 if way >= 4 && mode < 2 => other,
        11 if way >= 4 && mode == 1 => other,
        11 if way >= 4 => of(Alu(EOR), size),
        n @ (9 | 11 | 13) => of(Alu([SUB, CMP, ADD][(n as usize - 9) / 2]), size),
        14 if size == 3 => other,
        14 => {
            let kind = [ASR, LSR, ROXR, ROR][(code >> 3 & 3) as usize];
            let kind = if code & 0x100 != 0 { kind - 1 } else { kind };
            if matches!(kind, ROXL | ROXR) || matches!(kind, ROL | ROR) && o.a.kind != IMM { other } else { of(Shift(kind), size) }
        }
        _ => other,
    }
}

/// What somebody may ask for after an instruction.
#[derive(Clone, Copy, Default)]
struct Needs {
    codes: bool,
    x: bool,
}

const fn is_memory(e: &Ea) -> bool {
    e.kind >= POST
}

impl Insn {
    /// Its function may do it, or it isn't possible: the codes have to be as they were before it. Or it asks for them itself.
    fn asks<B: Bus>(&self, o: &Op<B>) -> bool {
        match self.what {
            Lea | Nop => false,
            Other | Pea | Jmp | Jsr | Rts | Bra | Bcc(_) | Dbcc(_) | Scc(_) | Link | Unlk | Bit(_) | MovemOut | MovemIn => true,
            _ => is_memory(&o.a) || is_memory(&o.b),
        }
    }

    fn sets_codes(&self) -> bool {
        matches!(self.what, Alu(_) | AluA(CMP) | Mov | Tst | Clr | Neg | Not | Shift(_) | Ext(_) | Swap | Mul(_))
    }

    fn sets_x<B: Bus>(&self, o: &Op<B>) -> bool {
        // By a number from a register: that may be 0, and X stays.
        matches!(self.what, Alu(ADD | SUB) | Neg) || matches!(self.what, Shift(ASL | ASR | LSL | LSR)) && o.a.kind == IMM
    }
}

/// An operand that isn't in memory (any more).
#[derive(Clone, Copy, PartialEq)]
enum Val {
    /// Above its size there may be something else.
    In(Reg),
    Num(u32),
}
use Val::{In, Num};

/// Behind the code, as it is seldom needed: the function of an instruction.
struct Cold<B: Bus> {
    from: Label,
    back: Label,
    /// Before it.
    state: State,
    /// After it.
    fresh: Fresh,
    op: *const Op<B>,
}

/// A way out: a jump that `native.rs` changes when it knows where to.
struct Exit {
    from: Label,
    /// Where in the code. `None`: one that looks for its goal each time.
    site: Option<usize>,
}

pub(crate) struct Made {
    /// In words: where whoever goes on to this block comes in, and what that jumps to when the block is gone.
    pub chained: usize,
    pub gone: usize,
}

/// Addresses of what all code has in common.
#[derive(Clone, Copy, Default)]
pub(crate) struct Places {
    pub enter: usize,
    pub out: usize,
    pub whole: usize,
    /// Of [`JUMPS`]: for each an address with a stamp, and where its code is.
    pub jumps: usize,
}

/// A power of 2.
pub(crate) const JUMPS: usize = 1 << JUMP_BITS;
const JUMP_BITS: u8 = 11;

/// Where this address has its place in there.
pub(crate) fn jump_slot(pc: u32) -> usize {
    (pc >> 1 ^ pc >> 12) as usize & (JUMPS - 1)
}

#[derive(Default)]
pub(crate) struct Translator {
    a: Asm,
}

/// Everything that code of all blocks has in common, as places in it: the first three of [`Places`]. It will be at `at`.
pub(crate) fn frame<B: Bus>(t: &mut Translator) -> [usize; 3] {
    t.a.clear();
    let a = &mut t.a;
    let saved = |i: u8| (Reg(19 + 2 * i), Reg(20 + 2 * i), 16 * i as isize);
    let enter = a.len();
    a.sub_num(X, ZR, ZR, FRAME);
    for (x, y, at) in (0..6).map(saved) {
        a.stp(X, x, y, ZR, at);
    }
    a.mov(X, CPU, Reg(0));
    a.mov(X, MEM, Reg(2));
    a.mov(X, PAGES, Reg(3));
    a.mov(X, X30, Reg(1));
    load_all::<B>(a);
    a.br(X30);
    let whole = a.len();
    a.str(3, X30, ZR, BACK);
    save_all::<B>(a);
    a.mov(X, Reg(1), Reg(0));
    a.mov(X, Reg(0), CPU);
    a.mov_num(X, Reg(2), native::whole::<B> as *const () as usize as u64);
    a.blr(Reg(2));
    let bad = a.label();
    a.cbnz(X, Reg(0), bad);
    load_all::<B>(a);
    a.ldr(3, X30, ZR, BACK);
    a.ret();
    let out = a.len();
    save_all::<B>(a);
    // Registers are saved already, and 1 is what `whole` says.
    a.place(bad);
    for (x, y, at) in (0..6).map(saved) {
        a.ldp(X, x, y, ZR, at);
    }
    a.add_num(X, ZR, ZR, FRAME);
    a.ret();
    [enter, out, whole]
}

const F_N: usize = offset_of!(Flags, n);
const F_Z: usize = offset_of!(Flags, z);
const F_V: usize = offset_of!(Flags, v);
const F_C: usize = offset_of!(Flags, c);
const F_X: usize = offset_of!(Flags, x);

/// Changes 0 to 5.
fn load_all<B: Bus>(a: &mut Asm) {
    for n in (0..16).step_by(2) {
        a.ldp(W, guest(n), guest(n + 1), CPU, (field!(r) + 4 * n as usize) as isize);
    }
    a.ldr(2, PCR, CPU, field!(r) + 4 * PC);
    a.ldr(3, Reg(0), CPU, field!(count));
    a.ldr(3, Reg(1), CPU, field!(until));
    three_64(a, LEFT, Reg(1), Reg(0));
    let f = field!(f);
    a.ldr(2, FL, CPU, f + F_N);
    a.ldr(2, Reg(1), CPU, f + F_Z);
    a.ldr(2, Reg(2), CPU, f + F_V);
    a.ldr(2, Reg(3), CPU, f + F_C);
    a.ldr(2, FX, CPU, f + F_X);
    a.and_ones(FL, FL, N, 1);
    a.cmp_num(W, Reg(1), 0);
    a.cset(Reg(1), Cond::Eq);
    a.orr_by(W, FL, FL, Reg(1), Shift::Lsl(Z));
    a.orr_by(W, FL, FL, Reg(3), Shift::Lsl(C));
    a.lsr_num(W, Reg(2), Reg(2), 31);
    a.orr_by(W, FL, FL, Reg(2), Shift::Lsl(V));
}

/// Changes 2 to 5.
fn save_all<B: Bus>(a: &mut Asm) {
    for n in (0..16).step_by(2) {
        a.stp(W, guest(n), guest(n + 1), CPU, (field!(r) + 4 * n as usize) as isize);
    }
    a.str(2, PCR, CPU, field!(r) + 4 * PC);
    a.ldr(3, Reg(3), CPU, field!(until));
    three_64(a, Reg(3), Reg(3), LEFT);
    a.str(3, Reg(3), CPU, field!(count));
    let f = field!(f);
    a.and_ones(Reg(2), FL, N, 1);
    a.str(2, Reg(2), CPU, f + F_N);
    // Not 0 unless Z is set.
    a.mvn(W, Reg(2), FL);
    a.ubfx(W, Reg(2), Reg(2), Z, 1);
    a.str(2, Reg(2), CPU, f + F_Z);
    a.ubfx(W, Reg(2), FL, V, 1);
    a.lsl_num(W, Reg(2), Reg(2), 31);
    a.str(2, Reg(2), CPU, f + F_V);
    a.ubfx(W, Reg(2), FL, C, 1);
    a.str(2, Reg(2), CPU, f + F_C);
    a.str(2, FX, CPU, f + F_X);
}

/// d = a - b, of 64 bits.
fn three_64(a: &mut Asm, d: Reg, x: Reg, y: Reg) {
    a.sub(X, d, x, y);
}

const fn bits(size: u8) -> u8 {
    8 << size
}

const fn above(size: u8) -> u8 {
    32 - bits(size)
}

impl Translator {
    pub fn asm(&mut self) -> &mut Asm {
        &mut self.a
    }

    /// `ops`: all of the block, which lies at `place` in `Cpu::mem` and has `len` bytes. `here`: where the code will be.
    pub fn block<B: Bus>(&mut self, ops: &[Op<B>], place: u32, len: u32, places: Places, here: usize) -> Made {
        self.a.clear();
        let mut one = One { a: &mut self.a, state: State::Held, fresh: Fresh::No, used: None, cold: Vec::new(), exits: Vec::new(), places, here, place };
        one.block(ops, len)
    }
}

/// The work on one block.
struct One<'a, B: Bus> {
    a: &'a mut Asm,
    state: State,
    fresh: Fresh,
    /// If the instruction may need its function: where that is.
    used: Option<Label>,
    cold: Vec<Cold<B>>,
    exits: Vec<Exit>,
    places: Places,
    here: usize,
    place: u32,
}

impl<B: Bus> One<'_, B> {
    fn block(&mut self, ops: &[Op<B>], len: u32) -> Made {
        let insns: Vec<Insn> = ops.iter().map(look).collect();
        // The first instruction becomes a jump when the block is gone.
        let chained = self.a.len();
        let over = self.a.label();
        self.a.cmp_num(X, LEFT, 0);
        self.a.b_if(Cond::Le, over);
        self.a.sub_num(X, LEFT, LEFT, ops.len() as u32);
        let mut is_over = false;
        for (k, (o, i)) in ops.iter().zip(&insns).enumerate() {
            let mut needs = Needs { codes: true, x: true };
            let (mut codes, mut x) = (false, false);
            for (o, i) in ops[k + 1..].iter().zip(&insns[k + 1..]) {
                if i.asks(o) {
                    break;
                }
                if i.sets_codes() && !codes {
                    (needs.codes, codes) = (false, true);
                }
                if i.sets_x(o) && !x {
                    (needs.x, x) = (false, true);
                }
            }
            is_over = self.one(o, i, needs, k + 1 == ops.len());
        }
        if !is_over {
            self.settle();
            self.exit(len);
        }
        self.cold_ones();
        self.a.place(over);
        self.leave(OVER, 0);
        let gone = self.a.len();
        self.leave(FOLLOW, self.here + 4 * chained);
        Made { chained, gone }
    }

    /// Goes back to Rust.
    fn leave(&mut self, how: u64, what: usize) {
        self.a.mov_num(X, Reg(1), what as u64);
        self.a.mov_num(X, Reg(0), how);
        self.a.b_far(self.here, self.places.out);
    }

    fn cold_ones(&mut self) {
        for cold in core::mem::take(&mut self.cold) {
            self.a.place(cold.from);
            self.state = cold.state;
            self.settle();
            self.call_whole(cold.op);
            match cold.fresh {
                Fresh::No => {}
                Fresh::Same => self.a.flags_from(FL),
                Fresh::Borrow => {
                    self.a.eor_ones(X5, FL, C, 1);
                    self.a.flags_from(X5);
                }
            }
            self.a.b(cold.back);
        }
        for exit in core::mem::take(&mut self.exits) {
            self.a.place(exit.from);
            self.leave(FOLLOW, exit.site.map_or(0, |site| self.here + 4 * site));
        }
    }

    fn call_whole(&mut self, op: *const Op<B>) {
        self.a.mov_num(X, Reg(0), op as usize as u64);
        self.a.bl_far(self.here, self.places.whole);
    }

    // Condition codes.

    /// They are in FL from here on.
    fn settle(&mut self) {
        match self.state {
            State::Held => return,
            State::Logic(n, size) => self.see(guest(n), size),
            State::Known(v) => {
                self.a.mov_num(W, FL, v as u64);
                self.fresh = Fresh::No;
            }
            State::Dead => {}
        }
        self.state = State::Held;
    }

    /// N and Z of a number, C and V are 0.
    fn see(&mut self, r: Reg, size: u8) {
        self.a.adds_by(W, ZR, ZR, r, Shift::Lsl(above(size)));
        self.a.flags_to(FL);
        self.fresh = Fresh::Same;
    }

    /// Those of a result that is in a register of the 68040, or only here.
    fn logic(&mut self, r: Val, size: u8, needs: Needs) {
        self.state = match r {
            _ if !needs.codes => State::Dead,
            Num(v) => {
                let v = v << above(size);
                State::Known((v >> 31) << N | ((v == 0) as u32) << Z)
            }
            In(r) => match (0..16).find(|n| guest(*n) == r) {
                Some(n) => State::Logic(n, size),
                None => {
                    self.see(r, size);
                    State::Held
                }
            },
        };
    }

    /// Before this register changes.
    fn touch(&mut self, n: u8) {
        if matches!(self.state, State::Logic(m, _) if m == n) {
            self.settle();
        }
    }

    /// Goes there if a condition is true. They must be in FL.
    fn jump_when(&mut self, condition: u8, to: Label) {
        debug_assert!(self.state == State::Held);
        use Cond::*;
        let borrow = self.fresh == Fresh::Borrow;
        let cond = match condition {
            0 => return self.a.b(to),
            1 => return,
            _ if self.fresh == Fresh::No => None,
            2 | 3 if !borrow => None,
            4 | 5 if !borrow => Some([Lo, Hs][condition as usize - 4]),
            _ => Some([Hi, Ls, Hs, Lo, Ne, Eq, Vc, Vs, Pl, Mi, Ge, Lt, Gt, Le][condition as usize - 2]),
        };
        if let Some(cond) = cond {
            return self.a.b_if(cond, to);
        }
        let (bit, r) = match condition >> 1 {
            1 => {
                self.a.and_ones(X5, FL, C, 2);
                return if condition & 1 == 0 { self.a.cbz(W, X5, to) } else { self.a.cbnz(W, X5, to) };
            }
            2 => (C, FL),
            3 => (Z, FL),
            4 => (V, FL),
            5 => (N, FL),
            n => {
                self.a.eor_by(W, X5, FL, FL, Shift::Lsl(N - V));
                if n == 7 {
                    self.a.orr_by(W, X5, X5, FL, Shift::Lsl(N - Z));
                }
                (N, X5)
            }
        };
        if condition & 1 == 0 { self.a.tbz(r, bit, to) } else { self.a.tbnz(r, bit, to) }
    }

    // Operands.

    /// The address, in a register. No register of the 68040 changes. `free` is used if there is something to calculate; X6 as well.
    fn address(&mut self, e: &Ea, free: Reg) -> Reg {
        let base = match e.reg as usize {
            PC => Some(PCR),
            ZERO => None,
            _ => Some(guest(e.reg)),
        };
        let disp = match e.kind {
            POST => 0,
            PRE => e.disp.wrapping_neg(),
            _ => e.disp,
        };
        debug_assert!(e.how & (BEFORE | AFTER) == 0);
        let mut at = base;
        if e.kind == INDEX && e.index as usize != ZERO {
            let (index, by) = (guest(e.index), e.how & 3);
            let base = at.unwrap_or(ZR);
            if e.how & LONG != 0 {
                self.a.add_by(W, free, base, index, Shift::Lsl(by));
            } else if base == ZR {
                // There it would be the stack pointer.
                self.a.sbfx(W, free, index, 0, 16);
                self.a.lsl_num(W, free, free, by);
            } else {
                self.a.add_half(free, base, index, by);
            }
            at = Some(free);
        }
        match at {
            None => {
                self.a.mov_num(W, free, disp as u64);
                free
            }
            Some(r) if disp == 0 => r,
            Some(r) => {
                self.a.add_any(free, r, disp, X6);
                free
            }
        }
    }

    /// PLACE becomes where that is in `Cpu::mem`: so many bytes in one page. All else is for the instruction's function.
    fn find(&mut self, at: Reg, bytes: u32, write: bool) {
        let cold = self.other_way();
        let (x2, x3) = (Reg(2), Reg(3));
        self.fresh = Fresh::No;
        self.a.ubfx(W, x3, at, 12, 8);
        self.a.add_by(X, x3, PAGES, x3, Shift::Lsl(3));
        self.a.ldr(3, x2, x3, if write { WRITE * size_of::<Entry>() } else { 0 });
        self.a.sub(W, x3, at, x2);
        self.a.cmp_num(W, x3, 0x1000 - bytes);
        self.a.b_if(Cond::Hi, cold);
        self.a.add_by(X, PLACE, at, x2, Shift::Lsr(32));
    }

    fn other_way(&mut self) -> Label {
        let a = &mut *self.a;
        *self.used.get_or_insert_with(|| a.label())
    }

    /// From PLACE, nothing above its size.
    fn fetch(&mut self, to: Reg, size: u8) {
        self.a.ldr_at(size, to, MEM, PLACE);
        self.turn(to, to, size);
    }

    /// The bytes the other way round.
    fn turn(&mut self, to: Reg, from: Reg, size: u8) {
        match size {
            0 if to == from => {}
            0 => self.a.mov(W, to, from),
            1 => self.a.rev16(to, from),
            _ => self.a.rev(W, to, from),
        }
    }

    /// To PLACE. Changes X6.
    fn bring(&mut self, v: Val, size: u8) {
        let from = match v {
            Num(v) => {
                let v = match size {
                    0 => v & 0xFF,
                    1 => (v as u16).swap_bytes() as u32,
                    _ => v.swap_bytes(),
                };
                if v == 0 {
                    ZR
                } else {
                    self.a.mov_num(W, X6, v as u64);
                    X6
                }
            }
            In(r) if size == 0 || r == ZR => r,
            In(r) => {
                self.turn(X6, r, size);
                X6
            }
        };
        self.a.str_at(size, from, MEM, PLACE);
    }

    /// (An)+ and -(An) change the register.
    fn commit(&mut self, e: &Ea) {
        if !matches!(e.kind, POST | PRE) {
            return;
        }
        self.touch(e.reg);
        let r = guest(e.reg);
        if e.kind == POST { self.a.add_num(W, r, r, e.disp) } else { self.a.sub_num(W, r, r, e.disp) }
    }

    /// The operand, and its register has changed. Out of memory it comes to `free`.
    fn take(&mut self, e: &Ea, size: u8, free: Reg) -> Val {
        match e.kind {
            REG => In(guest(e.reg)),
            IMM => Num(e.disp),
            _ => {
                let at = self.address(e, AT);
                self.find(at, 1 << size, false);
                self.commit(e);
                self.fetch(free, size);
                In(free)
            }
        }
    }

    /// The lower part of a register.
    fn set(&mut self, n: u8, size: u8, v: Val) {
        self.touch(n);
        let to = guest(n);
        match v {
            Num(v) if size == 2 => self.a.mov_num(W, to, v as u64),
            Num(v) => {
                let v = v & mask(size);
                let from = if v == 0 { ZR } else { X6 };
                if v != 0 {
                    self.a.mov_num(W, X6, v as u64);
                }
                self.a.bfi(W, to, from, 0, bits(size));
            }
            In(r) if size == 2 => {
                if r != to {
                    self.a.mov(W, to, r);
                }
            }
            In(r) => self.a.bfi(W, to, r, 0, bits(size)),
        }
    }

    fn in_reg(&mut self, v: Val, free: Reg) -> Reg {
        match v {
            In(r) => r,
            Num(0) => ZR,
            Num(n) => {
                self.a.mov_num(W, free, n as u64);
                free
            }
        }
    }

    /// With its sign, as 32 bits.
    fn signed(&mut self, v: Val, size: u8, free: Reg) -> Val {
        match v {
            Num(v) => Num(signed(v, size)),
            In(r) if size < 2 => {
                self.a.sbfx(W, free, r, 0, bits(size));
                In(free)
            }
            v => v,
        }
    }

    /// d + s or d - s. The result is in `to`, for smaller sizes in the upper bits of X5; without `needs` in the lower ones. True: in the upper.
    fn sum(&mut self, f: u8, size: u8, d: Val, s: Val, to: Reg, needs: Needs) -> bool {
        let up = above(size);
        if !needs.codes && !needs.x {
            // C and V aren't asked for: the lower bits are right anyway.
            let to = if size == 2 { to } else { X5 };
            match (d, s) {
                (In(d), Num(n)) if d != ZR => self.a.add_any(to, d, if f == ADD { n } else { n.wrapping_neg() }, X6),
                _ => {
                    let (d, s) = (self.in_reg(d, X5), self.in_reg(s, X6));
                    if f == ADD { self.a.add(W, to, d, s) } else { self.a.sub(W, to, d, s) }
                }
            }
            return false;
        }
        let mut d = self.in_reg(d, X5);
        let mut to = to;
        if up != 0 {
            to = if to == ZR { ZR } else { X5 };
            if d != ZR {
                self.a.lsl_num(W, X5, d, up);
                d = X5;
            }
        }
        match s {
            Num(n) if n << up < 0x1000 && d != ZR => if f == ADD { self.a.adds_num(W, to, d, n << up) } else { self.a.subs_num(W, to, d, n << up) },
            Num(n) => {
                let s = self.in_reg(Num(n << up), X6);
                if f == ADD { self.a.adds_by(W, to, d, s, Shift::Lsl(0)) } else { self.a.subs_by(W, to, d, s, Shift::Lsl(0)) }
            }
            In(s) => if f == ADD { self.a.adds_by(W, to, d, s, Shift::Lsl(up)) } else { self.a.subs_by(W, to, d, s, Shift::Lsl(up)) },
        }
        self.fresh = if f == ADD { Fresh::Same } else { Fresh::Borrow };
        if needs.codes {
            self.a.flags_to(FL);
            if f != ADD {
                self.a.eor_ones(FL, FL, C, 1);
            }
        }
        if needs.x && f != CMP {
            self.a.cset(FX, if f == ADD { Cond::Hs } else { Cond::Lo });
        }
        self.state = if needs.codes { State::Held } else { State::Dead };
        up != 0
    }

    /// d and, or, exclusive or s.
    fn mix(&mut self, f: u8, d: Reg, s: Val, to: Reg) {
        let s = self.in_reg(s, X6);
        match f {
            AND => self.a.and(W, to, d, s),
            OR => self.a.orr(W, to, d, s),
            _ => self.a.eor(W, to, d, s),
        }
    }

    // The ways out.

    /// To this address, counted from the block's beginning.
    fn exit(&mut self, by: u32) {
        self.a.add_any(PCR, PCR, by, X5);
        self.go_on(Some(self.place.wrapping_add(by)));
    }

    /// PCR is where the next block begins, and `place` is that in memory if it is always the same.
    fn go_on(&mut self, place: Option<u32>) {
        let from = self.a.label();
        // In the same page it stays right whatever happens to addresses.
        if place.is_some_and(|p| (p ^ self.place) >> 12 == 0) {
            let site = self.a.len();
            self.a.b(from);
            self.exits.push(Exit { from, site: Some(site) });
            return;
        }
        let x = |n| Reg(n);
        self.a.eor_by(W, x(1), PCR, PCR, Shift::Lsr(11));
        self.a.ubfx(W, x(1), x(1), 1, JUMP_BITS);
        self.a.mov_num(X, x(2), self.places.jumps as u64);
        self.a.add_by(X, x(1), x(2), x(1), Shift::Lsl(4));
        self.a.ldp(X, x(2), x(3), x(1), 0);
        self.a.ldr(3, x(4), CPU, field!(stamp));
        self.a.orr(X, x(4), x(4), PCR);
        self.a.cmp(X, x(2), x(4));
        self.a.b_if(Cond::Ne, from);
        self.a.br(x(3));
        self.exits.push(Exit { from, site: None });
    }

    // Instructions.

    /// True: the block is over, and goes on somewhere.
    fn one(&mut self, o: &Op<B>, i: &Insn, needs: Needs, is_last: bool) -> bool {
        let ends = matches!(i.what, Jmp | Jsr | Rts | Bra | Bcc(_) | Dbcc(_));
        if ends || matches!(i.what, Other | Scc(_) | Bit(_)) {
            self.settle();
        }
        let before = self.state;
        if i.sets_codes() {
            self.state = State::Dead;
        }
        self.used = None;
        let next = self.a.label();
        let mut is_over = false;
        match i.what {
            Other if is_last => {
                self.leave(PLAIN, core::ptr::from_ref(o) as usize);
                is_over = true;
            }
            Jmp | Jsr | Rts => {
                let place = self.jump(o, i.what);
                self.a.place(next);
                self.fresh = Fresh::No;
                self.go_on(place);
                is_over = true;
            }
            Bra => {
                self.exit(o.a.disp);
                is_over = true;
            }
            Bcc(condition) => {
                let yes = self.a.label();
                self.jump_when(condition, yes);
                self.exit(o.next as u32);
                self.a.place(yes);
                self.exit(o.a.disp);
                is_over = true;
            }
            Dbcc(condition) => {
                let (done, n) = (self.a.label(), guest(o.b.reg));
                self.jump_when(condition, done);
                self.a.and_ones(X5, n, 0, 16);
                self.a.sub_num(W, X6, X5, 1);
                self.a.bfi(W, n, X6, 0, 16);
                self.a.cbz(W, X5, done);
                self.exit(o.a.disp);
                self.a.place(done);
                self.exit(o.next as u32);
                is_over = true;
            }
            _ => self.simple(o, i, needs),
        }
        if let Some(from) = self.used {
            if !matches!(i.what, Jmp | Jsr | Rts) {
                self.a.place(next);
            }
            self.cold.push(Cold { from, back: next, state: before, fresh: self.fresh, op: o });
        } else if !matches!(i.what, Jmp | Jsr | Rts) {
            self.a.place(next);
        }
        is_over
    }

    /// Up to where PCR is the new address. Where that is in memory, if it is known.
    fn jump(&mut self, o: &Op<B>, what: What) -> Option<u32> {
        if what == Rts {
            self.find(guest(A7 as u8), 4, false);
            self.fetch(VALUE, 2);
            let cold = self.other_way();
            self.a.tbnz(VALUE, 0, cold);
            self.a.add_any(guest(A7 as u8), guest(A7 as u8), o.a.disp.wrapping_add(4), X6);
            self.a.mov(W, PCR, VALUE);
            return None;
        }
        let e = &o.a;
        let fixed = (e.kind == DISP && e.reg as usize == PC && e.disp & 1 == 0).then_some(e.disp);
        let to = if fixed.is_some() { ZR } else { self.address(e, X5) };
        if fixed.is_none() {
            let cold = self.other_way();
            self.a.tbnz(to, 0, cold);
        }
        if what == Jsr {
            self.a.add_num(W, VALUE, PCR, o.next as u32);
            self.push(VALUE);
        }
        match fixed {
            Some(by) => self.a.add_any(PCR, PCR, by, X6),
            // The stack pointer has changed meanwhile.
            None if to == guest(A7 as u8) && what == Jsr => self.a.add_num(W, PCR, to, 4),
            None => self.a.mov(W, PCR, to),
        }
        fixed.map(|by| self.place.wrapping_add(by))
    }

    /// The stack pointer has changed after it.
    fn push(&mut self, r: Reg) {
        let sp = guest(A7 as u8);
        self.a.sub_num(W, AT, sp, 4);
        self.find(AT, 4, true);
        self.bring(In(r), 2);
        self.touch(A7 as u8);
        self.a.mov(W, sp, AT);
    }

    /// All that doesn't jump.
    fn simple(&mut self, o: &Op<B>, i: &Insn, needs: Needs) {
        let size = i.size;
        let sp = guest(A7 as u8);
        match i.what {
            Nop => {}
            // The codes are as before, and what `find` needs changes nothing of the 68040.
            Other => {
                self.call_whole(o);
                self.fresh = Fresh::No;
            }
            Mov => self.mov(o, size, needs),
            MovA => {
                self.touch(o.b.reg);
                let to = guest(o.b.reg);
                let v = self.take(&o.a, size, to);
                let v = self.signed(v, size, to);
                self.set(o.b.reg, 2, v);
            }
            Lea => {
                self.touch(o.b.reg);
                let at = self.address(&o.a, guest(o.b.reg));
                self.set(o.b.reg, 2, In(at));
            }
            Pea => {
                let at = self.address(&o.a, VALUE);
                self.push(at);
            }
            Tst => {
                let v = self.take(&o.a, size, VALUE);
                self.logic(v, size, needs);
            }
            Clr => {
                self.put(&o.b, size, Num(0));
                self.logic(Num(0), size, needs);
            }
            Alu(f) => self.alu(o, f, size, needs),
            AluA(f) => {
                let v = self.take(&o.a, size, VALUE);
                let v = self.signed(v, size, VALUE);
                let r = guest(o.b.reg);
                if f == CMP {
                    if needs.codes {
                        self.sum(CMP, 2, In(r), v, ZR, Needs { x: false, ..needs });
                    }
                } else {
                    self.touch(o.b.reg);
                    self.sum(f, 2, In(r), v, r, Needs::default());
                }
            }
            Neg => {
                let v = self.change(&o.b, size);
                let to = if is_memory(&o.b) { X5 } else { v };
                let is_up = self.sum(SUB, size, Num(0), In(v), to, needs);
                self.finish(&o.b, size, is_up);
            }
            Not => {
                let v = self.change(&o.b, size);
                self.a.mvn(W, if o.b.kind == REG && size == 2 { v } else { X5 }, v);
                self.finish(&o.b, size, false);
                self.logic(In(if o.b.kind == REG { v } else { X5 }), size, needs);
            }
            Ext(from) => {
                let r = guest(o.b.reg);
                self.a.sbfx(W, X5, r, 0, bits(from));
                self.set(o.b.reg, size, In(X5));
                self.logic(In(r), size, needs);
            }
            Swap => {
                let r = guest(o.b.reg);
                self.a.extr(W, r, r, r, 16);
                self.logic(In(r), 2, needs);
            }
            Exg => {
                self.touch(o.a.reg);
                self.touch(o.b.reg);
                let (a, b) = (guest(o.a.reg), guest(o.b.reg));
                self.a.mov(W, X5, a);
                self.a.mov(W, a, b);
                self.a.mov(W, b, X5);
            }
            Link => {
                let r = guest(o.b.reg);
                self.a.sub_num(W, AT, sp, 4);
                self.find(AT, 4, true);
                self.bring(In(if r == sp { AT } else { r }), 2);
                self.touch(o.b.reg);
                self.touch(A7 as u8);
                self.a.mov(W, r, AT);
                self.a.add_any(sp, AT, o.a.disp, X6);
            }
            Unlk => {
                let r = guest(o.b.reg);
                self.find(r, 4, false);
                self.fetch(VALUE, 2);
                self.touch(o.b.reg);
                self.touch(A7 as u8);
                self.a.add_num(W, sp, r, 4);
                self.a.mov(W, r, VALUE);
            }
            Mul(is_signed) => {
                let s = self.take(&o.a, 1, VALUE);
                let (r, s) = (guest(o.b.reg), self.in_reg(s, X6));
                let two = [(X5, r), (VALUE, s)];
                two.iter().for_each(|(to, from)| if is_signed { self.a.sbfx(W, *to, *from, 0, 16) } else { self.a.ubfx(W, *to, *from, 0, 16) });
                self.a.mul(W, r, X5, VALUE);
                self.logic(In(r), 2, needs);
            }
            Shift(f) => self.shift(o, f, size, needs),
            Scc(condition) => {
                let yes = self.a.label();
                self.a.mov_num(W, VALUE, 0xFF);
                self.jump_when(condition, yes);
                self.a.mov_num(W, VALUE, 0);
                self.a.place(yes);
                self.put(&o.b, 0, In(VALUE));
            }
            Bit(f) => self.bit(o, f),
            MovemOut => self.movem_out(o, size),
            MovemIn => self.movem_in(o, size),
            Jmp | Jsr | Rts | Bra | Bcc(_) | Dbcc(_) => {}
        }
    }

    /// To a register or to memory.
    fn put(&mut self, e: &Ea, size: u8, v: Val) {
        if e.kind == REG {
            return self.set(e.reg, size, v);
        }
        let at = self.address(e, AT);
        self.find(at, 1 << size, true);
        self.bring(v, size);
        self.commit(e);
    }

    /// An operand that becomes another one: its register, or VALUE, and PLACE stays where it goes back to.
    fn change(&mut self, e: &Ea, size: u8) -> Reg {
        if e.kind == REG {
            return guest(e.reg);
        }
        let at = self.address(e, AT);
        self.find(at, 1 << size, true);
        self.fetch(VALUE, size);
        VALUE
    }

    /// The new one from X5, or already in its register if that is so large.
    fn finish(&mut self, e: &Ea, size: u8, is_up: bool) {
        let up = above(size);
        if e.kind == REG {
            match size {
                2 => {}
                _ if is_up => self.a.bfxil(W, guest(e.reg), X5, up, bits(size)),
                _ => self.a.bfi(W, guest(e.reg), X5, 0, bits(size)),
            }
            return;
        }
        if is_up {
            self.a.lsr_num(W, X5, X5, up);
        }
        self.bring(In(X5), size);
        self.commit(e);
    }

    fn mov(&mut self, o: &Op<B>, size: u8, needs: Needs) {
        let (a, b) = (&o.a, &o.b);
        if is_memory(a) && is_memory(b) {
            let at = self.address(a, AT);
            self.find(at, 1 << size, false);
            self.a.ldr_at(size, VALUE, MEM, PLACE);
            let to = self.address(b, AT);
            self.find(to, 1 << size, true);
            // As it lies there.
            self.a.str_at(size, VALUE, MEM, PLACE);
            self.commit(a);
            self.commit(b);
            if needs.codes {
                self.turn(VALUE, VALUE, size);
            }
            return self.logic(In(VALUE), size, needs);
        }
        if b.kind == REG {
            let v = if is_memory(a) && size == 2 {
                self.take(a, 2, guest(b.reg))
            } else {
                self.take(a, size, VALUE)
            };
            self.set(b.reg, size, v);
            return self.logic(if a.kind == IMM { v } else { In(guest(b.reg)) }, size, needs);
        }
        let v = match a.kind {
            IMM => Num(a.disp),
            _ => In(guest(a.reg)),
        };
        let at = self.address(b, AT);
        self.find(at, 1 << size, true);
        self.bring(v, size);
        let is_lost = matches!(b.kind, POST | PRE) && v == In(guest(b.reg));
        if is_lost {
            self.a.mov(W, VALUE, guest(b.reg));
        }
        self.commit(b);
        self.logic(if is_lost { In(VALUE) } else { v }, size, needs);
    }

    fn alu(&mut self, o: &Op<B>, f: u8, size: u8, needs: Needs) {
        let is_sum = matches!(f, ADD | SUB | CMP);
        if o.b.kind != REG && f == CMP {
            // CMPI: only read.
            let d = self.take(&o.b, size, VALUE);
            if needs.codes {
                self.sum(CMP, size, d, Num(o.a.disp), ZR, Needs { x: false, ..needs });
            }
            return;
        }
        let s = self.take(&o.a, size, VALUE);
        if f == CMP {
            if needs.codes {
                self.sum(CMP, size, In(guest(o.b.reg)), s, ZR, Needs { x: false, ..needs });
            }
            return;
        }
        let d = self.change(&o.b, size);
        let in_place = o.b.kind == REG && size == 2;
        let to = if in_place { d } else { X5 };
        if is_sum {
            let is_up = self.sum(f, size, In(d), s, to, needs);
            self.finish(&o.b, size, is_up);
            return;
        }
        self.mix(f, d, s, to);
        self.finish(&o.b, size, false);
        self.logic(In(if o.b.kind == REG { d } else { X5 }), size, needs);
    }

    fn shift(&mut self, o: &Op<B>, f: u8, size: u8, needs: Needs) {
        let (r, up, len) = (guest(o.b.reg), above(size), bits(size));
        let (carry, value) = (X6, X5);
        let wants = needs.codes || needs.x && !matches!(f, ROL | ROR);
        self.fresh = Fresh::No;
        if o.a.kind != IMM {
            return self.shift_by(o, f, size, needs);
        }
        let n = o.a.disp as u8;
        let (mut over, mut is_up) = (false, false);
        match f {
            ASL | LSL => {
                // At the top, what goes out falls out by itself.
                let mut from = r;
                if up != 0 {
                    self.a.lsl_num(W, value, r, up);
                    from = value;
                }
                if wants {
                    self.a.ubfx(W, carry, from, 32 - n, 1);
                }
                if f == ASL && needs.codes {
                    // The sign, and all that come to its place, have to be the same.
                    self.a.asr_num(W, VALUE, from, 31 - n);
                    self.a.add_num(W, VALUE, VALUE, 1);
                    self.a.cmp_num(W, VALUE, 1);
                    self.a.cset(VALUE, Cond::Hi);
                    over = true;
                }
                self.a.lsl_num(W, value, from, n);
                is_up = true;
            }
            ASR | LSR => {
                if wants {
                    self.a.ubfx(W, carry, r, n - 1, 1);
                }
                match (f == ASR, n >= len) {
                    (true, all) => {
                        let from = if all { len - 1 } else { n };
                        self.a.sbfx(W, value, r, from, len - from);
                    }
                    (_, true) => self.a.mov_num(W, value, 0),
                    _ => self.a.ubfx(W, value, r, n, len - n),
                }
            }
            _ => {
                let by = if f == ROL { len - n } else { n } & (len - 1);
                if size == 2 {
                    self.a.extr(W, value, r, r, by);
                } else {
                    self.a.ubfx(W, value, r, 0, len);
                    self.a.orr_by(W, value, value, value, Shift::Lsl(len));
                    self.a.ubfx(W, value, value, by, len);
                }
                if wants {
                    self.a.ubfx(W, carry, value, if f == ROL { 0 } else { len - 1 }, 1);
                }
            }
        }
        if is_up && up != 0 { self.a.bfxil(W, r, value, up, len) } else { self.a.bfi(W, r, value, 0, len) }
        if needs.x && !matches!(f, ROL | ROR) {
            self.a.mov(W, FX, carry);
        }
        if needs.codes {
            self.see(r, size);
            self.a.orr_by(W, FL, FL, carry, Shift::Lsl(C));
            if over {
                self.a.orr_by(W, FL, FL, VALUE, Shift::Lsl(V));
            }
            (self.state, self.fresh) = (State::Held, Fresh::No);
        }
    }

    /// The number is in a register: 0 to 63.
    fn shift_by(&mut self, o: &Op<B>, f: u8, size: u8, needs: Needs) {
        let (r, len) = (guest(o.b.reg), bits(size));
        let (n, wide, result, carry, x2) = (AT, VALUE, X5, X6, Reg(2));
        self.a.and_ones(n, guest(o.a.reg), 0, 6);
        match f {
            ASL | LSL => {
                self.a.ubfx(X, wide, r, 0, len);
                self.a.lsl(X, result, wide, n);
                self.a.ubfx(X, carry, result, len, 1);
                if f == ASL && needs.codes {
                    // As with a fixed number; more than there are bits: whether there was anything.
                    let (some, done) = (self.a.label(), self.a.label());
                    self.a.sbfx(W, Reg(3), r, 0, len);
                    self.a.cmp_num(W, n, len as u32);
                    self.a.b_if(Cond::Lo, some);
                    self.a.cmp_num(W, wide, 0);
                    self.a.cset(x2, Cond::Ne);
                    self.a.b(done);
                    self.a.place(some);
                    self.a.mov_num(W, x2, len as u64 - 1);
                    self.a.sub(W, x2, x2, n);
                    self.a.asr(W, Reg(3), Reg(3), x2);
                    self.a.add_num(W, Reg(3), Reg(3), 1);
                    self.a.cmp_num(W, Reg(3), 1);
                    self.a.cset(x2, Cond::Hi);
                    self.a.place(done);
                }
            }
            _ => {
                if f == ASR { self.a.sbfx(X, wide, r, 0, len) } else { self.a.ubfx(X, wide, r, 0, len) }
                if f == ASR { self.a.asr(X, result, wide, n) } else { self.a.lsr(X, result, wide, n) }
                // One place less: the lowest bit is the one that went out last. For 0 it doesn't count.
                self.a.sub_num(W, carry, n, 1);
                if f == ASR { self.a.asr(X, carry, wide, carry) } else { self.a.lsr(X, carry, wide, carry) }
                self.a.and_ones(carry, carry, 0, 1);
            }
        }
        // Nothing goes out for 0, and X stays.
        self.a.cmp_num(W, n, 0);
        if needs.x {
            self.a.csel(W, FX, FX, carry, Cond::Eq);
        }
        self.a.csel(W, carry, ZR, carry, Cond::Eq);
        self.a.bfi(W, r, result, 0, len);
        if needs.codes {
            self.see(r, size);
            self.a.orr_by(W, FL, FL, carry, Shift::Lsl(C));
            if f == ASL {
                self.a.orr_by(W, FL, FL, x2, Shift::Lsl(V));
            }
            (self.state, self.fresh) = (State::Held, Fresh::No);
        }
    }

    /// Only Z becomes another one.
    fn bit(&mut self, o: &Op<B>, f: u8) {
        let (e, is_reg) = (&o.b, o.b.kind == REG);
        let v = match e.kind {
            REG => guest(e.reg),
            IMM => {
                self.a.mov_num(W, VALUE, e.disp as u64);
                VALUE
            }
            _ if f == BTST => {
                self.take(e, 0, VALUE);
                VALUE
            }
            _ => self.change(e, 0),
        };
        let limit = if is_reg { 5 } else { 3 };
        // The bit alone in the lowest place, and then where it was.
        if o.a.kind == IMM {
            let n = o.a.disp as u8 & ((1 << limit) - 1);
            self.a.ubfx(W, X6, v, n, 1);
            let to = if is_reg { v } else { X5 };
            match f {
                BCHG => self.a.eor_ones(to, v, n, 1),
                BSET => self.a.orr_ones(to, v, n, 1),
                BCLR => {
                    if to != v {
                        self.a.mov(W, to, v);
                    }
                    self.a.bfi(W, to, ZR, n, 1);
                }
                _ => {}
            }
        } else {
            self.a.and_ones(AT, guest(o.a.reg), 0, limit);
            self.a.lsr(W, X6, v, AT);
            let to = if is_reg { v } else { X5 };
            if f != BTST {
                self.a.mov_num(W, Reg(2), 1);
                self.a.lsl(W, Reg(2), Reg(2), AT);
                match f {
                    BCHG => self.a.eor(W, to, v, Reg(2)),
                    BSET => self.a.orr(W, to, v, Reg(2)),
                    _ => self.a.bic(W, to, v, Reg(2)),
                }
            }
        }
        // Set if the bit was 0.
        self.a.mvn(W, X6, X6);
        self.a.bfi(W, FL, X6, Z, 1);
        self.fresh = Fresh::No;
        if f != BTST && !is_reg {
            self.bring(In(X5), 0);
            self.commit(e);
        }
    }

    fn movem_out(&mut self, o: &Op<B>, size: u8) {
        let (e, count) = (&o.b, o.ext.count_ones());
        let step = 1u32 << size;
        // The lowest address first: downwards the bits say it the other way round.
        let is_down = e.kind == PRE;
        let list = if is_down { o.ext.reverse_bits() } else { o.ext };
        let at = if is_down {
            self.a.sub_num(W, AT, guest(e.reg), count * step);
            AT
        } else {
            self.address(e, AT)
        };
        if count == 0 {
            return;
        }
        self.find(at, count * step, true);
        self.a.add_long(PLACE, MEM, PLACE);
        let mut regs = (0..16u8).filter(|n| list >> n & 1 != 0);
        let mut place = 0;
        while let Some(n) = regs.next() {
            let turned = |me: &mut Self, n: u8, free: Reg| {
                let mut from = guest(n);
                if is_down && n == e.reg {
                    me.a.sub_num(W, free, from, step);
                    from = free;
                }
                me.turn(free, from, size);
            };
            turned(self, n, X5);
            match if size == 2 { regs.next() } else { None } {
                Some(m) => {
                    turned(self, m, X6);
                    self.a.stp(W, X5, X6, PLACE, place as isize);
                    place += 8;
                }
                None => {
                    self.a.str(size, X5, PLACE, place);
                    place += step as usize;
                }
            }
        }
        if is_down {
            self.touch(e.reg);
            self.a.mov(W, guest(e.reg), AT);
        }
    }

    fn movem_in(&mut self, o: &Op<B>, size: u8) {
        let (e, count) = (&o.a, o.ext.count_ones());
        let step = 1u32 << size;
        let at = self.address(e, AT);
        if count == 0 {
            return;
        }
        self.find(at, count * step, false);
        self.a.add_long(PLACE, MEM, PLACE);
        let regs: Vec<u8> = (0..16u8).filter(|n| o.ext >> n & 1 != 0).collect();
        regs.iter().for_each(|n| self.touch(*n));
        if e.kind == POST {
            self.touch(e.reg);
            // It counts more than what is loaded into it.
            self.a.add_num(W, AT, guest(e.reg), count * step);
        }
        let mut place = 0;
        for two in regs.chunks(if size == 2 { 2 } else { 1 }) {
            match two {
                [n, m] => self.a.ldp(W, guest(*n), guest(*m), PLACE, place as isize),
                _ => self.a.ldr(size, guest(two[0]), PLACE, place),
            }
            for n in two.iter().map(|n| guest(*n)) {
                self.turn(n, n, size);
                if size == 1 {
                    self.a.sbfx(W, n, n, 0, 16);
                }
                place += step as usize;
            }
        }
        if e.kind == POST {
            self.a.mov(W, guest(e.reg), AT);
        }
    }
}
