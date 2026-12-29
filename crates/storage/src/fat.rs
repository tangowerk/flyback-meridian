//! Whether a volume is a FAT that can be used without doubt.

use alloc::string::{String, ToString};

type Block = [u8; 512];

fn short(b: &[u8], at: usize) -> u32 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u32
}

pub fn long(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fat {
    pub fat32: bool,
    pub serial: u32,
    /// Blocks it says it has.
    pub blocks: u32,
    pub per_cluster: u32,
    /// The first one of each table, and the second one if there are two.
    pub tables: [Option<u32>; 2],
    pub media: u8,
    /// First block of the root folder, and how many follow each other there.
    pub root: (u32, u32),
}

/// `None`: it doesn't even look like one. `Err`: it does, and why it can't be used.
pub fn read(b: &Block, len: u32) -> Option<Result<Fat, String>> {
    if short(b, 510) != 0xAA55 || !matches!((b[0], b[2]), (0xEB, 0x90) | (0xE9, _)) {
        return None;
    }
    let (sector, per_cluster, reserved, copies, entries) = (short(b, 11), b[13] as u32, short(b, 14), b[16] as u32, short(b, 17));
    let either = |at16: usize, at32: usize| if short(b, at16) != 0 { short(b, at16) } else { long(b, at32) };
    let (blocks, table) = (either(19, 32), either(22, 36));
    let media = b[21];
    // Program code in the place of these numbers makes no sense either way.
    if !matches!(sector, 512 | 1024 | 2048 | 4096) || !per_cluster.is_power_of_two() || reserved == 0 || !(media == 0xF0 || media >= 0xF8) || copies == 0 {
        return None;
    }
    let no = |why: &str| Some(Err(why.to_string()));
    if sector != 512 {
        return no("FAT with sectors that aren't 512 bytes long: can't be read");
    }
    if copies > 2 || table == 0 || table > 1 << 21 || !entries.is_multiple_of(16) {
        return no("FAT whose numbers make no sense");
    }
    if blocks > len {
        return no("FAT that says it is larger than its partition");
    }
    let fat32 = short(b, 22) == 0;
    let root_blocks = entries / 16;
    let before = reserved as u64 + copies as u64 * table as u64 + root_blocks as u64;
    let Some(clusters) = (blocks as u64).checked_sub(before).map(|n| (n / per_cluster as u64) as u32) else { return no("FAT whose numbers make no sense") };
    if clusters < 4085 {
        return no("FAT12: can't be read");
    }
    if (clusters >= 65525) != fat32 || fat32 != (entries == 0) || fat32 && short(b, 42) != 0 {
        return no("FAT whose numbers make no sense");
    }
    // Room for all clusters: a shorter table would mean that somebody else sees more of them than we do.
    if (table as u64 * if fat32 { 128 } else { 256 }) < clusters as u64 + 2 {
        return no("FAT whose table is too short");
    }
    let root = if fat32 {
        let cluster = long(b, 44);
        if !(2..clusters + 2).contains(&cluster) {
            return no("FAT without a root folder");
        }
        ((before + (cluster as u64 - 2) * per_cluster as u64) as u32, per_cluster)
    } else {
        (reserved + copies * table, root_blocks)
    };
    let serial = if fat32 { long(b, 67) } else { long(b, 39) };
    Some(Ok(Fat { fat32, serial, blocks, per_cluster, tables: [Some(reserved), (copies == 2).then_some(reserved + table)], media, root }))
}

impl Fat {
    pub fn kind(&self) -> &'static str {
        if self.fat32 { "FAT32" } else { "FAT16" }
    }

    /// Whether the beginning of a table is what it has to be.
    pub fn fits(&self, table: &Block) -> bool {
        if self.fat32 { long(table, 0) & 0x0FFF_FFFF == 0x0FFF_FF00 | self.media as u32 } else { short(table, 0) == 0xFF00 | self.media as u32 }
    }
}
