//! What grey values look like: as they are, as the glowing lines of a vector screen, or put together from the letters of a home computer. A look can
//! hold for some rows only, so that it can come as the electron beam does, from above.

use alloc::{boxed::Box, vec::Vec};

use crate::math::mix;
use crate::press::{Hands, run};
use crate::sheet::WIDEST;

/// Between two colours, 0x00RRGGBB.
pub fn colour(a: u32, b: u32, share: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |sum, shift| {
        let one = |c: u32| (c >> shift & 255) as f32;
        sum | ((mix(one(a), one(b), share.clamp(0.0, 1.0)) + 0.5) as u32 % 256) << shift
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Two colours, for black and white.
    Plain(u32, u32),
    /// The edges glow in this colour, on black, and what is inside glimmers.
    Glow(u32),
    /// Blocks and letters of eight by eight dots, a dot two by two pixels: ground and ink. The letters run along by the number.
    Letters(u32, u32, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub above: Kind,
    pub below: Kind,
    /// The first row of the lower one.
    pub border: usize,
}

impl Look {
    pub fn all(kind: Kind) -> Self {
        Self { above: kind, below: kind, border: 0 }
    }

    pub const PLAIN: Look = Look { above: Kind::Plain(0, 0xFF_FFFF), below: Kind::Plain(0, 0xFF_FFFF), border: 0 };

    fn kinds(&self) -> [Kind; 2] {
        [self.above, self.below]
    }

    pub(crate) fn prepare(&self, page: &[u8], width: usize, room: &mut Room, hands: &dyn Hands) {
        for kind in self.kinds() {
            match kind {
                Kind::Plain(dark, light) => {
                    if room.table.as_ref().is_none_or(|t| t.0 != (dark, light)) {
                        room.table = Some(Box::new(((dark, light), core::array::from_fn(|i| colour(dark, light, i as f32 / 255.0)))));
                    }
                }
                Kind::Glow(_) => room.shine(page, width, hands),
                Kind::Letters(_, _, run) => room.spell(page, width, run, hands),
            }
            if self.above == self.below {
                break;
            }
        }
    }

    pub(crate) fn line(&self, line: &[u8], y: usize, room: &Room, out: &mut [u32]) {
        match if y < self.border { self.above } else { self.below } {
            Kind::Plain(..) => {
                let table = &room.table.as_ref().expect("prepared").1;
                out.iter_mut().zip(line).for_each(|(out, v)| *out = table[*v as usize]);
            }
            Kind::Glow(colour) => room.glow(line, y, colour, out),
            Kind::Letters(ground, ink, _) => {
                let row = &room.dots[y / 16 * room.columns..][..room.columns];
                for (out, dots) in out.chunks_mut(16).zip(row) {
                    let bits = (dots >> (y / 2 % 8 * 8)) as u8;
                    for (i, out) in out.iter_mut().enumerate() {
                        *out = if bits >> (i / 2) & 1 != 0 { ink } else { ground };
                    }
                }
            }
        }
    }
}

/// ASCII by Daniel Hepper (github.com/dhepper/font8x8, public domain), corrections are ours.
static LETTERS: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");
/// Blocks and lines as home computers had them, drawn for Flyback's shell.
static BLOCKS: &str = include_str!("../../term/src/petscii.txt");
/// What a figure is filled with.
const FILL: &[u8] = b"RUN LIST LOAD GOTO 10 READY POKE 53280,0 ";

/// Two colours, and what each grey value is between them.
type Table = ((u32, u32), [u32; 256]);

/// What the looks keep between their two steps.
#[derive(Default)]
pub(crate) struct Room {
    table: Option<Box<Table>>,
    /// A quarter as wide and as high: how much light is around there.
    light: Vec<u8>,
    columns: usize,
    /// For each letter on the screen its 64 dots, the first one in the lowest bit.
    dots: Vec<u64>,
    blocks: Vec<u64>,
}

/// Pixels in a square of the light, each way.
const COARSE: usize = 4;

impl Room {
    /// Where there are edges there is light, and it spreads.
    fn shine(&mut self, page: &[u8], width: usize, hands: &dyn Hands) {
        let (w, h) = (width / COARSE, page.len() / width / COARSE);
        self.light.resize(w * h, 0);
        let bands = 6;
        let rows = h.div_ceil(bands);
        let mut jobs: Vec<Box<dyn FnMut() + Send + '_>> = Vec::with_capacity(bands);
        for (light, page) in self.light.chunks_mut(rows * w).zip(page.chunks(rows * w * COARSE * COARSE)) {
            jobs.push(Box::new(move || {
                for (light, rows) in light.chunks_exact_mut(w).zip(page.chunks_exact(width * COARSE)) {
                    let [mut low, mut high] = [[255u8; WIDEST], [0u8; WIDEST]];
                    for row in rows.chunks_exact(width) {
                        for ((low, high), v) in low.iter_mut().zip(&mut high).zip(row) {
                            (*low, *high) = ((*low).min(*v), (*high).max(*v));
                        }
                    }
                    for ((light, low), high) in light.iter_mut().zip(low.as_chunks::<COARSE>().0).zip(high.as_chunks::<COARSE>().0) {
                        *light = high.iter().fold(0, |a, b| a.max(*b)) - low.iter().fold(255, |a, b| a.min(*b));
                    }
                }
            }));
        }
        run(jobs, hands);
        // Two boxes one after the other are nearly a bell.
        for _ in 0..2 {
            for line in self.light.chunks_exact_mut(w) {
                let own: [u8; WIDEST / COARSE] = core::array::from_fn(|i| line.get(i).copied().unwrap_or(0));
                for (i, v) in line.iter_mut().enumerate() {
                    let at = |i: usize| own[i.min(w - 1)] as u32;
                    *v = ((at(i.saturating_sub(2)) + at(i.saturating_sub(1)) + at(i) + at(i + 1) + at(i + 2)) / 5) as u8;
                }
            }
            let mut before = [[0u8; WIDEST / COARSE]; 2];
            for y in 0..h {
                for x in 0..w {
                    let at = |y: usize| self.light[y.min(h - 1) * w + x] as u32;
                    let own = self.light[y * w + x];
                    let sum = before[0][x] as u32 + before[1][x] as u32 + own as u32 + at(y + 1) + at(y + 2);
                    self.light[y * w + x] = (sum / 5) as u8;
                    (before[0][x], before[1][x]) = (before[1][x], own);
                }
            }
        }
    }

    fn glow(&self, line: &[u8], y: usize, colour: u32, out: &mut [u32]) {
        let (w, h) = (line.len() / COARSE, self.light.len() / (line.len() / COARSE));
        // Between two rows of the light, and then between two of a row.
        let at = (y * 2 + 1) as i32 - COARSE as i32;
        let (row, part) = ((at.max(0) as usize / (2 * COARSE)).min(h - 1), at.max(0) as u32 % (2 * COARSE as u32));
        let (a, b) = (&self.light[row * w..][..w], &self.light[(row + 1).min(h - 1) * w..][..w]);
        let mut light = [0u32; WIDEST / COARSE + 1];
        light.iter_mut().zip(a.iter().zip(b)).for_each(|(l, (a, b))| *l = *a as u32 * (8 - part) + *b as u32 * part);
        light[w] = light[w - 1];
        let part = |c: u32, n: u32| (((c & 0xFF_00FF) * n) >> 8 & 0xFF_00FF) | (((c & 0xFF00) * n) >> 8 & 0xFF00);
        for (i, out) in out.iter_mut().enumerate() {
            let (cell, x) = (i / COARSE, (i % COARSE) as u32);
            let around = (light[cell] * (4 - x) + light[cell + 1] * x) / 32;
            // An edge is where neither black nor white is: the brightest where the grey is in the middle.
            let v = line[i] as i32;
            let next = line[(i + 1).min(line.len() - 1)] as i32;
            let last = line[i.saturating_sub(1)] as i32;
            let edge = ((255 - (2 * v - 255).abs()) + (next - last).abs()).min(255) as u32;
            let base = part(colour, (around * 3 / 2 + edge + line[i] as u32 / 14).min(256));
            let hot = edge * edge / 255 * 150 / 256;
            let sum = |shift: u32| ((base >> shift & 255) + hot).min(255) << shift;
            *out = sum(16) | sum(8) | sum(0);
        }
    }

    fn spell(&mut self, page: &[u8], width: usize, along: usize, hands: &dyn Hands) {
        const CELL: usize = 16;
        if self.blocks.is_empty() {
            self.blocks = blocks();
        }
        let blocks = &self.blocks;
        self.columns = width.div_ceil(CELL);
        let (columns, rows) = (self.columns, page.len() / width / CELL);
        self.dots.resize(columns * rows, 0);
        let mut jobs: Vec<Box<dyn FnMut() + Send + '_>> = Vec::with_capacity(rows / 3 + 1);
        for (band, dots) in self.dots.chunks_mut(columns * 3).enumerate() {
            jobs.push(Box::new(move || {
                for (i, dots) in dots.iter_mut().enumerate() {
                    let (row, column) = (band * 3 + i / columns, i % columns);
                    let mut wanted = 0u64;
                    for y in 0..8 {
                        let at = |dy: usize| &page[(row * CELL + y * 2 + dy) * width..][..width][column * CELL..];
                        let (a, b) = (at(0), at(1));
                        for x in 0..(a.len() / 2).min(8) {
                            let sum = a[x * 2] as u32 + a[x * 2 + 1] as u32 + b[x * 2] as u32 + b[x * 2 + 1] as u32;
                            wanted |= ((sum > 510) as u64) << (y * 8 + x);
                        }
                    }
                    *dots = match wanted.count_ones() {
                        0..3 => 0,
                        62.. => {
                            let c = FILL[(row * columns + column + along) % FILL.len()] as usize - 32;
                            !u64::from_le_bytes(*LETTERS[c * 8..].first_chunk().expect("95 letters"))
                        }
                        _ => *blocks.iter().min_by_key(|b| (*b ^ wanted).count_ones()).expect("there are some"),
                    };
                }
            }));
        }
        run(jobs, hands);
    }
}

/// All that may stand at an edge: the blocks, turned inside out, too.
fn blocks() -> Vec<u64> {
    let mut all = alloc::vec![0, !0];
    let lines: Vec<&str> = BLOCKS.lines().filter(|l| l.starts_with(['.', '#'])).collect();
    for row in lines.as_chunks::<8>().0 {
        for n in 0..row[0].split_whitespace().count() {
            let mut dots = 0u64;
            for (y, line) in row.iter().enumerate() {
                let line = line.split_whitespace().nth(n).unwrap_or_default();
                dots |= line.bytes().take(8).enumerate().fold(0, |sum, (x, c)| sum | ((c == b'#') as u64) << (y * 8 + x));
            }
            all.extend([dots, !dots].into_iter().filter(|d| (4..61).contains(&d.count_ones())));
        }
    }
    // What a rounded edge needs and nobody has drawn: half cells that lean one way or the other.
    for lean in -6i32..=6 {
        for from in -4i32..=12 {
            let side = |f: &dyn Fn(i32, i32) -> bool| (0..64).fold(0u64, |sum, i| sum | (f(i % 8, i / 8) as u64) << i);
            let upright = side(&|x, y| x * 4 >= from * 4 + lean * (y - 4));
            let flat = side(&|x, y| y * 4 >= from * 4 + lean * (x - 4));
            all.extend([upright, !upright, flat, !flat].into_iter().filter(|d| (4..61).contains(&d.count_ones())));
        }
    }
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::disc;
    use crate::math::p2;
    use crate::press::{One, Press};
    use crate::sheet::{Ink, Sheet};
    use std::vec;

    #[test]
    fn colours_mix() {
        assert_eq!((colour(0, 0xFF_FFFF, 0.0), colour(0, 0xFF_FFFF, 1.0), colour(0xFF_0000, 0x0000FF, 0.5)), (0, 0xFF_FFFF, 0x80_0080));
    }

    #[test]
    fn all_looks_of_a_disc() {
        let mut sheet = Sheet::default();
        sheet.polygon(disc(p2(360.0, 288.0), 150.0));
        sheet.ink(Ink::WHITE);
        let mut press = Press::new(720, 576);
        press.print(&sheet, &One);
        let mut out = vec![0; 720 * 576];
        let mut show = |look: Look| {
            press.show(&look, &mut out, &One);
            let at = |x: usize, y: usize| out[y * 720 + x];
            [at(20, 20), at(360, 288), at(510, 288), at(360, 138)]
        };
        assert_eq!(show(Look::PLAIN)[..2], [0, 0xFF_FFFF]);
        let [far, inside, right, top] = show(Look::all(Kind::Glow(0x40_FF60)));
        assert!(far == 0 && inside & 0xFF00 < 0x3000 && right & 0xFF00 > 0xC000 && top & 0xFF00 > 0x8000, "{far:x} {inside:x} {right:x} {top:x}");
        let [far, ..] = show(Look::all(Kind::Letters(0x101060, 0x8080FF, 3)));
        assert_eq!(far, 0x101060);
        let lit = out.iter().filter(|c| **c == 0x8080FF).count();
        let area = 70686;
        assert!((area * 6 / 10..area).contains(&lit), "{lit}: letters, turned inside out");
        press.show(&Look { above: Kind::Letters(1, 2, 0), below: Kind::Plain(3, 4), border: 100 }, &mut out, &One);
        assert!(out[..72_000].iter().all(|c| [1, 2].contains(c)) && out[72_000..].iter().all(|c| [3, 4].contains(c)));
    }
}
