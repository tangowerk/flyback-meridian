//! From the words of an instruction to what has to be done.

use crate::blocks::{Ea, Op, Run};
use crate::ops::*;
use crate::{Bus, PC, ZERO, bits, floating, rare, system};

/// Words that an instruction may have.
pub(crate) const LONGEST: usize = 11;

/// Of [`Ea::how`]: all 32 bits of the index count; an address is read from memory after the index was added, or before.
pub(crate) const LONG: u8 = 4;
pub(crate) const BEFORE: u8 = 8;
pub(crate) const AFTER: u8 = 16;

/// Of [`Ea::kind`]: there is no such instruction.
pub(crate) const NOTHING: u8 = 7;

pub(crate) enum Decoded<B: Bus> {
    Op(Op<B>, Ends),
    /// It has more words than there were.
    More,
}

/// Whether the block ends with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ends {
    Not,
    /// It says where the program goes on.
    Jump,
    /// The program goes on behind it, but something is another than before: memory, or who may interrupt.
    Look,
    Both,
}

/// Sets of addressing modes, one bit each: Dn, An, (An), (An)+, -(An), d(An), d(An,Xn), abs.w, abs.l, d(PC), d(PC,Xn), #.
const ALL: u16 = 0xFFF;
const DATA: u16 = 0xFFD;
const DATA_PLACE: u16 = 0x7FD;
const CHANGE: u16 = 0x1FF;
const DATA_CHANGE: u16 = 0x1FD;
const MEMORY_CHANGE: u16 = 0x1FC;
const CONTROL: u16 = 0x7E4;
const CONTROL_CHANGE: u16 = 0x1E4;

struct Words<'a> {
    words: &'a [u16],
    used: usize,
    /// Of the first word, in the block.
    at: u16,
    short: bool,
}

impl Words<'_> {
    fn next(&mut self) -> u16 {
        let word = self.words.get(self.used).copied();
        self.short |= word.is_none();
        self.used += 1;
        word.unwrap_or(0)
    }

    fn long(&mut self) -> u32 {
        (self.next() as u32) << 16 | self.next() as u32
    }

    /// A number of 16 bits with its sign.
    fn short(&mut self) -> u32 {
        self.next() as i16 as u32
    }

    /// Of the next word, in the block.
    fn here(&self) -> u32 {
        self.at as u32 + 2 * self.used as u32
    }

    /// The operand of an instruction's lower six bits, `size` 0 to 2.
    fn ea(&mut self, code: u16, size: u8, modes: u16) -> Option<Ea> {
        self.ea_of(code >> 3 & 7, code & 7, 1 << size, modes)
    }

    /// `bytes`: how large it is.
    fn ea_of(&mut self, mode: u16, reg: u16, bytes: u32, modes: u16) -> Option<Ea> {
        if modes >> (if mode < 7 { mode } else { 7 + reg }) & 1 == 0 {
            return None;
        }
        let a = 8 + reg as u8;
        // The stack stays even.
        let step = if bytes == 1 && reg == 7 { 2 } else { bytes };
        let ea = |kind, reg, disp| Ea { kind, reg, disp, index: ZERO as u8, ..Ea::default() };
        Some(match (mode, reg) {
            (0, _) => ea(REG, reg as u8, 0),
            (1, _) => ea(REG, a, 0),
            (2, _) => ea(DISP, a, 0),
            (3, _) => ea(POST, a, step),
            (4, _) => ea(PRE, a, step),
            (5, _) => ea(DISP, a, self.short()),
            (6, _) => self.indexed(a, 0),
            (_, 0) => ea(DISP, ZERO as u8, self.short()),
            (_, 1) => ea(DISP, ZERO as u8, self.long()),
            (_, 2) => ea(DISP, PC as u8, self.here().wrapping_add(self.short())),
            (_, 3) => self.indexed(PC as u8, self.here()),
            _ => match bytes {
                1 => number(self.next() as u32 & 0xFF),
                2 => number(self.next() as u32),
                _ => number(self.long()),
            },
        })
    }

    /// With an index, and what the 68020 made of it. `here`: what the program counter adds.
    fn indexed(&mut self, base: u8, here: u32) -> Ea {
        let word = self.next();
        let how = (word >> 9 & 3) as u8 | if word & 0x800 != 0 { LONG } else { 0 };
        let mut ea = Ea { kind: INDEX, reg: base, index: (word >> 12) as u8, how, disp: here.wrapping_add(word as i8 as u32), outer: 0 };
        if word & 0x100 == 0 {
            return ea;
        }
        ea.disp = here;
        if word & 0x80 != 0 {
            (ea.reg, ea.disp) = (ZERO as u8, 0);
        }
        if word & 0x40 != 0 {
            ea.index = ZERO as u8;
        }
        ea.disp = ea.disp.wrapping_add(match word >> 4 & 3 {
            2 => self.short(),
            3 => self.long(),
            _ => 0,
        });
        if word & 3 != 0 {
            ea.kind = FULL;
            // Without an index there is nothing that could come after.
            ea.how |= if word & 0x44 == 4 { AFTER } else { BEFORE };
            ea.outer = match word & 3 {
                2 => self.short(),
                3 => self.long(),
                _ => 0,
            };
        }
        ea
    }
}

