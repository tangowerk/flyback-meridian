//! .tar, as POSIX, GNU and the old systems write it: read and written as it comes, one file after the other.
//!
//! What it says about itself isn't believed: each head has a sum, a name can't lead out of its folder, and no more memory is taken than for a long name.

use crate::any_name;
use alloc::{string::{String, ToString}, vec, vec::Vec};
use core::fmt;

const BLOCK: usize = 512;
/// Of a long name, or of what POSIX writes in front of a file.
const LONGEST: u64 = 64 << 10;
/// A larger one is a mistake.
const LARGEST: u64 = 1 << 50;
/// Heads that only say something about the next one.
const REMARKS: usize = 20;

/// Two empty blocks end it.
pub const END: [u8; 2 * BLOCK] = [0; 2 * BLOCK];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    NotATar,
    Damaged,
    /// It ends in the middle.
    Short,
    /// A file with holes.
    Sparse,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fault::NotATar => "it isn't a .tar",
            Fault::Damaged => "the .tar is damaged",
            Fault::Short => "the end of the .tar is missing",
            Fault::Sparse => "a file in the .tar has holes, which isn't known here: pack it again without --sparse",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// To a file of this name: other systems have that.
    Link,
    /// A device and the like.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// As it is written there.
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Seconds since 1970.
    pub time: u64,
}

impl Member {
    /// Its path in the folder it goes to, empty for that itself. `None`: it leads out of it. A stroke in front is left out, as others do it.
    pub fn path(&self) -> Option<String> {
        let parts: Vec<&str> = self.name.split('/').filter(|p| !matches!(*p, "" | ".")).collect();
        let is_bad = self.name.chars().any(char::is_control) || parts.contains(&"..");
        (!is_bad).then(|| parts.join("/"))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// It goes on with more of the .tar: `add`, or `end` if there is no more.
    More,
    Member(Member),
    /// The next bytes of this one.
    Data(&'a [u8]),
    /// All of this one was there. After each `Member`.
    End,
    /// Nothing comes any more.
    Over,
}

enum At {
    Head,
    Data { left: u64, pad: usize },
    Over,
}

/// Reads bytes as they come.
pub struct Untar {
    data: Vec<u8>,
    from: usize,
    ended: bool,
    at: At,
    any: bool,
    /// What was said about the next one.
    name: Option<String>,
    size: Option<u64>,
    remarks: usize,
}

impl Default for Untar {
    fn default() -> Self {
        Self::new()
    }
}

impl Untar {
    pub fn new() -> Self {
        Self { data: Vec::new(), from: 0, ended: false, at: At::Head, any: false, name: None, size: None, remarks: 0 }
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
        loop {
            let there = self.data.len() - self.from;
            match &mut self.at {
                At::Over => return Ok(Next::Over),
                At::Data { left: 0, pad } => {
                    // What fills the last block is missing at the end of some.
                    if there < *pad && !self.ended {
                        return Ok(Next::More);
                    }
                    self.from += there.min(*pad);
                    self.at = At::Head;
                    return Ok(Next::End);
                }
                At::Data { left, .. } => {
                    if there == 0 {
                        return if self.ended { Err(Fault::Short) } else { Ok(Next::More) };
                    }
                    let n = (there as u64).min(*left);
                    *left -= n;
                    self.from += n as usize;
                    return Ok(Next::Data(&self.data[self.from - n as usize..self.from]));
                }
                At::Head => {
                    if let Some(next) = self.head(there)? {
                        return Ok(next);
                    }
                }
            }
        }
    }

    fn head(&mut self, there: usize) -> Result<Option<Next<'static>>, Fault> {
        let missing = |ended, any| match (ended, any) {
            (false, _) => Ok(Some(Next::More)),
            (_, true) => Err(Fault::Short),
            _ => Err(Fault::NotATar),
        };
        let Some(head) = self.data.get(self.from..self.from + BLOCK) else {
            // Some end without empty blocks.
            if self.ended && there == 0 && self.any && self.remarks == 0 {
                self.at = At::Over;
                return Ok(Some(Next::Over));
            }
            return missing(self.ended, self.any);
        };
        if head.iter().all(|b| *b == 0) {
            self.at = At::Over;
            return Ok(Some(Next::Over));
        }
        let wrong = if self.any { Fault::Damaged } else { Fault::NotATar };
        if !is_head(head) {
            return Err(wrong);
        }
        let kind = head[156];
        let size = number(&head[124..136]).filter(|n| *n <= LARGEST).ok_or(wrong)?;
        // These say something about the next one: a long name, or what POSIX calls an extended head.
        if matches!(kind, b'L' | b'K' | b'x' | b'X' | b'g') {
            self.remarks += 1;
            if size > LONGEST || self.remarks > REMARKS {
                return Err(Fault::Damaged);
            }
            let (from, len) = (self.from + BLOCK, size as usize);
            let Some(data) = self.data.get(from..from + len.next_multiple_of(BLOCK)) else { return missing(self.ended, true) };
            let data = &data[..len];
            match kind {
                b'L' => self.name = Some(any_name(until_zero(data))),
                b'x' | b'X' => {
                    for (key, value) in Records(data) {
                        match key {
                            b"path" => self.name = Some(any_name(value)),
                            b"size" => self.size = Some(decimal(value).filter(|n| *n <= LARGEST).ok_or(Fault::Damaged)?),
                            _ if key.starts_with(b"GNU.sparse.") => return Err(Fault::Sparse),
                            _ => (),
                        }
                    }
                }
                _ => (),
            }
            self.any = true;
            self.from = from + len.next_multiple_of(BLOCK);
            return Ok(None);
        }
        let mut name = any_name(until_zero(&head[..100]));
        // GNU has other things there.
        if &head[257..263] == b"ustar\0" && head[345] != 0 {
            name = any_name(until_zero(&head[345..500])) + "/" + &name;
        }
        let name = self.name.take().unwrap_or(name);
        let mut size = self.size.take().unwrap_or(size);
        let kind = match kind {
            b'0' | 0 | b'7' if name.ends_with('/') => Kind::Folder,
            b'0' | 0 | b'7' => Kind::File,
            b'5' | b'D' => Kind::Folder,
            b'1' | b'2' => Kind::Link,
            b'3' | b'4' | b'6' => Kind::Other,
            b'S' => return Err(Fault::Sparse),
            // Nobody knows what that is, but its bytes can be left out.
            _ => Kind::Other,
        };
        if matches!(kind, Kind::Link) || matches!(head[156], b'3'..=b'6') {
            size = 0;
        }
        let time = number(&head[136..148]).unwrap_or(0);
        self.from += BLOCK;
        (self.any, self.remarks) = (true, 0);
        self.at = At::Data { left: size, pad: size.wrapping_neg() as usize % BLOCK };
        Ok(Some(Next::Member(Member { name, kind, size, time })))
    }
}

/// Whether the first block of a file is that of a .tar.
pub fn is_head(head: &[u8]) -> bool {
    let Some(head) = head.get(..BLOCK) else { return false };
    let Some(said) = number(&head[148..156]) else { return false };
    let bytes = || head.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { b' ' } else { *b });
    // Some systems took them for signed.
    said == bytes().map(u64::from).sum::<u64>() || said as i64 == bytes().map(|b| b as i8 as i64).sum::<i64>()
}

