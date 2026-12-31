//! What only the supervisor may do.

use crate::blocks::Op;
use crate::exceptions::ILLEGAL;
use crate::memory::Space;
use crate::{A7, Bus, Cpu, Done};

/// ORI, ANDI, EORI and MOVE to SR.
pub(crate) fn to_sr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let v = c.take_from(&o.a, 1)? as u16;
    c.settle_of(&o.a);
    let old = c.sr();
    c.set_sr(match o.code {
        0x007C => old | v,
        0x027C => old & v,
        0x0A7C => old ^ v,
        _ => v,
    });
    Some(())
}

pub(crate) fn from_sr<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    c.put_to(&o.b, 1, c.sr() as u32)
}

pub(crate) fn to_usp<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    c.stacks[0] = c.reg(o.a.reg);
    Some(())
}

pub(crate) fn from_usp<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let v = c.stacks[0];
    c.set::<2>(o.b.reg, v);
    Some(())
}

pub(crate) fn reset<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    c.bus.reset();
    // Devices may have been in the way of memory.
    c.remap();
    Some(())
}

pub(crate) fn stop<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    c.set_sr(o.a.disp as u16);
    c.stopped = true;
    Some(())
}

pub(crate) fn rte<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.rte(o)
}

pub(crate) fn movec<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let (general, special) = ((o.ext >> 12) as u8, o.ext & 0xFFF);
    if o.code & 1 == 0 {
        let v = match special {
            0x000 => c.sfc,
            0x001 => c.dfc,
            0x002 => c.cacr,
            0x003 => c.mmu.tc,
            0x004 | 0x005 => c.mmu.itt[special as usize & 1],
            0x006 | 0x007 => c.mmu.dtt[special as usize & 1],
            0x800 => c.stacks[0],
            0x801 => c.vbr,
            0x803 => c.other_stack(2),
            0x804 => c.other_stack(1),
            0x805 => c.mmu.mmusr,
            0x806 => c.mmu.urp,
            0x807 => c.mmu.srp,
            _ => return c.refuse(o, ILLEGAL),
        };
        c.set::<2>(general, v);
        return Some(());
    }
    let v = c.reg(general);
    // What a transparent register has room for.
    const TRANSPARENT: u32 = 0xFFFF_E364;
    match special {
        0x000 => c.sfc = v & 7,
        0x001 => c.dfc = v & 7,
        0x002 => c.cacr = v & 0x8000_8000,
        0x003 => c.mmu.tc = v & 0xC000,
        0x004 | 0x005 => c.mmu.itt[special as usize & 1] = v & TRANSPARENT,
        0x006 | 0x007 => c.mmu.dtt[special as usize & 1] = v & TRANSPARENT,
        0x800 => c.stacks[0] = v,
        0x801 => c.vbr = v,
        0x803 => c.set_other_stack(2, v),
        0x804 => c.set_other_stack(1, v),
        0x805 => c.mmu.mmusr = v,
        0x806 => c.mmu.urp = v & !0x1FF,
        0x807 => c.mmu.srp = v & !0x1FF,
        _ => return c.refuse(o, ILLEGAL),
    }
    if matches!(special, 3..=7 | 0x806 | 0x807) {
        c.remap();
    }
    Some(())
}

/// Reads or writes with the function code that is in SFC or DFC, as if somebody else did it.
pub(crate) fn moves<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let (n, size) = ((o.ext >> 12) as u8, (o.code >> 6 & 3) as u8);
    let at = c.place_of(&o.b)?;
    if o.ext & 0x800 != 0 {
        c.store_space(at, size, c.reg(n), c.dfc)?;
        c.settle_of(&o.b);
        return Some(());
    }
    let v = c.load_space(at, size, c.sfc)?;
    c.settle_of(&o.b);
    if n < 8 {
        c.set_any(n, size, v);
    } else {
        c.set::<2>(n, crate::ops::signed(v, size));
    }
    Some(())
}

/// CINV and CPUSH. Nobody sees that there are no caches: what is written is in memory at once, and in the code that was decoded from it.
pub(crate) fn cache<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)
}

/// Whichever page it is about, all are looked up again: they are quickly found.
pub(crate) fn pflush<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    c.remap();
    Some(())
}

pub(crate) fn ptest<B: Bus>(c: &mut Cpu<B>, o: &Op<B>) -> Done {
    c.privileged(o)?;
    let (at, write) = (c.reg(o.a.reg), o.code & 0x20 == 0);
    c.test_page(at, write, Space { user: c.dfc & 4 == 0, code: c.dfc & 3 == 2 });
    // It is looked up anew, but whoever has changed the tables has to say so with PFLUSH. The Macintosh asks thousands of times in a second.
    c.forget_page(at);
    Some(())
}

impl<B: Bus> Cpu<B> {
    /// Of those for interrupts and of the master, one may be in use.
    fn other_stack(&self, n: usize) -> u32 {
        if Self::stack_of(self.sr) == n { self.r[A7] } else { self.stacks[n] }
    }

    fn set_other_stack(&mut self, n: usize, value: u32) {
        if Self::stack_of(self.sr) == n {
            self.r[A7] = value;
        } else {
            self.stacks[n] = value;
        }
    }
}

