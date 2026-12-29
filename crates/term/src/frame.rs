//! What lies where on the screen, and how a line of it is drawn.

use crate::{GROUND, cells::{self, Drawn}, font::Font, icons::Art};
use alloc::{sync::Arc, vec::Vec};
use luneo_beam_home::{Picture, Place};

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
    /// Some of them blink.
    pub blinks: bool,
    /// With a number that no other content has.
    pub pictures: Vec<(Option<Arc<Picture>>, u64)>,
    pub spots: Vec<Spot>,
    /// Signs of work: they move.
    pub busy: Vec<(i32, i32)>,
    pub cursor: Option<(i32, i32, u8)>,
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
        (self.cursor, self.writing) = (None, None);
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        let inside = |s: &&Spot| (s.x..s.x + s.width).contains(&x) && (s.y..s.y + s.height).contains(&y);
        self.spots.iter().rev().find(inside).map(|s| Hit { place: s.place, value: s.bar.map(|b| b.value(x)), letter: s.grid.and_then(|g| g.at(x, y)) })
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
                Some(picture) => scale(picture, (e.width as usize, e.height as usize), row, e.x, line),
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

/// Line `row` of a picture in another size. Every pixel is the mean of 2 to 4 samples in each direction: edges stay sharp, and
/// nothing is left out.
fn scale(picture: &Picture, (width, height): (usize, usize), row: usize, x: i32, line: &mut [u32]) {
    let samples = |from: usize, to: usize| if from > 2 * to { 4 } else { 2 };
    let (across, down) = (samples(picture.width, width), samples(picture.height, height));
    let lines: [&[u32]; 4] = core::array::from_fn(|i| {
        let y = ((row * down + i % down) * 2 + 1) * picture.height / (2 * down * height);
        &picture.pixels[y.min(picture.height - 1) * picture.width..][..picture.width]
    });
    let lines = &lines[..down];
    let step = ((picture.width as u64) << 32) / (width * across) as u64;
    let shift = (across * down).trailing_zeros();
    let round = (across * down / 2) as u32 * 0x01_0001;
    let first = x.min(0).unsigned_abs() as usize;
    let mut at = step / 2 + step * (first * across) as u64;
    let Some(out) = line.get_mut(x.max(0) as usize..) else { return };
    for p in out.iter_mut().take(width.saturating_sub(first)) {
        let (mut red_blue, mut green) = (round, round);
        for _ in 0..across {
            let from = (at >> 32) as usize;
            at += step;
            for line in lines {
                let p = line[from.min(line.len() - 1)];
                red_blue += p & 0xFF_00FF;
                green += p >> 8 & 0xFF;
            }
        }
        *p = red_blue >> shift & 0xFF_00FF | (green >> shift & 0xFF) << 8;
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
        scale(&picture, (4, 2), 0, 1, &mut line);
        assert_eq!(line[1..5], picture.pixels[..4]);
        scale(&picture, (8, 4), 1, -2, &mut line);
        assert_eq!(line[..6], [0x00FF00, 0x00FF00, 0x0000FF, 0x0000FF, 0xFFFFFF, 0xFFFFFF]);
        // One pixel of all: the mean.
        scale(&picture, (1, 1), 0, 0, &mut line);
        assert_eq!(line[0], 0x40_4040);
        scale(&Picture { width: 1, height: 1, pixels: vec![0xFFFFFF] }, (3, 3), 2, 9, &mut line);
        assert_eq!(line[9], 0xFFFFFF);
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
