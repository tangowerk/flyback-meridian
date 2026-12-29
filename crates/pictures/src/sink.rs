//! Takes the lines of a picture as they come out of the file, and keeps what is wanted: turned, and with the average of some pixels as one.

use alloc::{vec, vec::Vec};

#[derive(Clone)]
pub struct Sink {
    /// Of the lines that come.
    size: (usize, usize),
    /// So many pixels, in both directions, become one.
    by: usize,
    turn: u8,
    /// Sums of squares, as light adds up, not its numbers.
    sums: Vec<[u32; 3]>,
    line: Vec<[u8; 3]>,
    pub pixels: Vec<[u8; 3]>,
    /// Something was written.
    pub any: bool,
}

impl Sink {
    pub fn new(size: (usize, usize), by: usize, turn: u8) -> Self {
        let out = (size.0.div_ceil(by), size.1.div_ceil(by));
        let line = if by > 1 { out.0 } else { 0 };
        Self { size, by, turn, sums: vec![[0; 3]; line], line: vec![[0; 3]; line], pixels: vec![[0; 3]; out.0 * out.1], any: false }
    }

    /// Of what is in `pixels`.
    pub fn turned(&self) -> (usize, usize) {
        let (w, h) = (self.size.0.div_ceil(self.by), self.size.1.div_ceil(self.by));
        if self.turn > 4 { (h, w) } else { (w, h) }
    }

    /// Where the first pixel is, and how far it is to the next one and to the next line.
    fn way(&self) -> (isize, isize, isize) {
        let (w, h) = (self.size.0.div_ceil(self.by) as isize, self.size.1.div_ceil(self.by) as isize);
        match self.turn {
            2 => (w - 1, -1, w),
            3 => (w * h - 1, -1, -w),
            4 => (w * (h - 1), 1, -w),
            5 => (0, h, 1),
            6 => (h - 1, h, -1),
            7 => (w * h - 1, -h, -1),
            8 => (h * (w - 1), -h, 1),
            _ => (0, 1, w),
        }
    }

    /// The whole line `y`; one after the other, from the top.
    pub fn row(&mut self, y: usize, line: &[[u8; 3]]) {
        if y >= self.size.1 {
            return;
        }
        self.any = true;
        if self.by == 1 {
            return self.put(y, line);
        }
        for (sum, some) in self.sums.iter_mut().zip(line.chunks(self.by)) {
            for p in some {
                (0..3).for_each(|i| sum[i] += p[i] as u32 * p[i] as u32);
            }
        }
        let rows = y % self.by + 1;
        if rows == self.by || y + 1 == self.size.1 {
            let mut made = core::mem::take(&mut self.line);
            for (x, (to, sum)) in made.iter_mut().zip(&mut self.sums).enumerate() {
                let count = (rows * self.by.min(self.size.0 - x * self.by)) as u32;
                *to = sum.map(|s| ((s + count / 2) / count).isqrt() as u8);
                *sum = [0; 3];
            }
            self.put(y / self.by, &made);
            self.line = made;
        }
    }

    fn put(&mut self, y: usize, line: &[[u8; 3]]) {
        let (first, right, down) = self.way();
        let width = self.size.0.div_ceil(self.by);
        let start = (first + y as isize * down) as usize;
        if right == 1 {
            if let Some(to) = self.pixels.get_mut(start..start + width) {
                to.iter_mut().zip(line).for_each(|(to, p)| *to = *p);
            }
            return;
        }
        let mut at = start as isize;
        for p in line.iter().take(width) {
            if let Some(to) = self.pixels.get_mut(at as usize) {
                *to = *p;
            }
            at += right;
        }
    }

    /// For files whose lines come in another order: pixels of line `y` from `x` on, every `step`th. Of some that become one the first counts.
    pub fn pick(&mut self, y: usize, x: usize, step: usize, line: &[[u8; 3]]) {
        if y >= self.size.1 || !y.is_multiple_of(self.by) {
            return;
        }
        self.any = true;
        let (first, right, down) = self.way();
        let start = first + (y / self.by) as isize * down;
        for (x, p) in (x..self.size.0).step_by(step).zip(line) {
            if x.is_multiple_of(self.by) && let Some(to) = self.pixels.get_mut((start + (x / self.by) as isize * right) as usize) {
                *to = *p;
            }
        }
    }
}
