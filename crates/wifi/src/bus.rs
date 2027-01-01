//! The bus to the chip: commands of SDIO, and the chip's own memory behind a window.

use alloc::{boxed::Box, vec::Vec};
use core::{fmt, future::poll_fn, task::Poll};

/// How the answer to a command looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    None,
    /// Without a checksum.
    Plain,
    Checked,
    /// Checked, and the chip may hold the data line for a while.
    Busy,
}

/// Goes with a command: `count` blocks of `size` bytes, always a multiple of 4 in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Data {
    pub writes: bool,
    pub size: u16,
    pub count: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub index: u8,
    pub argument: u32,
    pub answer: Answer,
    pub data: Option<Data>,
}

/// What can go wrong on the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No answer.
    Silent,
    /// An answer or data with a wrong checksum.
    Damaged,
    /// It began and didn't end.
    Stuck,
}

/// The controller of the bus. Nothing in it waits.
pub trait Slot {
    /// Microseconds.
    fn now(&self) -> u64;
    /// Of the chip.
    fn power(&mut self, on: bool);
    /// The clock, at most, and whether four lines carry the data.
    fn speed(&mut self, hz: u32, wide: bool);
    fn begin(&mut self, order: &Order);
    /// Goes on with what was begun. The same `data` each time: as long as the order says, or nothing.
    fn step(&mut self, data: &mut [u8]) -> Poll<Result<u32, Fault>>;
    /// The chip wants something.
    fn calls(&self) -> bool;
    /// Whether there is time left in this turn.
    fn has_time(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A command of the bus, by its number.
    Bus(u8, Fault),
    /// The chip says no to this command of the bus, with these marks.
    Refused(u8, u8),
    /// It isn't the chip that we know: number and revision.
    Chip(u16, u8),
    /// This step of the start took too long.
    Start(&'static str),
    /// One of its maker's files can't be one.
    File(&'static str),
    /// What was written to the chip isn't what is there.
    Memory,
    /// The firmware doesn't answer.
    Deaf(u32),
    /// The firmware says no to a command, with this number.
    No(u32, i32),
    /// It takes no frames any more.
    Full,
    /// The firmware has stopped.
    Halted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Bus(index, Fault::Silent) => write!(f, "the chip doesn't answer ({index})"),
            Self::Bus(index, Fault::Damaged) => write!(f, "the line to the chip is disturbed ({index})"),
            Self::Bus(index, Fault::Stuck) => write!(f, "the line to the chip hangs ({index})"),
            Self::Refused(index, marks) => write!(f, "the chip refuses {index}, marks {marks:#x}"),
            Self::Chip(id, revision) => write!(f, "unknown chip {id:04x}, revision {revision}"),
            Self::Start(what) => write!(f, "the chip doesn't start: {what}"),
            Self::File(what) => write!(f, "{what} is damaged"),
            Self::Memory => write!(f, "the chip didn't keep its firmware"),
            Self::Deaf(command) => write!(f, "the chip's firmware doesn't answer ({command})"),
            Self::No(command, why) => write!(f, "the chip's firmware refuses {command}, error {why}"),
            Self::Full => write!(f, "the chip's firmware takes nothing any more"),
            Self::Halted => write!(f, "the chip's firmware has stopped"),
        }
    }
}

/// The parts of the chip: the bus itself, its memory and registers, and the frames.
pub(crate) const BUS: u8 = 0;
pub(crate) const INSIDE: u8 = 1;
pub(crate) const FRAMES: u8 = 2;

/// Of data in one block, for both parts.
pub(crate) const BLOCK: usize = 64;
/// The registers that say where the window to the inside is.
const WINDOW: u32 = 0x1000A;
const WINDOW_SIZE: u32 = 0x8000;
/// In an address: four bytes at once.
const WORDS: u32 = 0x8000;
/// Written or read at once, so that a turn stays short.
const PIECE: usize = 2048;

const ONE_BYTE: u8 = 52;
const MANY: u8 = 53;

pub(crate) struct Bus {
    pub slot: Box<dyn Slot>,
    /// Where the window is, if that is known.
    window: Option<u32>,
}

impl Bus {
    pub fn new(slot: Box<dyn Slot>) -> Self {
        Self { slot, window: None }
    }

    pub fn now(&self) -> u64 {
        self.slot.now()
    }

    pub async fn pause(&self, us: u64) {
        let end = self.now() + us;
        poll_fn(|_| if self.now() >= end { Poll::Ready(()) } else { Poll::Pending }).await;
    }

    /// The rest of this turn belongs to others.
    pub async fn turn(&self) {
        let mut waited = false;
        poll_fn(|_| if core::mem::replace(&mut waited, true) { Poll::Ready(()) } else { Poll::Pending }).await;
    }

    pub async fn order(&mut self, order: Order, data: &mut [u8]) -> Result<u32, Error> {
        if !self.slot.has_time() {
            self.turn().await;
        }
        self.slot.begin(&order);
        poll_fn(|_| {
            loop {
                match self.slot.step(data) {
                    Poll::Ready(done) => return Poll::Ready(done),
                    Poll::Pending if self.slot.has_time() => {}
                    Poll::Pending => return Poll::Pending,
                }
            }
        })
        .await
        .map_err(|fault| Error::Bus(order.index, fault))
    }

