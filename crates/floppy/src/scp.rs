//! SCP files: the times between changes in units of 25 ns, for each turn of each track. They take any disk.
//!
//! A head of 16 bytes, where each of 168 tracks begins, and the tracks: `TRK`, its number, and for each turn how long it was, how many changes it has, and where
//! they are. A change is 16 bits, the higher byte first; 0 stands for 65536 to be added to the next one.

use crate::flux::{Reading, Turn};
use alloc::{vec, vec::Vec};

pub const TRACKS: usize = 168;
/// Everything before the first track.
pub const HEAD: usize = 16 + 4 * TRACKS;
pub const HZ: u32 = 40_000_000;
const MARK: &[u8] = b"SCP";
const TRACK: &[u8] = b"TRK";
const TURN: usize = 12;
/// Nobody takes more turns of a track.
pub const TURNS: usize = 16;
/// Begins at the index hole. 96 tracks in an inch. 360 turns in a minute.
const INDEX: u8 = 1;
const FINE: u8 = 2;
const FAST: u8 = 4;
/// Of a track's changes: what 16 turns of a disk with high density have, and some more.
const MOST: usize = 4 << 20;

fn word(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The head of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub turns: usize,
    /// Of a disk with 96 tracks in an inch, or read with such steps.
    pub fine: bool,
    hz: u32,
    starts: Vec<u32>,
}

impl Head {
    pub fn read(d: &[u8]) -> Option<Self> {
        if d.len() < HEAD || !d.starts_with(MARK) || !matches!(d[9], 0 | 16) || !(1..=TURNS).contains(&usize::from(d[5])) {
            return None;
        }
        let mut starts: Vec<u32> = (0..TRACKS).map(|i| word(d, 16 + 4 * i).unwrap_or(0)).collect();
        // Some write only one side, one track after the other.
        if d[10] == 1 && starts.iter().skip(1).step_by(2).any(|s| *s != 0) {
            starts = (0..TRACKS).map(|i| if i % 2 == 0 { starts[i / 2] } else { 0 }).collect();
        }
        Some(Self { turns: d[5].into(), fine: d[8] & FINE != 0, hz: HZ / (u32::from(d[11]) + 1), starts })
    }

    /// Where a track begins, and how long its own head is.
    pub fn track(&self, cylinder: u8, head: u8) -> Option<(u64, usize)> {
        let at = *self.starts.get(usize::from(cylinder) * 2 + usize::from(head))?;
        (at as usize >= HEAD).then_some((at.into(), 4 + TURN * self.turns))
    }

    /// How far the last track with something in it is.
    pub fn cylinders(&self) -> u8 {
        self.starts.iter().rposition(|s| *s != 0).map_or(0, |at| (at / 2 + 1) as u8)
    }

    pub fn has_second_side(&self) -> bool {
        self.starts.iter().skip(1).step_by(2).any(|s| *s != 0)
    }

    /// The bytes of a track from its beginning, by its own head.
    pub fn len(&self, track: &[u8]) -> Option<usize> {
        let ends = (0..self.turns).map(|i| {
            let [count, at] = [8, 12].map(|n| word(track, TURN * i + n).map(|n| n as usize));
            at?.checked_add(count?.checked_mul(2)?)
        });
        let most = ends.collect::<Option<Vec<_>>>()?.into_iter().max()?;
        (track.starts_with(TRACK) && most <= MOST).then_some(most)
    }

    /// A whole track.
    pub fn reading(&self, track: &[u8]) -> Option<Reading> {
        self.len(track)?;
        let turns = (0..self.turns).map(|i| {
            let [ticks, count, at] = [4, 8, 12].map(|n| word(track, TURN * i + n).unwrap_or(0));
            let all = track.get(at as usize..at as usize + 2 * count as usize)?;
            let mut more = 0u32;
            let gaps: Vec<u32> = all.as_chunks::<2>().0.iter().filter_map(|b| match u16::from_be_bytes(*b) {
                0 => {
                    more = more.saturating_add(1 << 16);
                    None
                }
                n => Some(core::mem::take(&mut more).saturating_add(n.into())),
            }).collect();
            let sum: u64 = gaps.iter().map(|g| u64::from(*g)).sum();
            Some(Turn { ticks: if ticks > 0 { ticks } else { sum.min(u32::MAX.into()) as u32 }, gaps })
        });
        let turns: Vec<Turn> = turns.collect::<Option<_>>()?;
        let turns: Vec<Turn> = turns.into_iter().filter(|t| t.ticks > 0).collect();
        // Without the hole they may begin anywhere, but still go round.
        (!turns.is_empty()).then_some(Reading { hz: self.hz, turns, index: true })
    }
}

/// A file that grows by tracks. All of it is kept, as its head says where they are and that is only known at the end.
#[derive(Default)]
pub struct File {
    tracks: Vec<(usize, Vec<u8>)>,
    turns: usize,
    pub bytes: usize,
    fast: bool,
}

