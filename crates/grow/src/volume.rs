//! Reads a FAT32 file system: the old one for copying it, then both for comparing them. Nothing in here knows how the new one was made.

use crate::{BLOCK, Disk, Error, MOST, Reason, Result, table::Place, whole};
use alloc::{collections::BTreeMap, vec, vec::Vec};

pub const ENTRY: usize = 32;
pub type Entry = [u8; ENTRY];
/// A folder can't have more: 65536 entries.
const LARGEST: usize = 65536 * ENTRY;
/// In the byte for small letters, where crates/files puts it: another name has the same contents, as the power went while the file was moved.
pub const TWIN: u8 = 0x40;
const FOLDER: u8 = 0x10;
const LABEL: u8 = 0x08;
const LONG: u8 = 0x0F;
const GONE: u8 = 0xE5;
const END: u32 = 0x0FFF_FFF8;
/// So many pieces of the table are kept: 8 MB.
const PIECES: usize = 64;
/// Parts of a chain that don't follow each other: 4 MB. A damaged one may have as many as there are clusters.
const MOST_RUNS: usize = 512 << 10;

/// Clusters one after the other: the first one, and how many.
pub type Run = (u32, u32);

pub struct Volume {
    pub per_cluster: u32,
    /// The table that counts, a block of the card.
    table: u32,
    table_len: u32,
    data: u32,
    pub clusters: u32,
    pub root: u32,
    pub id: u32,
    pub label: [u8; 11],
    /// Pieces of the table that were read lately.
    pieces: BTreeMap<u32, Vec<u8>>,
}

/// Something in a folder: the parts of its long name if it has one, and its own entry at the end.
pub struct Item {
    pub entries: Vec<Entry>,
}

pub enum What {
    /// The name of the card.
    Label,
    Folder,
    File,
}

