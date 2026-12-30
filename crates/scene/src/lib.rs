//! Three dimensions: what the graphics chip of the Raspberry Pi 4 (V3D 4.2) needs to draw a film, as bytes for given addresses. Plain computation, so that it runs on
//! the PC too. Who drives the chip: crates/kernel/src/chip.rs, for an app from a file.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod film;
mod list;
mod math;

pub use math::{Camera, Place, V3, v3};
