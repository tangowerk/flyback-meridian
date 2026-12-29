//! Pictures without a loss, against the one before: what didn't change is skipped, the rest is packed as QOI packs pixels (qoiformat.org).
//! It has to be quick rather than small: 50 or 60 of them come in a second, and one core does it beside everything else.
//!
//! In QOI's words 0xFF announces an alpha value, which there is none of here: it is followed by a number (u16) of pixels that are the same as
//! before.

use alloc::vec::Vec;

const LONGEST_RUN: u32 = 62;
const LONGEST_SKIP: u32 = 0xFFFF;
/// Looked at together: a few vector instructions.
const GROUP: usize = 16;
const SAME: u8 = 0xFF;
const FULL: u8 = 0xFE;
const COLOURS: u32 = 0xFF_FFFF;
/// Not a pixel: they have nothing in the upper byte.
const NONE: u32 = u32::MAX;

fn hash(p: u32) -> usize {
    let [b, g, r, _] = p.to_le_bytes();
    // As QOI does with an alpha of 255.
    (r as usize * 3 + g as usize * 5 + b as usize * 7 + 255 * 11) % 64
}

/// For one picture.
pub struct Packer {
    seen: [u32; 64],
    last: u32,
    run: u32,
    same: u32,
}

impl Default for Packer {
    fn default() -> Self {
        Self { seen: [NONE; 64], last: 0, run: 0, same: 0 }
    }
}

impl Packer {
    /// The next line, 0xRRGGBB, and the same one of the picture before, which becomes this one.
    pub fn line(&mut self, pixels: &[u32], before: &mut [u32], out: &mut Vec<u8>) {
        assert_eq!(pixels.len(), before.len());
        let (groups, rest) = pixels.as_chunks::<GROUP>();
        let (groups_before, rest_before) = before.as_chunks_mut::<GROUP>();
        for (now, before) in groups.iter().zip(groups_before) {
            let now: [u32; GROUP] = core::array::from_fn(|i| now[i] & COLOURS);
            let differs = now.iter().zip(before.iter()).fold(0, |all, (a, b)| all | (a ^ b));
            if differs == 0 {
                self.skip(GROUP as u32, out);
                continue;
            }
            *before = now;
            if self.same == 0 && now.iter().fold(0, |all, p| all | (p ^ self.last)) == 0 && self.run + GROUP as u32 <= LONGEST_RUN {
                self.run += GROUP as u32;
                if self.run == LONGEST_RUN {
                    self.end_run(out);
                }
                continue;
            }
            self.pixels(&now, out);
        }
        if !rest.is_empty() {
            let mut now = [0; GROUP];
            let now = &mut now[..rest.len()];
            now.iter_mut().zip(rest).for_each(|(to, p)| *to = p & COLOURS);
            if now == rest_before {
                self.skip(rest.len() as u32, out);
            } else {
                rest_before.copy_from_slice(now);
                self.pixels(now, out);
            }
        }
    }

    fn skip(&mut self, count: u32, out: &mut Vec<u8>) {
        self.end_run(out);
        if self.same + count > LONGEST_SKIP {
            self.end_skip(out);
        }
        self.same += count;
    }