/// What comes of an instruction.
struct Made<B: Bus> {
    run: Run<B>,
    a: Ea,
    b: Ea,
    ext: u16,
    ends: Ends,
}

impl<B: Bus> Made<B> {
    fn ext(self, ext: u16) -> Self {
        Self { ext, ..self }
    }
}

fn plain<B: Bus>(run: Run<B>, a: Ea, b: Ea) -> Option<Made<B>> {
    Some(Made { run, a, b, ext: 0, ends: Ends::Not })
}

fn jumps<B: Bus>(run: Run<B>, a: Ea, b: Ea) -> Option<Made<B>> {
    Some(Made { run, a, b, ext: 0, ends: Ends::Jump })
}

fn looks<B: Bus>(run: Run<B>, a: Ea, b: Ea) -> Option<Made<B>> {
    Some(Made { run, a, b, ext: 0, ends: Ends::Look })
}

const NONE: Ea = Ea { disp: 0, outer: 0, reg: 0, index: 0, kind: REG, how: 0 };

fn d(n: u16) -> Ea {
    Ea { reg: (n & 7) as u8, ..NONE }
}

fn a(n: u16) -> Ea {
    Ea { reg: 8 + (n & 7) as u8, ..NONE }
}

fn number(n: u32) -> Ea {
    Ea { kind: IMM, disp: n, ..NONE }
}

/// -(An) and (An)+.
fn step(kind: u8, n: u16, size: u8) -> Ea {
    let n = n & 7;
    Ea { kind, reg: 8 + n as u8, disp: if size == 0 && n == 7 { 2 } else { 1 << size }, ..NONE }
}

/// The function for a size.
macro_rules! sized {
    ($size:expr, $s:ident => $f:expr) => {
        match $size {
            0 => {
                const $s: u8 = 0;
                $f
            }
            1 => {
                const $s: u8 = 1;
                $f
            }
            _ => {
                const $s: u8 = 2;
                $f
            }
        }
    };
}

macro_rules! one_of {
    ($kind:expr, $k:ident => $f:expr, $last:ident, $($n:ident)*) => {
        match $kind {
            $($n => {
                const $k: u8 = $n;
                $f
            })*
            _ => {
                const $k: u8 = $last;
                $f
            }
        }
    };
}

/// The function for a kind of operand.
macro_rules! kinds {
    ($kind:expr, $k:ident => $f:expr) => { one_of!($kind, $k => $f, FULL, REG IMM POST PRE DISP INDEX) };
}

/// The same if it is in memory.
macro_rules! places {
    ($kind:expr, $k:ident => $f:expr) => { one_of!($kind, $k => $f, FULL, POST PRE DISP INDEX) };
}

/// A register or a number into memory, or anything into a register.
fn alu_run<B: Bus, const F: u8>(size: u8, from: u8, to: u8) -> Run<B> {
    if to == REG {
        sized!(size, S => kinds!(from, K => alu::<B, F, S, K, REG>))
    } else if from == REG {
        sized!(size, S => places!(to, D => alu::<B, F, S, REG, D>))
    } else {
        sized!(size, S => places!(to, D => alu::<B, F, S, IMM, D>))
    }
}

