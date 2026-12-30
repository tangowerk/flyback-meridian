//! The asking side of SFTP, version 3 of the protocol, as OpenSSH speaks it (draft-ietf-secsh-filexfer-02). Only bytes in and out: who carries them is
//! `scp` in crates/shell. What the other side says isn't believed: everything has a limit, and an answer to nothing is an error.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::{collections::BTreeSet, string::String, vec::Vec};

/// Bytes of a file in one question: every server takes as many.
pub const PIECE: usize = 32 << 10;
/// OpenSSH sends no longer packet either.
const LONGEST: usize = 256 << 10;
/// Questions that wait for their answers.
pub const MOST_ASKED: usize = 64;

pub const END: u32 = 1;
pub const NOT_FOUND: u32 = 2;

const VERSION: u32 = 3;
const FOLDER: u32 = 0o040_000;
const FILE: u32 = 0o100_000;
const KIND: u32 = 0o170_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask<'a> {
    /// To read.
    Open(&'a str),
    /// To write; what was in it goes.
    Create(&'a str),
    Close(&'a [u8]),
    Read(&'a [u8], u64, u32),
    Write(&'a [u8], u64, &'a [u8]),
    /// What a name stands for, through links.
    Look(&'a str),
    OpenFolder(&'a str),
    /// Some of its names, until `END`.
    List(&'a [u8]),
    MakeFolder(&'a str),
    Remove(&'a str),
    Rename(&'a str, &'a str),
    /// The whole path of one.
    Whole(&'a str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub size: Option<u64>,
    mode: Option<u32>,
    /// Seconds since 1970.
    pub time: Option<u32>,
}

impl About {
    pub fn is_folder(&self) -> bool {
        self.mode.is_some_and(|m| m & KIND == FOLDER)
    }

    /// Not a link, a device or a pipe. Some servers don't say what it is.
    pub fn is_file(&self) -> bool {
        self.mode.is_none_or(|m| matches!(m & KIND, 0 | FILE))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 0: it went well.
    Status(u32, String),
    Handle(Vec<u8>),
    Data(Vec<u8>),
    /// Names as bytes: they needn't be UTF-8.
    Names(Vec<(Vec<u8>, About)>),
    About(About),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong(pub &'static str);

const RUBBISH: Wrong = Wrong("the other side doesn't speak SFTP");

pub struct Client {
    input: Vec<u8>,
    used: usize,
    out: Vec<u8>,
    last: u32,
    asked: BTreeSet<u32>,
    greeted: bool,
}

impl Default for Client {
    fn default() -> Self {
        let mut hello = Packet::new(1);
        hello.number(VERSION);
        Self { input: Vec::new(), used: 0, out: hello.done(), last: 0, asked: BTreeSet::new(), greeted: false }
    }
}

impl Client {
    /// The other side has said that it is there. What is asked before waits at its door.
    pub fn is_ready(&self) -> bool {
        self.greeted
    }

    /// Questions without an answer.
    pub fn open(&self) -> usize {
        self.asked.len()
    }

    /// The number that its answer will have. `None`: too many wait already.
    pub fn ask(&mut self, ask: Ask) -> Option<u32> {
        if self.asked.len() >= MOST_ASKED {
            return None;
        }
        loop {
            self.last = self.last.wrapping_add(1);
            if self.asked.insert(self.last) {
                break;
            }
        }
        let kind = match ask {
            Ask::Open(_) | Ask::Create(_) => 3,
            Ask::Close(_) => 4,
            Ask::Read(..) => 5,
            Ask::Write(..) => 6,
            Ask::OpenFolder(_) => 11,
            Ask::List(_) => 12,
            Ask::Remove(_) => 13,
            Ask::MakeFolder(_) => 14,
            Ask::Whole(_) => 16,
            Ask::Look(_) => 17,
            Ask::Rename(..) => 18,
        };
        let mut p = Packet::new(kind);
        p.number(self.last);
        match ask {
            // Read; or write, create and empty it. No rights said: its own usual ones.
            Ask::Open(path) => p.string(path.as_bytes()).number(1).number(0),
            Ask::Create(path) => p.string(path.as_bytes()).number(2 | 8 | 16).number(0),
            Ask::MakeFolder(path) => p.string(path.as_bytes()).number(0),
            Ask::Close(handle) | Ask::List(handle) => p.string(handle),
            Ask::Read(handle, at, len) => p.string(handle).long(at).number(len),
            Ask::Write(handle, at, data) => p.string(handle).long(at).string(data),
            Ask::Rename(from, to) => p.string(from.as_bytes()).string(to.as_bytes()),
            Ask::OpenFolder(path) | Ask::Remove(path) | Ask::Whole(path) | Ask::Look(path) => p.string(path.as_bytes()),
        };
        self.out.extend(p.done());
        Some(self.last)
    }

    /// For the other side; `sent` tells how much of it went.
    pub fn output(&self) -> &[u8] {
        &self.out
    }

    pub fn sent(&mut self, n: usize) {
        self.out.drain(..n.min(self.out.len()));
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.input.drain(..self.used);
        self.used = 0;
        self.input.extend(bytes);
    }

    /// The next answer that is whole, and the number of its question.
    pub fn answer(&mut self) -> Result<Option<(u32, Answer)>, Wrong> {
        loop {
            let rest = &self.input[self.used..];
            let Some((head, rest)) = rest.split_first_chunk::<4>() else { return Ok(None) };
            let len = u32::from_be_bytes(*head) as usize;
            if len == 0 || len > LONGEST {
                return Err(RUBBISH);
            }
            let Some(packet) = rest.get(..len) else { return Ok(None) };
            self.used += 4 + len;
            let mut f = Fields(&packet[1..]);
            if !self.greeted {
                // Newer ones speak ours, too: we have said which.
                if packet[0] != 2 || f.number().ok_or(RUBBISH)? < VERSION {
                    return Err(RUBBISH);
                }
                self.greeted = true;
                continue;
            }
            let id = f.number().filter(|id| self.asked.remove(id)).ok_or(RUBBISH)?;
            return Ok(Some((id, f.answer(packet[0]).ok_or(RUBBISH)?)));
        }
    }
}

struct Packet(Vec<u8>);

impl Packet {
    fn new(kind: u8) -> Self {
        Self([0, 0, 0, 0, kind].into())
    }

    fn number(&mut self, n: u32) -> &mut Self {
        self.0.extend(n.to_be_bytes());
        self
    }

    fn long(&mut self, n: u64) -> &mut Self {
        self.0.extend(n.to_be_bytes());
        self
    }

    fn string(&mut self, bytes: &[u8]) -> &mut Self {
        self.number(bytes.len() as u32).0.extend(bytes);
        self
    }

    fn done(mut self) -> Vec<u8> {
        let n = self.0.len() as u32 - 4;
        self.0[..4].copy_from_slice(&n.to_be_bytes());
        self.0
    }
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn number(&mut self) -> Option<u32> {
        let (n, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_be_bytes(*n))
    }

    fn long(&mut self) -> Option<u64> {
        Some(u64::from(self.number()?) << 32 | u64::from(self.number()?))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let n = self.number()? as usize;
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    fn about(&mut self) -> Option<About> {
        let flags = self.number()?;
        let mut about = About::default();
        if flags & 1 != 0 {
            about.size = Some(self.long()?);
        }
        if flags & 2 != 0 {
            self.long()?;
        }
        if flags & 4 != 0 {
            about.mode = Some(self.number()?);
        }
        if flags & 8 != 0 {
            self.number()?;
            about.time = Some(self.number()?);
        }
        if flags & 1 << 31 != 0 {
            for _ in 0..self.number()? {
                self.string()?;
                self.string()?;
            }
        }
        Some(about)
    }

    fn answer(&mut self, kind: u8) -> Option<Answer> {
        Some(match kind {
            101 => {
                let code = self.number()?;
                // The words may be missing in old ones.
                let words = String::from_utf8_lossy(self.string().unwrap_or_default());
                Answer::Status(code, words.chars().filter(|c| !c.is_control()).take(200).collect())
            }
            102 => Answer::Handle(self.string().filter(|h| h.len() <= 256)?.into()),
            103 => Answer::Data(self.string()?.into()),
            104 => {
                let n = self.number()?;
                let mut names = Vec::new();
                // Each is there in the packet, or it ends here: the number alone makes no room.
                for _ in 0..n {
                    let name = self.string()?.into();
                    self.string()?;
                    names.push((name, self.about()?));
                }
                Answer::Names(names)
            }
            105 => Answer::About(self.about()?),
            _ => return None,
        })
    }
}
