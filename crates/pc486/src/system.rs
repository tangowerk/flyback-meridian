//! What systems need: segment registers, flags, ports, tables, control registers.

use crate::blocks::Step;
use crate::flags::{self, RF, VM, ZF};
use crate::ops::{ANY, REG, jumps, ops};
use crate::segments::{CS, SS, Segment, cost};
use crate::{Bus, Cpu, Done, MP, EM, PE, PG, TS, WP};

impl<B: Bus> Cpu<B> {
    /// CLI, STI.
    pub(crate) fn may_mask(&self) -> bool {
        !self.protected() || self.cpl <= self.flags.iopl()
    }

    /// Whether a program may use this port.
    pub(crate) fn may_port(&mut self, port: u16, size: u8) -> Done {
        if !self.protected() || !self.virtual_8086() && self.cpl <= self.flags.iopl() {
            return Some(());
        }
        let task = self.task;
        if self.task_is_wide && !task.is_null() && task.limit >= 0x67 {
            let map = self.system_load::<1>(task.base + 0x66)? + port as u32 / 8;
            if map < task.limit {
                let bits = self.system_load::<1>(task.base + map)? >> (port & 7);
                if bits & ((1 << (1 << size)) - 1) == 0 {
                    return Some(());
                }
            }
        }
        self.gp(0)
    }

    fn supervisor(&mut self) -> Done {
        if self.cpl != 0 { self.gp(0) } else { Some(()) }
    }

    /// The access byte and size bits of a descriptor for LAR, and the rest for others; `None` inside: not for this program.
    fn visible(&mut self, selector: u16) -> Option<Option<crate::segments::Descriptor>> {
        if selector & !3 == 0 {
            return Some(None);
        }
        let Some(d) = self.look_up(selector)? else { return Some(None) };
        let least = self.cpl.max((selector & 3) as u8);
        Some((d.conforms() || d.privilege() >= least).then_some(d))
    }

    fn set_zero(&mut self, on: bool) {
        let v = self.flags.get();
        self.flags.set_arithmetic(if on { v | ZF } else { v & !ZF });
    }

    fn set_cr0(&mut self, v: u32) -> Done {
        self.count += cost::CONTROL;
        if v & PG != 0 && v & PE == 0 {
            return self.gp(0);
        }
        let old = self.cr0;
        // The coprocessor is a 387 or better, always.
        self.cr0 = v | 0x10;
        if (old | v) & PG != 0 && (old ^ v) & (PG | PE | WP) != 0 {
            self.remap();
        } else if (old ^ v) & PE != 0 {
            // Addresses stay what they are. DOS extenders come here thousands of times a second.
            self.see_flat();
        }
        if v & PE == 0 {
            self.set_privilege(0);
        }
        Some(())
    }
}

