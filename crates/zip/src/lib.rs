//! Files out of a .zip, in small steps of a few thousand bytes: of one that is in memory with `Unpack`, of a larger one that is read in pieces
//! with `Stream`. `Look` reads only the list at its end.
//!
//! `gzip`, `tar` and `cpio` read and write what others have for the same, `deflate` packs.
//!
//! Nothing that such a file says is believed: sizes are looked at before there is memory for them, what comes out has to have exactly the size and the
//! sum that were promised, no two files may share bytes, and a name can't lead out of its folder. What isn't understood is said: [`Fault`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cpio;
pub mod deflate;
pub mod gzip;
pub mod inflate;
pub mod tar;
pub mod write;

use alloc::{string::{String, ToString}, vec, vec::Vec};
use core::{fmt, ops::Range};
use inflate::{Inflate, Source};

/// The list is found in so many bytes at the end of the file, or not at all.
pub const TAIL: usize = END + 65535;
/// Most files in one.
pub const MOST: usize = 1000;
/// Bytes of the longest list: each with a long name, and some more for what others write beside it.
pub const LIST: usize = MOST * 400;

const END: usize = 22;
const ENTRY: usize = 46;
const LOCAL: usize = 30;
const LONGEST: usize = 255;
/// Files of the list in a step.
const SOME: usize = 64;
/// Bytes of a step.
const STEP: usize = 4096;
/// Deflate can't make more of one byte.
const RATIO: u64 = 1032;
/// Packed bytes that a step reads at most: a piece of a block that isn't packed at all, and what is read before it is needed.
const AHEAD: u64 = (1 << 14) + 64;
/// The end of most .zips says it all. Only if something long is written behind it more is read.
const SHORT: usize = 4096;

/// What is wrong with it, in words for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    NotAZip,
    Damaged,
    /// A file isn't as long as it says, or can't be.
    Size,
    /// It isn't what was packed.
    Sum,
    /// Two files share their bytes.
    Shared,
    Encrypted,
    /// Packed in a way other than deflate.
    Method(u16),
    Zip64,
    Parts,
    TooMany,
    /// It leads out of its folder, is too long, or no name at all.
    Name,
    /// More than the one who asks has room for.
    TooLarge,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fault::NotAZip => "it isn't a .zip, or the end of it is missing",
            Fault::Damaged => "the .zip is damaged",
            Fault::Size => "the .zip is damaged: a file in it hasn't the size it says",
            Fault::Sum => "the .zip is damaged: the sum of the file in it is wrong",
            Fault::Shared => "the .zip is damaged: two files in it are at the same place",
            Fault::Encrypted => "it is locked with a password",
            Fault::Method(n) => return write!(f, "it is packed in a way that isn't known here ({n}): pack it again as an ordinary .zip"),
            Fault::Zip64 => "it is a .zip for more than 4 GB (zip64)",
            Fault::Parts => "it is only one part of a .zip in several",
            Fault::TooMany => return write!(f, "more than {MOST} files are in the .zip"),
            Fault::Name => "a file in the .zip has a name that leads out of its folder, or none that a file can have",
            Fault::TooLarge => "the file in the .zip is too large",
        })
    }
}

