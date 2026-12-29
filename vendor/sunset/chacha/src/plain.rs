//! Four words without vector instructions.

use core::array::from_fn;

#[derive(Clone, Copy)]
pub struct Word([u32; 4]);

impl Word {
    pub const COUNT: Self = Self([0, 1, 2, 3]);

    #[inline(always)]
    pub fn all(word: u32) -> Self {
        Self([word; 4])
    }

    #[inline(always)]
    pub fn add(self, other: Self) -> Self {
        Self(from_fn(|i| self.0[i].wrapping_add(other.0[i])))
    }

    #[inline(always)]
    pub fn xor(self, other: Self) -> Self {
        Self(from_fn(|i| self.0[i] ^ other.0[i]))
    }

    /// Rotates to the left.
    #[inline(always)]
    pub fn turn<const BY: i32>(self) -> Self {
        Self(self.0.map(|w| w.rotate_left(BY as u32)))
    }

    /// Rows become columns.
    #[inline(always)]
    pub fn across(w: [Self; 4]) -> [Self; 4] {
        from_fn(|to| Self(from_fn(|from| w[from].0[to])))
    }

    /// XORs them over bytes.
    #[inline(always)]
    pub fn over(words: [Self; 4], data: &mut [u8; 64]) {
        let words = words.iter().flat_map(|w| w.0);
        for (d, k) in data.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *d = (u32::from_le_bytes(*d) ^ k).to_le_bytes();
        }
    }
}
