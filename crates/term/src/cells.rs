//! The letters of other computers, and how a row of cells is drawn.
//!
//! Everything has 8 x 8 dots, as those computers had. Letters stand in the middle of a cell that is higher; blocks and the graphics of the
//! C64 fill it, and lines are calculated for its size: so they touch each other without gaps, in every mode. In cells narrower than 8
//! pixels a pixel is the mean of its dots.

use crate::font::{self, DOTS};
use crate::frame::{fill, mix};
use alloc::vec::Vec;
use luneo_beam_home::{Cells, Letters};

/// From font8x8 (public domain, as the wide font), and what it lacks, drawn for luneo-beam.
static ANSI: &str = include_str!("ansi.txt");
/// Screen codes 0x40-0x7F, and what differs in the set with small letters, as letters from U+E000 on. Drawn for luneo-beam.
static PETSCII: &str = include_str!("petscii.txt");
const PRIVATE: u32 = 0xE000;

type Dots = [u8; DOTS];

/// Lines of box drawing, U+2500 on: how many go up, down, left and right.
#[rustfmt::skip]
static ARMS: [u16; 128] = [
    0x0011, 0x0011, 0x1100, 0x1100, 0x0011, 0x0011, 0x1100, 0x1100, 0x0011, 0x0011, 0x1100, 0x1100, 0x0101, 0, 0, 0x0101,
    0x0110, 0, 0, 0x0110, 0x1001, 0, 0, 0x1001, 0x1010, 0, 0, 0x1010, 0x1101, 0, 0, 0,
    0, 0, 0, 0x1101, 0x1110, 0, 0, 0, 0, 0, 0, 0x1110, 0x0111, 0, 0, 0,
    0, 0, 0, 0x0111, 0x1011, 0, 0, 0, 0, 0, 0, 0x1011, 0x1111, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x1111, 0x0011, 0x0011, 0x1100, 0x1100,
    0x0022, 0x2200, 0x0102, 0x0201, 0x0202, 0x0120, 0x0210, 0x0220, 0x1002, 0x2001, 0x2002, 0x1020, 0x2010, 0x2020, 0x1102, 0x2201,
    0x2202, 0x1120, 0x2210, 0x2220, 0x0122, 0x0211, 0x0222, 0x1022, 0x2011, 0x2022, 0x1122, 0x2211, 0x2222, 0x0101, 0x0110, 0x1010,
    0x1001, 0, 0, 0, 0x0010, 0x1000, 0x0001, 0x0100, 0, 0, 0, 0, 0, 0, 0, 0,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// In the middle of its cell.
    Letter(Dots),
    /// Fills its cell.
    Whole(Dots),
    Lines(u16),
}

const EMPTY: Glyph = Glyph::Letter([0; DOTS]);

/// A cell as it is drawn.
#[derive(Clone, Copy)]
pub struct Drawn {
    glyph: Glyph,
    ink: u32,
    paper: u32,
    underline: bool,
}

impl Drawn {
    pub fn key(&self, hash: u64) -> u64 {
        let (tag, dots) = match self.glyph {
            Glyph::Letter(d) => (0, u64::from_le_bytes(d)),
            Glyph::Whole(d) => (1, u64::from_le_bytes(d)),
            Glyph::Lines(arms) => (2, arms as u64),
        };
        mix(mix(hash, dots), (self.ink as u64) << 32 | (self.paper as u64) << 8 | tag << 1 | self.underline as u64)
    }
}

#[derive(Clone)]
pub struct Faces {
    plain: [Dots; font::COUNT],
    /// By letter.
    more: Vec<(char, Dots)>,
    /// Two sets of 128 screen codes; the reversed ones are made of them.
    petscii: Vec<Dots>,
    /// From the computer itself: 256 letters.
    topaz: Option<Vec<Dots>>,
}

