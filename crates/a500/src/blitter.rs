//! The blitter: what a word takes is a little program of steps, one per cycle in which the bus is free for it.

use crate::board::{Board, Taken};
use crate::state::{kept, kept_kinds};

/// What happens in a step.
const FREE_BUS: u16 = 1;
const WRITE_D: u16 = 2;
const READ_A: u16 = 4;
const READ_B: u16 = 8;
const READ_C: u16 = 16;
const SHIFT_A: u16 = 32;
const SHIFT_B: u16 = 64;
const LOGIC: u16 = 128;
const AGAIN: u16 = 256;
/// Also behind the last step: whoever changes the channels of a running blitter may have gone past it.
const END: u16 = 512;
/// It takes the bus and does nothing with it.
const BUS: u16 = 1024;

/// By the channels in use: A, B, C, D from the highest bit.
const COPY: [[u16; 6]; 16] = {
    const I: u16 = FREE_BUS;
    const D: u16 = WRITE_D;
    [
        [I, I | AGAIN, 0, END, 0, 0],
        [LOGIC | I, D | SHIFT_A | AGAIN, LOGIC, D | END, 0, 0],
        [LOGIC | I, READ_C | SHIFT_A | AGAIN, LOGIC, END, 0, 0],
        [LOGIC | I, READ_C | SHIFT_A, D | AGAIN, LOGIC, D | END, 0],
        [LOGIC | I, READ_B | SHIFT_A, SHIFT_B | I | AGAIN, LOGIC, END, 0],
        [LOGIC | I, READ_B | SHIFT_A, D | SHIFT_B | AGAIN, LOGIC, D | END, 0],
        [LOGIC | I, READ_B | SHIFT_A, READ_C | SHIFT_B | AGAIN, LOGIC, END, 0],
        [LOGIC | I, READ_B | SHIFT_A, READ_C | SHIFT_B, D | AGAIN, LOGIC, D | END],
        [READ_A | LOGIC, SHIFT_A | I | AGAIN, LOGIC, END, 0, 0],
        [READ_A | LOGIC, D | SHIFT_A | AGAIN, LOGIC, D | END, 0, 0],
        [READ_A | LOGIC, READ_C | SHIFT_A | AGAIN, LOGIC, END, 0, 0],
        [READ_A | LOGIC, READ_C | SHIFT_A, D | AGAIN, LOGIC, D | END, 0],
        [READ_A | LOGIC, READ_B | SHIFT_A, SHIFT_B | I | AGAIN, LOGIC, END, 0],
        [READ_A | LOGIC, READ_B | SHIFT_A, D | SHIFT_B | AGAIN, LOGIC, D | END, 0],
        [READ_A | LOGIC, READ_B | SHIFT_A, READ_C | SHIFT_B | AGAIN, LOGIC, END, 0],
        [READ_A | LOGIC, READ_B | SHIFT_A, READ_C | SHIFT_B, D | AGAIN, LOGIC, D | END],
    ]
};

/// Filling takes one more where D is written and C isn't read.
const FILL: [[u16; 6]; 4] = [
    [LOGIC | FREE_BUS, WRITE_D, FREE_BUS | SHIFT_A | AGAIN, LOGIC, WRITE_D | END, 0],
    [LOGIC | FREE_BUS, READ_B | SHIFT_A, WRITE_D | SHIFT_B, FREE_BUS | AGAIN, LOGIC, WRITE_D | END],
    [READ_A | LOGIC, WRITE_D | SHIFT_A, FREE_BUS | AGAIN, LOGIC, WRITE_D | END, 0],
    [READ_A | LOGIC, READ_B | SHIFT_A, WRITE_D | SHIFT_B, FREE_BUS | AGAIN, LOGIC, WRITE_D | END],
];

/// By B and C.
const LINE: [[u16; 8]; 4] = {
    const I: u16 = FREE_BUS;
    [
        [I | SHIFT_A, I | SHIFT_B, I | LOGIC, I | AGAIN, 0, END, 0, 0],
        [I | SHIFT_A, READ_C | SHIFT_B, I | LOGIC, WRITE_D | AGAIN, 0, END, 0, 0],
        [I | SHIFT_A, READ_B, I | SHIFT_B, I | LOGIC, BUS, I | AGAIN, 0, I | END],
        [I | SHIFT_A, READ_B, READ_C | SHIFT_B, I | LOGIC, BUS, WRITE_D | AGAIN, 0, I | END],
    ]
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Off,
    First,
    Second,
    Runs,
}

