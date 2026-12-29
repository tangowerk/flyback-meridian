//! What a state keeps: one walk through all values, to write them or to read them back.

use alloc::vec::Vec;

pub trait Keep {
    /// Writes these bytes, or replaces them by those that were written.
    fn bytes(&mut self, bytes: &mut [u8]);
}

impl Keep for Vec<u8> {
    fn bytes(&mut self, bytes: &mut [u8]) {
        self.extend_from_slice(bytes);
    }
}

/// Reads what was written. Too short: zeros, and `ended` says so.
pub struct Reader<'a> {
    pub left: &'a [u8],
    pub ended: bool,
}

impl<'a> Reader<'a> {
    pub fn new(left: &'a [u8]) -> Self {
        Self { left, ended: false }
    }
}

impl Keep for Reader<'_> {
    fn bytes(&mut self, bytes: &mut [u8]) {
        match self.left.split_at_checked(bytes.len()) {
            Some((now, left)) => {
                bytes.copy_from_slice(now);
                self.left = left;
            }
            None => {
                bytes.fill(0);
                self.ended = true;
            }
        }
    }
}

/// Something that can be kept.
pub trait Kept {
    fn keep(&mut self, to: &mut dyn Keep);
}

macro_rules! numbers {
    ($($number:ty)*) => {
        $(impl Kept for $number {
            fn keep(&mut self, to: &mut dyn Keep) {
                let mut bytes = self.to_le_bytes();
                to.bytes(&mut bytes);
                *self = Self::from_le_bytes(bytes);
            }
        })*
    };
}

numbers!(u8 i8 u16 u32 i32 u64 f32);

impl Kept for bool {
    fn keep(&mut self, to: &mut dyn Keep) {
        let mut byte = *self as u8;
        byte.keep(to);
        *self = byte != 0;
    }
}

impl Kept for usize {
    fn keep(&mut self, to: &mut dyn Keep) {
        let mut number = *self as u32;
        number.keep(to);
        *self = number as usize;
    }
}

impl<T: Kept, const N: usize> Kept for [T; N] {
    fn keep(&mut self, to: &mut dyn Keep) {
        self.iter_mut().for_each(|t| t.keep(to));
    }
}

impl<T: Kept + Default> Kept for Option<T> {
    fn keep(&mut self, to: &mut dyn Keep) {
        let mut is = self.is_some();
        is.keep(to);
        if is {
            self.get_or_insert_default().keep(to);
        } else {
            *self = None;
        }
    }
}

/// Up to 65,535 of them.
impl<T: Kept + Default> Kept for Vec<T> {
    fn keep(&mut self, to: &mut dyn Keep) {
        let mut len = self.len() as u16;
        len.keep(to);
        self.resize_with(len as usize, T::default);
        self.iter_mut().for_each(|t| t.keep(to));
    }
}

/// Every value named, in this order.
macro_rules! keep {
    ($to:expr; $($value:expr),* $(,)?) => {
        $($crate::keep::Kept::keep(&mut $value, $to);)*
    };
}
pub(crate) use keep;