fn alu_a_run<B: Bus, const F: u8>(size: u8, from: u8) -> Run<B> {
    if size == 1 { kinds!(from, K => alu_a::<B, F, 1, K>) } else { kinds!(from, K => alu_a::<B, F, 2, K>) }
}

fn mov_run<B: Bus>(size: u8, from: u8, to: u8) -> Run<B> {
    if to == REG {
        sized!(size, S => kinds!(from, K => mov::<B, S, K, REG>))
    } else {
        sized!(size, S => kinds!(from, K => places!(to, D => mov::<B, S, K, D>)))
    }
}

fn shift_run<B: Bus, const F: u8>(size: u8, by: u8) -> Run<B> {
    if by == IMM { sized!(size, S => shift::<B, F, S, IMM>) } else { sized!(size, S => shift::<B, F, S, REG>) }
}

/// Of Bcc: the function that tests a condition.
fn bcc_run<B: Bus>(condition: u16) -> Run<B> {
    macro_rules! all {
        ($($n:literal)*) => { match condition { $($n => bcc::<B, $n>,)* _ => bcc::<B, 15> } };
    }
    all!(2 3 4 5 6 7 8 9 10 11 12 13 14)
}

/// Whether an instruction makes the processor fetch the next ones anew, besides jumps that go somewhere: tracing may want to know.
pub(crate) fn flows(code: u16, ext: u16) -> bool {
    match code {
        // To SR; CAS and CAS2; MOVES.
        0x007C | 0x027C | 0x0A7C | 0x0AC0..=0x0AFF | 0x0CC0..=0x0CFF | 0x0EC0..=0x0EFF | 0x0E00..=0x0EBF => true,
        0x46C0..=0x46FF | 0x4E60..=0x4E6F | 0x4E71..=0x4E75 | 0x4E77 | 0x4E7A | 0x4E7B | 0x4E80..=0x4EFF | 0x6000..=0x61FF => true,
        // FMOVEM, FDBcc, FSAVE and FRESTORE, caches and the MMU.
        0xF200..=0xF23F => ext >> 14 == 3,
        0xF248..=0xF24F | 0xF300..=0xF37F | 0xF400..=0xF5FF => true,
        _ => false,
    }
}

/// From what is there of it. `at`: where that is in the block.
pub(crate) fn decode<B: Bus>(words: &[u16], at: u16) -> Decoded<B> {
    let mut w = Words { words, used: 0, at, short: false };
    let code = w.next();
    let made = make::<B>(&mut w, code);
    if w.short {
        return Decoded::More;
    }
    let (made, used) = match made {
        Some(made) => (made, w.used as u16),
        None => {
            let run = match code >> 12 {
                10 => rare::line_a::<B>,
                15 => rare::line_f::<B>,
                _ => rare::illegal::<B>,
            };
            // With all words that were looked at: if one of them is written, it may be an instruction after all.
            (Made { run, a: Ea { kind: NOTHING, ..NONE }, b: NONE, ext: 0, ends: Ends::Jump }, w.used as u16)
        }
    };
    Decoded::Op(Op { run: made.run, a: made.a, b: made.b, code, ext: made.ext, at, next: at + 2 * used }, made.ends)
}

