//! Pictures of the Amiga (IFF ILBM): in bit planes, with a palette, with 64 colours of which half are darker ones (EHB), HAM6, HAM8 and 24 bits. Also
//! those of DeluxePaint on a PC (PBM). What a pixel looks like depends on the mode of the Amiga that is in the file.

use alloc::{vec, vec::Vec};

use crate::sink::Sink;
use crate::{DAMAGED, Fault, be16, be32};

/// Bits of a step.
const STEP: usize = 600_000;

mod mode {
    pub const HIRES: usize = 0x8000;
    pub const SUPER: usize = 0x20;
    pub const HAM: usize = 0x800;
    pub const HALF: usize = 0x80;
    pub const LACE: usize = 4;
}

#[derive(Clone)]
pub struct Iff {
    pub size: (usize, usize),
    pub pixel: (u8, u8),
    palette: Vec<[u8; 3]>,
    planes: usize,
    /// One plane more, which says what is seen: nobody asks for it here.
    mask: bool,
    packed: bool,
    ham: bool,
    /// Bytes instead of planes.
    bytes: bool,
    at: usize,
    y: usize,
    row: Vec<u8>,
    line: Vec<[u8; 3]>,
}

impl Iff {
    pub fn open(data: &[u8]) -> Result<Self, Fault> {
        // Of an animation the first picture.
        let start = if data.get(8..12) == Some(b"ANIM") { 12 } else { 0 };
        let kind = data.get(start + 8..start + 12).ok_or(DAMAGED)?;
        if !matches!(kind, b"ILBM" | b"PBM ") {
            return Err("an IFF file, but no picture");
        }
        let mut iff = Self {
            size: (0, 0), pixel: (1, 1), palette: Vec::new(), planes: 0, mask: false, packed: false, ham: false, bytes: kind == b"PBM ", at: 0, y: 0, row: Vec::new(), line: Vec::new(),
        };
        let (mut at, mut amiga) = (start + 12, 0);
        loop {
            let (name, len) = (data.get(at..at + 4).ok_or(DAMAGED)?, be32(data, at + 4));
            let part = data.get(at + 8..).ok_or(DAMAGED)?;
            match name {
                b"BMHD" => {
                    let head = part.first_chunk::<20>().ok_or(DAMAGED)?;
                    iff.size = (be16(head, 0), be16(head, 2));
                    (iff.planes, iff.mask, iff.packed) = (head[8] as usize, head[9] == 1, head[10] == 1);
                    if head[10] > 1 {
                        return Err("an IFF picture that is packed in a rare way");
                    }
                }
                b"CMAP" => iff.palette = part[..len.min(part.len()).min(768)].as_chunks::<3>().0.to_vec(),
                b"CAMG" => amiga = be32(part, 0),
                b"BODY" => {
                    iff.at = at + 8;
                    break;
                }
                _ => {}
            }
            at += 8 + len + len % 2;
        }
        if !matches!(iff.planes, 1..=8 | 24) || iff.bytes && iff.planes != 8 || iff.planes < 24 && iff.palette.is_empty() {
            return Err(DAMAGED);
        }
        // From the times of 4 bits a colour; the lower ones were left empty.
        if iff.palette.iter().flatten().all(|c| c & 15 == 0) {
            iff.palette.iter_mut().flatten().for_each(|c| *c |= *c >> 4);
        }
        iff.ham = amiga & mode::HAM != 0 && matches!(iff.planes, 6 | 8);
        if !iff.ham && iff.planes == 6 && (amiga & mode::HALF != 0 || iff.palette.len() <= 32) {
            iff.palette.resize(32, [0; 3]);
            iff.palette.extend_from_within(..);
            iff.palette[32..].iter_mut().flatten().for_each(|c| *c >>= 1);
        }
        let narrow = if amiga & mode::HIRES == 0 { 1 } else if amiga & mode::SUPER != 0 { 4 } else { 2 };
        iff.pixel = if amiga & mode::LACE != 0 { (2, narrow) } else { (1, narrow) };
        let row = if iff.bytes { iff.size.0.next_multiple_of(2) } else { iff.size.0.div_ceil(16) * 2 };
        iff.row = vec![0; row * if iff.bytes { 1 } else { iff.planes + iff.mask as usize }];
        iff.line = vec![[0; 3]; iff.size.0];
        Ok(iff)
    }

    pub fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        for _ in 0..STEP.div_ceil((self.size.0 + 50) * self.planes) {
            if self.y >= self.size.1 {
                return Ok(true);
            }
            self.unpack(data)?;
            self.colours();
            sink.row(self.y, &self.line);
            self.y += 1;
        }
        Ok(false)
    }

    /// The next line. A run may go on in the next plane, though it shouldn't.
    fn unpack(&mut self, data: &[u8]) -> Result<(), Fault> {
        let len = self.row.len();
        let mut done = 0;
        if !self.packed {
            self.row.copy_from_slice(data.get(self.at..self.at + len).ok_or(DAMAGED)?);
            self.at += len;
        }
        while self.packed && done < len {
            let n = *data.get(self.at).ok_or(DAMAGED)? as usize;
            self.at += 1;
            match n {
                0..128 => {
                    let from = data.get(self.at..self.at + n + 1).ok_or(DAMAGED)?;
                    let some = from.len().min(len - done);
                    self.row[done..done + some].copy_from_slice(&from[..some]);
                    (self.at, done) = (self.at + n + 1, done + some);
                }
                128 => {}
                _ => {
                    let some = (257 - n).min(len - done);
                    self.row[done..done + some].fill(*data.get(self.at).ok_or(DAMAGED)?);
                    (self.at, done) = (self.at + 1, done + some);
                }
            }
        }
        Ok(())
    }

    fn colours(&mut self) {
        let colour = |i: usize| self.palette.get(i).copied().unwrap_or_default();
        if self.bytes {
            self.line.iter_mut().zip(&self.row).for_each(|(to, v)| *to = colour(*v as usize));
            return;
        }
        let width = self.size.0.div_ceil(16) * 2;
        let low = self.planes - 2 * self.ham as usize;
        let mut held = colour(0);
        for (x, to) in self.line.iter_mut().enumerate() {
            let value = (0..self.planes).fold(0, |v, plane| v | (self.row[plane * width + x / 8] as usize >> (7 - x % 8) & 1) << plane);
            *to = if self.planes == 24 {
                [value as u8, (value >> 8) as u8, (value >> 16) as u8]
            } else if self.ham {
                let new = value & ((1 << low) - 1);
                // The lower bits are as the upper ones.
                let part = (new << (8 - low) | new >> (2 * low).saturating_sub(8)) as u8;
                match value >> low {
                    0 => held = colour(new),
                    1 => held[2] = part,
                    2 => held[0] = part,
                    _ => held[1] = part,
                }
                held
            } else {
                colour(value)
            };
        }
    }
}
