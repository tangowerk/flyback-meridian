//! Originals as the Software Preservation Society keeps them (.ipf): of each track what was meant to be written on it, in blocks with gaps between
//! them, rather than what a drive has read. The tracks as strings of bits are made from that when the head gets there: the file is half as large.
//!
//! Nothing here comes from the library of the SPS, whose licence is another one. Used were:
//! - Jean Louis-Guérin, "IPF documentation" 1.5, 2016 (records, descriptors, streams, how gaps are filled);
//! - Keir Fraser's disk-utilities, in the public domain: container/ipf.c (which writes such files), and what format/amiga/copylock.c, speedlock.c and
//!   adam_brierley_protection.c say about how fast the bits of these protections are;
//! - what is in the files themselves.

use alloc::{sync::Arc, vec::Vec};

use crate::floppy::TRACKS;
use crate::medium::{BLOCK, LONGEST, Medium, Ring, TURN, no_pace};

/// Of the beginning of a record: its kind, its length, its sum.
const HEAD: usize = 12;
const INFO: usize = 84;
const IMAGE: usize = 68;
const DATA: usize = 16;
/// What describes a block.
const DESCRIPTOR: usize = 32;
/// The Copylock has 11, a Brierley 17. Every one takes some bits.
const MOST_BLOCKS: usize = 1000;
/// Elements of the filling of one gap.
const MOST_FILLINGS: usize = 64;

/// The one who made the file: descriptors differ.
const SPS: u32 = 2;
// Platforms
const AMIGA: u32 = 1;
const PC: u32 = 3;

// Kinds of density
const NOISE: u32 = 1;
const COPYLOCK: u32 = 3;
const NEW_COPYLOCK: u32 = 4;
const SPEEDLOCK: u32 = 6;
const BRIERLEY: u32 = 8;

// Flags of a block
const FORWARD: u32 = 1;
const BACKWARD: u32 = 2;
/// Sizes in its stream are bits, not bytes.
const IN_BITS: u32 = 4;

// Elements of a stream
// (2 are data, 3 is a gap, both in MFM.)
const SYNC: u8 = 1;
const RAW: u8 = 4;
const WEAK: u8 = 5;
// and of the filling of a gap
const HOW_MUCH: u8 = 1;
const SAMPLE: u8 = 2;

const CUT: &str = "the file is damaged or cut off";
const UNKNOWN: &str = "a kind of IPF file that isn't known";

#[derive(Clone, Debug)]
pub struct Image {
    file: Arc<[u8]>,
    tracks: Arc<[Option<Track>]>,
    /// See [`SPS`].
    encoder: u32,
}

/// Where a track is in the file.
#[derive(Clone, Copy, Debug)]
struct Track {
    density: u32,
    /// Its first block's first bit, counted from the index.
    start: usize,
    blocks: usize,
    /// Its descriptors and streams.
    from: usize,
    len: usize,
}

fn long(data: &[u8], n: usize) -> Option<u32> {
    data.get(4 * n..)?.first_chunk().map(|b| u32::from_be_bytes(*b))
}

