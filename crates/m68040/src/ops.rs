//! The instructions that programs are made of. For each way to find an operand there is a function of its own, so that nothing has to be
//! asked while it runs; the others are in rare.rs, bits.rs, system.rs and floating.rs.
//!
//! Whatever can go wrong comes before the first register or flag is changed, or is taken back.

use crate::blocks::{Ea, Op};
use crate::{A7, Bus, Cpu, Done, Flags, PC};

/// Kinds of operands: a register; a number in the instruction; (An)+; -(An); a register and a number; the same with an index; and all
/// that the 68020 brought, with an address from memory in between.
pub(crate) const REG: u8 = 0;
pub(crate) const IMM: u8 = 1;
pub(crate) const POST: u8 = 2;
pub(crate) const PRE: u8 = 3;
pub(crate) const DISP: u8 = 4;
pub(crate) const INDEX: u8 = 5;
pub(crate) const FULL: u8 = 6;

/// Calculations.
pub(crate) const ADD: u8 = 0;
pub(crate) const SUB: u8 = 1;
pub(crate) const CMP: u8 = 2;
pub(crate) const AND: u8 = 3;
pub(crate) const OR: u8 = 4;
pub(crate) const EOR: u8 = 5;

/// How far a number of this size (0 to 2) is from the top of 32 bits.
pub(crate) const fn up(size: u8) -> u32 {
    32 - (8 << size)
}

/// The sign goes on to the top.
pub(crate) const fn signed(value: u32, size: u8) -> u32 {
    ((value << up(size)) as i32 >> up(size)) as u32
}

pub(crate) const fn mask(size: u8) -> u32 {
    !0 >> up(size)
}

/// The result, and what it does to the condition codes. X stays as it was unless it is an addition or a subtraction.
#[inline(always)]
pub(crate) fn calc<const F: u8>(old: Flags, d: u32, s: u32, size: u8) -> (u32, Flags) {
    // At the top the carry falls out by itself.
    let (a, b) = (d << up(size), s << up(size));
    let (r, c, v) = match F {
        ADD => {
            let (r, c) = a.overflowing_add(b);
            (r, c, (a ^ r) & (b ^ r))
        }
        SUB | CMP => (a.wrapping_sub(b), a < b, (a ^ b) & (a ^ a.wrapping_sub(b))),
        AND => (a & b, false, 0),
        OR => (a | b, false, 0),
        _ => (a ^ b, false, 0),
    };
    let x = if F == ADD || F == SUB { c as u32 } else { old.x };
    (r >> up(size), Flags { n: r, z: r, v, c: c as u32, x })
}

/// Bcc, Scc, DBcc, TRAPcc.
#[inline(always)]
pub(crate) fn is_true(f: &Flags, condition: u8) -> bool {
    let yes = match condition >> 1 {
        0 => true,
        1 => f.c == 0 && f.z != 0,
        2 => f.c == 0,
        3 => f.z != 0,
        4 => f.v >> 31 == 0,
        5 => f.n >> 31 == 0,
        6 => (f.n ^ f.v) >> 31 == 0,
        _ => (f.n ^ f.v) >> 31 == 0 && f.z != 0,
    };
    yes ^ (condition & 1 != 0)
}

impl<B: Bus> Cpu<B> {
    #[inline(always)]
    pub(crate) fn reg(&self, n: u8) -> u32 {
        self.r[(n & 31) as usize]
    }

    /// The lower part of a register, as large as the size says.
    #[inline(always)]
    pub(crate) fn set<const S: u8>(&mut self, n: u8, value: u32) {
        let r = &mut self.r[(n & 31) as usize];
        *r = if S == 2 { value } else { *r & !mask(S) | value & mask(S) };
    }

    #[inline(always)]
    pub(crate) fn index(&self, e: &Ea) -> u32 {
        let x = self.reg(e.index);
        (if e.how & crate::decode::LONG != 0 { x } else { x as i16 as u32 }) << (e.how & 3)
    }