impl File {
    /// Each track has to have as many turns as the first one: more are left out, missing ones are the last one again.
    pub fn add(&mut self, cylinder: u8, head: u8, reading: &Reading) {
        let number = usize::from(cylinder) * 2 + usize::from(head);
        if number >= TRACKS || reading.turns.is_empty() {
            return;
        }
        if self.turns == 0 {
            self.turns = reading.turns.len().min(TURNS);
            self.fast = reading.turn().is_some_and(|t| reading.hz / t.max(1) * 10 + reading.hz % t.max(1) * 10 / t.max(1) >= 55);
        }
        let reading = reading.at(HZ);
        let (mut track, mut data) = ([TRACK, &[number as u8]].concat(), Vec::new());
        let first = 4 + TURN * self.turns;
        for i in 0..self.turns {
            let turn = &reading.turns[i.min(reading.turns.len() - 1)];
            let begin = data.len();
            for gap in turn.gaps.iter().filter(|g| **g > 0) {
                (0..gap >> 16).for_each(|_| data.extend([0, 0]));
                // No time at all can't be said.
                data.extend((*gap as u16).max(1).to_be_bytes());
            }
            for n in [turn.ticks, ((data.len() - begin) / 2) as u32, (first + begin) as u32] {
                track.extend(n.to_le_bytes());
            }
        }
        track.append(&mut data);
        track.shrink_to_fit();
        self.bytes += track.len();
        self.tracks.retain(|t| t.0 != number);
        self.tracks.push((number, track));
        self.tracks.sort_by_key(|t| t.0);
    }

    /// The file in pieces. `fine`: of a disk with 96 tracks in an inch.
    pub fn pieces(self, fine: bool) -> impl Iterator<Item = Vec<u8>> {
        let mut starts = vec![0u32; TRACKS];
        let mut at = HEAD as u32;
        for (number, track) in &self.tracks {
            starts[*number] = at;
            at += track.len() as u32;
        }
        let (first, last) = (self.tracks.first().map_or(0, |t| t.0), self.tracks.last().map_or(0, |t| t.0));
        let flags = INDEX | if fine { FINE } else { 0 } | if self.fast { FAST } else { 0 };
        let sides = match (self.tracks.iter().any(|t| t.0 % 2 == 0), self.tracks.iter().any(|t| t.0 % 2 == 1)) {
            (true, false) => 1,
            (false, true) => 2,
            _ => 0,
        };
        let table: Vec<u8> = starts.iter().flat_map(|s| s.to_le_bytes()).collect();
        let sum = table.iter().chain(self.tracks.iter().flat_map(|t| &t.1)).fold(0u32, |sum, b| sum.wrapping_add((*b).into()));
        // No version of their program, and a disk of another kind: both say nothing here.
        let mut head = [MARK, &[0, 0x80, self.turns as u8, first as u8, last as u8, flags, 0, sides, 0]].concat();
        head.extend(sum.to_le_bytes());
        head.extend(table);
        core::iter::once(head).chain(self.tracks.into_iter().map(|t| t.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(turns: usize) -> Reading {
        let gaps = |n: u32| (0..40_000u32).map(|i| 160 + (i * n) % 3 * 80).chain([70_000, 65_536, 131_072, 90]).collect();
        Reading { hz: HZ, turns: (0..turns as u32).map(|n| Turn { ticks: 9_700_000 + n, gaps: gaps(n + 1) }).collect(), index: true }
    }

    #[test]
    fn a_file_comes_back() {
        let mut file = File::default();
        file.add(0, 0, &some(2));
        file.add(3, 1, &some(3));
        file.add(2, 0, &some(1));
        let all: Vec<u8> = file.pieces(true).flatten().collect();
        let head = Head::read(&all).unwrap();
        assert_eq!((head.turns, head.cylinders(), head.has_second_side()), (2, 4, true));
        let read = |c, h| head.track(c, h).and_then(|(at, _)| head.reading(&all[at as usize..]));
        let first = read(0, 0).unwrap();
        // One of exactly 65536 is one longer, and nothing else is changed.
        assert!(first.turns[1].gaps.iter().zip(&some(2).turns[1].gaps).all(|(a, b)| a.abs_diff(*b) <= 1));
        assert_eq!((first.turns[1].ticks, first.turns[1].gaps.len()), (9_700_001, 40_004));
        assert_eq!(read(2, 0).unwrap().turns.len(), 2);
        assert!(read(1, 0).is_none() && read(83, 1).is_none() && read(200, 1).is_none());
        let sum = all[16..].iter().fold(0u32, |s, b| s.wrapping_add((*b).into()));
        assert_eq!(word(&all, 12), Some(sum));
    }

    #[test]
    fn damaged_files_are_only_refused() {
        let mut file = File::default();
        file.add(0, 0, &Reading { hz: HZ, turns: vec![Turn { ticks: 8_000_000, gaps: vec![100; 50] }], index: true });
        let all: Vec<u8> = file.pieces(false).flatten().collect();
        for at in (0..all.len()).filter(|at| !(20..HEAD).contains(at)) {
            for value in [0, 1, 0x7F, 0xFF] {
                let mut data = all.clone();
                data[at] = value;
                for data in [&data[..], &data[..at]] {
                    let Some(head) = Head::read(data) else { continue };
                    let _ = head.track(0, 0).and_then(|(at, _)| head.reading(data.get(at as usize..)?));
                }
            }
        }
    }
}
