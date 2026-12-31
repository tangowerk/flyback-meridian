//! What happens instead of the next instruction: traps, faults, interrupts, tracing, and the stack frames they leave.

use crate::blocks::Op;
use crate::{A7, Bus, Cpu, Done, M, PC, S};

/// Why an instruction wasn't done, or what follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    None,
    /// `format` 0, 2 or 3: with the latter two an address is there as well.
    Trap { vector: u8, format: u8, pc: u32, address: u32 },
    /// A page that isn't there or not allowed, or nobody has answered. `status`: the special status word.
    Access { at: u32, status: u16 },
}

pub(crate) const ACCESS: u8 = 2;
pub(crate) const ADDRESS: u8 = 3;
pub(crate) const ILLEGAL: u8 = 4;
pub(crate) const DIVIDE: u8 = 5;
pub(crate) const CHK: u8 = 6;
pub(crate) const TRAPCC: u8 = 7;
pub(crate) const PRIVILEGE: u8 = 8;
pub(crate) const TRACE: u8 = 9;
pub(crate) const LINE_A: u8 = 10;
pub(crate) const LINE_F: u8 = 11;
pub(crate) const FORMAT: u8 = 14;

impl<B: Bus> Cpu<B> {
    /// The instruction is refused: it is what the frame points to.
    #[cold]
    pub(crate) fn refuse<T>(&mut self, o: &Op<B>, vector: u8) -> Option<T> {
        self.fault = Fault::Trap { vector, format: 0, pc: self.here(o), address: 0 };
        None
    }

    /// It is done, and has found something: the frame points behind it, and says where it was.
    #[cold]
    pub(crate) fn found<T>(&mut self, o: &Op<B>, vector: u8) -> Option<T> {
        self.fault = Fault::Trap { vector, format: 2, pc: self.behind(o), address: self.here(o) };
        None
    }

    /// The instruction at `pc` goes to an odd address.
    #[cold]
    pub(crate) fn odd<T>(&mut self, pc: u32, to: u32) -> Option<T> {
        self.fault = Fault::Trap { vector: ADDRESS, format: 2, pc, address: to & !1 };
        None
    }

    /// Unless it runs for the supervisor.
    #[inline(always)]
    pub(crate) fn privileged(&mut self, o: &Op<B>) -> Done {
        if self.is_supervisor() { Some(()) } else { self.refuse(o, PRIVILEGE) }
    }

    /// The exception for `fault`. The instruction it belongs to is at `here`.
    #[cold]
    #[inline(never)]
    pub(crate) fn trouble(&mut self, here: u32) {
        match core::mem::replace(&mut self.fault, Fault::None) {
            Fault::None => {}
            Fault::Trap { vector, format, pc, address } => self.enter(vector, format, pc, address),
            Fault::Access { at, status } => self.access(here, at, status),
        }
    }

    /// Supervisor from now on, and nothing is traced. The status register before.
    fn begin(&mut self) -> u16 {
        let old = self.sr();
        self.set_system(old & 0x3700 | S);
        old
    }

    /// Words downwards onto the stack. If that fails the second time, there is nothing left to do.
    fn frame(&mut self, words: &[u16], vector: u8) -> Done {
        let begin = self.r[A7].wrapping_sub(2 * words.len() as u32);
        let put = |c: &mut Self| words.iter().enumerate().try_for_each(|(i, w)| c.store::<1>(begin.wrapping_add(2 * i as u32), *w as u32));
        if put(self).is_some() {
            self.r[A7] = begin;
            return Some(());
        }
        self.worse(vector)
    }

    /// An access went wrong while this exception began.
    fn worse(&mut self, vector: u8) -> Done {
        let fault = core::mem::replace(&mut self.fault, Fault::None);
        match fault {
            Fault::Access { at, status } if vector != ACCESS && vector != ADDRESS => self.access(self.r[PC], at, status),
            _ => self.halted = true,
        }
        None
    }