/// The usual CRC-32, half a byte at a time.
fn crc(parts: &[&[u8]]) -> u32 {
    const TABLE: [u32; 16] = {
        let mut table = [0; 16];
        let mut n = 0;
        while n < 16 {
            let (mut c, mut bit) = (n as u32, 0);
            while bit < 4 {
                c = c >> 1 ^ if c & 1 != 0 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    !parts.iter().copied().flatten().fold(!0, |c, b| {
        let c = c ^ *b as u32;
        let c = c >> 4 ^ TABLE[c as usize & 15];
        c >> 4 ^ TABLE[c as usize & 15]
    })
}

impl Image {
    /// Checks all of it, also that every track can be laid later: to do that for all of them now would take ten times as long.
    pub fn read(file: &[u8]) -> Result<Self, &'static str> {
        let mut image = Self { file: file.into(), tracks: Arc::new([]), encoder: 0 };
        let (mut heads, mut contents) = (Vec::new(), Vec::new());
        let mut at = 0;
        while at < file.len() {
            let head = file.get(at..at + HEAD).ok_or(CUT)?;
            let len = long(head, 1).ok_or(CUT)? as usize;
            let end = at.checked_add(len).filter(|_| len >= HEAD).ok_or(CUT)?;
            let body = file.get(at + HEAD..end).ok_or(CUT)?;
            if long(head, 2) != Some(crc(&[&head[..8], &[0; 4], body])) {
                return Err(CUT);
            }
            at = end;
            match &head[..4] {
                b"INFO" => image.encoder = info(body)?,
                b"IMGE" => heads.push(body.get(..IMAGE).ok_or(CUT)?),
                b"DATA" => {
                    let field = |n| long(body.get(..DATA)?, n);
                    let [Some(len), Some(sum), Some(key)] = [0, 2, 3].map(field) else { return Err(CUT) };
                    let len = len as usize;
                    let end = at.checked_add(len).ok_or(CUT)?;
                    if crc(&[file.get(at..end).ok_or(CUT)?]) != sum {
                        return Err(CUT);
                    }
                    contents.push((key, at, len));
                    at = end;
                }
                // What tools say about themselves.
                _ => {}
            }
        }
        if image.encoder == 0 {
            return Err(CUT);
        }
        contents.sort_unstable();
        let mut tracks = alloc::vec![None; TRACKS];
        for head in heads {
            let field = |n| long(head, n).unwrap_or(0);
            let (cylinder, side) = (field(0) as usize, field(1) as usize);
            // What is beyond the reach of a drive doesn't count.
            let Some(track) = tracks.get_mut(cylinder.saturating_mul(2).saturating_add(side)).filter(|_| side < 2) else { continue };
            let content = contents.binary_search_by_key(&field(13), |c| c.0).ok().map(|i| contents[i]);
            let (_, from, len) = content.ok_or(CUT)?;
            *track = Some(Track { density: field(2), start: field(6) as usize, blocks: field(10) as usize, from, len });
        }
        image.tracks = tracks.into();
        for track in 0..TRACKS {
            image.make(track, true)?;
        }
        Ok(image)
    }

    pub(crate) fn size(&self) -> usize {
        self.file.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tracks.iter().flatten().all(|t| t.blocks == 0)
    }

    pub(crate) fn track(&self, track: usize) -> Medium {
        self.make(track, false).unwrap_or_default()
    }

    /// `only_counts`: nothing is in it, but whatever could be wrong is.
    fn make(&self, track: usize, only_counts: bool) -> Result<Medium, &'static str> {
        let Some(Some(t)) = self.tracks.get(track) else { return Ok(Medium::Empty) };
        if t.blocks == 0 || t.density == NOISE {
            return Ok(Medium::Bits(noise()));
        }
        let content = self.file.get(t.from..t.from + t.len).ok_or(CUT)?;
        lay(t, content, self.encoder == SPS, only_counts).map(Medium::Bits)
    }
}

/// The encoder, if it is a floppy disk for us.
fn info(body: &[u8]) -> Result<u32, &'static str> {
    let body = body.get(..INFO).ok_or(CUT)?;
    let field = |n| long(body, n).unwrap_or(0);
    if field(0) != 1 || !(1..=SPS).contains(&field(1)) {
        return Err(UNKNOWN);
    }
    let mut platforms = (12..16).map(field).filter(|p| *p != 0).peekable();
    // Some games have a disk for both, called one for PCs.
    if platforms.peek().is_some() && !platforms.any(|p| matches!(p, AMIGA | PC)) {
        return Err("a disk for another computer, not for an Amiga");
    }
    Ok(field(1))
}

/// Where nothing was written a drive hears something else each time.
fn noise() -> Ring {
    const LEN: usize = 100_000;
    Ring { bits: alloc::vec![0; LEN / 8].into(), len: LEN, pace: no_pace(), weak: Arc::new([(0, LEN as u32)]), is_uneven: false }
}

/// A track while it is laid, from its first block on.
#[derive(Default)]
struct Cells {
    bits: Vec<u8>,
    len: usize,
    weak: Vec<(u32, u32)>,
}

impl Cells {
    /// The upper `n` of 16.
    fn put(&mut self, cells: u16, n: usize) {
        let cells = ((cells & !(0xFFFFu32 >> n) as u16) as u32) << 8 >> (self.len % 8);
        let [_, a, b, c] = cells.to_be_bytes();
        if !self.len.is_multiple_of(8) && let Some(last) = self.bits.last_mut() {
            *last |= a;
        } else {
            self.bits.push(a);
        }
        self.len += n;
        let more = self.len.div_ceil(8) - self.bits.len();
        self.bits.extend_from_slice(&[b, c][..more]);
    }

    fn last(&self) -> bool {
        self.len > 0 && self.bits[(self.len - 1) / 8] >> (7 - (self.len - 1) % 8) & 1 != 0
    }

    /// The upper `n` cells of a byte in MFM: a clock bit is set between two zeros.
    #[inline]
    fn code(&mut self, byte: u8, n: usize) {
        let mut data = byte as u32;
        data = (data | data << 4) & 0x0F0F;
        data = (data | data << 2) & 0x3333;
        data = (data | data << 1) & 0x5555 | (self.last() as u32) << 16;
        self.put((data | !(data << 1 | data >> 1) & 0xAAAA) as u16, n);
    }

    /// Where the drive that wrote the track has begun and ended. That can be seen on every disk, and some programs want to see it on a track
    /// that is the same all over.
    fn splice(&mut self, at: usize) {
        if let Some(at) = (at..self.len).find(|at| self.bits[at / 8] >> (7 - at % 8) & 1 != 0) {
            self.bits[at / 8] &= !(0x80 >> (at % 8));
        }
    }