/// `None`: there is no such instruction.
fn make<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let size = (code >> 6 & 3) as u8;
    let high = code >> 9 & 7;
    // Of those that go both ways: byte, word, long into a register (0 to 2), ADDA.W and the like (3), out of a register (4 to 6), ADDA.L (7).
    let way = code >> 6 & 7;
    let mode = code >> 3 & 7;
    match code >> 12 {
        0 => line_0(w, code),
        1..=3 => {
            let size = [0, 0, 2, 1][(code >> 12) as usize];
            let from = w.ea(code, size, if size == 0 { DATA } else { ALL })?;
            if way == 1 {
                return match size {
                    0 => None,
                    1 => plain(kinds!(from.kind, K => mov_a::<B, 1, K>), from, a(high)),
                    _ => plain(kinds!(from.kind, K => mov_a::<B, 2, K>), from, a(high)),
                };
            }
            let to = w.ea_of(way, high, 1 << size, DATA_CHANGE)?;
            plain(mov_run(size, from.kind, to.kind), from, to)
        }
        4 => line_4(w, code),
        5 if size == 3 && mode == 1 => {
            let to = w.here().wrapping_add(w.short());
            jumps(if to & 1 != 0 { odd_branch } else { dbcc }, number(to), d(code))
        }
        5 if size == 3 && mode == 7 && code & 7 > 1 => {
            // TRAPcc, with a number that means nothing.
            match code & 7 {
                2 => _ = w.next(),
                3 => _ = w.long(),
                4 => {}
                _ => return None,
            }
            plain(rare::trapcc, NONE, NONE)
        }
        5 if size == 3 => plain(scc, NONE, w.ea(code, 0, DATA_CHANGE)?),
        5 => {
            let by = number(if high == 0 { 8 } else { high as u32 });
            let to = w.ea(code, size, if size == 0 { DATA_CHANGE } else { CHANGE })?;
            let run = match (to.kind == REG && to.reg >= 8, code & 0x100 == 0) {
                (true, true) => alu_a_run::<B, ADD>(2, IMM),
                (true, false) => alu_a_run::<B, SUB>(2, IMM),
                (false, true) => alu_run::<B, ADD>(size, IMM, to.kind),
                (false, false) => alu_run::<B, SUB>(size, IMM, to.kind),
            };
            plain(run, by, to)
        }
        6 => {
            let here = w.here();
            let to = here.wrapping_add(match code as u8 {
                0 => w.short(),
                0xFF => w.long(),
                by => by as i8 as u32,
            });
            match code >> 8 & 15 {
                1 => jumps(jsr, Ea { kind: DISP, reg: PC as u8, disp: to, ..NONE }, NONE),
                _ if to & 1 != 0 => jumps(odd_branch, number(to), NONE),
                0 => jumps(bra, number(to), NONE),
                condition => jumps(bcc_run(condition), number(to), NONE),
            }
        }
        7 if code & 0x100 == 0 => plain(mov::<B, 2, IMM, REG>, number(code as i8 as u32), d(high)),
        8 => match (way, mode) {
            (3 | 7, _) => plain(rare::div_word, w.ea(code, 1, DATA)?, d(high)),
            (4, 0) => plain(rare::sbcd, d(code), d(high)),
            (4, 1) => plain(rare::sbcd, step(PRE, code, 0), step(PRE, high, 0)),
            (5 | 6, 0 | 1) => {
                // PACK and UNPK: from two bytes to one, or back.
                let pack = way == 5;
                let ext = w.next();
                let two = if mode == 0 { (d(code), d(high)) } else { (step(PRE, code, pack as u8), step(PRE, high, !pack as u8)) };
                Some(plain(if pack { rare::pack } else { rare::unpk }, two.0, two.1)?.ext(ext))
            }
            (0..=2, _) => {
                let from = w.ea(code, size, DATA)?;
                plain(alu_run::<B, OR>(size, from.kind, REG), from, d(high))
            }
            _ => {
                let to = w.ea(code, size, MEMORY_CHANGE)?;
                plain(alu_run::<B, OR>(size, REG, to.kind), d(high), to)
            }
        },
        12 => match (way, mode) {
            (3, _) => {
                let from = w.ea(code, 1, DATA)?;
                plain(kinds!(from.kind, K => mul::<B, false, K>), from, d(high))
            }
            (7, _) => {
                let from = w.ea(code, 1, DATA)?;
                plain(kinds!(from.kind, K => mul::<B, true, K>), from, d(high))
            }
            (4, 0) => plain(rare::abcd, d(code), d(high)),
            (4, 1) => plain(rare::abcd, step(PRE, code, 0), step(PRE, high, 0)),
            (5, 0) => plain(exg, d(high), d(code)),
            (5, 1) => plain(exg, a(high), a(code)),
            (6, 1) => plain(exg, d(high), a(code)),
            (0..=2, _) => {
                let from = w.ea(code, size, DATA)?;
                plain(alu_run::<B, AND>(size, from.kind, REG), from, d(high))
            }
            _ => {
                let to = w.ea(code, size, MEMORY_CHANGE)?;
                plain(alu_run::<B, AND>(size, REG, to.kind), d(high), to)
            }
        },
        n @ (9 | 13) => {
            let add = n == 13;
            match (way, mode) {
                (3 | 7, _) => {
                    let size = if way == 3 { 1 } else { 2 };
                    let from = w.ea(code, size, ALL)?;
                    plain(if add { alu_a_run::<B, ADD>(size, from.kind) } else { alu_a_run::<B, SUB>(size, from.kind) }, from, a(high))
                }
                (4..=6, 0 | 1) => {
                    let two = if mode == 0 { (d(code), d(high)) } else { (step(PRE, code, size), step(PRE, high, size)) };
                    plain(if add { rare::add_x } else { rare::sub_x }, two.0, two.1)
                }
                (0..=2, _) => {
                    let from = w.ea(code, size, if size == 0 { DATA } else { ALL })?;
                    plain(if add { alu_run::<B, ADD>(size, from.kind, REG) } else { alu_run::<B, SUB>(size, from.kind, REG) }, from, d(high))
                }
                _ => {
                    let to = w.ea(code, size, MEMORY_CHANGE)?;
                    plain(if add { alu_run::<B, ADD>(size, REG, to.kind) } else { alu_run::<B, SUB>(size, REG, to.kind) }, d(high), to)
                }
            }
        }
        11 => match (way, mode) {
            (3 | 7, _) => {
                let size = if way == 3 { 1 } else { 2 };
                let from = w.ea(code, size, ALL)?;
                plain(alu_a_run::<B, CMP>(size, from.kind), from, a(high))
            }
            (4..=6, 1) => plain(rare::cmpm, step(POST, code, size), step(POST, high, size)),
            (0..=2, _) => {
                let from = w.ea(code, size, if size == 0 { DATA } else { ALL })?;
                plain(alu_run::<B, CMP>(size, from.kind, REG), from, d(high))
            }
            _ => {
                let to = w.ea(code, size, DATA_CHANGE)?;
                plain(alu_run::<B, EOR>(size, REG, to.kind), d(high), to)
            }
        },
        14 => line_e(w, code),
        15 => line_f(w, code),
        _ => None,
    }
}

