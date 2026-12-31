//! A machine as bytes and back. Every struct names its fields once, in [`kept!`], for both ways: one that is forgotten
//! doesn't compile. Without a sum and a version: whoever keeps states adds these.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::VecDeque, vec::Vec};

/// What repeats in memory that a test of it has filled, in bytes: a Macintosh writes three words that aren't the same.
const PATTERN: usize = 12;
const PAGE: usize = 0x1000;

fn repeats(page: &[u8]) -> bool {
    page.len() == PAGE && page[PATTERN..PATTERN + 16] == page[..16] && page[PATTERN..] == page[..PAGE - PATTERN]
}

/// Of a report with all that a guest says of itself.
const FRONT: usize = 16 << 10;

/// Looks at a cache line at a time, without asking about every word.
fn is_empty(page: &[u8]) -> bool {
    let (lines, rest) = page.as_chunks::<64>();
    lines.iter().all(|line| line.as_chunks::<8>().0.iter().fold(0, |all, word| all | u64::from_le_bytes(*word)) == 0) && rest.iter().all(|b| *b == 0)
}

enum Way<'a> {
    Out(Vec<u8>),
    In(&'a [u8]),
}

pub struct Keeper<'a> {
    way: Way<'a>,
    /// There was too little, or something that can't be.
    bad: bool,
    /// So many bytes a writer may make.
    most: usize,
}