impl From<inflate::Damaged> for Fault {
    fn from(_: inflate::Damaged) -> Self {
        Fault::Damaged
    }
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Where the list of files is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List {
    pub at: u64,
    pub len: usize,
    count: usize,
    /// Something stands before the .zip, a program that unpacks it: all places are so much further on.
    shift: u64,
}

/// `tail`: the last bytes of the file, [`TAIL`] or all of it.
pub fn find(tail: &[u8], size: u64) -> Result<List, Fault> {
    let is_end = |at: &usize| tail[*at..].starts_with(b"PK\x05\x06") && le16(tail, at + 20).is_some_and(|comment| at + END + comment as usize <= tail.len());
    let end = (0..(tail.len() + 1).saturating_sub(END)).rev().find(is_end).ok_or(Fault::NotAZip)?;
    let short = |at: usize| le16(tail, end + at).unwrap_or(0);
    let long = |at: usize| le32(tail, end + at).unwrap_or(0);
    let (disk, first, here, count, len, at) = (short(4), short(6), short(8), short(10), long(12), long(16));
    if count == u16::MAX || len == u32::MAX || at == u32::MAX {
        return Err(Fault::Zip64);
    }
    if disk != 0 || first != 0 || here != count {
        return Err(Fault::Parts);
    }
    if count as usize > MOST || len as usize > LIST {
        return Err(Fault::TooMany);
    }
    let end = (size + end as u64).checked_sub(tail.len() as u64).ok_or(Fault::Damaged)?;
    let from = end.checked_sub(len as u64).ok_or(Fault::Damaged)?;
    let shift = from.checked_sub(at as u64).ok_or(Fault::Damaged)?;
    Ok(List { at: from, len: len as usize, count: count as usize, shift })
}

/// A file in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// With its folders, `/` between them.
    pub name: String,
    pub size: u32,
    packed: u32,
    sum: u32,
    method: u16,
    is_locked: bool,
    at: u64,
    /// Here the next one begins, or the list.
    until: u64,
}

impl Entry {
    /// Of its contents, as the .zip says it.
    pub fn sum(&self) -> u32 {
        self.sum
    }

    /// Where it begins in the .zip.
    pub fn at(&self) -> u64 {
        self.at
    }
}

/// The list on its way to be read: 1000 names at once take longer than a turn may.
pub struct Entries {
    list: List,
    all: Vec<Entry>,
    folders: Vec<Entry>,
    at: usize,
}

impl Entries {
    pub fn new(list: &List) -> Self {
        Self { list: *list, all: Vec::with_capacity(list.count), folders: Vec::new(), at: 0 }
    }

    /// The next few. All files, in the order of the list, once it is read. `data`: the bytes of the file at [`List::at`].
    pub fn step(&mut self, data: &[u8]) -> Result<Option<Vec<Entry>>, Fault> {
        let data = data.get(..self.list.len).ok_or(Fault::Damaged)?;
        let left = self.list.count - self.all.len() - self.folders.len();
        self.read(data, left.min(SOME))?;
        if left > SOME {
            return Ok(None);
        }
        self.place()?;
        Ok(Some(core::mem::take(&mut self.all)))
    }

    fn read(&mut self, data: &[u8], count: usize) -> Result<(), Fault> {
        for _ in 0..count {
            let head = data.get(self.at..self.at + ENTRY).filter(|h| h.starts_with(b"PK\x01\x02")).ok_or(Fault::Damaged)?;
            let short = |at: usize| le16(head, at).unwrap_or(0);
            let long = |at: usize| le32(head, at).unwrap_or(0);
            let (flags, method, name, more) = (short(8), short(10), short(28) as usize, short(30) as usize + short(32) as usize);
            let (sum, packed, size, place) = (long(16), long(20), long(24), long(42));
            if packed == u32::MAX || size == u32::MAX || place == u32::MAX {
                return Err(Fault::Zip64);
            }
            if short(34) != 0 {
                return Err(Fault::Parts);
            }
            let bytes = data.get(self.at + ENTRY..self.at + ENTRY + name).ok_or(Fault::Damaged)?;
            self.at += ENTRY + name + more;
            let mut name = read_name(bytes, flags & 1 << 11 != 0)?;
            let is_folder = name.ends_with('/');
            if is_folder {
                name.pop();
            }
            check(&name)?;
            let entry = Entry { name, size, packed, sum, method, is_locked: flags & 1 != 0, at: self.list.shift + place as u64, until: self.list.at };
            if is_folder { self.folders.push(entry) } else { self.all.push(entry) }
        }
        Ok(())
    }

    /// Each ends before the next one begins, and the last one before the list. Folders have nothing in them, but a place.
    fn place(&mut self) -> Result<(), Fault> {
        let mut order: Vec<&mut Entry> = self.all.iter_mut().chain(&mut self.folders).collect();
        order.sort_unstable_by_key(|e| e.at);
        let mut next = self.list.at;
        for e in order.into_iter().rev() {
            let least = e.at + LOCAL as u64 + e.packed as u64;
            if least > next {
                return Err(if next == self.list.at { Fault::Damaged } else { Fault::Shared });
            }
            (e.until, next) = (next, e.at);
        }
        Ok(())
    }
}

