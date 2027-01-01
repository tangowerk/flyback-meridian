//! Sprites, in the three steps of the chip: two lines before it looks which ones are in a line, by a copy of half of their table that it has in itself; in the line before it fetches
//! where they are and what they show; and in the gap between both it draws them into a line of their own, as many dots as there is time for.

use flyback_ym2610::kept;

use super::{Lace, Vdp, draw};
use crate::times::Kind;

/// One that is in the next line.
#[derive(Clone, Copy, Default)]
struct Ready {
    x: u16,
    /// Of its first tile, with colours and which way round.
    what: u16,
    wide: u8,
    tall: u8,
    row: u8,
}

kept!(Ready { x what wide tall row });

#[derive(Clone)]
pub(crate) struct Sprites {
    /// The first four bytes of each one's entry. Only changed by writing there: a table that is somewhere else all of a sudden doesn't get here.
    table: [[u8; 4]; 80],
    found: [u8; 20],
    founds: u8,
    ready: [Ready; 20],
    readies: u8,
    /// The last one of the line before had another place than 0, and there was no time left.
    before: bool,
    /// Since which slot nothing was fetched, 255: it is; and how many tiles couldn't be fetched in this tail.
    off: u8,
    lost: u8,
    /// By the place in the chip's own count, where the picture begins at 128. Those behind 512 are only there so that nobody has to ask.
    pub(crate) line: [u8; 528],
}

kept!(Sprites { table found founds ready readies before off lost line });

impl Default for Sprites {
    fn default() -> Self {
        Self { table: [[0; 4]; 80], found: [0; 20], founds: 0, ready: [Ready::default(); 20], readies: 0, before: false, off: 255, lost: 0, line: [0; 528] }
    }
}

impl Sprites {
    /// Somebody has switched the picture on or off in this slot.
    pub(crate) fn switched(&mut self, on: bool, slot: u16, kind: &Kind) {
        if !on {
            self.off = slot.min(254) as u8;
        } else if self.off != 255 {
            self.lost += slot.saturating_sub(kind.tail.max(self.off as u16)) as u8;
            self.off = 255;
        }
    }
}

impl Vdp {
    /// 80 in wide pictures, 20 of them in a line; else 64 and 16.
    fn most(&self) -> (usize, usize) {
        if self.wide { (80, 20) } else { (64, 16) }
    }

    fn table(&self) -> usize {
        // Wide ones have a larger table, whose place has a bit less.
        (self.regs[5] as usize & if self.wide { 0x7E } else { 0x7F }) << 9
    }

    /// A byte was written: also into the copy, if it belongs there.
    #[inline]
    pub(crate) fn cache(&mut self, at: usize, v: u8) {
        let at = at.wrapping_sub(self.table() & 0xFFFF);
        if at < 640 && at & 4 == 0 {
            self.sprites.table[at >> 3][at & 3] = v;
        }
    }

    /// How far below its upper edge a row is, and how tall the sprite is.
    fn within(&self, entry: [u8; 4], row: i32) -> (u16, u16) {
        let y = u16::from_be_bytes([entry[0], entry[1]]);
        let tall = (entry[2] as u16 & 3) + 1;
        if self.lace() == Lace::Double {
            ((row * 2 + self.second as i32 + 256 - (y & 0x3FF) as i32) as u16 & 0x3FF, tall * 16)
        } else {
            ((row + 128 - (y & 0x1FF) as i32) as u16 & 0x1FF, tall * 8)
        }
    }

    /// The third step for the next line, and the first one for the line after that.
    pub(crate) fn draw_sprites(&mut self) {
        let off = core::mem::replace(&mut self.sprites.lost, 0);
        let is_on = self.is_on();
        let next = self.row(self.line + 1);
        if next.is_some() && is_on {
            self.draw_ready(off);
        }
        self.sprites.readies = 0;
        self.sprites.founds = 0;
        if let Some(row) = self.row(self.line + 2).filter(|r| *r >= 0 && is_on) {
            self.find(row);
        }
    }

    fn find(&mut self, row: i32) {
        let (most, in_line) = self.most();
        let (mut i, mut count) = (0, 0);
        for _ in 0..most {
            let entry = self.sprites.table[i];
            let (below, tall) = self.within(entry, row);
            if below < tall {
                if count == in_line {
                    self.too_many = true;
                    break;
                }
                self.sprites.found[count] = i as u8;
                count += 1;
            }
            i = entry[3] as usize & 0x7F;
            if i == 0 || i >= most {
                break;
            }
        }
        self.sprites.founds = count as u8;
    }

    /// The second step: what was found at the end of the last line is for the next one.
    pub(crate) fn fetch_sprites(&mut self) {
        self.sprites.readies = 0;
        let Some(row) = self.row(self.line + 1).filter(|r| *r >= 0 && self.is_on()) else { return };
        let (table, double) = (self.table(), self.lace() == Lace::Double);
        for n in 0..self.sprites.founds as usize % 21 {
            let i = self.sprites.found[n] as usize % 80;
            let entry = self.sprites.table[i];
            let at = table + 8 * i;
            let (what, x) = (self.word(at + 4), self.word(at + 6) & 0x1FF);
            let (below, tall) = self.within(entry, row);
            let mut below = below & if double { 63 } else { 31 };
            if what & 0x1000 != 0 {
                below = (tall - 1).wrapping_sub(below) & 63;
            }
            self.sprites.ready[n] = Ready { x, what, wide: (entry[2] >> 2 & 3) + 1, tall: (entry[2] & 3) + 1, row: below as u8 };
        }
        self.sprites.readies = self.sprites.founds % 21;
    }

    fn draw_ready(&mut self, lost: u8) {
        let mut left = (if self.wide { 40u8 } else { 32 }).saturating_sub(lost);
        let (double, mut before, mut hidden) = (self.lace() == Lace::Double, self.sprites.before, false);
        self.sprites.before = false;
        for n in 0..self.sprites.readies as usize % 21 {
            let Ready { x, what, wide, tall, row } = self.sprites.ready[n];
            // One at 0 behind another one hides all that come after it.
            if x == 0 { hidden |= before } else { before = true }
            let (shift, size) = if double { (4, 64) } else { (3, 32) };
            let first = what as usize & 0x7FF;
            for column in 0..wide as u16 {
                if left == 0 {
                    (self.too_many, self.sprites.before) = (true, x != 0);
                    return;
                }
                left -= 1;
                let place = (x + 8 * column) & 0x1FF;
                // To the left of the picture or to the right: it has taken its time.
                if hidden || !(121..128 + 320).contains(&place) {
                    continue;
                }
                let tile = if what & 0x800 != 0 { wide as u16 - 1 - column } else { column } as usize * tall as usize + (row as usize >> shift);
                let at = if double { (first & 0x3FF) + tile } else { first + tile } * size + (row as usize & ((1 << shift) - 1)) * 4;
                let dots = self.dots(at);
                if dots == 0 {
                    continue;
                }
                let new = draw::spread(dots, what);
                let Some(line) = self.sprites.line.get_mut(place as usize..).and_then(|l| l.first_chunk_mut::<8>()) else { continue };
                let old = u64::from_le_bytes(*line);
                let (there, comes) = (draw::opaque(old), draw::opaque(new));
                self.hit |= there & comes != 0;
                *line = (old & there | new & !there).to_le_bytes();
            }
        }
        // The next line begins as if the last ones had been at 0, if there was time for more.
        self.sprites.before = left == 0 && before && !hidden;
    }
}
