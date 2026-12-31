//! A modem without a telephone line: a computer at its serial port talks to it with Hayes commands (`ATDT bbs.example:6400`), and whoever has the
//! network makes the call. It knows no addresses and no sockets: it queues [`Event`]s and is told what came of them. All of it is plain computation in the
//! time of the one who asks, so a machine with it stays the same each time.
//!
//! - [`Modem`]: commands, registers, result codes, `+++`, and the speed of the line, which really paces the bytes.
//! - [`Course`]: what a call sounds like from the dial tone on, and when it is through; [`Speaker`] computes the sound.
//! - [`Book`]: the list of `dial`, where names and telephone numbers lead to addresses.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

mod book;
mod course;
mod hayes;
mod keep;
mod speaker;

pub use book::{Book, Dialled, Target};
pub use course::{Course, Heard, Met, Points, Signal, Standard};
pub use hayes::{Event, Fail, Lines, Modem, Sounding, shaking_hands};
pub use speaker::{Playing, Speaker};

/// Speeds of a line in bits per second, as people know them.
pub const SPEEDS: [u32; 12] = [300, 1200, 2400, 4800, 7200, 9600, 14_400, 19_200, 28_800, 33_600, 57_600, 115_200];
