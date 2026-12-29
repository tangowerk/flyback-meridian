//! BMP as Windows and scanners write it, not packed.

use alloc::{vec, vec::Vec};

use crate::sink::Sink;
use crate::{DAMAGED, Fault, le16, le32, png::some};

/// Pixels of a step.
const STEP: usize = 200_000;

#[derive(Clone)]
pub struct Bmp {
    pub size: (usize, usize),
    bits: usize,
    /// Of red, green and blue in a pixel of 16 or 32 bits.
    masks: [u32; 3],
    palette: Vec<[u8; 3]>,
    pixels: usize,
    /// The first line is the lowest.
    up: bool,
    /// Its end is missing.
    pub cut: bool,
    y: usize,
    line: Vec<[u8; 3]>,
}

impl Bmp {
    pub fn open(data: &[u8]) -> Result<Self, Fault> {
        let head = le32(data, 14);
        if head < 40 || data.len() < 14 + head {
            return Err(DAMAGED);
        }
        let (width, height, bits, packed) = (le32(data, 18), le32(data, 22) as u32 as i32, le16(data, 28), le32(data, 30));
        if width > crate::LARGEST {
            return Err(DAMAGED);
        }
        let masks = match (bits, packed) {
            (1 | 4 | 8 | 24, 0) => [0; 3],
            (16, 0) => [0x7C00, 0x3E0, 0x1F],
            (32, 0) => [0xFF_0000, 0xFF00, 0xFF],
            (16 | 32, 3 | 6) => [54, 58, 62].map(|at| le32(data, at) as u32),
            (_, 1 | 2) => return Err("a packed BMP, which isn't supported"),
            _ => return Err(DAMAGED),
        };
        let palette = if bits <= 8 { data[14 + head..].as_chunks::<4>().0.iter().take(1 << bits).map(|c| [c[2], c[1], c[0]]).collect() } else { Vec::new() };
        Ok(Self { size: (width, height.unsigned_abs() as usize), bits, masks, palette, pixels: le32(data, 10), up: height > 0, cut: false, y: 0, line: vec![[0; 3]; width] })
    }

    pub fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        let (width, height) = self.size;
        let bytes = (width * self.bits).div_ceil(32) * 4;
        for _ in 0..STEP.div_ceil(width + 50) {
            if self.y >= height {
                return Ok(true);
            }
            let from = self.pixels + if self.up { height - 1 - self.y } else { self.y } * bytes;
            // Of one that was cut off there is only the lower part.
            if let Some(row) = data.get(from..from + bytes) {
                match self.bits {
                    24 => self.line.iter_mut().zip(row.as_chunks::<3>().0).for_each(|(to, p)| *to = [p[2], p[1], p[0]]),
                    16 => self.line.iter_mut().zip(row.as_chunks::<2>().0).for_each(|(to, p)| *to = self.masks.map(|m| part(u16::from_le_bytes(*p) as u32, m))),
                    32 => self.line.iter_mut().zip(row.as_chunks::<4>().0).for_each(|(to, p)| *to = self.masks.map(|m| part(u32::from_le_bytes(*p), m))),
                    bits => self.line.iter_mut().enumerate().for_each(|(x, to)| *to = self.palette.get(some(row, bits, x)).copied().unwrap_or_default()),
                }
                sink.row(self.y, &self.line);
            } else if self.up {
                self.cut = true;
            } else {
                return Err(DAMAGED);
            }
            self.y += 1;
        }
        Ok(false)
    }
}

fn part(pixel: u32, mask: u32) -> u8 {
    let most = (mask >> mask.trailing_zeros().min(31)) as u64;
    ((pixel & mask) as u64 >> mask.trailing_zeros().min(31)).saturating_mul(255).checked_div(most).unwrap_or(0) as u8
}
