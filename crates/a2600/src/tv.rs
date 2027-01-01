//! What a TV set makes of the lines. No console says how many a picture has: the program sends the sign for a new one when it wants to, and a TV set
//! follows as well as it can. Here the pictures stand still, whatever is between the signs.

use alloc::vec::Vec;

use crate::state::{Keep, Keeper};
use crate::tia::{LINE, WIDTH};

/// A sign that comes sooner is none, as the beam can't be back that soon, and without one the beam returns by itself at the latest after so many.
const FEWEST: u16 = 180;
pub const MOST: u16 = 350;
/// Lines from the sign to the first one that is seen, as the signals over SCART have them (crates/proto/src/mode.rs).
const ABOVE: [u16; 2] = [18, 22];
/// Lines that are seen.
pub const HEIGHTS: [usize; 2] = [240, 288];
/// More lines than that are of a picture for a TV set of 50 Hz.
const SLOW: u32 = 287;
/// Pictures that the number of lines is the average of.
const MANY: usize = 16;

#[derive(Clone)]
pub struct Tv {
    /// For 50 Hz, with more lines.
    is_slow: bool,
    /// The one that is being drawn, and the last whole one: seven bits of colour for each dot.
    drawn: Vec<u8>,
    pub shown: Vec<u8>,
    /// Lines since the picture began.
    line: u16,
    /// Clocks for which the sign has been there, where in which line it began, and whether it was heard.
    sign: u16,
    began: (u16, u8),
    heard: bool,
    /// The last sign belonged to the next line: one in the middle of a line stays where the last one was, or the picture would jump.
    is_next: bool,
    /// Of the last picture, and of those before it.
    pub lines: u16,
    last: [u16; MANY],
    at: u8,
    odd: u8,
    /// What is said about all of them: lines, 16 times.
    told: u32,
    pub pictures: u32,
}

impl Keep for Tv {
    fn keep(&mut self, k: &mut Keeper) {
        // The one that is drawn is none of it: between two pictures there is nothing in it yet that is ever seen.
        let Self { is_slow: _, drawn: _, shown: _, line, sign, began, heard, is_next, lines, last, at, odd, told, pictures } = self;
        line.keep(k);
        sign.keep(k);
        began.0.keep(k);
        began.1.keep(k);
        heard.keep(k);
        is_next.keep(k);
        lines.keep(k);
        last.keep(k);
        at.keep(k);
        odd.keep(k);
        told.keep(k);
        pictures.keep(k);
    }
}

/// Whether that many lines are of a picture for 50 Hz.
pub fn is_slow(lines: u32) -> bool {
    lines > SLOW
}

impl Tv {
    /// `lines`: as many as the pictures are expected to have.
    pub fn new(is_slow: bool, lines: u16) -> Self {
        let empty = alloc::vec![0; WIDTH * HEIGHTS[is_slow as usize]];
        Self {
            is_slow, drawn: empty.clone(), shown: empty, line: 0, sign: 0, began: (0, 0), heard: false, is_next: false, lines, last: [lines; MANY], at: 0, odd: 0, told: lines as u32 * MANY as u32, pictures: 0,
        }
    }

    pub fn height(&self) -> usize {
        HEIGHTS[self.is_slow as usize]
    }

    /// Lines of a picture, 16 times: of one that is quite different from the others its own, else the average.
    pub fn told(&self) -> u32 {
        if self.odd > 0 { self.lines as u32 * MANY as u32 } else { self.told }
    }

    /// The last picture wasn't as those before it.
    pub fn is_odd(&self) -> bool {
        self.odd > 0
    }

    /// The processor's cycle, three clocks, is over, and the line is at this one. `is_line`: with these dots a line has ended.
    #[inline(always)]
    pub fn cycle(&mut self, sign: bool, clock: u8, is_line: bool, dots: &[u8; WIDTH]) {
        if is_line {
            self.end_of_line(dots);
        }
        if sign {
            self.hear(clock);
        } else {
            (self.sign, self.heard) = (0, false);
        }
    }

    fn end_of_line(&mut self, dots: &[u8; WIDTH]) {
        let row = (self.line as usize).wrapping_sub(ABOVE[self.is_slow as usize] as usize);
        if let Some(to) = self.drawn.as_chunks_mut::<WIDTH>().0.get_mut(row) {
            *to = *dots;
        }
        self.line += 1;
        if self.line >= MOST {
            self.next(self.line);
        }
    }

    #[cold]
    #[inline(never)]
    fn hear(&mut self, clock: u8) {
        if self.sign == 0 {
            self.began = (self.line, clock);
        }
        self.sign = self.sign.saturating_add(3);
        // It has to be there for a whole line.
        if self.sign < LINE as u16 || self.heard {
            return;
        }
        self.heard = true;
        let (line, clock) = self.began;
        if self.line <= FEWEST || line > self.line {
            return;
        }
        self.is_next = clock >= if self.is_next { LINE / 4 } else { LINE / 4 * 3 };
        self.next(line + self.is_next as u16);
    }

    /// The picture that is being drawn had so many lines; some of the next one may be over.
    fn next(&mut self, lines: u16) {
        let seen = (lines.saturating_sub(ABOVE[self.is_slow as usize]) as usize * WIDTH).min(self.drawn.len());
        self.drawn[seen..].fill(0);
        core::mem::swap(&mut self.drawn, &mut self.shown);
        self.line = self.line.saturating_sub(lines);
        (self.lines, self.pictures) = (lines, self.pictures.wrapping_add(1));
        // One of a kind, when a game goes from one part to another, changes nothing for those behind it.
        if (lines as u32 * MANY as u32).abs_diff(self.told) > 8 * MANY as u32 {
            self.odd += 1;
            if self.odd == 4 {
                (self.odd, self.last, self.told) = (0, [lines; MANY], lines as u32 * MANY as u32);
            }
            return;
        }
        self.odd = 0;
        self.last[self.at as usize % MANY] = lines;
        self.at = (self.at + 1) % MANY as u8;
        let sum: u32 = self.last.iter().map(|l| *l as u32).sum();
        // Whoever goes by it compares anew with each change.
        if sum.abs_diff(self.told) > 4 {
            self.told = sum;
        }
    }

    pub fn check(&self) -> bool {
        self.line < MOST + 2 && self.began.0 < MOST + 2 && self.odd < 4 && (1..=MOST).contains(&self.lines) && self.last.iter().all(|l| (1..=MOST).contains(l)) && (MANY as u32..=MOST as u32 * MANY as u32).contains(&self.told)
            && self.drawn.iter().chain(&self.shown).all(|c| *c < 128)
    }
}
