//! MOVS CMPS SCAS LODS STOS INS OUTS, once or as often as CX says.

use crate::alu::{self, cut};
use crate::blocks::Step;
use crate::flags::DF;
use crate::ops::jumps;
use crate::segments::ES;
use crate::{Bus, Cpu, Done};

pub const MOVS: u8 = 0;
pub const CMPS: u8 = 1;
pub const STOS: u8 = 2;
pub const LODS: u8 = 3;
pub const SCAS: u8 = 4;
pub const INS: u8 = 5;
pub const OUTS: u8 = 6;

/// `x` of the instruction.
pub const ONCE: u8 = 0;
pub const WHILE_EQUAL: u8 = 1;
pub const WHILE_OTHER: u8 = 2;

/// The seldom ones look around after so many, and all when their time is over.
const AT_ONCE: u32 = 4096;

jumps! {
    fn string[O: u8, S: u8](c, o) {
        if O == INS || O == OUTS {
            c.may_port(c.reg::<1>(2) as u16, S)?;
        }
        let mask = !0 >> (o.short & 31);
        let mut left = if o.x == ONCE { 1 } else { c.r[1] & mask };
        let mut done = 0;
        c.string_begins(left > 1);
        while left > 0 {
            if done >= AT_ONCE || done > 0 && c.count >= c.until {
                c.string_stops(done >= AT_ONCE);
                // On with the same instruction, after whoever waits.
                c.count += 1;
                c.eip = c.after(o) - o.len as u32;
                return Some(());
            }
            // Many at once stop where one after the other would: which of the two it is depends on what the tables remember.
            let time = c.until.saturating_sub(c.count) + (done == 0) as u64;
            let most = left.min(AT_ONCE - done).min(time.clamp(1, AT_ONCE as u64) as u32);
            let n = c.string_step::<O, S>(o, mask, most)?;
            done += n;
            c.count += n as u64 - (done == n) as u64;
            left -= n;
            if o.x != ONCE {
                c.r[1] = c.r[1] & !mask | left;
                if (O == CMPS || O == SCAS) && c.flags.zero() != (o.x == WHILE_EQUAL) {
                    break;
                }
            }
        }
        c.eip = c.after(o);
        if O == OUTS { None } else { Some(()) }
    }
}

impl<B: Bus> Cpu<B> {
    /// Some of them; how many.
    #[inline(always)]
    fn string_step<const O: u8, const S: u8>(&mut self, o: Step<B>, mask: u32, left: u32) -> Option<u32> {
        let (si, di) = (self.r[6] & mask, self.r[7] & mask);
        let size = 1u32 << S;
        let up = !self.flags.has(DF);
        if left > 1 && up && (O == MOVS || O == STOS) && mask == !0 >> (o.short & 31) {
            let n = self.many::<O, S>(o, si, di, left, mask);
            if n > 0 {
                return Some(n);
            }
        }
        let step = |at: u32| if up { at.wrapping_add(size) } else { at.wrapping_sub(size) } & mask;
        match O {
            MOVS => {
                let v = self.load::<S>(o.seg, si)?;
                self.store::<S>(ES as u8, di, v)?;
            }
            CMPS => {
                let (a, b) = (self.load::<S>(o.seg, si)?, self.load::<S>(ES as u8, di)?);
                alu::sub::<S>(&mut self.flags, a, b, 0);
            }
            STOS => self.store::<S>(ES as u8, di, self.reg::<S>(0))?,
            LODS => {
                let v = self.load::<S>(o.seg, si)?;
                self.set_reg::<S>(0, v);
            }
            SCAS => {
                let (a, b) = (self.reg::<S>(0), self.load::<S>(ES as u8, di)?);
                alu::sub::<S>(&mut self.flags, a, b, 0);
            }
            INS => {
                self.may_store(ES as u8, di, size)?;
                self.touched = true;
                let v = self.bus.input(self.r[2] as u16, S, &mut self.count);
                self.store::<S>(ES as u8, di, cut::<S>(v))?;
            }
            _ => {
                let v = self.load::<S>(o.seg, si)?;
                self.touched = true;
                self.away |= self.bus.output(&mut self.mem, self.r[2] as u16, S, v, &mut self.count);
                self.see_planes();
            }
        }
        if matches!(O, MOVS | CMPS | LODS | OUTS) {
            self.r[6] = self.r[6] & !mask | step(si);
        }
        if !matches!(O, LODS | OUTS) {
            self.r[7] = self.r[7] & !mask | step(di);
        }
        Some(1)
    }

    /// As many as lie in plain memory up to the end of a page; 0: one by one.
    fn many<const O: u8, const S: u8>(&mut self, o: Step<B>, si: u32, di: u32, left: u32, mask: u32) -> u32 {
        let Some((to, room)) = self.plain(ES as u8, di, true) else { return 0 };
        let mut n = left.min(room >> S);
        let bytes;
        if O == MOVS {
            let Some((from, there)) = self.plain(o.seg, si, false) else { return 0 };
            n = n.min(there >> S);
            bytes = (n as usize) << S;
            if from < to + bytes && to < from + bytes {
                // One after the other it may be a pattern that repeats itself.
                return 0;
            }
            if from + bytes > self.mem.len() || to + bytes > self.mem.len() {
                return 0;
            }
            self.mem.copy_within(from..from + bytes, to);
        } else {
            bytes = (n as usize) << S;
            let v = self.reg::<S>(0).to_le_bytes();
            let Some(room) = self.mem.get_mut(to..to + bytes) else { return 0 };
            match S {
                0 => room.fill(v[0]),
                1 => room.as_chunks_mut::<2>().0.fill([v[0], v[1]]),
                _ => room.as_chunks_mut::<4>().0.fill(v),
            }
        }
        if O == MOVS {
            self.r[6] = self.r[6] & !mask | si.wrapping_add(bytes as u32) & mask;
        }
        self.r[7] = self.r[7] & !mask | di.wrapping_add(bytes as u32) & mask;
        n
    }
}
