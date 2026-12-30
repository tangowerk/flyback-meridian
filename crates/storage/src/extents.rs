//! Blocks that are to be written, in the pieces in which they came: nobody copies them until they go to the device.

use crate::port::BLOCK;
use alloc::{collections::BTreeMap, rc::Rc};

/// `count` blocks of `data` from byte `from` on.
#[derive(Clone)]
struct Piece {
    count: u32,
    data: Rc<[u8]>,
    from: usize,
}

impl Piece {
    fn bytes(&self) -> &[u8] {
        &self.data[self.from..][..self.count as usize * BLOCK]
    }

    /// Without its first `n` blocks.
    fn behind(&self, n: u32) -> Self {
        Self { count: self.count - n, data: self.data.clone(), from: self.from + n as usize * BLOCK }
    }
}

/// No two of them have the same block.
#[derive(Clone, Default)]
pub struct Extents {
    all: BTreeMap<u64, Piece>,
    blocks: usize,
}

impl Extents {
    pub fn len(&self) -> usize {
        self.blocks
    }

    pub fn is_empty(&self) -> bool {
        self.blocks == 0
    }

    /// The new ones count.
    pub fn put(&mut self, at: u64, count: u32, data: Rc<[u8]>, from: usize) {
        self.insert(at, Piece { count, data, from });
    }

    fn insert(&mut self, at: u64, piece: Piece) {
        let end = at + piece.count as u64;
        // The last one that begins before the end of the new one, as long as there is one that reaches into it.
        while let Some((&old_at, old)) = self.all.range(..end).next_back()
            && old_at + old.count as u64 > at
        {
            let Some(old) = self.all.remove(&old_at) else { break };
            self.blocks -= old.count as usize;
            let old_end = old_at + old.count as u64;
            if old_end > end {
                self.add(end, old.behind((end - old_at) as u32));
            }
            if old_at < at {
                self.add(old_at, Piece { count: (at - old_at) as u32, ..old });
            }
        }
        self.add(at, piece);
    }

    fn add(&mut self, at: u64, piece: Piece) {
        self.blocks += piece.count as usize;
        self.all.insert(at, piece);
    }

    pub fn get(&self, at: u64) -> Option<&[u8; BLOCK]> {
        let (from, piece) = self.all.range(..=at).next_back()?;
        let i = (at - from) as usize;
        piece.bytes().as_chunks().0.get(i)
    }

    /// Where the first one from `at` on begins, else the first of all, and how many follow each other from there, `most` at most.
    pub fn run(&self, at: u64, most: u32) -> Option<(u64, u32)> {
        // It may be in the middle of a piece.
        let from = match self.get(at) {
            Some(_) => at,
            None => self.all.range(at..).next().or_else(|| self.all.first_key_value()).map(|(from, _)| *from)?,
        };
        let begin = self.all.range(..=from).next_back().map_or(from, |(at, _)| *at);
        let mut end = from;
        for (at, piece) in self.all.range(begin..) {
            if *at > end || end >= from + most as u64 {
                break;
            }
            end = at + piece.count as u64;
        }
        Some((from, (end - from).min(most as u64) as u32))
    }

    /// Takes out what `run` has found.
    pub fn take(&mut self, at: u64, count: u32) -> Self {
        let (mut taken, end) = (Self::default(), at + count as u64);
        while let Some((&old_at, old)) = self.all.range(..end).next_back()
            && old_at + old.count as u64 > at
        {
            let Some(old) = self.all.remove(&old_at) else { break };
            self.blocks -= old.count as usize;
            let old_end = old_at + old.count as u64;
            if old_end > end {
                self.add(end, old.behind((end - old_at) as u32));
            }
            if old_at < at {
                self.add(old_at, Piece { count: (at - old_at) as u32, ..old.clone() });
            }
            let first = at.max(old_at);
            let inside = old.behind((first - old_at) as u32);
            taken.add(first, Piece { count: (end.min(old_end) - first) as u32, ..inside });
        }
        taken
    }

    /// Without the blocks of `other`.
    pub fn remove(&mut self, other: &Self) {
        other.all.iter().for_each(|(at, piece)| _ = self.take(*at, piece.count));
    }

    /// Adds those of `newer`, which count.
    pub fn cover(&mut self, newer: Self) {
        newer.all.into_iter().for_each(|(at, piece)| self.insert(at, piece));
    }

    /// Those between two blocks, as pieces of bytes.
    pub fn between(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, &[u8])> {
        let begin = self.all.range(..=from).next_back().map_or(from, |(at, _)| *at);
        self.all.range(begin..to.max(begin)).filter_map(move |(at, piece)| {
            let (first, end) = (from.max(*at), to.min(at + piece.count as u64));
            (first < end).then(|| (first, &piece.bytes()[(first - at) as usize * BLOCK..(end - at) as usize * BLOCK]))
        })
    }

    /// Every one of them.
    pub fn blocks(&self) -> impl Iterator<Item = (u64, &[u8; BLOCK])> {
        self.all.iter().flat_map(|(at, piece)| (*at..).zip(piece.bytes().as_chunks().0))
    }

    /// For tests: every block with its first byte.
    #[cfg(test)]
    fn list(&self) -> alloc::vec::Vec<(u64, u8)> {
        self.between(0, u64::MAX).flat_map(|(at, b)| b.chunks(BLOCK).zip(at..).map(|(b, at)| (at, b[0])).collect::<alloc::vec::Vec<_>>()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    /// Against a plain table of blocks.
    #[test]
    fn as_if_each_block_were_alone() {
        let mut seed = 5u32;
        let mut random = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        let (mut e, mut plain) = (Extents::default(), BTreeMap::new());
        let mut taken_all = 0;
        for i in 0..20_000u32 {
            let (at, count, value) = (random(60) as u64, 1 + random(12), i as u8);
            match random(4) {
                0 | 1 => {
                    // Two blocks of something else before.
                    let mut data = vec![0xEE; 1024];
                    data.resize(1024 + count as usize * BLOCK, value);
                    e.put(at, count, data.into(), 1024);
                    (at..at + count as u64).for_each(|b| _ = plain.insert(b, value));
                }
                2 => {
                    let run = e.run(at, count);
                    let from = plain.range(at..).next().or(plain.first_key_value()).map(|(b, _)| *b);
                    assert_eq!(run, from.map(|f| (f, (f..f + count as u64).take_while(|b| plain.contains_key(b)).count() as u32)));
                    if let Some((at, count)) = run {
                        let taken = e.take(at, count);
                        assert_eq!(taken.list(), (at..at + count as u64).map(|b| (b, plain.remove(&b).unwrap())).collect::<Vec<_>>());
                        assert_eq!(taken.len(), count as usize);
                        taken_all += 1;
                    }
                }
                _ => {
                    let mut newer = Extents::default();
                    newer.put(at, count, vec![value; count as usize * BLOCK].into(), 0);
                    (at..at + count as u64).for_each(|b| _ = plain.insert(b, value));
                    e.cover(newer);
                }
            }
            assert_eq!((e.list(), e.len(), e.is_empty()), (plain.iter().map(|(a, b)| (*a, *b)).collect(), plain.len(), plain.is_empty()));
            assert_eq!(e.get(at).map(|b| (b[0], b[511])), plain.get(&at).map(|b| (*b, *b)));
            let some: Vec<u64> = e.between(at, at + count as u64).flat_map(|(at, b)| at..at + (b.len() / BLOCK) as u64).collect();
            assert_eq!(some, plain.range(at..at + count as u64).map(|(b, _)| *b).collect::<Vec<_>>());
        }
        assert!(taken_all > 1000);
    }
}
