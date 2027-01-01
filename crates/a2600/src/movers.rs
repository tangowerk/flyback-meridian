//! What moves in front of the playfield: two players, two missiles and the ball. Each has a counter of its own that goes from 0 to 159 while dots are
//! sent to the TV set, and stands still meanwhile. It never knows where on the line it is: it begins to draw when it is through, so it is where
//! the program reset it, line after line.
//!
//! A counter consists of a clock of four beats (the two lower bits here) and forty steps. That it is through is found out at the last beat of a step, and
//! the drawing begins nearly a step later: whoever resets the counter in between moves the beginning with the beat.

use crate::state::kept;

/// Dots of a line, and of a whole round of a counter.
pub const ROUND: u8 = 160;
/// Nothing is drawn now.
const OFF: u8 = 8;
/// It begins with the next beat that counts.
const WAITS: u8 = 9;

/// Whether a copy begins nearly a step after this count, by the three lower bits of NUSIZ.
#[inline(always)]
fn begins(count: u8, copies: u8) -> bool {
    match count {
        159 => true,
        15 => matches!(copies, 1 | 3),
        31 => matches!(copies, 2 | 3 | 6),
        63 => matches!(copies, 4 | 6),
        _ => false,
    }
}

#[derive(Clone)]
pub struct Player {
    pub count: u8,
    /// A copy is due, and it is the first one of the round.
    due: bool,
    first: bool,
    /// Which of its eight dots is drawn.
    dot: u8,
    is_first: bool,
    /// What the program wrote last, and what that was when it wrote to the other player.
    pub new: u8,
    pub old: u8,
    pub is_old: bool,
    pub mirrored: bool,
    pub copies: u8,
}
kept!(Player { count due first dot is_first new old is_old mirrored copies });

impl Default for Player {
    fn default() -> Self {
        Self { count: 0, due: false, first: false, dot: OFF, is_first: false, new: 0, old: 0, is_old: false, mirrored: false, copies: 0 }
    }
}

impl Player {
    /// One clock. Whether there is a dot of it.
    #[inline(always)]
    pub fn clock(&mut self) -> bool {
        let beat = self.count & 3;
        if self.due && beat == 3 {
            (self.due, self.is_first) = (false, self.first);
            // One that is being drawn goes on: nothing but the end of its dots stops it.
            if self.dot == OFF {
                self.dot = WAITS;
            }
        }
        // Wide ones take every second or fourth clock.
        let counts = match self.copies {
            5 => beat & 1 == 0,
            7 => beat == 0,
            _ => true,
        };
        if counts && self.dot != OFF {
            self.dot = if self.dot == WAITS { 0 } else { self.dot + 1 };
        }
        if beat == 3 && begins(self.count, self.copies) {
            (self.due, self.first) = (true, self.count == ROUND - 1);
        }
        self.count = if self.count >= ROUND - 1 { 0 } else { self.count + 1 };
        let dots = if self.is_old { self.old } else { self.new };
        self.dot < OFF && dots >> (if self.mirrored { self.dot } else { 7 - self.dot }) & 1 != 0
    }

    /// The middle of its first copy is drawn: a missile that is locked to it is put there.
    pub fn is_at_middle(&self) -> bool {
        self.dot == 4 && self.is_first
    }

    pub fn check(&self) -> bool {
        self.count < ROUND && self.dot <= WAITS && self.copies < 8
    }
}

/// A missile, or the ball.
#[derive(Clone)]
pub struct Stroke {
    pub count: u8,
    pub due: bool,
    /// So many dots since it began.
    dot: u8,
    pub wide: u8,
    pub copies: u8,
    /// For a missile both are always the same but for `is_old`, which it has not.
    pub new: bool,
    pub old: bool,
    pub is_old: bool,
    /// Locked to its player: not to be seen.
    pub locked: bool,
}
kept!(Stroke { count due dot wide copies new old is_old locked });

impl Default for Stroke {
    fn default() -> Self {
        Self { count: 0, due: false, dot: OFF, wide: 1, copies: 0, new: false, old: false, is_old: false, locked: false }
    }
}

impl Stroke {
    #[inline(always)]
    pub fn clock(&mut self) -> bool {
        let beat = self.count & 3;
        if self.due && beat == 2 {
            (self.due, self.dot) = (false, 0);
        } else if self.dot < OFF {
            self.dot += 1;
        }
        if beat == 3 && begins(self.count, self.copies) {
            self.due = true;
        }
        self.count = if self.count >= ROUND - 1 { 0 } else { self.count + 1 };
        self.dot < self.wide && (if self.is_old { self.old } else { self.new }) && !self.locked
    }

    pub fn check(&self) -> bool {
        self.count < ROUND && self.dot <= OFF && self.wide <= OFF && self.copies < 8
    }
}
