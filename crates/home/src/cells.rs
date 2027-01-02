//! A screen of letters with colours of their own: another computer's, over ssh, telnet or a BBS.

use crate::Line;
use alloc::{string::String, sync::Arc, vec::Vec};

/// Which computer the letters are of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Letters {
    /// The PC: Unicode, all of code page 437 and the lines and blocks of today's programs.
    #[default]
    Ansi,
    /// The C64: screen codes, from 128 on reversed, and 256 more for the set with small letters.
    Petscii,
    /// The Amiga: Latin-1.
    Topaz,
}

const PETSCII: &str = "─♠│─────│╮╰╯└╲╱┌┐●▁♥▏╭╳○♣▕♦┼▒│π◥ ▌▄▔▁▏▒▕▒◤▕├▗└┐▂┌┴┬┤▎▍▕▔▀▃┘▖▝┘▘▚";

impl Letters {
    /// A letter for terminals that only have Unicode, and whether it is reversed.
    pub fn unicode(self, letter: char) -> (char, bool) {
        if self != Letters::Petscii {
            return (letter, false);
        }
        let code = letter as u32;
        let (small, reversed, code) = (code & 0x100 != 0, code & 0x80 != 0, (code & 0x7F) as u8);
        let c = match code {
            0 => '@',
            1..=26 => (code + if small { b'a' } else { b'A' } - 1) as char,
            27 => '[',
            28 => '£',
            29 => ']',
            30 => '↑',
            31 => '←',
            32..=63 => code as char,
            0x41..=0x5A if small => code as char,
            0x5E | 0x5F | 0x69 if small => '▒',
            0x7A if small => '✓',
            _ => PETSCII.chars().nth(code as usize - 64).unwrap_or('?'),
        };
        (c, reversed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub letter: char,
    /// Places in `Cells::colours`; one behind the end is the last one.
    pub ink: u8,
    pub paper: u8,
    pub underline: bool,
    pub blink: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    pub columns: usize,
    pub rows: usize,
    /// Row by row. Missing ones are empty, in colour 0.
    pub cells: Vec<Cell>,
    /// 0x00RRGGBB
    pub colours: Vec<u32>,
    /// Around them.
    pub border: u32,
    pub letters: Letters,
    /// Row and column. It blinks.
    pub cursor: Option<(usize, usize)>,
    /// Below them while it is open: where one is, the keys.
    pub status: Vec<Line>,
    /// The keys go there. With the focus it has the whole screen then.
    pub open: bool,
    /// It doesn't want all of the screen: the menu bar stays above it, and the status line below.
    pub framed: bool,
    /// The same in dots, if the letters stand for a picture.
    pub photo: Option<Arc<Photo>>,
}

/// A picture for a terminal elsewhere that can show more of it than letters. It is as high as the cells it belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Photo {
    /// Where it begins in a row of the cells, and how many letters wide it is.
    pub left: usize,
    pub columns: usize,
    /// In dots: red, green and blue of each, row by row.
    pub width: usize,
    pub height: usize,
    pub dots: Vec<u8>,
    /// The colours of the upper and the lower half of each letter's place, row by row.
    pub halves: Vec<[u32; 2]>,
}

impl Photo {
    /// More dots than that are none: it goes over the network to whoever looks.
    pub const MOST: usize = 110_000;

    /// Whether everything is there that a picture on so many cells has.
    pub fn fits(&self, columns: usize, rows: usize) -> bool {
        let sides = [self.left, self.columns, self.width, self.height, rows];
        sides.iter().all(|s| *s <= Self::MOST)
            && self.columns > 0 && self.left + self.columns <= columns && self.halves.len() == self.columns * rows
            && (1..=Self::MOST).contains(&(self.width * self.height)) && self.dots.len() == self.width * self.height * 3
    }
}

impl Cells {
    pub fn colour(&self, n: u8) -> u32 {
        self.colours.get(n as usize).or(self.colours.last()).copied().unwrap_or(0) & 0xFF_FFFF
    }

    pub fn cell(&self, row: usize, column: usize) -> Cell {
        let at = row.checked_mul(self.columns).and_then(|n| n.checked_add(column)).filter(|_| column < self.columns);
        at.and_then(|n| self.cells.get(n)).copied().unwrap_or(Cell { letter: ' ', ink: 0, paper: 0, underline: false, blink: false })
    }

    /// The letters of a row, without spaces at its end.
    pub fn text(&self, row: usize) -> String {
        let all: String = (0..self.columns.min(1000)).map(|c| self.letters.unicode(self.cell(row, c).letter).0).collect();
        all.trim_end().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_codes_have_letters() {
        assert_eq!(PETSCII.chars().count(), 64);
        let of = |code: u32| Letters::Petscii.unicode(char::from_u32(code).unwrap());
        assert_eq!((of(1), of(0x101), of(0x141), of(0x81), of(0x30), of(0x53), of(0x7F)), (('A', false), ('a', false), ('A', false), ('A', true), ('0', false), ('♥', false), ('▚', false)));
        assert_eq!((of(0x17A), of(0xD7FF)), (('✓', false), ('▚', true)));
        let cells = Cells { columns: 2, rows: 1, cells: [Cell { letter: '\u{8}', ink: 1, paper: 0, underline: false, blink: false }].into(), colours: [1, 2].into(), letters: Letters::Petscii, ..Cells::default() };
        assert_eq!((cells.text(0), cells.text(7), cells.colour(1), cells.colour(200)), ("H".into(), String::new(), 2, 2));
    }
}
