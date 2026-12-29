//! Lays a picture on a screen: each pixel there is the average of what lies under it, as light adds up. A pixel that is larger than one of the
//! screen keeps its edges, or becomes a slope between its neighbours, as one likes.
//!
//! The picture may be larger than the screen, at any place. A `Canvas` keeps what is on the screen, and going on by some pixels needs only
//! these.

use alloc::{vec, vec::Vec};
use core::ops::Range;

use crate::Picture;

/// All of a pixel.
const ONE: usize = 1 << 14;

/// One direction. The picture has `size` pixels of the screen, of which the first is at `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// Pixels of the screen.
    pub screen: usize,
    pub size: usize,
    pub at: i32,
    /// Pixels of the picture.
    pub from: usize,
    /// Slopes instead of edges, where it is made larger.
    pub smooth: bool,
    /// Sixteenths that each of the two neighbours gets of a line, so that an interlaced picture doesn't flicker.
    pub soft: usize,
}

/// Which pixels count, and how much, for some on the screen.
struct Weights {
    /// The first one, and the place in `all`.
    spans: Vec<(usize, Range<usize>)>,
    all: Vec<u32>,
}

impl Weights {
    fn most(&self) -> usize {
        self.spans.iter().map(|s| s.1.len()).max().unwrap_or(0)
    }

    fn of(&self, i: usize) -> (usize, &[u32]) {
        (self.spans[i].0, &self.all[self.spans[i].1.clone()])
    }
}

impl Axis {
    /// What of the picture is on the screen, in pixels of the screen.
    pub fn seen(&self) -> Range<usize> {
        let first = (-self.at).clamp(0, self.size as i32) as usize;
        let end = (self.screen as i32 - self.at).clamp(first as i32, self.size as i32) as usize;
        first..end
    }

    /// Adds `share` of what lies under pixel `i`.
    fn add(&self, i: usize, share: usize, mut to: impl FnMut(usize, usize)) {
        let (size, from) = (self.size, self.from);
        if self.smooth && size > from {
            // From the middle of one pixel to that of the next.
            let place = ((2 * i + 1) * from).saturating_sub(size);
            let (first, rest) = (place / (2 * size), place % (2 * size));
            let second = share * rest / (2 * size);
            to(first, share - second);
            to((first + 1).min(from - 1), second);
            return;
        }
        // In parts of which a pixel of the picture has `size`, and one of the screen `from`.
        let (start, end) = (i * from, (i + 1) * from);
        let (first, last) = (start / size, (end - 1) / size);
        let mut given = 0;
        for j in first..=last {
            let until = (end.min((j + 1) * size) - start) * share / from;
            to(j, until - given);
            given = until;
        }
    }

    fn weights(&self, range: Range<usize>) -> Weights {
        let mut w = Weights { spans: Vec::with_capacity(range.len()), all: Vec::new() };
        for i in range {
            let begin = w.all.len();
            let mut first = usize::MAX;
            let mut add = |j: usize, weight: usize| {
                if first == usize::MAX {
                    first = j;
                }
                // They come in their order, some more than once.
                let at = begin + j - first;
                if weight > 0 && at >= w.all.len() {
                    w.all.resize(at + 1, 0);
                }
                if weight > 0 {
                    w.all[at] += weight as u32;
                }
            };
            let side = ONE * self.soft / 16;
            if side > 0 {
                self.add(i.saturating_sub(1), side, &mut add);
            }
            self.add(i, ONE - 2 * side, &mut add);
            if side > 0 {
                self.add((i + 1).min(self.size - 1), side, &mut add);
            }
            w.spans.push((first, begin..w.all.len()));
        }
        w
    }

    /// So many pixels of the picture count for one of the screen.
    fn under(&self) -> usize {
        self.from.div_ceil(self.size) + 1 + 2 * (self.soft > 0) as usize
    }
}

/// From light back to numbers.
pub struct Levels(Vec<u8>);

impl Default for Levels {
    fn default() -> Self {
        let mut all = vec![0; 1 << 16];
        (1..256usize).for_each(|v| all[v * v - v + 1..=(v * v + v).min(0xFFFF)].fill(v as u8));
        Self(all)
    }
}

