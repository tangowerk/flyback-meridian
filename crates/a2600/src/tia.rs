//! The chip that makes the picture, clock by clock: 228 colour clocks a line, three to a cycle of the processor. It knows nothing of lines above and
//! below: what is to be seen is what its registers hold while the beam passes.
//!
//! After Andrew Towers' "Atari 2600 TIA Hardware Notes" (2003), which were read from the chip's drawings, and what people have measured since.
//! How many clocks a register takes until it is seen is in [`Tia::write`].

use crate::movers::{Player, Stroke};
use crate::sound::{Voice, mixed};
use crate::state::{Keep, Keeper, kept};

/// Clocks of a line, and those before its first dot.
pub const LINE: u8 = 228;
pub const BLANK: u8 = 68;
pub const WIDTH: usize = 160;

/// Registers by their number.
pub mod reg {
    pub const VSYNC: u8 = 0x00;
    pub const VBLANK: u8 = 0x01;
    pub const WSYNC: u8 = 0x02;
    pub const RSYNC: u8 = 0x03;
    pub const NUSIZ0: u8 = 0x04;
    pub const NUSIZ1: u8 = 0x05;
    pub const COLUP0: u8 = 0x06;
    pub const COLUBK: u8 = 0x09;
    pub const CTRLPF: u8 = 0x0A;
    pub const REFP0: u8 = 0x0B;
    pub const REFP1: u8 = 0x0C;
    pub const PF0: u8 = 0x0D;
    pub const PF1: u8 = 0x0E;
    pub const PF2: u8 = 0x0F;
    pub const RESP0: u8 = 0x10;
    pub const RESBL: u8 = 0x14;
    pub const AUDC0: u8 = 0x15;
    pub const AUDV1: u8 = 0x1A;
    pub const GRP0: u8 = 0x1B;
    pub const GRP1: u8 = 0x1C;
    pub const ENAM0: u8 = 0x1D;
    pub const ENABL: u8 = 0x1F;
    pub const HMP0: u8 = 0x20;
    pub const HMBL: u8 = 0x24;
    pub const VDELP0: u8 = 0x25;
    pub const VDELP1: u8 = 0x26;
    pub const VDELBL: u8 = 0x27;
    pub const RESMP0: u8 = 0x28;
    pub const RESMP1: u8 = 0x29;
    pub const HMOVE: u8 = 0x2A;
    pub const HMCLR: u8 = 0x2B;
    pub const CXCLR: u8 = 0x2C;
}
use reg::*;

/// Bits of what is at a dot.
const P0: u8 = 1;
const M0: u8 = 2;
const P1: u8 = 4;
const M1: u8 = 8;
const BL: u8 = 16;
const PF: u8 = 32;

/// Pairs that have met, in the order of the registers that tell them: bit 7 and bit 6 of each.
const PAIRS: [(u8, u8); 16] =
    [(M0, P1), (M0, P0), (M1, P0), (M1, P1), (P0, PF), (P0, BL), (P1, PF), (P1, BL), (M0, PF), (M0, BL), (M1, PF), (M1, BL), (BL, PF), (0xFF, 0xFF), (P0, P1), (M0, M1)];

/// For everything that can be at a dot the pairs in it.
static MEETS: [u16; 64] = {
    let mut all = [0; 64];
    let mut at = 0;
    while at < 64 {
        let mut i = 0;
        while i < 16 {
            let (a, b) = PAIRS[i];
            if at as u8 & a != 0 && at as u8 & b != 0 && a != 0xFF {
                all[at] |= 1 << i;
            }
            i += 1;
        }
        at += 1;
    }
    all
};