#[derive(Clone, Debug, Default)]
pub struct Blitter {
    pub phase: Phase,
    /// The first step waits until then.
    from: u64,
    pub busy: bool,
    pub zero: bool,
    told: bool,
    pub con: [u16; 2],
    /// First and last word of A.
    pub masks: [u16; 2],
    /// A, B, C, D.
    pub pt: [u32; 4],
    pub modulo: [i16; 4],
    pub size: [u32; 2],
    left: [u32; 4],
    x: u32,
    y: u32,
    step: usize,
    /// Of A and B: the word as it was read, the one before, and shifted.
    pub new: [u16; 2],
    old: [u16; 2],
    shifted: [u16; 2],
    pub c: u16,
    d: u16,
    /// D isn't written: it holds nothing yet.
    locked: bool,
    /// While filling the state of the pen; in a line whether this is the first dot of the row.
    pen: bool,
}

fn shift(new: u16, old: u16, by: u16, down: bool) -> u16 {
    if down { (((new as u32) << 16 | old as u32) >> (16 - by)) as u16 } else { (((old as u32) << 16 | new as u32) >> by) as u16 }
}

/// The eight terms of the logic, chosen by a bit each.
#[inline(always)]
pub fn logic(a: u16, b: u16, c: u16, terms: u16) -> u16 {
    let pick = |bit: u16| 0u16.wrapping_sub(terms >> bit & 1);
    let of_c = |high: u16| pick(high) & c | pick(high - 1) & !c;
    a & (b & of_c(7) | !b & of_c(5)) | !a & (b & of_c(3) | !b & of_c(1))
}

/// From the right to the left, `pen` is down on entry or not.
#[inline(always)]
pub fn fill(d: u16, pen: &mut bool, exclusive: bool) -> u16 {
    let mut x = d;
    x ^= x << 1;
    x ^= x << 2;
    x ^= x << 4;
    x ^= x << 8;
    if *pen {
        x = !x;
    }
    *pen = x >> 15 != 0;
    if exclusive { x } else { x | d }
}

impl Blitter {
    /// BLTBDAT goes through the shifter at once.
    pub fn write_b(&mut self, value: u16) {
        self.new[1] = value;
        self.shifted[1] = shift(value, self.old[1], self.con[1] >> 12, self.con[1] & 2 != 0);
        self.old[1] = value;
    }

    fn begin(&mut self) {
        let line = self.con[1] & 1 != 0;
        (self.x, self.y) = (self.size[0], self.size[1]);
        self.old = [0; 2];
        self.locked = !line;
        self.pen = if line { true } else { self.con[1] & 4 != 0 };
    }

    /// The next dot of a line.
    fn dot(&mut self) {
        let (con, minus) = (self.con[1], self.con[1] & 0x40 != 0);
        self.pen = false;
        let sideways = |b: &mut Self, back: bool| {
            let a = b.con[0] >> 12;
            let (next, step) = if back { (a.wrapping_sub(1) & 15, if a == 0 { -2 } else { 0 }) } else { ((a + 1) & 15, if a == 15 { 2 } else { 0 }) };
            b.con[0] = b.con[0] & 0xFFF | next << 12;
            b.pt[2] = b.pt[2].wrapping_add_signed(step);
        };
        let down = |b: &mut Self, back: bool| {
            let modulo = b.modulo[2] as i32;
            b.pt[2] = b.pt[2].wrapping_add_signed(if back { -modulo } else { modulo });
            b.pen = true;
        };
        let (always, sometimes) = (con & 4 != 0, con & 8 != 0);
        if con & 0x10 != 0 {
            sideways(self, always);
            if !minus {
                down(self, sometimes);
            }
        } else {
            down(self, always);
            if !minus {
                sideways(self, sometimes);
            }
        }
        if self.con[0] & 0x800 != 0 {
            self.pt[0] = self.pt[0].wrapping_add_signed(self.modulo[if minus { 1 } else { 0 }] as i32);
        }
        self.con[1] = con & !0x40 | (((self.pt[0] as i16) < 0) as u16) << 6;
    }
}