/// What is on the screen.
#[derive(Clone)]
pub struct Canvas {
    width: usize,
    height: usize,
    /// Pixel (x, y) of the picture in the screen's size is at these numbers modulo `width` and `height`, wherever the picture lies.
    pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![0; width * height] }
    }

    /// How many lines can be made with this much work, about a nanosecond each on a PC.
    pub fn lines(x: &Axis, y: &Axis, work: usize) -> usize {
        let (across, down) = (x.under() * y.from.div_ceil(y.size).max(1), y.under());
        (work / (x.seen().len().max(1) * (across * 2 + down + 2))).max(1)
    }

    /// These pixels of the picture as it is on the screen; no more than one screen of them.
    pub fn draw(&mut self, levels: &Levels, picture: &Picture, (x, y): (&Axis, &Axis), columns: Range<usize>, lines: Range<usize>) {
        let whole = picture.pixels.len() == x.from * y.from && x.from > 0 && columns.len() <= self.width && lines.len() <= self.height;
        if !whole || columns.is_empty() || columns.end > x.size || lines.end > y.size {
            return;
        }
        let (across, down) = (x.weights(columns.clone()), y.weights(lines.clone()));
        let plain = across.all.iter().all(|w| *w as usize == ONE);
        let (width, keep) = (columns.len(), down.most());
        let mut rows = vec![[0u16; 3]; width * keep];
        let mut which = vec![usize::MAX; keep];
        let mut sums = vec![[0u32; 3]; width];
        let mut before: Option<(usize, usize)> = None;
        for (i, line) in lines.enumerate() {
            let (first, weights) = down.of(i);
            let to = line % self.height * self.width;
            // Several lines of the screen show the same one of the picture.
            if let Some((above, from)) = before && down.of(above) == (first, weights) && width == self.width {
                self.pixels.copy_within(from..from + width, to);
                before = Some((i, to));
                continue;
            }
            before = Some((i, to));
            sums.fill([0; 3]);
            for (row, &weight) in (first..).zip(weights) {
                let slot = row % keep;
                let made = &mut rows[slot * width..][..width];
                if which[slot] != row {
                    which[slot] = row;
                    let source = &picture.pixels[row * x.from..][..x.from];
                    let square = |v: u8| v as u32 * v as u32;
                    if plain {
                        made.iter_mut().zip(&across.spans).for_each(|(to, (at, _))| *to = source[*at].map(|v| square(v) as u16));
                    } else {
                        for (to, (at, all)) in made.iter_mut().zip(&across.spans) {
                            let mut sum = [0; 3];
                            for (p, &w) in source[*at..].iter().zip(&across.all[all.clone()]) {
                                (0..3).for_each(|c| sum[c] += square(p[c]) * w);
                            }
                            *to = sum.map(|s| (s / ONE as u32) as u16);
                        }
                    }
                }
                for (sum, p) in sums.iter_mut().zip(&*made) {
                    (0..3).for_each(|c| sum[c] += p[c] as u32 * weight);
                }
            }
            let line = &mut self.pixels[to..to + self.width];
            let level = |s: u32| levels.0[(s / ONE as u32) as usize & 0xFFFF] as u32;
            let colour = |s: &[u32; 3]| level(s[0]) << 16 | level(s[1]) << 8 | level(s[2]);
            // Around the edge, wherever that is.
            let split = (self.width - columns.start % self.width).min(width);
            line[columns.start % self.width..][..split].iter_mut().zip(&sums).for_each(|(to, s)| *to = colour(s));
            line.iter_mut().zip(&sums[split..]).for_each(|(to, s)| *to = colour(s));
        }
    }

    /// Line `line` of the screen, black where the picture isn't.
    pub fn line(&self, (x, y): (&Axis, &Axis), line: usize, out: &mut [u32]) {
        out.fill(0);
        let (columns, lines) = (x.seen(), y.seen());
        // It may lie beside the screen.
        if columns.is_empty() {
            return;
        }
        let Some(row) = usize::try_from(line as i32 - y.at).ok().filter(|row| lines.contains(row)) else { return };
        let from = &self.pixels[row % self.height * self.width..][..self.width];
        let left = (columns.start as i32 + x.at) as usize;
        let first = columns.start % self.width;
        let split = (self.width - first).min(columns.len());
        out[left..][..split].copy_from_slice(&from[first..][..split]);
        out[left + split..][..columns.len() - split].copy_from_slice(&from[..columns.len() - split]);
    }
}

/// `line` becomes the other one, by 32 steps.
pub fn blend(line: &mut [u32], other: &[u32], step: u32) {
    let step = step.min(32);
    for (to, p) in line.iter_mut().zip(other) {
        let mix = |mask: u32| (((*to & mask) * (32 - step) + (p & mask) * step) >> 5) & mask;
        *to = mix(0xFF_00FF) | mix(0x00_FF00);
    }
}

/// So many parts of 32 of its light.
pub fn dim(line: &mut [u32], step: u32) {
    let step = step.min(32);
    for p in line {
        let less = |mask: u32| (((*p & mask) * step) >> 5) & mask;
        *p = less(0xFF_00FF) | less(0x00_FF00);
    }
}
