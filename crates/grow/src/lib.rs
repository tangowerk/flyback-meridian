//! The image for the SD card has one small partition, whatever card it is written to. This gives the system the whole card.
//!
//! The old partition is never touched, but for one block of it that no file system uses (`Note`). Behind it a new one is made, with clusters of
//! the size that such a card should have; all files are copied there and compared. Then the partition table names the new one as the
//! second, the firmware is asked to start from that once, and only the kernel that runs from there makes it the first and only one. So there are
//! two moments that count, each the writing of block 0, and before both all that was written earlier is on the card for good:
//! - Before the first one nothing has changed for anybody.
//! - Between them every start but the one that was asked for is one from the old partition, and undoes the first one.
//!
//! Whoever looks at the card at any time finds a whole partition with all files as the first one of the table. All of it happens at the start of the system,
//! before anybody else has opened the card, so nothing is copied that somebody is just changing.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod copy;
mod layout;
mod note;
mod probe;
mod table;
mod volume;

pub use layout::Layout;
pub use table::{FRESH, Place};

use alloc::vec;
use core::fmt;
use note::Note;
use table::Table;
use volume::Volume;

pub const BLOCK: usize = 512;
/// Blocks that are read or written at once, at most.
pub const MOST: usize = 256;
/// An untouched card is tried so often: the power may go, or somebody is impatient.
const TRIES: u8 = 3;

/// The card, blocks of 512 bytes. Every fault ends all of this, and leaves the card as it was.
pub trait Disk {
    type Error;
    fn read(&mut self, at: u32, data: &mut [u8]) -> core::result::Result<(), Self::Error>;
    fn write(&mut self, at: u32, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// Comes back when the card has stored all that it was given, and forgets what it knows without looking.
    fn settle(&mut self) -> core::result::Result<(), Self::Error>;
}

/// Why a card stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// Has begun and not ended.
    Interrupted = 1,
    OtherTable = 2,
    NothingToGain = 3,
    /// Only for a fresh card.
    SomethingBehind = 4,
    Damaged = 5,
    Smaller = 6,
    Faulty = 7,
    NoStart = 8,
    OwnRules = 9,
    TooFull = 10,
    OldLoader = 11,
    NoCard = 12,
}

impl Reason {
    const ALL: [Self; 12] = [
        Self::Interrupted, Self::OtherTable, Self::NothingToGain, Self::SomethingBehind, Self::Damaged, Self::Smaller, Self::Faulty, Self::NoStart, Self::OwnRules, Self::TooFull, Self::OldLoader, Self::NoCard,
    ];
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Interrupted => "it was interrupted",
            Self::OtherTable => "the card has a partition table of another kind",
            Self::NothingToGain => "the partition has the whole card already",
            Self::SomethingBehind => "there is something else on the rest of the card",
            Self::Damaged => "the file system of the card is damaged",
            Self::Smaller => "the card is smaller than it says, and loses what is written to it",
            Self::Faulty => "the card gives back something else than was written",
            Self::NoStart => "the Raspberry Pi didn't start from the new partition",
            Self::OwnRules => "autoboot.txt on the card says where to start from",
            Self::OldLoader => "the bootloader in the EEPROM of the Raspberry Pi is too old: it doesn't say from which partition it starts",
            Self::NoCard => "Flyback was started from a USB disk, and only a card can grow",
            Self::TooFull => "there is too much on it",
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Disk(E),
    Stays(Reason),
}

impl<E> From<Reason> for Error<E> {
    fn from(why: Reason) -> Self {
        Self::Stays(why)
    }
}

fn reason<E>(e: &Error<E>) -> Reason {
    if let Error::Stays(why) = e { *why } else { Reason::Faulty }
}

type Result<T, E> = core::result::Result<T, Error<E>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Blocks.
    pub done: u64,
    /// 0: not known yet.
    pub all: u64,
}

/// What came of `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Nothing was to be done. `Some`: a fresh card isn't touched for this reason.
    Nothing(Option<Reason>),
    /// All is ready: now the system has to be started from the second partition.
    Restart,
    /// This is that start, and from now on the card has its new partition.
    Grown,
    /// It was begun now or by the start before, and the card is as it was.
    Stays(Reason),
}

