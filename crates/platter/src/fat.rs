//! FAT12, FAT16 and FAT32, as far as `part` has to know them.

use crate::{Bits, Block, Medium, Res, block, long, read, short, words};
use alloc::{string::String, vec::Vec};

/// Blocks of a table that are looked at in one piece.
const PIECE: u32 = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fat {
    /// 12, 16 or 32.
    pub bits: u8,
    pub serial: u32,
    pub blocks: u64,
    pub per_cluster: u32,
    pub reserved: u32,
    pub copies: u32,
    pub table_len: u32,
    /// Blocks of a root folder with a place of its own; 0 with FAT32.
    pub root_blocks: u32,
    /// Where cluster 2 begins.
    pub data: u32,
    pub clusters: u32,
    /// Cluster of the root folder; 0: it has a place of its own.
    pub root: u32,
    pub media: u8,
    /// Where it notes how much is free, and where its second first block is. 0: nowhere.
    pub info: u32,
    pub backup: u32,
    pub name: String,
}

impl Fat {
    /// `None`: it isn't one. `Err`: it is, and why nobody can use it.
    pub fn read(b: &Block, len: u64) -> Option<Result<Self, &'static str>> {
        if b[510..] != [0x55, 0xAA] || !matches!((b[0], b[2]), (0xEB, 0x90) | (0xE9, _)) {
            return None;
        }
        let (sector, per_cluster, reserved, copies, entries, media) = (short(b, 11), b[13] as u32, short(b, 14), b[16] as u32, short(b, 17), b[21]);
        if !matches!(sector, 512 | 1024 | 2048 | 4096) || !per_cluster.is_power_of_two() || reserved == 0 || !(media == 0xF0 || media >= 0xF8) || copies == 0 {
            return None;
        }
        if sector != 512 {
            return Some(Err("sectors that aren't 512 bytes long"));
        }
        const NONSENSE: &str = "numbers that make no sense";
        let blocks = if short(b, 19) != 0 { short(b, 19) } else { long(b, 32) };
        let is_32 = short(b, 22) == 0;
        let table_len = if is_32 { long(b, 36) } else { short(b, 22) };
        if copies > 2 || table_len == 0 || table_len > 1 << 21 || !entries.is_multiple_of(16) {
            return Some(Err(NONSENSE));
        }
        if blocks as u64 > len {
            return Some(Err("it says that it is larger than its place"));
        }
        let root_blocks = entries / 16;
        let data = reserved + copies * table_len + root_blocks;
        let Some(clusters) = blocks.checked_sub(data).map(|n| n / per_cluster) else { return Some(Err(NONSENSE)) };
        let bits = match clusters {
            _ if is_32 => 32,
            ..4085 => 12,
            _ => 16,
        };
        let room = table_len as u64 * 512 * 8 / bits as u64;
        if is_32 != (entries == 0) || is_32 && (clusters < 65_525 || short(b, 42) != 0) || !is_32 && clusters >= 65_525 || room < clusters as u64 + 2 {
            return Some(Err(NONSENSE));
        }
        if is_32 && b[40] & 0x80 != 0 {
            // Whatever reads or writes it has to know which one that is, and nobody makes such disks any more.
            return Some(Err("only one of its two tables is kept"));
        }
        let root = if is_32 { long(b, 44) } else { 0 };
        if is_32 && !(2..clusters + 2).contains(&root) {
            return Some(Err("it has no root folder"));
        }
        let inside = |at: u32| if is_32 && at > 0 && at < reserved { at } else { 0 };
        let has_name = b[if is_32 { 66 } else { 38 }] == 0x29;
        let at = if is_32 { 67 } else { 39 };
        let (serial, name) = if has_name { (long(b, at), name(&b[at + 4..at + 15])) } else { (0, String::new()) };
        Some(Ok(Self {
            bits, serial, blocks: blocks as u64, per_cluster, reserved, copies, table_len, root_blocks, data, clusters, root, media, info: inside(short(b, 48)), backup: inside(short(b, 50)), name,
        }))
    }

    pub fn kind(&self) -> &'static str {
        match self.bits {
            12 => "FAT12",
            16 => "FAT16",
            _ => "FAT32",
        }
    }

    /// The first block of a cluster, counted from the start of the partition.
    pub fn place(&self, cluster: u32) -> u64 {
        self.data as u64 + (cluster as u64 - 2) * self.per_cluster as u64
    }

    pub fn is_inside(&self, cluster: u32) -> bool {
        (2..self.clusters + 2).contains(&cluster)
    }

    /// Goes through a table and tells each entry, from the first on. What ends a chain is `END` for all kinds, a bad cluster `BAD`.
    pub async fn entries(&self, m: &impl Medium, from: u64, copy: u32, mut each: impl FnMut(u32, u32)) -> Res<()> {
        let all = self.clusters + 2;
        let at = from + (self.reserved + copy * self.table_len) as u64;
        if self.bits == 12 {
            // Never more than 12 blocks, and some entries go over the end of one.
            let bytes = read(m, at, self.table_len as u64).await?;
            for n in 0..all {
                let pair = short(&bytes, n as usize * 3 / 2);
                each(n, widened(if n % 2 == 0 { pair & 0xFFF } else { pair >> 4 }, 12));
            }
            return Ok(());
        }
        let size = self.bits as u32 / 8;
        let (mut n, mut done) = (0, 0);
        while n < all {
            let count = (self.table_len - done).min(PIECE);
            let bytes = read(m, at + done as u64, count as u64).await?;
            for e in bytes.chunks_exact(size as usize).take((all - n) as usize) {
                each(n, widened(if size == 2 { short(e, 0) } else { long(e, 0) & 0x0FFF_FFFF }, self.bits));
                n += 1;
            }
            done += count;
        }
        Ok(())
    }

    /// Which clusters somebody has; the first one is cluster 2.
    pub async fn used(&self, m: &impl Medium, from: u64) -> Res<Bits> {
        let mut bits = Bits::new(self.clusters)?;
        self.entries(m, from, 0, |n, e| {
            if n >= 2 && e != 0 {
                bits.set(n - 2, true);
            }
        }).await?;
        Ok(bits)
    }

    /// Clusters that are free, as it has noted it itself.
    pub async fn noted(&self, m: &impl Medium, from: u64) -> Option<u32> {
        let b = if self.info == 0 { return None } else { block(m, from + self.info as u64).await.ok()? };
        let is_one = b[..4] == *b"RRaA" && b[484..488] == *b"rrAa" && b[510..] == [0x55, 0xAA];
        Some(long(&b, 488)).filter(|n| is_one && *n <= self.clusters)
    }
}

/// An entry that ends a chain, and one of a cluster that can't be used.
pub const END: u32 = 0x0FFF_FFFF;
pub const BAD: u32 = 0x0FFF_FFF7;

fn widened(entry: u32, bits: u8) -> u32 {
    let top = if bits == 32 { 0x0FFF_FFFF } else { (1 << bits) - 1 };
    match entry {
        e if e > top - 8 => END,
        e if e == top - 8 => BAD,
        e => e,
    }
}

/// The name as people see it.
pub fn name(bytes: &[u8]) -> String {
    let name = words(bytes.iter().map(|b| if b.is_ascii() { *b as char } else { '\u{FFFD}' }));
    if name == "NO NAME" { String::new() } else { name }
}

/// The entry of a root folder that has the name of the volume.
pub fn label(folder: &[u8]) -> Option<usize> {
    let all = folder.as_chunks::<32>().0;
    all.iter().take_while(|e| e[0] != 0).position(|e| e[0] != 0xE5 && e[11] & 0x3F != 0x0F && e[11] & 0x18 == 0x08)
}

pub(crate) fn chunks(bytes: &[u8]) -> Vec<[u8; 32]> {
    bytes.as_chunks::<32>().0.to_vec()
}
