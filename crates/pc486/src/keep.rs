//! A machine as bytes and back. Every struct names its fields once, in [`kept!`](crate::kept), for both ways: one that is forgotten
//! doesn't compile. Without a sum and a version: whoever keeps states adds these.

use alloc::{collections::VecDeque, vec::Vec};

use crate::segments::Segment;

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
}

impl<'a> Keeper<'a> {
    /// Goes on behind what is in it.
    pub fn writer(out: Vec<u8>) -> Keeper<'static> {
        Keeper { way: Way::Out(out), bad: false }
    }

    pub fn reader(bytes: &'a [u8]) -> Self {
        Self { way: Way::In(bytes), bad: false }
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
        for n in 0..size.div_ceil(8 << 12) {
            let pages = (size - n * (8 << 12)).div_ceil(0x1000).min(8);
            let Some((used, more)) = rest.split_first() else { return false };
            let Some(more) = more.get(used.count_ones() as usize * 0x1000..) else { return false };
            if (*used as u32) >> pages != 0 {
                return false;
            }
            rest = more;
        }
        !self.bad && rest.is_empty() && size.is_multiple_of(0x1000)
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
numbers!(u8 i8 u16 i16 u32 i32 u64 i64);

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

/// Several fields at once.
pub(crate) trait KeepAll {
    fn keep_all(self, k: &mut Keeper);
}

impl<A: Keep, B: Keep, C: Keep, D: Keep, E: Keep> KeepAll for (&mut A, &mut B, &mut C, &mut D, &mut E) {
    fn keep_all(self, k: &mut Keeper) {
        self.0.keep(k);
        self.1.keep(k);
        self.2.keep(k);
        self.3.keep(k);
        self.4.keep(k);
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
#[macro_export]
macro_rules! kept {
    ($t:ty { $($field:ident)* $(; $($not:ident)*)? }) => {
        impl $crate::keep::Keep for $t {
            fn keep(&mut self, k: &mut $crate::keep::Keeper) {
                let Self { $($field,)* $($($not: _,)*)? } = self;
                $($crate::keep::Keep::keep($field, k);)*
            }
        }
    };
}

kept!(crate::flags::Flags { result twist carry overflow adjust kept });
kept!(Segment { selector access base limit readable writable });
kept!(crate::float::Float { mant head });