    /// The address of an operand in memory. No register changes yet.
    #[inline(always)]
    pub(crate) fn place<const K: u8>(&mut self, e: &Ea) -> Option<u32> {
        let base = self.reg(e.reg);
        Some(match K {
            POST => base,
            PRE => base.wrapping_sub(e.disp),
            DISP => base.wrapping_add(e.disp),
            INDEX => base.wrapping_add(e.disp).wrapping_add(self.index(e)),
            _ => return self.far_place(e),
        })
    }

    /// The register of (An)+ and -(An) changes.
    #[inline(always)]
    pub(crate) fn settle<const K: u8>(&mut self, e: &Ea) {
        let r = &mut self.r[(e.reg & 31) as usize];
        match K {
            POST => *r = r.wrapping_add(e.disp),
            PRE => *r = r.wrapping_sub(e.disp),
            _ => {}
        }
    }

    /// And back again: what came after it went wrong.
    #[cold]
    pub(crate) fn unsettle<const K: u8>(&mut self, e: &Ea) {
        let r = &mut self.r[(e.reg & 31) as usize];
        match K {
            POST => *r = r.wrapping_sub(e.disp),
            PRE => *r = r.wrapping_add(e.disp),
            _ => {}
        }
    }

    /// The operand. Above its size there may be something else.
    #[inline(always)]
    pub(crate) fn take<const S: u8, const K: u8>(&mut self, e: &Ea) -> Option<u32> {
        match K {
            REG => Some(self.reg(e.reg)),
            IMM => Some(e.disp),
            _ => {
                let at = self.place::<K>(e)?;
                self.load::<S>(at)
            }
        }
    }

    #[inline(always)]
    pub(crate) fn put<const S: u8, const K: u8>(&mut self, e: &Ea, value: u32) -> Done {
        if K == REG {
            self.set::<S>(e.reg, value);
        } else {
            let at = self.place::<K>(e)?;
            self.store::<S>(at, value)?;
            self.settle::<K>(e);
        }
        Some(())
    }

    /// N and Z from a result, V and C are 0.
    #[inline(always)]
    pub(crate) fn see(&mut self, value: u32, size: u8) {
        let r = value << up(size);
        self.f = Flags { n: r, z: r, v: 0, c: 0, x: self.f.x };
    }

    /// Goes on somewhere else: the last thing an instruction does.
    #[inline(always)]
    pub(crate) fn jump(&mut self, o: &Op<B>, to: u32) -> Done {
        if to & 1 != 0 {
            return self.odd(self.here(o), to);
        }
        self.r[PC] = to;
        Some(())
    }

    /// Where the instruction is, and the one behind it.
    #[inline(always)]
    pub(crate) fn here(&self, o: &Op<B>) -> u32 {
        self.r[PC].wrapping_add(o.at as u32)
    }

    #[inline(always)]
    pub(crate) fn behind(&self, o: &Op<B>) -> u32 {
        self.r[PC].wrapping_add(o.next as u32)
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, value: u32) -> Done {
        let sp = self.r[A7].wrapping_sub(4);
        self.store::<2>(sp, value)?;
        self.r[A7] = sp;
        Some(())
    }
}

/// ADD, SUB, CMP, AND, OR, EOR, also with a number, to a register or to memory.
pub(crate) fn alu<B: Bus, const F: u8, const S: u8, const K: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = c.take::<S, K>(&o.a)?;
    if D == REG {
        c.settle::<K>(&o.a);
        let (r, f) = calc::<F>(c.f, c.reg(o.b.reg), s, S);
        if F != CMP {
            c.set::<S>(o.b.reg, r);
        }
        c.f = f;
        return Some(());
    }
    let at = c.place::<D>(&o.b)?;
    let d = c.load::<S>(at)?;
    let (r, f) = calc::<F>(c.f, d, s, S);
    if F != CMP {
        c.store::<S>(at, r)?;
    }
    c.settle::<D>(&o.b);
    c.f = f;
    Some(())
}

