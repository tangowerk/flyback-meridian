//! The games and ROMs on the SD card: `games/c64/...` with folders in it, and `roms/c64`.
//!
//! Everything is done in pieces of one block of the card, so that the main loop goes on in between, and in memory of a
//! fixed size. A damaged card gives an error, never a panic or an endless search: tests/card.rs breaks one in many ways.
#![no_std]
#![forbid(unsafe_code)]

mod files;
mod folder;
mod library;
mod name;

pub use files::{Error, Files, Load, Stored};
pub use library::{Disk, FILES, Game, GameId, Kind, Library, Rom, State, System};
pub use name::Name;