ops! {
    /// To memory always 2 bytes.
    fn mov_rm_seg[S: u8, M: u8](c, o) {
        let v = c.seg[(o.reg & 7) as usize].selector as u32;
        if M != REG { c.write::<1, ANY>(o, v) } else { c.write::<S, REG>(o, v) }
    }
    fn mov_seg_rm[M: u8](c, o) { let v = c.read::<1, M>(o)?; c.load_segment(o.reg as usize, v as u16) }
    fn push_seg[S: u8](c, o) {
        let v = c.seg[(o.reg & 7) as usize].selector as u32;
        // Of 4 bytes the upper two stay as they are.
        let sp = c.r[4].wrapping_sub(1 << S) & c.stack;
        if S == 2 { c.may_store(SS as u8, sp, 4)?; }
        c.store::<1>(SS as u8, sp, v)?;
        c.set_sp(sp);
        Some(())
    }
    fn pop_seg[S: u8](c, o) {
        // Of 4 bytes only the lower two are looked at.
        let v = c.load::<1>(SS as u8, c.r[4] & c.stack)?;
        c.load_segment(o.reg as usize, v as u16)?;
        c.set_sp(c.r[4].wrapping_add(1 << S));
        Some(())
    }
    fn push_flags[S: u8](c, _o) {
        if c.virtual_8086() && c.flags.iopl() != 3 { return c.gp(0); }
        let v = c.flags.get() & !(VM | RF);
        c.push::<S>(v)
    }
    fn input[S: u8, I: bool](c, o) {
        let port = if I { o.imm.get() } else { c.r[2] } as u16;
        c.may_port(port, S)?;
        c.touched |= S > 0 || !c.bus.is_steady(port);
        let before = c.count;
        let v = c.bus.input(port, S, &mut c.count);
        c.set_reg::<S>(0, v);
        if S == 0 && !I { c.ask_again(o, port, v, c.count - before); }
        Some(())
    }
    /// SGDT, SIDT.
    fn store_table[I: bool](c, o) {
        let (base, limit) = if I { c.idt } else { c.gdt };
        let at = c.address(o);
        c.may_store(o.seg, at, 6)?;
        c.store::<1>(o.seg, at, limit)?;
        c.store::<2>(o.seg, at.wrapping_add(2) & !0 >> (o.short & 31), base)
    }
    /// LGDT, LIDT; with S of 2 bytes only 24 bits of the base.
    fn load_table[I: bool, S: u8](c, o) {
        c.supervisor()?;
        c.count += cost::TABLE;
        let at = c.address(o);
        let limit = c.load::<1>(o.seg, at)?;
        let base = c.load::<2>(o.seg, at.wrapping_add(2) & !0 >> (o.short & 31))?;
        let table = (if S == 1 { base & 0xFF_FFFF } else { base }, limit);
        if I { c.idt = table } else { c.gdt = table }
        Some(())
    }
    fn smsw[S: u8, M: u8](c, o) { let v = c.cr0; if M != REG { c.write::<1, ANY>(o, v) } else { c.write::<S, REG>(o, v) } }
    fn clts[](c, _o) { c.supervisor()?; c.cr0 &= !TS; Some(()) }
    /// INVD, WBINVD: there is no cache.
    fn no_cache[](c, _o) { c.supervisor() }
    fn invlpg[](c, _o) { c.supervisor()?; c.remap(); Some(()) }
    /// SLDT, STR.
    fn store_selector[T: bool, S: u8, M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        let v = if T { c.task.selector } else { c.ldt.selector } as u32;
        if M != REG { c.write::<1, ANY>(o, v) } else { c.write::<S, REG>(o, v) }
    }
    fn lldt[M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        c.supervisor()?;
        c.count += cost::TABLE;
        let selector = c.read::<1, M>(o)? as u16;
        let code = selector & !3;
        if code == 0 {
            c.ldt = Segment { selector, ..Segment::default() };
            return Some(());
        }
        if selector & 4 != 0 { return c.gp(code); }
        let d = c.descriptor(selector, 13)?;
        if d.is_normal() || d.kind() != 2 { return c.gp(code); }
        if !d.present() { return c.fail(11, Some(code)); }
        c.ldt = Segment::new(selector, d);
        Some(())
    }
    fn ltr[M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        c.supervisor()?;
        c.count += 2 * cost::TABLE;
        let selector = c.read::<1, M>(o)? as u16;
        let code = selector & !3;
        if code == 0 || selector & 4 != 0 { return c.gp(code); }
        let d = c.descriptor(selector, 13)?;
        if d.is_normal() || !matches!(d.kind(), 1 | 9) { return c.gp(code); }
        if !d.present() { return c.fail(11, Some(code)); }
        c.system_store::<0>(d.at.wrapping_add(5), d.high >> 8 & 0xFF | 2)?;
        c.task = Segment::new(selector, d);
        c.task_is_wide = d.kind() & 8 != 0;
        Some(())
    }
    fn lar[S: u8, M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        let selector = c.read::<1, M>(o)? as u16;
        let d = c.visible(selector)?.filter(|d| d.is_normal() || matches!(d.kind(), 1..=5 | 9 | 11 | 12));
        if let Some(d) = d { c.set_reg::<S>(o.reg, d.high & if S == 1 { 0xFF00 } else { 0xF0_FF00 }); }
        c.set_zero(d.is_some());
        Some(())
    }
    fn lsl[S: u8, M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        let selector = c.read::<1, M>(o)? as u16;
        let d = c.visible(selector)?.filter(|d| d.is_normal() || matches!(d.kind(), 1 | 2 | 3 | 9 | 11));
        if let Some(d) = d { c.set_reg::<S>(o.reg, d.limit()); }
        c.set_zero(d.is_some());
        Some(())
    }
    /// VERR, VERW.
    fn verify[W: bool, M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        let selector = c.read::<1, M>(o)? as u16;
        let ok = c.visible(selector)?.is_some_and(|d| if W { d.is_data() && d.is_open() } else { d.is_data() || d.is_code() && d.is_open() });
        c.set_zero(ok);
        Some(())
    }
    fn arpl[M: u8](c, o) {
        if !c.descriptors() { return c.undefined(); }
        let (a, b) = (c.read::<1, M>(o)?, c.reg::<1>(o.reg));
        let raise = a & 3 < b & 3;
        if raise { c.write::<1, M>(o, a & !3 | b & 3)?; }
        c.set_zero(raise);
        Some(())
    }
    fn mov_from_control[](c, o) {
        c.supervisor()?;
        let v = match o.reg { 0 => c.cr0, 2 => c.cr2, 3 => c.cr3, _ => return c.undefined() };
        c.set_reg::<2>(o.rm, v);
        Some(())
    }
    fn mov_debug[TO: bool](c, o) {
        c.supervisor()?;
        // 4 and 5 are other names for 6 and 7.
        let n = if matches!(o.reg, 4 | 5) { o.reg + 2 } else { o.reg } as usize & 7;
        if TO { c.dr[n] = c.reg::<2>(o.rm) } else { let v = c.dr[n]; c.set_reg::<2>(o.rm, v) }
        Some(())
    }
    fn mov_test[TO: bool](c, o) {
        c.supervisor()?;
        let n = o.reg as usize & 7;
        if TO { c.tr[n] = c.reg::<2>(o.rm) } else { let v = c.tr[n]; c.set_reg::<2>(o.rm, v) }
        Some(())
    }
}

