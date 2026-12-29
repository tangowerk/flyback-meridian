//! What luneo-beam shows and plays on its way to a PC that records it (docs/record.md). The subsystem `record` of an SSH connection hands
//! out a key, and a TCP connection of its own carries the stream, sealed with it: SSH as it is here is too slow for so much.
//!
//! The stream is a row of events, each a length (u32, without itself), a kind and its fields; numbers have their lowest byte first.
//! `Recorder` is the device's side without its hardware, `Player` makes pictures of the events again.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
extern crate alloc;

mod ask;
mod event;
mod note;
mod pack;
mod play;
mod recorder;
mod ring;
mod seal;

pub use ask::{Answer, Ask};
pub use event::{End, Event, Field, LONGEST, Nonsense, Shape, Sum, take};
pub use note::Note;
pub use pack::{Packer, Unpacker};
pub use play::{Player, Shown};
pub use recorder::{Cost, Recorder, Screen, Vsync};
pub use ring::Ring;
pub use seal::{CHALLENGE, HELLO, HelloKey, Opener, PIECE, SECRET, Sealer, hello, is_hello};

/// Name of the subsystem.
pub const NAME: &str = "record";
/// Where the stream comes from: the port behind that for pictures.
pub const PORT: u16 = 24_199;
/// Goes up when one side couldn't understand the other any more.
pub const VERSION: u8 = 1;
/// Of the sound.
pub const RATE: u32 = 48_000;
/// Left and right.
pub type Sample = [i16; 2];
/// The largest picture of any mode.
pub const MOST_PIXELS: usize = 1280 * 720;
