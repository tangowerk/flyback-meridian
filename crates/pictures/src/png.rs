//! PNG, all kinds of it. Of a picture in seven passes only the pixels that are wanted.

use alloc::{vec, vec::Vec};

use luneo_beam_zip::inflate::{Inflate, Source};

use crate::sink::Sink;
use crate::{DAMAGED, Fault, be16, be32};

/// Bytes of a step.
const STEP: usize = 60_000;
/// What shines through: neither black nor white letters vanish on it.
const GROUND: u32 = 0x50;

/// First column and line of each pass, and how far it is to the next ones.
const PASSES: [(usize, usize, usize, usize); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
const WHOLE: [(usize, usize, usize, usize); 1] = [(0, 0, 1, 1)];

pub struct Png {
    pub size: (usize, usize),
    bits: usize,
    kind: u8,
    passes: bool,
    palette: Vec<[u8; 3]>,
    /// Of the colours in the palette, or the one colour that isn't seen.
    clear: Vec<u8>,
    /// Where the packed data goes on, and the end of this piece.
    packed: (usize, usize),
    inflate: Inflate,
    pass: usize,
    y: usize,
    before: Vec<u8>,
    line: Vec<[u8; 3]>,
}

impl Png {
    pub fn open(data: &[u8]) -> Result<Self, Fault> {
        let head = data.get(16..29).filter(|_| data.get(12..16) == Some(b"IHDR")).ok_or(DAMAGED)?;
        let (bits, kind) = (head[8] as usize, head[9]);
        let right = match kind {
            0 => matches!(bits, 1 | 2 | 4 | 8 | 16),
            3 => matches!(bits, 1 | 2 | 4 | 8),
            2 | 4 | 6 => matches!(bits, 8 | 16),
            _ => false,
        };
        if !right || head[12] > 1 {
            return Err(DAMAGED);
        }
        let mut png = Self {
            size: (be32(head, 0), be32(head, 4)), bits, kind, passes: head[12] == 1, palette: Vec::new(), clear: Vec::new(), packed: (0, 0), inflate: Inflate::new(),
            pass: 0, y: 0, before: Vec::new(), line: Vec::new(),
        };
        let mut at = 33;
        loop {
            let (len, name) = (be32(data, at), data.get(at + 4..at + 8).ok_or(DAMAGED)?);
            let part = at + 8;
            match name {
                b"IDAT" => {
                    png.packed = (part, part + len);
                    break;
                }
                b"PLTE" => png.palette = data.get(part..part + len).ok_or(DAMAGED)?.as_chunks().0.iter().take(256).copied().collect(),
                b"tRNS" => png.clear = data.get(part..part + len.min(256)).ok_or(DAMAGED)?.to_vec(),
                _ => {}
            }
            at = part + len + 4;
        }
        if kind == 3 && png.palette.is_empty() {
            return Err(DAMAGED);
        }
        Ok(png)
    }

    pub fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        let channels = [1, 0, 3, 1, 2, 0, 4][self.kind as usize];
        let far = (self.bits * channels).div_ceil(8);
        let passes: &[_] = if self.passes { &PASSES } else { &WHOLE };
        let mut work = 0;
        while work < STEP {
            let Some(&(left, top, right, down)) = passes.get(self.pass) else { return Ok(true) };
            let (width, height) = (self.size.0.saturating_sub(left).div_ceil(right), self.size.1.saturating_sub(top).div_ceil(down));
            if width == 0 || self.y >= height {
                (self.pass, self.y) = (self.pass + 1, 0);
                continue;
            }
            let bytes = (width * self.bits * channels).div_ceil(8);
            if self.y == 0 {
                self.before = vec![0; bytes];
                self.line = vec![[0; 3]; width];
            }
            let mut source = Source { data, at: self.packed.0, end: self.packed.1 };
            let row = self.inflate.take(bytes + 1, &mut source).map_err(|_| DAMAGED)?;
            self.packed = (source.at, source.end);
            unfilter(row, &mut self.before, far)?;
            self.colours(width);
            if self.passes { sink.pick(top + self.y * down, left, right, &self.line) } else { sink.row(self.y, &self.line) }
            self.y += 1;
            work += bytes + width + 100;
        }
        Ok(false)
    }

    /// From `before` to `line`.
    fn colours(&mut self, width: usize) {
        let (row, bits) = (&self.before, self.bits);
        let over = |c: u8, alpha: u8| ((c as u32 * alpha as u32 + GROUND * (255 - alpha as u32) + 127) / 255) as u8;
        // Of 16 bits the upper ones.
        let step = bits / 8;
        let clear = |i: usize| be16(&self.clear, i * 2);
        let whole = |p: &[u8], i: usize| if step == 2 { be16(p, i * 2) } else { p[i] as usize };
        match self.kind {
            0 if bits < 8 => {
                let most = (1 << bits) - 1;
                let hidden = (self.clear.len() >= 2).then(|| clear(0));
                (0..width).zip(&mut self.line).for_each(|(x, to)| {
                    let v = some(row, bits, x);
                    *to = [if Some(v) == hidden { GROUND as u8 } else { (v * 255 / most) as u8 }; 3];
                });
            }
            0 => {
                let hidden = (self.clear.len() >= 2).then(|| clear(0));
                row.chunks_exact(step).zip(&mut self.line).for_each(|(p, to)| *to = [if hidden.is_some_and(|h| whole(p, 0) == h) { GROUND as u8 } else { p[0] }; 3]);
            }
            2 => {
                let hidden = (self.clear.len() >= 6).then(|| [clear(0), clear(1), clear(2)]);
                row.chunks_exact(3 * step).zip(&mut self.line).for_each(|(p, to)| {
                    *to = [p[0], p[step], p[2 * step]];
                    if hidden.is_some_and(|h| (0..3).all(|i| whole(p, i) == h[i])) {
                        *to = [GROUND as u8; 3];
                    }
                });
            }
            3 => {
                let mut colours = [[0; 3]; 256];
                for (i, (to, c)) in colours.iter_mut().zip(&self.palette).enumerate() {
                    *to = c.map(|c| over(c, self.clear.get(i).copied().unwrap_or(255)));
                }
                (0..width).zip(&mut self.line).for_each(|(x, to)| *to = colours[some(row, bits, x) & 255]);
            }
            4 => row.chunks_exact(2 * step).zip(&mut self.line).for_each(|(p, to)| *to = [over(p[0], p[step]); 3]),
            _ => row.chunks_exact(4 * step).zip(&mut self.line).for_each(|(p, to)| *to = [0, step, 2 * step].map(|i| over(p[i], p[3 * step]))),
        }
    }
}

