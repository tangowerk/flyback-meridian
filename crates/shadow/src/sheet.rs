//! What is to be printed: shapes one over the other, each of any number of polygons, and how that becomes grey values.
//!
//! The polygons of a shape are added up, all in the same sense, and more than full is full. So a figure can be put together from hundreds of pieces
//! that overlap or only touch, and there is no seam in it.

use alloc::vec::Vec;
use core::ops::Range;

use crate::math::{P2, p2};

/// Pixels in a row, at most.
pub const WIDEST: usize = 768;
/// A row is looked at in pieces of so many pixels: those that no edge goes through have one value.
const PIECE: usize = 16;

/// What a shape does with what is below it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// From 0, black, to 1, white.
    Tone(f32),
    /// The same, but only a part of it.
    Veil(f32, f32),
    /// Black becomes white and white black.
    Flip,
}

impl Ink {
    pub const BLACK: Ink = Ink::Tone(0.0);
    pub const WHITE: Ink = Ink::Tone(1.0);

    /// With this much of the shape's cover: what is there times the first number of 256, and the second one added.
    fn parts(self, cover: f32) -> (i32, i32) {
        // A whole number for both, or white on white would be more than white.
        let part = |share: f32| (cover * share * 256.0 + 0.5) as i32;
        let level = |to: f32| (to * 255.0 + 0.5) as i32;
        match self {
            Ink::Tone(to) => (256 - part(1.0), level(to) * part(1.0)),
            Ink::Veil(to, share) => (256 - part(share), level(to) * part(share)),
            Ink::Flip => (256 - 2 * part(1.0), 255 * part(1.0)),
        }
    }
}

#[derive(Clone, Debug)]
struct Shape {
    polygons: Range<usize>,
    ink: Ink,
    top: f32,
    bottom: f32,
}

/// Coordinates in pixels, y down, a pixel's middle at one half.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    /// What is there before the first shape, 0 black, 1 white.
    pub ground: f32,
    points: Vec<P2>,
    /// Where each one ends in `points`.
    polygons: Vec<usize>,
    shapes: Vec<Shape>,
    /// Polygons that belong to finished shapes.
    done: usize,
}

impl Sheet {
    pub fn clear(&mut self, ground: f32) {
        self.ground = ground;
        self.points.clear();
        self.polygons.clear();
        self.shapes.clear();
        self.done = 0;
    }

    /// One more polygon of the shape that is being made. Its sense doesn't matter, its corners may lie anywhere.
    pub fn polygon(&mut self, points: impl IntoIterator<Item = P2>) {
        let from = self.points.len();
        self.points.extend(points);
        let new = &mut self.points[from..];
        let area: f32 = (0..new.len()).map(|i| new[i].cross(new[(i + 1) % new.len()])).sum();
        // Nothing that isn't a number gets further, and nothing that has no inside.
        if new.len() < 3 || !area.is_finite() || area == 0.0 {
            self.points.truncate(from);
            return;
        }
        if area < 0.0 {
            new.reverse();
        }
        self.polygons.push(self.points.len());
    }

    /// Whether something has been added since the last shape.
    pub fn is_begun(&self) -> bool {
        self.polygons.len() > self.done
    }

    /// All polygons since the last shape are one, over all others.
    pub fn ink(&mut self, ink: Ink) {
        let polygons = self.done..self.polygons.len();
        self.done = self.polygons.len();
        if polygons.is_empty() {
            return;
        }
        let from = if polygons.start == 0 { 0 } else { self.polygons[polygons.start - 1] };
        let (top, bottom) = self.points[from..].iter().fold((f32::MAX, f32::MIN), |(t, b), p| (t.min(p.y), b.max(p.y)));
        self.shapes.push(Shape { polygons, ink, top, bottom });
    }

    /// Instead of the shape that is being made as many copies of it, each corner where `to` puts it for the number of the copy.
    pub fn copies(&mut self, times: usize, to: impl Fn(usize, P2) -> P2) {
        let begin = if self.done == 0 { 0 } else { self.polygons[self.done - 1] };
        let points = self.points.split_off(begin);
        let ends: Vec<usize> = self.polygons.split_off(self.done).into_iter().map(|e| e - begin).collect();
        let mut work = Vec::new();
        for n in 0..times {
            let mut from = 0;
            for end in &ends {
                work.clear();
                for p in &points[from..*end] {
                    // Of a small copy nobody sees every corner.
                    let p = to(n, *p);
                    if work.last().is_none_or(|last: &P2| (p.x - last.x).abs() + (p.y - last.y).abs() > 0.4) {
                        work.push(p);
                    }
                }
                self.polygon(work.iter().copied());
                from = *end;
            }
        }
    }

