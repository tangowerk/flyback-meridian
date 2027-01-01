//! An app or emulator as one file: program, name, picture, version and licence. Anybody may bring one, and it starts without a question: nothing
//! in it is believed. What `App::read` lets through fits into a room and says where each part of it goes; what the program does there is
//! no business of this crate, it only ever has its room.
//!
//! The program is linked to [`BASE`], an address that only the memory map of a guest has. So nothing in it needs to be changed when it is loaded,
//! and a file has no list of places to write to.
//!
//! ```text
//! 0    magic, contract, sizes, entry, what it needs, sum, build (little endian, see `HEAD`)
//! 128  name 8, title 40, version 16, padded with zeros
//! 192  picture, licence, what it says about itself (see `about`, only with `ABOUT`), code, constants, data, one after the other: the program, all of which is loaded
//!      zeros up to a multiple of `OWN_BLOCK`, and data of its own to the end of the file, if it has some
//! ```
//!
//! Its own data may be much larger than its room. Flyback never reads it by itself: the app asks for pieces of it while it runs (`Wish::Read`). So
//! an app with large files is still one file, which is copied, replaced and removed as one.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod about;
pub mod trust;
pub mod choice;
pub mod elf;

use alloc::vec::Vec;

use about::About;
use core::fmt;
use core::ops::Range;

/// Grows with every change of what kernel and guests say to each other. An app only starts with the kernel it was made for. What is only added,
/// so that apps that don't use it notice nothing, gets a bit in `KNOWN` instead.
/// 2 is out since 0.1.0, 3 since 0.2.0: once a release has it, a number is never used for anything else.
pub const CONTRACT: u32 = 3;
/// What an app may need beyond that and this Flyback has, one bit each. With one that isn't here it needs a newer Flyback.
pub const KNOWN: u32 = NEEDS_OWN | CHIP | SMALL | ABOUT | HELPER | NOISE | SECURE | DIAL | WORDS | GIVE | COLOURS;
/// Bit of `Parts::needs`: it reads data of its own from its file.
pub const NEEDS_OWN: u32 = 1;
/// The same: it draws with the graphics chip itself: `svc #2` (kernel, chip.rs). Only in a large room.
/// No state is made of it while it runs, only when the menu opens and at its end.
pub const CHIP: u32 = 1 << 1;
/// The same: it also runs in a room of `SMALL_ROOM`, the only ones that a Pi with 1 GB has, and heeds how large its room is.
pub const SMALL: u32 = 1 << 2;
/// The same: it says about itself what Flyback knows of its own apps. So it needs a Flyback that reads that.
pub const ABOUT: u32 = 1 << 3;
/// The same: it isn't an app, but a helper of the kernel (`HELPERS`), and nobody can start it.
pub const HELPER: u32 = 1 << 4;
/// The same: it asks for random numbers (`Wish::Noise`).
pub const NOISE: u32 = 1 << 5;
/// The same: it makes calls that are encrypted (`Wish::Secure`).
pub const SECURE: u32 = 1 << 6;
/// The same: a modem in it dials (`Wish::Dial`).
pub const DIAL: u32 = 1 << 7;
/// The same: it gets the words that somebody types behind its name, and links.
pub const WORDS: u32 = 1 << 8;
/// The same: it hands files over that it has loaded (`Wish::Give`).
pub const GIVE: u32 = 1 << 9;
/// The same: it asks for the shell's colours (`Wish::Colours`).
pub const COLOURS: u32 = 1 << 10;
/// Those of which it also says it with words (`about::About::needs`).
const SAID: u32 = CHIP | SMALL | WORDS | GIVE | COLOURS;
/// The files of helpers, which lie beside those of the apps and come with a kernel and with updates as they do.
pub const HELPERS: [&str; 2] = ["https", COMMANDS];
/// The one that isn't loaded like an app: its constants are a program for the shell (crates/process), which has the commands that aren't in the kernel.
pub const COMMANDS: &str = "commands";
/// What a helper has, from `BASE` on as well: at the end a block for what it is asked, one that isn't there, and one for its stack.
pub const HELPER_ROOM: usize = 16 << 20;
/// Its heap ends here.
pub const HELPER_HEAP: usize = BASE + HELPER_ROOM - 3 * BLOCK;
/// Where the kernel puts a question, to be read only.
pub const HELPER_ASKED: usize = HELPER_ROOM - 3 * BLOCK;
/// Where the program finds itself: behind all memory and devices that there are.
pub const BASE: usize = 0x2_0000_0000;
/// What each app has, with everything in it.
pub const ROOM: usize = 128 << 20;
/// What one with `SMALL` has where memory is short. It sees the same addresses, but nothing between its heap and the code that it makes, and its
/// pictures are beside the room.
pub const SMALL_ROOM: usize = 32 << 20;
/// Rights are given to pieces of this size: code, constants and data each begin with a new one.
pub const BLOCK: usize = 2 << 20;
/// At least so much is left for what it asks for while it runs.
pub const LEAST_HEAP: usize = 1 << 20;
/// Its two pictures are at the end of the room: it draws one while the other is shown.
pub const PICTURE: usize = 2 << 20;
pub const PICTURES: usize = ROOM - 2 * PICTURE;
/// What a program that makes code of its own gets for that, right before its pictures: only there it may run what it has written.
pub const MADE: usize = 4 << 20;
pub const ENDING: &str = "app";
/// No file is larger: whoever reads one needs to know before.
pub const MOST: usize = 32 << 20;
/// More than a file on any card can have.
pub const MOST_OWN: u64 = 1 << 40;
/// Pixels of a picture's side.
pub const MOST_SIDE: usize = 256;
pub const MOST_LICENCE: usize = 256 << 10;

