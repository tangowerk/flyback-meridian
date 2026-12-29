//! What a guest wants of the card: a hard disk, or the next picture of a folder. It never waits for it.

use alloc::{string::String, vec::Vec};

/// Most bytes of one wish. The card gives about 20 MB a second, and more than one turn of the main loop is never spent on it.
pub const MOST: usize = 256 << 10;

/// Files are those in the folder of the file the guest was started with, by their names there. An app without a file has none.
/// Those of `About::shared` can be read, too, by their paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// The files that this guest can load.
    Names,
    /// At most [`MOST`] bytes.
    Read { file: String, from: u64, len: usize },
    /// Into a file that is there, and not beyond its end.
    Write { file: String, from: u64, data: Vec<u8> },
    /// A file for itself that nobody else sees, kept as long as its states: from then on it is called [`JOURNAL`].
    Journal,
}

impl Wish {
    /// The journal lies on the card as blocks of 512 bytes, and is read and written in whole ones. Other files don't.
    pub fn is_in_blocks(&self) -> bool {
        let good = |from: u64, len: usize| len > 0 && len.is_multiple_of(512) && from.is_multiple_of(512);
        match self {
            Wish::Read { file, from, len } if file == JOURNAL => good(*from, *len),
            Wish::Write { file, from, data } if file == JOURNAL => good(*from, data.len()),
            _ => true,
        }
    }
}

/// No file can have this name.
pub const JOURNAL: &str = "*";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// With their sizes, by name.
    Names(Vec<(String, u64)>),
    /// Less than was asked for: the file ends there.
    Read(Vec<u8>),
    Written,
    /// Its size; which file the guest was started with: another number as soon as somebody else has written it; and a number that nobody has
    /// been told before. The note stands in the journal's first block, for whoever finds it later and wants to know whether it is still of use.
    Journal { size: u64, whose: u64, seed: u64, note: String },
    /// In words for a person.
    Failed(String),
}
