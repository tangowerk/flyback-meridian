//! The copper: it moves words into registers and waits for the beam. It takes every second cycle at most, the even ones.

use crate::board::{Board, CLOCKS, NEVER, Taken};
use crate::state::{Keep, Keeper, kept};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    /// The first word of an instruction.
    First,
    /// The second one.
    Second,
    /// Cycles in which a wait or a skip does nothing.
    Wait1,
    Wait2,
    Skip1,
    Skip2,
    /// The beam is where it was to be, and it wakes up; `true`: if the blitter is ready, too.
    Wakes(bool),
    /// Until the blitter is ready.
    ForBlitter,
    Jump1(u8),
    Jump2(u8),
    /// A new picture.
    Restart,
}

#[derive(Clone, Debug)]
pub struct Copper {
    /// When it does its next step.
    pub at: u64,
    state: State,
    pub lists: [u32; 2],
    pc: u32,
    ins: [u16; 2],
    skips: bool,
    /// It may write to the registers of the blitter.
    pub may_blit: bool,
}

impl Default for Copper {
    fn default() -> Self {
        Self { at: NEVER, state: State::Off, lists: [0; 2], pc: 0, ins: [0; 2], skips: false, may_blit: false }
    }
}

impl Copper {
    fn mask(&self) -> usize {
        (self.ins[1] & 0x7FFE | 0x8001) as usize
    }

    fn ignores_blitter(&self) -> bool {
        self.ins[1] & 0x8000 != 0
    }

    /// Whether the beam is at the place or behind it.
    fn is_there(&self, v: usize, h: usize) -> bool {
        let (mask, goal) = (self.mask(), (self.ins[0] & 0xFFFE) as usize);
        let (line, wanted) = (v & mask >> 8, (goal & mask) >> 8);
        // It compares with where the beam is going to be two cycles later.
        let h = if h < 0xE0 { h + 2 } else { h - 0xE0 };
        line > wanted || (line == wanted && h & mask & 0xFF >= goal & mask & 0xFF)
    }
}

impl Board {
    fn copper_next(&mut self, state: State, clocks: u64) {
        (self.copper.state, self.copper.at) = (state, self.now + clocks);
    }

    pub(crate) fn copper_restart(&mut self) {
        self.copper_next(State::Restart, 0);
    }

    pub(crate) fn copper_jump(&mut self, list: usize) {
        // Its own jump takes two slots more than one by the processor.
        let own = self.taken == Taken::Copper;
        self.copper_next(if own { State::Jump1(list as u8) } else { State::Jump2(list as u8) }, 2);
    }

    pub(crate) fn copper_after_blit(&mut self) {
        if self.copper.state == State::ForBlitter {
            if self.h & 1 == 0 && matches!(self.taken, Taken::Free | Taken::Blitter) {
                // Still in this cycle.
                self.copper_sleeps();
            } else {
                self.copper.at = self.now + 1;
            }
        }
    }

    fn copper_may(&mut self) -> bool {
        if self.taken != Taken::Free || !self.dma(0x80) {
            return false;
        }
        if self.h == 0xE0 {
            // It wants the last cycle of a line and can't have it, nor does anybody else.
            self.taken = Taken::Blocked;
            return false;
        }
        true
    }

    fn copper_word(&mut self) -> u16 {
        self.taken = Taken::Copper;
        let word = self.fetch_chip(self.copper.pc);
        self.copper.pc = self.copper.pc.wrapping_add(2);
        word
    }