impl Board {
    /// BLTSIZE was written.
    pub(crate) fn blit(&mut self, width: u32, height: u32) {
        self.blitter.size = [width, height];
        self.blitter.phase = Phase::First;
        self.blitter.from = self.now + 1;
    }

    /// Whether the blitter may have this cycle.
    #[inline(always)]
    fn blitter_may(&self) -> bool {
        self.taken == Taken::Free && self.dma(0x40) && (!self.cpu_waits || self.dmacon & 0x400 != 0)
    }

    #[inline(always)]
    pub(crate) fn blitter_step(&mut self) {
        match self.blitter.phase {
            Phase::Runs => {
                if self.blitter.con[1] & 1 == 0 { self.copy_step() } else { self.line_step() }
            }
            _ => self.blitter_starts(),
        }
    }

    #[inline(never)]
    fn blitter_starts(&mut self) {
        if self.now < self.blitter.from {
            return;
        }
        let may = self.blitter_may();
        let b = &mut self.blitter;
        if b.phase == Phase::First {
            b.left = [b.size[0]; 4];
            (b.zero, b.busy, b.told, b.step) = (true, true, false, 0);
            if may {
                b.phase = Phase::Second;
            }
        } else if may {
            b.begin();
            b.phase = Phase::Runs;
        }
    }

    /// Whether the step can be done. The end is told at its first try.
    #[inline(always)]
    fn blitter_gets(&mut self, what: u16, bus: bool, free: bool) -> bool {
        if what & END != 0 && !self.blitter.told {
            self.blitter.told = true;
            self.request_at(6, self.now + 1);
        }
        if (bus || free) && !self.blitter_may() {
            return false;
        }
        if bus {
            self.taken = Taken::Blitter;
        }
        true
    }

    #[inline(always)]
    fn blitter_moves(&mut self, channel: usize) -> u32 {
        let b = &mut self.blitter;
        let at = b.pt[channel];
        let mut step = 2;
        b.left[channel] -= 1;
        if b.left[channel] == 0 {
            b.left[channel] = b.size[0];
            step += b.modulo[channel] as i32;
        }
        b.pt[channel] = at.wrapping_add_signed(if b.con[1] & 2 != 0 { -step } else { step });
        at
    }

    #[inline(always)]
    fn copy_step(&mut self) {
        let (con0, con1) = (self.blitter.con[0], self.blitter.con[1]);
        let (used, fills) = ((con0 >> 8 & 15) as usize, con1 & 0x18 != 0);
        let program = if fills && used & 3 == 1 { &FILL[used >> 2] } else { &COPY[used] };
        let what = program.get(self.blitter.step).copied().unwrap_or(END);
        let writes = what & WRITE_D != 0;
        let locked = self.blitter.locked;
        if !self.blitter_gets(what, (writes && !locked) || what & (READ_A | READ_B | READ_C) != 0, (writes && locked) || what & FREE_BUS != 0) {
            return;
        }
        self.blitter.step += 1;
        let down = con1 & 2 != 0;
        if writes && !locked {
            let row = self.blitter.left[3] == 1;
            let at = self.blitter_moves(3);
            self.set_chip(at, self.blitter.d);
            if row {
                self.blitter.pen = con1 & 4 != 0;
            }
        }
        if what & READ_A != 0 {
            let at = self.blitter_moves(0);
            self.blitter.new[0] = self.fetch_chip(at);
        }
        if what & READ_B != 0 {
            let at = self.blitter_moves(1);
            self.blitter.new[1] = self.fetch_chip(at);
        }
        if what & READ_C != 0 {
            let at = self.blitter_moves(2);
            self.blitter.c = self.fetch_chip(at);
        }
        let b = &mut self.blitter;
        if what & SHIFT_A != 0 {
            let first = if b.x == b.size[0] { b.masks[0] } else { 0xFFFF };
            let last = if b.x == 1 { b.masks[1] } else { 0xFFFF };
            let a = b.new[0] & first & last;
            b.shifted[0] = shift(a, b.old[0], con0 >> 12, down);
            b.old[0] = a;
        }
        if what & SHIFT_B != 0 {
            b.shifted[1] = shift(b.new[1], b.old[1], con1 >> 12, down);
            b.old[1] = b.new[1];
        }
        if what & LOGIC != 0 {
            b.d = logic(b.shifted[0], b.shifted[1], b.c, con0);
            if !b.locked {
                if fills {
                    b.d = fill(b.d, &mut b.pen, con1 & 0x10 != 0);
                }
                b.zero &= b.d == 0;
            }
        }
        if what & AGAIN != 0 {
            b.locked = false;
            if b.x > 1 {
                b.x -= 1;
                b.step = 0;
            } else if b.y > 1 {
                (b.x, b.y) = (b.size[0], b.y - 1);
                b.step = 0;
            } else {
                b.busy = false;
            }
        }
        if what & END != 0 {
            (b.phase, b.busy) = (Phase::Off, false);
            self.copper_after_blit();
        }
    }

