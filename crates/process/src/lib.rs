//! Tools: programs that people bring, and that the shell runs like one of its own commands, with words, through pipes and in scripts.
//!
//! A tool is what a Linux for 64 bit ARM would run, too: an ELF file without shared libraries, that asks with `svc #0` and the numbers and structures of
//! Linux. So a compiler and a libc for it are there already, and each tool can be tried on a PC (`qemu-aarch64`). Flyback only knows the questions that a
//! program about files, texts and a terminal has; everything else is answered with ENOSYS, as an older Linux would do.
//!
//! This crate is a tool as the kernel sees it: `space` its memory, `elf` how it gets there, `files` what it has open, `calls` the questions. All of it works
//! on numbers from the tool, which are never believed: no address, length or name of it can lead out of its own memory. It never waits. What it can't answer
//! by itself is a `Want`, which somebody outside answers (the shell: crates/shell/src/program.rs), and then the same question is asked once more.
//!
//! The kernel runs it in slices on a processor of its own (crates/kernel/src/tools.rs) and has the memory (`Host`).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod calls;
mod elf;
pub mod errno;
mod files;
mod noise;
mod space;

pub use elf::{Error, MOST_FILE, check, is_program};
pub use space::{BASE, PLACES, Rights, UNIT};

use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use files::Files;
use noise::Noise;
use space::Space;

/// Memory comes in units of `UNIT` bytes, and a tool sees each of them at one of its `PLACES`.
pub trait Host {
    /// One full of zeros. `None`: there is no more.
    fn take(&mut self) -> Option<u16>;
    fn give(&mut self, unit: u16);
    /// How many there still are.
    fn room(&self) -> usize;
    /// How many there are for all tools together.
    fn all(&self) -> usize;
    /// All `UNIT` bytes of it.
    fn bytes(&mut self, unit: u16) -> &mut [u8];
    /// The tool sees it there from now on. False: no memory for the map.
    fn map(&mut self, place: usize, unit: u16, rights: Rights) -> bool;
    fn unmap(&mut self, place: usize);
    /// Of a clock that only grows.
    fn micros(&self) -> u64;
    /// Bytes that may still be kept here for tools: what the kernel can do without.
    fn spare(&self) -> usize;
}

/// What the processor has of a tool that doesn't run right now. The kernel's assembler knows where each of them is.
#[repr(C, align(16))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registers {
    pub x: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    pub flags: u64,
    /// Where it has what each thread has for itself (TPIDR_EL0).
    pub thread: u64,
    pub fpcr: u64,
    pub fpsr: u64,
    pub spare: u64,
    pub v: [u128; 32],
}

/// How it begins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Begin {
    /// The first one is its name.
    pub words: Vec<String>,
    /// `NAME=value`
    pub values: Vec<String>,
    /// Where names without a stroke in front begin.
    pub folder: String,
    /// Whether its input, output and errors are the terminal of a person.
    pub person: [bool; 3],
    /// Columns and rows of that.
    pub size: (u16, u16),
    /// Seconds since 1970, 0: unknown.
    pub now: u64,
    pub seed: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Seconds since 1970.
    pub time: u64,
}

/// What it wants of the world. All paths are whole ones, without `.` and `..`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// What is there. `write`: it wants to write there, too, also if there is nothing yet: then `Done` says that something could be.
    Look { path: String, write: bool },
    List(String),
    Read { path: String, from: u64, len: usize },
    /// This is the file from now on. All of it or, if the power goes, what was there before.
    Save { path: String, data: Vec<u8> },
    /// More for a file that is too large to be kept until it is whole: from the beginning on, or behind what is there. `last`: that was all.
    More { path: String, from: u64, behind: bool, data: Vec<u8>, last: bool },
    MakeFolder(String),
    Remove { path: String, folder: bool },
    Rename { from: String, to: String },
    /// What comes through the pipe or from the keys, if it wants `keys`, or over one of these lines, whichever is first. `us`: no longer than this.
    Input { us: Option<u64>, keys: bool, lines: Vec<u32> },
    /// A line to this computer in the network, with TLS if `secure`.
    Call { host: String, port: u16, secure: bool },
    Send { line: u32, data: Vec<u8> },
    /// What was sent still gets there.
    HangUp(u32),
    /// Only time.
    Wait { us: u64 },
    /// What one of Flyback's own programs says to the shell, see `FLYBACK`. Nobody else gets an answer.
    Flyback(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Done,
    /// One of `errno`.
    No(i32),
    Entry(Entry),
    Entries(Vec<Entry>),
    /// Fewer than it wanted: the file ends there.
    Bytes(Vec<u8>),
    /// Nothing: the time is over. `end`: there won't be more.
    Input { data: Vec<u8>, end: bool },
    /// It has this line now.
    Line(u32),
    /// The same as `Input` from a line.
    Came { line: u32, data: Vec<u8>, end: bool },
    Flyback(Vec<u8>),
}