const MAGIC: &[u8; 8] = b"BEAMAPP\n";
const NAMES: usize = 128;
/// So much of a file tells what it is, see `Head`.
pub const HEAD: usize = 192;
const NEEDS: usize = 44;
const SUM: Range<usize> = 48..56;
const BUILD: Range<usize> = 56..64;
const OWN: Range<usize> = 64..72;
/// Bytes of what it says about itself.
const ABOUT_LEN: Range<usize> = 72..76;
/// Its own data begins at a multiple of this.
pub const OWN_BLOCK: usize = 512;

/// Parts of a file that `write` puts together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts<'a> {
    /// Of the folder with its states: capital letters and digits, 8 at most.
    pub name: &'a str,
    pub title: &'a str,
    /// For people.
    pub version: &'a str,
    /// When it was made, in seconds since 1970, like that of a kernel: of two files the one with the higher number is the newer one. 0: it isn't said.
    pub build: u64,
    /// Red, green, blue, line by line. Without one the size is 0.
    pub picture: &'a [u8],
    pub picture_size: (u16, u16),
    pub licence: &'a str,
    /// What it says about itself: `about::About` can read it, and its name is `name`. Empty: nothing, as Flyback's own ones, which Flyback knows.
    pub about: &'a str,
    pub code: &'a [u8],
    pub constants: &'a [u8],
    pub data: &'a [u8],
    /// Bytes behind the data that are zero at the start.
    pub zeros: usize,
    /// Where in the code it begins.
    pub entry: usize,
    /// Whether it makes code of its own.
    pub makes_code: bool,
    /// Bits of `KNOWN`. `write` adds `NEEDS_OWN` and `ABOUT` by itself.
    pub needs: u32,
    /// Bytes of its own data, which lie at `Head::own_at` of the file. Whoever writes the file puts them there.
    pub own: u64,
}

/// A file that can be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct App<'a> {
    pub parts: Parts<'a>,
    pub plan: Plan,
}

/// What the first `HEAD` bytes say: enough to choose between files without reading them. Whether the rest is whole only `App::read` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub version: &'a str,
    pub build: u64,
    /// Of the program with everything that is loaded, from the beginning of the file.
    pub size: usize,
    /// Bytes of its own data.
    pub own: u64,
    /// See `SMALL`.
    pub small: bool,
    /// Where it says something about itself, and how many bytes: none if it is one that Flyback knows.
    pub about: (usize, usize),
}

