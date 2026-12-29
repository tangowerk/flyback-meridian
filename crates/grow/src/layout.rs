//! Where everything goes in the new partition.

use crate::table::Place;

/// 4 MB, the largest piece that cards up to 32 GB erase at once. The partition and its first cluster begin at such a place, so no cluster
/// lies in two of the smaller ones either.
const ALIGN: u32 = 8192;
/// The table's copies are whole pieces of this.
const TABLE: u32 = 128;
const GB: u64 = 1 << 21;
/// With fewer clusters it would be a FAT16.
const LEAST: u32 = 65_525 + 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub from: u32,
    pub len: u32,
    pub per_cluster: u32,
    /// Blocks before the first table.
    pub reserved: u32,
    /// Of each of the two.
    pub table_len: u32,
    pub clusters: u32,
}

impl Layout {
    /// Behind `old`, to the end of the card, or as far as 32 bits count: 2 TB. `None`: there is nothing to gain.
    pub fn new(old: Place, blocks: u64) -> Option<Self> {
        let from = u32::try_from(old.end().next_multiple_of(ALIGN as u64)).ok()?;
        let end = (blocks.min(u32::MAX as u64) as u32) / ALIGN * ALIGN;
        let len = end.checked_sub(from)?;
        if (len as u64) < old.len as u64 * 2 {
            return None;
        }
        // Cards of 8 GB have a little less or more than that.
        let per_cluster = match len as u64 * 10 / GB {
            ..85 => 8,
            85..170 => 16,
            170..340 => 32,
            _ => 64,
        };
        let table_len = (len / per_cluster + 2).div_ceil(128).next_multiple_of(TABLE);
        let mut before = (2 * table_len).next_multiple_of(ALIGN);
        if before - 2 * table_len < 32 {
            before += ALIGN;
        }
        let clusters = len.checked_sub(before)? / per_cluster;
        (clusters >= LEAST).then_some(Self { from, len, per_cluster, reserved: before - 2 * table_len, table_len, clusters })
    }

    pub fn place(&self) -> Place {
        Place { from: self.from, len: self.len }
    }

    /// The first table, a block of the card.
    pub fn tables(&self) -> u32 {
        self.from + self.reserved
    }

    /// Cluster 2.
    pub fn data(&self) -> u32 {
        self.tables() + 2 * self.table_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let old = Place { from: 2048, len: 129_024 };
        for (blocks, per_cluster) in [
            (2 * GB, Some(8)), (4 * GB - 5000, Some(8)), (15_523_840, Some(8)), (31_116_288, Some(16)), (62_333_952, Some(32)), (124_735_488, Some(64)), (64 * GB + 1, Some(64)), (256 * GB, Some(64)), (2000 * GB, Some(64)),
            (4 << 40, Some(64)), (131_072, None), (GB / 8, None), (GB / 4, None), (0, None), (5000, None),
        ] {
            let layout = Layout::new(old, blocks);
            assert_eq!(layout.map(|l| l.per_cluster), per_cluster, "{blocks}");
            let Some(l) = layout else { continue };
            assert!(l.from == 131_072 && l.from as u64 + l.len as u64 <= blocks && l.data() % ALIGN == 0 && l.tables() % TABLE == 0, "{l:?}");
            assert!((32..65536).contains(&l.reserved) && l.table_len >= (l.clusters + 2).div_ceil(128) && l.table_len < 1 << 21, "{l:?}");
            assert!(l.data() as u64 + l.clusters as u64 * l.per_cluster as u64 <= l.from as u64 + l.len as u64);
            assert!(blocks > 1 << 32 || blocks - (l.from as u64 + l.len as u64) < ALIGN as u64);
        }
        // A partition that has the card already, but for some blocks at the end.
        assert_eq!(Layout::new(Place { from: 8192, len: 62_325_760 - 20_000 }, 62_333_952), None);
        // One of a smaller card, copied to a larger one.
        assert_eq!(Layout::new(Place { from: 131_072, len: 15_392_768 }, 124_735_488).map(|l| l.from), Some(15_523_840));
    }
}