/// ADDA, SUBA, CMPA, and ADDQ and SUBQ with an address register.
pub(crate) fn alu_a<B: Bus, const F: u8, const S: u8, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = signed(c.take::<S, K>(&o.a)?, S);
    c.settle::<K>(&o.a);
    let d = c.reg(o.b.reg);
    match F {
        ADD => c.set::<2>(o.b.reg, d.wrapping_add(s)),
        SUB => c.set::<2>(o.b.reg, d.wrapping_sub(s)),
        _ => c.f = calc::<CMP>(c.f, d, s, 2).1,
    }
    Some(())
}

pub(crate) fn mov<B: Bus, const S: u8, const K: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = c.take::<S, K>(&o.a)?;
    c.settle::<K>(&o.a);
    if c.put::<S, D>(&o.b, v).is_none() {
        c.unsettle::<K>(&o.a);
        return None;
    }
    c.see(v, S);
    Some(())
}

pub(crate) fn mov_a<B: Bus, const S: u8, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = signed(c.take::<S, K>(&o.a)?, S);
    c.settle::<K>(&o.a);
    c.set::<2>(o.b.reg, v);
    Some(())
}

pub(crate) fn tst<B: Bus, const S: u8, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = c.take::<S, K>(&o.a)?;
    c.settle::<K>(&o.a);
    c.see(v, S);
    Some(())
}

pub(crate) fn clr<B: Bus, const S: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.put::<S, D>(&o.b, 0)?;
    c.see(0, S);
    Some(())
}

pub(crate) fn lea<B: Bus, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.place::<K>(&o.a)?;
    c.set::<2>(o.b.reg, at);
    Some(())
}

pub(crate) fn pea<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.place_of(&o.a)?;
    c.push(at)
}

pub(crate) fn jmp<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.place_of(&o.a)?;
    c.jump(o, at)
}

/// Also BSR.
pub(crate) fn jsr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.place_of(&o.a)?;
    c.push(c.behind(o))?;
    c.jump(o, at)
}

/// RTS, and RTD, which takes something off the stack as well.
pub(crate) fn rts<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let to = c.load::<2>(c.r[A7])?;
    c.r[A7] = c.r[A7].wrapping_add(4).wrapping_add(o.a.disp);
    c.jump(o, to)
}

/// BRA. An odd target is something for [`odd_branch`].
pub(crate) fn bra<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.r[PC] = c.r[PC].wrapping_add(o.a.disp);
    Some(())
}

pub(crate) fn bcc<B: Bus, const CC: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let by = if is_true(&c.f, CC) { o.a.disp } else { o.next as u32 };
    c.r[PC] = c.r[PC].wrapping_add(by);
    Some(())
}

/// The processor looks at both ways at once, and doesn't like this one even if it isn't taken.
pub(crate) fn odd_branch<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.odd(c.here(o), c.r[PC].wrapping_add(o.a.disp))
}

pub(crate) fn dbcc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let mut by = o.next as u32;
    if !is_true(&c.f, (o.code >> 8 & 15) as u8) {
        let n = (c.reg(o.b.reg) as u16).wrapping_sub(1);
        c.set::<1>(o.b.reg, n as u32);
        if n != 0xFFFF {
            by = o.a.disp;
        }
    }
    c.r[PC] = c.r[PC].wrapping_add(by);
    Some(())
}

pub(crate) fn scc<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = if is_true(&c.f, (o.code >> 8 & 15) as u8) { 0xFF } else { 0 };
    c.put_to(&o.b, 0, v)
}

pub(crate) const ASL: u8 = 0;
pub(crate) const ASR: u8 = 1;
pub(crate) const LSL: u8 = 2;
pub(crate) const LSR: u8 = 3;
pub(crate) const ROXL: u8 = 4;
pub(crate) const ROXR: u8 = 5;
pub(crate) const ROL: u8 = 6;
pub(crate) const ROR: u8 = 7;