    fn pixels(&mut self, pixels: &[u32], out: &mut Vec<u8>) {
        self.end_skip(out);
        for &p in pixels {
            if p == self.last {
                self.run += 1;
                if self.run == LONGEST_RUN {
                    self.end_run(out);
                }
                continue;
            }
            self.end_run(out);
            let last = core::mem::replace(&mut self.last, p);
            let place = &mut self.seen[hash(p)];
            if *place == p {
                out.push(hash(p) as u8);
                continue;
            }
            *place = p;
            let ([b, g, r, _], [lb, lg, lr, _]) = (p.to_le_bytes(), last.to_le_bytes());
            let (dr, dg, db) = (r.wrapping_sub(lr) as i8, g.wrapping_sub(lg) as i8, b.wrapping_sub(lb) as i8);
            let (rg, bg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
            if [dr, dg, db].iter().all(|d| (-2..2).contains(d)) {
                out.push(0x40 | ((dr + 2) as u8) << 4 | ((dg + 2) as u8) << 2 | (db + 2) as u8);
            } else if (-32..32).contains(&dg) && (-8..8).contains(&rg) && (-8..8).contains(&bg) {
                out.extend([0x80 | (dg + 32) as u8, ((rg + 8) as u8) << 4 | (bg + 8) as u8]);
            } else {
                out.extend([FULL, r, g, b]);
            }
        }
    }

    fn end_run(&mut self, out: &mut Vec<u8>) {
        if self.run > 0 {
            out.push(0xC0 | (self.run - 1) as u8);
            self.run = 0;
        }
    }

    fn end_skip(&mut self, out: &mut Vec<u8>) {
        if self.same > 0 {
            let [a, b] = (self.same as u16).to_le_bytes();
            out.extend([SAME, a, b]);
            self.same = 0;
        }
    }

    /// After the last line that belongs to an event: everything so far is in `out`.
    pub fn flush(&mut self, out: &mut Vec<u8>) {
        self.end_run(out);
        self.end_skip(out);
    }
}

/// The other side, for one picture.
pub struct Unpacker {
    seen: [u32; 64],
    last: u32,
}

impl Default for Unpacker {
    fn default() -> Self {
        Self { seen: [NONE; 64], last: 0 }
    }
}

impl Unpacker {
    /// Changes these pixels into the ones of the next picture. False: it isn't for exactly so many, or damaged.
    #[must_use]
    pub fn unpack<'a>(&mut self, data: &[u8], mut pixels: impl ExactSizeIterator<Item = &'a mut u32>) -> bool {
        let mut bytes = data.iter().copied();
        while let Some(first) = bytes.next() {
            let mut next = || bytes.next();
            let [b, g, r, _] = self.last.to_le_bytes();
            let add = |v: u8, d: u8, less: u8| v.wrapping_add(d).wrapping_sub(less);
            let pixel = match first {
                SAME => {
                    let (Some(a), Some(b)) = (next(), next()) else { return false };
                    let count = u16::from_le_bytes([a, b]) as usize;
                    if count == 0 || pixels.len() < count {
                        return false;
                    }
                    pixels.nth(count - 1);
                    continue;
                }
                FULL => {
                    let (Some(r), Some(g), Some(b)) = (next(), next(), next()) else { return false };
                    u32::from_be_bytes([0, r, g, b])
                }
                0xC0.. => {
                    let count = (first & 63) as usize + 1;
                    if pixels.len() < count {
                        return false;
                    }
                    pixels.by_ref().take(count).for_each(|p| *p = self.last);
                    continue;
                }
                0x80.. => {
                    let Some(rest) = next() else { return false };
                    let dg = (first & 63).wrapping_sub(32);
                    u32::from_be_bytes([0, add(r, dg, 8).wrapping_add(rest >> 4), g.wrapping_add(dg), add(b, dg, 8).wrapping_add(rest & 15)])
                }
                0x40.. => u32::from_be_bytes([0, add(r, first >> 4 & 3, 2), add(g, first >> 2 & 3, 2), add(b, first & 3, 2)]),
                place => match self.seen[place as usize] {
                    NONE => return false,
                    p => p,
                },
            };
            let Some(to) = pixels.next() else { return false };
            (*to, self.last) = (pixel, pixel);
            self.seen[hash(pixel)] = pixel;
        }
        pixels.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    pub fn noise(seed: u32) -> impl FnMut(u32) -> u32 {
        let mut n = seed;
        move |mask| {
            n = n.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 0x55;
            n & mask
        }
    }

    /// Packs pictures one after the other, some lines at a time, and returns their sizes.
    fn there_and_back(pictures: &[Vec<u32>], width: usize) -> Vec<usize> {
        let mut before = vec![0; pictures[0].len()];
        let mut there = before.clone();
        pictures.iter().map(|picture| {
            let (mut packer, mut unpacker, mut size) = (Packer::default(), Unpacker::default(), 0);
            for (part, (before, there)) in picture.chunks(width * 5).zip(before.chunks_mut(width * 5).zip(there.chunks_mut(width * 5))) {
                let mut data = Vec::new();
                part.chunks(width).zip(before.chunks_mut(width)).for_each(|(line, before)| packer.line(line, before, &mut data));
                packer.flush(&mut data);
                assert!(unpacker.unpack(&data, there.iter_mut()));
                size += data.len();
            }
            assert!(there.iter().zip(picture).all(|(a, b)| *a == b & COLOURS) && before == there);
            size
        }).collect()
    }

    #[test]
    fn nothing_is_lost() {
        let mut noise = noise(1);
        for width in [16, 256, 403, 720, 7] {
            let count = width * 60;
            let mut all: Vec<Vec<u32>> = vec![
                (0..count).map(|_| noise(!0)).collect(),
                (0..count).map(|_| noise(0x03_0303)).collect(),
                (0..count).map(|_| 0x80_8080 + noise(0x0F_0F0F)).collect(),
                (0..count).map(|i| if noise(63) == 0 { 0 } else { i as u32 / 100 * 0x01_0203 }).collect(),
                (0..count).map(|_| [0, 0xFF_FFFF, 0x12_3456][noise(3) as usize % 3]).collect(),
                vec![0x10_2030; count],
            ];
            // Then a few pixels at a time.
            for _ in 0..20 {
                let mut next = all.last().unwrap().clone();
                (0..noise(15)).for_each(|_| next[noise(!0) as usize % count] = noise(0xFF_FFFF));
                all.push(next);
            }
            there_and_back(&all, width);
        }
    }

    #[test]
    fn what_stays_costs_nothing() {
        let mut noise = noise(3);
        let picture: Vec<u32> = (0..720 * 575).map(|_| noise(0xFF_FFFF)).collect();
        let mut other = picture.clone();
        other[720 * 100 + 300] ^= 1;
        let sizes = there_and_back(&[picture.clone(), picture, other, vec![0; 720 * 575]], 720);
        // 115 parts, each with one or two words.
        assert!(sizes[0] > 720 * 575 * 3 && sizes[1] <= 115 * 3 && sizes[2] < 115 * 3 + 80 && sizes[3] < 9000, "{sizes:?}");
    }

    #[test]
    fn nonsense_ends() {
        let unpack = |data: &[u8], count| Unpacker::default().unpack(data, vec![0; count].iter_mut());
        assert!(unpack(&[], 0) && unpack(&[SAME, 3, 0], 3) && unpack(&[0xC2], 3));
        for (bad, count) in [(&[][..], 1), (&[SAME, 3, 0], 2), (&[SAME, 3, 0], 4), (&[SAME, 0, 0], 0), (&[SAME, 1], 1), (&[0xC2], 2), (&[0xC2, 0], 4), (&[FULL, 1, 2], 1), (&[0x80], 1), (&[5], 1), (&[0x6A, 0x6A], 1)] {
            assert!(!unpack(bad, count), "{bad:?}");
        }
        let mut noise = noise(9);
        for _ in 0..20_000 {
            let data: Vec<u8> = (0..noise(63)).map(|_| noise(255) as u8).collect();
            unpack(&data, noise(255) as usize);
        }
    }
}
