//! What lies where on the screen, and how a line of it is drawn.

use crate::{GROUND, cells::{self, Drawn}, font::Font, pointer::Art};
use alloc::{sync::Arc, vec::Vec};
use core::ops::Range;
use luneo_beam_home::{Picture, Place, Point, Touch};

#[derive(Clone, Copy)]
pub enum Kind {
    Fill,
    /// Place in the frame's letters.
    Letters { start: usize, len: usize },
    /// A dot of it is so many pixels wide, and as high as one of a letter.
    Art { art: &'static Art, across: usize },
    /// One of the frame's pictures.
    Picture(usize),
    /// A row of a screen of cells, from the frame's `cells`.
    Cells { start: usize, len: usize },
}

#[derive(Clone, Copy)]
pub struct Element {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub colour: u32,
    pub kind: Kind,
}

/// The bar of a slider.
#[derive(Clone, Copy)]
pub struct Bar {
    pub x: i32,
    pub width: i32,
    pub min: i32,
    pub max: i32,
}

impl Bar {
    pub fn value(&self, x: i32) -> i32 {
        let (min, width) = (self.min as i64, self.width.max(1) as i64);
        let along = (x as i64 - self.x as i64).clamp(0, width);
        (min + (along * (self.max as i64 - min).max(0) + width / 2) / width) as i32
    }

    /// Where the value is on it.
    pub fn along(&self, value: i32) -> i32 {
        let (min, range) = (self.min as i64, self.max as i64 - self.min as i64);
        if range <= 0 { 0 } else { ((value as i64 - min).clamp(0, range) * self.width as i64 / range) as i32 }
    }
}

/// Where the letters of a text are, and how far they are apart.
#[derive(Clone, Copy)]
pub struct Grid {
    pub x: i32,
    pub y: i32,
    pub cell: i32,
    pub pitch: i32,
    /// The first one in sight.
    pub first: usize,
    pub rows: usize,
}

impl Grid {
    fn at(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let row = usize::try_from((y - self.y).div_euclid(self.pitch.max(1))).ok()?;
        (row < self.rows).then(|| (self.first + row, ((x - self.x) / self.cell.max(1)).max(0) as usize))
    }
}

/// Letters beside each other that can be marked.
pub struct Run {
    pub x: i32,
    pub y: i32,
    pub height: i32,
    pub cell: i32,
    pub len: usize,
    /// Which one the first is.
    pub from: Point,
}

/// The line that is typed.
pub struct Typed {
    pub grid: Grid,
    /// Letters of the prompt.
    pub before: usize,
    pub columns: usize,
    /// Which letters are in which row.
    pub rows: Vec<Range<usize>>,
}

pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub place: Place,
    pub bar: Option<Bar>,
    pub grid: Option<Grid>,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub place: Place,
    /// Of a slider: what it would be set to by a click here.
    pub value: Option<i32>,
    /// Of a text that is written: the row and column here.
    pub letter: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct Frame {
    pub elements: Vec<Element>,
    pub letters: Vec<u8>,
    pub cells: Vec<Drawn>,
    /// The display is interlaced: a line of its own flickers.
    pub soft: bool,
    /// Some of them blink.
    pub blinks: bool,
    /// With a number that no other content has.
    pub pictures: Vec<(Option<Arc<Picture>>, u64)>,
    pub spots: Vec<Spot>,
    /// Signs of work: they move.
    pub busy: Vec<(i32, i32)>,
    pub cursor: Option<(i32, i32, u8)>,
    pub line: Option<Typed>,
    pub runs: Vec<Run>,
    /// The one in a text that is written.
    pub writing: Option<(i32, i32, u8)>,
}

pub fn mix(hash: u64, value: u64) -> u64 {
    (hash.rotate_left(5) ^ value).wrapping_mul(0x517C_C1B7_2722_0A95)
}

impl Frame {
    pub fn clear(&mut self) {
        self.elements.clear();
        self.letters.clear();
        self.cells.clear();
        self.blinks = false;
        self.pictures.clear();
        self.spots.clear();
        self.busy.clear();
        self.runs.clear();
        (self.cursor, self.writing, self.line) = (None, None, None);
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        let inside = |s: &&Spot| (s.x..s.x + s.width).contains(&x) && (s.y..s.y + s.height).contains(&y);
        self.spots.iter().rev().find(inside).map(|s| Hit { place: s.place, value: s.bar.map(|b| b.value(x)), letter: s.grid.and_then(|g| g.at(x, y)) })
    }