/// `n`: 0 to 63.
#[inline(always)]
pub(crate) fn shifted<const F: u8>(old: Flags, value: u32, n: u32, size: u8) -> (u32, Flags) {
    let bits = 8 << size;
    let v = (value & mask(size)) as u64;
    let (mut c, mut over, mut x) = (0, 0, old.x);
    let r = match F {
        ASL | LSL => {
            // 63 places at most: of 32 bits none is lost before the carry is looked at.
            let wide = v << n;
            if n != 0 {
                c = (wide >> bits) as u32 & 1;
                x = c;
            }
            if F == ASL {
                // Whether the sign changed on its way: all bits that pass it have to be the same.
                let all = (signed(value, size) as i32 as i64) >> (bits - 1 - n.min(bits - 1));
                over = if n >= bits { v != 0 } else { all != 0 && all != -1 } as u32;
            }
            wide as u32
        }
        ASR | LSR => {
            let s = if F == ASR { signed(value, size) as i32 as i64 as u64 } else { v };
            if n != 0 {
                c = (s >> (n - 1)) as u32 & 1;
                x = c;
            }
            if F == ASR { ((s as i64) >> n) as u32 } else { (s >> n) as u32 }
        }
        ROL | ROR => {
            let by = n & (bits - 1);
            let twice = v | v << bits;
            let r = if F == ROL { twice >> ((bits - by) & (bits - 1)) } else { twice >> by };
            if n != 0 {
                c = if F == ROL { r as u32 & 1 } else { (r >> (bits - 1)) as u32 & 1 };
            }
            r as u32
        }
        _ => {
            // X is one more bit.
            let ring = bits + 1;
            let by = n % ring;
            let all = v | (old.x as u64) << bits;
            let left = if F == ROXL { by } else { (ring - by) % ring };
            let r = (all << left | all >> (ring - left)) & ((1 << ring) - 1);
            x = (r >> bits) as u32;
            c = x;
            r as u32
        }
    };
    let top = r << up(size);
    (r & mask(size), Flags { n: top, z: top, v: over << 31, c, x })
}

/// Of a data register, by a number or by another one (K).
pub(crate) fn shift<B: Bus, const F: u8, const S: u8, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let n = if K == IMM { o.a.disp } else { c.reg(o.a.reg) & 63 };
    let (r, f) = shifted::<F>(c.f, c.reg(o.b.reg), n, S);
    c.set::<S>(o.b.reg, r);
    c.f = f;
    Some(())
}

/// Of a word in memory, by one place.
pub(crate) fn shift_memory<B: Bus, const F: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let at = c.place_of(&o.b)?;
    let (r, f) = shifted::<F>(c.f, c.load::<1>(at)?, 1, 1);
    c.store::<1>(at, r)?;
    c.settle_of(&o.b);
    c.f = f;
    Some(())
}

/// EXT.W, EXT.L (S is the size it comes from) and EXTB.L.
pub(crate) fn ext<B: Bus, const S: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = signed(c.reg(o.b.reg), S);
    c.set::<D>(o.b.reg, v);
    c.see(v, D);
    Some(())
}

pub(crate) fn swap<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let v = c.reg(o.b.reg).rotate_left(16);
    c.set::<2>(o.b.reg, v);
    c.see(v, 2);
    Some(())
}

pub(crate) fn exg<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let (a, b) = (c.reg(o.a.reg), c.reg(o.b.reg));
    c.set::<2>(o.a.reg, b);
    c.set::<2>(o.b.reg, a);
    Some(())
}

pub(crate) fn link<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let sp = c.r[A7].wrapping_sub(4);
    // LINK A7 stores what A7 is by then.
    let v = if o.b.reg as usize == A7 { sp } else { c.reg(o.b.reg) };
    c.store::<2>(sp, v)?;
    c.set::<2>(o.b.reg, sp);
    c.r[A7] = sp.wrapping_add(o.a.disp);
    Some(())
}

