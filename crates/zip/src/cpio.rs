//! cpio archives in the two forms that go between systems: `newc` (SVR4, with or without sums) and `odc` (the old one of POSIX). Read and written as they
//! come, one file after the other.
//!
//! What it says about itself isn't believed: numbers have to be numbers, a name can't lead out of its folder, and no more memory is taken than for a long name.

use crate::{any_name, tar::{Kind, Member}};
use alloc::{format, string::String, vec::Vec};
use core::fmt;

/// Of a name. No disk here takes a longer path.
const LONGEST: u64 = 4096;
/// Behind the last file.
const TRAILER: &str = "TRAILER!!!";
/// Others fill the last block of a tape.
const BLOCK: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    NotACpio,
    /// With numbers as the computer has them that made it.
    Binary,
    Damaged,
    /// It ends in the middle.
    Short,
    /// The bytes of a file aren't those that were packed.
    Sum,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fault::NotACpio => "it isn't a cpio archive",
            Fault::Binary => "it is a cpio archive in the oldest form (bin), which isn't known here: pack it again with -H newc",
            Fault::Damaged => "the archive is damaged",
            Fault::Short => "the end of the archive is missing",
            Fault::Sum => "the archive is damaged: the sum of a file in it is wrong",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Newc,
    Odc,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// It goes on with more of the archive: `add`, or `end` if there is no more.
    More,
    /// `twin`: other names in the archive with the same number are the same file. In `newc` only the last of them has its bytes.
    Member { member: Member, twin: Option<(u64, u64)> },
    /// The next bytes of this one.
    Data(&'a [u8]),
    /// All of this one was there. After each `Member`.
    End,
    /// Nothing comes any more.
    Over,
}

enum At {
    Head,
    /// `sum`: what is left of the one that was promised.
    Data { left: u64, pad: usize, sum: Option<u32> },
    Over,
}

/// Reads bytes as they come.
pub struct Uncpio {
    data: Vec<u8>,
    from: usize,
    ended: bool,
    at: At,
    any: bool,
}

impl Default for Uncpio {
    fn default() -> Self {
        Self::new()
    }
}

impl Uncpio {
    pub fn new() -> Self {
        Self { data: Vec::new(), from: 0, ended: false, at: At::Head, any: false }
    }

    pub fn add(&mut self, data: &[u8]) {
        self.data.drain(..self.from);
        self.from = 0;
        self.data.extend_from_slice(data);
    }

    /// There is no more of it.
    pub fn end(&mut self) {
        self.ended = true;
    }

    pub fn step(&mut self) -> Result<Next<'_>, Fault> {
        let there = self.data.len() - self.from;
        match &mut self.at {
            At::Over => Ok(Next::Over),
            At::Data { left: 0, pad, sum } => {
                if sum.is_some_and(|sum| sum != 0) {
                    return Err(Fault::Sum);
                }
                if there < *pad {
                    return if self.ended { Err(Fault::Short) } else { Ok(Next::More) };
                }
                self.from += *pad;
                self.at = At::Head;
                Ok(Next::End)
            }
            At::Data { left, sum, .. } => {
                if there == 0 {
                    return if self.ended { Err(Fault::Short) } else { Ok(Next::More) };
                }
                let n = (there as u64).min(*left);
                *left -= n;
                self.from += n as usize;
                let data = &self.data[self.from - n as usize..self.from];
                if let Some(sum) = sum {
                    *sum = data.iter().fold(*sum, |sum, b| sum.wrapping_sub((*b).into()));
                }
                Ok(Next::Data(data))
            }
            At::Head => self.head(),
        }
    }

    fn head(&mut self) -> Result<Next<'static>, Fault> {
        let there = &self.data[self.from..];
        let wrong = if self.any { Fault::Damaged } else { Fault::NotACpio };
        let missing = if self.ended { Err(if self.any || is_head(there) { Fault::Short } else { Fault::NotACpio }) } else { Ok(Next::More) };
        let Some(magic) = there.first_chunk::<6>() else { return missing };
        let head = match magic {
            b"070701" | b"070702" => {
                let Some(head) = there.get(..NEWC) else { return missing };
                Head::newc(head)
            }
            b"070707" => {
                let Some(head) = there.get(..ODC) else { return missing };
                Head::odc(head)
            }
            [0xC7, 0x71, ..] | [0x71, 0xC7, ..] if !self.any => return Err(Fault::Binary),
            _ => return Err(wrong),
        };
        let head = head.ok_or(wrong)?;
        if head.name == 0 || head.name > LONGEST {
            return Err(wrong);
        }
        let (from, len) = (head.len, head.name as usize);
        let whole = if head.is_new { (from + len).next_multiple_of(4) } else { from + len };
        if there.len() < whole {
            return missing;
        }
        // The last byte of a name is always 0.
        let Some((0, name)) = there[from..from + len].split_last() else { return Err(wrong) };
        let name = any_name(name.split(|b| *b == 0).next().unwrap_or_default());
        self.from += whole;
        self.any = true;
        if name == TRAILER {
            self.at = At::Over;
            return Ok(Next::Over);
        }
        let kind = match head.mode & 0o170_000 {
            0o040_000 => Kind::Folder,
            // Some leave it out.
            0o100_000 | 0 => Kind::File,
            0o120_000 => Kind::Link,
            _ => Kind::Other,
        };
        let twin = (head.links > 1 && kind == Kind::File).then_some((head.device, head.number));
        let pad = if head.is_new { head.size.wrapping_neg() as usize % 4 } else { 0 };
        // The other names of a file have its sum, too, but not its bytes.
        let sum = head.sum.filter(|_| kind == Kind::File && head.size > 0);
        self.at = At::Data { left: head.size, pad, sum };
        Ok(Next::Member { member: Member { name, kind, size: head.size, time: head.time }, twin })
    }
}