    #[inline(never)]
    pub(crate) fn copper_step(&mut self) {
        let state = self.copper.state;
        match state {
            State::Off => {
                self.copper.at = NEVER;
                return;
            }
            State::Restart => {
                if self.dma(0x80) {
                    self.taken = Taken::Copper;
                }
                self.copper.pc = self.copper.lists[0];
                self.copper.skips = false;
                return self.copper_next(State::First, 2);
            }
            State::Jump1(list) => {
                if self.taken == Taken::Free {
                    self.taken = Taken::Copper;
                }
                return self.copper_next(State::Jump2(list), if self.h == 0xE0 { 1 } else { 2 });
            }
            State::Wait2 if !self.copper.ignores_blitter() && self.blitter.phase != crate::blitter::Phase::Off => {
                self.copper.skips = false;
                (self.copper.state, self.copper.at) = (State::ForBlitter, NEVER);
                return;
            }
            State::ForBlitter => {
                if !matches!(self.taken, Taken::Free | Taken::Blitter) {
                    self.copper.at = self.now + 1;
                    return;
                }
                return self.copper_sleeps();
            }
            State::Wakes(true) if self.blitter.phase != crate::blitter::Phase::Off => {
                (self.copper.state, self.copper.at) = (State::ForBlitter, NEVER);
                return;
            }
            _ => {}
        }
        if !self.copper_may() {
            self.copper.at = self.now + 1;
            return;
        }
        match state {
            State::First => {
                // The word before was a skip: now it counts.
                if self.copper.ins[0] & 1 != 0 && self.copper.ins[1] & 1 != 0 {
                    let ready = self.copper.ignores_blitter() || self.blitter.phase == crate::blitter::Phase::Off;
                    self.copper.skips = ready && self.copper.is_there(self.v, self.h);
                }
                self.copper.ins[0] = self.copper_word();
                self.copper_next(State::Second, 2);
            }
            State::Second => {
                let ins = [self.copper.ins[0], self.copper_word()];
                self.copper.ins[1] = ins[1];
                if ins[0] & 1 != 0 {
                    return self.copper_next(if ins[1] & 1 == 0 { State::Wait1 } else { State::Skip1 }, 2);
                }
                let reg = ins[0] & 0x1FE;
                let forbidden = match (self.copper.may_blit, self.config.ecs_agnus) {
                    (true, true) => 0,
                    (true, false) => 0x40,
                    _ => 0x80,
                };
                if reg < forbidden {
                    (self.copper.state, self.copper.at) = (State::Off, NEVER);
                    return;
                }
                self.copper_next(State::First, 2);
                if core::mem::take(&mut self.copper.skips) {
                    return;
                }
                self.write_register(reg, ins[1]);
            }
            State::Wait1 => self.copper_next(State::Wait2, 2),
            State::Wait2 => {
                self.copper.skips = false;
                self.copper_sleeps();
            }
            State::Skip1 => self.copper_next(State::Skip2, 2),
            State::Skip2 => self.copper_next(State::First, 2),
            State::Wakes(blitter) => {
                if self.h & 1 != 0 {
                    self.copper.at = self.now + 1;
                } else if blitter || self.copper.is_there(self.v, self.h) {
                    self.copper_next(State::First, 2);
                } else {
                    self.copper_sleeps();
                }
            }
            State::Jump2(list) => {
                self.copper.pc = self.copper.lists[list as usize];
                self.copper_next(State::First, 2);
            }
            _ => {}
        }
    }

    /// Until the beam gets there.
    fn copper_sleeps(&mut self) {
        let mask = self.copper.mask() >> 8;
        let wanted = (self.copper.ins[0] >> 8) as usize & mask;
        let (mut v, mut h, mut clocks) = (self.v, self.h, 0);
        while v <= self.last_line() {
            if v & mask >= wanted
                && let Some(there) = (h..CLOCKS).find(|h| self.copper.is_there(v, *h))
            {
                clocks += (there - h) as u64;
                return if clocks == 0 { self.copper_next(State::First, 2) } else { self.copper_next(State::Wakes(!self.copper.ignores_blitter()), clocks) };
            }
            clocks += (CLOCKS - h) as u64;
            (v, h) = (v + 1, 0);
        }
        (self.copper.state, self.copper.at) = (State::Off, NEVER);
    }
}

kept!(Copper { at state lists pc ins skips may_blit });

impl Keep for State {
    fn keep(&mut self, k: &mut Keeper) {
        use State::*;
        const PLAIN: [State; 9] = [Off, First, Second, Wait1, Wait2, Skip1, Skip2, ForBlitter, Restart];
        let mut code = match *self {
            Wakes(b) => [9, b as u8],
            Jump1(n) => [10, n],
            Jump2(n) => [11, n],
            plain => [PLAIN.iter().position(|s| *s == plain).unwrap_or(0) as u8, 0],
        };
        code.keep(k);
        k.refuse_if(code[0] > 11 || code[1] > 1);
        *self = match code[0] {
            9 => Wakes(code[1] != 0),
            10 => Jump1(code[1] & 1),
            11 => Jump2(code[1] & 1),
            n => PLAIN.get(n as usize).copied().unwrap_or_default(),
        };
    }
}
