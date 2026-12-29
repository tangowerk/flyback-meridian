//! The first picture of a GIF.

use alloc::{vec, vec::Vec};

use crate::sink::Sink;
use crate::{DAMAGED, Fault, le16};

/// Pixels of a step.
const STEP: usize = 100_000;
const GROUND: [u8; 3] = [0x50; 3];

#[derive(Clone)]
pub struct Gif {
    pub size: (usize, usize),
    palette: Vec<[u8; 3]>,
    clear: Option<u8>,
    /// Lines come in four passes.
    passes: bool,
    /// Bits of a colour.
    least: u32,
    /// In the packed data, and how much is left of this piece.
    at: usize,
    piece: usize,
    held: u32,
    count: u32,
    /// Codes stand for others with one more colour behind.
    before: Vec<u16>,
    last: Vec<u8>,
    next: usize,
    bits: u32,
    old: Option<usize>,
    /// Colours of the last code, the last one first.
    stack: Vec<u8>,
    x: usize,
    /// Counts the lines as they come.
    row: usize,
    line: Vec<[u8; 3]>,
}

impl Gif {
    pub fn open(data: &[u8]) -> Result<Self, Fault> {
        let colours = |at: usize, flags: u8| {
            let count = if flags & 0x80 != 0 { 2 << (flags & 7) } else { 0 };
            data.get(at..at + count * 3).map(|c| c.as_chunks::<3>().0.to_vec()).ok_or(DAMAGED)
        };
        let byte = |at: usize| data.get(at).copied().ok_or(DAMAGED);
        let mut palette = colours(13, byte(10)?)?;
        let mut at = 13 + palette.len() * 3;
        let mut clear = None;
        loop {
            match byte(at)? {
                0x21 => {
                    if byte(at + 1)? == 0xF9 && byte(at + 3)? & 1 != 0 {
                        clear = Some(byte(at + 6)?);
                    }
                    at += 2;
                    while byte(at)? != 0 {
                        at += byte(at)? as usize + 1;
                    }
                    at += 1;
                }
                0x2C => break,
                _ => return Err(DAMAGED),
            }
        }
        let (size, flags) = ((le16(data, at + 5), le16(data, at + 7)), byte(at + 9)?);
        let own = colours(at + 10, flags)?;
        at += 10 + own.len() * 3;
        if !own.is_empty() {
            palette = own;
        }
        let least = byte(at)? as u32;
        if !(1..=8).contains(&least) || palette.is_empty() {
            return Err(DAMAGED);
        }
        let line = vec![[0; 3]; size.0];
        Ok(Self {
            size, palette, clear, passes: flags & 0x40 != 0, least, at: at + 1, piece: 0, held: 0, count: 0, before: vec![0; 4096], last: (0..4096).map(|i| i as u8).collect(),
            next: (1 << least) + 2, bits: least + 1, old: None, stack: Vec::new(), x: 0, row: 0, line,
        })
    }

    fn code(&mut self, data: &[u8]) -> Option<usize> {
        while self.count < self.bits {
            if self.piece == 0 {
                self.piece = *data.get(self.at)? as usize;
                self.at += 1;
                if self.piece == 0 {
                    return None;
                }
            }
            self.held |= (*data.get(self.at)? as u32) << self.count;
            (self.at, self.piece, self.count) = (self.at + 1, self.piece - 1, self.count + 8);
        }
        let code = self.held as usize & ((1 << self.bits) - 1);
        self.held >>= self.bits;
        self.count -= self.bits;
        Some(code)
    }

    /// Where the line belongs that comes as this one.
    fn place(&self, row: usize) -> usize {
        let h = self.size.1;
        let mut row = row;
        for (first, step) in [(0, 8), (4, 8), (2, 4)] {
            let count = h.saturating_sub(first).div_ceil(step);
            if row < count {
                return first + row * step;
            }
            row -= count;
        }
        1 + row * 2
    }

    pub fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        let mut work = 0;
        let start = 1 << self.least;
        while work < STEP {
            let Some(code) = self.code(data) else { return Err(DAMAGED) };
            if code == start {
                (self.next, self.bits, self.old) = (start + 2, self.least + 1, None);
                work += 1;
                continue;
            }
            if code == start + 1 {
                return Err(DAMAGED);
            }
            let mut c = code;
            let known = code < self.next;
            if !known {
                // The one that is just being made: the one before, and its first colour once more.
                c = self.old.filter(|_| code == self.next).ok_or(DAMAGED)?;
                self.stack.push(0);
            }
            while c >= start {
                self.stack.push(self.last[c]);
                c = self.before[c] as usize;
            }
            self.stack.push(c as u8);
            if !known {
                self.stack[0] = c as u8;
            }
            if let Some(old) = self.old && self.next < 4096 {
                (self.before[self.next], self.last[self.next]) = (old as u16, c as u8);
                self.next += 1;
                if self.next == 1 << self.bits && self.bits < 12 {
                    self.bits += 1;
                }
            }
            self.old = Some(code);
            work += self.stack.len() + 4;
            while let Some(c) = self.stack.pop() {
                self.line[self.x] = if Some(c) == self.clear { GROUND } else { self.palette.get(c as usize).copied().unwrap_or_default() };
                self.x += 1;
                if self.x == self.size.0 {
                    if self.passes { sink.pick(self.place(self.row), 0, 1, &self.line) } else { sink.row(self.row, &self.line) }
                    (self.x, self.row) = (0, self.row + 1);
                    if self.row == self.size.1 {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}