/// Which of the four colours is seen: player 0, player 1, playfield, background. Without and with the playfield in front.
static FRONT: [[u8; 64]; 2] = {
    let mut all = [[3; 64]; 2];
    let mut at = 0;
    while at < 64 {
        let (one, other, field) = (at as u8 & (P0 | M0) != 0, at as u8 & (P1 | M1) != 0, at as u8 & (PF | BL) != 0);
        all[0][at] = if one { 0 } else if other { 1 } else if field { 2 } else { 3 };
        all[1][at] = if field { 2 } else if one { 0 } else if other { 1 } else { 3 };
        at += 1;
    }
    all
};

/// A register that is changed in so many clocks.
#[derive(Clone, Copy, Default)]
struct Late {
    left: u8,
    register: u8,
    value: u8,
}
kept!(Late { left register value });

/// How objects are moved before a line: one clock more for each step, every fourth clock, while they stand still.
#[derive(Clone, Default)]
struct Motion {
    /// Goes from 0 to 15 and is compared with each register. Then it stays at 0.
    step: u8,
    runs: bool,
    /// Who still gets clocks: until its register was right once, even for lines.
    more: [bool; 5],
    /// The registers, as steps to the left from 0 to 15.
    by: [u8; 5],
}
kept!(Motion { step runs more by });

#[derive(Clone)]
pub struct Tia {
    /// The next clock of the line.
    pub clock: u8,
    /// Nothing is sent, and the objects stand still.
    blank: bool,
    /// The line begins eight dots later.
    is_short: bool,
    pub wsync: bool,
    pub vsync: bool,
    pub vblank: u8,
    late: [Late; 4],
    waiting: u8,
    pub players: [Player; 2],
    /// The missiles and the ball.
    pub strokes: [Stroke; 3],
    /// Clocks until each of the five counters is reset; 0: it isn't.
    resets: [u8; 5],
    resetting: bool,
    motion: Motion,
    /// Twenty bits, the first one on the left is bit 0.
    field: u32,
    is_field: bool,
    /// The right half goes backwards.
    is_mirrored: bool,
    control: u8,
    pub colours: [u8; 4],
    /// See [`PAIRS`].
    pub met: u16,
    pub voices: [Voice; 2],
    /// What each dot of the line looks like, as the upper seven bits of a colour.
    pub dots: [u8; WIDTH],
}
impl Keep for Tia {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { clock, blank, is_short, wsync, vsync, vblank, late, waiting, players, strokes, resets, resetting, motion, field, is_field, is_mirrored, control, colours, met, voices, dots } = self;
        clock.keep(k);
        blank.keep(k);
        is_short.keep(k);
        wsync.keep(k);
        vsync.keep(k);
        vblank.keep(k);
        late.keep(k);
        waiting.keep(k);
        players.keep(k);
        strokes.keep(k);
        resets.keep(k);
        resetting.keep(k);
        motion.keep(k);
        field.keep(k);
        is_field.keep(k);
        is_mirrored.keep(k);
        control.keep(k);
        colours.keep(k);
        met.keep(k);
        voices.keep(k);
        dots.keep(k);
    }
}

impl Default for Tia {
    fn default() -> Self {
        Self {
            clock: 0, blank: true, is_short: false, wsync: false, vsync: false, vblank: 0, late: Default::default(), waiting: 0, players: Default::default(), strokes: Default::default(), resets: [0; 5], resetting: false,
            motion: Motion { by: [8; 5], ..Motion::default() }, field: 0, is_field: false, is_mirrored: false, control: 0, colours: [0; 4], met: 0, voices: Default::default(), dots: [0; WIDTH],
        }
    }
}

impl Tia {
    /// At the end of a cycle. Some registers take a while until they are seen.
    pub fn write(&mut self, register: u8, value: u8) {
        let left = match register {
            PF0..=PF2 | HMP0..=HMBL | HMCLR => 2,
            VBLANK | REFP0 | REFP1 | GRP0..=ENABL => 1,
            RESP0..=RESBL => {
                // Two clocks by the beam, whether the counter stands or goes.
                self.resets[(register - RESP0) as usize] = 3;
                self.resetting = true;
                return;
            }
            HMOVE => 6,
            _ => return self.set(register, value),
        };
        // Three clocks between two of them: there are never more than two.
        let waiting = self.waiting as usize & 3;
        self.late[waiting] = Late { left, register, value };
        self.waiting = waiting as u8 + 1;
    }

