//! The games and ROMs on the SD card: `games/SYSTEM/...` with folders in it, and `roms/SYSTEM` (`crates/systems` has the list).
//!
//! Everything is done in pieces of one block of the card, so that the main loop goes on in between, and in memory of a
//! fixed size. A damaged card gives an error, never a panic or an endless search: tests/card.rs breaks one in many ways.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod files;
mod folder;
mod library;
mod name;
mod slow;
mod unzip;
mod zipped;

pub use zipped::is_cartridge;

pub use files::{Error, Files, Load, Stored};
pub use library::{Disk, FILES, Game, GameId, Kind, Library, OneOf, Rom, State};
pub use luneo_beam_systems::{Choice, FUNCTIONS, buttons, DRIVE_SOUND, DRIVE_SOUND_STANDARD, DRIVE_SOUNDS, DRIVES, Drives, FOR_ALL, Picture, RUN_AHEAD, System};
pub use name::Name;
pub use slow::Slow;
pub use luneo_beam_zip::Look;
pub use unzip::{Inside, Member, Out, Unzip, member, members};
