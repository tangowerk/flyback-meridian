//! The whole machine as bytes and back, without ROMs. Every struct names its fields once, in `kept!`, for both ways: one that is forgotten doesn't
//! compile. Without a sum and a version: whoever keeps states adds these. As anybody may have written them, `Vectrex::restored` looks at all
//! that something is counted with.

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
            #[inline(never)]
            fn keep(&mut self, k: &mut Keeper) {
                let mut bytes = self.to_le_bytes();
                k.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }
        }
    )*};
}
numbers!(u8 i8 u16 i16 u32 i32 u64);

impl Keep for f32 {
    /// One that isn't a number, or larger than any here can be, is nobody's.
    fn keep(&mut self, k: &mut Keeper) {
        let mut bytes = self.to_le_bytes();
        k.bytes(&mut bytes);
        *self = Self::from_le_bytes(bytes);
        k.refuse_if(!self.is_finite() || self.abs() > 1e6);
    }
}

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

impl Keep for flyback_ay::Psg {
    fn keep(&mut self, k: &mut Keeper) {
        let mut bytes = self.to_bytes();
        k.bytes(&mut bytes);
        match Self::from_bytes(&bytes) {
            Some(psg) => *self = psg,
            None => k.refuse_if(true),
        }
    }
}

/// The fields of a struct; behind `;` those that aren't kept.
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
pub(crate) use kept;
