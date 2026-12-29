//! Block 0: the partition table, and our marks in the room for a PC's boot code.

use crate::BLOCK;

/// `scripts/sdcard.sh` writes it into the image: nobody has started this card yet. It goes with the same block that makes the new partition count.
pub const FRESH: &[u8; 32] = b"luneo-beam: fresh card, may grow";
const TRIAL: &[u8; 32] = b"luneo-beam: tries partition two\0";
/// Behind everything that looks like the beginning of a file system.
pub const FRESH_AT: usize = 256;
const TRIAL_AT: usize = 288;
const ENTRIES: usize = 446;
const ENTRY: usize = 16;
/// FAT32, by block numbers.
const FAT32: u8 = 0x0C;
/// The same by a disk's geometry, which nobody looks at.
const OLD_FAT32: u8 = 0x0B;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub from: u32,
    pub len: u32,
}

impl Place {
    pub fn end(self) -> u64 {
        self.from as u64 + self.len as u64
    }
}

pub enum Table {
    /// One FAT32 partition and nothing else.
    Single(Place),
    /// The new one waits for the firmware to start from it.
    Trial { old: Place, new: Place },
    Other,
}

fn entry(block: &[u8; BLOCK], i: usize) -> &[u8] {
    &block[ENTRIES + i * ENTRY..][..ENTRY]
}

fn long(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn place(entry: &[u8]) -> Option<Place> {
    let place = Place { from: long(entry, 8), len: long(entry, 12) };
    (matches!(entry[4], FAT32 | OLD_FAT32) && place.from > 1 && place.len > 0 && place.end() <= u32::MAX as u64).then_some(place)
}

impl Table {
    pub fn read(block: &[u8; BLOCK]) -> Self {
        let empty = |i: usize| entry(block, i).iter().all(|b| *b == 0);
        let Some(old) = place(entry(block, 0)).filter(|_| block[510..] == [0x55, 0xAA] && empty(2) && empty(3)) else { return Self::Other };
        if empty(1) {
            return Self::Single(old);
        }
        match place(entry(block, 1)) {
            Some(new) if block[TRIAL_AT..][..32] == *TRIAL && new.from as u64 >= old.end() => Self::Trial { old, new },
            _ => Self::Other,
        }
    }
}

pub fn is_fresh(block: &[u8; BLOCK]) -> bool {
    block[FRESH_AT..][..32] == *FRESH && entry(block, 0)[4] == FAT32
}

fn set(block: &mut [u8; BLOCK], i: usize, active: u8, place: Place) {
    let e = &mut block[ENTRIES + i * ENTRY..][..ENTRY];
    // The geometry: more than it can say.
    e.copy_from_slice(&[active, 0xFE, 0xFF, 0xFF, FAT32, 0xFE, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
    e[8..12].copy_from_slice(&place.from.to_le_bytes());
    e[12..].copy_from_slice(&place.len.to_le_bytes());
}

pub fn with_trial(block: &[u8; BLOCK], new: Place) -> [u8; BLOCK] {
    let mut out = *block;
    set(&mut out, 1, 0, new);
    out[TRIAL_AT..][..32].copy_from_slice(TRIAL);
    out
}

pub fn without_trial(block: &[u8; BLOCK]) -> [u8; BLOCK] {
    let mut out = *block;
    out[ENTRIES + ENTRY..][..ENTRY].fill(0);
    out[TRIAL_AT..][..32].fill(0);
    out
}

/// With the new one as the only one, and no marks.
pub fn only(block: &[u8; BLOCK], new: Place) -> [u8; BLOCK] {
    let mut out = without_trial(block);
    set(&mut out, 0, block[ENTRIES], new);
    out[FRESH_AT..][..32].fill(0);
    out
}