fn line_0<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let size = (code >> 6 & 3) as u8;
    let high = code >> 9 & 7;
    if code & 0x138 == 0x108 {
        let ext = w.next();
        return Some(plain(rare::movep, a(code), d(high))?.ext(ext));
    }
    if code & 0x100 != 0 || high == 4 {
        // A bit, by a register or by a number.
        let by = if code & 0x100 != 0 { d(high) } else { number(w.next() as u32) };
        let modes = match (size, by.kind) {
            (0, REG) => DATA,
            (0, _) => DATA_PLACE,
            _ => DATA_CHANGE,
        };
        let to = w.ea(code, 0, modes)?;
        let run = match (size, by.kind) {
            (0, REG) => bit::<B, BTST, REG>,
            (1, REG) => bit::<B, BCHG, REG>,
            (2, REG) => bit::<B, BCLR, REG>,
            (_, REG) => bit::<B, BSET, REG>,
            (0, _) => bit::<B, BTST, IMM>,
            (1, _) => bit::<B, BCHG, IMM>,
            (2, _) => bit::<B, BCLR, IMM>,
            _ => bit::<B, BSET, IMM>,
        };
        return plain(run, by, to);
    }
    if size == 3 && high < 3 {
        // CMP2 and CHK2.
        let ext = w.next();
        return Some(plain(rare::chk2, w.ea(code, high as u8, CONTROL)?, NONE)?.ext(ext));
    }
    if size == 3 {
        // CAS and CAS2. There is nothing at 3 and 7.
        let size = (high as u8).checked_sub(5).filter(|s| *s < 3)?;
        let ext = w.next();
        if code & 0x3F == 0x3C && size != 0 {
            return Some(plain(rare::cas2, number(w.next() as u32), NONE)?.ext(ext));
        }
        return Some(plain(rare::cas, NONE, w.ea(code, size, MEMORY_CHANGE)?)?.ext(ext));
    }
    if high == 7 {
        let ext = w.next();
        return Some(plain(system::moves, NONE, w.ea(code, size, MEMORY_CHANGE)?)?.ext(ext));
    }
    if code & 0x3F == 0x3C && matches!(high, 0 | 1 | 5) {
        return match size {
            0 => plain(rare::to_ccr, number(w.next() as u32), NONE),
            1 => looks(system::to_sr, number(w.next() as u32), NONE),
            _ => None,
        };
    }
    let by = w.ea_of(7, 4, 1 << size, ALL)?;
    let to = w.ea(code, size, if high == 6 { DATA_PLACE } else { DATA_CHANGE })?;
    let run = match high {
        0 => alu_run::<B, OR>(size, IMM, to.kind),
        1 => alu_run::<B, AND>(size, IMM, to.kind),
        2 => alu_run::<B, SUB>(size, IMM, to.kind),
        3 => alu_run::<B, ADD>(size, IMM, to.kind),
        5 => alu_run::<B, EOR>(size, IMM, to.kind),
        _ => alu_run::<B, CMP>(size, IMM, to.kind),
    };
    plain(run, by, to)
}