    fn weaken(&mut self, n: usize) {
        match self.weak.last_mut() {
            Some((from, len)) if (*from + *len) as usize == self.len => *len += n as u32,
            _ => self.weak.push((self.len as u32, n as u32)),
        }
        self.len += n;
        self.bits.resize(self.len.div_ceil(8), 0);
    }
}

/// An element of a stream: its kind and its size, whatever unit that has. `None`: the end.
fn element(content: &[u8], at: &mut usize) -> Result<Option<(u8, usize)>, &'static str> {
    let head = *content.get(*at).ok_or(CUT)?;
    *at += 1;
    if head == 0 {
        return Ok(None);
    }
    let width = head as usize >> 5;
    let size = content.get(*at..*at + width).filter(|_| width <= 4).ok_or(CUT)?.iter().fold(0, |n, b| n << 8 | *b as usize);
    *at += width;
    // Nothing is endless: every element has something.
    if size == 0 { Err(CUT) } else { Ok(Some((head & 0x1F, size))) }
}

fn sample<'a>(content: &'a [u8], at: &mut usize, bits: usize) -> Result<&'a [u8], &'static str> {
    let bytes = content.get(*at..).and_then(|c| c.get(..bits.div_ceil(8))).ok_or(CUT)?;
    *at += bytes.len();
    Ok(bytes)
}

/// What a gap is filled with, again and again.
#[derive(Clone, Copy)]
struct Filling<'a> {
    sample: &'a [u8],
    bits: usize,
    /// In cells; none: as many as there is room for.
    most: Option<usize>,
}

impl Filling<'_> {
    /// From this bit of the sample on. `half`: begins with the second cell of a bit.
    fn lay(&self, cells: &mut Cells, mut from: usize, half: bool, mut n: usize) {
        let bit = |at: usize| self.sample[at % self.bits / 8] >> (7 - at % self.bits % 8) & 1;
        if half && n > 0 {
            cells.put((bit(from) as u16) << 15, 1);
            (from, n) = (from + 1, n - 1);
        }
        while n > 0 {
            let byte = if self.bits == 8 && from.is_multiple_of(8) { self.sample[0] } else { (from..from + 8).fold(0, |b, at| b << 1 | bit(at)) };
            cells.code(byte, n.min(16));
            from = (from + 8) % self.bits;
            n = n.saturating_sub(16);
        }
    }

    /// So that it ends with the gap.
    fn lay_before(&self, cells: &mut Cells, n: usize) {
        let bits = n.div_ceil(2);
        self.lay(cells, (self.bits - bits % self.bits) % self.bits, !n.is_multiple_of(2), n);
    }
}

fn fillings<'a>(content: &'a [u8], at: &mut usize) -> Result<Vec<Filling<'a>>, &'static str> {
    let (mut out, mut most) = (Vec::new(), None);
    while let Some((kind, size)) = element(content, at)? {
        match kind {
            HOW_MUCH => most = Some(size.min(LONGEST) * 2),
            SAMPLE if out.len() < MOST_FILLINGS => out.push(Filling { sample: sample(content, at, size)?, bits: size, most: most.take() }),
            _ => return Err(UNKNOWN),
        }
    }
    Ok(out)
}

/// A gap is filled from both ends. What was written last meets what was written first somewhere in it: here in the middle of what is left free.
fn fill(cells: &mut Cells, gap: usize, after: &[Filling], before: &[Filling]) {
    let end = cells.len + gap;
    let known: usize = after.iter().chain(before).filter_map(|f| f.most).sum();
    let free = gap.saturating_sub(known);
    let endless = |all: &[Filling]| all.iter().position(|f| f.most.is_none());
    // Without one that is endless the last one after a block goes on, or the first one before the next.
    let (first, second) = match (endless(after), endless(before)) {
        (Some(_), None) => (free, 0),
        (None, Some(_)) => (0, free),
        _ if after.is_empty() => (0, free),
        _ if before.is_empty() => (free, 0),
        // Whole bytes from the front, as far as that goes.
        _ => (free / 32 * 16, free - free / 32 * 16),
    };
    let at = endless(after).unwrap_or(after.len().saturating_sub(1));
    for (i, f) in after.iter().enumerate() {
        let n = f.most.unwrap_or(0) + if i == at { first } else { 0 };
        f.lay(cells, 0, false, n.min(end - cells.len));
    }
    let at = endless(before).unwrap_or(0);
    let size = |(i, f): (usize, &Filling)| f.most.unwrap_or(0) + if i == at { second } else { 0 };
    // More than there is room for: its end counts.
    let mut over = before.iter().enumerate().map(size).sum::<usize>().saturating_sub(end - cells.len);
    for (i, f) in before.iter().enumerate() {
        let n = size((i, f));
        f.lay_before(cells, n.saturating_sub(over));
        over = over.saturating_sub(n);
    }
}