    #[cold]
    #[inline(never)]
    fn what_is_late(&mut self) {
        let (late, count) = (self.late, self.waiting.min(4) as usize);
        self.waiting = 0;
        for mut one in late.into_iter().take(count) {
            if one.left == 0 {
                self.set(one.register, one.value);
            } else {
                one.left -= 1;
                self.late[self.waiting as usize & 3] = one;
                self.waiting += 1;
            }
        }
    }

    fn set(&mut self, register: u8, value: u8) {
        let bit = value & 2 != 0;
        match register {
            VSYNC => self.vsync = bit,
            VBLANK => self.vblank = value,
            WSYNC => self.wsync = true,
            // The line ends after one cycle more.
            RSYNC => {
                self.clock = LINE - 3;
                self.blank = true;
            }
            NUSIZ0 | NUSIZ1 => {
                let i = (register - NUSIZ0) as usize;
                self.players[i].copies = value & 7;
                (self.strokes[i].copies, self.strokes[i].wide) = (value & 7, 1 << (value >> 4 & 3));
            }
            COLUP0..=COLUBK => self.colours[(register - COLUP0) as usize] = value >> 1,
            CTRLPF => {
                self.control = value;
                self.strokes[2].wide = 1 << (value >> 4 & 3);
            }
            REFP0 | REFP1 => self.players[(register - REFP0) as usize].mirrored = value & 8 != 0,
            PF0 => self.field = self.field & 0xF_FFF0 | (value >> 4) as u32,
            PF1 => self.field = self.field & 0xF_F00F | (value.reverse_bits() as u32) << 4,
            PF2 => self.field = self.field & 0x0_0FFF | (value as u32) << 12,
            AUDC0..=AUDV1 => {
                let voice = &mut self.voices[(register - AUDC0) as usize & 1];
                match (register - AUDC0) >> 1 {
                    0 => voice.control = value & 15,
                    1 => voice.pitch = value & 31,
                    _ => voice.volume = value & 15,
                }
            }
            GRP0 => {
                self.players[0].new = value;
                self.players[1].old = self.players[1].new;
            }
            GRP1 => {
                self.players[1].new = value;
                self.players[0].old = self.players[0].new;
                self.strokes[2].old = self.strokes[2].new;
            }
            ENAM0..=ENABL => self.strokes[(register - ENAM0) as usize].new = bit,
            HMP0..=HMBL => self.motion.by[(register - HMP0) as usize] = value >> 4 ^ 8,
            VDELP0 | VDELP1 => self.players[(register - VDELP0) as usize].is_old = value & 1 != 0,
            VDELBL => self.strokes[2].is_old = value & 1 != 0,
            RESMP0 | RESMP1 => self.strokes[(register - RESMP0) as usize].locked = bit,
            HMOVE => {
                (self.motion.step, self.motion.runs, self.motion.more) = (0, true, [true; 5]);
                self.is_short = true;
            }
            HMCLR => self.motion.by = [8; 5],
            CXCLR => self.met = 0,
            _ => {}
        }
    }

    /// Two bits of what has met.
    pub fn read_met(&self, register: u8) -> u8 {
        let two = self.met >> (2 * (register & 7));
        (two as u8 & 1) << 7 | (two as u8 & 2) << 5
    }

    #[cold]
    #[inline(never)]
    fn reset(&mut self) {
        self.resetting = false;
        for (i, left) in self.resets.iter_mut().enumerate().filter(|(_, left)| **left > 0) {
            *left -= 1;
            if *left > 0 {
                self.resetting = true;
            } else if i < 2 {
                self.players[i].count = 0;
            } else {
                self.strokes[i - 2].count = 0;
                // Only the ball begins at once.
                self.strokes[i - 2].due |= i == 4;
            }
        }
    }

