//! Three dimensions: meshes of flat facets, a camera, light with haze, and quads of light over them. A `Frame` says what is to be seen;
//! `chip` makes of it what the graphics chip of the Raspberry Pi 4 (V3D 4.2) needs, as bytes for given addresses, and `soft` draws the same
//! on any computer. Plain computation, so that it runs on the PC too; crates/kernel/src/v3d.rs drives the chip.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod chip;
pub mod film;
mod frame;
mod list;
mod math;
mod mesh;
mod program;
pub mod shapes;
pub mod soft;
pub mod trial;

pub use frame::{Batch, Corner, Draw, Frame, How, Kind, Light, Lights, Screen};
pub use math::{Camera, Place, V3, noise, v3};
pub use mesh::{Builder, Mesh, Vertex};