fn line_4<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let size = (code >> 6 & 3) as u8;
    let high = code >> 9 & 7;
    let mode = code >> 3 & 7;
    if code & 0xFF8 == 0x9C0 {
        // EXTB, in a place where LEA would have a register.
        return plain(ext::<B, 0, 2>, NONE, d(code));
    }
    if code & 0x1C0 == 0x1C0 {
        let from = w.ea(code, 2, CONTROL)?;
        return plain(one_of!(from.kind, K => lea::<B, K>, FULL, DISP INDEX), from, a(high));
    }
    if code & 0x100 != 0 {
        let size = match size {
            0 => 2,
            2 => 1,
            _ => return None,
        };
        return Some(plain(rare::chk, w.ea(code, size, DATA)?, d(high))?.ext(size as u16));
    }
    match (high, size) {
        (0, 3) => plain(system::from_sr, NONE, w.ea(code, 1, DATA_CHANGE)?),
        (1, 3) => plain(rare::from_ccr, NONE, w.ea(code, 1, DATA_CHANGE)?),
        (2, 3) => plain(rare::to_ccr, w.ea(code, 1, DATA)?, NONE),
        (3, 3) => looks(system::to_sr, w.ea(code, 1, DATA)?, NONE),
        (0, _) => plain(rare::neg_x, NONE, w.ea(code, size, DATA_CHANGE)?),
        (1, _) => {
            let to = w.ea(code, size, DATA_CHANGE)?;
            plain(sized!(size, S => one_of!(to.kind, D => clr::<B, S, D>, FULL, REG POST PRE DISP INDEX)), NONE, to)
        }
        (2, _) => {
            let to = w.ea(code, size, DATA_CHANGE)?;
            plain(sized!(size, S => one_of!(to.kind, D => neg::<B, S, D>, FULL, REG)), NONE, to)
        }
        (3, _) => {
            let to = w.ea(code, size, DATA_CHANGE)?;
            plain(sized!(size, S => one_of!(to.kind, D => not::<B, S, D>, FULL, REG)), NONE, to)
        }
        (4, 0) if mode == 1 => plain(link, number(w.long()), a(code)),
        (4, 0) => plain(rare::nbcd, NONE, w.ea(code, 0, DATA_CHANGE)?),
        (4, 1) if mode == 0 => plain(swap, NONE, d(code)),
        // With a register it would be BKPT, which nobody answers.
        (4, 1) => plain(pea, w.ea(code, 2, CONTROL)?, NONE),
        (4, 2) if mode == 0 => plain(ext::<B, 0, 1>, NONE, d(code)),
        (4, _) if mode == 0 => plain(ext::<B, 1, 2>, NONE, d(code)),
        (4, _) => {
            let list = w.next();
            let to = w.ea(code, size - 1, CONTROL_CHANGE | 0x10)?;
            Some(plain(if size == 2 { movem_out::<B, 1> } else { movem_out::<B, 2> }, NONE, to)?.ext(list))
        }
        // ILLEGAL has the place of a number.
        (5, 3) => plain(rare::tas, NONE, w.ea(code, 0, DATA_CHANGE)?),
        (5, _) => {
            let from = w.ea(code, size, if size == 0 { DATA } else { ALL })?;
            plain(sized!(size, S => kinds!(from.kind, K => tst::<B, S, K>)), from, NONE)
        }
        (6, 0 | 1) => {
            let ext = w.next();
            Some(plain(if size == 0 { rare::mul_long } else { rare::div_long }, w.ea(code, 2, DATA)?, NONE)?.ext(ext))
        }
        (6, _) => {
            let list = w.next();
            let from = w.ea(code, size - 1, CONTROL | 8)?;
            Some(plain(if size == 2 { movem_in::<B, 1> } else { movem_in::<B, 2> }, from, NONE)?.ext(list))
        }
        (_, 2) => jumps(jsr, w.ea(code, 2, CONTROL)?, NONE),
        (_, 3) => jumps(jmp, w.ea(code, 2, CONTROL)?, NONE),
        (_, 1) => line_4e(w, code),
        _ => None,
    }
}