    fn move_on(&mut self) {
        let Motion { step, runs, more, by } = &mut self.motion;
        for i in 0..5 {
            more[i] &= by[i] != *step;
            if more[i] && self.blank {
                if i < 2 { self.players[i].clock() } else { self.strokes[i - 2].clock() };
            }
        }
        if *runs {
            *step = (*step + 1) & 15;
            *runs = *step != 0;
        }
    }

    /// One clock. True: it was the last one of its line.
    #[inline(always)]
    pub fn tick(&mut self) -> bool {
        if self.waiting != 0 {
            self.what_is_late();
        }
        if self.resetting {
            self.reset();
        }
        let clock = self.clock;
        match clock {
            0 => (self.blank, self.is_short, self.wsync, self.is_mirrored) = (true, false, false, false),
            BLANK if !self.is_short => self.blank = false,
            76 => self.blank = false,
            // In the middle it begins again, or goes back.
            148 => self.is_mirrored = self.control & 1 != 0,
            37 | 149 => self.voices.iter_mut().for_each(Voice::clock),
            _ => {}
        }
        if clock & 3 == 0 && (self.motion.runs || self.motion.more != [false; 5]) {
            self.move_on();
        }
        if clock >= BLANK {
            self.dot(clock - BLANK);
        }
        self.clock = if clock == LINE - 1 { 0 } else { clock + 1 };
        clock == LINE - 1
    }

    #[inline(always)]
    fn dot(&mut self, x: u8) {
        if x & 3 == 0 {
            let bit = x >> 2;
            self.is_field = self.field >> (if bit < 20 { bit } else if self.is_mirrored { 39 - bit } else { bit - 20 }) & 1 != 0;
        }
        if self.blank {
            self.dots[x as usize] = 0;
            return;
        }
        let mut there = if self.is_field { PF } else { 0 };
        let [p0, p1] = &mut self.players;
        let [m0, m1, ball] = &mut self.strokes;
        for (is, bit) in [(p0.clock(), P0), (p1.clock(), P1), (m0.clock(), M0), (m1.clock(), M1), (ball.clock(), BL)] {
            there |= (is as u8) * bit;
        }
        // The missile's own beat goes on from here, as if it had been reset two dots before.
        if m0.locked && p0.is_at_middle() {
            m0.count = 3;
        }
        if m1.locked && p1.is_at_middle() {
            m1.count = 3;
        }
        if self.vblank & 2 != 0 {
            self.dots[x as usize] = 0;
            return;
        }
        self.met |= MEETS[there as usize & 63];
        let in_front = self.control & 4 != 0;
        let mut which = FRONT[in_front as usize][there as usize & 63];
        // A score has the colours of the players, each in its half.
        if which == 2 && self.control & 2 != 0 && !in_front && there & BL == 0 {
            which = (x >= 80) as u8;
        }
        self.dots[x as usize] = self.colours[which as usize & 3];
    }

    /// Samples of a line: two, when the voices have moved on.
    pub fn sample(&self) -> i16 {
        mixed(&self.voices[0], &self.voices[1])
    }

    /// Whether nothing in it is what could never be.
    pub fn check(&self) -> bool {
        self.clock < LINE && self.waiting <= 4 && self.late.iter().all(|l| l.left < 8 && l.register < 0x40) && self.resets.iter().all(|r| *r < 4) && self.field < 1 << 20
            && self.motion.step < 16 && self.motion.by.iter().all(|b| *b < 16) && self.colours.iter().chain(&self.dots).all(|c| *c < 128)
            && self.players.iter().all(Player::check) && self.strokes.iter().all(Stroke::check) && self.voices.iter().all(Voice::check)
    }
}