    /// The whole picture.
    pub fn flood(&mut self, ink: Ink) {
        self.polygon([p2(-9.0, -9.0), p2(9e3, -9.0), p2(9e3, 9e3), p2(-9.0, 9e3)]);
        self.ink(ink);
    }

    /// How many shapes, polygons and corners.
    pub fn counts(&self) -> [usize; 3] {
        [self.shapes.len(), self.polygons.len(), self.points.len()]
    }

    /// Prints the rows from `first` on, as many as `rows` has. `work` is only there so that nobody asks for memory each time.
    pub fn print(&self, rows: &mut [u8], width: usize, first: usize, work: &mut Work) {
        assert!((1..=WIDEST).contains(&width));
        let height = rows.len() / width;
        rows.fill((self.ground * 255.0 + 0.5) as u8);
        work.begin(width, height);
        let (top, bottom) = (first as f32, (first + height) as f32);
        for shape in &self.shapes {
            if shape.bottom <= top || shape.top >= bottom {
                continue;
            }
            for n in shape.polygons.clone() {
                let from = if n == 0 { 0 } else { self.polygons[n - 1] };
                let points = &self.points[from..self.polygons[n]];
                let mut last = points[points.len() - 1];
                for p in points {
                    work.edge(p2(last.x, last.y - top), p2(p.x, p.y - top));
                    last = *p;
                }
            }
            work.ink(rows, shape.ink);
        }
    }
}

/// For each row: by how much the cover changes at each pixel.
#[derive(Default)]
pub struct Work {
    width: usize,
    height: usize,
    /// Two more in each row than there are pixels.
    change: Vec<f32>,
    /// Which pieces of a row have been written to.
    touched: Vec<u64>,
}

impl Work {
    fn begin(&mut self, width: usize, height: usize) {
        if (self.width, self.height) != (width, height) {
            *self = Self { width, height, change: alloc::vec![0.0; (width + PIECE) * height], touched: alloc::vec![0; height] };
        }
    }

    /// Goes from `a` to `b`: to the right of it there is more inside if it goes up, less if it goes down.
    fn edge(&mut self, a: P2, b: P2) {
        if a.y == b.y {
            return;
        }
        let (sign, a, b) = if a.y < b.y { (-1.0, a, b) } else { (1.0, b, a) };
        if b.y <= 0.0 || a.y >= self.height as f32 {
            return;
        }
        let slope = (b.x - a.x) / (b.y - a.y);
        let (mut x, begin) = if a.y < 0.0 { (a.x - a.y * slope, 0.0) } else { (a.x, a.y) };
        let end = b.y.min(self.height as f32);
        let (wide, stride) = (self.width as f32, self.width + PIECE);
        let mut y = begin;
        for row in begin as usize..self.height {
            let until = end.min((row + 1) as f32);
            let high = until - y;
            if high <= 0.0 {
                break;
            }
            let next = x + slope * high;
            let line = &mut self.change[row * stride..][..stride];
            let share = sign * high;
            // What lies beside the picture counts as if it were at its border.
            let (left, right) = if x < next { (x, next) } else { (next, x) };
            let (left, right) = (left.clamp(0.0, wide), right.clamp(0.0, wide));
            let first = left as usize;
            let last = right as usize;
            if last <= first {
                // Within one pixel.
                let inside = 1.0 - ((left + right) * 0.5 - first as f32);
                line[first] += share * inside;
                line[first + 1] += share * (1.0 - inside);
            } else {
                let per = 1.0 / (right - left);
                // The first pixel gets a triangle, those between a slice each, the last one what is left.
                let begun = first as f32 + 1.0 - left;
                let mut before = 0.5 * per * begun * begun;
                line[first] += share * before;
                let mut sum = before;
                for (i, cell) in line[first + 1..last].iter_mut().enumerate() {
                    let cover = per * (begun + i as f32 + 0.5);
                    *cell += share * (cover - before);
                    sum += cover - before;
                    before = cover;
                }
                let over = right - last as f32;
                let cover = 1.0 - 0.5 * per * over * over;
                line[last] += share * (cover - sum);
                line[last + 1] += share * (1.0 - cover);
            }
            let bits = |i: usize| i / PIECE;
            self.touched[row] |= (u64::MAX >> (63 - bits(last + 1).min(63))) & (u64::MAX << bits(first));
            (x, y) = (next, until);
        }
    }

