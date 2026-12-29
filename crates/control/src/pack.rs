//! Pictures on their way to the PC, line by line and without a loss: the pixels as QOI has them (qoiformat.org), without its head and end.
//! Quick, needs no memory to speak of, and makes little of large areas of one colour.

use alloc::vec::Vec;

const LONGEST_RUN: u32 = 62;

fn hash(p: u32) -> usize {
    let [b, g, r, _] = p.to_le_bytes();
    // Alpha is always 255 there.
    (r as usize * 3 + g as usize * 5 + b as usize * 7 + 255 * 11) % 64
}

pub struct Packer {
    seen: [u32; 64],
    last: u32,
    run: u32,
    pub out: Vec<u8>,
}

/// No pixel: those have nothing in the upper byte.
const NONE: u32 = u32::MAX;

impl Default for Packer {
    fn default() -> Self {
        Self { seen: [NONE; 64], last: 0, run: 0, out: Vec::new() }
    }
}

impl Packer {
    /// 0xRRGGBB
    pub fn line(&mut self, pixels: &[u32]) {
        for p in pixels {
            let p = p & 0xFF_FFFF;
            if p == self.last {
                self.run += 1;
                if self.run == LONGEST_RUN {
                    self.end_run();
                }
                continue;
            }
            self.end_run();
            let last = core::mem::replace(&mut self.last, p);
            let place = &mut self.seen[hash(p)];
            if *place == p {
                self.out.push(hash(p) as u8);
                continue;
            }
            *place = p;
            let ([b, g, r, _], [lb, lg, lr, _]) = (p.to_le_bytes(), last.to_le_bytes());
            let (dr, dg, db) = (r.wrapping_sub(lr) as i8, g.wrapping_sub(lg) as i8, b.wrapping_sub(lb) as i8);
            let (rg, bg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
            if [dr, dg, db].iter().all(|d| (-2..2).contains(d)) {
                self.out.push(0x40 | ((dr + 2) as u8) << 4 | ((dg + 2) as u8) << 2 | (db + 2) as u8);
            } else if (-32..32).contains(&dg) && (-8..8).contains(&rg) && (-8..8).contains(&bg) {
                self.out.extend([0x80 | (dg + 32) as u8, ((rg + 8) as u8) << 4 | (bg + 8) as u8]);
            } else {
                self.out.extend([0xFE, r, g, b]);
            }
        }
    }

    fn end_run(&mut self) {
        if self.run > 0 {
            self.out.push(0xC0 | (self.run - 1) as u8);
            self.run = 0;
        }
    }

    pub fn done(mut self) -> Vec<u8> {
        self.end_run();
        self.out
    }
}

/// `count` pixels as 0xRRGGBB; `None`: it was damaged.
pub fn unpack(data: &[u8], count: usize) -> Option<Vec<u32>> {
    let (mut seen, mut last) = ([0u32; 64], 0u32);
    let mut out = Vec::with_capacity(count);
    let mut bytes = data.iter().copied();
    while out.len() < count {
        let first = bytes.next()?;
        let [b, g, r, _] = last.to_le_bytes();
        let add = |v: u8, d: u8, less: u8| v.wrapping_add(d).wrapping_sub(less);
        match first {
            0xFE => last = u32::from_be_bytes([0, bytes.next()?, bytes.next()?, bytes.next()?]),
            0xFF => return None,
            0xC0.. => {
                let run = (first & 63) as usize + 1;
                if out.len() + run > count {
                    return None;
                }
                out.resize(out.len() + run, last);
                continue;
            }
            0x80.. => {
                let (green, rest) = (first & 63, bytes.next()?);
                let dg = green.wrapping_sub(32);
                last = u32::from_be_bytes([0, add(r, dg, 8).wrapping_add(rest >> 4), g.wrapping_add(dg), add(b, dg, 8).wrapping_add(rest & 15)]);
            }
            0x40.. => last = u32::from_be_bytes([0, add(r, first >> 4 & 3, 2), add(g, first >> 2 & 3, 2), add(b, first & 3, 2)]),
            place => last = seen[place as usize],
        }
        seen[hash(last)] = last;
        out.push(last);
    }
    bytes.next().is_none().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(pixels: &[u32], width: usize) -> usize {
        let mut p = Packer::default();
        pixels.chunks(width).for_each(|line| p.line(line));
        let data = p.done();
        assert_eq!(unpack(&data, pixels.len()).as_deref(), Some(pixels));
        assert_eq!(unpack(&data[..data.len() - 1], pixels.len()), None);
        data.len()
    }

    #[test]
    fn nothing_is_lost() {
        let mut n = 1u32;
        let mut noise = |mask| {
            n = n.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 0x55;
            n & mask
        };
        let all: [Vec<u32>; 5] = [
            (0..20_000).map(|_| noise(0xFF_FFFF)).collect(),
            (0..20_000).map(|_| noise(0x03_0303)).collect(),
            (0..20_000).map(|_| 0x80_8080 + noise(0x0F_0F0F)).collect(),
            (0..20_000).map(|i| if noise(63) == 0 { 0 } else { i / 100 * 0x01_0203 }).collect(),
            (0..20_000).map(|_| [0, 0xFF_FFFF, 0x12_3456][noise(3) as usize % 3]).collect(),
        ];
        for pixels in &all {
            there_and_back(pixels, 77);
        }
        assert!(there_and_back(&[0x10_2030; 100_000], 320) < 2000);
        there_and_back(&[0], 1);
    }

    #[test]
    fn nonsense_ends() {
        assert_eq!(unpack(&[0xFF; 9], 3), None);
        assert_eq!(unpack(&[0xFD], 3), None);
        assert_eq!(unpack(&[0xC2, 0], 3), None);
    }
}