/// What would be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Bytes of the partition as it is, and as it would be.
    pub now: u64,
    pub then: u64,
    /// Blocks of the table and the files' place that are written and read whatever is on the card.
    pub fixed: u64,
    /// What came of it the last time.
    pub last: Option<Reason>,
}

fn whole<D: Disk>(disk: &mut D, at: u32) -> Result<[u8; BLOCK], D::Error> {
    let mut block = [0; BLOCK];
    disk.read(at, &mut block).map_err(Error::Disk)?;
    Ok(block)
}

/// Writes block 0. All before it is stored first, and it is itself when this comes back.
fn commit<D: Disk>(disk: &mut D, block: &[u8; BLOCK]) -> Result<(), D::Error> {
    disk.settle().map_err(Error::Disk)?;
    disk.write(0, block).map_err(Error::Disk)?;
    disk.settle().map_err(Error::Disk)?;
    if whole(disk, 0)? == *block { Ok(()) } else { Err(Reason::Faulty.into()) }
}

/// Call at the start of the system, before anybody else opens the card. `blocks`: how many the card says it has. `partition`: the one the
/// firmware has started from, as it says. `tell` is called every few 10 ms.
///
/// `Err` only if the card doesn't answer.
pub fn start<D: Disk>(disk: &mut D, blocks: u64, partition: Option<u32>, tell: &mut dyn FnMut(Progress)) -> core::result::Result<Start, D::Error> {
    match begin(disk, blocks, partition, tell) {
        Ok(start) => Ok(start),
        Err(Error::Stays(why)) => Ok(Start::Stays(why)),
        Err(Error::Disk(e)) => Err(e),
    }
}

fn begin<D: Disk>(disk: &mut D, blocks: u64, partition: Option<u32>, tell: &mut dyn FnMut(Progress)) -> Result<Start, D::Error> {
    let first = whole(disk, 0)?;
    let mut came_back = false;
    let (old, first) = match Table::read(&first) {
        Table::Trial { old, new } if Layout::new(old, blocks).is_some_and(|l| l.place() == new) => {
            if partition == Some(2) {
                commit(disk, &table::only(&first, new))?;
                return Ok(Start::Grown);
            }
            // The firmware can't start from there, or the power went before it was asked to.
            let first = table::without_trial(&first);
            commit(disk, &first)?;
            came_back = true;
            (old, first)
        }
        // One that ends behind the card has nothing to be asked for there.
        Table::Single(place) if place.end() <= blocks && partition.is_none_or(|p| p < 2) => (place, first),
        _ => return Ok(Start::Nothing(None)),
    };
    let fresh = table::is_fresh(&first);
    // Every start of every card comes this way: it costs these two blocks.
    let mut note = Note::read(disk, old)?;
    if came_back {
        note.last = Some(Reason::NoStart);
    }
    let retries = fresh && note.tries < TRIES;
    if !retries && !note.wanted {
        if came_back {
            note.write(disk, old)?;
            return Err(Reason::NoStart.into());
        }
        return Ok(Start::Nothing(None));
    }
    let Some(layout) = Layout::new(old, blocks) else {
        if note.wanted {
            (note.wanted, note.last) = (false, Some(Reason::NothingToGain));
            note.write(disk, old)?;
        }
        return Ok(Start::Nothing(None));
    };
    // Nobody could tell whether the start from the new one has worked. Another Raspberry Pi may be able to, so a fresh card isn't given up.
    if partition.is_none() {
        if note.wanted {
            (note.wanted, note.last) = (false, Some(Reason::OldLoader));
            note.write(disk, old)?;
            return Err(Reason::OldLoader.into());
        }
        return Ok(Start::Nothing(Some(Reason::OldLoader)));
    }
    // What was found on the rest of the card after the first try is our own.
    if !note.wanted && note.tries == 0 && let Err(e) = untouched(disk, old, &layout, blocks) {
        // Nobody looks again at the next start.
        (note.tries, note.last) = (TRIES, Some(reason(&e)));
        note.write(disk, old)?;
        return if let Error::Stays(why) = e { Ok(Start::Nothing(Some(why))) } else { Err(e) };
    }
    let asked = note.wanted;
    // Whatever happens from here on: nobody is asked twice, and no fault comes back for ever.
    note = Note { wanted: false, tries: note.tries.saturating_add(1), last: Some(Reason::Interrupted) };
    note.write(disk, old)?;
    match make(disk, old, &layout, blocks, note.tries, &first, tell) {
        Ok(()) => Ok(Start::Restart),
        Err(e) => {
            note.last = Some(reason(&e));
            if asked || matches!(e, Error::Stays(_)) {
                note.tries = TRIES;
            }
            note.write(disk, old)?;
            Err(e)
        }
    }
}

