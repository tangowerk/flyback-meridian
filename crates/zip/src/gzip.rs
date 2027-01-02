//! .gz (RFC 1952): one file, or several one behind the other that come out as one.

use crate::{AHEAD, STEP, crc, deflate::Deflate, inflate::{Damaged, Inflate, Source}, le16, le32};
use alloc::{boxed::Box, vec::Vec};
use core::fmt;

const HEAD: usize = 10;
const TAIL: usize = 8;
/// A name or a remark in the head may be so long.
const LONGEST: usize = 64 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    NotAGzip,
    Damaged,
    /// It ends in the middle.
    Short,
    /// It isn't what was packed.
    Sum,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Fault::NotAGzip => "it isn't packed with gzip",
            Fault::Damaged => "the packed file is damaged",
            Fault::Short => "the end of the packed file is missing",
            Fault::Sum => "the packed file is damaged: its sum is wrong",
        })
    }
}

/// Whether something that begins like this is packed with gzip.
pub fn is_gzip(data: &[u8]) -> bool {
    data.starts_with(&[0x1F, 0x8B])
}

/// Packs bytes as they come.
pub struct Gzip {
    deflate: Deflate,
    head: Vec<u8>,
    sum: u32,
    len: u32,
}

impl Gzip {
    /// `name`: of the file, for whoever unpacks it; empty if there is none. `time`: seconds since 1970, 0 if nobody knows.
    pub fn new(name: &str, time: u64) -> Self {
        let mut head = Vec::from([0x1F, 0x8B, 8, if name.is_empty() { 0 } else { 8 }]);
        head.extend(u32::try_from(time).unwrap_or(0).to_le_bytes());
        // Nothing special about the packing, and no system that is known.
        head.extend([0, 255]);
        if !name.is_empty() {
            // The letters are to be those of Latin-1.
            head.extend(name.chars().filter(|c| *c != '\0').map(|c| u8::try_from(c).unwrap_or(b'_')));
            head.push(0);
        }
        Self { deflate: Deflate::new(), head, sum: !0, len: 0 }
    }

    /// Without a name, and with a remark for whoever reads its head. Plain letters.
    pub fn with_remark(remark: &str) -> Self {
        let mut new = Self::new("", 0);
        new.head[3] = 16;
        new.head.extend(remark.bytes().filter(|b| matches!(b, b' '..=b'~')));
        new.head.push(0);
        new
    }

    /// Takes these, and gives what is packed by now: often nothing.
    pub fn add(&mut self, data: &[u8]) -> Vec<u8> {
        (self.sum, self.len) = (crc(self.sum, data), self.len.wrapping_add(data.len() as u32));
        let mut out = core::mem::take(&mut self.head);
        out.extend(self.deflate.add(data));
        out
    }

    /// The rest.
    pub fn finish(self) -> Vec<u8> {
        let mut out = self.head;
        out.extend(self.deflate.finish());
        out.extend((!self.sum).to_le_bytes());
        out.extend(self.len.to_le_bytes());
        out
    }
}

enum At {
    Head,
    Body(Box<Inflate>),
    Tail,
    Over,
}

/// What a step gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// It goes on with more of the packed file: `add`, or `end` if there is no more.
    More,
    /// So much came out, perhaps nothing.
    Some(&'a [u8]),
    Over,
}

/// Unpacks bytes as they come.
pub struct Gunzip {
    data: Vec<u8>,
    from: usize,
    at: At,
    ended: bool,
    /// Whole ones before this.
    parts: usize,
    sum: u32,
    len: u32,
    /// Steps without a byte: blocks may be empty, but nobody writes millions of them.
    idle: u32,
    /// What is behind it has to be right, too.
    strict: bool,
    /// That of the first one.
    remark: Vec<u8>,
}

impl Default for Gunzip {
    fn default() -> Self {
        Self::new()
    }
}

impl Gunzip {
    pub fn new() -> Self {
        Self { data: Vec::new(), from: 0, at: At::Head, ended: false, parts: 0, sum: !0, len: 0, idle: 0, strict: false, remark: Vec::new() }
    }

