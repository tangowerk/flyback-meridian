//! What was on the hard disk before: a file beside the states, written round and round. Nothing on the disk is written over before its old contents
//! are here, so a state finds the disk of its time again ([`Log::fits`]).
//!
//! The first block says how far it goes, and whether the disk is on its way back. Records follow: a list of sectors, and what was in them.
//! Every record has the number of its journal: what is left of another one in the same file is never taken for one's own.
//! Places count on for ever, a record begins at a new round if it doesn't fit before the end.

use alloc::{string::String, vec, vec::Vec};

use luneo_beam_a500::harddisk::SECTOR;

use crate::{MOST, sum};

/// Sectors of a record: with their list no more than one wish.
pub const BATCH: usize = 500;
/// Blocks of the longest record.
const LONGEST: u64 = (MOST / SECTOR) as u64;
/// With less there is no use in it.
const SMALLEST: u64 = 16 * LONGEST;
const HEAD: &[u8; 8] = b"LBHDLOG2";
const RECORD: &[u8; 8] = b"LBHDREC2";
const LIST: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    /// Blocks for records.
    ring: u64,
    /// Of which image.
    whose: u64,
    /// Another number for every new journal.
    pub seed: u64,
    pub end: u64,
    /// The disk is on its way back to the first place, by what lies before the second.
    pub back: Option<(u64, u64)>,
    /// The first block isn't on the card like this.
    pub stale: bool,
    /// Of whoever keeps the file.
    note: String,
}

/// Where the note begins in the first block: its length before it.
const NOTE: usize = 66;

fn number(data: &[u8], at: usize) -> u64 {
    data.get(at..at + 8).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
}

fn check(data: &[u8], at: usize) -> bool {
    let mut copy = Vec::from(data);
    copy[at..at + 8].fill(0);
    number(data, at) == sum(&copy)
}

fn sign(data: &mut [u8], at: usize) {
    let sum = sum(data);
    data[at..at + 8].copy_from_slice(&sum.to_le_bytes());
}

fn list_len(sectors: usize) -> usize {
    (LIST + 4 * sectors).next_multiple_of(SECTOR)
}

/// Of which image a journal is and the note in it, from its first block and the size of its file. `None`: it isn't one, or it has no note.
pub fn note(first: &[u8], size: u64) -> Option<(u64, &str)> {
    if first.len() != SECTOR || !first.starts_with(HEAD) || !check(first, 56) || (number(first, 48) + 1).checked_mul(SECTOR as u64) != Some(size) {
        return None;
    }
    let len = u16::from_le_bytes([first[NOTE - 2], first[NOTE - 1]]) as usize;
    let note = core::str::from_utf8(first.get(NOTE..NOTE + len)?).ok()?;
    (len > 0).then_some((number(first, 8), note))
}

/// Sectors and what was in them.
type Record = Vec<(u32, Vec<u8>)>;

impl Log {
    /// From the first block of a file with `size` bytes, or a new one with the number `seed`. `None`: the file is too small.
    pub fn open(first: &[u8], size: u64, whose: u64, seed: u64, note: String) -> Option<Self> {
        let ring = (size / SECTOR as u64).checked_sub(1).filter(|r| *r >= SMALLEST)?;
        let n = |i: usize| number(first, 8 * i);
        if first.len() == SECTOR && first.starts_with(HEAD) && check(first, 56) && n(1) == whose && n(6) == ring {
            let back = Some((n(4), n(5))).filter(|(from, to)| from < to);
            return Some(Self { ring, whose, seed: n(2), end: n(3), back, stale: false, note });
        }
        Some(Self { ring, whose, seed, end: 0, back: None, stale: true, note })
    }

    /// All before is forgotten.
    pub fn renew(&mut self) {
        self.seed = sum(&[self.seed.to_le_bytes(), self.end.to_le_bytes()].concat());
        (self.end, self.back, self.stale) = (0, None, true);
    }

    pub fn first_block(&self) -> Vec<u8> {
        let (from, to) = self.back.unwrap_or_default();
        let mut out = Vec::from(HEAD);
        [self.whose, self.seed, self.end, from, to, self.ring].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.resize(NOTE - 2, 0);
        // Half of one would be wrong.
        let note = if self.note.len() <= SECTOR - NOTE { &self.note[..] } else { "" };
        out.extend((note.len() as u16).to_le_bytes());
        out.extend_from_slice(note.as_bytes());
        out.resize(SECTOR, 0);
        sign(&mut out, 56);
        out
    }

