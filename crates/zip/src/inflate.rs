//! What PNG and .zip are packed with (RFC 1950, 1951), so that it can stop after any number of bytes.

use crate::deflate::ORDER;
use alloc::{vec, vec::Vec};

/// It makes no sense, or ends too early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged;

const DAMAGED: Damaged = Damaged;

fn be32(data: &[u8], at: usize) -> usize {
    data.get(at..).and_then(|d| d.first_chunk()).map_or(0, |b| u32::from_be_bytes(*b) as usize)
}

const FAST: u32 = 10;
/// How far back it may copy from.
const BACK: usize = 1 << 15;
const LONG: usize = 15;

struct Codes {
    /// By the next bits: symbol and length; 0: a longer one, or none.
    fast: Vec<u16>,
    counts: [u16; LONG + 1],
    symbols: Vec<u16>,
}

impl Codes {
    fn new() -> Self {
        Self { fast: vec![0; 1 << FAST], counts: [0; LONG + 1], symbols: Vec::new() }
    }

    fn set(&mut self, lengths: &[u8]) -> Result<(), Damaged> {
        self.counts = [0; LONG + 1];
        lengths.iter().for_each(|l| self.counts[*l as usize & LONG] += 1);
        self.counts[0] = 0;
        let (mut code, mut place, mut next, mut places) = (0u32, 0, [0u32; LONG + 2], [0usize; LONG + 2]);
        for len in 1..=LONG {
            code <<= 1;
            (next[len], places[len]) = (code, place);
            code += self.counts[len] as u32;
            place += self.counts[len] as usize;
            if code > 1 << len {
                return Err(DAMAGED);
            }
        }
        self.fast.fill(0);
        self.symbols.clear();
        self.symbols.resize(place, 0);
        for (symbol, &len) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
            let len = len as usize & LONG;
            self.symbols[places[len]] = symbol as u16;
            places[len] += 1;
            let code = next[len];
            next[len] += 1;
            if len as u32 <= FAST {
                let from = code.reverse_bits() >> (32 - len);
                (from as usize..1 << FAST).step_by(1 << len).for_each(|i| self.fast[i] = (symbol << 4 | len) as u16);
            }
        }
        Ok(())
    }
}

/// The packed data, which a PNG has in pieces between other things. Whoever has it in one piece ends `data` there.
pub struct Source<'a> {
    pub data: &'a [u8],
    pub at: usize,
    /// Of this piece.
    pub end: usize,
}

impl Source<'_> {
    /// `None`: more than this piece has.
    #[inline]
    fn word(&mut self) -> Option<u32> {
        let word = self.data.get(self.at..self.end)?.first_chunk()?;
        self.at += 4;
        Some(u32::from_le_bytes(*word))
    }

    fn byte(&mut self) -> Option<u8> {
        while self.at >= self.end {
            // Behind a sum of the last piece.
            let head = self.end.checked_add(4)?;
            if self.data.get(head + 4..head + 8)? != b"IDAT" {
                return None;
            }
            (self.at, self.end) = (head + 8, head + 8 + be32(self.data, head));
        }
        self.at += 1;
        self.data.get(self.at - 1).copied()
    }
}

/// Bits, the lowest first.
#[derive(Default)]
struct Bits {
    held: u64,
    count: u32,
    /// Zeros that aren't in the file.
    made_up: u32,
}

impl Bits {
    /// At least 48 bits.
    #[inline]
    fn fill(&mut self, next: &mut Source) {
        if self.count >= 48 {
            return;
        }
        if self.count <= 32 && let Some(word) = next.word() {
            self.held |= (word as u64) << self.count;
            self.count += 32;
        }
        while self.count < 48 {
            let byte = next.byte().unwrap_or_else(|| {
                self.made_up += 8;
                0
            });
            self.held |= (byte as u64) << self.count;
            self.count += 8;
        }
    }

