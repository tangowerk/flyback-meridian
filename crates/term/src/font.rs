//! Two fonts of 8 lines. The wide one is the font of the start screen and the menu (public domain, github.com/dhepper/font8x8)
//! with letters of our own, `wide.txt`: those it lacks, and some that ran together. The narrow one, 5 dots and a gap, is drawn
//! for Flyback: `narrow.txt`.
//!
//! On a page every dot is a rectangle. With a TV set's interlaced picture it is at least two lines high, or it would flicker.

use alloc::{vec, vec::Vec};

static PLAIN: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");
static WIDE: &str = include_str!("wide.txt");
static NARROW: &str = include_str!("narrow.txt");

pub const SPACE: u8 = 0;
/// For letters nobody drew.
const UNKNOWN: char = '\u{FFFD}';
/// What comes behind the 95 letters of ASCII.
const MORE: [char; 25] = [UNKNOWN, 'Ä', 'Ö', 'Ü', 'ä', 'ö', 'ü', 'ß', '€', '°', '§', '·', '…', '–', '→', '←', '↑', '↓', '✓', '├', '└', '│', '─', '▶', '‖'];
pub const COUNT: usize = 95 + MORE.len();
pub const DOTS: usize = 8;

/// Place of a letter in the fonts.
pub fn index(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8 - b' ',
        // No letter, but no fault either.
        '\t' | '\n' | '\r' | '\u{A0}' => SPACE,
        _ => 95 + MORE.iter().position(|&m| m == c).unwrap_or(0) as u8,
    }
}

/// Which letter stands there.
pub fn char_at(index: u8) -> char {
    match index {
        0..95 => (b' ' + index) as char,
        _ => MORE.get(index as usize - 95).copied().unwrap_or(UNKNOWN),
    }
}

/// The wide ones.
pub fn wide() -> [[u8; DOTS]; COUNT] {
    let mut letters = [[0u8; DOTS]; COUNT];
    for (to, from) in letters.iter_mut().zip(PLAIN.as_chunks::<DOTS>().0) {
        *to = *from;
    }
    read(WIDE, &mut letters);
    letters
}

/// Lines of a wide letter as the menu has it: that one keeps the font as it came.
pub fn in_the_menu(index: u8) -> Option<[u8; DOTS]> {
    PLAIN.as_chunks::<DOTS>().0.get(index as usize).copied()
}

/// The letters in the size of a screen.
pub struct Font {
    /// Per letter and line, the left pixel in the lowest bit.
    masks: Vec<u32>,
    height: usize,
}

impl Font {
    /// For cells of `width` pixels (at most 32) and dots of `dot` lines.
    pub fn new(width: usize, dot: usize) -> Self {
        let narrow = width < DOTS;
        let letters = if narrow {
            let mut letters = [[0u8; DOTS]; COUNT];
            read(NARROW, &mut letters);
            letters
        } else {
            wide()
        };
        // The narrow one isn't stretched. Two dots side by side are always equally wide: 2 and 1 pixels in cells of 12.
        let column = |x: usize| if narrow { x } else { x * DOTS / width };
        let height = DOTS * dot;
        let mut masks = vec![0; COUNT * height];
        for (letter, lines) in letters.iter().zip(masks.chunks_exact_mut(height)) {
            for (y, line) in lines.iter_mut().enumerate() {
                for x in (0..width).filter(|&x| letter[y / dot] >> column(x).min(7) & 1 != 0) {
                    *line |= 1 << x;
                }
            }
        }
        Self { masks, height }
    }

    pub fn mask(&self, letter: u8, y: usize) -> u32 {
        self.masks.get(letter as usize * self.height + y).copied().unwrap_or(0)
    }
}

/// Groups of a line with the letters, then their dots side by side.
fn read(text: &str, letters: &mut [[u8; DOTS]; COUNT]) {
    each(text, |name, y, bits| letters[index(name) as usize][y] = bits);
}

/// Letter, line and its dots, the left one in the lowest bit.
pub fn each(text: &str, mut found: impl FnMut(char, usize, u8)) {
    let mut names = "";
    for (n, line) in text.lines().enumerate() {
        let Some(y) = (n % (DOTS + 1)).checked_sub(1) else {
            names = line;
            continue;
        };
        for (name, dots) in names.chars().zip(line.split(' ')) {
            found(name, y, dots.bytes().take(DOTS).enumerate().fold(0, |bits, (x, dot)| bits | ((dot == b'#') as u8) << x));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    #[test]
    fn letters_are_whole() {
        for (text, width) in [(NARROW, 5), (WIDE, 8)] {
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len() % 9, 0);
            // Those of a frame touch each other, also in the narrow one.
            let width = |c| if width == 5 && ('─'..='├').contains(&c) { 6 } else { width };
            for group in lines.chunks(9) {
                for line in &group[1..] {
                    assert!(line.split(' ').zip(group[0].chars()).all(|(dots, c)| dots.len() == width(c) && dots.bytes().all(|b| b == b'#' || b == b'.')), "{line}");
                    assert_eq!(line.split(' ').count(), group[0].chars().count(), "{}", group[0]);
                }
            }
        }
        let all: String = (' '..='~').chain(MORE).collect();
        for (width, dot) in [(6, 1), (7, 2), (8, 1), (8, 2), (12, 3), (16, 3), (24, 4)] {
            let font = Font::new(width, dot);
            let look = |c| (0..font.height).map(|y| font.mask(index(c), y)).collect::<Vec<_>>();
            for c in all.chars() {
                assert!(c == ' ' || look(c).iter().any(|&m| m != 0), "{c} is empty");
                assert!(look(c).iter().all(|&m| (m as u64) < 1 << width));
                assert!(all.chars().all(|d| d == c || [c, d].contains(&'–') || look(d) != look(c)), "{c} looks like another one");
                // Nothing is a single line of an interlaced picture.
                assert!(look(c).chunks(dot).all(|lines| lines.iter().all(|l| *l == lines[0])));
            }
        }
        assert_eq!((index('é'), index('\n')), (95, 0));
    }
}