    /// Everything since the last time gets this ink.
    fn ink(&mut self, rows: &mut [u8], ink: Ink) {
        let stride = self.width + PIECE;
        for ((line, change), touched) in rows.chunks_exact_mut(self.width).zip(self.change.chunks_exact_mut(stride)).zip(&mut self.touched) {
            let mut left = core::mem::take(touched);
            if left == 0 {
                continue;
            }
            let mut cover = 0.0f32;
            for (pixels, change) in line.chunks_mut(PIECE).zip(change.chunks_mut(PIECE)) {
                if left & 1 != 0 {
                    for (pixel, change) in pixels.iter_mut().zip(change.iter_mut()) {
                        cover += core::mem::take(change);
                        let (keep, add) = ink.parts(cover.clamp(0.0, 1.0));
                        *pixel = ((*pixel as i32 * keep + add + 128) >> 8) as u8;
                    }
                    // What the edges put behind the last pixel of a narrower last piece.
                    change.fill(0.0);
                } else if cover > 0.998 {
                    match ink {
                        Ink::Tone(to) => pixels.fill((to * 255.0 + 0.5) as u8),
                        Ink::Flip => pixels.iter_mut().for_each(|p| *p = 255 - *p),
                        Ink::Veil(..) => blend(pixels, ink.parts(1.0)),
                    }
                } else if cover > 0.002 {
                    blend(pixels, ink.parts(cover));
                }
                left >>= 1;
            }
            change[self.width..].fill(0.0);
        }
    }
}

