//! States of a story, in the format Quetzal 1.4: other interpreters can go on from them, and we from theirs.
//!
//! The one that Flyback keeps by itself has more in it (`Flyback`): what was on the screen. It begins while somebody types, which Quetzal doesn't know, so its
//! first chunk has a name of its own and nobody else takes it for a usual one.

use crate::{machine::{Frame, Then}, memory::Memory};
use alloc::vec::Vec;

/// Limits for what a file says.
const MOST_WORDS: usize = 60_000;
const MOST_FRAMES: usize = 8_000;

/// A story at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The part of the memory that can be changed.
    pub memory: Vec<u8>,
    pub stack: Vec<u16>,
    pub frames: Vec<Frame>,
    pub program: u32,
}

/// A file with a state.
pub struct State {
    pub snapshot: Snapshot,
    /// What was on the screen: only Flyback's own ones have it. Those begin with asking for a line, the others with the answer to `save`.
    pub screen: Option<Vec<u8>>,
}

fn put(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend(name);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

impl Snapshot {
    /// About how many bytes it takes.
    pub fn len(&self) -> usize {
        self.memory.len() + self.stack.len() * 2 + self.frames.len() * size_of::<Frame>()
    }

    pub fn is_empty(&self) -> bool {
        self.memory.is_empty()
    }

    /// Whether everything in it leads to something that is there.
    pub fn is_whole(&self, memory: &Memory) -> bool {
        let mut end = 0;
        let mut frames = self.frames.iter().enumerate();
        let fits = frames.all(|(i, f)| {
            let begins = f.base as usize;
            let after = begins + f.locals as usize;
            let is_next = begins >= end && after <= self.stack.len() && f.locals <= 15 && (i > 0 || f.locals == 0 && begins == 0);
            end = after;
            is_next && (f.back as usize) < memory.size()
        });
        fits && !self.frames.is_empty() && self.frames.len() <= MOST_FRAMES && self.stack.len() <= MOST_WORDS && (self.program as usize) < memory.size()
    }

    /// As a file. `screen`: empty for one that others can read.
    pub fn pack(&self, story: &Memory, screen: &[u8]) -> Vec<u8> {
        let mut out = b"FORM\0\0\0\0IFZS".to_vec();
        let mut head = story.identity().to_vec();
        head.extend(&self.program.to_be_bytes()[1..]);
        put(&mut out, if screen.is_empty() { b"IFhd" } else { b"Beam" }, &head);
        // Only what isn't as in the story: a 0 and how many more bytes are the same.
        let mut packed = Vec::new();
        let mut same = 0usize;
        for (now, first) in self.memory.iter().zip(story.changed().1) {
            if now == first {
                same += 1;
                continue;
            }
            while same > 0 {
                let some = same.min(256);
                packed.extend([0, (some - 1) as u8]);
                same -= some;
            }
            packed.push(now ^ first);
        }
        put(&mut out, b"CMem", &packed);
        let mut stacks = Vec::new();
        for (i, f) in self.frames.iter().enumerate() {
            let end = self.frames.get(i + 1).map_or(self.stack.len(), |next| next.base as usize);
            let values = self.stack.get(f.base as usize..end).unwrap_or(&[]);
            let (flags, to) = match f.then {
                Then::Store(to) => (0, to),
                _ => (0x10, 0),
            };
            stacks.extend(&f.back.to_be_bytes()[1..]);
            let given = ((1u16 << f.given.min(7)) - 1) as u8;
            stacks.extend([flags | f.locals, to, given]);
            stacks.extend((values.len().saturating_sub(f.locals as usize) as u16).to_be_bytes());
            values.iter().for_each(|v| stacks.extend(v.to_be_bytes()));
        }
        put(&mut out, b"Stks", &stacks);
        if !screen.is_empty() {
            put(&mut out, b"Scrn", screen);
        }
        let length = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&length.to_be_bytes());
        out
    }
}

/// Bytes from a file.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (some, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(some)
    }

    fn number(&mut self, bytes: usize) -> Option<u32> {
        Some(self.take(bytes)?.iter().fold(0, |n, b| n << 8 | *b as u32))
    }
}

impl State {
    /// `None`: it is damaged, or of another story.
    pub fn read(file: &[u8], story: &Memory) -> Option<Self> {
        let mut file = Bytes(file);
        if file.take(4)? != b"FORM" {
            return None;
        }
        file.number(4)?;
        if file.take(4)? != b"IFZS" {
            return None;
        }
        let (mut program, mut memory, mut stacks, mut screen, mut is_ours) = (None, None, None, None, false);
        while let Some(name) = file.take(4) {
            let length = file.number(4)? as usize;
            let data = file.take(length)?;
            if length % 2 == 1 {
                file.take(1);
            }
            match name {
                b"IFhd" | b"Beam" => {
                    let mut data = Bytes(data);
                    if data.take(10)? != story.identity() {
                        return None;
                    }
                    (program, is_ours) = (Some(data.number(3)?), name == b"Beam");
                }
                b"CMem" if memory.is_none() => memory = Some(unpack(data, story.changed().1)?),
                b"UMem" if memory.is_none() => memory = Some(data.to_vec()),
                b"Stks" => stacks = Some(frames(data)?),
                b"Scrn" => screen = Some(data.to_vec()),
                _ => (),
            }
        }
        let (stack, frames) = stacks?;
        let snapshot = Snapshot { memory: memory?, stack, frames, program: program? };
        let is_whole = snapshot.memory.len() == story.changed().1.len() && snapshot.is_whole(story);
        (is_whole && is_ours == screen.is_some()).then_some(Self { snapshot, screen })
    }
}

fn unpack(data: &[u8], first: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(first.len());
    let mut data = data.iter();
    while let Some(&b) = data.next() {
        if b == 0 {
            let more = *data.next()? as usize + 1;
            out.resize(out.len() + more, 0);
        } else {
            out.push(b);
        }
        if out.len() > first.len() {
            return None;
        }
    }
    // What is missing at the end is as it was.
    out.resize(first.len(), 0);
    out.iter_mut().zip(first).for_each(|(b, first)| *b ^= first);
    Some(out)
}

fn frames(data: &[u8]) -> Option<(Vec<u16>, Vec<Frame>)> {
    let (mut data, mut stack, mut frames) = (Bytes(data), Vec::new(), Vec::new());
    while !data.0.is_empty() {
        let back = data.number(3)?;
        let [flags, to, given] = data.take(3)?.try_into().ok()?;
        let count = data.number(2)? as usize;
        let locals = flags & 0xF;
        let then = if flags & 0x10 != 0 { Then::Nothing } else { Then::Store(to) };
        frames.push(Frame { back, base: stack.len() as u32, locals, given: given.count_ones() as u8, then });
        for _ in 0..count + locals as usize {
            stack.push(data.number(2)? as u16);
        }
        if stack.len() > MOST_WORDS || frames.len() > MOST_FRAMES {
            return None;
        }
    }
    Some((stack, frames))
}