/// How long the bits of a block take, in percent, by its number, the first mark in it, and how many blocks had this one before.
fn percent(density: u32, block: usize, mark: u16, before: usize) -> usize {
    match (density, mark, block) {
        (COPYLOCK | NEW_COPYLOCK, 0x8912, _) => 95,
        (COPYLOCK | NEW_COPYLOCK, 0x8914, _) => 105,
        (SPEEDLOCK, _, 1) => 110,
        (SPEEDLOCK, _, 2) => 90,
        // Each a little faster than the one before.
        (BRIERLEY, 0x8914, _) => 110 - 5 * before.min(5),
        _ => 100,
    }
}

/// Bits of a track up to a place, how long each takes in percent, and all before them together.
struct Piece {
    end: usize,
    percent: usize,
    before: usize,
}

/// One turn: all blocks with their gaps, then turned until the index is where it belongs.
fn lay(track: &Track, content: &[u8], is_sps: bool, only_counts: bool) -> Result<Ring, &'static str> {
    /// A turn may be shorter than usual, but not that much.
    const SHORTEST: usize = 20_000;
    /// A gap of this many cells has room for a splice.
    const SEAM: usize = 256;
    if track.blocks > MOST_BLOCKS {
        return Err(CUT);
    }
    let mut cells = Cells::default();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut weight = 0;
    let mut piece = |pieces: &mut Vec<Piece>, end: usize, percent: usize| {
        let from = pieces.last().map_or(0, |p| p.end);
        pieces.push(Piece { end, percent, before: weight });
        weight += (end - from) * percent;
        weight
    };
    let (mut first, mut fast, mut begins_coded) = (100, 0, false);
    for block in 0..track.blocks {
        let field = |n| long(content.get(block * DESCRIPTOR..(block + 1) * DESCRIPTOR)?, n).map(|n| n as usize);
        let [Some(bits), Some(gap), Some(gap_at), Some(kind), Some(flags), Some(value), Some(mut at)] = [0, 1, 2, 4, 5, 6, 7].map(field) else { return Err(CUT) };
        let flags = if is_sps { flags as u32 } else { 0 };
        if kind != 1 {
            return Err(UNKNOWN);
        }
        let end = cells.len.saturating_add(bits);
        if end.saturating_add(gap) > LONGEST {
            return Err(CUT);
        }
        let mut mark = 0;
        while bits > 0 && let Some((kind, size)) = element(content, &mut at)? {
            let size = if flags & IN_BITS != 0 { size } else { size.saturating_mul(8) };
            let is_plain = matches!(kind, SYNC | RAW);
            if size.saturating_mul(if is_plain { 1 } else { 2 }) > end - cells.len {
                return Err(CUT);
            }
            begins_coded |= cells.len == 0 && !is_plain;
            if kind > WEAK {
                return Err(UNKNOWN);
            }
            let data = if kind == WEAK { &[][..] } else { sample(content, &mut at, size)? };
            if only_counts {
                cells.len += if is_plain { size } else { 2 * size };
                continue;
            }
            if kind == WEAK {
                cells.weaken(2 * size);
                continue;
            }
            if kind == SYNC && mark == 0 && let Some(first) = data.first_chunk() {
                mark = u16::from_be_bytes(*first);
            }
            for (i, byte) in data.iter().enumerate() {
                let n = (size - 8 * i).min(8);
                if is_plain { cells.put((*byte as u16) << 8, n) } else { cells.code(*byte, 2 * n) }
            }
        }
        if cells.len != end {
            return Err(CUT);
        }
        // The gap before a block is as fast as the block, for the drive to get used to it.
        let percent = percent(track.density, block, mark, fast);
        fast += (mark == 0x8914) as usize;
        if block == 0 {
            first = percent;
        }
        piece(&mut pieces, end, percent);
        let value = [value as u8];
        let usual = [Filling { sample: &value, bits: 8, most: None }];
        let (mut after, mut before) = (Vec::new(), Vec::new());
        if gap > 0 && flags & (FORWARD | BACKWARD) != 0 {
            let mut at = gap_at;
            if flags & FORWARD != 0 {
                after = fillings(content, &mut at)?;
            }
            if flags & BACKWARD != 0 {
                before = fillings(content, &mut at)?;
            }
        }
        if only_counts {
            cells.len += gap;
            continue;
        }
        let is_usual = after.is_empty() && before.is_empty();
        if is_usual { fill(&mut cells, gap, &usual, &usual) } else { fill(&mut cells, gap, &after, &before) }
        if is_usual && block + 1 == track.blocks && gap >= SEAM && gap.is_multiple_of(2) && value[0] == value[0].rotate_left(gap as u32 / 2 % 8) {
            cells.splice(end + gap / 2);
        }
    }
    let len = cells.len;
    if len < SHORTEST {
        return Err(CUT);
    }
    if only_counts {
        return Ok(Ring { bits: no_pace(), len, pace: no_pace(), weak: no_pace(), is_uneven: false });
    }
    let whole = piece(&mut pieces, len, first) as u64;
    if begins_coded {
        // It follows the last gap.
        let clock = !cells.last() && cells.bits[0] & 0x40 == 0;
        cells.bits[0] = cells.bits[0] & 0x7F | (clock as u8) << 7;
    }

    let start = track.start % len;
    let from = |at: usize| (at + len - start) % len;
    let bit = |at: usize| cells.bits[at / 8] >> (7 - at % 8) & 1;
    let mut bits: Vec<u8> = (0..len.div_ceil(8)).map(|i| {
        let at = from(8 * i);
        if at + 16 <= len {
            (u16::from_be_bytes([cells.bits[at / 8], cells.bits[at / 8 + 1]]) << (at % 8) >> 8) as u8
        } else {
            (0..8).fold(0, |b, i| b << 1 | bit((at + i) % len))
        }
    }).collect();
    if let Some(last) = bits.last_mut().filter(|_| !len.is_multiple_of(8)) {
        *last &= !(0xFF >> (len % 8));
    }

    let passed = |at: usize| {
        let i = pieces.partition_point(|p| p.end <= at);
        let from = if i > 0 { pieces[i - 1].end } else { 0 };
        pieces.get(i).map_or(whole, |p| (p.before + (at - from) * p.percent) as u64)
    };
    let index = passed(from(0));
    let mut told = 0;
    let pace = (1..=len.div_ceil(BLOCK)).map(|i| {
        let now = if i * BLOCK >= len { TURN } else { (passed(from(i * BLOCK)) + whole - index) % whole * TURN / whole };
        let time = now.saturating_sub(told).clamp(1, u16::MAX as u64);
        told = now;
        time as u16
    }).collect::<Vec<_>>();

    let mut weak = Vec::new();
    for (at, n) in cells.weak {
        let (at, n) = ((at as usize + start) % len, n as usize);
        let now = n.min(len - at);
        weak.push((at as u32, now as u32));
        if n > now {
            weak.push((0, (n - now) as u32));
        }
    }
    weak.sort_unstable();
    Ok(Ring { bits: bits.into(), len, pace: pace.into(), weak: weak.into(), is_uneven: pieces.iter().any(|p| p.percent != 100) })
}

