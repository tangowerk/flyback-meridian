//! Shadow plays, computed anew for every picture: figures are solids in three dimensions of which only the shadow is drawn, black on white or white
//! on black. Their joints go from pose to pose, cloth and hair follow by themselves. Edges are smooth, as each pixel gets as much ink as the
//! shape covers of it.
//!
//! What a play shows and what it sounds like isn't here: whoever makes one builds a [`Sheet`] for every picture and lets a [`Press`] print it,
//! and writes a score for the [`synth::Synth`]. No files, no pictures, no recordings.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod body;
pub mod cloth;
pub mod curve;
pub mod letters;
pub mod look;
pub mod math;
pub mod press;
pub mod sheet;
pub mod solid;
pub mod synth;

pub use math::{P2, V3, p2, v3};
pub use press::{Hands, Press};
pub use sheet::{Ink, Sheet};
pub use solid::{Blob, Camera};
