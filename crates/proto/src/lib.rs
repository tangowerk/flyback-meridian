//! Wire protocol between a sender, such as luneo, and the luneo-beam receiver.
//!
//! UDP, little endian. The picture travels as blocks of lines. Each block is encoded on its own (raw or an LZ4
//! block) and cut into fragments of [`FRAGMENT`] bytes, so a lost packet costs one block, not a frame, and the
//! receiver can show lines before the frame is complete.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod assemble;
mod audio;
mod dither;
pub mod lz4;
mod mode;
mod pacer;
mod packet;
mod shape;
mod signal;

pub use assemble::{Assembler, Block};
pub use audio::*;
pub use dither::{dither, dithers_alike};
pub use mode::{Mode, Scart, Timing};
pub use pacer::{OVERTAKEN, Pacer, RESERVE_US, Start};
pub use packet::*;
pub use shape::Shape;
pub use signal::{Place, Signal, split};