    /// Whether the disk can be as it was at this place: the way back is written here, too, and what it needs has to stay until its end.
    pub fn fits(&self, seed: u64, place: u64) -> bool {
        seed == self.seed && place <= self.end && 2 * (self.end - place) + 4 * LONGEST <= self.ring
    }

    /// Where the file has this place, in bytes, and how many of them follow without a gap.
    pub fn place(&self, at: u64) -> (u64, usize) {
        let block = at % self.ring;
        ((1 + block) * SECTOR as u64, (self.ring - block).min(LONGEST) as usize * SECTOR)
    }

    fn next_round(&self, at: u64) -> u64 {
        at.next_multiple_of(self.ring)
    }

    /// The next record, its place, and where the journal ends with it. `None`: it might lie over what the way back needs. Then no other one fits
    /// either, however short: nothing is left out in the middle.
    pub fn record<'a>(&self, sectors: impl ExactSizeIterator<Item = (u32, &'a [u8])>) -> Option<(u64, Vec<u8>, u64)> {
        let len = list_len(sectors.len()) + sectors.len() * SECTOR;
        let at = if self.place(self.end).1 < len { self.next_round(self.end) } else { self.end };
        let end = at + (len / SECTOR) as u64;
        if self.back.is_some_and(|(from, _)| self.end + 2 * LONGEST - from > self.ring) {
            return None;
        }
        let mut out = Vec::with_capacity(len);
        out.extend_from_slice(RECORD);
        [at, self.end, 0, sectors.len() as u64, self.seed].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.resize(list_len(sectors.len()), 0);
        for (i, (n, data)) in sectors.enumerate() {
            out[LIST + 4 * i..][..4].copy_from_slice(&n.to_le_bytes());
            out.extend_from_slice(data);
        }
        sign(&mut out, 24);
        Some((at, out, end))
    }
}

/// The way back through the records from one place to another one. For each sector the first one counts: that is the oldest.
#[derive(Clone)]
pub struct Back {
    from: u64,
    pub to: u64,
    pub at: u64,
    /// Where the record before ended.
    before: u64,
    seen: Vec<u64>,
    /// All of it was read once and is as it was written: only then the first sector goes to the disk.
    pub checked: bool,
    /// The journal has no room for what is written over on the way: it can't be used after it.
    pub full: bool,
}

impl Back {
    /// For a disk with so many sectors.
    pub fn new((from, to): (u64, u64), sectors: u64) -> Self {
        Self { from, to, at: from, before: from, seen: vec![0; sectors.div_ceil(64) as usize], checked: false, full: false }
    }

    pub fn again(&mut self) {
        (self.at, self.before) = (self.from, self.from);
        self.seen.fill(0);
    }

    /// Goes through what the file has at `at`: the sectors as they are to be. `None`: that isn't what was written.
    pub fn read(&mut self, log: &Log, data: &[u8]) -> Option<Record> {
        let (begin, mut out) = (self.at, Vec::new());
        while self.at < self.to {
            let rest = data.get((self.at - begin) as usize * SECTOR..).unwrap_or_default();
            if rest.is_empty() {
                break;
            }
            if !rest.starts_with(RECORD) || number(rest, 8) != self.at || number(rest, 16) != self.before || number(rest, 40) != log.seed {
                // It didn't fit here.
                let next = log.next_round(self.at);
                if next == self.at || next >= self.to {
                    return None;
                }
                self.at = next;
                break;
            }
            let count = number(rest, 32) as usize;
            let list = list_len(count.min(BATCH));
            let len = list + count.min(BATCH) * SECTOR;
            let Some(record) = rest.get(..len) else {
                // The rest of it comes with the next piece.
                if self.at == begin { return None } else { break }
            };
            if count > BATCH || !check(record, 24) {
                return None;
            }
            for (n, old) in record[LIST..].as_chunks::<4>().0.iter().map(|n| u32::from_le_bytes(*n)).zip(record[list..].chunks(SECTOR)) {
                let (word, bit) = (self.seen.get_mut(n as usize / 64)?, 1 << (n % 64));
                if *word & bit == 0 {
                    *word |= bit;
                    out.push((n, old.to_vec()));
                }
            }
            self.at += (len / SECTOR) as u64;
            self.before = self.at;
        }
        Some(out)
    }
}