    /// For what has to be there to its last byte: what follows the first one and isn't packed is damage, where `gzip` only looks away.
    pub fn strict() -> Self {
        Self { strict: true, ..Self::new() }
    }

    /// As in `Gzip::with_remark`, known as soon as something came out.
    pub fn remark(&self) -> &[u8] {
        &self.remark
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

    /// The next few thousand bytes.
    pub fn step(&mut self) -> Result<Next<'_>, Fault> {
        let data = &self.data[self.from..];
        match &mut self.at {
            At::Over => return Ok(Next::Over),
            At::Head => {
                // Others fill up the rest of a tape with zeros, or leave something behind it: gzip takes no notice either.
                if self.parts > 0 && (self.ended && data.len() < 2 || data.len() >= 2 && !is_gzip(data)) {
                    if self.strict && !data.is_empty() {
                        return Err(if data.len() < 2 { Fault::Short } else { Fault::Damaged });
                    }
                    self.at = At::Over;
                    return Ok(Next::Over);
                }
                if data.len() >= 2 && !is_gzip(data) {
                    return Err(Fault::NotAGzip);
                }
                let Some(len) = head(data)? else {
                    return match () {
                        _ if data.len() > LONGEST => Err(Fault::Damaged),
                        _ if !self.ended => Ok(Next::More),
                        _ if data.len() < 2 => Err(Fault::NotAGzip),
                        _ => Err(Fault::Short),
                    };
                };
                if self.parts == 0 {
                    self.remark = remark(&data[..len]).to_vec();
                }
                self.from += len;
                (self.sum, self.len, self.at) = (!0, 0, At::Body(Box::new(Inflate::raw())));
            }
            At::Body(inflate) => {
                if data.len() < AHEAD as usize && !self.ended {
                    return Ok(Next::More);
                }
                let mut source = Source { data, at: 0, end: data.len() };
                let more = inflate.more(STEP, &mut source);
                let read = source.at;
                match more {
                    // What isn't there was read as zeros.
                    Err(Damaged) => return Err(if self.ended && read == data.len() { Fault::Short } else { Fault::Damaged }),
                    Ok(None) => {
                        self.from = self.from + read - inflate.too_much();
                        self.at = At::Tail;
                    }
                    Ok(Some(_)) => {
                        self.from += read;
                        let At::Body(inflate) = &self.at else { return Err(Fault::Damaged) };
                        let more = inflate.last();
                        self.idle = if more.is_empty() { self.idle + 1 } else { 0 };
                        if self.idle > 10_000 {
                            return Err(Fault::Damaged);
                        }
                        (self.sum, self.len) = (crc(self.sum, more), self.len.wrapping_add(more.len() as u32));
                        return Ok(Next::Some(more));
                    }
                }
            }
            At::Tail => {
                let (Some(sum), Some(len)) = (le32(data, 0), le32(data, 4)) else { return if self.ended { Err(Fault::Short) } else { Ok(Next::More) } };
                if (sum, len) != (!self.sum, self.len) {
                    return Err(Fault::Sum);
                }
                self.from += TAIL;
                (self.parts, self.at) = (self.parts + 1, At::Head);
            }
        }
        Ok(Next::Some(&[]))
    }
}

/// Of a whole head.
fn remark(head: &[u8]) -> &[u8] {
    // Behind it there are only two bytes of a sum, and before it a name, which ours doesn't have.
    if head[3] != 16 { &[] } else { &head[HEAD..head.len() - 1] }
}

/// How long it is, if all of it is there.
fn head(data: &[u8]) -> Result<Option<usize>, Fault> {
    let Some(first) = data.get(..HEAD) else { return Ok(None) };
    let flags = first[3];
    if first[2] != 8 || flags & 0xE0 != 0 {
        return Err(Fault::Damaged);
    }
    let mut at = HEAD;
    if flags & 4 != 0 {
        let Some(len) = le16(data, at) else { return Ok(None) };
        at += 2 + len as usize;
    }
    // A name, and a remark.
    for flag in [8, 16] {
        if flags & flag != 0 {
            let Some(len) = data.get(at..).and_then(|d| d.iter().position(|b| *b == 0)) else { return Ok(None) };
            at += len + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    Ok((at <= data.len()).then_some(at))
}
