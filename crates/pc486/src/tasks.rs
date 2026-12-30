//! Tasks: the processor's own way to change from one program to another.

use crate::flags::NT;
use crate::segments::{CS, DS, Descriptor, ES, FS, GS, SS, Segment};
use crate::{Bus, Cpu, Done, PG, TS};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    Jump,
    Call,
    Interrupt,
    Return,
}

/// EIP, flags, the eight registers, then ES, CS, SS, DS, FS, GS, LDT: where they are in the two kinds of task segments.
const WIDE: u32 = 0x20;
const NARROW: u32 = 0x0E;

impl<B: Bus> Cpu<B> {
    fn bad_task<T>(&mut self, selector: u16) -> Option<T> {
        self.fail(10, Some(selector & !3))
    }

    /// SS and ESP for an inner privilege.
    pub(crate) fn task_stack(&mut self, privilege: u8) -> Option<(u16, u32)> {
        let task = self.task;
        let n = privilege as u32;
        let wide = self.task_is_wide;
        let (at, last) = if wide { (4 + 8 * n, 9 + 8 * n) } else { (2 + 4 * n, 5 + 4 * n) };
        if last > task.limit {
            return self.bad_task(task.selector);
        }
        let at = task.base.wrapping_add(at);
        Some(if wide { (self.system_load::<1>(at + 4)? as u16, self.system_load::<2>(at)?) } else { (self.system_load::<1>(at + 2)? as u16, self.system_load::<1>(at)?) })
    }

    pub(crate) fn task_of_gate(&mut self, selector: u16) -> Option<Descriptor> {
        let code = selector & !3;
        if selector & 4 != 0 {
            return self.gp(code);
        }
        let d = self.descriptor(selector, 13)?;
        if d.is_normal() || !matches!(d.kind(), 1 | 9) {
            return self.gp(code);
        }
        if !d.present() {
            return self.fail(11, Some(code));
        }
        Some(d)
    }

    pub(crate) fn return_from_task(&mut self) -> Done {
        let selector = self.system_load::<1>(self.task.base)? as u16;
        let d = self.descriptor(selector, 10)?;
        if selector & 4 != 0 || d.is_normal() || !matches!(d.kind(), 3 | 11) {
            return self.bad_task(selector);
        }
        if !d.present() {
            return self.fail(11, Some(selector & !3));
        }
        self.switch_task(selector, d, Why::Return, None)
    }

    fn set_busy(&mut self, d: Descriptor, busy: bool) -> Done {
        let access = d.high >> 8 & 0xFF;
        self.system_store::<0>(d.at.wrapping_add(5), if busy { access | 2 } else { access & !2 })
    }

    pub(crate) fn switch_task(&mut self, selector: u16, d: Descriptor, why: Why, code: Option<u16>) -> Done {
        let wide = d.kind() & 8 != 0;
        let next = Segment::new(selector, d);
        if next.limit < if wide { 0x67 } else { 0x2B } {
            return self.bad_task(selector);
        }
        // All of the new one is read before the old one is written.
        let mut v = [0; 17];
        let mut cr3 = 0;
        if wide {
            cr3 = self.system_load::<2>(next.base + 0x1C)?;
            for (i, v) in v.iter_mut().enumerate() {
                *v = self.system_load::<2>(next.base + WIDE + 4 * i as u32)?;
            }
        } else {
            for (i, v) in v.iter_mut().enumerate() {
                // Two segments fewer.
                *v = match i {
                    14 | 15 => 0,
                    16 => self.system_load::<1>(next.base + NARROW + 28)?,
                    _ => self.system_load::<1>(next.base + NARROW + 2 * i as u32)? | if (2..10).contains(&i) { 0xFFFF_0000 } else { 0 },
                };
            }
        }
        // Where the old one goes on: this is called with EIP at the instruction, `back` says how far behind it goes on.
        let old = self.task;
        let mut flags = self.flags.get();
        if why == Why::Return {
            flags &= !NT;
        }
        let eip = self.eip.wrapping_add(core::mem::take(&mut self.back));
        let mut keep = [eip, flags, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        keep[2..10].copy_from_slice(&self.r[..8]);
        for (to, i) in keep[10..].iter_mut().zip([ES, CS, SS, DS, FS, GS]) {
            *to = self.seg[i].selector as u32;
        }
        for (i, v) in keep.into_iter().enumerate() {
            if self.task_is_wide {
                self.system_store::<2>(old.base + WIDE + 4 * i as u32, v)?;
            } else if i < 14 {
                self.system_store::<1>(old.base + NARROW + 2 * i as u32, v)?;
            }
        }
        if matches!(why, Why::Jump | Why::Return)
            && let Some(Some(d)) = self.look_up(old.selector)
        {
            self.set_busy(d, false)?;
        }
        if matches!(why, Why::Call | Why::Interrupt) {
            self.system_store::<1>(next.base, old.selector as u32)?;
        }
        if why != Why::Return {
            self.set_busy(d, true)?;
        }

        // From here on it is the new one that has the trouble.
        self.switched = true;
        (self.task, self.task_is_wide) = (next, wide);
        self.cr0 |= TS;
        if wide && self.cr0 & PG != 0 && self.cr3 != cr3 {
            self.cr3 = cr3;
            self.remap();
        }
        self.eip = v[0];
        self.flags.set(v[1] | if matches!(why, Why::Call | Why::Interrupt) { NT } else { 0 });
        self.see_interrupts();
        self.r[..8].copy_from_slice(&v[2..10]);
        let ldt = v[16] as u16;
        self.ldt = Segment { selector: ldt, ..Segment::default() };
        for i in [ES, CS, SS, DS, FS, GS] {
            self.set_segment(i, Segment::default());
        }
        let (es, cs, ss, ds, fs, gs) = (v[10] as u16, v[11] as u16, v[12] as u16, v[13] as u16, v[14] as u16, v[15] as u16);
        if ldt & !3 != 0 {
            let d = self.descriptor(ldt, 10)?;
            if ldt & 4 != 0 || d.is_normal() || d.kind() != 2 || !d.present() {
                return self.bad_task(ldt);
            }
            self.ldt = Segment::new(ldt, d);
        }
        if self.virtual_8086() {
            self.set_privilege(3);
            for (i, s) in [(ES, es), (SS, ss), (DS, ds), (FS, fs), (GS, gs)] {
                self.load_segment(i, s)?;
            }
            self.set_virtual_cs(cs);
        } else {
            let privilege = (cs & 3) as u8;
            if cs & !3 == 0 {
                return self.bad_task(cs);
            }
            let d = self.descriptor(cs, 10)?;
            if !d.is_code() || if d.conforms() { d.privilege() > privilege } else { d.privilege() != privilege } {
                return self.bad_task(cs);
            }
            if !d.present() {
                return self.fail(11, Some(cs & !3));
            }
            self.set_privilege(privilege);
            self.set_segment(CS, Segment::new(cs, d));
            let s = self.stack_segment(ss, privilege, 10)?;
            self.set_segment(SS, s);
            for (i, s) in [(ES, es), (DS, ds), (FS, fs), (GS, gs)] {
                if self.load_segment(i, s).is_none() {
                    if let Some(f) = &mut self.fault
                        && f.vector == 13
                    {
                        f.vector = 10;
                    }
                    return None;
                }
            }
        }
        if let Some(code) = code {
            if wide { self.push::<2>(code as u32)? } else { self.push::<1>(code as u32)? }
        }
        if self.eip > self.seg[CS].limit {
            return self.gp(0);
        }
        self.switched = false;
        Some(())
    }
}
