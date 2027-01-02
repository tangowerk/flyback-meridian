//! G64 files: the cells of a disk of Commodore's, track by track, as the head of a 1541 finds them.

use crate::flux::{Bits, Reading};
use crate::gcr;
use alloc::{vec, vec::Vec};

const MARK: &[u8] = b"GCR-1541";
/// Half tracks.
const TRACKS: usize = 84;
/// Bytes of a track at most, in every file.
const MOST: usize = 7928;
const HEAD: usize = 12;

fn word(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// A file as it is read.
pub struct File<'a>(&'a [u8]);

impl<'a> File<'a> {
    pub fn read(d: &'a [u8]) -> Option<Self> {
        (d.len() >= HEAD && d.starts_with(MARK) && d[8] == 0).then_some(Self(d))
    }

    /// The cells of a track, and how many a turn would have at the speed that it was written with.
    pub fn track(&self, cylinder: u8) -> Option<(Bits, u32)> {
        let (half, all) = (usize::from(cylinder) * 2, usize::from(self.0[9]));
        if half >= all.min(TRACKS) {
            return None;
        }
        let at = word(self.0, HEAD + 4 * half)?;
        let speed = word(self.0, HEAD + 4 * (all + half))?;
        let len = usize::from(u16::from_le_bytes(self.0.get(at..at + 2)?.try_into().ok()?));
        let data = self.0.get(at + 2..at + 2 + len)?;
        // Another speed for each byte nobody uses, and it can't be told from a wrong place.
        let cells = gcr::ZONES[if speed < 4 { 3 - speed } else { gcr::zone(cylinder) }].1;
        (at >= HEAD && len > 0).then(|| (Bits::of(data.into()), cells))
    }

    /// Tracks between the others: nobody here writes or reads them.
    pub fn halves(&self) -> usize {
        (0..usize::from(self.0[9]).min(TRACKS)).filter(|half| half % 2 == 1 && word(self.0, HEAD + 4 * half).is_some_and(|at| at >= HEAD)).count()
    }

    pub fn cylinders(&self) -> u8 {
        (0..TRACKS as u8 / 2).filter(|c| self.track(*c).is_some()).max().map_or(0, |c| c + 1)
    }
}

/// One turn of a reading, from a place where a sector begins behind a long gap, so that the end of the file's track is where nobody looks.
pub fn turn(reading: &Reading, cylinder: u8) -> Option<(Bits, u8)> {
    let zone = gcr::zone(cylinder);
    let each = (u64::from(reading.turn()?) << 8) / u64::from(gcr::ZONES[zone].1);
    let bits = reading.cells(each as u32, false);
    let &[first, second, ..] = &bits.marks[..] else { return None };
    let (len, starts) = (second.checked_sub(first)?, gcr::beginnings(&bits));
    // With the row of ones before it.
    let ones = |at: usize| (0..at).rev().take_while(|i| bits.get(*i)).count();
    let (mut best, mut last) = ((0, first), None);
    for at in starts.iter().filter(|at| **at < second) {
        let begin = at - ones(*at);
        if let Some(last) = last.replace(*at) && begin - last > best.0 && begin + len <= bits.len {
            best = (begin - last, begin);
        }
    }
    let mut out = Bits::default();
    (best.1..best.1 + len.min((MOST - 1) * 8)).for_each(|i| out.push(bits.get(i)));
    while !out.len.is_multiple_of(8) {
        out.push(out.len % 2 == 1);
    }
    Some((out, (3 - zone) as u8))
}

/// A file with these tracks: cylinder, cells, speed.
pub fn write(tracks: &[(u8, Bits, u8)]) -> Vec<u8> {
    let mut all = [MARK, &[0, TRACKS as u8], &(MOST as u16).to_le_bytes()].concat();
    let (mut starts, mut speeds) = (vec![0u32; TRACKS], vec![0u32; TRACKS]);
    let mut at = HEAD + 8 * TRACKS;
    for (cylinder, _, speed) in tracks {
        let half = usize::from(*cylinder) * 2;
        if half < TRACKS {
            (starts[half], speeds[half]) = (at as u32, (*speed).into());
            at += 2 + MOST;
        }
    }
    starts.iter().chain(&speeds).for_each(|n| all.extend(n.to_le_bytes()));
    for (_, bits, _) in tracks.iter().filter(|t| usize::from(t.0) * 2 < TRACKS) {
        let data = &bits.bytes[..bits.bytes.len().min(MOST)];
        all.extend((data.len() as u16).to_le_bytes());
        all.extend(data);
        all.resize(all.len() + MOST - data.len(), 0);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{flux::Turn, format::{C1541, Sectors}};

    #[test]
    fn a_track_comes_back_from_wherever_it_was_read() {
        let data: Vec<u8> = (0..21 * 256u32).map(|i| (i / 7) as u8).collect();
        let laid = C1541.lay(0, 0, &data, *b"XY");
        // The index hole in the middle of a sector.
        let mut moved = Bits::default();
        (0..laid.len).for_each(|i| moved.push(laid.get((i + 20_000) % laid.len)));
        let heard = Turn::of(&moved, 14_400_000, 0);
        let heard = Reading { hz: 72_000_000, turns: vec![heard.clone(), heard], index: true };
        let (bits, speed) = turn(&heard, 0).unwrap();
        assert!((bits.len.abs_diff(laid.len) < 16, speed) == (true, 3));
        let file = write(&[(0, bits, speed), (4, Bits::of(vec![0x55; 9000]), 3)]);
        let file = File::read(&file).unwrap();
        let (bits, cells) = file.track(0).unwrap();
        assert_eq!((cells, file.cylinders()), (61_538, 5));
        let mut found = Sectors::default();
        gcr::find(&bits).into_iter().for_each(|s| found.take(s));
        assert!(found.missing(&C1541, 0).is_empty() && found.bytes(&C1541, 0) == data);
    }

    #[test]
    fn damaged_files_are_only_refused() {
        let whole = write(&[(0, Bits::of(vec![0x55; 20]), 3)]);
        for at in (0..20).chain(HEAD + 4 * TRACKS..HEAD + 4 * TRACKS + 8).chain(HEAD + 8 * TRACKS..HEAD + 8 * TRACKS + 30) {
            for value in [0, 2, 0xFF] {
                let mut data = whole.clone();
                data[at] = value;
                for data in [&data[..], &data[..at]] {
                    let _ = File::read(data).map(|f| (f.cylinders(), f.track(0)));
                }
            }
        }
    }
}
