//! "Bad Apple!!" as a shadow play in real time. A fan work based on Touhou Project, not official: see README.md.
#![no_std]
#![forbid(unsafe_code)]
// A thing to draw is a place, a size and how it is held.
#![allow(clippy::too_many_arguments)]

extern crate alloc;

pub mod dance;
pub mod figure;
pub mod play;
pub mod props;
pub mod scenery;
pub mod score;
pub mod tryout;
mod scenes;