    fn enter(&mut self, vector: u8, format: u8, pc: u32, address: u32) {
        let sr = self.begin();
        let kind = (format as u16) << 12 | (vector as u16) << 2;
        let words = [sr, (pc >> 16) as u16, pc as u16, kind, (address >> 16) as u16, address as u16];
        self.r[PC] = pc;
        if self.frame(&words[..if format == 0 { 4 } else { 6 }], vector).is_some() {
            self.go_to_handler(vector);
        }
    }

    fn go_to_handler(&mut self, vector: u8) {
        match self.load::<2>(self.vbr.wrapping_add((vector as u32) << 2)) {
            None => {
                self.worse(vector);
            }
            Some(to) if to & 1 != 0 => {
                if vector == ACCESS || vector == ADDRESS {
                    self.halted = true;
                } else {
                    self.enter(ADDRESS, 2, self.r[PC], to & !1);
                }
            }
            Some(to) => self.r[PC] = to,
        }
    }

    fn access(&mut self, pc: u32, at: u32, status: u16) {
        let sr = self.begin();
        let mut words = [0; 30];
        let pairs = [(1, pc), (4, at), (10, at)];
        words[0] = sr;
        words[3] = 0x7000 | (ACCESS as u16) << 2;
        words[6] = status;
        for (i, v) in pairs {
            (words[i], words[i + 1]) = ((v >> 16) as u16, v as u16);
        }
        self.r[PC] = pc;
        if self.frame(&words, ACCESS).is_some() {
            self.go_to_handler(ACCESS);
        }
    }

    pub(crate) fn interrupt(&mut self) {
        let level = self.level;
        self.nmi = false;
        self.stopped = false;
        let vector = self.bus.acknowledge(level);
        let old = self.begin();
        self.sr = self.sr & !0x700 | (level as u16) << 8;
        let pc = self.r[PC];
        let mut words = [old, (pc >> 16) as u16, pc as u16, (vector as u16) << 2];
        if self.frame(&words, vector).is_none() {
            return;
        }
        if self.sr & M != 0 {
            // From the master's stack to that of interrupts: another frame there, that only leads back.
            (words[0], words[3]) = (old | S, words[3] | 0x1000);
            self.set_system(self.sr & !M);
            if self.frame(&words, vector).is_none() {
                return;
            }
        }
        self.go_to_handler(vector);
    }

    /// After an instruction that began with these two bits set.
    pub(crate) fn trace(&mut self, bits: u16, o: &Op<B>, here: u32, behind: u32) {
        // Only what goes somewhere else, or makes the processor fetch anew.
        let flows = self.r[PC] != behind || crate::decode::flows(o.code, o.ext);
        if bits & 2 != 0 || flows {
            self.stopped = false;
            self.enter(TRACE, 2, self.r[PC], here);
        }
    }

    pub(crate) fn rte(&mut self, o: &Op<B>) -> Done {
        self.privileged(o)?;
        loop {
            let sp = self.r[A7];
            let sr = self.load::<1>(sp)? as u16;
            let pc = self.load::<2>(sp.wrapping_add(2))?;
            let kind = self.load::<1>(sp.wrapping_add(6))?;
            let size = match kind >> 12 {
                0 | 1 => 8,
                2 | 3 => 12,
                7 => 60,
                _ => return self.refuse(o, FORMAT),
            };
            let (address, status) = if size == 60 { (self.load::<2>(sp.wrapping_add(8))?, self.load::<1>(sp.wrapping_add(12))?) } else { (0, 0) };
            self.r[A7] = sp.wrapping_add(size);
            self.set_sr(sr);
            if kind >> 12 == 1 {
                // Of which there may be another one on the next stack.
                if !self.is_supervisor() {
                    return self.refuse(o, FORMAT);
                }
                continue;
            }
            // Something that waited for the access to be done. It is never this processor that says so, but the frame may have been changed.
            let next = match status >> 13 {
                0 => return self.jump(o, pc),
                1 => (TRACE, 2),
                2 | 3 => (LINE_F, 2),
                _ => (self.fpu.waiting().unwrap_or(LINE_F), 3),
            };
            self.fault = Fault::Trap { vector: next.0, format: next.1, pc, address };
            return None;
        }
    }
}
