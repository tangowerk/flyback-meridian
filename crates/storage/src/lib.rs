//! USB sticks, disks and card readers, without any hardware: what is said to them (Bulk-Only Transport with SCSI commands), what of them
//! is remembered, and which file systems are on them.
//!
//! From below to above: a `Drive` is one device at a socket; it wants `Job`s done and gets an `Answer` to each. A `Disk` is a medium in it, with
//! blocks read ahead and blocks that are still to be written, in an order that holds even if the device has a cache of its own. `look` finds the
//! volumes on it, and a `Part` is one of them for `flyback_files::Files`, which sees nothing outside of it.
//!
//! Whatever comes from a device may be wrong or made to do harm: numbers are checked before they are used, and nothing waits for ever.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod disk;
mod drive;
mod extents;
mod fat;
pub mod format;
pub mod home;
mod line;
mod look;
mod names;
mod part;
mod port;
mod scsi;
pub mod sim;
mod stock;

pub use disk::{About, Disk, Stats};
pub use drive::{Drive, Kept, State};
pub use line::{End, Line, Service, Transfer, share};
pub use look::{Look, Volume, What};
pub use names::{Identity, Names};
pub use part::Part;
pub use stock::{CHANGED, DOUBT_US, Hands, Info, MILLIAMPERES, Media, Mount, News, Passport, Plugged, Stock, Taken};
pub use port::{Answer, BLOCK, Broken, Buffer, Data, Job, MOST, MOST_FAST, Outcome, PAGE, Page, STATUS, Stage, Why, Way, pages};

use alloc::string::String;
use core::fmt;

/// Why a medium doesn't do what it should. Only `Read` leaves it in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Pulled out, ejected, another one in its place, or it doesn't answer any more.
    Gone,
    /// These blocks can't be read; others may be.
    Read,
    /// It has refused to store something. What was still to be written after it is lost, as the order wouldn't be right any more.
    Write,
    /// It is locked, or it isn't sure what is on it.
    Protected,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Error::Gone => "it isn't there any more",
            Error::Read => "a part of it can't be read",
            Error::Write => "it doesn't store anything any more",
            Error::Protected => "it is write protected",
        })
    }
}
impl core::error::Error for Error {}

/// Lets whoever polls go on with something else.
pub(crate) async fn pause() {
    let mut turned = false;
    core::future::poll_fn(|_| if core::mem::replace(&mut turned, true) { core::task::Poll::Ready(()) } else { core::task::Poll::Pending }).await
}

/// What a device says of itself, for a person: nothing that a screen or a log could misunderstand.
pub(crate) fn words(bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| if (0x20..0x7F).contains(b) { *b as char } else { ' ' }).collect();
    text.split_whitespace().collect::<alloc::vec::Vec<_>>().join(" ")
}