/// Where its parts go, from the beginning of the room. Code may only be read and executed, constants only be read, the rest never be executed.
#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Blocks of code, then of constants; all others are its own to write to.
    pub code: usize,
    pub constants: usize,
    /// Beginning of the data, and the first byte behind its zeros.
    pub data: usize,
    pub heap: usize,
    /// Blocks before the pictures for code that it makes: it may write to them and run them.
    pub made: usize,
}

/// A block of RAM: of the app's room, or of its pictures if these are beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    Room(usize),
    Pictures(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NoApp,
    /// The contract it was made for.
    Contract(u32),
    /// The bits that aren't in `KNOWN`.
    Needs(u32),
    Damaged,
    TooLarge,
    /// It has the name of another one.
    Other,
    /// It isn't Flyback's and doesn't say what it is.
    Silent,
    /// It isn't Flyback's, but called like one that is.
    Taken,
    /// Flyback knows no more by others.
    Many,
    /// This Pi has only small rooms, and it isn't `SMALL`.
    Room,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NoApp => f.write_str("not an app"),
            Error::Contract(n) if *n > CONTRACT => f.write_str("the app needs a newer Flyback"),
            Error::Needs(_) => f.write_str("the app needs a newer Flyback"),
            Error::Contract(_) => f.write_str("the app is too old for this Flyback"),
            Error::Damaged => f.write_str("the app's file is damaged"),
            Error::TooLarge => f.write_str("the app is too large"),
            Error::Other => f.write_str("the file has another app"),
            Error::Silent => f.write_str("the app says nothing about itself"),
            Error::Taken => f.write_str("the name of the app is one of Flyback's"),
            Error::Many => f.write_str("there are too many apps"),
            Error::Room => f.write_str("the app needs a Pi with 2 GB or more"),
        }
    }
}

impl core::error::Error for Error {}

impl Plan {
    /// `None`: it doesn't fit.
    pub fn new(code: usize, constants: usize, data: usize, zeros: usize, makes_code: bool) -> Option<Self> {
        let blocks = |bytes: usize| bytes.div_ceil(BLOCK);
        let (code, constants) = (blocks(code), blocks(constants));
        let start = code.checked_add(constants)?.checked_mul(BLOCK)?;
        let heap = start.checked_add(data)?.checked_add(zeros)?.checked_next_multiple_of(16)?;
        let made = if makes_code { MADE } else { 0 };
        (heap.checked_add(LEAST_HEAP)? <= PICTURES - made).then_some(Self { code, constants, data: start, heap, made: made / BLOCK })
    }

    /// Whether it has room as a helper.
    pub fn fits_helper(&self) -> bool {
        self.made == 0 && self.heap + LEAST_HEAP <= HELPER_HEAP - BASE
    }

    /// Which block of RAM is to be seen at the block `i` of its addresses. `small`: in a room of `SMALL_ROOM`.
    pub fn behind(&self, i: usize, small: bool) -> Option<Behind> {
        const AT: usize = PICTURES / BLOCK;
        // A small room ends with the code that is made.
        let end = SMALL_ROOM / BLOCK - self.made;
        match i {
            _ if !small => (i < ROOM / BLOCK).then_some(Behind::Room(i)),
            _ if i < end => Some(Behind::Room(i)),
            _ if self.made().contains(&i) => Some(Behind::Room(end + i - self.made().start)),
            _ => (AT..ROOM / BLOCK).contains(&i).then(|| Behind::Pictures(i - AT)),
        }
    }

    /// Where the heap of one in a small room ends, from the beginning of the room.
    pub fn small_end(&self) -> usize {
        SMALL_ROOM - self.made * BLOCK
    }

    /// The blocks that it may write to and run.
    pub fn made(&self) -> Range<usize> {
        PICTURES / BLOCK - self.made..PICTURES / BLOCK
    }
}

fn number(file: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?))
}

/// Text in a field with zeros behind it.
fn text(field: &[u8]) -> Option<&str> {
    let len = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    let (text, rest) = field.split_at(len);
    let text = core::str::from_utf8(text).ok()?;
    (rest.iter().all(|b| *b == 0) && is_line(text)).then_some(text)
}