    fn take(&mut self, n: u32) -> usize {
        let bits = self.held & ((1 << n) - 1);
        self.held >>= n;
        self.count -= n;
        bits as usize
    }

    /// 15 bits must be there.
    fn symbol(&mut self, codes: &Codes) -> Result<usize, Damaged> {
        let fast = codes.fast[self.held as usize & ((1 << FAST) - 1)];
        if fast != 0 {
            self.take(fast as u32 & 15);
            return Ok(fast as usize >> 4);
        }
        let (mut code, mut first, mut place) = (0usize, 0usize, 0usize);
        for len in 1..=LONG {
            code = code << 1 | (self.held >> (len - 1)) as usize & 1;
            let count = codes.counts[len] as usize;
            if code < first + count {
                self.take(len as u32);
                return codes.symbols.get(place + code - first).map(|s| *s as usize).ok_or(DAMAGED);
            }
            place += count;
            first = (first + count) << 1;
        }
        Err(DAMAGED)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    Start,
    Block,
    Stored(usize),
    Codes,
    End,
}

pub struct Inflate {
    bits: Bits,
    at: At,
    last: bool,
    literals: Codes,
    distances: Codes,
    /// What may still be copied from, and what nobody has fetched yet, from `taken` on.
    out: Vec<u8>,
    taken: usize,
    /// Where the last piece begins.
    fresh: usize,
}

pub(crate) const LENGTHS: [(u16, u8); 29] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2), (31, 2), (35, 3), (43, 3), (51, 3), (59, 3),
    (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
];

impl Default for Inflate {
    fn default() -> Self {
        Self::new()
    }
}

impl Inflate {
    /// With the head that it has in a PNG.
    pub fn new() -> Self {
        Self::from(At::Start)
    }

    /// Without one, as in a .zip.
    pub fn raw() -> Self {
        Self::from(At::Block)
    }

    fn from(at: At) -> Self {
        Self { bits: Bits::default(), at, last: false, literals: Codes::new(), distances: Codes::new(), out: Vec::new(), taken: 0, fresh: 0 }
    }

    /// The next `n` bytes, or an error if there aren't so many.
    pub fn take(&mut self, n: usize, next: &mut Source) -> Result<&[u8], Damaged> {
        // Blocks may be empty, but nobody writes millions of them for one line.
        let mut parts = 200 + n / 8;
        while self.out.len() - self.taken < n {
            parts -= 1;
            if self.at == At::End || parts == 0 {
                return Err(DAMAGED);
            }
            self.run(n, next)?;
        }
        self.taken += n;
        Ok(&self.out[self.taken - n..self.taken])
    }

    /// What comes next: about `n` bytes, less at the end of a block, nothing where one begins. `None`: that was all.
    pub fn more(&mut self, n: usize, next: &mut Source) -> Result<Option<&[u8]>, Damaged> {
        if self.at == At::End {
            return Ok(None);
        }
        self.run(n, next)?;
        self.fresh = core::mem::replace(&mut self.taken, self.out.len());
        Ok(Some(self.last()))
    }

    /// What `more` gave.
    pub(crate) fn last(&self) -> &[u8] {
        self.out.get(self.fresh..).unwrap_or_default()
    }

    /// Once all is there: whole bytes behind it that were read before it was clear that it ends.
    pub fn too_much(&self) -> usize {
        self.bits.count.saturating_sub(self.bits.made_up) as usize / 8
    }