/// How its terminal is to work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// It gets every key at once, and shows by itself what is typed.
    pub raw: bool,
    pub echo: bool,
    /// Ctrl+C ends it, and isn't a key.
    pub stops: bool,
    /// A line feed also goes back to the beginning of the line.
    pub returns: bool,
}

impl Default for Mode {
    fn default() -> Self {
        Self { raw: false, echo: true, stops: true, returns: true }
    }
}

/// What it says, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Out(Vec<u8>),
    Errors(Vec<u8>),
    Mode(Mode),
}

impl News {
    fn len(&self) -> usize {
        match self {
            News::Out(b) | News::Errors(b) => b.len(),
            News::Mode(_) => 0,
        }
    }
}

/// How it came to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub code: i32,
    /// For a person, if it wasn't its own will.
    pub why: Option<String>,
}

/// Why it stopped running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trap {
    /// It asks something: `svc`.
    Call,
    /// It wanted to read, write or run what isn't there.
    Memory { at: u64, write: bool, run: bool },
    /// An instruction that there isn't, one that only the kernel may use, or one that says that this can't go on.
    Code,
    Gives,
    /// An address that isn't a multiple of what it has to be.
    Odd { at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// It can go on at once.
    Go,
    /// Somebody has to look at it: `end`, `want` and `news`.
    Stop,
}

/// Where a program lies that is linked to a fixed address.
pub const PLACE: u64 = (space::BASE + space::PROGRAM * space::UNIT) as u64;

/// A call that Linux doesn't have, for commands of Flyback in a file of their own: x0 and x1 are what it says, x2 and x3 the room for what it hears, and the answer is
/// how long that is. If the room is too small nothing is there yet, and the same without words gives it.
pub const FLYBACK: u64 = 0xBEA0;
/// Of such a message.
pub const MOST_FLYBACK: usize = 1 << 20;

/// Bytes that it may say before somebody has taken them.
const MOST_SAID: usize = 64 << 10;
/// So many of them each thing counts that is said for itself, however short it is.
const SAID_EACH: usize = 32;

pub struct Process {
    pub registers: Registers,
    space: Space,
    files: Files,
    noise: Noise,
    name: String,
    /// Seconds since 1970 when its clock was at 0.
    zero: Option<u64>,
    since: u64,
    folder: String,
    news: VecDeque<News>,
    said: usize,
    /// It has more to say than fits.
    full: bool,
    want: Option<Want>,
    /// Somebody has it and will answer.
    asked: bool,
    reply: Option<Reply>,
    input: VecDeque<u8>,
    input_ends: bool,
    lines: Vec<calls::Line>,
    /// For `FLYBACK`: didn't fit.
    heard: Vec<u8>,
    /// The time to wait for it is over.
    late: bool,
    /// Its files are being stored, and then it is over.
    leaves: Option<End>,
    end: Option<End>,
    person: [bool; 3],
    size: (u16, u16),
    terminal: [u8; calls::TERMIOS],
    mode: Mode,
    /// Which signals it wants to handle itself.
    handled: u64,
}