/// Letters of the first PCs from 128 on: a name is in them if it doesn't say otherwise.
const OLD: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

/// Of systems whose names are only bytes.
fn any_name(bytes: &[u8]) -> String {
    core::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| *b as char).collect(), String::from)
}

fn read_name(bytes: &[u8], is_utf8: bool) -> Result<String, Fault> {
    if bytes.len() > LONGEST {
        return Err(Fault::Name);
    }
    let name = match core::str::from_utf8(bytes) {
        Ok(name) => name.to_string(),
        Err(_) if is_utf8 => return Err(Fault::Name),
        Err(_) => bytes.iter().map(|b| if b.is_ascii() { *b as char } else { OLD.chars().nth(*b as usize - 128).unwrap_or('?') }).collect(),
    };
    // Some programs write it like that.
    Ok(name.replace('\\', "/"))
}

fn check(name: &str) -> Result<(), Fault> {
    let is_bad = name.chars().any(char::is_control) || name.split('/').any(|part| matches!(part, "" | "." | ".."));
    if is_bad { Err(Fault::Name) } else { Ok(()) }
}

/// What is in a .zip, from as little of it as is needed.
pub struct Look {
    size: u64,
    list: Option<(List, Entries)>,
    /// What is wanted from `at` on, and how much of it is there.
    data: Vec<u8>,
    at: u64,
    got: usize,
}

impl Look {
    pub fn new(size: u64) -> Self {
        let mut look = Self { size, list: None, data: Vec::new(), at: 0, got: 0 };
        look.end(SHORT);
        look
    }

    fn end(&mut self, len: usize) {
        let len = self.size.min(len as u64);
        self.want(self.size - len, len as usize);
    }

    fn want(&mut self, at: u64, len: usize) {
        (self.at, self.got, self.data) = (at, 0, vec![0; len]);
    }

    /// Where to read on, and into what. Empty: all of it is there.
    pub fn rest(&mut self) -> (u64, &mut [u8]) {
        (self.at + self.got as u64, &mut self.data[self.got..])
    }

    /// So much of `rest` was read.
    pub fn add(&mut self, bytes: usize) {
        self.got = (self.got + bytes).min(self.data.len());
    }

    /// Once `rest` is empty: all files in it, or `None` if there is more to do.
    pub fn poll(&mut self) -> Result<Option<Vec<Entry>>, Fault> {
        if let Some((list, entries)) = &mut self.list {
            return entries.step(&self.data[(list.at - self.at) as usize..]);
        }
        match find(&self.data, self.size) {
            Ok(list) => {
                // What is there already needn't be read again.
                if list.at < self.at {
                    self.want(list.at, list.len);
                }
                self.list = Some((list, Entries::new(&list)));
            }
            Err(Fault::NotAZip) if self.at > 0 && self.data.len() < TAIL => self.end(TAIL),
            Err(why) => return Err(why),
        }
        Ok(None)
    }
}

/// One file on its way out, from pieces of the .zip.
pub struct Stream {
    /// What is still to be read of the packed bytes. They have to end at `until`, where something else begins.
    packed: Range<u64>,
    /// The bytes before them say how far away they are.
    has_head: bool,
    /// `None`: they aren't packed at all.
    inflate: Option<Inflate>,
    method: u16,
    until: u64,
    size: u64,
    made: u64,
    want: u32,
    sum: u32,
    /// Steps that may still come: blocks may be empty, but nobody writes millions of them.
    left: u64,
}

impl Stream {
    pub fn new(entry: &Entry) -> Result<Self, Fault> {
        if entry.is_locked {
            return Err(Fault::Encrypted);
        }
        if !matches!(entry.method, 0 | 8) {
            return Err(Fault::Method(entry.method));
        }
        let (size, packed) = (entry.size as u64, entry.packed as u64);
        if entry.method == 0 && size != packed || size > packed * RATIO {
            return Err(Fault::Size);
        }
        let inflate = (entry.method == 8).then(Inflate::raw);
        let packed = entry.at..entry.at + packed;
        Ok(Self { packed, has_head: false, inflate, method: entry.method, until: entry.until, size, made: 0, want: entry.sum, sum: !0, left: 1000 + size / 16 })
    }