jumps! {
    /// No interrupt may come before the next instruction, which loads SP.
    fn mov_ss_rm[M: u8](c, o) {
        let v = c.read::<1, M>(o)?;
        c.load_segment(SS, v as u16)?;
        c.shadow = true;
        c.leave(o)
    }
    fn pop_ss[S: u8](c, o) {
        let (v, sp) = (c.load::<1>(SS as u8, c.r[4] & c.stack)?, c.r[4].wrapping_add(1 << S));
        let mask = c.stack;
        c.load_segment(SS, v as u16)?;
        c.r[4] = c.r[4] & !mask | sp & mask;
        c.shadow = true;
        c.leave(o)
    }
    fn pop_flags[S: u8](c, o) {
        if c.virtual_8086() && c.flags.iopl() != 3 { return c.gp(0); }
        let v = c.pop::<S>()?;
        c.set_program_flags::<S>(v, 0);
        c.leave(o)
    }
    fn output[S: u8, I: bool](c, o) {
        let port = if I { o.imm.get() } else { c.r[2] } as u16;
        c.may_port(port, S)?;
        let v = c.reg::<S>(0);
        c.touched = true;
        c.away |= c.bus.output(&mut c.mem, port, S, v, &mut c.count);
        c.see_planes();
        c.leave(o)
    }
    fn lmsw[M: u8](c, o) {
        c.supervisor()?;
        let v = c.read::<1, M>(o)?;
        // It can't leave protected mode.
        c.set_cr0(c.cr0 & !(MP | EM | TS) | v & (PE | MP | EM | TS))?;
        c.leave(o)
    }
    fn mov_to_control[](c, o) {
        c.supervisor()?;
        let v = c.reg::<2>(o.rm);
        match o.reg {
            0 => c.set_cr0(v)?,
            2 => c.cr2 = v,
            3 => { c.cr3 = v; c.remap() }
            _ => return c.undefined(),
        }
        c.leave(o)
    }
    fn jump_far[S: u8](c, o) { c.far_from::<S>(o, o.disp.get() as u16, o.imm.get(), false) }
    fn call_far[S: u8](c, o) { c.far_from::<S>(o, o.disp.get() as u16, o.imm.get(), true) }
    fn jump_far_mem[S: u8](c, o) { let (selector, offset) = c.far_pointer::<S>(o)?; c.far_from::<S>(o, selector, offset, false) }
    fn call_far_mem[S: u8](c, o) { let (selector, offset) = c.far_pointer::<S>(o)?; c.far_from::<S>(o, selector, offset, true) }
    fn return_far[S: u8](c, o) { c.far_return::<S>(o.imm.get())?; None }
    fn interrupt_return[S: u8](c, o) {
        c.back = o.next as u32;
        c.interrupt_return::<S>()?;
        c.back = 0;
        None
    }
    /// INT n. INT 3 and INTO aren't asked for IOPL in virtual 8086 mode (K).
    fn software_interrupt[K: bool](c, o) {
        if !K && c.virtual_8086() && c.flags.iopl() != 3 { return c.gp(0); }
        c.interrupt_by(o, o.imm.get() as u8)
    }
    fn into[](c, o) {
        if c.flags.over() { c.interrupt_by(o, 4) } else { c.eip = c.after(o); Some(()) }
    }
    /// ICEBP.
    fn trap[](c, o) { c.interrupt_by(o, 1) }
}

/// AX of INT 2Fh, "kernel idle": a graphical system on top of DOS says with it that none of its programs has anything to do. It never uses HLT.
const IDLE: u16 = 0x1689;

impl<B: Bus> Cpu<B> {
    fn far_pointer<const S: u8>(&mut self, o: Step<B>) -> Option<(u16, u32)> {
        let at = self.address(o);
        let offset = self.load::<S>(o.seg, at)?;
        let selector = self.load::<1>(o.seg, at.wrapping_add(1 << S) & !0 >> (o.short & 31))?;
        Some((selector as u16, offset))
    }

    /// Always leaves the block.
    fn far_from<const S: u8>(&mut self, o: Step<B>, selector: u16, offset: u32, call: bool) -> Done {
        let next = self.after(o);
        self.back = o.next as u32;
        self.far::<S>(selector, offset, call.then_some(next))?;
        self.back = 0;
        None
    }

    fn interrupt_by(&mut self, o: Step<B>, vector: u8) -> Done {
        let old = self.eip;
        self.eip = self.after(o);
        if self.deliver(vector, None, true).is_none() && !self.switched {
            self.eip = old;
        }
        self.quiet = self.fault.is_none();
        // DOS makes INT 28h again and again while it waits for a key.
        if (vector == 0x28 || vector == 0x2F && self.r[0] as u16 == IDLE) && self.quiet {
            self.nap();
        }
        None
    }

    /// Code of 32 bits runs.
    pub fn is_wide(&self) -> bool {
        self.seg[CS].big()
    }

    pub fn privilege(&self) -> u8 {
        self.cpl
    }
}

const _: () = assert!(flags::ALL & 2 == 0);