impl Process {
    /// Puts the program into memory. After an error the caller takes back all units.
    pub fn start(host: &mut dyn Host, file: &[u8], begin: Begin) -> Result<Self, Error> {
        let mut space = Space::new();
        let mut noise = Noise::new(begin.seed);
        let program = elf::load(host, &mut space, file)?;
        let registers = elf::stack(host, &mut space, &program, &begin.words, &begin.values, &mut noise)?;
        Ok(Self {
            registers,
            space,
            noise,
            files: Files::new(),
            name: begin.words.first().cloned().unwrap_or_default(),
            zero: (begin.now > 0).then_some(begin.now),
            since: host.micros(),
            folder: if begin.folder.is_empty() { "/".into() } else { begin.folder },
            news: VecDeque::new(),
            said: 0,
            full: false,
            want: None,
            asked: false,
            reply: None,
            input: VecDeque::new(),
            input_ends: false,
            lines: Vec::new(),
            heard: Vec::new(),
            late: false,
            leaves: None,
            end: None,
            person: begin.person,
            size: begin.size,
            terminal: calls::terminal(),
            mode: Mode::default(),
            handled: 0,
        })
    }

    /// It has stopped running. `Go`: let it go on.
    pub fn trap(&mut self, host: &mut dyn Host, trap: Trap) -> Next {
        match trap {
            Trap::Call => self.call(host),
            Trap::Memory { at, write, run } => match self.space.touch(host, at, write, run) {
                Ok(()) => Next::Go,
                Err(space::Wrong::Full) => self.fails(137, "there is no more memory".into()),
                Err(space::Wrong::Nothing) => {
                    let does = if run { "went on" } else if write { "wrote" } else { "read" };
                    let what = if at < 4096 { "an address that is empty" } else { "what isn't its own" };
                    self.fails(139, format!("{does} at {at:#x}, {what} ({})", self.place()))
                }
            },
            Trap::Code => self.fails(132, format!("an instruction that it can't use ({})", self.place())),
            Trap::Gives => self.fails(133, format!("gave up ({})", self.place())),
            Trap::Odd { at } => self.fails(135, format!("used {at:#x}, an odd address ({})", self.place())),
        }
    }

    /// Where it is, as `addr2line` wants it.
    fn place(&self) -> String {
        format!("at {:#x}", self.registers.pc.wrapping_sub(self.space.shift))
    }

    /// Something went wrong: what it has open isn't stored.
    fn fails(&mut self, code: i32, why: String) -> Next {
        self.end = Some(End { code, why: Some(why) });
        self.want = None;
        Next::Stop
    }

    /// Goes on with the question that couldn't be answered before. Only when it `is_ready`.
    pub fn resume(&mut self, host: &mut dyn Host) -> Next {
        if self.leaves.is_some() {
            return self.leave();
        }
        if self.asked || self.full {
            (self.asked, self.full) = (false, false);
            return self.call(host);
        }
        Next::Go
    }

    /// Whether it could do something now.
    pub fn is_ready(&self) -> bool {
        self.end.is_none() && if self.asked { self.reply.is_some() } else { !self.full || self.said < MOST_SAID }
    }

    /// What it has said since; whoever doesn't take it makes it wait.
    pub fn news(&mut self) -> Option<News> {
        let news = self.news.pop_front()?;
        self.said -= SAID_EACH + news.len();
        Some(news)
    }

    /// Once for each thing that it wants. It has to be answered with `reply`.
    pub fn want(&mut self) -> Option<Want> {
        self.want.take()
    }

    pub fn reply(&mut self, reply: Reply) {
        if self.asked && self.reply.is_none() {
            self.reply = Some(reply);
        }
    }

    /// It is over, once all news are taken.
    pub fn end(&self) -> Option<&End> {
        self.end.as_ref()
    }

    /// The terminal has another size now.
    pub fn resize(&mut self, size: (u16, u16)) {
        self.size = size;
    }

    /// Bytes of memory that it really has.
    pub fn used(&self) -> usize {
        self.space.used() * UNIT
    }

    /// `None`: somebody is asked now, and then the whole question is worked on again.
    fn ask(&mut self, want: impl FnOnce() -> Want) -> Option<Reply> {
        let reply = self.reply.take();
        if reply.is_none() {
            self.want = Some(want());
            self.asked = true;
        }
        reply
    }

    fn say(&mut self, news: News) {
        match (self.news.back_mut(), news) {
            (Some(News::Out(before)), News::Out(b)) | (Some(News::Errors(before)), News::Errors(b)) => {
                self.said += b.len();
                before.extend(b);
            }
            // Nobody has heard of the one before.
            (Some(News::Mode(before)), News::Mode(mode)) => *before = mode,
            (_, news) => {
                self.said += SAID_EACH + news.len();
                self.news.push_back(news);
            }
        }
    }
}