pub(crate) fn unlk<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let sp = c.reg(o.b.reg);
    let v = c.load::<2>(sp)?;
    c.r[A7] = sp.wrapping_add(4);
    c.set::<2>(o.b.reg, v);
    Some(())
}

/// MULU.W and MULS.W.
pub(crate) fn mul<B: Bus, const SIGNED: bool, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let s = c.take::<1, K>(&o.a)?;
    c.settle::<K>(&o.a);
    let d = c.reg(o.b.reg);
    let r = if SIGNED { signed(d, 1).wrapping_mul(signed(s, 1)) } else { (d & 0xFFFF) * (s & 0xFFFF) };
    c.set::<2>(o.b.reg, r);
    c.see(r, 2);
    Some(())
}

pub(crate) const BTST: u8 = 0;
pub(crate) const BCHG: u8 = 1;
pub(crate) const BCLR: u8 = 2;
pub(crate) const BSET: u8 = 3;

/// BTST, BCHG, BCLR, BSET: the number of the bit is in the instruction or in a register (K).
pub(crate) fn bit<B: Bus, const F: u8, const K: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let n = if K == IMM { o.a.disp } else { c.reg(o.a.reg) };
    let new = |v: u32, bit: u32| match F {
        BCHG => v ^ bit,
        BCLR => v & !bit,
        _ => v | bit,
    };
    let (v, bit);
    if o.b.kind == REG {
        (v, bit) = (c.reg(o.b.reg), 1 << (n & 31));
        if F != BTST {
            c.set::<2>(o.b.reg, new(v, bit));
        }
    } else if o.b.kind == IMM {
        (v, bit) = (o.b.disp, 1 << (n & 7));
    } else {
        let at = c.place_of(&o.b)?;
        (v, bit) = (c.load::<0>(at)?, 1 << (n & 7));
        if F != BTST {
            c.store::<0>(at, new(v, bit))?;
        }
        c.settle_of(&o.b);
    }
    c.f.z = v & bit;
    Some(())
}

pub(crate) fn neg<B: Bus, const S: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    if D == REG {
        let (r, f) = calc::<SUB>(c.f, 0, c.reg(o.b.reg), S);
        c.set::<S>(o.b.reg, r);
        c.f = f;
        return Some(());
    }
    let at = c.place_of(&o.b)?;
    let (r, f) = calc::<SUB>(c.f, 0, c.load::<S>(at)?, S);
    c.store::<S>(at, r)?;
    c.settle_of(&o.b);
    c.f = f;
    Some(())
}

pub(crate) fn not<B: Bus, const S: u8, const D: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let r;
    if D == REG {
        r = !c.reg(o.b.reg);
        c.set::<S>(o.b.reg, r);
    } else {
        let at = c.place_of(&o.b)?;
        r = !c.load::<S>(at)?;
        c.store::<S>(at, r)?;
        c.settle_of(&o.b);
    }
    c.see(r, S);
    Some(())
}

/// MOVEM to memory. S: words or long words.
pub(crate) fn movem_out<B: Bus, const S: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let size = 1u32 << S;
    let mut list = o.ext;
    if o.b.kind == PRE {
        // Downwards, and the bits say it the other way round. The register itself is stored as if it had gone down by one.
        let mut at = c.reg(o.b.reg);
        while list != 0 {
            let n = 15 - list.trailing_zeros() as u8;
            list &= list - 1;
            at = at.wrapping_sub(size);
            let v = c.reg(n);
            c.store::<S>(at, if n == o.b.reg { v.wrapping_sub(size) } else { v })?;
        }
        c.set::<2>(o.b.reg, at);
        return Some(());
    }
    let mut at = c.place_of(&o.b)?;
    while list != 0 {
        let v = c.reg(list.trailing_zeros() as u8);
        list &= list - 1;
        c.store::<S>(at, v)?;
        at = at.wrapping_add(size);
    }
    Some(())
}

