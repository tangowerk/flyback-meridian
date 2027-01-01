//! What Flyback itself sounds like: short signals for events, the ticks of an old terminal, and whatever longer brings its own `Voice`. All of it is
//! computed, sample by sample, there is no recording. `Desk` is where it comes together, and what goes to the output.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

mod desk;
mod event;
mod parts;
mod tick;

pub use desk::{Desk, LEVELS, Level};
pub use event::Event;
pub use parts::{Filter, Noise, Phase, fade, power, saw, sine, square, triangle};
pub use tick::{KINDS, Kind, Manner, Tick};

/// Samples per second.
pub const RATE: u32 = 48_000;

/// A longer sound that computes itself. It is asked for each sample in its turn, 48000 times a second on the core that does everything else, too:
/// some multiplications each, no loops over buffers.
pub trait Voice {
    /// From -1 to 1, where 0.2 is as loud as an event. `None`: it is over.
    fn next(&mut self) -> Option<f32>;
}
