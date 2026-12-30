//! USB storage as folders in /usb. What is on a stick is in crates/storage; here it gets the same `Tree` that the card has.
//!
//! States and journals are only on the one that is Beam's home, if there is one (card/home.rs). Settings of the device and keys never are.

use crate::sd::{self, Card};
use alloc::rc::Rc;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use luneo_beam_files::Device;
use luneo_beam_storage::{Part, Stock};

/// All that is plugged in.
pub type Sticks = Stock<Medium>;

/// Its folder in the root.
pub const USB: &str = "usb";

#[derive(Debug)]
pub enum Trouble {
    Card(sd::Error),
    Stick(luneo_beam_storage::Error),
}

impl From<luneo_beam_storage::Error> for Trouble {
    fn from(e: luneo_beam_storage::Error) -> Self {
        Self::Stick(e)
    }
}

impl core::fmt::Display for Trouble {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::Card(e) => e.fmt(f),
            Self::Stick(e) => e.fmt(f),
        }
    }
}
impl core::error::Error for Trouble {}

/// Where files are.
pub enum Medium {
    Card(Card),
    Stick(Part),
}

impl From<Part> for Medium {
    fn from(part: Part) -> Self {
        Self::Stick(part)
    }
}

/// The same question to whichever it is.
macro_rules! either {
    ($self:ident, $m:ident => $ask:expr) => {
        match $self {
            Medium::Card($m) => $ask.map_err(Trouble::Card),
            Medium::Stick($m) => $ask.map_err(Trouble::Stick),
        }
    };
}

impl BlockDevice for Medium {
    type Error = Trouble;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Trouble> {
        either!(self, m => m.read(blocks, start))
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Trouble> {
        either!(self, m => m.write(blocks, start))
    }

    fn num_blocks(&self) -> Result<BlockCount, Trouble> {
        either!(self, m => m.num_blocks())
    }
}

impl Device for Medium {
    fn begin(&self, block: &Block, at: BlockIdx) -> Result<(), Trouble> {
        either!(self, m => m.begin(block, at))
    }

    fn is_free(&self) -> bool {
        match self {
            Medium::Card(m) => m.is_free(),
            Medium::Stick(m) => m.is_free(),
        }
    }

    fn stored(&self) -> Result<bool, Trouble> {
        either!(self, m => m.stored())
    }

    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> Result<(), Trouble> {
        either!(self, m => m.begin_many(data, from, count, at))
    }

    fn fetch(&self, blocks: &mut [Block], at: BlockIdx) -> Result<bool, Trouble> {
        either!(self, m => m.fetch(blocks, at))
    }

    fn reads(&self) -> usize {
        match self {
            Medium::Card(m) => m.reads(),
            Medium::Stick(m) => m.reads(),
        }
    }

    fn writes(&self) -> usize {
        match self {
            Medium::Card(m) => m.writes(),
            Medium::Stick(m) => m.writes(),
        }
    }

    fn is_lazy(&self, len: usize) -> bool {
        match self {
            Medium::Card(m) => m.is_lazy(len),
            Medium::Stick(m) => m.is_lazy(len),
        }
    }

    fn barrier(&self) {
        match self {
            Medium::Card(m) => m.barrier(),
            Medium::Stick(m) => m.barrier(),
        }
    }
}

/// Of a path that begins with /usb: the name of the volume, if there is one, and the rest without a slash at its start or end.
pub fn split(path: &str) -> Option<(&str, &str)> {
    let path = path.trim_matches('/');
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    first.eq_ignore_ascii_case(USB).then(|| rest.trim_start_matches('/').split_once('/').unwrap_or((rest, "")))
}