/// Everything up to the first of the two moments.
fn make<D: Disk>(disk: &mut D, old: Place, layout: &Layout, blocks: u64, tries: u8, first: &[u8; BLOCK], tell: &mut dyn FnMut(Progress)) -> Result<(), D::Error> {
    tell(Progress::default());
    let volume = Volume::read(disk, old)?;
    probe::repeats(disk, old, blocks)?;
    let probes = probe::Probes::new(old, blocks, volume.id ^ (tries as u32) << 24);
    probes.write(disk, tell)?;
    let used = copy::copy(disk, volume, layout, tell)?;
    // Now that much more was written than a card keeps in its cache.
    probes.check(disk, used, tell)?;
    commit(disk, &table::with_trial(first, layout.place()))
}

/// What the partition of an image is called, and was up to 0.2.0.
const LABELS: [&[u8; 11]; 2] = [b"FLYBACK    ", b"LUNEO-BEAM "];

/// Whether a card with our mark is really as the image has left it, and the rest of it is nobody's.
fn untouched<D: Disk>(disk: &mut D, old: Place, layout: &Layout, blocks: u64) -> Result<(), D::Error> {
    let volume = Volume::read(disk, old)?;
    if old.from != 2048 || !LABELS.contains(&&volume.label) {
        return Err(Reason::OtherTable.into());
    }
    let is = |data: &[u8], at: usize, what: &[u8]| data.get(at..at + what.len()) == Some(what);
    probe::repeats(disk, old, blocks)?;
    // The second block, and the last one if the card gives it.
    let last = u32::try_from(blocks).map_or(1, |n| n - 1);
    if is(&whole(disk, 1)?, 0, b"EFI PART") || is(&whole(disk, last)?, 0, b"EFI PART") {
        return Err(Reason::SomethingBehind.into());
    }
    let mut data = vec![0; 4 * BLOCK];
    // Partitions begin at whole MB, and hardly one behind the first GB when there is none before it.
    for at in (layout.from..(layout.from + layout.len).min(2 << 20)).step_by(2048) {
        disk.read(at, &mut data).map_err(Error::Disk)?;
        let boots = is(&data, 510, &[0x55, 0xAA]) && [(3, &b"NTFS"[..]), (3, b"EXFAT"), (54, b"FAT"), (82, b"FAT32")].iter().any(|(at, what)| is(&data, *at, what));
        if boots || is(&data, 1024 + 56, &[0x53, 0xEF]) || [&b"LUKS"[..], b"XFSB", b"hsqs"].iter().any(|what| is(&data, 0, what)) {
            return Err(Reason::SomethingBehind.into());
        }
    }
    Ok(())
}

/// What `ask` would lead to. Reads three blocks.
pub fn plan<D: Disk>(disk: &mut D, blocks: u64) -> Result<Plan, D::Error> {
    let (old, layout) = possible(disk, blocks)?;
    let note = Note::read(disk, old)?;
    let bytes = |blocks: u32| blocks as u64 * BLOCK as u64;
    Ok(Plan { now: bytes(old.len), then: bytes(layout.len), fixed: 2 * 2 * layout.table_len as u64, last: note.last })
}

fn possible<D: Disk>(disk: &mut D, blocks: u64) -> Result<(Place, Layout), D::Error> {
    let Table::Single(old) = Table::read(&whole(disk, 0)?) else { return Err(Reason::OtherTable.into()) };
    let layout = Layout::new(old, blocks).ok_or(Reason::NothingToGain)?;
    Volume::read(disk, old)?;
    Ok((old, layout))
}

/// Has the next start do it.
pub fn ask<D: Disk>(disk: &mut D, blocks: u64) -> Result<(), D::Error> {
    let (old, _) = possible(disk, blocks)?;
    let note = Note::read(disk, old)?;
    Note { wanted: true, ..note }.write(disk, old)
}