    #[inline(never)]
    fn line_step(&mut self) {
        let con0 = self.blitter.con[0];
        let what = LINE[(con0 >> 9 & 3) as usize].get(self.blitter.step).copied().unwrap_or(END);
        if !self.blitter_gets(what, what & (WRITE_D | READ_B | READ_C | BUS) != 0, what & FREE_BUS != 0) {
            return;
        }
        self.blitter.step += 1;
        if what & WRITE_D != 0 && !self.blitter.locked {
            self.set_chip(self.blitter.pt[3], self.blitter.d);
        }
        if what & READ_B != 0 {
            self.blitter.new[1] = self.fetch_chip(self.blitter.pt[1]);
            self.blitter.pt[1] = self.blitter.pt[1].wrapping_add_signed(self.blitter.modulo[1] as i32);
        }
        if what & READ_C != 0 {
            self.blitter.c = self.fetch_chip(self.blitter.pt[2]);
        }
        let b = &mut self.blitter;
        if what & SHIFT_A != 0 {
            b.shifted[0] = (b.new[0] & b.masks[0]) >> (con0 >> 12);
        }
        if what & SHIFT_B != 0 {
            b.shifted[1] = b.new[1].rotate_right((b.con[1] >> 12) as u32);
            b.con[1] = b.con[1].wrapping_sub(0x1000);
        }
        if what & LOGIC != 0 {
            b.d = logic(b.shifted[0], if b.shifted[1] & 1 != 0 { 0xFFFF } else { 0 }, b.c, con0);
            b.locked = (b.con[1] & 2 != 0 && !b.pen) || con0 & 0x200 == 0;
            b.dot();
            b.zero &= b.d == 0;
        }
        if what & AGAIN != 0 {
            b.locked = false;
            if b.y > 1 {
                (b.x, b.y, b.step) = (b.size[0], b.y - 1, 0);
            } else {
                b.busy = false;
            }
            b.pt[3] = b.pt[2];
        }
        if what & END != 0 {
            (b.phase, b.busy) = (Phase::Off, false);
            self.copper_after_blit();
        }
    }
}

kept_kinds!(Phase { Off First Second Runs });
kept!(Blitter { phase from busy zero told con masks pt modulo size left x y step new old shifted c d locked pen });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logic_does_all_256_functions() {
        let (a, b, c) = (0xF0F0u16, 0xCCCC, 0xAAAA);
        // With these inputs the result is the number of the function itself.
        (0..256).for_each(|terms| assert_eq!(logic(a, b, c, terms) & 0xFF, terms));
    }

    #[test]
    fn fills_between_two_dots() {
        let mut pen = false;
        assert_eq!(fill(0b0010_0000_0000_0100, &mut pen, false), 0b0011_1111_1111_1100);
        assert_eq!(fill(0b0010_0000_0000_0100, &mut pen, true), 0b0001_1111_1111_1100);
        assert!(!pen);
        assert_eq!(fill(0x0100, &mut pen, false), 0xFF00);
        assert!(pen);
    }
}