impl<'a> Keeper<'a> {
    /// Goes on behind what is in it.
    pub fn writer(out: Vec<u8>) -> Keeper<'static> {
        Self::writer_up_to(out, usize::MAX)
    }

    /// The same, but memory that would make it longer than `most`, or for which there is no room, is left out: then it isn't done.
    pub fn writer_up_to(out: Vec<u8>, most: usize) -> Keeper<'static> {
        Keeper { way: Way::Out(out), bad: false, most }
    }

    pub fn reader(bytes: &'a [u8]) -> Self {
        Self { way: Way::In(bytes), bad: false, most: 0 }
    }

    pub fn written(self) -> Vec<u8> {
        if let Way::Out(out) = self.way { out } else { Vec::new() }
    }

    pub fn is_reading(&self) -> bool {
        matches!(self.way, Way::In(_))
    }

    /// All was there, and nothing is left.
    pub fn is_done(&self) -> bool {
        !self.bad && matches!(self.way, Way::Out(_) | Way::In([]))
    }

    pub fn refuse_if(&mut self, bad: bool) {
        self.bad |= bad;
    }

    pub fn bytes(&mut self, bytes: &mut [u8]) {
        match &mut self.way {
            Way::Out(out) => out.extend_from_slice(bytes),
            Way::In(rest) => match rest.split_at_checked(bytes.len()) {
                Some((now, more)) => {
                    bytes.copy_from_slice(now);
                    *rest = more;
                }
                None => self.bad = true,
            },
        }
    }

    /// Plain memory in whole pages of 4 KB; most of it is often empty. A writer's `Vec` grows only once: there may be no room for more.
    /// It keeps a little for whoever puts something in front.
    pub fn memory(&mut self, memory: &mut [u8]) {
        // Which pages have anything in them: found once, as reading all of a large memory takes most of the time.
        let mut used = Vec::new();
        if let Way::Out(out) = &mut self.way {
            used.extend(memory.chunks(8 << 12).map(|pages| pages.chunks(0x1000).enumerate().fold(0, |all, (i, p)| all | (!is_empty(p) as u8) << i)));
            out.reserve_exact(FRONT + used.len() + used.iter().map(|u| u.count_ones() as usize).sum::<usize>() * 0x1000);
        }
        let mut used = used.into_iter();
        for pages in memory.chunks_mut(8 << 12) {
            let mut used = [used.next().unwrap_or(0)];
            self.bytes(&mut used);
            for (i, page) in pages.chunks_mut(0x1000).enumerate() {
                if used[0] & 1 << i != 0 {
                    self.bytes(page);
                } else if self.is_reading() {
                    page.fill(0);
                }
            }
        }
    }

    /// Whether exactly this much memory is what is left, and all before was good.
    pub fn is_memory(&self, size: usize) -> bool {
        let Way::In(mut rest) = self.way else { return false };
        for n in 0..size.div_ceil(8 * PAGE) {
            let pages = (size - n * 8 * PAGE).div_ceil(PAGE).min(8);
            let Some((used, more)) = rest.split_first() else { return false };
            let Some(more) = more.get(used.count_ones() as usize * PAGE..) else { return false };
            if (*used as u32) >> pages != 0 {
                return false;
            }
            rest = more;
        }
        !self.bad && rest.is_empty() && size.is_multiple_of(PAGE)
    }

    /// As [`Keeper::memory`], for a memory that is full of a pattern where nobody has used it: such pages take few bytes too.
    pub fn filled_memory(&mut self, memory: &mut [u8]) {
        let mut kinds = Vec::new();
        if let Way::Out(out) = &mut self.way {
            kinds.extend(memory.chunks(8 * PAGE).map(|pages| {
                pages.chunks(PAGE).enumerate().fold([0u8; 2], |[full, filled], (i, p)| match () {
                    _ if is_empty(p) => [full, filled],
                    _ if repeats(p) => [full, filled | 1 << i],
                    _ => [full | 1 << i, filled],
                })
            }));
            let of = |which: usize| kinds.iter().map(|k| k[which].count_ones() as usize).sum::<usize>();
            let all = FRONT + 2 * kinds.len() + of(0) * PAGE + of(1) * PATTERN;
            if out.len() + all > self.most || out.try_reserve_exact(all).is_err() {
                self.bad = true;
                return;
            }
        }
        let mut kinds = kinds.into_iter();
        for pages in memory.chunks_mut(8 * PAGE) {
            let mut kind = kinds.next().unwrap_or([0; 2]);
            self.bytes(&mut kind);
            for (i, page) in pages.chunks_mut(PAGE).enumerate() {
                if kind[0] & 1 << i != 0 {
                    self.bytes(page);
                } else if kind[1] & 1 << i != 0 && page.len() == PAGE {
                    self.bytes(&mut page[..PATTERN]);
                    if self.is_reading() {
                        let mut done = PATTERN;
                        while done < PAGE {
                            let n = done.min(PAGE - done);
                            page.copy_within(..n, done);
                            done += n;
                        }
                    }
                } else if self.is_reading() {
                    page.fill(0);
                }
            }
        }
    }

    /// Whether exactly this much of [`Keeper::filled_memory`] is what is left, for several pieces, and all before was good.
    pub fn are_filled(&self, sizes: impl Iterator<Item = usize>) -> bool {
        let Way::In(mut rest) = self.way else { return false };
        for size in sizes {
            for n in 0..size.div_ceil(8 * PAGE) {
                let pages = (size - n * 8 * PAGE).div_ceil(PAGE).min(8);
                let Some(([full, filled], more)) = rest.split_first_chunk::<2>() else { return false };
                let bytes = full.count_ones() as usize * PAGE + filled.count_ones() as usize * PATTERN;
                let Some(more) = more.get(bytes..) else { return false };
                if full & filled != 0 || ((full | filled) as u32) >> pages != 0 {
                    return false;
                }
                rest = more;
            }
            if !size.is_multiple_of(PAGE) {
                return false;
            }
        }
        !self.bad && rest.is_empty()
    }

    /// How many there are of something, each at least a byte.
    pub fn count(&mut self, now: usize) -> usize {
        let mut n = now as u32;
        n.keep(self);
        if let Way::In(rest) = &self.way
            && n as usize > rest.len()
        {
            self.bad = true;
            return 0;
        }
        n as usize
    }
}