    /// One block, or as much of it as is needed for `n` bytes.
    fn run(&mut self, n: usize, next: &mut Source) -> Result<(), Damaged> {
        if self.taken > 4 * BACK {
            self.out.drain(..self.taken - BACK);
            self.taken = BACK;
        }
        self.bits.fill(next);
        if self.bits.made_up > self.bits.count {
            return Err(DAMAGED);
        }
        match self.at {
            At::Start => {
                let (method, flags) = (self.bits.take(8), self.bits.take(8));
                if method & 15 != 8 || !(method << 8 | flags).is_multiple_of(31) || flags & 32 != 0 {
                    return Err(DAMAGED);
                }
                self.at = At::Block;
            }
            At::Block if self.last => self.at = At::End,
            At::Block => {
                self.last = self.bits.take(1) == 1;
                match self.bits.take(2) {
                    0 => {
                        self.bits.take(self.bits.count % 8);
                        self.bits.fill(next);
                        let (len, not) = (self.bits.take(16), self.bits.take(16));
                        if len != !not & 0xFFFF {
                            return Err(DAMAGED);
                        }
                        self.at = At::Stored(len);
                    }
                    1 => {
                        let lengths: [u8; 288] = core::array::from_fn(|i| match i {
                            0..144 => 8,
                            144..256 => 9,
                            256..280 => 7,
                            _ => 8,
                        });
                        self.literals.set(&lengths)?;
                        self.distances.set(&[5; 30])?;
                        self.at = At::Codes;
                    }
                    2 => {
                        self.tables(next)?;
                        self.at = At::Codes;
                    }
                    _ => return Err(DAMAGED),
                }
            }
            At::Stored(left) => {
                let some = left.min(1 << 14);
                for _ in 0..some {
                    self.bits.fill(next);
                    self.out.push(self.bits.take(8) as u8);
                }
                self.at = if some == left { At::Block } else { At::Stored(left - some) };
            }
            At::Codes => {
                while self.out.len() - self.taken < n {
                    // A length and a distance with all that belongs to them have 48 bits at most.
                    self.bits.fill(next);
                    if self.bits.made_up > self.bits.count {
                        return Err(DAMAGED);
                    }
                    let symbol = self.bits.symbol(&self.literals)?;
                    if symbol < 256 {
                        self.out.push(symbol as u8);
                        continue;
                    }
                    if symbol == 256 {
                        self.at = At::Block;
                        break;
                    }
                    let (len, more) = LENGTHS.get(symbol - 257).ok_or(DAMAGED)?;
                    let len = *len as usize + self.bits.take(*more as u32);
                    let distance = match self.bits.symbol(&self.distances)? {
                        d @ 0..4 => d + 1,
                        d @ 4..30 => {
                            let more = d as u32 / 2 - 1;
                            ((2 + (d & 1)) << more) + 1 + self.bits.take(more)
                        }
                        _ => return Err(DAMAGED),
                    };
                    let from = self.out.len().checked_sub(distance).ok_or(DAMAGED)?;
                    if distance >= len {
                        self.out.extend_from_within(from..from + len);
                    } else {
                        (from..from + len).for_each(|i| self.out.push(self.out[i]));
                    }
                }
            }
            At::End => {}
        }
        Ok(())
    }

    fn tables(&mut self, next: &mut Source) -> Result<(), Damaged> {
        let (literals, distances, count) = (self.bits.take(5) + 257, self.bits.take(5) + 1, self.bits.take(4) + 4);
        let mut lengths = [0u8; 320 + 138];
        for i in ORDER.into_iter().take(count) {
            self.bits.fill(next);
            lengths[i] = self.bits.take(3) as u8;
        }
        self.literals.set(&lengths[..19])?;
        lengths.fill(0);
        let all = literals + distances;
        let mut at = 0;
        while at < all {
            self.bits.fill(next);
            let (value, times) = match self.bits.symbol(&self.literals)? {
                16 => (*lengths.get(at.wrapping_sub(1)).ok_or(DAMAGED)?, 3 + self.bits.take(2)),
                17 => (0, 3 + self.bits.take(3)),
                18 => (0, 11 + self.bits.take(7)),
                n => (n as u8, 1),
            };
            lengths[at..at + times].fill(value);
            at += times;
        }
        self.literals.set(&lengths[..literals])?;
        self.distances.set(&lengths[literals..all])
    }
}