impl Default for Faces {
    fn default() -> Self {
        let mut more: Vec<(char, Dots)> = Vec::new();
        let add = |more: &mut Vec<(char, Dots)>, text| {
            let first = more.len();
            font::each(text, |c, y, bits| match more[first..].iter_mut().find(|m| m.0 == c) {
                Some(m) => m.1[y] = bits,
                None => more.push((c, core::array::from_fn(|i| if i == y { bits } else { 0 }))),
            });
        };
        let mut own = Vec::new();
        add(&mut more, ANSI);
        add(&mut own, PETSCII);
        more.sort_unstable_by_key(|m| m.0);
        let plain = font::wide();
        let mut faces = Self { plain, more, petscii: Vec::new(), topaz: None };
        faces.petscii = (0..256u32)
            .map(|n| {
                let (small, code) = (n & 0x100 >> 1 != 0, n & 0x7F);
                let named = |n: u32| own.iter().find(|m| m.0 as u32 == PRIVATE + n).map(|m| m.1);
                if small && let Some(dots) = named(0x100 + code) {
                    return dots;
                }
                if code >= 0x40 && !(small && (0x41..=0x5A).contains(&code)) {
                    return named(code).unwrap_or_default();
                }
                let (c, _) = Letters::Petscii.unicode(char::from_u32(code + if small { 0x100 } else { 0 }).unwrap_or(' '));
                match faces.ansi(c) {
                    Glyph::Letter(dots) | Glyph::Whole(dots) => dots,
                    Glyph::Lines(_) => [0; DOTS],
                }
            })
            .collect();
        faces
    }
}

/// Dots of the C64's and the Amiga's memory: the left one is the highest bit.
fn turned(bytes: impl Iterator<Item = u8>) -> Dots {
    let mut dots = [0; DOTS];
    dots.iter_mut().zip(bytes).for_each(|(d, b)| *d = b.reverse_bits());
    dots
}

impl Faces {
    /// The letters of the computer itself, from its own ROM: the C64's character ROM, or a Kickstart. False: there are none in it.
    pub fn read_rom(&mut self, letters: Letters, rom: &[u8]) -> bool {
        match letters {
            Letters::Petscii if rom.len() == 4096 => {
                // Each set has its reversed letters behind it.
                self.petscii = (0..256).map(|n| turned(rom[(n / 128 * 256 + n % 128) * DOTS..].iter().copied())).collect();
                true
            }
            Letters::Topaz => {
                self.topaz = topaz(rom).or(self.topaz.take());
                self.topaz.is_some()
            }
            _ => false,
        }
    }

    fn ansi(&self, c: char) -> Glyph {
        let code = c as u32;
        match code {
            0x2500..=0x257F if ARMS[code as usize - 0x2500] != 0 => return Glyph::Lines(ARMS[code as usize - 0x2500]),
            0x2571..=0x2573 => return Glyph::Whole(core::array::from_fn(|y| {
                let (down, up) = (7u32 << y >> 1 & 0xFF, 0x1C0 >> y & 0xFF);
                [up, down, up | down][code as usize - 0x2571] as u8
            })),
            0x2580..=0x259F => return Glyph::Whole(block(code)),
            // Braille: columns of 4 dots, the lowest two came later.
            0x2800..=0x28FF => {
                let dot = |x: usize, y: usize| if y < 3 { x * 3 + y } else { 6 + x };
                return Glyph::Whole(core::array::from_fn(|y| if y % 2 == 1 { 0 } else { (0..2).map(|x| ((code >> dot(x, y / 2) & 1) as u8 * 3) << (1 + x * 4)).sum() }));
            }
            _ => {}
        }
        let place = font::index(c);
        if place != font::index('\u{FFFD}') {
            return Glyph::Letter(self.plain[place as usize]);
        }
        let found = self.more.binary_search_by_key(&c, |m| m.0).or_else(|_| self.more.binary_search_by_key(&'\u{FFFD}', |m| m.0));
        found.map_or(EMPTY, |i| Glyph::Letter(self.more[i].1))
    }

    fn glyph(&self, letters: Letters, letter: char) -> Glyph {
        match letters {
            Letters::Ansi => self.ansi(letter),
            Letters::Petscii => {
                let code = letter as usize;
                let dots = self.petscii[code >> 1 & 0x80 | code & 0x7F];
                Glyph::Whole(if code & 0x80 != 0 { dots.map(|d| !d) } else { dots })
            }
            Letters::Topaz => match &self.topaz {
                Some(all) if (letter as usize) < all.len() => Glyph::Letter(all[letter as usize]),
                _ => self.ansi(letter),
            },
        }
    }