    /// These bytes of the .zip have to be there for the next step.
    pub fn wants(&self) -> Range<u64> {
        let from = self.packed.start;
        if self.has_head { from..self.packed.end.min(from + AHEAD) } else { from..from + LOCAL as u64 }
    }

    /// The next few thousand bytes, or none if only something was read. `None`: it is complete, and as it was. `data`: what is in the .zip from `at` on.
    pub fn step<'a>(&'a mut self, data: &'a [u8], at: u64) -> Result<Option<&'a [u8]>, Fault> {
        let wants = self.wants();
        let place = |n: u64| n.checked_sub(at).and_then(|n| usize::try_from(n).ok()).filter(|n| *n <= data.len()).ok_or(Fault::Damaged);
        let (from, to) = (place(wants.start)?, place(wants.end)?);
        if !self.has_head {
            let head = &data[from..to];
            // Its sizes may be missing here, but it has to be packed in the same way.
            if !head.starts_with(b"PK\x03\x04") || le16(head, 8) != Some(self.method) {
                return Err(Fault::Damaged);
            }
            let more = |at: usize| le16(head, at).unwrap_or(0) as u64;
            let before = LOCAL as u64 + more(26) + more(28);
            self.packed = self.packed.start + before..self.packed.end + before;
            if self.packed.end > self.until {
                return Err(Fault::Damaged);
            }
            self.has_head = true;
            return Ok(Some(&[]));
        }
        let more = match &mut self.inflate {
            None => {
                let to = to.min(from + 2 * STEP);
                (to > from).then(|| &data[from..to])
            }
            Some(inflate) => {
                self.left = self.left.checked_sub(1).ok_or(Fault::Damaged)?;
                let mut source = Source { data: &data[..to], at: from, end: to };
                let more = inflate.more(STEP, &mut source)?;
                self.packed.start += (source.at - from) as u64;
                more
            }
        };
        let Some(more) = more else {
            return match () {
                _ if self.made != self.size => Err(Fault::Size),
                _ if !self.sum != self.want => Err(Fault::Sum),
                _ => Ok(None),
            };
        };
        if self.method == 0 {
            self.packed.start += more.len() as u64;
        }
        self.made += more.len() as u64;
        if self.made > self.size {
            return Err(Fault::Size);
        }
        self.sum = crc(self.sum, more);
        Ok(Some(more))
    }
}

/// One file out of a .zip that is in memory.
pub struct Unpack {
    stream: Stream,
    out: Vec<u8>,
}

impl Unpack {
    /// `most`: a larger one isn't wanted.
    pub fn new(entry: &Entry, most: usize) -> Result<Self, Fault> {
        let size = entry.size as usize;
        if size > most && !entry.is_locked {
            return Err(Fault::TooLarge);
        }
        let stream = Stream::new(entry)?;
        let mut out = Vec::new();
        out.try_reserve_exact(size).map_err(|_| Fault::TooLarge)?;
        Ok(Self { stream, out })
    }

    /// `zip`: the whole file. True: it is complete, and as it was.
    pub fn step(&mut self, zip: &[u8]) -> Result<bool, Fault> {
        let more = self.stream.step(zip, 0)?;
        self.out.extend_from_slice(more.unwrap_or_default());
        Ok(more.is_none())
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

const SUMS: [u32; 256] = {
    let (mut all, mut i) = ([0; 256], 0);
    while i < 256 {
        let (mut c, mut bit) = (i as u32, 0);
        while bit < 8 {
            c = c >> 1 ^ if c & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        all[i] = c;
        i += 1;
    }
    all
};

/// Goes on with a sum that began with `!0`; turned around in the end it is the CRC-32 that everybody has.
pub fn crc(from: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(from, |c, b| c >> 8 ^ SUMS[(c as u8 ^ b) as usize])
}