fn until_zero(data: &[u8]) -> &[u8] {
    data.split(|b| *b == 0).next().unwrap_or_default()
}

/// In octal, or GNU's way for large ones: all bits behind a first one.
fn number(field: &[u8]) -> Option<u64> {
    if field[0] & 0x80 != 0 {
        let first = (field[0] & 0x7F) as u64;
        return field[1..].iter().try_fold(first, |n, b| n.checked_mul(256)?.checked_add(*b as u64));
    }
    let text = core::str::from_utf8(until_zero(field)).ok()?.trim();
    if text.is_empty() { Some(0) } else { u64::from_str_radix(text, 8).ok() }
}

fn decimal(text: &[u8]) -> Option<u64> {
    core::str::from_utf8(text).ok()?.parse().ok()
}

/// `25 path=name of the file\n`
struct Records<'a>(&'a [u8]);

impl<'a> Iterator for Records<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let space = self.0.iter().position(|b| *b == b' ')?;
        let len = usize::try_from(decimal(&self.0[..space])?).ok()?;
        let (record, rest) = self.0.split_at_checked(len)?;
        let (key, value) = record.get(space + 1..len.checked_sub(1)?).and_then(|r| r.split_at_checked(r.iter().position(|b| *b == b'=')?))?;
        self.0 = rest;
        Some((key, &value[1..]))
    }
}

/// What stands in front of a file. Its bytes follow, and then as many zeros as `pad` says.
pub fn head(name: &str, is_folder: bool, size: u64, time: u64) -> Vec<u8> {
    let name = if is_folder { name.to_string() + "/" } else { name.into() };
    let mut out = Vec::new();
    if name.len() > 100 {
        out = block("././@LongLink", b'L', name.len() as u64 + 1, 0);
        out.extend(name.as_bytes());
        out.resize(out.len() + 1 + pad(name.len() as u64 + 1), 0);
    }
    out.extend(block(&name, if is_folder { b'5' } else { b'0' }, size, time));
    out
}

pub fn pad(size: u64) -> usize {
    size.wrapping_neg() as usize % BLOCK
}

fn block(name: &str, kind: u8, size: u64, time: u64) -> Vec<u8> {
    let mut b = vec![0; BLOCK];
    let mut put = |at: usize, text: &[u8]| b[at..at + text.len()].copy_from_slice(text);
    put(0, &name.as_bytes()[..name.len().min(100)]);
    put(100, if kind == b'5' { b"0000755" } else { b"0000644" });
    put(108, b"0000000");
    put(116, b"0000000");
    if size >> 33 == 0 {
        put(124, alloc::format!("{size:011o}").as_bytes());
    } else {
        put(124, &[0x80, 0, 0, 0]);
        put(128, &size.to_be_bytes());
    }
    put(136, alloc::format!("{:011o}", time.min((1 << 33) - 1)).as_bytes());
    put(148, b"        ");
    put(156, &[kind]);
    put(257, b"ustar  \0");
    let sum: u32 = b.iter().map(|b| *b as u32).sum();
    b[148..155].copy_from_slice(alloc::format!("{sum:06o}\0").as_bytes());
    b
}
