//! How a picture without an effect gets onto a screen of another size. What belongs where is worked out once for all pictures of a size, as two
//! tables: a division for each pixel took longer than all the rest.

use alloc::vec::Vec;

/// The bits above the colour, which the overlay of the display takes for opaque.
const OPAQUE: u32 = 0xFF00_0000;
const BLACK: u16 = u16::MAX;
/// Lines of a field at most.
const FIELD: usize = 288;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fit {
    from: (usize, usize),
    to: (usize, usize),
    wide: bool,
    /// For every line of the screen the one of the picture, or BLACK.
    rows: Vec<u16>,
    /// Black pixels before the picture, and for each one of it that of the line. Empty: the line as it is.
    left: usize,
    columns: Vec<u16>,
}

impl Fit {
    /// Over SCART: lines stay whole, once or several times, in the middle; what is too much goes away at the border, on both sides. The width of
    /// a pixel is whatever the mode makes of it, so the picture may as well fill the line.
    pub fn lines(from: (usize, usize), to: (usize, usize)) -> Self {
        // Of so many places the first that is seen, and how many.
        let middle = |from: usize, to: usize| ((from - from.min(to)) / 2, from.min(to));
        let ((left, wide), (first, seen)) = (middle(from.0, to.0), middle(from.1, to.1));
        let times = (to.1 / from.1.max(1)).max(1);
        // More lines than a field has: then both have two, and each line stays in its own.
        let whole = if from.1.min(to.1) > FIELD { !1 } else { !0 };
        let (first, before) = (first & whole, ((to.1 - seen * times) / 2) & whole);
        let row = |y: usize| y.checked_sub(before).map(|y| y / times).filter(|y| *y < seen).map_or(BLACK, |y| (first + y) as u16);
        let columns = if from.0 == to.0 { Vec::new() } else { (0..to.0).map(|x| (left + x * wide / to.0) as u16).collect() };
        Self { from, to, wide: false, rows: (0..to.1).map(row).collect(), left: 0, columns }
    }

    /// On a screen of 16:9: 4:3 in the middle, as high as the screen, black beside it. One of the same size stays as it is.
    pub fn wide(from: (usize, usize), to: (usize, usize)) -> Self {
        if from == to {
            return Self { wide: true, ..Self::lines(from, to) };
        }
        let width = to.0 * 3 / 4;
        // 16 bits behind the point.
        let step = (from.0 << 16) / width;
        let columns = (0..width).map(|i| ((i * step + step / 2) >> 16) as u16).collect();
        let row = |y: usize| ((2 * y + 1) * from.1 / (2 * to.1)) as u16;
        Self { from, to, wide: true, rows: (0..to.1).map(row).collect(), left: (to.0 - width) / 2, columns }
    }

    /// Over SCART without room for the two fields of a picture: the upper one of them, as `lines` has it.
    pub fn field(from: (usize, usize), to: (usize, usize)) -> Self {
        let mut fit = Self::lines((from.0, from.1 / 2), to);
        fit.rows.iter_mut().filter(|y| **y != BLACK).for_each(|y| *y *= 2);
        Self { from, ..fit }
    }

    pub fn is_for(&self, from: (usize, usize), to: (usize, usize), wide: bool) -> bool {
        (self.from, self.to, self.wide) == (from, to, wide)
    }

    /// Whether line `y` of the screen is the same as the one before.
    pub fn repeats(&self, y: usize) -> bool {
        y > 0 && self.rows[y] == self.rows[y - 1]
    }

