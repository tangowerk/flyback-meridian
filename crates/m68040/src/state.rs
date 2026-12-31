//! The processor as bytes and back, without its memory: that is up to its owner. What was decoded isn't kept, it comes again.

use luneo_beam_keep::{Keep, Keeper, kept};

use crate::exceptions::Fault;
use crate::float::{Exact, Float};
use crate::fpu::{Fpu, Frame};
use crate::memory::{self, Mmu};
use crate::{A7, Bus, Cpu, Flags, PC};

kept!(Flags { n z v c x });
kept!(Mmu { tc itt dtt urp srp mmusr });
kept!(Float { sign exp man });
kept!(Exact { sign exp man });
kept!(Frame { busy command tags e1 e3 out source destination result pc });
kept!(Fpu { r fpcr fpsr fpiar whole empty waits frame });

impl Default for Frame {
    fn default() -> Self {
        Self::NONE
    }
}

impl<B: Bus> Cpu<B> {
    /// Between two calls of [`Cpu::run`]. After it was read all of it is possible, whatever the bytes were, and nothing is known of
    /// [`Cpu::mem`]: that may be another one.
    pub fn keep_state(&mut self, k: &mut Keeper) {
        // The codes in one way only, whatever they came from.
        self.set_ccr(self.ccr());
        // The stack in use is a register; what is in its place here is of no use.
        self.stacks[Self::stack_of(self.sr)] = self.r[A7];
        self.r.keep(k);
        self.f.keep(k);
        self.count.keep(k);
        self.sr.keep(k);
        self.stacks.keep(k);
        [&mut self.vbr, &mut self.sfc, &mut self.dfc, &mut self.cacr].into_iter().for_each(|n| n.keep(k));
        self.mmu.keep(k);
        self.level.keep(k);
        [&mut self.nmi, &mut self.stopped, &mut self.halted].into_iter().for_each(|n| n.keep(k));
        self.fpu.keep(k);
        if k.is_reading() {
            // The places behind the registers are the interpreter's own.
            self.r[PC + 1..].fill(0);
            (self.f.c, self.f.x) = (self.f.c & 1, self.f.x & 1);
            self.sr &= 0xF700;
            self.level &= 7;
            self.user = if self.is_supervisor() { 0 } else { memory::USER };
            (self.stop, self.away, self.single, self.until, self.fault) = (false, false, false, 0, Fault::None);
            self.remap();
            self.blocks.forget_all();
        }
    }
}
