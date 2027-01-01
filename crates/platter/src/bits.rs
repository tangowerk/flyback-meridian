//! One bit for each cluster.

use crate::Res;
use alloc::{vec, vec::Vec};

/// 64 million clusters: 8 MB here. With 32 KB each that is 2 TB.
pub const MOST: u32 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bits {
    bytes: Vec<u8>,
    len: u32,
}

impl Bits {
    pub fn new(len: u32) -> Res<Self> {
        if len > MOST {
            return Err("it has too many clusters to be looked through here".into());
        }
        Ok(Self { bytes: vec![0; len.div_ceil(8) as usize], len })
    }

    /// As exFAT has them on the disk. What is behind the last one counts as nothing.
    pub fn of(mut bytes: Vec<u8>, len: u32) -> Self {
        bytes.resize(len.div_ceil(8) as usize, 0);
        if !len.is_multiple_of(8) && let Some(last) = bytes.last_mut() {
            *last &= (1 << (len % 8)) - 1;
        }
        Self { bytes, len }
    }

    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn get(&self, i: u32) -> bool {
        i < self.len && self.bytes[i as usize / 8] >> (i % 8) & 1 == 1
    }

    /// What it was before.
    pub fn set(&mut self, i: u32, to: bool) -> bool {
        let was = self.get(i);
        if i < self.len {
            let b = &mut self.bytes[i as usize / 8];
            *b = *b & !(1 << (i % 8)) | (to as u8) << (i % 8);
        }
        was
    }

    pub fn count(&self) -> u32 {
        self.bytes.iter().map(|b| b.count_ones()).sum()
    }

    /// The first place from `from` on where so many are free, all before `end`.
    pub fn room(&self, from: u32, end: u32, count: u32) -> Option<u32> {
        let (mut at, mut n) = (from, 0);
        for i in from..end.min(self.len) {
            if self.get(i) {
                (at, n) = (i + 1, 0);
            } else {
                n += 1;
                if n == count {
                    return Some(at);
                }
            }
        }
        None
    }
}