pub fn short(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn long(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

impl Item {
    pub fn own(&self) -> &Entry {
        &self.entries[self.entries.len() - 1]
    }

    pub fn what(&self) -> What {
        match self.own()[11] {
            kind if kind & LABEL != 0 => What::Label,
            kind if kind & FOLDER != 0 => What::Folder,
            _ => What::File,
        }
    }

    pub fn cluster(&self) -> u32 {
        (short(self.own(), 20) as u32) << 16 | short(self.own(), 26) as u32
    }

    pub fn size(&self) -> u32 {
        long(self.own(), 28)
    }

    pub fn is_twin(&self) -> bool {
        self.own()[12] & TWIN != 0
    }

    /// The same but for the place of its contents.
    pub fn is_same(&self, other: &Self) -> bool {
        let bare = |entry: &Entry| {
            let mut entry = *entry;
            if entry[11] & 0x3F != LONG {
                entry[12] &= !TWIN;
                entry[20..22].fill(0);
                entry[26..28].fill(0);
            }
            entry
        };
        self.entries.iter().map(bare).eq(other.entries.iter().map(bare))
    }
}

/// Everything in a folder but `.` and `..` and what was removed.
pub fn items(data: &[u8]) -> Vec<Item> {
    let mut out = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for entry in data.as_chunks::<ENTRY>().0.iter().take_while(|e| e[0] != 0) {
        if entry[0] == GONE {
            entries.clear();
        } else if entry[11] & 0x3F == LONG {
            // One that begins a name ends whatever was before it.
            if entry[0] & 0x40 != 0 || entries.len() > 20 {
                entries.clear();
            }
            entries.push(*entry);
        } else if entry[0] == b'.' {
            entries.clear();
        } else {
            entries.push(*entry);
            out.push(Item { entries: core::mem::take(&mut entries) });
        }
    }
    out
}

impl Volume {
    pub fn read<D: Disk>(disk: &mut D, place: Place) -> Result<Self, D::Error> {
        let b = whole(disk, place.from)?;
        let (per_cluster, reserved, copies, all, table_len) = (b[13] as u32, short(&b, 14) as u32, b[16] as u32, long(&b, 32), long(&b, 36));
        let fat32 = short(&b, 510) == 0xAA55 && short(&b, 11) as usize == BLOCK && per_cluster.is_power_of_two() && short(&b, 17) == 0 && short(&b, 19) == 0 && short(&b, 22) == 0 && short(&b, 42) == 0;
        if !fat32 || reserved == 0 || !(1..=2).contains(&copies) || table_len == 0 || table_len > 1 << 21 || all > place.len {
            return Err(Reason::OtherTable.into());
        }
        let clusters = all.checked_sub(reserved + copies * table_len).ok_or(Reason::Damaged)? / per_cluster;
        // Usually both tables count, and are the same.
        let copy = if b[40] & 0x80 != 0 { (b[40] & 15) as u32 } else { 0 };
        let volume = Self {
            per_cluster, table: place.from + reserved + copy * table_len, table_len, data: place.from + reserved + copies * table_len, clusters: clusters.min(table_len * 128 - 2), root: long(&b, 44),
            id: long(&b, 67), label: core::array::from_fn(|i| b[71 + i]), pieces: BTreeMap::new(),
        };
        if clusters < 65525 || copy >= copies || !volume.contains(volume.root) { Err(Reason::Damaged.into()) } else { Ok(volume) }
    }

    pub fn contains(&self, cluster: u32) -> bool {
        (2..self.clusters + 2).contains(&cluster)
    }

    pub fn block(&self, cluster: u32) -> u32 {
        self.data + (cluster - 2) * self.per_cluster
    }

    pub fn cluster_size(&self) -> usize {
        self.per_cluster as usize * BLOCK
    }

    fn next<D: Disk>(&mut self, disk: &mut D, cluster: u32) -> Result<u32, D::Error> {
        let (piece, at) = (cluster / 128 / MOST as u32, cluster as usize % (128 * MOST) * 4);
        if !self.pieces.contains_key(&piece) {
            if self.pieces.len() >= PIECES {
                self.pieces.clear();
            }
            let first = piece * MOST as u32;
            let mut data = vec![0; (self.table_len - first).min(MOST as u32) as usize * BLOCK];
            disk.read(self.table + first, &mut data).map_err(Error::Disk)?;
            self.pieces.insert(piece, data);
        }
        Ok(long(&self.pieces[&piece], at) & 0x0FFF_FFFF)
    }

    /// The chain from `first` on, `want` clusters of it, or to its end.
    pub fn chain<D: Disk>(&mut self, disk: &mut D, first: u32, want: Option<u32>) -> Result<Vec<Run>, D::Error> {
        let mut runs: Vec<Run> = Vec::new();
        let (mut cluster, mut count) = (first, 0);
        while want.is_none_or(|want| count < want) {
            // Without an end it comes back to itself.
            if !self.contains(cluster) || count >= self.clusters {
                return Err(Reason::Damaged.into());
            }
            let is_full = runs.len() == MOST_RUNS;
            match runs.last_mut() {
                Some((first, n)) if *first + *n == cluster => *n += 1,
                _ if is_full => return Err(Reason::TooFull.into()),
                _ => runs.push((cluster, 1)),
            }
            count += 1;
            if want == Some(count) {
                break;
            }
            cluster = self.next(disk, cluster)?;
            if cluster >= END {
                if want.is_some() {
                    return Err(Reason::Damaged.into());
                }
                break;
            }
        }
        runs.shrink_to_fit();
        Ok(runs)
    }

    /// Of a file, as many as its size says: a file that was just getting room may have more.
    pub fn file<D: Disk>(&mut self, disk: &mut D, item: &Item) -> Result<Vec<Run>, D::Error> {
        let want = (item.size() as u64).div_ceil(self.cluster_size() as u64) as u32;
        self.chain(disk, item.cluster(), Some(want))
    }

    pub fn folder<D: Disk>(&mut self, disk: &mut D, first: u32) -> Result<(Vec<Run>, Vec<Item>), D::Error> {
        let runs = self.chain(disk, first, None)?;
        let len = runs.iter().map(|r| r.1 as usize).sum::<usize>() * self.cluster_size();
        if len > LARGEST.max(self.cluster_size()) {
            return Err(Reason::Damaged.into());
        }
        let mut data = vec![0; len];
        let mut rest = &mut data[..];
        for (block, count) in self.pieces_of(&runs, len) {
            let (piece, after) = rest.split_at_mut(count * BLOCK);
            disk.read(block, piece).map_err(Error::Disk)?;
            rest = after;
        }
        Ok((runs, items(&data)))
    }

    /// The blocks with the first `len` bytes of these clusters, as many at once as may be read.
    pub fn pieces_of(&self, runs: &[Run], len: usize) -> impl Iterator<Item = (u32, usize)> {
        let mut left = len.div_ceil(BLOCK);
        runs.iter().flat_map(move |(first, count)| {
            let there = (*count as usize * self.per_cluster as usize).min(left);
            left -= there;
            let start = self.block(*first);
            (0..there).step_by(MOST).map(move |at| (start + at as u32, (there - at).min(MOST)))
        })
    }
}