pub(crate) fn movem_in<B: Bus, const S: u8>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    let (begin, mut list, mut new) = (c.place_of(&o.a)?, o.ext, [0; 16]);
    let mut at = begin;
    // All of them first: one of the registers may be needed to do it again.
    while list != 0 {
        new[list.trailing_zeros() as usize & 15] = signed(c.load::<S>(at)?, S);
        list &= list - 1;
        at = at.wrapping_add(1 << S);
    }
    list = o.ext;
    while list != 0 {
        let n = list.trailing_zeros() as usize & 15;
        c.r[n] = new[n];
        list &= list - 1;
    }
    if o.a.kind == POST {
        c.set::<2>(o.a.reg, at);
    }
    Some(())
}

pub(crate) fn nop<B: Bus>(_: &mut Cpu<B>, _: &Op<B>) -> Done {
    Some(())
}

/// The ways that aren't used often enough for functions of their own.
impl<B: Bus> Cpu<B> {
    pub(crate) fn place_of(&mut self, e: &Ea) -> Option<u32> {
        match e.kind {
            POST => self.place::<POST>(e),
            PRE => self.place::<PRE>(e),
            DISP => self.place::<DISP>(e),
            INDEX => self.place::<INDEX>(e),
            _ => self.far_place(e),
        }
    }

    pub(crate) fn settle_of(&mut self, e: &Ea) {
        match e.kind {
            POST => self.settle::<POST>(e),
            PRE => self.settle::<PRE>(e),
            _ => {}
        }
    }

    pub(crate) fn unsettle_of(&mut self, e: &Ea) {
        match e.kind {
            POST => self.unsettle::<POST>(e),
            PRE => self.unsettle::<PRE>(e),
            _ => {}
        }
    }

    /// The operand, and nothing above its size. The register doesn't change yet.
    pub(crate) fn take_from(&mut self, e: &Ea, size: u8) -> Option<u32> {
        match e.kind {
            REG => Some(self.reg(e.reg) & mask(size)),
            IMM => Some(e.disp & mask(size)),
            _ => {
                let at = self.place_of(e)?;
                self.load_any(at, size)
            }
        }
    }

    pub(crate) fn put_to(&mut self, e: &Ea, size: u8, value: u32) -> Done {
        if e.kind == REG {
            self.set_any(e.reg, size, value);
        } else {
            let at = self.place_of(e)?;
            self.store_any(at, size, value)?;
            self.settle_of(e);
        }
        Some(())
    }

    pub(crate) fn set_any(&mut self, n: u8, size: u8, value: u32) {
        match size {
            0 => self.set::<0>(n, value),
            1 => self.set::<1>(n, value),
            _ => self.set::<2>(n, value),
        }
    }

    pub(crate) fn load_any(&mut self, at: u32, size: u8) -> Option<u32> {
        match size {
            0 => self.load::<0>(at),
            1 => self.load::<1>(at),
            _ => self.load::<2>(at),
        }
    }

    pub(crate) fn store_any(&mut self, at: u32, size: u8, value: u32) -> Done {
        match size {
            0 => self.store::<0>(at, value),
            1 => self.store::<1>(at, value),
            _ => self.store::<2>(at, value),
        }
    }

    /// An address that the 68020 brought: with numbers of 32 bits, parts left out, and perhaps another address from memory on the way.
    #[inline(never)]
    pub(crate) fn far_place(&mut self, e: &Ea) -> Option<u32> {
        let base = self.reg(e.reg).wrapping_add(e.disp);
        let index = self.index(e);
        Some(if e.how & crate::decode::BEFORE != 0 {
            self.load::<2>(base.wrapping_add(index))?.wrapping_add(e.outer)
        } else if e.how & crate::decode::AFTER != 0 {
            self.load::<2>(base)?.wrapping_add(index).wrapping_add(e.outer)
        } else {
            base.wrapping_add(index)
        })
    }
}