    /// Row `row` as it looks while blinking things are `lit` or not. Returns whether something blinks in it.
    pub fn row(&self, cells: &Cells, row: usize, lit: bool, out: &mut Vec<Drawn>) -> bool {
        let mut blinks = false;
        for column in 0..cells.columns {
            let cell = cells.cell(row, column);
            let cursor = cells.open && cells.cursor == Some((row, column));
            blinks |= cell.blink || cursor;
            let (mut ink, mut paper) = (cells.colour(cell.ink), cells.colour(cell.paper));
            let hidden = cell.blink && !lit;
            if cursor && lit {
                if ink == paper {
                    ink = !paper & 0xFF_FFFF;
                }
                (ink, paper) = (paper, ink);
            }
            let glyph = if hidden { EMPTY } else { self.glyph(cells.letters, cell.letter) };
            out.push(Drawn { glyph, ink, paper, underline: cell.underline && !hidden });
        }
        blinks
    }
}

/// U+2580-259F
fn block(code: u32) -> Dots {
    let left = |n: u32| ((1u32 << n) - 1) as u8;
    let lower = |n: usize| core::array::from_fn(|y| if y >= DOTS - n { 0xFF } else { 0 });
    let quarters = |q: u32| core::array::from_fn(|y| if y < 4 { q as u8 & 1 | (q as u8 >> 1 & 1) << 4 } else { q as u8 >> 2 & 1 | (q as u8 >> 3) << 4 } * 0xF);
    match code {
        0x2580 => quarters(0b0011),
        0x2581..=0x2588 => lower((code - 0x2580) as usize),
        0x2589..=0x258F => [left(0x2590 - code); DOTS],
        0x2590 => [0xF0; DOTS],
        0x2591 => core::array::from_fn(|y| [0x11, 0x44][y % 2]),
        0x2592 => core::array::from_fn(|y| [0x55, 0xAA][y % 2]),
        0x2593 => core::array::from_fn(|y| [0xEE, 0xBB][y % 2]),
        0x2594 => core::array::from_fn(|y| if y == 0 { 0xFF } else { 0 }),
        0x2595 => [0x80; DOTS],
        // Bits: upper left, upper right, lower left, lower right.
        _ => quarters([0b0100, 0b1000, 0b0001, 0b1101, 0b1001, 0b0111, 0b1011, 0b0010, 0b0110, 0b1110][(code - 0x2596) as usize % 10]),
    }
}

/// The font of 8 x 8 dots in a Kickstart, by the structure `TextFont` that describes it (graphics/text.h).
fn topaz(rom: &[u8]) -> Option<Vec<Dots>> {
    let word = |at: usize| rom.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    let long = |at: usize| Some(word(at)? << 16 | word(at + 2)?);
    // It lies at the end of its 16 MB.
    let base = 0x100_0000usize.checked_sub(rom.len())?;
    let place = |at: usize| long(at)?.checked_sub(base).filter(|p| *p < rom.len());
    (0..rom.len()).step_by(2).find_map(|at| {
        // Lines; dots across; first and last letter.
        if (word(at)?, word(at + 4)?, word(at + 12)?) != (8, 8, 0x20FF) {
            return None;
        }
        let (data, modulo, places) = (place(at + 14)?, word(at + 18)?, place(at + 20)?);
        let letter = |n: usize| {
            let (first, width) = (word(places + n * 4)?, word(places + n * 4 + 2)?);
            let whole = width == 8 && first % 8 == 0 && data + 7 * modulo + first / 8 < rom.len();
            whole.then(|| turned((0..DOTS).map(|y| rom[data + y * modulo + first / 8])))
        };
        // Behind the last one is the one for all others.
        let other = letter(0xE0)?;
        Some((0..256usize).map(|c| c.checked_sub(32).and_then(letter).unwrap_or(other)).collect())
    })
}

/// Where the strokes of a line are across a cell: one, or two.
#[derive(Clone, Copy)]
struct Strokes {
    one: (usize, usize),
    first: (usize, usize),
    second: (usize, usize),
}

impl Strokes {
    fn new(size: usize, thick: usize) -> Self {
        let from = size.saturating_sub(thick) / 2;
        let gap = thick.div_ceil(2);
        let half = size / 2;
        let first = half.saturating_sub(gap + thick);
        Self { one: (from, from + thick), first: (first, first + thick), second: (half + gap, (half + gap + thick).min(size)) }
    }