    /// Line `y` of the screen.
    pub fn line(&self, pixels: &[u32], y: usize, out: &mut [u32]) {
        let empty = if self.wide && !self.columns.is_empty() { OPAQUE } else { 0 };
        if self.rows[y] == BLACK {
            return out.fill(empty);
        }
        let line = &pixels[self.rows[y] as usize * self.from.0..][..self.from.0];
        if self.columns.is_empty() {
            return out.copy_from_slice(line);
        }
        let (before, rest) = out.split_at_mut(self.left);
        let (picture, behind) = rest.split_at_mut(self.columns.len());
        before.fill(empty);
        behind.fill(empty);
        picture.iter_mut().zip(&self.columns).for_each(|(p, &x)| *p = line[x as usize] | empty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// As it was, with a division for each pixel.
    fn before(pixels: &[u32], (width, height): (usize, usize), size: (usize, usize), y: usize, out: &mut [u32]) {
        let from = |y: usize| &pixels[y * width..][..width];
        if (width, height) == size {
            return out.copy_from_slice(from(y));
        }
        let whole = |from: usize, to: usize, y: usize| {
            let (times, seen) = ((to / from).max(1), from.min(to));
            let even = |n: usize| if seen > 288 { n / 2 * 2 } else { n };
            let y = y.checked_sub(even((to - seen * times) / 2))? / times;
            (y < seen).then_some(even((from - seen) / 2) + y)
        };
        match whole(height, size.1, y) {
            None => out.fill(0),
            Some(y) => {
                let line = &from(y)[(width - width.min(size.0)) / 2..];
                let seen = width.min(size.0);
                out.iter_mut().enumerate().for_each(|(x, p)| *p = line[x * seen / size.0]);
            }
        }
    }

    /// All widths and heights that guests and modes have, and odd ones.
    #[test]
    fn the_same_pixels_as_with_divisions() {
        let pictures = [(384, 272), (384, 247), (720, 285), (720, 288), (720, 286), (320, 240), (360, 288), (256, 240), (320, 200), (640, 480), (720, 570), (720, 576), (768, 576), (319, 201), (1, 1)];
        let screens = [(720, 288), (720, 576), (720, 240), (720, 480), (320, 240), (256, 240), (384, 272), (720, 285), (360, 288), (1440, 288), (333, 211)];
        for from in pictures {
            let pixels: Vec<u32> = (0..from.0 * from.1).map(|i| i as u32).collect();
            for to in screens {
                let fit = Fit::lines(from, to);
                assert!(fit.is_for(from, to, false) && !fit.is_for(from, to, true) && !fit.is_for(to, (0, 0), false));
                let (mut old, mut new) = (vec![1; to.0], vec![2; to.0]);
                for y in 0..to.1 {
                    before(&pixels, from, to, y, &mut old);
                    fit.line(&pixels, y, &mut new);
                    assert!(old == new, "{from:?} in {to:?}, line {y}");
                    // Those that need not be drawn a second time.
                    let above = if y > 0 { fit.line(&pixels, y - 1, &mut old); old == new } else { false };
                    assert!(!fit.repeats(y) || above);
                }
            }
        }
    }

    /// Or the two fields of a machine would change places.
    #[test]
    fn a_line_stays_in_its_field() {
        for (from, to) in [((720, 570), (720, 576)), ((720, 570), (720, 480)), ((720, 570), (720, 570)), ((640, 350), (720, 576)), ((720, 574), (720, 576))] {
            let fit = Fit::lines(from, to);
            assert!((0..to.1).all(|y| fit.rows[y] == BLACK || fit.rows[y] as usize % 2 == y % 2), "{from:?} in {to:?}");
        }
    }

    #[test]
    fn one_field_is_seen_whole() {
        for to in [(720, 285), (720, 288), (720, 240)] {
            let (one, both) = (Fit::lines((720, 285), to), Fit::field((720, 570), to));
            assert!(both.is_for((720, 570), to, false) && one.rows.iter().zip(&both.rows).all(|(a, b)| if *a == BLACK { *b == BLACK } else { 2 * a == *b }));
        }
    }

    #[test]
    fn the_same_pixels_as_plain() {
        for from in [(384, 272), (720, 285), (320, 240), (720, 288), (768, 576), (720, 576)] {
            let pixels: Vec<u32> = (0..from.0 * from.1).map(|i| i as u32).collect();
            for to in [(720, 480), (720, 576), (1280, 720)] {
                let fit = Fit::wide(from, to);
                let (mut old, mut new) = (vec![1; to.0], vec![2; to.0]);
                for y in 0..to.1 {
                    let line = |y: usize, out: &mut [u32]| out.copy_from_slice(&pixels[y * from.0..][..from.0]);
                    if from == to { line(y, &mut old) } else { crate::plain(from, to, y, &mut old, &mut [0; 768], line) }
                    fit.line(&pixels, y, &mut new);
                    assert!(old == new, "{from:?} on {to:?}, line {y}");
                }
            }
        }
    }
}