fn blend(pixels: &mut [u8], (keep, add): (i32, i32)) {
    pixels.iter_mut().for_each(|p| *p = ((*p as i32 * keep + add + 128) >> 8) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Dice, TAU, cos, sin};
    use std::vec;

    const W: usize = 100;
    const H: usize = 60;

    fn print(sheet: &Sheet) -> Vec<u8> {
        // In two bands of different heights, as the edges between them must not be seen.
        let mut rows = vec![0; W * H];
        let (a, b) = rows.split_at_mut(W * 23);
        let mut work = Work::default();
        sheet.print(a, W, 0, &mut work);
        sheet.print(b, W, 23, &mut work);
        assert!(work.change.iter().all(|c| *c == 0.0), "something is left for the next shape");
        rows
    }

    fn sum(rows: &[u8]) -> f32 {
        rows.iter().map(|p| *p as f32 / 255.0).sum()
    }

    fn circle(x: f32, y: f32, r: f32) -> impl Iterator<Item = P2> {
        (0..90).map(move |i| p2(x + r * cos(i as f32 / 90.0 * TAU), y + r * sin(i as f32 / 90.0 * TAU)))
    }

    #[test]
    fn as_much_ink_as_the_shape_is_large() {
        let mut dice = Dice::new(3);
        for _ in 0..200 {
            let mut one = || p2(dice.range(1.0, 99.0), dice.range(1.0, 59.0));
            let t = [one(), one(), one()];
            let mut s = Sheet::default();
            s.polygon(t);
            s.ink(Ink::WHITE);
            let area = ((t[1] - t[0]).cross(t[2] - t[0]) / 2.0).abs();
            assert!((sum(&print(&s)) - area).abs() < 0.02 * area + 1.5, "{t:?}: {} {area}", sum(&print(&s)));
        }
    }

    #[test]
    fn pieces_have_no_seams_and_overlap_without_harm() {
        let mut one = Sheet::default();
        one.polygon(circle(50.3, 30.2, 20.0));
        one.ink(Ink::WHITE);
        let mut many = Sheet::default();
        for i in 0..90 {
            // Some of them the other way round.
            let c = |n: usize| circle(50.3, 30.2, 20.0).nth(n % 90).unwrap();
            let t = if i % 3 == 0 { [c(i), c(i + 1), p2(50.3, 30.2)] } else { [c(i + 1), c(i), p2(50.3, 30.2)] };
            many.polygon(t);
        }
        many.polygon(circle(48.0, 30.0, 12.0));
        many.ink(Ink::WHITE);
        assert_eq!(many.counts(), [1, 91, 360]);
        assert!(print(&one).iter().zip(print(&many)).all(|(a, b)| a.abs_diff(b) <= 2));
    }

    #[test]
    fn what_lies_outside_does_no_harm() {
        let mut s = Sheet::default();
        s.polygon([p2(-500.0, -300.0), p2(700.0, -300.0), p2(700.0, 900.0), p2(-500.0, 900.0)]);
        s.ink(Ink::WHITE);
        assert!(print(&s).iter().all(|p| *p == 255));
        s.clear(1.0);
        s.polygon([p2(-50.0, 10.0), p2(-10.0, 10.0), p2(-20.0, 40.0)]);
        s.polygon([p2(150.0, 10.0), p2(110.0, 10.0), p2(120.0, 40.0)]);
        s.polygon([p2(1.0, f32::NAN), p2(f32::INFINITY, 0.0), p2(3.0, 5.0)]);
        s.polygon([p2(1.0, 1.0), p2(2.0, 2.0)]);
        s.ink(Ink::BLACK);
        assert!(print(&s).iter().all(|p| *p == 255));
        // Half in it: its border is where it should be.
        s.clear(0.0);
        s.polygon([p2(-50.0, 10.0), p2(10.5, 10.0), p2(10.5, 20.0), p2(-50.0, 20.0)]);
        s.ink(Ink::WHITE);
        let out = print(&s);
        assert!((sum(&out) - 105.0).abs() < 0.5 && out[15 * W + 10].abs_diff(128) < 3);
        // At the right border, in the last piece, which is narrower.
        s.clear(0.0);
        s.polygon([p2(97.5, 10.0), p2(500.0, 10.0), p2(500.0, 20.0), p2(97.5, 20.0)]);
        s.ink(Ink::WHITE);
        assert!((sum(&print(&s)) - 25.0).abs() < 0.5);
    }

    #[test]
    fn copies_take_its_place() {
        let mut s = Sheet::default();
        s.polygon(circle(20.0, 20.0, 5.0));
        s.ink(Ink::WHITE);
        s.polygon(circle(20.0, 40.0, 5.0));
        // One of them mirrored: it is still filled.
        s.copies(2, |n, p| if n == 0 { p + p2(30.0, 0.0) } else { p2(100.0 - p.x, p.y - 20.0) });
        s.ink(Ink::WHITE);
        assert_eq!(s.counts()[..2], [2, 3]);
        assert!((sum(&print(&s)) - 3.0 * 78.4).abs() < 1.5);
        s.polygon(circle(20.0, 40.0, 5.0));
        s.copies(0, |_, p| p);
        s.ink(Ink::WHITE);
        assert_eq!(s.counts()[1], 3);
    }

    #[test]
    fn white_on_white_stays_white() {
        let mut s = Sheet::default();
        for tone in [0.0, 0.3, 1.0] {
            s.clear(tone);
            for i in 0..40 {
                s.polygon(circle(50.0 + i as f32 * 0.37, 30.0, 3.0 + i as f32 * 0.5));
                s.ink(if i % 2 == 0 { Ink::Tone(tone) } else { Ink::Veil(tone, 0.4) });
            }
            assert!(print(&s).iter().all(|p| p.abs_diff((tone * 255.0 + 0.5) as u8) <= 1));
        }
    }

    #[test]
    fn inks() {
        let square = [p2(10.0, 10.0), p2(90.0, 10.0), p2(90.0, 50.0), p2(10.0, 50.0)];
        let mut s = Sheet { ground: 0.25, ..Sheet::default() };
        s.polygon(square);
        s.ink(Ink::Veil(1.0, 0.5));
        s.polygon(square.map(|p| p + p2(40.0, 0.0)));
        s.ink(Ink::Flip);
        let out = print(&s);
        let at = |x: usize| out[30 * W + x] as f32 / 255.0;
        assert!((at(5) - 0.25).abs() < 0.01 && (at(20) - 0.625).abs() < 0.01 && (at(70) - 0.375).abs() < 0.01 && (at(95) - 0.75).abs() < 0.01);
    }
}