    /// Where a line that comes from the far end begins, when these cross its way and it doesn't go through. `both`: on both sides.
    fn meets(&self, double: bool, both: bool, from_start: bool) -> usize {
        match (double, both, from_start) {
            (false, _, true) => self.one.1,
            (false, _, false) => self.one.0,
            (true, true, true) | (true, false, false) => if from_start { self.first.1 } else { self.first.0 },
            (true, true, false) | (true, false, true) => if from_start { self.second.1 } else { self.second.0 },
        }
    }
}

/// The pixels of line `y` of a box drawing, as a mask.
fn lines(arms: u16, width: usize, height: usize, y: usize) -> u64 {
    let [up, down, left, right] = [12, 8, 4, 0].map(|s| arms >> s & 0xF);
    let across = Strokes::new(width, (width / 4).max(1));
    let along = Strokes::new(height, (height / DOTS).max(1));
    let run = |from: usize, to: usize| if from < to { (1u64 << to) - (1 << from) } else { 0 };
    let within = |(from, to): (usize, usize)| (from..to).contains(&y);
    let (sides, ends) = (left.max(right), up.max(down));
    let mut mask = 0;
    // Upright.
    for (arm, other, above) in [(up, down, true), (down, up, false)] {
        if arm == 0 {
            continue;
        }
        let both = left != 0 && right != 0;
        let meets = |far: bool| if other != 0 { if above { height } else { 0 } } else { along.meets(sides == 2, both != far, above) };
        let reaches = |end: usize| if above { y < end } else { y >= end };
        if arm == 1 {
            if reaches(if sides == 0 { height / 2 } else { meets(false) }) {
                mask |= run(across.one.0, across.one.1);
            }
        } else {
            // The outer one goes to the far stroke, the inner one only to the near one, if a line leaves on its side.
            for (stroke, side) in [(across.first, left), (across.second, right)] {
                let near = side == 2;
                let end = if sides == 0 {
                    height / 2
                } else if sides == 1 {
                    if other != 0 { if above { along.one.1 } else { along.one.0 } } else { along.meets(false, both, above) }
                } else if near {
                    if above { along.first.1 } else { along.second.0 }
                } else if other != 0 {
                    if above { height } else { 0 }
                } else if above { along.second.1 } else { along.first.0 };
                if reaches(end) {
                    mask |= run(stroke.0, stroke.1);
                }
            }
        }
    }
    for (arm, other, before) in [(left, right, true), (right, left, false)] {
        if arm == 0 {
            continue;
        }
        let both = up != 0 && down != 0;
        let span = |end: usize| if before { run(0, end) } else { run(end, width) };
        if arm == 1 {
            if within(along.one) {
                mask |= span(if ends == 0 { width / 2 } else if other != 0 { if before { width } else { 0 } } else { across.meets(ends == 2, both, before) });
            }
        } else {
            for (stroke, side) in [(along.first, up), (along.second, down)] {
                if !within(stroke) {
                    continue;
                }
                let near = side == 2;
                mask |= span(if ends == 0 {
                    width / 2
                } else if ends == 1 {
                    if before { across.one.1 } else { across.one.0 }
                } else if near {
                    if before { across.first.1 } else { across.second.0 }
                } else if other != 0 {
                    if before { width } else { 0 }
                } else if before { across.second.1 } else { across.first.0 });
            }
        }
    }
    mask
}

fn blend(ink: u32, paper: u32, share: u32) -> u32 {
    let part = |mask: u32| ((ink & mask) as u64 * share as u64 + (paper & mask) as u64 * (8 - share) as u64) as u32;
    // Each colour has room for three bits more above it, but the highest one: 64 bits before the shift.
    let red = ((ink >> 16 & 0xFF) * share + (paper >> 16 & 0xFF) * (8 - share)) >> 3;
    red << 16 | part(0xFF00) >> 3 & 0xFF00 | part(0xFF) >> 3 & 0xFF
}

