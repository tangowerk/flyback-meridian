//! Not from badline: what the standard library gives and core doesn't (scripts/sync-badline.sh).
#![allow(unused_imports)]

pub use alloc::{
    borrow::ToOwned,
    boxed::Box,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

/// The functions of `f32` and `f64` that need a library. They may differ from the PC's in the last bit;
/// crates/emu-check proves that nothing of it is seen or heard.
#[allow(dead_code)]
pub trait Float: Sized {
    fn round(self) -> Self;
    fn floor(self) -> Self;
    fn ceil(self) -> Self;
    fn trunc(self) -> Self;
    fn sqrt(self) -> Self;
    fn exp(self) -> Self;
    fn ln(self) -> Self;
    fn ln_1p(self) -> Self;
    fn log10(self) -> Self;
    fn powf(self, n: Self) -> Self;
    fn powi(self, n: i32) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
}

macro_rules! float {
    ($t:ty, $($name:ident $lib:ident),*; $pow:ident) => {
        impl Float for $t {
            $(#[inline]
            fn $name(self) -> Self {
                libm::$lib(self)
            })*
            #[inline]
            fn powf(self, n: Self) -> Self {
                libm::$pow(self, n)
            }
            /// By squaring, as the compiler's own library does it: the same bits.
            fn powi(self, n: i32) -> Self {
                let (mut base, mut left, mut r) = (self, n.unsigned_abs(), 1.0);
                while left > 0 {
                    if left & 1 != 0 {
                        r *= base;
                    }
                    left >>= 1;
                    base *= base;
                }
                if n < 0 { 1.0 / r } else { r }
            }
        }
    };
}

float!(f64, round round, floor floor, ceil ceil, trunc trunc, sqrt sqrt, exp exp, ln log, ln_1p log1p, log10 log10, sin sin, cos cos; pow);
float!(f32, round roundf, floor floorf, ceil ceilf, trunc truncf, sqrt sqrtf, exp expf, ln logf, ln_1p log1pf, log10 log10f, sin sinf, cos cosf; powf);