    /// The letter of the line that is typed at this place; behind its end, too.
    pub fn letter(&self, x: i32, y: i32) -> Option<usize> {
        let line = self.line.as_ref()?;
        let (row, column) = line.grid.at(x, y)?;
        let row = line.rows.get(row)?;
        Some((row.start + column.min(row.len()).min(line.columns.saturating_sub(1))).saturating_sub(line.before))
    }

    /// The text that is nearest to this place, first from top to bottom.
    pub fn touch(&self, x: i32, y: i32) -> Option<Touch> {
        let away = |at: i32, from: i32, long: i32| (from - at).max(at - (from + long - 1)).max(0);
        let run = self.runs.iter().min_by_key(|r| ((2 * y + 1 - 2 * r.y - r.height).abs(), r.y, away(x, r.x, r.cell * r.len as i32)))?;
        let (along, cell) = ((x - run.x).max(0), run.cell.max(1));
        let edge = (((along + cell / 2) / cell) as usize).min(run.len);
        let letter = ((along / cell) as usize).min(run.len.saturating_sub(1));
        Some(Touch { edge: Point { at: run.from.at + edge, ..run.from }, letter: run.from.at + letter })
    }

    /// The same for elements that look the same, wherever they are from top to bottom.
    pub fn key(&self, e: &Element) -> u64 {
        let place = mix(mix(e.x as u64, e.width as u64), e.colour as u64);
        match e.kind {
            Kind::Fill => place,
            Kind::Letters { start, len } => self.letters[start..start + len].iter().fold(mix(place, 1), |h, &l| mix(h, l as u64)),
            Kind::Art { art, across } => mix(mix(place, 2 + across as u64), art.rows.as_ptr() as u64),
            Kind::Cells { start, len } => self.cells[start..start + len].iter().fold(mix(mix(place, 4), e.height as u64), |h, c| c.key(h)),
            Kind::Picture(n) => mix(mix(mix(place, 3), e.height as u64), self.pictures[n].1),
        }
    }

    /// Draws the part of an element that is on line `y`.
    pub fn draw(&self, e: &Element, y: i32, font: &Font, dot: usize, line: &mut [u32]) {
        let row = (y - e.y) as usize;
        match e.kind {
            Kind::Fill => fill(line, e.x, e.width, e.colour),
            Kind::Letters { start, len } => {
                let cell = e.width / (len as i32).max(1);
                for (i, &letter) in self.letters[start..start + len].iter().enumerate() {
                    let mut mask = font.mask(letter, row);
                    let mut x = e.x + i as i32 * cell;
                    while mask != 0 {
                        let gap = mask.trailing_zeros();
                        mask >>= gap;
                        let run = mask.trailing_ones();
                        fill(line, x + gap as i32, run as i32, e.colour);
                        x += (gap + run) as i32;
                        mask = mask.checked_shr(run).unwrap_or(0);
                    }
                }
            }
            Kind::Art { art, across } => {
                let bits = art.rows.get(row / dot).copied().unwrap_or(0);
                for x in (0..art.width).filter(|x| bits >> (art.width - 1 - x) & 1 != 0) {
                    fill(line, e.x + (x * across) as i32, across as i32, e.colour);
                }
            }
            Kind::Cells { start, len } => cells::draw(&self.cells[start..start + len], e.x, e.width as usize / len.max(1), e.height as usize, row, line),
            Kind::Picture(n) => match &self.pictures[n].0 {
                Some(picture) => scale(picture, (e.width as usize, e.height as usize), row, self.soft, e.x, line),
                None => fill(line, e.x, e.width, e.colour),
            },
        }
    }