/// Pixel `x` of a line with `bits` for each, 8 at most.
pub(crate) fn some(row: &[u8], bits: usize, x: usize) -> usize {
    let byte = row.get(x * bits / 8).copied().unwrap_or(0) as usize;
    byte >> (8 - bits - x * bits % 8) & ((1 << bits) - 1)
}

/// `row` begins with the kind of filter; `line` is the one above, and then this one.
fn unfilter(row: &[u8], line: &mut [u8], far: usize) -> Result<(), Fault> {
    let (kind, row) = row.split_first().ok_or(DAMAGED)?;
    match kind {
        0 => line.copy_from_slice(row),
        1 => {
            for i in 0..line.len() {
                line[i] = row[i].wrapping_add(if i >= far { line[i - far] } else { 0 });
            }
        }
        2 => line.iter_mut().zip(row).for_each(|(to, v)| *to = to.wrapping_add(*v)),
        3 => {
            for i in 0..line.len() {
                let left = if i >= far { line[i - far] as u32 } else { 0 };
                line[i] = row[i].wrapping_add(((left + line[i] as u32) / 2) as u8);
            }
        }
        4 => {
            // Left and above it, for each byte of a pixel.
            let (mut left, mut corner) = ([0i32; 8], [0i32; 8]);
            for (to, row) in line.chunks_mut(far).zip(row.chunks(far)) {
                for (((to, v), left), corner) in to.iter_mut().zip(row).zip(&mut left).zip(&mut corner) {
                    let (a, b, c) = (*left, *to as i32, *corner);
                    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                    let guess = if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c };
                    *corner = b;
                    *to = v.wrapping_add(guess as u8);
                    *left = *to as i32;
                }
            }
        }
        _ => return Err(DAMAGED),
    }
    Ok(())
}
