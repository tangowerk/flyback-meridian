//! The whole machine as bytes and back, without the cartridge's ROM: as in crates/nes. Every struct names its fields once, in `kept!`, for both ways: one that
//! is forgotten doesn't compile. Without a sum and a version: whoever keeps states adds these.

use alloc::vec::Vec;

pub(crate) enum Keeper<'a> {
    Out(Vec<u8>),
    In { rest: &'a [u8], bad: bool },
}

impl Keeper<'_> {
    /// As many as there are: how many isn't said.
    pub(crate) fn bytes(&mut self, bytes: &mut [u8]) {
        match self {
            Keeper::Out(out) => out.extend(&*bytes),
            Keeper::In { rest, bad } => match rest.split_at_checked(bytes.len()) {
                Some((now, more)) => {
                    bytes.copy_from_slice(now);
                    *rest = more;
                }
                None => *bad = true,
            },
        }
    }

    /// At most `most` of them.
    pub(crate) fn list<T: Keep + Clone + Default>(&mut self, all: &mut Vec<T>, most: usize) {
        let mut count = all.len() as u32;
        count.keep(self);
        if count as usize > most {
            return self.refuse_if(true);
        }
        all.resize(count as usize, T::default());
        all.iter_mut().for_each(|one| one.keep(self));
    }

    pub(crate) fn refuse_if(&mut self, is: bool) {
        if let Keeper::In { bad, .. } = self {
            *bad |= is;
        }
    }
}

pub(crate) trait Keep {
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
numbers!(u8 i8 u16 i16 i32 u32 i64 u64 f32);

impl Keep for bool {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u8;
        n.keep(k);
        *self = n != 0;
    }
}

impl<T: Keep, const N: usize> Keep for [T; N] {
    fn keep(&mut self, k: &mut Keeper) {
        self.iter_mut().for_each(|t| t.keep(k));
    }
}

impl<const N: usize> Keep for alloc::boxed::Box<[u8; N]> {
    fn keep(&mut self, k: &mut Keeper) {
        k.bytes(&mut self[..]);
    }
}

/// Ends of pictures that wait, and the sound that belongs to them: more than nobody ever has.
impl Keep for Vec<u32> {
    fn keep(&mut self, k: &mut Keeper) {
        k.list(self, 64);
    }
}

impl Keep for Vec<[i16; 2]> {
    fn keep(&mut self, k: &mut Keeper) {
        k.list(self, 64 * 1024);
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
macro_rules! kept {
    ($t:ty { $($field:ident)* $(; $($not:ident)*)? }) => {
        impl $crate::state::Keep for $t {
            fn keep(&mut self, k: &mut $crate::state::Keeper) {
                let Self { $($field,)* $($($not: _,)*)? } = self;
                let _ = &k;
                $($crate::state::Keep::keep($field, k);)*
            }
        }
    };
}
pub(crate) use kept;