    /// Element by element, on the ground.
    pub fn draw_line(&self, y: i32, font: &Font, dot: usize, line: &mut [u32]) {
        line.fill(GROUND);
        for e in self.elements.iter().filter(|e| (e.y..e.y + e.height).contains(&y)) {
            self.draw(e, y, font, dot, line);
        }
    }
}

pub fn fill(line: &mut [u32], x: i32, width: i32, colour: u32) {
    let end = |x: i32| (x.max(0) as usize).min(line.len());
    let (from, to) = (end(x), end(x + width));
    if from < to {
        line[from..to].fill(colour);
    }
}

/// Whether there is something to draw in it.
pub fn is_whole(picture: &Picture) -> bool {
    picture.width > 0 && picture.height > 0 && picture.width.checked_mul(picture.height).is_some_and(|n| n <= picture.pixels.len())
}

/// A pixel in parts, for where a line of the display begins within it.
const PART: usize = 256;

/// Line `row` of a picture in another size: every pixel is the mean of all that is below it, by how much of it is. Nothing is left out,
/// and nothing counts more than its neighbours. `soft`: of two lines, half of each neighbour too, so that nothing is in one field only.
fn scale(picture: &Picture, (width, height): (usize, usize), row: usize, soft: bool, x: i32, line: &mut [u32]) {
    let edge = |at: usize, from: usize, to: usize| at * from * PART / to;
    // The part of a pixel that is between two edges.
    let share = |pixel: usize, from: usize, to: usize| (to.min((pixel + 1) * PART) - from.max(pixel * PART)) as u64;
    let pixels = |from: usize, to: usize| from / PART..to.div_ceil(PART);
    let half = |at: usize| (at * picture.height * PART / (2 * height)).min(picture.height * PART);
    let (top, bottom) = if soft { (half((2 * row).saturating_sub(1)), half(2 * row + 3)) } else { (half(2 * row), half(2 * row + 2)) };
    // Larger than it was by more than its parts.
    let bottom = bottom.max(top + 1).min(picture.height * PART);
    let top = top.min(bottom - 1);
    let first = x.min(0).unsigned_abs() as usize;
    let Some(out) = line.get_mut(x.max(0) as usize..) else { return };
    for (n, p) in (first..width).zip(out) {
        let right = edge(n + 1, picture.width, width).max(1);
        let left = edge(n, picture.width, width).min(right - 1);
        let (mut red, mut green, mut blue) = (0, 0, 0);
        for y in pixels(top, bottom) {
            let down = share(y, top, bottom);
            for x in pixels(left, right) {
                let (p, weight) = (picture.pixels[y * picture.width + x] as u64, down * share(x, left, right));
                red += (p >> 16 & 0xFF) * weight;
                green += (p >> 8 & 0xFF) * weight;
                blue += (p & 0xFF) * weight;
            }
        }
        let all = ((bottom - top) * (right - left)) as u64;
        let mean = |sum: u64| ((sum + all / 2) / all) as u32;
        *p = mean(red) << 16 | mean(green) << 8 | mean(blue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn pictures_keep_their_colours() {
        let picture = Picture { width: 4, height: 2, pixels: vec![0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0, 0, 0, 0] };
        let mut line = [0; 10];
        scale(&picture, (4, 2), 0, false, 1, &mut line);
        assert_eq!(line[1..5], picture.pixels[..4]);
        scale(&picture, (8, 4), 1, false, -2, &mut line);
        assert_eq!(line[..6], [0x00FF00, 0x00FF00, 0x0000FF, 0x0000FF, 0xFFFFFF, 0xFFFFFF]);
        // One pixel of all: the mean.
        scale(&picture, (1, 1), 0, false, 0, &mut line);
        assert_eq!(line[0], 0x40_4040);
        scale(&Picture { width: 1, height: 1, pixels: vec![0xFFFFFF] }, (3, 3), 2, false, 9, &mut line);
        assert_eq!(line[9], 0xFFFFFF);
    }

    #[test]
    fn all_of_a_picture_counts_the_same() {
        // One line in 7 is white: that much of every line is, wherever it begins; and all that was white is still there.
        let (width, height) = (70, 272);
        let picture = Picture { width, height, pixels: (0..width * height).map(|i| if i / width % 7 == 0 { 0xFFFFFF } else { 0 }).collect() };
        for soft in [false, true] {
            let lines: Vec<u32> = (0..157).map(|row| {
                let mut line = [0; 40];
                scale(&picture, (33, 157), row, soft, 0, &mut line);
                assert!(line[..33].iter().all(|p| *p == line[0]) && line[33] == 0);
                line[0] & 0xFF
            }).collect();
            let mean = lines.iter().sum::<u32>() as f32 / 157.0;
            assert!((mean - 255.0 / 7.0).abs() < 1.5, "{mean}");
            // No line is alone, or it is there every other time only.
            let most = lines.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap();
            assert!(if soft { most < 100 } else { most > 128 }, "{most}");
        }
    }

    #[test]
    fn sliders_reach_both_ends() {
        for (min, max) in [(0, 100), (-5, 5), (i32::MIN, i32::MAX), (3, 3), (4, 2)] {
            let bar = Bar { x: 10, width: 240, min, max };
            assert_eq!((bar.value(-9), bar.along(min)), (min, 0));
            if max > min {
                assert_eq!((bar.value(9999), bar.along(max)), (max, 240));
            }
        }
        let bar = Bar { x: 10, width: 240, min: 0, max: 100 };
        assert!((0..=100).all(|v| bar.value(10 + bar.along(v)) == v));
    }
}
