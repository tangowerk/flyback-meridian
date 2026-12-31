//! Text adventures: the Z-machine after its Standards Document 1.1, versions 1 to 5, 7 and 8. Written for luneo-beam from the document alone.
//!
//! A story file is somebody else's program, and nothing in it is believed: every address is looked at, stacks and texts have limits, and `Machine::run`
//! does only as much as it is told to. The worst that a damaged file can do is to end with a [`Fault`].
//!
//! - `memory`: what the file has in it: bytes, texts, words of the dictionary, objects.
//! - `machine`: the instructions. It stops when it wants something: a line, a key, a file.
//! - `save`: states, in the format Quetzal, which other interpreters read, too.
//! - `screen`: the two windows, as letters in rows.
//! - `player`: all of that for a person: typing, pages, undo. This is what the shell has.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod machine;
mod memory;
mod player;
mod save;
mod screen;

pub use machine::{Machine, Stop};
pub use memory::{LARGEST, Memory, story_of};
pub use player::{Key, Player, Want};
pub use save::{Snapshot, State};
pub use screen::{Look, Screen, THEMES, Theme};

use core::fmt;

/// Why a story can't be played, or can't go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    NoStory,
    /// It has pictures and windows that nobody here can show.
    Version6,
    TooLarge,
    /// The file is damaged, or cut off: something is said to be here, and isn't there.
    Address(u32),
    /// It wrote where nothing may be changed.
    ReadOnly(u32),
    Instruction(u8, u32),
    Divided(u32),
    Stack(u32),
    /// Something that has to end goes round in a circle.
    Circle(u32),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fault::NoStory => f.write_str("this is no story file"),
            Fault::Version6 => f.write_str("a story of version 6, with pictures: only versions 1 to 5, 7 and 8 can be played"),
            Fault::TooLarge => f.write_str("too large for a story: 512 KB at most"),
            Fault::Address(at) => write!(f, "the story is damaged: nothing at {at:05x}"),
            Fault::ReadOnly(at) => write!(f, "the story is damaged: it wrote to {at:05x}"),
            Fault::Instruction(op, at) => write!(f, "the story is damaged: no instruction {op:02x} at {at:05x}"),
            Fault::Divided(at) => write!(f, "the story divided by zero at {at:05x}"),
            Fault::Stack(at) => write!(f, "the story is damaged: the stack at {at:05x}"),
            Fault::Circle(at) => write!(f, "the story is damaged: a circle at {at:05x}"),
        }
    }
}
