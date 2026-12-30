//! Controllers, keyboards and mice without a cable: the shell says what the radio should do, the kernel has it done, and `crates/remote` keeps the pairings on the card.

use alloc::{string::String, vec::Vec};

/// What a person wants of the radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seek {
    /// To see for so many seconds what is around.
    Look(u8),
    /// One of `Air::near`.
    Pair(usize),
    /// One of `Air::paired`.
    Forget(usize),
}

/// A device in reach. Only for the person at the device: these may be the neighbours'.
#[derive(Clone, PartialEq, Eq)]
pub struct Near {
    /// `controller`, `keyboard` ...
    pub kind: &'static str,
    pub name: String,
    /// In dBm: -40 is beside us, -90 far away.
    pub strength: i8,
}

/// What a device is that comes back by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    /// A line of another version, or nobody has looked at it yet. The radio doesn't wait for it.
    #[default]
    Unknown,
    Pad,
    /// Maker and product, or 0.
    Hand { keyboard: bool, mouse: bool, id: (u16, u16) },
}

/// A device that comes back by itself.
#[derive(Clone, PartialEq, Eq)]
pub struct Paired {
    /// That of keyboards and mice often has the name of their owner in it: for the person who asks for the list, not for all who see the screen.
    pub name: String,
    pub what: What,
    /// In use now.
    pub here: bool,
    /// How full it is, in words, if it has said so since it came.
    pub battery: Option<String>,
    /// As it is on the card, with its key, and the name at the end.
    pub line: String,
}

impl Paired {
    /// A line of the file. What it means is known to the radio only.
    pub fn read(line: &str) -> Option<Self> {
        let name = line.splitn(5, ' ').nth(4)?;
        Some(Self { name: name.into(), what: What::Unknown, here: false, battery: None, line: line.into() })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Air {
    /// How the radio is, in words. Empty: it is off.
    pub state: String,
    /// It works.
    pub works: bool,
    pub seek: Option<Seek>,
    pub near: Vec<Near>,
    pub paired: Vec<Paired>,
    /// To be typed on the keyboard that is being paired, and Enter.
    pub code: Option<u32>,
    /// The device that was to be paired is, and in use.
    pub done: bool,
    /// Why the last pairing went wrong.
    pub why: Option<String>,
    /// `paired` was read from the card.
    pub known: bool,
    /// `paired` is to be written to the card.
    pub changed: bool,
}

impl core::fmt::Debug for Air {
    /// Without keys and names.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}, {} near, {} paired", self.state, self.near.len(), self.paired.len())
    }
}