/// It ends up on the screen, in the log and in lists.
fn is_line(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && !text.chars().any(char::is_control)
}

/// It is the name of a folder.
fn is_name(name: &str) -> bool {
    (1..=8).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Finds damage, not people who mean it: they can calculate it, too.
fn sum(file: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let part = |h: u64, data: &[u8]| {
        let (words, rest) = data.as_chunks::<8>();
        let h = words.iter().fold(step(h, data.len() as u64), |h, w| step(h, u64::from_le_bytes(*w)));
        rest.iter().fold(h, |h, b| step(h, *b as u64))
    };
    part(part(0, &file[..SUM.start]), &file[SUM.end..])
}

/// Whether the beginning of a file is that of an app, and which contract it was made for. That much holds for all contracts.
pub fn contract(file: &[u8]) -> Option<u32> {
    file.starts_with(MAGIC).then(|| number(file, 8)).flatten()
}

/// Whether an app can be read at all: that is said before anything else, whatever such a file looks like.
fn suits(file: &[u8]) -> Result<(), Error> {
    match contract(file) {
        None => Err(Error::NoApp),
        Some(CONTRACT) => match number(file, NEEDS).unwrap_or(0) & !KNOWN {
            0 => Ok(()),
            more => Err(Error::Needs(more)),
        },
        Some(other) => Err(Error::Contract(other)),
    }
}

/// A number of the head.
fn size(head: &[u8], at: usize) -> Option<usize> {
    number(head, at).map(|n| n as usize)
}

impl<'a> Head<'a> {
    /// Where its own data begins in the file.
    pub fn own_at(&self) -> u64 {
        self.size.next_multiple_of(OWN_BLOCK) as u64
    }

    /// Bytes of the whole file.
    pub fn whole(&self) -> u64 {
        if self.own == 0 { self.size as u64 } else { self.own_at() + self.own }
    }

    /// `file`: its beginning, `HEAD` bytes or more.
    pub fn read(file: &'a [u8]) -> Result<Self, Error> {
        suits(file)?;
        Self::parts(file).ok_or(Error::Damaged)
    }

    fn parts(file: &'a [u8]) -> Option<Self> {
        let head = file.get(..HEAD)?;
        let side = size(head, 36)?;
        let picture = (side & 0xFFFF) * (side >> 16) * 3;
        // Behind it: code, constants, data, licence, about.
        let size = [16, 20, 24, 32, ABOUT_LEN.start].into_iter().try_fold(HEAD + picture, |all, at| all.checked_add(size(head, at)?))?;
        let own = u64::from_le_bytes(head[OWN].try_into().ok()?);
        let needs = number(head, NEEDS)?;
        if (own > 0) != (needs & NEEDS_OWN != 0) || own > MOST_OWN || (number(head, ABOUT_LEN.start)? > 0) != (needs & ABOUT != 0) {
            return None;
        }
        let about = (HEAD + picture + self::size(head, 32)?, self::size(head, ABOUT_LEN.start)?);
        let names = &head[NAMES..];
        let name = text(&names[..8]).filter(|n| is_name(n))?;
        Some(Self { name, title: text(&names[8..48])?, version: text(&names[48..])?, build: u64::from_le_bytes(head[BUILD].try_into().ok()?), size, own, small: needs & SMALL != 0, about })
    }
}

impl<'a> App<'a> {
    /// All that is needed to load it, or why not. `file`: the first `Head::size` bytes, or all of it. Nobody has looked at its own data.
    pub fn read(file: &'a [u8]) -> Result<Self, Error> {
        let head = Head::read(file)?;
        if head.size > MOST {
            return Err(Error::TooLarge);
        }
        let Some((program, rest)) = file.split_at_checked(head.size) else { return Err(Error::Damaged) };
        let between = (head.own_at() as usize - head.size).min(rest.len());
        if !rest.is_empty() && (file.len() as u64 != head.whole() || rest[..between].iter().any(|b| *b != 0)) || program[SUM] != sum(program).to_le_bytes() {
            return Err(Error::Damaged);
        }
        Self::parts(program).ok_or(Error::Damaged)?
    }

    fn parts(file: &'a [u8]) -> Option<Result<Self, Error>> {
        let (head, mut rest) = file.split_at_checked(HEAD)?;
        let Head { name, title, version, build, own, .. } = Head::parts(head)?;
        let size = |at| size(head, at);
        let [entry, code, constants, data, zeros, licence, side, about] = [size(12)?, size(16)?, size(20)?, size(24)?, size(28)?, size(32)?, size(36)?, size(ABOUT_LEN.start)?];
        let (width, height) = (side & 0xFFFF, side >> 16);
        // 0 or 1; files from before this have zeros there.
        let makes_code = number(head, 40)?;
        if makes_code > 1 || head[ABOUT_LEN.end..NAMES].iter().any(|b| *b != 0) || width.max(height) > MOST_SIDE || (width == 0) != (height == 0) || licence > MOST_LICENCE || about > about::MOST {
            return None;
        }
        let mut take = |n: usize| rest.split_off(..n);
        let parts = Parts {
            name, title, version, build, picture: take(width * height * 3)?, picture_size: (width as u16, height as u16), licence: core::str::from_utf8(take(licence)?).ok()?, about: core::str::from_utf8(take(about)?).ok()?,
            code: take(code)?, constants: take(constants)?, data: take(data)?, zeros, entry, makes_code: makes_code != 0, needs: number(head, NEEDS)?, own,
        };
        // Twice the same, or one of them isn't true.
        let agrees = |it: &About| it.name.eq_ignore_ascii_case(name) && it.title == title && it.version == version && it.needs() == parts.needs & SAID;
        match About::read(parts.about) {
            _ if about == 0 => {}
            Ok(it) if agrees(&it) => {}
            Err(about::Error::Newer(_)) => return Some(Err(Error::Needs(ABOUT))),
            _ => return None,
        }
        if !rest.is_empty() || !entry.is_multiple_of(4) || entry.checked_add(4)? > code {
            return None;
        }
        let fits = |plan: &Plan| parts.needs & SMALL == 0 || plan.heap + LEAST_HEAP <= plan.small_end();
        Some(Plan::new(code, constants, data, zeros, parts.makes_code).filter(fits).map(|plan| Self { parts, plan }).ok_or(Error::TooLarge))
    }
}

/// The file of an app, without its own data: zeros up to `Head::own_at` and then that belong behind it. What comes out can be read again, or
/// there is an error.
pub fn write(parts: &Parts) -> Result<Vec<u8>, Error> {
    let small = |n: usize| u32::try_from(n).map_err(|_| Error::TooLarge);
    let mut file = Vec::from(*MAGIC);
    let (width, height) = parts.picture_size;
    if parts.picture.len() != width as usize * height as usize * 3 {
        return Err(Error::Damaged);
    }
    for n in [CONTRACT, small(parts.entry)?, small(parts.code.len())?, small(parts.constants.len())?, small(parts.data.len())?, small(parts.zeros)?, small(parts.licence.len())?, width as u32 | (height as u32) << 16, parts.makes_code as u32, parts.needs | if parts.own > 0 { NEEDS_OWN } else { 0 } | if parts.about.is_empty() { 0 } else { ABOUT }] {
        file.extend(n.to_le_bytes());
    }
    file.resize(BUILD.start, 0);
    file.extend(parts.build.to_le_bytes());
    file.extend(parts.own.to_le_bytes());
    file.extend(small(parts.about.len())?.to_le_bytes());
    file.resize(NAMES, 0);
    for (text, end) in [(parts.name, 8), (parts.title, 48), (parts.version, 64)] {
        file.extend(text.as_bytes());
        // Longer than its field.
        if file.len() > NAMES + end {
            return Err(Error::Damaged);
        }
        file.resize(NAMES + end, 0);
    }
    for part in [parts.picture, parts.licence.as_bytes(), parts.about.as_bytes(), parts.code, parts.constants, parts.data] {
        file.extend(part);
    }
    let sum = sum(&file);
    file[SUM].copy_from_slice(&sum.to_le_bytes());
    App::read(&file)?;
    Ok(file)
}