/// Line `y` of a row of cells, each `width` x `height` pixels.
pub fn draw(cells: &[Drawn], x: i32, width: usize, height: usize, y: usize, line: &mut [u32]) {
    let dot = height / DOTS;
    let whole = (y * DOTS / height.max(1)).min(DOTS - 1);
    let letter = if dot == 0 { Some(whole) } else { y.checked_sub((height - dot * DOTS) / 2).map(|y| y / dot).filter(|y| *y < DOTS) };
    for (i, cell) in cells.iter().enumerate() {
        let x = x + (i * width) as i32;
        if x + width as i32 <= 0 || x >= line.len() as i32 {
            continue;
        }
        fill(line, x, width as i32, cell.paper);
        if cell.underline && letter == Some(DOTS - 1) {
            fill(line, x, width as i32, cell.ink);
            continue;
        }
        let dots = match cell.glyph {
            Glyph::Lines(arms) => {
                let mut mask = lines(arms, width.min(63), height, y);
                let mut at = x;
                while mask != 0 {
                    let gap = mask.trailing_zeros();
                    mask >>= gap;
                    let run = mask.trailing_ones();
                    fill(line, at + gap as i32, run as i32, cell.ink);
                    at += (gap + run) as i32;
                    mask = mask.checked_shr(run).unwrap_or(0);
                }
                continue;
            }
            Glyph::Letter(dots) => letter.map_or(0, |y| dots[y]),
            Glyph::Whole(dots) => dots[whole],
        };
        if dots == 0 {
            continue;
        }
        if width >= DOTS {
            for d in (0..DOTS).filter(|d| dots >> d & 1 != 0) {
                let from = (d * width).div_ceil(DOTS);
                fill(line, x + from as i32, (((d + 1) * width).div_ceil(DOTS) - from) as i32, cell.ink);
            }
        } else {
            for p in 0..width {
                // In parts of a dot: `width` to a dot, and 8 to a pixel.
                let share: usize = (0..DOTS).filter(|d| dots >> d & 1 != 0).map(|d| ((d + 1) * width).min((p + 1) * DOTS).saturating_sub((d * width).max(p * DOTS))).sum();
                if share > 0 {
                    fill(line, x + p as i32, 1, blend(cell.ink, cell.paper, share as u32));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::String, vec};

    fn look(arms: u16) -> Vec<String> {
        (0..16).map(|y| (0..8).map(|x| if lines(arms, 8, 16, y) >> x & 1 != 0 { '#' } else { '.' }).collect()).collect()
    }

    #[test]
    fn all_of_the_pc_is_there() {
        let faces = Faces::default();
        let lost = faces.ansi('\u{1F600}');
        let more = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼⌂";
        assert_eq!(more.chars().count(), 128 - 48 - 1 + 32);
        for c in more.chars().chain('!'..='~').chain('\u{2550}'..='\u{256C}').chain("░▒▓│┤┐└┴┬├─┼┘┌█▄▌▐▀".chars()) {
            assert!(![lost, EMPTY].contains(&faces.ansi(c)), "{c}");
        }
        assert_eq!(faces.ansi('▀'), Glyph::Whole([255, 255, 255, 255, 0, 0, 0, 0]));
        assert_eq!(faces.ansi('▚'), Glyph::Whole([15, 15, 15, 15, 240, 240, 240, 240]));
        assert_eq!((faces.ansi('▌'), faces.ansi('▄')), (Glyph::Whole([15; 8]), Glyph::Whole([0, 0, 0, 0, 255, 255, 255, 255])));
        assert_eq!(faces.ansi('⣿'), Glyph::Whole([0x66, 0, 0x66, 0, 0x66, 0, 0x66, 0]));
    }

    /// Whatever stands side by side or one above the other: where one has a stroke at the edge, a fitting neighbour has it, too.
    #[test]
    fn lines_touch() {
        for (w, h) in [(4, 9), (5, 18), (8, 8), (8, 18), (12, 24), (16, 16), (24, 25)] {
            let edges = |arms: u16| {
                let all: Vec<u64> = (0..h).map(|y| lines(arms, w, h, y)).collect();
                let side = |x: usize| all.iter().map(|m| m >> x & 1 != 0).collect::<Vec<_>>();
                (all[0], all[h - 1], side(0), side(w - 1))
            };
            let (none, one, two) = (edges(0x0011).0, edges(0x1100).0, edges(0x2200).0);
            assert!(none == 0 && one != 0 && two != 0 && one != two, "{w} {h}");
            let flat = [edges(0x1100).2, edges(0x0011).2, edges(0x0022).2];
            for arms in ARMS.into_iter().filter(|a| *a != 0) {
                let (top, bottom, left, right) = edges(arms);
                let [u, d, l, r] = [12, 8, 4, 0].map(|s| (arms >> s & 0xF) as usize);
                assert_eq!((top, bottom), ([none, one, two][u], [none, one, two][d]), "{arms:04x} in {w} x {h}");
                // Double lines have no room to stay off the edge in the narrowest.
                if w >= DOTS {
                    assert_eq!((left == flat[l], right == flat[r]), (true, true), "{arms:04x} in {w} x {h}");
                }
            }
        }
        let cross = look(0x2222);
        assert_eq!((&cross[0][..], &cross[5][..], &cross[7][..], &cross[9][..]), (".##..##.", "###..###", "........", "###..###"));
        let corner = look(0x0202);
        assert_eq!((&corner[4][..], &corner[5][..], &corner[8][..], &corner[9][..], &corner[15][..]), ("........", ".#######", ".##.....", ".##..###", ".##..##."));
    }

    #[test]
    fn roms_are_read() {
        let mut faces = Faces::default();
        let set = |f: &Faces, c: u32| f.glyph(Letters::Petscii, char::from_u32(c).unwrap());
        let Glyph::Whole(a) = set(&faces, 1) else { panic!() };
        assert_eq!((set(&faces, 0x81), set(&faces, 0x141)), (Glyph::Whole(a.map(|d| !d)), Glyph::Whole(a)));
        assert!(!faces.read_rom(Letters::Petscii, &[0; 5]) && !faces.read_rom(Letters::Topaz, &[0; 4096]) && !faces.read_rom(Letters::Ansi, &[]));
        let mut rom = vec![0; 4096];
        (rom[8], rom[2048 + 8], rom[1024 + 8]) = (0x80, 0x40, 0x7F);
        assert!(faces.read_rom(Letters::Petscii, &rom));
        assert_eq!((set(&faces, 1), set(&faces, 0x101)), (Glyph::Whole([1, 0, 0, 0, 0, 0, 0, 0]), Glyph::Whole([2, 0, 0, 0, 0, 0, 0, 0])));
        // A made-up Kickstart.
        let mut rom = vec![0; 0x4000];
        let base = 0x100_0000 - rom.len();
        let mut put = |at: usize, bytes: &[u8]| rom[at..at + bytes.len()].copy_from_slice(bytes);
        put(0x100, &[0, 8, 0, 0, 0, 8, 0, 6, 0, 1, 0, 0, 0x20, 0xFF]);
        put(0x10E, &(base as u32 + 0x400).to_be_bytes());
        put(0x112, &225u16.to_be_bytes());
        put(0x114, &(base as u32 + 0x2000).to_be_bytes());
        for n in 0..225u16 {
            put(0x2000 + n as usize * 4, &[(n * 8).to_be_bytes(), 8u16.to_be_bytes()].concat());
            put(0x400 + n as usize, &[n as u8]);
        }
        assert!(faces.read_rom(Letters::Topaz, &rom));
        assert_eq!(faces.glyph(Letters::Topaz, 'A'), Glyph::Letter([33u8.reverse_bits(), 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(faces.glyph(Letters::Topaz, '\u{1}'), Glyph::Letter([224u8.reverse_bits(), 0, 0, 0, 0, 0, 0, 0]));
        assert_ne!(faces.glyph(Letters::Topaz, '█'), EMPTY);
    }

    #[test]
    fn narrow_cells_are_the_mean() {
        let cell = Drawn { glyph: Glyph::Whole([0b0000_0111; 8]), ink: 0xFFFFFF, paper: 0, underline: false };
        let mut line = [9; 6];
        draw(&[cell], 1, 4, 9, 3, &mut line);
        assert_eq!(line, [9, 0xFFFFFF, 0x7F7F7F, 0, 0, 9]);
        draw(&[Drawn { underline: true, ..cell }], -2, 8, 16, 15, &mut line);
        assert_eq!(line, [0xFFFFFF; 6]);
    }
}
