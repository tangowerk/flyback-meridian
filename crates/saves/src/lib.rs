//! Saved states on the SD card: what is in such a file, and where on the card it lies.
//!
//! A state is written while its game runs on, many blocks at a time and past the file system. That only knows the file's
//! room, which is made once (`reserve` of luneo-beam-files): from then on nothing but the file's own blocks changes, so that a power cut
//! can damage a state but never the card.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod file;
mod room;

pub use file::{Check, HEAD, Head, Packer, THUMB, THUMB_BLOCKS, Thumb, head, pack, thumb, unpack, unpacked_size};
pub use room::{Room, Run};

pub const BLOCK: usize = 512;

/// Below `saves`, one file for each: two that take turns for going on where one stopped, so that one of them is whole
/// whenever the power goes, and those that a person fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Auto(u8),
    /// From 1.
    Own(u8),
}

pub const OWN: u8 = 8;

impl Slot {
    pub fn all() -> impl Iterator<Item = Slot> {
        (0..2).map(Slot::Auto).chain((1..=OWN).map(Slot::Own))
    }

    /// Short, as the file system writes no others. `game`: the sum of its file.
    pub fn file_name(self, game: u64) -> alloc::string::String {
        let (kind, n) = match self {
            Slot::Auto(n) => ('A', n),
            Slot::Own(n) => ('S', n),
        };
        alloc::format!("{:08X}.{kind}{n}", game as u32 ^ (game >> 32) as u32)
    }
}