fn line_4e<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    match code {
        0x4E40..=0x4E4F => jumps(rare::trap, NONE, NONE),
        0x4E50..=0x4E57 => plain(link, number(w.short()), a(code)),
        0x4E58..=0x4E5F => plain(unlk, NONE, a(code)),
        0x4E60..=0x4E67 => plain(system::to_usp, a(code), NONE),
        0x4E68..=0x4E6F => plain(system::from_usp, NONE, a(code)),
        0x4E70 => looks(system::reset, NONE, NONE),
        0x4E71 => plain(nop, NONE, NONE),
        0x4E72 => looks(system::stop, number(w.next() as u32), NONE),
        0x4E73 => Some(Made { ends: Ends::Both, ..plain(system::rte, NONE, NONE)? }),
        0x4E74 => jumps(rts, number(w.short()), NONE),
        0x4E75 => jumps(rts, NONE, NONE),
        0x4E76 => plain(rare::trapcc, NONE, NONE),
        0x4E77 => jumps(rare::rtr, NONE, NONE),
        0x4E7A | 0x4E7B => {
            let ext = w.next();
            Some(looks(system::movec, NONE, NONE)?.ext(ext))
        }
        _ => None,
    }
}

fn line_e<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let size = (code >> 6 & 3) as u8;
    let high = code >> 9 & 7;
    if size == 3 && code & 0x800 != 0 {
        // Bit fields. Half of them change something.
        let ext = w.next();
        let change = matches!(code >> 8 & 7, 2 | 4 | 6 | 7);
        let to = w.ea(code, 2, if change { CONTROL_CHANGE } else { CONTROL } | 1)?;
        return Some(plain(if to.kind == REG { bits::in_register } else { bits::in_memory }, NONE, to)?.ext(ext));
    }
    // Arithmetic, logic, with X, around; right and left.
    if size == 3 {
        let run = match (high, code & 0x100 != 0) {
            (0, true) => shift_memory::<B, ASL>,
            (0, false) => shift_memory::<B, ASR>,
            (1, true) => shift_memory::<B, LSL>,
            (1, false) => shift_memory::<B, LSR>,
            (2, true) => shift_memory::<B, ROXL>,
            (2, false) => shift_memory::<B, ROXR>,
            (_, true) => shift_memory::<B, ROL>,
            (_, false) => shift_memory::<B, ROR>,
        };
        return plain(run, NONE, w.ea(code, 1, MEMORY_CHANGE)?);
    }
    let by = if code & 0x20 != 0 { d(high) } else { number(if high == 0 { 8 } else { high as u32 }) };
    let run = match (code >> 3 & 3, code & 0x100 != 0) {
        (0, true) => shift_run::<B, ASL>(size, by.kind),
        (0, false) => shift_run::<B, ASR>(size, by.kind),
        (1, true) => shift_run::<B, LSL>(size, by.kind),
        (1, false) => shift_run::<B, LSR>(size, by.kind),
        (2, true) => shift_run::<B, ROXL>(size, by.kind),
        (2, false) => shift_run::<B, ROXR>(size, by.kind),
        (_, true) => shift_run::<B, ROL>(size, by.kind),
        (_, false) => shift_run::<B, ROR>(size, by.kind),
    };
    plain(run, by, d(code))
}

