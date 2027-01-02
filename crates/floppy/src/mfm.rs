//! MFM: each bit has a cell for the clock and one for itself. Tracks as the controllers of PCs make them, and as the Amiga does.

use crate::{flux::Bits, format::Sector};
use alloc::vec::Vec;

/// A byte A1 with a clock missing: never in data, so here something begins.
const SYNC: u64 = 0x4489;
const IBM: u64 = SYNC << 32 | SYNC << 16 | SYNC;
const AMIGA: u64 = SYNC << 16 | SYNC;
/// C2 with a clock missing, before the mark of the index.
const INDEX: u32 = 0x5224;
/// In the gaps.
const FILL: u8 = 0x4E;

const HEADER: u8 = 0xFE;
const DATA: u8 = 0xFB;
/// Data that was deleted is data all the same.
const DATAS: [u8; 4] = [0xF8, 0xF9, 0xFA, 0xFB];

fn crc(from: u16, data: &[u8]) -> u16 {
    data.iter().fold(from, |crc, b| (0..8).fold(crc ^ u16::from(*b) << 8, |crc, _| crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }))
}

/// Of the three A1 before each mark.
const CRC: u16 = 0xCDB4;

/// Every other cell.
fn byte(bits: &Bits, at: usize) -> u8 {
    (0..8).fold(0, |b, i| b << 1 | u8::from(bits.get(at + 2 * i + 1)))
}

fn bytes(bits: &Bits, at: usize, n: usize) -> Vec<u8> {
    (0..n).map(|i| byte(bits, at + 16 * i)).collect()
}

/// Where it goes on behind each of these patterns.
fn behind(bits: &Bits, pattern: u64, n: u32) -> Vec<usize> {
    let (mut last, mut found) = (0u64, Vec::new());
    let mask = if n < 64 { (1 << n) - 1 } else { u64::MAX };
    for at in 0..bits.len {
        last = last << 1 | u64::from(bits.get(at));
        if last & mask == pattern && at + 1 >= n as usize {
            found.push(at + 1);
        }
    }
    found
}

pub(crate) fn find_ibm(bits: &Bits) -> Vec<Sector> {
    /// A controller waits no longer for the data than this, in bytes.
    const NEAR: usize = 64;
    let (mut found, mut header) = (Vec::new(), None::<(usize, [u8; 4])>);
    let alone = |(at, [cylinder, head, number, size]): (usize, [u8; 4])| Sector { cylinder, head, number, size: 128 << size.min(6), data: Vec::new(), good: false, id: [0; 2], span: at.saturating_sub(48 + 96)..at + 7 * 16 };
    for at in behind(bits, IBM, 48) {
        match byte(bits, at) {
            HEADER => {
                found.extend(header.take().map(alone));
                let all = bytes(bits, at, 7);
                header = (crc(CRC, &all) == 0).then(|| (at, [all[1], all[2], all[3], all[4]]));
            }
            mark if DATAS.contains(&mark) => {
                let Some(before) = header.take() else { continue };
                let (from, [cylinder, head, number, size]) = before;
                let len = 128usize << size.min(6);
                // Cut off where the reading ends.
                if at - from >= NEAR * 16 || at + (len + 3) * 16 > bits.len {
                    found.push(alone(before));
                    continue;
                }
                let mut data = bytes(bits, at, len + 3);
                let good = crc(CRC, &data) == 0;
                data.truncate(len + 1);
                data.remove(0);
                found.push(Sector { cylinder, head, number, size: len as u16, data, good, id: [0; 2], span: from.saturating_sub(48 + 96)..at + (len + 3) * 16 });
            }
            _ => (),
        }
    }
    found.extend(header.map(alone));
    found
}

/// The even bits of a long word come after the odd ones.
fn long(bits: &Bits, odd: usize, even: usize) -> u32 {
    const DATA: u32 = 0x5555_5555;
    (bits.word(odd, 32) & DATA) << 1 | bits.word(even, 32) & DATA
}

/// The sum of an Amiga's: of the cells, without the clocks.
fn sum(bits: &Bits, at: usize, longs: usize) -> u32 {
    (0..longs).fold(0, |sum, i| sum ^ bits.word(at + 32 * i, 32)) & 0x5555_5555
}

const LABEL: usize = 16;
const AMIGA_SECTOR: usize = 512;

pub(crate) fn find_amiga(bits: &Bits) -> Vec<Sector> {
    let mut found = Vec::new();
    for at in behind(bits, AMIGA, 32) {
        // In cells: header, label, its sum, that of the data, data.
        let label = at + 64;
        let sums = label + LABEL * 16;
        let data = sums + 128;
        if data + AMIGA_SECTOR * 16 > bits.len {
            continue;
        }
        let [format, track, number, _] = long(bits, at, at + 32).to_be_bytes();
        if format != 0xFF || track >= 168 || number >= 22 || sum(bits, at, 2 + LABEL / 2) != long(bits, sums, sums + 32) {
            continue;
        }
        let half = AMIGA_SECTOR * 8;
        let all = (0..AMIGA_SECTOR / 4).flat_map(|i| long(bits, data + 32 * i, data + half + 32 * i).to_be_bytes()).collect();
        let good = sum(bits, data, AMIGA_SECTOR / 2) == long(bits, sums + 64, sums + 96);
        found.push(Sector { cylinder: track / 2, head: track % 2, number, size: AMIGA_SECTOR as u16, data: all, good, id: [0; 2], span: at.saturating_sub(64)..data + AMIGA_SECTOR * 16 });
    }
    found
}