/// Written apart from the reader.
#[cfg(test)]
#[path = "../../emu-check/src/ipf.rs"]
mod writer;

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{fs, println, time::Instant, vec};

    use super::*;
    use super::writer::{Block, CAPS, Filling, Part, mend, record, write};

    /// The cells of data bits, one by one.
    fn mfm(out: &mut Vec<u8>, data: &[u8], bits: usize) {
        for i in 0..bits {
            let bit = data[i / 8] >> (7 - i % 8) & 1;
            let before = out.last().copied().unwrap_or(0);
            out.extend([(before | bit) ^ 1, bit]);
        }
    }

    fn cells(ring: &Ring) -> Vec<u8> {
        (0..ring.len).map(|at| ring.bits[at / 8] >> (7 - at % 8) & 1).collect()
    }

    fn only(encoder: u32, track: writer::Track) -> Result<Ring, &'static str> {
        let image = Image::read(&write(encoder, writer::AMIGA, &[track]))?;
        match image.track(0) {
            Medium::Bits(ring) => Ok(ring),
            other => panic!("{other:?}"),
        }
    }

    fn plain(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * i / 3 + 7 * i) as u8).collect()
    }

    /// 4000 bytes behind a mark.
    fn block(gap: usize) -> Block {
        Block { parts: vec![Part::Sync(vec![0x44, 0x89]), Part::Data(plain(4000))], gap, ..Block::default() }
    }

    /// Every kind of element, bit by bit, wherever the first block begins.
    #[test]
    fn cells_are_as_they_were_written() {
        let mut expected = Vec::new();
        for byte in [0x44, 0x89] {
            expected.extend((0..8).rev().map(|i| byte >> i & 1));
        }
        mfm(&mut expected, &plain(3000), 24_000);
        mfm(&mut expected, &[0x4E; 9], 72);
        expected.extend([1, 0, 1, 0, 0, 0, 1, 1]);
        mfm(&mut expected, &[0x4E; 9], 72);
        let first = expected.len();
        // The second one begins in MFM behind a gap of 21 cells, of two different values.
        mfm(&mut expected, &[0x11, 0x11], 11);
        expected.truncate(first + 21);
        mfm(&mut expected, &[0xE5, 0xF0], 13);
        let len = expected.len();
        for start in [0, 1, 7, 8, 9, 4001, len - 1, len - 3, len, len + 5] {
            let parts = vec![Part::Sync(vec![0x44, 0x89]), Part::Data(plain(3000)), Part::Gap(vec![0x4E; 9]), Part::Raw(vec![0xA3]), Part::Gap(vec![0x4E; 9])];
            let blocks = vec![
                Block { parts, gap: 21, after: vec![(vec![0x11], 8, None)], in_bits: true, ..Block::default() },
                Block { parts: vec![Part::Bits(vec![0xE5, 0xF0], 13)], in_bits: true, ..Block::default() },
            ];
            let ring = only(writer::SPS, writer::Track { start, blocks, ..Default::default() }).unwrap();
            let mut turned = expected.clone();
            turned.rotate_right(start % len);
            assert!(cells(&ring) == turned, "{start}");
            assert_eq!(ring.pace.iter().map(|t| *t as u64).sum::<u64>(), TURN);
        }
    }

    /// A track that begins in MFM has the clock bit that its end asks for.
    #[test]
    fn a_track_is_a_ring() {
        for (last, clock) in [(0u8, 1), (1, 0)] {
            let blocks = vec![Block { parts: vec![Part::Data(vec![0; 3000]), Part::Data(vec![last])], ..Block::default() }];
            assert_eq!(cells(&only(CAPS, writer::Track { blocks, ..Default::default() }).unwrap())[0], clock);
        }
    }

    /// A track that is the same all over has one place that isn't.
    #[test]
    fn a_track_has_its_splice() {
        for gap in [99_832, 99_936, 99_937] {
            let blocks = vec![Block { parts: vec![Part::Data(vec![0xAA])], gap, value: 0xAA, ..Block::default() }];
            let all = cells(&only(CAPS, writer::Track { blocks, ..Default::default() }).unwrap());
            let len = all.len();
            let breaks: Vec<_> = (0..len).filter(|at| all[*at] != all[(at + 4) % len]).collect();
            assert!(!breaks.is_empty() && breaks[breaks.len() - 1] - breaks[0] < 8 && breaks[0].abs_diff(len / 2) < 40, "{gap}: {breaks:?}");
        }
    }

    #[test]
    fn gaps_are_filled_from_both_ends() {
        let gap = |cells_of_it: usize, value: u8, after: &[Filling], before: &[Filling]| {
            let first = Block { value, after: after.to_vec(), before: before.to_vec(), ..block(cells_of_it) };
            let ring = only(writer::SPS, writer::Track { blocks: vec![first, block(0)], ..Default::default() }).unwrap();
            let all = cells(&ring);
            assert_eq!(all.len(), 2 * 64_016 + cells_of_it);
            // The data bits only.
            let from = 64_016;
            (from..from + cells_of_it).skip(1).step_by(2).map(|i| all[i]).collect::<Vec<_>>()
        };
        let bits = |bytes: &[u8]| bytes.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect::<Vec<_>>();
        let one = |value: u8, most: Option<usize>| vec![(vec![value], 8, most)];
        assert_eq!(gap(64, 0x4E, &[], &[]), bits(&[0x4E; 4]));
        // An odd one begins with the end of a sample.
        assert_eq!(gap(72, 0x4E, &[], &[])[..], bits(&[0x4E, 0x4E, 0xE4, 0xE4, 0xE4])[..36]);
        assert_eq!(gap(48, 0, &one(0x4E, None), &[]), bits(&[0x4E; 3]));
        assert_eq!(gap(48, 0, &[], &one(0x4E, None)), bits(&[0x4E; 3]));
        assert_eq!(gap(64, 0, &one(0x4E, Some(16)), &one(0, Some(16))), bits(&[0x4E, 0x4E, 0, 0]));
        // Too little is said: what is next to the free place goes on. Too much: the block after it wins.
        assert_eq!(gap(96, 0, &one(0x4E, Some(8)), &one(0, Some(8))), bits(&[0x4E, 0x4E, 0x4E, 0, 0, 0]));
        assert_eq!(gap(48, 0, &one(0x4E, Some(32)), &[]), bits(&[0x4E; 3]));
        assert_eq!(gap(64, 0, &one(0x4E, None), &one(0, Some(16))), bits(&[0x4E, 0x4E, 0, 0]));
        assert_eq!(gap(64, 0, &one(0x4E, None), &one(0, None)), bits(&[0x4E, 0x4E, 0, 0]));
        let two = [(vec![0x4E], 8, None), (vec![0x12, 0x34], 16, Some(16))];
        assert_eq!(gap(96, 0, &two, &one(0xFF, Some(8))), bits(&[0x4E, 0x4E, 0x4E, 0x12, 0x34, 0xFF]));
        // A sample of 12 bits.
        assert_eq!(gap(48, 0, &[(vec![0x12, 0x30], 12, None)], &[]), bits(&[0x12, 0x31, 0x23]));
    }

    #[test]
    fn protections_have_their_pace() {
        // How long some bits take, in percent of a usual one in this track.
        let time = |ring: &Ring, from: usize, to: usize| {
            let sum = ring.pace[from / BLOCK..to / BLOCK].iter().map(|t| *t as f64).sum::<f64>();
            sum / ((to / BLOCK - from / BLOCK) * BLOCK) as f64
        };
        let sector = |mark: u16| Block { parts: vec![Part::Data(vec![0xA0, 0, 0]), Part::Sync(mark.to_be_bytes().to_vec()), Part::Data(plain(513))], gap: 720, ..Block::default() };
        let marks = [0x8A91, 0x8A44, 0x8A45, 0x8A51, 0x8912, 0x8911, 0x8914, 0x8915, 0x8944, 0x8945, 0x8951];
        for density in [COPYLOCK, NEW_COPYLOCK] {
            // The newer one begins with another sector.
            let blocks = marks[if density == COPYLOCK { 0 } else { 4 }..].iter().map(|m| sector(*m)).collect::<Vec<_>>();
            let at = if density == COPYLOCK { [4, 6, 8] } else { [0, 2, 4] }.map(|n| n * 8992 + 1100);
            let ring = only(CAPS, writer::Track { density, start: 1000, blocks, ..Default::default() }).unwrap();
            let [fast, slow, usual] = at.map(|at| time(&ring, at, at + 7800));
            assert!((fast / usual - 0.95).abs() < 0.001 && (slow / usual - 1.05).abs() < 0.001, "{fast} {slow} {usual}");
            assert!(ring.is_uneven);
        }
        let zeros = |n: usize| Block { parts: vec![Part::Data(vec![0; n])], ..Block::default() };
        let ring = only(CAPS, writer::Track { density: SPEEDLOCK, blocks: vec![zeros(4864), zeros(64), zeros(64), zeros(1200)], ..Default::default() }).unwrap();
        let [usual, slow, fast] = [(1024, 70_000), (77_824, 78_848), (78_848, 79_872)].map(|(a, b)| time(&ring, a, b));
        assert!((slow / usual - 1.1).abs() < 0.002 && (fast / usual - 0.9).abs() < 0.002, "{usual} {slow} {fast}");
        assert!(!only(CAPS, writer::Track { density: 2, blocks: vec![block(0)], ..Default::default() }).unwrap().is_uneven);
    }

    #[test]
    fn weak_bits_are_known_as_such() {
        let parts = vec![Part::Data(plain(2000)), Part::Weak(3), Part::Weak(4), Part::Data(plain(1000)), Part::Weak(1)];
        let track = |start| writer::Track { start, blocks: vec![Block { parts: parts.clone(), ..Block::default() }], ..Default::default() };
        assert_eq!(only(CAPS, track(0)).unwrap().weak[..], [(32_000, 112), (48_112, 16)]);
        // Over the index.
        assert_eq!(only(CAPS, track(8)).unwrap().weak[..], [(0, 8), (32_008, 112), (48_120, 8)]);
        // Nothing but noise.
        let file = write(CAPS, writer::AMIGA, &[writer::Track { blocks: vec![block(0)], ..Default::default() }, writer::Track { track: 1, density: NOISE, ..Default::default() }]);
        let Medium::Bits(ring) = Image::read(&file).unwrap().track(1) else { panic!() };
        assert_eq!(ring.weak[..], [(0, ring.len as u32)]);
    }

    #[test]
    fn nothing_in_a_file_is_believed() {
        let track = writer::Track { blocks: vec![Block { after: vec![(vec![0x4E], 8, None)], ..block(640) }, block(0)], ..Default::default() };
        let good = write(writer::SPS, writer::AMIGA, &[track]);
        let says = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut file = good.clone();
            change(&mut file);
            mend(&mut file);
            Image::read(&file).err()
        };
        let put = |at: usize, n: u32| move |f: &mut Vec<u8>| f[at..at + 4].copy_from_slice(&n.to_be_bytes());
        // Where things are: CAPS 12, INFO 96, IMGE 80, DATA 28, descriptors.
        let (info, image, data) = (12 + 12, 108 + 12, 188 + 12);
        let (first, streams) = (data + 16, data + 16 + 64);
        assert_eq!(says(&|_| {}), None);
        let mut wrong = good.clone();
        wrong[streams + 100] ^= 1;
        assert_eq!(Image::read(&wrong).err(), Some(CUT));
        for cut in [13, 100, 150, 199, good.len() - 1] {
            assert_eq!(Image::read(&good[..cut]).err(), Some(CUT), "{cut}");
        }
        assert_eq!(Image::read(&good[..12]).err(), Some(CUT));
        assert_eq!(says(&put(info, 2)), Some(UNKNOWN));
        assert_eq!(says(&put(info + 4, 3)), Some(UNKNOWN));
        assert!(says(&put(info + 48, 2)).is_some_and(|why| why.contains("another computer")));
        assert_eq!(says(&put(first + 16, 2)), Some(UNKNOWN));
        for n in [0, 1, 0x7FFF_FFFF, u32::MAX] {
            for at in [4, 108 + 4, 188 + 4] {
                // Lengths of records.
                assert_eq!(says(&put(at, n)), Some(CUT), "{at} {n}");
            }
            // A block may be empty, its gap have any size, and 1 is the right key.
            for at in [data, image + 52, first, first + 4, first + 28] {
                assert_eq!(says(&put(at, n)), if at == first + 4 && n < 2 || at == first && n == 0 || at == image + 52 && n == 1 { None } else { Some(CUT) }, "{at} {n}");
            }
        }
        for n in [3, 1001, u32::MAX] {
            assert!(says(&put(image + 40, n)).is_some(), "{n} blocks");
        }
        // A start beyond the track, one side too many, a cylinder that no drive has: without harm.
        for (at, n) in [(24, u32::MAX), (4, 2), (0, 84), (0, u32::MAX)] {
            assert_eq!(says(&put(image + at, n)), None);
        }
        // The filling: a sample of nothing, one that isn't there, one without an end.
        for bytes in [[0x20, 0, 0], [0x22, 0, 0], [0x02, 8, 0x4E], [0xE2, 8, 0x4E], [0x25, 8, 0]] {
            assert!(says(&|f| f[streams..streams + 3].copy_from_slice(&bytes)).is_some(), "{bytes:?}");
        }
    }

    /// Whatever stands in it, with the right sums: an error or tracks of a possible length, in a short time.
    #[test]
    fn any_damage_is_survived() {
        let many = |n: usize| Block { parts: vec![Part::Sync(vec![0x44, 0x89]), Part::Data(plain(300)), Part::Weak(n + 1)], gap: 320, after: vec![(vec![0x4E], 8, Some(24))], before: vec![(vec![0], 8, None)], ..Block::default() };
        let tracks: Vec<_> = (0..4).map(|track| writer::Track { track, density: 2 + track as u32, start: 77 * track, blocks: (0..8).map(many).collect() }).collect();
        let good = write(writer::SPS, writer::AMIGA, &tracks);
        let mut random = 1u64;
        let mut below = |n: usize| {
            random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (random >> 33) as usize % n
        };
        let (mut whole, rounds) = (0, 3000);
        for _ in 0..rounds {
            let mut file = good.clone();
            for _ in 0..1 + below(4) {
                let most = [700, 1100, file.len()][below(3)];
                file[below(most)] = [0, 1, 0xFF, 0x7F, below(256) as u8][below(5)];
            }
            if below(8) == 0 {
                file.truncate(below(good.len()));
            }
            mend(&mut file);
            let Ok(image) = Image::read(&file) else { continue };
            whole += 1;
            for track in 0..TRACKS {
                // What could be counted can be laid.
                let Medium::Bits(ring) = image.make(track, false).unwrap() else { continue };
                assert!(ring.len <= LONGEST && ring.bits.len() == ring.len.div_ceil(8) && ring.pace.iter().map(|t| *t as u64).sum::<u64>() == if ring.pace.is_empty() { 0 } else { TURN });
                assert!(ring.weak.iter().all(|w| (w.0 + w.1) as usize <= ring.len));
            }
        }
        assert!(whole > rounds / 20 && whole < rounds, "{whole}");
        assert_eq!(Image::read(&record(b"CAPS", &[])).err(), Some(CUT));
    }

    /// How many sectors of AmigaDOS are in a track, and how many of them are right.
    fn sectors(ring: &Ring, track: usize) -> (usize, usize) {
        let bit = |at: usize| (ring.bits[at % ring.len / 8] >> (7 - at % ring.len % 8) & 1) as u32;
        let long = |at: usize| (0..32).fold(0, |n, i| n << 1 | bit(at + i));
        let (mut found, mut good) = (0, 0);
        let mut last = long(0);
        for at in 0..ring.len {
            if last == 0x4489_4489 {
                let from = at + 32;
                let pair = |n: usize| (long(from + 32 * n) & 0x5555_5555) << 1 | long(from + 32 * (n + 1)) & 0x5555_5555;
                let sum = |a: usize, n: usize| (a..a + n).fold(0, |s, i| s ^ long(from + 32 * i)) & 0x5555_5555;
                let head = pair(0);
                if head >> 16 == 0xFF00 + track as u32 && head >> 8 & 0xFF < 11 && (1..=11).contains(&(head & 0xFF)) {
                    found += 1;
                    good += (pair(10) == sum(0, 10) && pair(12) == sum(14, 256)) as usize;
                }
            }
            last = last << 1 | bit(at + 32);
        }
        (found, good)
    }

    /// `IPF=FOLDER cargo test --release -p luneo-beam-a500 collection -- --ignored --nocapture` reads all files there and counts their sectors.
    #[test]
    #[ignore = "needs files that aren't here"]
    fn collection() {
        let (mut found, mut good, mut slowest, mut files) = (0, 0, 0, 0);
        for entry in fs::read_dir(std::env::var("IPF").unwrap()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "ipf") {
                continue;
            }
            let data = fs::read(&path).unwrap();
            let begin = Instant::now();
            let image = Image::read(&data);
            slowest = slowest.max(begin.elapsed().as_micros());
            files += 1;
            match image {
                Ok(image) => for track in 0..TRACKS {
                    let Medium::Bits(ring) = image.track(track) else { continue };
                    let (f, g) = sectors(&ring, track);
                    (found, good) = (found + f, good + g);
                    if f != g {
                        println!("{g} of {f} in track {track}: {}", path.file_name().unwrap().display());
                    }
                },
                Err(why) => println!("{why}: {}", path.file_name().unwrap().display()),
            }
        }
        println!("{files} files, {good} of {found} sectors are right, the slowest took {slowest} us");
    }
}
