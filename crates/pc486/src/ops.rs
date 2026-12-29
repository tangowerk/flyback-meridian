//! What each instruction does. S is the size of its numbers (0 to 2: 1, 2, 4 bytes), M whether its operand is in memory.

use crate::alu::{self, bits, cut, signed};
use crate::blocks::Step;
use crate::flags::{self, DF, IF};
use crate::segments::CS;
use crate::{Bus, Cpu, Done};

impl<B: Bus> Cpu<B> {
    #[inline(always)]
    pub(crate) fn reg<const S: u8>(&self, n: u8) -> u32 {
        match S {
            0 => self.r[(n & 3) as usize] >> ((n & 4) * 2) & 0xFF,
            1 => self.r[(n & 15) as usize] & 0xFFFF,
            _ => self.r[(n & 15) as usize],
        }
    }

    #[inline(always)]
    pub(crate) fn set_reg<const S: u8>(&mut self, n: u8, v: u32) {
        match S {
            0 => {
                let shift = (n & 4) * 2;
                let r = &mut self.r[(n & 3) as usize];
                *r = *r & !(0xFF << shift) | (v & 0xFF) << shift;
            }
            1 => {
                let r = &mut self.r[(n & 15) as usize];
                *r = *r & 0xFFFF_0000 | v & 0xFFFF;
            }
            _ => self.r[(n & 15) as usize] = v,
        }
    }

    /// The offset of the operand in its segment.
    #[inline(always)]
    pub(crate) fn address(&self, o: Step<B>) -> u32 {
        let sum = o.disp.wrapping_add(self.reg::<2>(o.base)).wrapping_add(self.reg::<2>(o.index) << (o.scale & 31));
        sum & !0 >> (o.short & 31)
    }

    #[inline(always)]
    pub(crate) fn read<const S: u8, const M: bool>(&mut self, o: Step<B>) -> Option<u32> {
        if M { self.load::<S>(o.seg, self.address(o)) } else { Some(self.reg::<S>(o.rm)) }
    }

    #[inline(always)]
    pub(crate) fn write<const S: u8, const M: bool>(&mut self, o: Step<B>, v: u32) -> Done {
        if M {
            return self.store::<S>(o.seg, self.address(o), v);
        }
        self.set_reg::<S>(o.rm, v);
        Some(())
    }

    /// Reads what the instruction will write back: if that isn't allowed, it is the error of a write.
    #[inline(always)]
    fn change<const S: u8, const M: bool>(&mut self, o: Step<B>) -> Option<u32> {
        if M && self.seg[(o.seg & 7) as usize].writable == 0 {
            self.may_store(o.seg, self.address(o), 1 << S)?;
        }
        self.read::<S, M>(o)
    }

    /// Goes to an address in the same segment. S: size of the operand.
    #[inline(always)]
    pub(crate) fn jump<const S: u8>(&mut self, to: u32) -> Done {
        let to = cut::<S>(to);
        if to > self.seg[CS].limit {
            return self.gp(0);
        }
        self.eip = to;
        Some(())
    }

    /// Behind this instruction.
    #[inline(always)]
    pub(crate) fn after(&self, o: Step<B>) -> u32 {
        self.eip.wrapping_add(o.next as u32)
    }

    /// The block ends behind this instruction, and whoever runs it looks around.
    pub(crate) fn leave(&mut self, o: Step<B>) -> Done {
        self.eip = self.after(o);
        None
    }
}

/// Not done or the last one: where it began, for the exception.
#[cold]
#[inline(never)]
pub(crate) fn stop<B: Bus>(c: &mut Cpu<B>, o: Step<B>) -> Done {
    if c.fault.is_some() {
        c.back = if core::mem::take(&mut c.switched) { 0 } else { o.next as u32 - o.len as u32 };
    }
    None
}