/// Cells of a track, with the clocks in between.
struct Pen {
    bits: Bits,
    last: bool,
}

impl Pen {
    fn new() -> Self {
        Self { bits: Bits::default(), last: false }
    }

    fn bit(&mut self, bit: bool) {
        self.bits.push(!self.last && !bit);
        self.bits.push(bit);
        self.last = bit;
    }

    fn bytes(&mut self, all: &[u8]) {
        for b in all {
            (0..8).rev().for_each(|i| self.bit(b >> i & 1 != 0));
        }
    }

    fn fill(&mut self, b: u8, n: usize) {
        (0..n).for_each(|_| self.bytes(&[b]));
    }

    fn cells(&mut self, word: u32, times: usize) {
        (0..times).for_each(|_| self.bits.add(word, 16));
        self.last = word & 1 != 0;
    }

    /// Marks, then what follows them with its sum.
    fn block(&mut self, mark: u8, all: &[u8]) {
        self.fill(0, 12);
        self.cells(SYNC as u32, 3);
        let crc = crc(crc(CRC, &[mark]), all);
        self.bytes(&[mark]);
        self.bytes(all);
        self.bytes(&crc.to_be_bytes());
    }

    /// All the rest of the turn.
    fn end(mut self, cells: usize, with: u8) -> Bits {
        while self.bits.len + 16 <= cells {
            self.bytes(&[with]);
        }
        while self.bits.len < cells {
            self.bit(false);
        }
        self.bits
    }
}

/// A track as it comes from a PC's controller. The sectors are numbered from 1.
pub(crate) fn ibm(cells: usize, cylinder: u8, head: u8, sectors: &[&[u8]]) -> Bits {
    let mut pen = Pen::new();
    pen.fill(FILL, 80);
    pen.fill(0, 12);
    pen.cells(INDEX, 3);
    pen.bytes(&[0xFC]);
    pen.fill(FILL, 50);
    // What is left is shared out behind the sectors, and one part is for a turn that is shorter than the others.
    let size = sectors.first().map_or(512, |s| s.len());
    let each = 12 + 3 + 7 + 22 + 12 + 3 + 1 + size + 2;
    let free = (cells / 16).saturating_sub(pen.bits.len / 16 + each * sectors.len());
    let gap = (free / (sectors.len() + 1)).clamp(1, 84);
    for (data, number) in sectors.iter().zip(1..) {
        pen.block(HEADER, &[cylinder, head, number, (size / 128).trailing_zeros() as u8]);
        pen.fill(FILL, 22);
        pen.block(DATA, data);
        pen.fill(FILL, gap);
    }
    pen.end(cells, FILL)
}

fn halves(pen: &mut Pen, longs: &[u32]) {
    for shift in [1, 0] {
        for long in longs {
            (0..16).rev().for_each(|i| pen.bit(long >> (2 * i + shift) & 1 != 0));
        }
    }
}

/// What `sum` finds in the cells of these.
fn sum_of(longs: &[u32]) -> u32 {
    longs.iter().fold(0, |sum, l| sum ^ l ^ l >> 1) & 0x5555_5555
}

pub(crate) fn amiga(cells: usize, track: u8, sectors: &[&[u8]]) -> Bits {
    let mut pen = Pen::new();
    // Most of the gap is at the end, where the index hole ends the writing.
    pen.fill(0, 60);
    for (i, data) in sectors.iter().enumerate() {
        pen.fill(0, 2);
        pen.cells(SYNC as u32, 2);
        let info = u32::from_be_bytes([0xFF, track, i as u8, (sectors.len() - i) as u8]);
        let data: Vec<u32> = data.chunks(4).map(|c| c.iter().fold(0, |l, b| l << 8 | u32::from(*b))).collect();
        halves(&mut pen, &[info]);
        halves(&mut pen, &[0; LABEL / 4]);
        halves(&mut pen, &[sum_of(&[info])]);
        halves(&mut pen, &[sum_of(&data)]);
        halves(&mut pen, &data);
    }
    pen.end(cells, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_and_its_sum_are_as_every_controller_writes_them() {
        assert_eq!(crc(0xFFFF, &[0xA1; 3]), CRC);
        // Cylinder 0, head 0, sector 1 with 512 bytes has the sum CA6F.
        assert_eq!(crc(CRC, &[HEADER, 0, 0, 1, 2]), 0xCA6F);
        let mut pen = Pen::new();
        pen.bytes(&[0, 0xFF, FILL]);
        assert_eq!((pen.bits.word(0, 16), pen.bits.word(16, 16), pen.bits.word(32, 16)), (0xAAAA, 0x5555, 0x1254));
    }

    #[test]
    fn a_sector_of_an_amiga_has_the_sums_that_the_cells_have() {
        let data: Vec<u8> = (0..512u32).map(|i| (i * 37 + 11) as u8).collect();
        let bits = amiga(100_000, 81, &[&data]);
        let found = find_amiga(&bits);
        let [s] = &found[..] else { panic!("{} sectors", found.len()) };
        assert!((s.cylinder, s.head, s.number, s.good) == (40, 1, 0, true) && s.data == data && s.span == (960..960 + 1088 * 8));
        assert_eq!(bits.len, 100_000);
    }
}