fn line_f<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let mode = code >> 3 & 7;
    match code >> 6 & 0x3F {
        8 => line_f2(w, code),
        9 => {
            let ext = w.next();
            let made = match (mode, code & 7) {
                (1, _) => jumps(floating::fdbcc, number(w.here().wrapping_add(w.short())), d(code)),
                (7, n @ 2..=4) => {
                    match n {
                        2 => _ = w.next(),
                        3 => _ = w.long(),
                        _ => {}
                    }
                    plain(floating::ftrapcc, NONE, NONE)
                }
                _ => plain(floating::fscc, NONE, w.ea(code, 0, DATA_CHANGE)?),
            };
            Some(made?.ext(ext))
        }
        10 => jumps(floating::fbcc, number(w.here().wrapping_add(w.short())), NONE),
        11 => jumps(floating::fbcc, number(w.here().wrapping_add(w.long())), NONE),
        12 => plain(floating::fsave, NONE, w.ea(code, 2, CONTROL_CHANGE | 0x10)?),
        13 => plain(floating::frestore, w.ea(code, 2, CONTROL | 8)?, NONE),
        // CINV and CPUSH: a line, a page or all.
        16..=19 if mode & 3 != 0 => looks(system::cache, a(code), NONE),
        20 if mode < 4 => looks(system::pflush, a(code), NONE),
        21 if matches!(mode, 1 | 5) => looks(system::ptest, a(code), NONE),
        24 => {
            let line = |n: u16, by: u32| Ea { kind: if by == 0 { DISP } else { POST }, disp: by, ..a(n) };
            let mut fixed = || Ea { kind: DISP, reg: ZERO as u8, disp: w.long(), ..NONE };
            match mode {
                0 => plain(rare::move16, line(code, 16), fixed()),
                1 => plain(rare::move16, fixed(), line(code, 16)),
                2 => plain(rare::move16, line(code, 0), fixed()),
                3 => plain(rare::move16, fixed(), line(code, 0)),
                4 => plain(rare::move16, line(code, 16), line(w.next() >> 12, 16)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The FPU's calculations and moves.
fn line_f2<B: Bus>(w: &mut Words, code: u16) -> Option<Made<B>> {
    let ext = w.next();
    let (mode, reg) = (code >> 3 & 7, code & 7);
    let is_number = code & 0x3F == 0x3C;
    // Long, single, extended, packed, word, double, byte, packed with a number from a register.
    let bytes = [4, 4, 12, 12, 2, 8, 1, 12][(ext >> 10 & 7) as usize];
    // Only what fits into a data register can be there.
    let fits = |modes: u16| if bytes > 4 { modes & !1 } else { modes };
    let made = match ext >> 13 {
        0 if floating::is_known(ext) => plain(floating::between, NONE, NONE),
        // FMOVECR has the place of a format.
        2 if ext >> 10 & 7 == 7 => plain(floating::constant, NONE, NONE),
        2 if floating::is_known(ext) => {
            if is_number && bytes > 4 {
                let first = Ea { kind: IMM, disp: w.long(), outer: w.long(), ..NONE };
                plain(floating::from_memory, first, number(if bytes == 12 { w.long() } else { 0 }))
            } else {
                plain(floating::from_memory, w.ea_of(mode, reg, bytes, fits(DATA))?, NONE)
            }
        }
        3 => plain(floating::to_memory, NONE, w.ea_of(mode, reg, bytes, fits(DATA_CHANGE))?),
        n @ (4 | 5) => {
            // Its registers for control, status and address: an address register takes only the last one, a data register only one.
            let list = ext >> 10 & 7;
            let count = list.count_ones();
            let modes = match (count, list) {
                (1, 1) => ALL,
                (1, _) => DATA,
                _ => DATA & !1,
            };
            if n == 5 {
                plain(floating::control_out, NONE, w.ea_of(mode, reg, 4 * count, modes & CHANGE)?)
            } else if is_number {
                let mut each = |n| if count > n { w.long() } else { 0 };
                plain(floating::control_in, Ea { kind: IMM, disp: each(0), outer: each(1), ..NONE }, number(each(2)))
            } else {
                plain(floating::control_in, w.ea_of(mode, reg, 4 * count, modes)?, NONE)
            }
        }
        6 => plain(floating::many_in, w.ea(code, 2, CONTROL | 8)?, NONE),
        7 => plain(floating::many_out, NONE, w.ea(code, 2, CONTROL_CHANGE | 0x10)?),
        _ => None,
    };
    Some(made?.ext(ext))
}
