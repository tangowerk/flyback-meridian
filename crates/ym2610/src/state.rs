//! A chip or a whole machine as bytes and back, without ROMs. Every struct names its fields once, in `kept!`, for both ways: one that is
//! forgotten doesn't compile. Without a sum and a version: whoever keeps states adds these.

use alloc::vec::Vec;

pub enum Keeper<'a> {
    Out(Vec<u8>),
    In { rest: &'a [u8], bad: bool },
}

impl Keeper<'_> {
    /// As many as there are: how many isn't said.
    pub fn bytes(&mut self, bytes: &mut [u8]) {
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

    pub fn refuse_if(&mut self, is: bool) {
        if let Keeper::In { bad, .. } = self {
            *bad |= is;
        }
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
numbers!(u8 i8 u16 i16 i32 u32 i64 u64);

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

/// Memory: as much as there is, how much isn't said.
impl Keep for Vec<u8> {
    fn keep(&mut self, k: &mut Keeper) {
        k.bytes(self);
    }
}

impl Keep for Vec<u16> {
    fn keep(&mut self, k: &mut Keeper) {
        match k {
            Keeper::Out(out) => {
                let from = out.len();
                out.resize(from + 2 * self.len(), 0);
                out[from..].as_chunks_mut::<2>().0.iter_mut().zip(self).for_each(|(b, w)| *b = w.to_le_bytes());
            }
            Keeper::In { rest, bad } => match rest.split_at_checked(2 * self.len()) {
                Some((now, more)) => {
                    self.iter_mut().zip(now.as_chunks::<2>().0).for_each(|(w, b)| *w = u16::from_le_bytes(*b));
                    *rest = more;
                }
                None => *bad = true,
            },
        }
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
#[macro_export]
macro_rules! kept {
    ($t:ty { $($field:ident)* $(; $($not:ident)*)? }) => {
        impl $crate::state::Keep for $t {
            fn keep(&mut self, k: &mut $crate::state::Keeper) {
                let Self { $($field,)* $($($not: _,)*)? } = self;
                $($crate::state::Keep::keep($field, k);)*
            }
        }
    };
}
pub use kept;
