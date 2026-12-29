//! Four words in a NEON register.
#![allow(unsafe_code)]
// SAFETY of all of it: the module only exists where NEON is there at compile time,
// and `over` stays inside an array of 64 bytes.

use core::arch::aarch64::*;

#[derive(Clone, Copy)]
pub struct Word(uint32x4_t);

impl Word {
    pub const COUNT: Self =
        Self(unsafe { core::mem::transmute::<[u32; 4], uint32x4_t>([0, 1, 2, 3]) });

    #[inline(always)]
    pub fn all(word: u32) -> Self {
        Self(unsafe { vdupq_n_u32(word) })
    }

    #[inline(always)]
    pub fn add(self, other: Self) -> Self {
        Self(unsafe { vaddq_u32(self.0, other.0) })
    }

    #[inline(always)]
    pub fn xor(self, other: Self) -> Self {
        Self(unsafe { veorq_u32(self.0, other.0) })
    }

    /// Rotates to the left.
    #[inline(always)]
    pub fn turn<const BY: i32>(self) -> Self {
        let w = self.0;
        Self(unsafe {
            match BY {
                16 => vreinterpretq_u32_u16(vrev32q_u16(vreinterpretq_u16_u32(w))),
                12 => vsriq_n_u32::<20>(vshlq_n_u32::<12>(w), w),
                8 => vsriq_n_u32::<24>(vshlq_n_u32::<8>(w), w),
                7 => vsriq_n_u32::<25>(vshlq_n_u32::<7>(w), w),
                _ => unreachable!(),
            }
        })
    }

    /// Rows become columns.
    #[inline(always)]
    pub fn across(w: [Self; 4]) -> [Self; 4] {
        unsafe {
            let wide = |v| vreinterpretq_u64_u32(v);
            let (a, b) = (vtrn1q_u32(w[0].0, w[1].0), vtrn2q_u32(w[0].0, w[1].0));
            let (c, d) = (vtrn1q_u32(w[2].0, w[3].0), vtrn2q_u32(w[2].0, w[3].0));
            [
                vtrn1q_u64(wide(a), wide(c)),
                vtrn1q_u64(wide(b), wide(d)),
                vtrn2q_u64(wide(a), wide(c)),
                vtrn2q_u64(wide(b), wide(d)),
            ]
            .map(|v| Self(vreinterpretq_u32_u64(v)))
        }
    }

    /// XORs them over bytes.
    ///
    /// The `x4` forms are always one instruction. The simple ones are a single
    /// byte at a time on targets with `strict-align`, such as `aarch64-unknown-none`.
    #[inline(always)]
    pub fn over(words: [Self; 4], data: &mut [u8; 64]) {
        let k = words.map(|w| w.0);
        unsafe {
            let old = vld1q_u8_x4(data.as_ptr());
            let new = uint8x16x4_t(
                veorq_u8(old.0, vreinterpretq_u8_u32(k[0])),
                veorq_u8(old.1, vreinterpretq_u8_u32(k[1])),
                veorq_u8(old.2, vreinterpretq_u8_u32(k[2])),
                veorq_u8(old.3, vreinterpretq_u8_u32(k[3])),
            );
            vst1q_u8_x4(data.as_mut_ptr(), new);
        }
    }
}