pub trait Keep {
    fn keep(&mut self, k: &mut Keeper);
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Keep for $t {
            // Small rather than quick: hundreds of fields.
            #[inline(never)]
            fn keep(&mut self, k: &mut Keeper) {
                let mut bytes = self.to_le_bytes();
                k.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }
        }
    )*};
}
numbers!(u8 i8 u16 i16 u32 i32 u64 i64 u128);

impl Keep for usize {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u64;
        n.keep(k);
        *self = n as usize;
    }
}

impl Keep for bool {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u8;
        n.keep(k);
        *self = n != 0;
    }
}

impl<A: Keep, B: Keep> Keep for (A, B) {
    fn keep(&mut self, k: &mut Keeper) {
        self.0.keep(k);
        self.1.keep(k);
    }
}

impl<T: Keep, const N: usize> Keep for [T; N] {
    fn keep(&mut self, k: &mut Keeper) {
        self.iter_mut().for_each(|t| t.keep(k));
    }
}

impl<T: Keep + Default> Keep for Option<T> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut is = self.is_some();
        is.keep(k);
        if is { self.get_or_insert_default().keep(k) } else { *self = None }
    }
}

impl Keep for Vec<u8> {
    fn keep(&mut self, k: &mut Keeper) {
        let n = k.count(self.len());
        self.resize(n, 0);
        k.bytes(self);
    }
}

impl Keep for VecDeque<u8> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut all: Vec<u8> = self.iter().copied().collect();
        all.keep(k);
        *self = all.into();
    }
}

impl Keep for VecDeque<i16> {
    fn keep(&mut self, k: &mut Keeper) {
        let mut all: Vec<u8> = self.iter().flat_map(|v| v.to_le_bytes()).collect();
        all.keep(k);
        *self = all.as_chunks::<2>().0.iter().map(|v| i16::from_le_bytes(*v)).collect();
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
#[macro_export]
macro_rules! kept {
    ($t:ty { $($field:ident)* $(; $($not:ident)*)? }) => {
        impl $crate::Keep for $t {
            fn keep(&mut self, k: &mut $crate::Keeper) {
                let Self { $($field,)* $($($not: _,)*)? } = self;
                $($crate::Keep::keep($field, k);)*
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_comes_back() {
        // Empty, full, filled with a pattern, nearly so, and the pattern in another phase; two pages behind the last eight.
        let mut memory = alloc::vec![0u8; 10 * PAGE];
        let mut n = 1u32;
        memory[PAGE..2 * PAGE].fill_with(|| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (n >> 16) as u8
        });
        for (i, b) in memory[2 * PAGE..5 * PAGE].iter_mut().enumerate() {
            *b = [0xDB, 0x6D, 0xB6][i / 4 % 3] ^ (i % 4) as u8;
        }
        memory[4 * PAGE - 1] ^= 1;
        memory[9 * PAGE..].fill(7);
        let mut k = Keeper::writer(alloc::vec![5]);
        k.filled_memory(&mut memory.clone());
        let written = k.written();
        assert_eq!(written.len(), 1 + 2 * 2 + 2 * PAGE + 3 * PATTERN);
        let mut other = alloc::vec![9u8; memory.len()];
        let mut k = Keeper::reader(&written[1..]);
        assert!(k.are_filled([memory.len()].into_iter()) && !k.are_filled([memory.len() + 8 * PAGE].into_iter()));
        k.filled_memory(&mut other);
        assert!(k.is_done() && other == memory);
        // One byte less or more, and a page that is both.
        assert!(!Keeper::reader(&written[1..written.len() - 1]).are_filled([memory.len()].into_iter()));
        assert!(!Keeper::reader(&written).are_filled([memory.len()].into_iter()));
        let mut both = written[1..].to_vec();
        both[1] |= both[0];
        assert!(!Keeper::reader(&both).are_filled([memory.len()].into_iter()));
    }
}
