//! Plays tracker modules, the music of the Amiga and the PCs after it: XM (FastTracker 2) and MOD (ProTracker and its relatives with
//! more channels). For the start screen and for the music player. Plain computation: the same song always gives the same samples.
//!
//! A file becomes a [`Song`], a [`Player`] plays it. Files are untrusted only in so far as no content can cause a panic. Another kind of
//! music (SID) would be a player of its own beside this one.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod channel;
mod flow;
mod keep;
#[cfg(any(test, feature = "make"))]
pub mod make;
mod player;
mod song;
mod spectrum;

pub use keep::{Keep, Kept, Reader};
pub use player::{Player, Waves};
pub use song::{Cell, Loop, Mark, Song};
pub use spectrum::{BARS, Bar, Spectrum};

/// 127 * sine, 256 steps per turn (Bhaskara's approximation).
const fn sine_table() -> [i8; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 128 {
        let p = i * (128 - i);
        let value = (127 * 16 * p / (5 * 128 * 128 - 4 * p)) as i8;
        table[i as usize] = value;
        table[i as usize + 128] = -value;
        i += 1;
    }
    table
}

pub static SINE: [i8; 256] = sine_table();
