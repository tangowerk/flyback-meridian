//! Effects that make an HDMI display look like a tube, as the graphics chip of the Raspberry Pi 4 (V3D 4.2) draws them:
//! what there is to choose, the jobs compiled on a PC (tools/shaders) and the layout of its textures. Plain computation,
//! so that it runs on the PC too; crates/kernel/src/v3d.rs drives the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod demo;
mod effect;
mod fit;
mod job;
mod plain;
pub mod tiles;

pub use effect::{Control, Effect, Look, VALUES};
pub use fit::Fit;
pub use job::{Job, Jobs, Patch};
pub use plain::plain;