/// Instructions that go on to the next one.
macro_rules! ops {
    ($($(#[$a:meta])* fn $name:ident[$($g:ident: $t:ty),*]($c:ident, $o:ident) $body:block)*) => {$(
        $(#[$a])*
        pub(crate) fn $name<B: Bus, $(const $g: $t),*>(c: &mut Cpu<B>, o: Step<B>) -> Done {
            #[inline(always)]
            fn body<B: Bus, $(const $g: $t),*>($c: &mut Cpu<B>, $o: Step<B>) -> Done $body
            if body::<B, $($g),*>(c, o).is_none() {
                return $crate::ops::stop(c, o);
            }
            o.next(c)
        }
    )*};
}
pub(crate) use ops;

/// Instructions that are the last of their block: they set EIP.
macro_rules! jumps {
    ($($(#[$a:meta])* fn $name:ident[$($g:ident: $t:ty),*]($c:ident, $o:ident) $body:block)*) => {$(
        $(#[$a])*
        pub(crate) fn $name<B: Bus, $(const $g: $t),*>(c: &mut Cpu<B>, o: Step<B>) -> Done {
            #[inline(always)]
            fn body<B: Bus, $(const $g: $t),*>($c: &mut Cpu<B>, $o: Step<B>) -> Done $body
            if body::<B, $($g),*>(c, o).is_none() {
                return $crate::ops::stop(c, o);
            }
            Some(())
        }
    )*};
}
pub(crate) use jumps;

/// Its code was overwritten while the block ran: decode again from here.
pub(crate) fn stale<B: Bus>(c: &mut Cpu<B>, o: Step<B>) -> Done {
    c.eip = c.eip.wrapping_add(o.next as u32 - o.len as u32);
    None
}

ops! {
    fn alu_rm_reg[O: u8, S: u8, M: bool](c, o) { let b = c.reg::<S>(o.reg); alu_rm::<B, O, S, M>(c, o, b) }
    fn alu_rm_imm[O: u8, S: u8, M: bool](c, o) { alu_rm::<B, O, S, M>(c, o, o.imm) }
    fn alu_reg_rm[O: u8, S: u8, M: bool](c, o) {
        let b = c.read::<S, M>(o)?;
        let a = c.reg::<S>(o.reg);
        let r = alu::alu::<O, S>(&mut c.flags, a, b);
        if O != alu::CMP {
            c.set_reg::<S>(o.reg, r);
        }
        Some(())
    }
    fn test_reg[S: u8, M: bool](c, o) {
        let a = c.read::<S, M>(o)? & c.reg::<S>(o.reg);
        alu::logic::<S>(&mut c.flags, a);
        Some(())
    }
    fn test_imm[S: u8, M: bool](c, o) {
        let a = c.read::<S, M>(o)? & o.imm;
        alu::logic::<S>(&mut c.flags, a);
        Some(())
    }
    fn mov_rm_reg[S: u8, M: bool](c, o) { let v = c.reg::<S>(o.reg); c.write::<S, M>(o, v) }
    fn mov_reg_rm[S: u8, M: bool](c, o) { let v = c.read::<S, M>(o)?; c.set_reg::<S>(o.reg, v); Some(()) }
    fn mov_imm[S: u8, M: bool](c, o) { c.write::<S, M>(o, o.imm) }
    fn lea[S: u8](c, o) { let v = c.address(o); c.set_reg::<S>(o.reg, v); Some(()) }
    fn xchg[S: u8, M: bool](c, o) {
        let a = c.change::<S, M>(o)?;
        let b = c.reg::<S>(o.reg);
        c.write::<S, M>(o, b)?;
        c.set_reg::<S>(o.reg, a);
        Some(())
    }
    fn nop[](_c, _o) { Some(()) }
    /// From 1 or 2 bytes (S) to 2 or 4 (T).
    fn mov_zero[S: u8, T: u8, M: bool](c, o) { let v = c.read::<S, M>(o)?; c.set_reg::<T>(o.reg, v); Some(()) }
    fn mov_sign[S: u8, T: u8, M: bool](c, o) { let v = c.read::<S, M>(o)?; c.set_reg::<T>(o.reg, signed::<S>(v)); Some(()) }
    fn inc[S: u8, M: bool](c, o) {
        let (a, carry) = (c.change::<S, M>(o)?, c.flags.carry);
        let old = c.flags.clone();
        let r = alu::add::<S>(&mut c.flags, a, 1, 0);
        c.flags.carry = carry;
        c.write_or_undo::<S, M>(o, r, old)
    }
    fn dec[S: u8, M: bool](c, o) {
        let (a, carry) = (c.change::<S, M>(o)?, c.flags.carry);
        let old = c.flags.clone();
        let r = alu::sub::<S>(&mut c.flags, a, 1, 0);
        c.flags.carry = carry;
        c.write_or_undo::<S, M>(o, r, old)
    }
    fn not[S: u8, M: bool](c, o) { let a = c.change::<S, M>(o)?; c.write::<S, M>(o, !a) }
    fn neg[S: u8, M: bool](c, o) {
        let a = c.change::<S, M>(o)?;
        let old = c.flags.clone();
        let r = alu::sub::<S>(&mut c.flags, 0, a, 0);
        c.write_or_undo::<S, M>(o, r, old)
    }
    fn mul[S: u8, M: bool](c, o) {
        let wide = c.read::<S, M>(o)? as u64 * c.reg::<S>(0) as u64;
        c.set_wide::<S>(wide as u32, (wide >> bits(S)) as u32);
        let over = wide >> bits(S) != 0;
        c.product::<S>(wide as u32, over);
        Some(())
    }
    fn imul[S: u8, M: bool](c, o) {
        let wide = signed::<S>(c.read::<S, M>(o)?) as i32 as i64 * signed::<S>(c.reg::<S>(0)) as i32 as i64;
        c.set_wide::<S>(wide as u32, (wide >> bits(S)) as u32);
        let over = signed::<S>(wide as u32) as i32 as i64 != wide;
        c.product::<S>(wide as u32, over);
        Some(())
    }
    /// With the register, or with a number (I).
    fn imul_reg[S: u8, M: bool, I: bool](c, o) {
        let b = if I { o.imm } else { signed::<S>(c.reg::<S>(o.reg)) };
        let wide = signed::<S>(c.read::<S, M>(o)?) as i32 as i64 * b as i32 as i64;
        c.set_reg::<S>(o.reg, wide as u32);
        let over = signed::<S>(wide as u32) as i32 as i64 != wide;
        c.product::<S>(wide as u32, over);
        Some(())
    }
    fn div[S: u8, M: bool](c, o) {
        let d = c.read::<S, M>(o)? as u64;
        let n = c.wide::<S>();
        if d == 0 || n / d >> bits(S) != 0 {
            return c.fail(0, None);
        }
        c.set_wide::<S>((n / d) as u32, (n % d) as u32);
        Some(())
    }
    fn idiv[S: u8, M: bool](c, o) {
        let d = signed::<S>(c.read::<S, M>(o)?) as i32 as i64;
        let free = 64 - 2 * bits(S);
        let n = (c.wide::<S>() << free) as i64 >> free;
        if d == 0 {
            return c.fail(0, None);
        }
        let q = n.wrapping_div(d);
        if signed::<S>(q as u32) as i32 as i64 != q || n == i64::MIN && d == -1 {
            return c.fail(0, None);
        }
        c.set_wide::<S>(q as u32, (n % d) as u32);
        Some(())
    }
    /// By CL, or by a number.
    fn shift[O: u8, S: u8, M: bool, CL: bool](c, o) {
        let n = if CL { c.r[1] } else { o.imm } & 31;
        let a = c.change::<S, M>(o)?;
        if n == 0 {
            // Written back all the same.
            return if M { c.write::<S, M>(o, a) } else { Some(()) };
        }
        let old = c.flags.clone();
        let r = alu::shift::<O, S>(&mut c.flags, a, n);
        c.write_or_undo::<S, M>(o, r, old)
    }
    fn double_shift[S: u8, LEFT: bool, M: bool, CL: bool](c, o) {
        let n = if CL { c.r[1] } else { o.imm } & 31;
        let a = c.change::<S, M>(o)?;
        if n == 0 {
            return if M { c.write::<S, M>(o, a) } else { Some(()) };
        }
        let old = c.flags.clone();
        let b = c.reg::<S>(o.reg);
        let r = alu::double_shift::<S, LEFT>(&mut c.flags, a, b, n);
        c.write_or_undo::<S, M>(o, r, old)
    }
    fn push_reg[S: u8](c, o) { let v = c.reg::<S>(o.reg); c.push::<S>(v) }
    fn push_imm[S: u8](c, o) { c.push::<S>(o.imm) }
    fn push_mem[S: u8](c, o) { let v = c.read::<S, true>(o)?; c.push::<S>(v) }
    fn pop_reg[S: u8](c, o) { let v = c.pop::<S>()?; c.set_reg::<S>(o.reg, v); Some(()) }
    fn pop_mem[S: u8](c, o) {
        // An address with ESP counts with it as it is afterwards.
        let old = c.r[4];
        let v = c.pop::<S>()?;
        let done = c.write::<S, true>(o, v);
        if done.is_none() {
            c.r[4] = old;
        }
        done
    }
    fn pusha[S: u8](c, _o) {
        // All or nothing.
        let old = c.r[4];
        for i in 0..8 {
            let v = if i == 4 { old } else { c.r[i] };
            if c.push::<S>(v).is_none() {
                c.r[4] = old;
                return None;
            }
        }
        Some(())
    }
    fn popa[S: u8](c, _o) {
        let mut v = [0; 8];
        for (i, v) in v.iter_mut().enumerate() {
            *v = c.peek::<S>(i as u32)?;
        }
        for (i, v) in v.into_iter().enumerate() {
            if i != 3 {
                c.set_reg::<S>(7 - i as u8, v);
            }
        }
        c.set_sp(c.r[4].wrapping_add(8 << S));
        Some(())
    }
    fn enter[S: u8](c, o) {
        let (size, level) = (o.imm & 0xFFFF, o.imm >> 16 & 31);
        let (old, stack, step) = (c.r[4], c.stack, 1u32 << S);
        let frame = old.wrapping_sub(step) & stack;
        let mut go = || {
            let bp = c.r[5];
            c.push::<S>(bp)?;
            if level > 0 {
                let mut from = c.r[5];
                for _ in 1..level {
                    from = from.wrapping_sub(step);
                    let v = c.load::<S>(2, from & stack)?;
                    c.push::<S>(v)?;
                }
                c.push::<S>(old & !stack | frame)?;
            }
            // The new top has to be there, too.
            let top = c.r[4].wrapping_sub(size) & stack;
            c.may_store(2, top, 1 << S)?;
            c.set_sp(top);
            Some(())
        };
        if go().is_none() {
            c.r[4] = old;
            return None;
        }
        if S == 2 { c.r[5] = old & !stack | frame } else { c.set_reg::<1>(5, frame) }
        Some(())
    }
    fn leave[S: u8](c, _o) {
        let old = c.r[4];
        c.set_sp(c.r[5]);
        let Some(v) = c.pop::<S>() else {
            c.r[4] = old;
            return None;
        };
        c.set_reg::<S>(5, v);
        Some(())
    }
    /// CBW, CWDE.
    fn widen[S: u8](c, _o) { let v = if S == 2 { signed::<1>(c.r[0]) } else { signed::<0>(c.r[0]) }; c.set_reg::<S>(0, v); Some(()) }
    /// CWD, CDQ.
    fn widen_twice[S: u8](c, _o) { let v = (signed::<S>(c.r[0]) as i32 >> 31) as u32; c.set_reg::<S>(2, v); Some(()) }
    fn set_if[C: u8, M: bool](c, o) { let v = c.flags.condition(C) as u32; c.write::<0, M>(o, v) }
    fn bswap[](c, o) { let v = c.reg::<2>(o.reg).swap_bytes(); c.set_reg::<2>(o.reg, v); Some(()) }
    fn bit_first[S: u8, M: bool](c, o) {
        let v = c.read::<S, M>(o)?;
        c.flags.logic(v);
        if v != 0 { c.set_reg::<S>(o.reg, v.trailing_zeros()); }
        Some(())
    }
    fn bit_last[S: u8, M: bool](c, o) {
        let v = c.read::<S, M>(o)?;
        c.flags.logic(v);
        if v != 0 { c.set_reg::<S>(o.reg, 31 - v.leading_zeros()); }
        Some(())
    }
    /// BT BTS BTR BTC (O 0 to 3) with a number, or in a register.
    fn bit[O: u8, S: u8, M: bool, I: bool](c, o) {
        let n = if I { o.imm } else { c.reg::<S>(o.reg) } & (bits(S) - 1);
        let v = if O == 0 { c.read::<S, M>(o)? } else { c.change::<S, M>(o)? };
        if O != 0 { c.write::<S, M>(o, toggle::<O>(v, 1 << n))?; }
        c.flags.carry = v >> n & 1;
        Some(())
    }
    /// With a register, in memory: it reaches as far as the register's number goes.
    fn bit_far[O: u8, S: u8](c, o) {
        let n = signed::<S>(c.reg::<S>(o.reg)) as i32;
        let at = c.address(o).wrapping_add(((n >> (3 + S)) << S) as u32) & !0 >> (o.short & 31);
        if O != 0 { c.check_writable(o.seg, at, 1 << S)?; }
        let v = c.load::<S>(o.seg, at)?;
        let n = n as u32 & (bits(S) - 1);
        if O != 0 { c.store::<S>(o.seg, at, toggle::<O>(v, 1 << n))?; }
        c.flags.carry = v >> n & 1;
        Some(())
    }
    fn cmpxchg[S: u8, M: bool](c, o) {
        let v = c.change::<S, M>(o)?;
        let a = c.reg::<S>(0);
        let new = if a == v { c.reg::<S>(o.reg) } else { v };
        c.write::<S, M>(o, new)?;
        alu::sub::<S>(&mut c.flags, a, v, 0);
        if a != v { c.set_reg::<S>(0, v); }
        Some(())
    }
    fn xadd[S: u8, M: bool](c, o) {
        let a = c.change::<S, M>(o)?;
        let old = c.flags.clone();
        let b = c.reg::<S>(o.reg);
        let r = alu::add::<S>(&mut c.flags, a, b, 0);
        if M { c.write_or_undo::<S, M>(o, r, old)?; c.set_reg::<S>(o.reg, a) } else { c.set_reg::<S>(o.reg, a); c.set_reg::<S>(o.rm, r) }
        Some(())
    }
    /// The pointer goes to the segment `x` and the register.
    fn load_pointer[S: u8](c, o) {
        let at = c.address(o);
        let offset = c.load::<S>(o.seg, at)?;
        let selector = c.load::<1>(o.seg, at.wrapping_add(1 << S) & !0 >> (o.short & 31))?;
        c.load_segment(o.x as usize, selector as u16)?;
        c.set_reg::<S>(o.reg, offset);
        Some(())
    }
    fn bound[S: u8](c, o) {
        let at = c.address(o);
        let low = c.load::<S>(o.seg, at)?;
        let high = c.load::<S>(o.seg, at.wrapping_add(1 << S) & !0 >> (o.short & 31))?;
        let v = signed::<S>(c.reg::<S>(o.reg)) as i32;
        if v < signed::<S>(low) as i32 || v > signed::<S>(high) as i32 { return c.fail(5, None); }
        Some(())
    }
    fn xlat[](c, o) {
        let at = c.r[3].wrapping_add(c.r[0] & 0xFF) & !0 >> (o.short & 31);
        let v = c.load::<0>(o.seg, at)?;
        c.set_reg::<0>(0, v);
        Some(())
    }
    fn lahf[](c, _o) { let v = c.flags.get(); c.set_reg::<0>(4, v); Some(()) }
    fn sahf[](c, _o) {
        let over = c.flags.overflow;
        let v = c.reg::<0>(4);
        c.flags.set_arithmetic(v);
        c.flags.overflow = over;
        Some(())
    }
    fn clear_carry[](c, _o) { c.flags.carry = 0; Some(()) }
    fn set_carry[](c, _o) { c.flags.carry = 1; Some(()) }
    fn turn_carry[](c, _o) { c.flags.carry ^= 1; Some(()) }
    fn up[](c, _o) { c.flags.put(DF, false); Some(()) }
    fn down[](c, _o) { c.flags.put(DF, true); Some(()) }
    /// SALC, which no manual has.
    fn carry_to_al[](c, _o) { let v = c.flags.carry.wrapping_neg(); c.set_reg::<0>(0, v); Some(()) }
    fn daa[](c, _o) {
        let (al, half, carry) = (c.reg::<0>(0), c.flags.adjust & 16 != 0, c.flags.carry != 0);
        let low = al & 15 > 9 || half;
        let high = al > 0x99 || carry;
        let r = al + if low { 6 } else { 0 } + if high { 0x60 } else { 0 };
        c.decimal(r, low, high);
        Some(())
    }
    fn das[](c, _o) {
        let (al, half, carry) = (c.reg::<0>(0), c.flags.adjust & 16 != 0, c.flags.carry != 0);
        let low = al & 15 > 9 || half;
        let high = al > 0x99 || carry;
        let r = al.wrapping_sub(if low { 6 } else { 0 }).wrapping_sub(if high { 0x60 } else { 0 });
        // Below zero without the second step, too.
        c.decimal(r, low, high || low && al < 6);
        Some(())
    }
    fn aaa[](c, _o) {
        let adjust = c.r[0] & 15 > 9 || c.flags.adjust & 16 != 0;
        let ax = c.reg::<1>(0);
        c.unpacked(if adjust { ax.wrapping_add(0x106) } else { ax }, adjust);
        Some(())
    }
    fn aas[](c, _o) {
        let adjust = c.r[0] & 15 > 9 || c.flags.adjust & 16 != 0;
        let ax = c.reg::<1>(0);
        c.unpacked(if adjust { ax.wrapping_sub(0x106) } else { ax }, adjust);
        Some(())
    }
    fn aam[](c, o) {
        if o.imm == 0 { return c.fail(0, None); }
        let al = c.reg::<0>(0);
        c.set_reg::<1>(0, (al / o.imm) << 8 | al % o.imm);
        c.flags.logic(signed::<0>(al % o.imm));
        Some(())
    }
    fn aad[](c, o) {
        let al = c.reg::<0>(0) + c.reg::<0>(4) * o.imm & 0xFF;
        c.set_reg::<1>(0, al);
        c.flags.logic(signed::<0>(al));
        Some(())
    }
}

#[inline(always)]
fn toggle<const O: u8>(v: u32, bit: u32) -> u32 {
    match O {
        1 => v | bit,
        2 => v & !bit,
        _ => v ^ bit,
    }
}

/// With its operand first: where it is.
#[inline(always)]
fn alu_rm<B: Bus, const O: u8, const S: u8, const M: bool>(c: &mut Cpu<B>, o: Step<B>, b: u32) -> Done {
    if O == alu::CMP {
        let a = c.read::<S, M>(o)?;
        alu::alu::<O, S>(&mut c.flags, a, b);
        return Some(());
    }
    if !M {
        let a = c.reg::<S>(o.rm);
        let r = alu::alu::<O, S>(&mut c.flags, a, b);
        c.set_reg::<S>(o.rm, r);
        return Some(());
    }
    let a = c.change::<S, M>(o)?;
    let old = c.flags.clone();
    let r = alu::alu::<O, S>(&mut c.flags, a, b);
    c.write_or_undo::<S, M>(o, r, old)
}

impl<B: Bus> Cpu<B> {
    /// If the result can't be written, nothing has happened.
    #[inline(always)]
    fn write_or_undo<const S: u8, const M: bool>(&mut self, o: Step<B>, v: u32, old: flags::Flags) -> Done {
        let done = self.write::<S, M>(o, v);
        if M && done.is_none() {
            self.flags = old;
        }
        done
    }

    fn check_writable(&mut self, seg: u8, at: u32, bytes: u32) -> Done {
        if self.seg[(seg & 7) as usize].writable == 0 { self.may_store(seg, at, bytes) } else { Some(()) }
    }

    /// AX, DX:AX, EDX:EAX.
    #[inline(always)]
    fn wide<const S: u8>(&self) -> u64 {
        if S == 0 { self.reg::<1>(0) as u64 } else { (self.reg::<S>(2) as u64) << bits(S) | self.reg::<S>(0) as u64 }
    }

    #[inline(always)]
    fn set_wide<const S: u8>(&mut self, low: u32, high: u32) {
        self.set_reg::<S>(0, low);
        self.set_reg::<S>(if S == 0 { 4 } else { 2 }, high);
    }

    #[inline(always)]
    fn product<const S: u8>(&mut self, low: u32, over: bool) {
        self.flags.all(signed::<S>(low), over as u32, (over as u32) << 31, 0);
    }

    fn decimal(&mut self, r: u32, low: bool, high: bool) {
        self.set_reg::<0>(0, r);
        self.flags.all(signed::<0>(r), high as u32, 0, (low as u32) << 4);
    }

    fn unpacked(&mut self, ax: u32, adjust: bool) {
        self.set_reg::<1>(0, ax & 0xFF0F);
        self.flags.all(signed::<0>(ax), adjust as u32, 0, (adjust as u32) << 4);
    }
}

jumps! {
    /// The block ends, but there is no jump.
    fn end[](c, o) { c.eip = c.after(o); Some(()) }
    fn jump_if[C: u8, S: u8](c, o) {
        if c.flags.condition(C) { let to = c.after(o).wrapping_add(o.imm); c.jump::<S>(to) } else { c.eip = c.after(o); Some(()) }
    }
    fn jump_to[S: u8](c, o) { let to = c.after(o).wrapping_add(o.imm); c.jump::<S>(to) }
    fn jump_rm[S: u8, M: bool](c, o) { let to = c.read::<S, M>(o)?; c.jump::<S>(to) }
    fn call[S: u8](c, o) {
        let (back, to) = (c.after(o), cut::<S>(c.after(o).wrapping_add(o.imm)));
        if to > c.seg[CS].limit { return c.gp(0); }
        c.push::<S>(back)?;
        c.eip = to;
        Some(())
    }
    fn call_rm[S: u8, M: bool](c, o) {
        let to = c.read::<S, M>(o)?;
        if to > c.seg[CS].limit { return c.gp(0); }
        let back = c.after(o);
        c.push::<S>(back)?;
        c.eip = to;
        Some(())
    }
    fn ret[S: u8](c, o) {
        let to = c.peek::<S>(0)?;
        c.jump::<S>(to)?;
        c.set_sp(c.r[4].wrapping_add((1 << S) + o.imm));
        Some(())
    }
    /// LOOPNE, LOOPE, LOOP, JCXZ (O 0 to 3). What it counts with goes by the size of addresses.
    fn count_down[O: u8, S: u8](c, o) {
        let mask = !0 >> (o.short & 31);
        let n = if O == 3 { c.r[1] & mask } else { c.r[1].wrapping_sub(1) & mask };
        let go = match O { 0 => n != 0 && !c.flags.zero(), 1 => n != 0 && c.flags.zero(), 2 => n != 0, _ => n == 0 };
        let next = c.after(o);
        if go { c.jump::<S>(next.wrapping_add(o.imm))? } else { c.eip = next }
        if O != 3 { c.r[1] = c.r[1] & !mask | n; }
        Some(())
    }
    fn undefined[](c, _o) { c.undefined() }
    fn halt[](c, o) {
        if c.cpl != 0 { return c.gp(0); }
        c.halted = true;
        c.leave(o)
    }
    fn cli[](c, o) {
        if !c.may_mask() { return c.gp(0); }
        c.flags.put(IF, false);
        c.eip = c.after(o);
        Some(())
    }
    fn sti[](c, o) {
        if !c.may_mask() { return c.gp(0); }
        c.shadow = !c.flags.interrupts();
        c.flags.put(IF, true);
        c.leave(o)
    }
}