const NEWC: usize = 110;
const ODC: usize = 76;

struct Head {
    /// Bytes of the head itself.
    len: usize,
    is_new: bool,
    mode: u64,
    links: u64,
    device: u64,
    number: u64,
    size: u64,
    time: u64,
    name: u64,
    sum: Option<u32>,
}

impl Head {
    fn newc(head: &[u8]) -> Option<Self> {
        let mut all = [0; 13];
        for (n, field) in all.iter_mut().zip(head[6..].chunks(8)) {
            *n = number(field, 16)?;
        }
        let [number, mode, _, _, links, time, size, major, minor, _, _, name, sum] = all;
        Some(Self { len: NEWC, is_new: true, mode, links, device: major << 32 | minor, number, size, time, name, sum: (head[5] == b'2').then_some(sum as u32) })
    }

    fn odc(head: &[u8]) -> Option<Self> {
        let field = |from: usize, len: usize| number(&head[from..from + len], 8);
        Some(Self {
            len: ODC, is_new: false, device: field(6, 6)?, number: field(12, 6)?, mode: field(18, 6)?, links: field(36, 6)?, time: field(48, 11)?, name: field(59, 6)?, size: field(65, 11)?, sum: None,
        })
    }
}

/// Only digits, as many as there are.
fn number(field: &[u8], base: u32) -> Option<u64> {
    field.iter().try_fold(0, |n: u64, b| Some(n * u64::from(base) + u64::from(char::from(*b).to_digit(base)?)))
}

/// Whether a file begins like an archive that can be read here.
pub fn is_head(head: &[u8]) -> bool {
    [b"070701", b"070702", b"070707"].iter().any(|m| head.starts_with(&m[..]))
}

/// Writes heads, and counts what it has said.
pub struct Cpio {
    format: Format,
    files: u64,
    bytes: u64,
}

impl Cpio {
    pub fn new(format: Format) -> Self {
        Self { format, files: 0, bytes: 0 }
    }

    /// What stands in front of a file. Its bytes follow, and then `end`. `None`: this form has no room for such a size or name.
    pub fn begin(&mut self, name: &str, is_folder: bool, size: u64, time: u64) -> Option<Vec<u8>> {
        self.files += 1;
        let (mode, links) = if is_folder { (0o040_755, 2) } else { (0o100_644, 1) };
        self.head(name, mode, links, size, time)
    }

    fn head(&mut self, name: &str, mode: u32, links: u32, size: u64, time: u64) -> Option<Vec<u8>> {
        let len = name.len() as u64 + 1;
        let mut out = match self.format {
            Format::Newc => {
                let (size, time) = (u32::try_from(size).ok()?, time.min(u32::MAX.into()));
                format!("070701{:08x}{mode:08x}{:08x}{:08x}{links:08x}{time:08x}{size:08x}{:08x}{:08x}{:08x}{:08x}{len:08x}{:08x}", self.files as u32, 0, 0, 0, 0, 0, 0, 0)
            }
            Format::Odc => {
                if size >> 33 != 0 {
                    return None;
                }
                let time = time.min((1 << 33) - 1);
                format!("070707{:06o}{:06o}{mode:06o}{:06o}{:06o}{links:06o}{:06o}{time:011o}{len:06o}{size:011o}", 0, self.files % (1 << 18), 0, 0, 0)
            }
        }
        .into_bytes();
        if len > LONGEST {
            return None;
        }
        out.extend(name.as_bytes());
        out.push(0);
        self.fill(&mut out);
        self.bytes += out.len() as u64 + size;
        Some(out)
    }

    fn fill(&self, out: &mut Vec<u8>) {
        if self.format == Format::Newc {
            out.resize(out.len().next_multiple_of(4), 0);
        }
    }

    /// What is behind a file of this size.
    pub fn end(&mut self, size: u64) -> Vec<u8> {
        let n = if self.format == Format::Newc { size.wrapping_neg() as usize % 4 } else { 0 };
        self.bytes += n as u64;
        alloc::vec![0; n]
    }

    /// Behind the last file.
    pub fn finish(mut self) -> Vec<u8> {
        self.files = 0;
        let mut out = self.head(TRAILER, 0, 1, 0, 0).unwrap_or_default();
        out.resize(out.len() + self.bytes.wrapping_neg() as usize % BLOCK as usize, 0);
        out
    }
}

/// As others write a name that begins at the folder one is in.
pub fn plain(name: &str) -> String {
    let mut name = name;
    while let Some(rest) = name.strip_prefix("./") {
        name = rest.trim_start_matches('/');
    }
    if name.is_empty() { ".".into() } else { name.into() }
}
