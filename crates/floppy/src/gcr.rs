//! GCR as the drives of Commodore write it: five cells for four bits, and ten ones or more where something begins.

use crate::{flux::Bits, format::Sector};
use alloc::vec::Vec;

/// Sectors of a track and cells in a turn, for the outermost tracks first: 16 MHz divided by 13, 14, 15 and 16, four times as long, at 300 turns in a minute.
pub(crate) const ZONES: [(u8, u32); 4] = [(21, 61_538), (19, 57_142), (18, 53_333), (17, 50_000)];

/// `cylinder`: from 0. Commodore's tracks begin with 1.
pub(crate) fn zone(cylinder: u8) -> usize {
    match cylinder {
        0..17 => 0,
        17..24 => 1,
        24..30 => 2,
        _ => 3,
    }
}

const CODES: [u8; 16] = [0x0A, 0x0B, 0x12, 0x13, 0x0E, 0x0F, 0x16, 0x17, 0x09, 0x19, 0x1A, 0x1B, 0x0D, 0x1D, 0x1E, 0x15];
const HEADER: u8 = 8;
const DATA: u8 = 7;
/// Between header and data, and behind a sector at least.
const SHORT_GAP: usize = 9;
const FILL: u32 = 0x55;
const SIZE: usize = 256;
/// Ones that the drive takes for a beginning.
const SYNC: usize = 10;

/// `None`: no such code.
fn byte(bits: &Bits, at: usize) -> Option<u8> {
    let half = |at| CODES.iter().position(|c| u32::from(*c) == bits.word(at, 5)).map(|n| n as u8);
    Some(half(at)? << 4 | half(at + 5)?)
}

/// Where the first cell behind each row of ones is.
pub(crate) fn beginnings(bits: &Bits) -> Vec<usize> {
    let (mut ones, mut found) = (0, Vec::new());
    for at in 0..bits.len {
        if bits.get(at) {
            ones += 1;
        } else if core::mem::take(&mut ones) >= SYNC {
            found.push(at);
        }
    }
    found
}

pub(crate) fn find(bits: &Bits) -> Vec<Sector> {
    /// In cells: so far behind a header its data begin at most.
    const NEAR: usize = 1000;
    let xor = |all: &[u8]| all.iter().fold(0, |x, b| x ^ b);
    let (mut found, mut header) = (Vec::new(), None::<(usize, [u8; 4])>);
    let alone = |(at, [number, track, id2, id1]): (usize, [u8; 4])| Sector { cylinder: track - 1, head: 0, number, size: SIZE as u16, data: Vec::new(), good: false, id: [id1, id2], span: at.saturating_sub(40)..at + 80 };
    for at in beginnings(bits) {
        match byte(bits, at) {
            Some(HEADER) => {
                found.extend(header.take().map(alone));
                let all: Option<Vec<u8>> = (1..6).map(|i| byte(bits, at + 10 * i)).collect();
                header = all.filter(|h| xor(h) == 0 && (1..=42).contains(&h[2])).map(|h| (at, [h[1], h[2], h[3], h[4]]));
            }
            Some(DATA) => {
                let Some(before) = header.take() else { continue };
                if at - before.0 >= NEAR || at + 10 * (SIZE + 2) > bits.len {
                    found.push(alone(before));
                    continue;
                }
                let (from, [number, track, id2, id1]) = before;
                let mut good = true;
                let mut data: Vec<u8> = (1..SIZE + 2).map(|i| byte(bits, at + 10 * i).unwrap_or_else(|| {
                    good = false;
                    0
                })).collect();
                good &= xor(&data) == 0;
                data.pop();
                found.push(Sector { cylinder: track - 1, head: 0, number, size: SIZE as u16, data, good, id: [id1, id2], span: from.saturating_sub(40)..at + 10 * (SIZE + 2) });
            }
            _ => (),
        }
    }
    found.extend(header.map(alone));
    found
}

fn put(bits: &mut Bits, all: &[u8]) {
    for b in all {
        [b >> 4, b & 15].iter().for_each(|half| bits.add(CODES[usize::from(*half)].into(), 5));
    }
}

fn fill(bits: &mut Bits, n: usize) {
    (0..n).for_each(|_| bits.add(FILL, 8));
}

/// A track as the 1541 formats it, with the room that is left shared out behind the sectors.
pub(crate) fn track(cells: usize, cylinder: u8, sectors: &[&[u8]], [id1, id2]: [u8; 2]) -> Bits {
    const SYNC_CELLS: usize = 40;
    let each = 2 * SYNC_CELLS + 10 * (8 + 4 + SIZE) + SHORT_GAP * 8;
    let gap = (cells / 8).saturating_sub(each * sectors.len() / 8) / (sectors.len() + 1);
    let mut bits = Bits::default();
    fill(&mut bits, gap.min(40));
    for (data, number) in sectors.iter().zip(0u8..) {
        let track = cylinder + 1;
        bits.add(u32::MAX, 32);
        bits.add(u32::MAX, 8);
        put(&mut bits, &[HEADER, number ^ track ^ id2 ^ id1, number, track, id2, id1, 0x0F, 0x0F]);
        fill(&mut bits, SHORT_GAP);
        bits.add(u32::MAX, 32);
        bits.add(u32::MAX, 8);
        put(&mut bits, &[DATA]);
        put(&mut bits, data);
        put(&mut bits, &[data.iter().fold(0, |x, b| x ^ b), 0, 0]);
        fill(&mut bits, gap.min(40));
    }
    while bits.len + 8 <= cells {
        bits.add(FILL, 8);
    }
    while bits.len < cells {
        bits.push(bits.len % 2 == 1);
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn every_track_of_a_1541_fits_and_comes_back() {
        for cylinder in [0, 16, 17, 23, 24, 29, 30, 39] {
            let (sectors, cells) = ZONES[zone(cylinder)];
            let data: Vec<Vec<u8>> = (0..sectors).map(|s| (0..SIZE).map(|i| (i * 7) as u8 ^ s ^ cylinder).collect()).collect();
            let bits = track(cells as usize, cylinder, &data.iter().map(|d| &d[..]).collect::<Vec<_>>(), *b"AB");
            assert_eq!(bits.len, cells as usize);
            let found = find(&bits);
            assert_eq!(found.len(), sectors.into());
            assert!(found.iter().zip(&data).zip(0..).all(|((f, d), n)| f.good && f.data == *d && (f.number, f.cylinder, f.id) == (n, cylinder, *b"AB")));
        }
    }

    #[test]
    fn noise_is_no_sector() {
        let mut seed = 7u32;
        let noise = (0..20_000).map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        });
        assert!(find(&Bits::of(noise.collect())).iter().all(|s| !s.good));
        assert!(find(&Bits::of(vec![0xFF; 3000])).is_empty());
    }
}
