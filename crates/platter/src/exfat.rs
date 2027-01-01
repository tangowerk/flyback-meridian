//! exFAT, as far as `part` has to know it.

use crate::{Bits, Block, Medium, Res, long, quad, read};
use alloc::{string::String, vec::Vec};

const PIECE: u32 = 128;
/// What ends a chain.
pub const END: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exfat {
    pub serial: u32,
    pub blocks: u64,
    pub per_cluster: u32,
    pub table: u32,
    pub table_len: u32,
    /// Where cluster 2 begins.
    pub data: u32,
    pub clusters: u32,
    pub root: u32,
    /// Somebody was in the middle of a change.
    pub dirty: bool,
}

impl Exfat {
    pub fn read(b: &Block, len: u64) -> Option<Result<Self, &'static str>> {
        if b[3..11] != *b"EXFAT   " || b[510..] != [0x55, 0xAA] {
            return None;
        }
        if b[108] != 9 {
            return Some(Err("sectors that aren't 512 bytes long"));
        }
        if b[110] != 1 {
            return Some(Err("two tables"));
        }
        let (blocks, table, table_len, data, clusters, root) = (quad(b, 72), long(b, 80), long(b, 84), long(b, 88), long(b, 92), long(b, 96));
        if blocks > len {
            return Some(Err("it says that it is larger than its place"));
        }
        let is_right = b[109] <= 16 && table >= 24 && table.checked_add(table_len).is_some_and(|end| end <= data) && clusters >= 3 && clusters < 0xFFFF_FFF5 && table_len as u64 * 128 >= clusters as u64 + 2
            && data as u64 + ((clusters as u64) << b[109]) <= blocks && root >= 2 && root - 2 < clusters;
        if !is_right {
            return Some(Err("numbers that make no sense"));
        }
        Some(Ok(Self { serial: long(b, 100), blocks, per_cluster: 1 << b[109], table, table_len, data, clusters, root, dirty: b[106] & 2 != 0 }))
    }

    pub fn place(&self, cluster: u32) -> u64 {
        self.data as u64 + (cluster as u64 - 2) * self.per_cluster as u64
    }

    pub fn is_inside(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster - 2 < self.clusters
    }

    pub async fn entries(&self, m: &impl Medium, from: u64, mut each: impl FnMut(u32, u32)) -> Res<()> {
        let (all, mut n, mut done) = (self.clusters + 2, 0, 0);
        while n < all {
            let count = (self.table_len - done).min(PIECE);
            let bytes = read(m, from + (self.table + done) as u64, count as u64).await?;
            for e in bytes.as_chunks::<4>().0.iter().take((all - n) as usize) {
                each(n, u32::from_le_bytes(*e));
                n += 1;
            }
            done += count;
        }
        Ok(())
    }

    pub async fn next(&self, m: &impl Medium, from: u64, cluster: u32) -> Res<u32> {
        let b = read(m, from + (self.table + cluster / 128) as u64, 1).await?;
        Ok(long(&b, cluster as usize % 128 * 4))
    }

    /// The root folder: all of its chain.
    pub async fn root(&self, m: &impl Medium, from: u64) -> Res<(Vec<u32>, Vec<u8>)> {
        let (mut at, mut clusters, mut bytes) = (self.root, Vec::new(), Vec::new());
        while self.is_inside(at) {
            if clusters.len() as u64 * self.per_cluster as u64 >= 1 << 15 {
                return Err("its root folder has no end".into());
            }
            clusters.push(at);
            bytes.extend(read(m, from + self.place(at), self.per_cluster as u64).await?);
            at = self.next(m, from, at).await?;
        }
        Ok((clusters, bytes))
    }

    /// Where its map of what is used begins, as the root folder says it.
    pub fn map(&self, root: &[u8]) -> Res<u32> {
        let map = root.as_chunks::<32>().0.iter().take_while(|e| e[0] != 0).find(|e| e[0] == 0x81);
        let at = map.filter(|e| quad(&e[..], 24) >= self.clusters.div_ceil(8) as u64).map(|e| long(&e[..], 20));
        at.filter(|at| self.is_inside(*at)).ok_or("it has no map of what is used".into())
    }

    pub async fn used(&self, m: &impl Medium, from: u64, root: &[u8]) -> Res<Bits> {
        let mut at = self.map(root)?;
        // Too many of them.
        Bits::new(self.clusters)?;
        let size = self.clusters.div_ceil(8) as usize;
        let mut bytes = Vec::new();
        while bytes.len() < size {
            if !self.is_inside(at) {
                return Err("its map of what is used ends too early".into());
            }
            bytes.extend(read(m, from + self.place(at), (self.per_cluster as u64).min((size - bytes.len()).div_ceil(512) as u64)).await?);
            at = self.next(m, from, at).await?;
        }
        Ok(Bits::of(bytes, self.clusters))
    }
}

pub fn name(root: &[u8]) -> String {
    let Some(e) = root.as_chunks::<32>().0.iter().take_while(|e| e[0] != 0).find(|e| e[0] == 0x83) else { return String::new() };
    let letters = e[2..24].as_chunks::<2>().0[..e[1].min(11) as usize].iter().map(|b| u16::from_le_bytes(*b));
    crate::words(char::decode_utf16(letters).map(|c| c.unwrap_or('\u{FFFD}')))
}

/// Over the first 11 blocks: without the flags and how full it is, which change all the time.
pub fn sum(start: &[u8]) -> u32 {
    start.iter().enumerate().filter(|(i, _)| !matches!(i, 106 | 107 | 112)).fold(0u32, |sum, (_, b)| sum.rotate_right(1).wrapping_add(*b as u32))
}

/// Over the entries of one file.
pub fn set_sum(set: &[u8]) -> u16 {
    set.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |sum, (_, b)| sum.rotate_right(1).wrapping_add(*b as u16))
}
