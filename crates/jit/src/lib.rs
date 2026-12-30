//! What translators of processors have in common: [`Asm`] makes instructions of the Pi's processor, [`Zone`] is the memory they run in.
//!
//! Each system has a translator of its own, beside its interpreter: there is no language in between that all of them would share, because to
//! translate has to be quick, too. What the 486 showed about it:
//!
//! - The interpreter stays. It runs what is rare, what goes wrong, and all computers that aren't a Pi; and it says what is right.
//! - Code is only made of what has run some times.
//! - Whatever changes later (where a block goes on, numbers that a program writes into its own instructions) is data beside the code: to
//!   change data costs nothing, to change code means to clean caches.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod asm;
mod zone;

pub use asm::{Asm, Cond, Label, Reg, Shift, Size, ZR};
pub use zone::Zone;