    /// The answer to a command for one of the parts has marks for what went wrong.
    fn check(index: u8, answer: u32) -> Result<u8, Error> {
        const WRONG: u8 = 0xCB;
        let marks = (answer >> 8) as u8;
        if marks & WRONG == 0 { Ok(answer as u8) } else { Err(Error::Refused(index, marks)) }
    }

    async fn one(&mut self, part: u8, at: u32, write: Option<u8>) -> Result<u8, Error> {
        let argument = u32::from(part) << 28 | (at & 0x1FFFF) << 9 | write.map_or(0, |b| 1 << 31 | u32::from(b));
        let answer = self.order(Order { index: ONE_BYTE, argument, answer: Answer::Checked, data: None }, &mut []).await?;
        Self::check(ONE_BYTE, answer)
    }

    pub async fn get(&mut self, part: u8, at: u32) -> Result<u8, Error> {
        self.one(part, at, None).await
    }

    pub async fn put(&mut self, part: u8, at: u32, value: u8) -> Result<(), Error> {
        self.one(part, at, Some(value)).await.map(drop)
    }

    /// `data`: up to 64 bytes in words, or whole blocks.
    pub async fn many(&mut self, part: u8, at: u32, writes: bool, data: &mut [u8]) -> Result<(), Error> {
        let blocks = data.len() / BLOCK;
        debug_assert!(data.len().is_multiple_of(4) && !data.is_empty() && (data.len() < BLOCK || data.len().is_multiple_of(BLOCK)) && blocks < 512);
        let in_blocks = data.len() >= BLOCK;
        let count = if in_blocks { blocks } else { data.len() };
        // At addresses that follow each other.
        let argument = u32::from(writes) << 31 | u32::from(part) << 28 | u32::from(in_blocks) << 27 | 1 << 26 | (at & 0x1FFFF) << 9 | count as u32;
        let (size, count) = if in_blocks { (BLOCK, blocks) } else { (data.len(), 1) };
        let data_order = Data { writes, size: size as u16, count: count as u16 };
        let answer = self.order(Order { index: MANY, argument, answer: Answer::Checked, data: Some(data_order) }, data).await?;
        Self::check(MANY, answer).map(drop)
    }

    async fn look(&mut self, at: u32) -> Result<(), Error> {
        let window = at & !(WINDOW_SIZE - 1);
        if self.window != Some(window) {
            // Half moved is nowhere.
            self.window = None;
            for (i, shift) in [(0, 8), (1, 16), (2, 24)] {
                self.put(INSIDE, WINDOW + i, (window >> shift) as u8).await?;
            }
            self.window = Some(window);
        }
        Ok(())
    }

    pub async fn read(&mut self, at: u32) -> Result<u32, Error> {
        let mut word = [0; 4];
        self.look(at).await?;
        self.many(INSIDE, at & (WINDOW_SIZE - 1) | WORDS, false, &mut word).await?;
        Ok(u32::from_le_bytes(word))
    }

    pub async fn write(&mut self, at: u32, value: u32) -> Result<(), Error> {
        self.look(at).await?;
        self.many(INSIDE, at & (WINDOW_SIZE - 1) | WORDS, true, &mut value.to_le_bytes()).await
    }

    /// Copies to the chip's memory and compares what is there then. What is missing at the end of a word is zero.
    pub async fn store(&mut self, mut at: u32, data: &[u8]) -> Result<(), Error> {
        let mut rest = data;
        let mut piece = Vec::with_capacity(PIECE);
        let mut back = alloc::vec![0; PIECE];
        while !rest.is_empty() {
            let room = (WINDOW_SIZE - at % WINDOW_SIZE) as usize;
            let most = PIECE.min(room).min(rest.len());
            // Blocks first, then words.
            let len = if most >= BLOCK { most / BLOCK * BLOCK } else { most };
            piece.clear();
            piece.extend_from_slice(&rest[..len]);
            piece.resize(len.next_multiple_of(4), 0);
            self.look(at).await?;
            let inside = (at % WINDOW_SIZE) | WORDS;
            self.many(INSIDE, inside, true, &mut piece).await?;
            let back = &mut back[..piece.len()];
            self.many(INSIDE, inside, false, back).await?;
            if *back != *piece {
                return Err(Error::Memory);
            }
            rest = &rest[len..];
            at += len as u32;
        }
        Ok(())
    }

    /// Asks each turn for a register until `done` says yes.
    pub async fn until(&mut self, part: u8, at: u32, us: u64, what: &'static str, done: impl Fn(u8) -> bool) -> Result<u8, Error> {
        let end = self.now() + us;
        loop {
            let value = self.get(part, at).await?;
            if done(value) {
                return Ok(value);
            }
            if self.now() > end {
                return Err(Error::Start(what));
            }
            self.turn().await;
        }
    }
}
