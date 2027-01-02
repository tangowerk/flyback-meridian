//! Two fonts of 8 lines. The wide one is the font of the start screen and the menu (public domain, github.com/dhepper/font8x8)
//! with letters of our own, `wide.txt`: those it lacks, and some that ran together. The narrow one, 5 dots and a gap, is drawn
//! for Flyback: `narrow.txt`.
//!
//! On a page every dot is a rectangle. With a TV set's interlaced picture it is at least two lines high, or it would flicker.

use alloc::{vec, vec::Vec};

static PLAIN: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");
static WIDE: &[Letter] = drawn!("wide.txt");
static NARROW: &[Letter] = drawn!("narrow.txt");

/// A letter and its lines, the left dot in the lowest bit.
pub(crate) type Letter = (char, [u8; DOTS]);

/// The letters of a file, read when this is built: as text they would take six times the room.
macro_rules! drawn {
    ($file:literal) => {{
        const TEXT: &[u8] = include_bytes!($file);
        static ALL: [$crate::font::Letter; $crate::font::count(TEXT)] = $crate::font::letters(TEXT);
        &ALL
    }};
}
pub(crate) use drawn;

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

fn read(drawn: &[Letter], letters: &mut [[u8; DOTS]; COUNT]) {
    for (name, lines) in drawn {
        letters[index(*name) as usize] = *lines;
    }
}

/// Where a line ends.
const fn end(text: &[u8], mut at: usize) -> usize {
    while at < text.len() && text[at] != b'\n' {
        at += 1;
    }
    at
}

/// The letter that begins there, and where the next one does. What isn't UTF-8 never gets here: these files are ours.
const fn letter(text: &[u8], at: usize) -> (char, usize) {
    let first = text[at] as u32;
    let (mut code, len) = match first {
        0..0x80 => (first, 1),
        0x80..0xE0 => (first & 0x1F, 2),
        0xE0..0xF0 => (first & 0x0F, 3),
        _ => (first & 7, 4),
    };
    let mut i = 1;
    while i < len {
        code = code << 6 | (text[at + i] & 0x3F) as u32;
        i += 1;
    }
    match char::from_u32(code) {
        Some(c) => (c, at + len),
        None => panic!("no letter"),
    }
}

/// How many letters are in a text of groups.
pub(crate) const fn count(text: &[u8]) -> usize {
    let (mut n, mut at) = (0, 0);
    while at < text.len() {
        let stop = end(text, at);
        while at < stop {
            (_, at) = letter(text, at);
            n += 1;
        }
        let mut line = 0;
        while line <= DOTS {
            at = end(text, at) + 1;
            line += 1;
        }
    }
    n
}

/// Groups of a line with the letters, then their dots side by side.
pub(crate) const fn letters<const N: usize>(text: &[u8]) -> [Letter; N] {
    let (mut all, mut n, mut at) = ([('\0', [0; DOTS]); N], 0, 0);
    while at < text.len() {
        let (first, stop) = (n, end(text, at));
        while at < stop {
            (all[n].0, at) = letter(text, at);
            n += 1;
        }
        let mut y = 0;
        while y < DOTS {
            at += 1;
            let (stop, mut i, mut x) = (end(text, at), first, 0);
            while at < stop {
                if text[at] == b' ' {
                    (i, x) = (i + 1, 0);
                } else {
                    if text[at] == b'#' && i < n && x < DOTS {
                        all[i].1[y] |= 1 << x;
                    }
                    x += 1;
                }
                at += 1;
            }
            y += 1;
        }
        at += 1;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    /// What is read when this is built is what stands in the files.
    #[test]
    fn letters_of_the_files() {
        for (text, drawn) in [(include_str!("narrow.txt"), NARROW), (include_str!("wide.txt"), WIDE), (include_str!("ansi.txt"), crate::cells::ANSI), (include_str!("petscii.txt"), crate::cells::PETSCII)] {
            let mut all = Vec::new();
            for group in text.lines().collect::<Vec<_>>().chunks(9) {
                let dots = |n: usize, y: usize| group[y + 1].split(' ').nth(n).unwrap().bytes().enumerate().fold(0, |bits, (x, dot)| bits | ((dot == b'#') as u8) << x);
                all.extend(group[0].chars().enumerate().map(|(n, c)| (c, core::array::from_fn(|y| dots(n, y)))));
            }
            assert_eq!(all, drawn);
        }
    }

    #[test]
    fn letters_are_whole() {
        for (text, width) in [(include_str!("narrow.txt"), 5), (include_str!("wide.txt"), 8)] {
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
