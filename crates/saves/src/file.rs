//! A file: one block that says what is in it, a small picture, the state. Whole blocks; what comes after them in a file
//! that was larger once doesn't count.
//!
//! A state that gets smaller by it is packed (LZ4). Such a file has a mark of its own: a receiver from before doesn't know it, and
//! those that aren't packed are as they always were.

use crate::BLOCK;
use alloc::{borrow::Cow, string::String, vec, vec::Vec};

const PLAIN: &[u8; 8] = b"LBSAVE1\n";
const PACKED: &[u8; 8] = b"LBSAVE2\n";
/// Packing has to save an eighth, or it isn't worth the time to unpack.
const WORTH: usize = 8;
/// No machine has more: a damaged file must not take all of the memory.
const LARGEST: usize = 64 << 20;
/// Size of the small picture, and the blocks for it as 5, 6 and 5 bits.
pub const THUMB: (usize, usize) = (96, 68);
pub const THUMB_BLOCKS: usize = (THUMB.0 * THUMB.1 * 2).div_ceil(BLOCK);
/// Blocks before the state: enough for a list of states.
pub const HEAD: usize = 1 + THUMB_BLOCKS;
const TITLE: usize = 128;
/// Where the numbers end and the title begins.
const NUMBERS: usize = 56;
/// Bytes of a packed state once it is unpacked.
const UNPACKED: usize = 52;
/// Of the first block; the sum of what is before it.
const SUM: usize = BLOCK - 8;

/// 0x00RRGGBB, line after line.
pub type Thumb = [u32; THUMB.0 * THUMB.1];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// Sum of the game's file.
    pub game: u64,
    /// Grows with every state of a game: there may be no clock.
    pub number: u32,
    /// Seconds since 1970, 0: unknown.
    pub time: u64,
    pub title: String,
    /// Bytes of the state in the file, where it may be packed.
    pub state: usize,
}

impl Head {
    /// Of the file, as far as it counts.
    pub fn blocks(&self) -> usize {
        HEAD + self.state.div_ceil(BLOCK)
    }
}

fn sum(data: &[u8]) -> u64 {
    sum_on(data.len() as u64, data)
}

/// The sum of more, which begins with the length of all. Every piece but the last one is a multiple of 8 long.
fn sum_on(before: u64, data: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(before, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, *b as u64))
}

/// Whether a state is whole, while it is read: all of a large one at once would take too long.
#[derive(Clone, Copy, Debug)]
pub struct Check {
    sum: u64,
    want: u64,
    left: usize,
}

impl Check {
    /// From the first block.
    pub fn new(data: &[u8]) -> Option<Self> {
        let Head { state, .. } = head(data)?;
        Some(Self { sum: state as u64, want: u64::from_le_bytes(number(data, 40)), left: state })
    }

    /// The next whole blocks behind the first `HEAD`. What is behind the state doesn't count.
    pub fn add(&mut self, blocks: &[u8]) {
        let state = &blocks[..blocks.len().min(self.left)];
        (self.sum, self.left) = (sum_on(self.sum, state), self.left - state.len());
    }

    pub fn is_whole(&self) -> bool {
        self.left == 0 && self.sum == self.want
    }
}

fn number<const N: usize>(data: &[u8], at: usize) -> [u8; N] {
    core::array::from_fn(|i| data[at + i])
}

/// `picture` with this many pixels in a line, of which the small one takes the mean of 4x4. `head.state` is set here.
pub fn pack(head: &Head, picture: &[u32], width: usize, state: &[u8]) -> Vec<u8> {
    let mut packer = Packer::new(head, picture, width, state);
    packer.step(usize::MAX);
    packer.finish()
}

/// Makes such a file bit by bit, for whoever has something else to do meanwhile.
pub struct Packer<S> {
    title: String,
    state: S,
    /// Bytes of the state that have been looked at.
    done: usize,
    /// From here to `done` they are the literals of a sequence that has no end yet.
    literals: usize,
    /// The file, whose first block comes last.
    out: Vec<u8>,
}

impl<S: AsRef<[u8]>> Packer<S> {
    pub fn new(head: &Head, picture: &[u32], width: usize, state: S) -> Self {
        let mut out = vec![0; HEAD * BLOCK];
        let (first, small) = out.split_at_mut(BLOCK);
        for (i, out) in small.as_chunks_mut::<2>().0.iter_mut().take(THUMB.0 * THUMB.1).enumerate() {
            let (x, y) = (i % THUMB.0 * 4, i / THUMB.0 * 4);
            let mut parts = [0; 3];
            for p in (0..16).filter(|j| x + j % 4 < width).filter_map(|j| picture.get((y + j / 4) * width + x + j % 4)) {
                (0..3).for_each(|c| parts[c] += p >> (16 - 8 * c) & 255);
            }
            let [r, g, b] = parts.map(|p| p / 16);
            *out = ((r >> 3 << 11 | g >> 2 << 5 | b >> 3) as u16).to_le_bytes();
        }
        first[8..16].copy_from_slice(&head.game.to_le_bytes());
        first[16..24].copy_from_slice(&head.time.to_le_bytes());
        first[24..28].copy_from_slice(&head.number.to_le_bytes());
        Self { title: head.title.clone(), state, done: 0, literals: 0, out }
    }

    /// For whoever has to complete it before the first `step`.
    pub fn state(&mut self) -> &mut S {
        &mut self.state
    }

    /// Bytes of memory that the file has so far.
    pub fn room(&self) -> usize {
        self.out.capacity()
    }

    /// Bytes of memory that it takes beside these when the file has to grow for so many bytes of the state: by half, but never to more than all can become.
    pub fn grows_to(&self, bytes: usize) -> usize {
        let len = self.state.as_ref().len();
        let of = |end: usize| self.out.len() + longest(end - self.literals) + BLOCK;
        of(len).min(self.out.capacity() / 2 * 3).max(of(self.done.saturating_add(bytes).min(len)))
    }

    fn has_room_for(&mut self, more: usize) {
        if self.out.capacity() - self.out.len() < more {
            let size = self.grows_to(0).max(self.out.len() + more);
            self.out.reserve_exact(size - self.out.len());
        }
    }

    /// Packs so many bytes more. True: that was all.
    pub fn step(&mut self, bytes: usize) -> bool {
        let len = self.state.as_ref().len();
        let end = self.done.saturating_add(bytes).min(len);
        let block = lz4_flex::block::compress(&self.state.as_ref()[self.done..end]);
        // Each block ends with literals only, and the next one begins with some. Made one sequence of these, all of them are one block.
        if let Some(Ends { first, literals, last, left }) = ends(&block) {
            let all = self.literals..self.done + literals;
            self.has_room_for(longest(all.len()) + block.len());
            put_length(&mut self.out, all.len(), block[0] & 15);
            self.out.extend(&self.state.as_ref()[all]);
            self.out.extend(&block[first + literals..last]);
            self.literals = end - left;
        }
        self.done = end;
        end == len
    }

    /// The rest, and the file.
    pub fn finish(mut self) -> Vec<u8> {
        while !self.step(usize::MAX) {}
        let (all, rest) = (self.state.as_ref().len(), self.literals..self.state.as_ref().len());
        let packed = self.out.len() - HEAD * BLOCK + length_of(rest.len()) + rest.len() < all - all / WORTH;
        if packed {
            self.has_room_for(longest(rest.len()) + BLOCK);
            put_length(&mut self.out, rest.len(), 0);
            self.out.extend(&self.state.as_ref()[rest]);
        } else {
            // What there is goes first: there may be no room for both.
            let head = self.out[..HEAD * BLOCK].to_vec();
            self.out = Vec::new();
            self.out.reserve_exact(HEAD * BLOCK + all + BLOCK);
            self.out.extend(head);
            self.out.extend(self.state.as_ref());
        }
        let (state, mut out) = (self.state.as_ref(), self.out);
        let (raw, len) = (if packed { state.len() } else { 0 }, out.len() - HEAD * BLOCK);
        let (small, inside) = (sum(&out[BLOCK..HEAD * BLOCK]), sum(&out[HEAD * BLOCK..]));
        out.resize((HEAD * BLOCK + len).next_multiple_of(BLOCK), 0);
        let first = &mut out[..BLOCK];
        first[..8].copy_from_slice(if packed { PACKED } else { PLAIN });
        first[28..32].copy_from_slice(&(len as u32).to_le_bytes());
        first[32..40].copy_from_slice(&small.to_le_bytes());
        first[40..48].copy_from_slice(&inside.to_le_bytes());
        let title = &self.title[..self.title.floor_char_boundary(TITLE)];
        first[48] = title.len() as u8;
        first[UNPACKED..][..4].copy_from_slice(&(raw as u32).to_le_bytes());
        first[NUMBERS..][..title.len()].copy_from_slice(title.as_bytes());
        let check = sum(&first[..SUM]);
        first[SUM..].copy_from_slice(&check.to_le_bytes());
        out
    }
}

/// Bytes of a length in front of so many literals.
fn length_of(literals: usize) -> usize {
    1 + literals.checked_sub(15).map_or(0, |more| more / 255 + 1)
}

/// What so many bytes take at most, packed.
fn longest(bytes: usize) -> usize {
    bytes + bytes / 255 + 32
}

/// The beginning of a sequence: how many literals, and the lower half of the first byte, which is about what comes behind them.
fn put_length(out: &mut Vec<u8>, literals: usize, low: u8) {
    out.push((literals.min(15) as u8) << 4 | low);
    if let Some(mut more) = literals.checked_sub(15) {
        while more >= 255 {
            out.push(255);
            more -= 255;
        }
        out.push(more as u8);
    }
}

/// Of a block: where the first literals are and how many, where the last sequence begins and how many literals it has.
struct Ends {
    first: usize,
    literals: usize,
    last: usize,
    left: usize,
}

/// `None`: there is only one sequence, all literals. Only for what `compress` has made.
fn ends(block: &[u8]) -> Option<Ends> {
    // A length with what follows it, if there is more.
    let long = |at: &mut usize, n: u8| {
        let mut all = n as usize;
        if n < 15 {
            return all;
        }
        loop {
            let more = block[*at];
            *at += 1;
            all += more as usize;
            if more != 255 {
                return all;
            }
        }
    };
    let (mut at, mut begin) = (0, None);
    loop {
        let last = at;
        let token = block[at];
        at += 1;
        let literals = long(&mut at, token >> 4);
        let (first, of_first) = *begin.get_or_insert((at, literals));
        at += literals;
        if at == block.len() {
            return (last > 0).then_some(Ends { first, literals: of_first, last, left: literals });
        }
        // How far back, and how much from there.
        at += 2;
        long(&mut at, token & 15);
    }
}

/// From the first block.
pub fn head(data: &[u8]) -> Option<Head> {
    let first = data.get(..BLOCK)?;
    if first[..8] != *PLAIN && first[..8] != *PACKED || first[SUM..] != sum(&first[..SUM]).to_le_bytes() {
        return None;
    }
    let title = first.get(NUMBERS..NUMBERS + (first[48] as usize).min(TITLE))?;
    Some(Head {
        game: u64::from_le_bytes(number(first, 8)),
        time: u64::from_le_bytes(number(first, 16)),
        number: u32::from_le_bytes(number(first, 24)),
        state: u32::from_le_bytes(number(first, 28)) as usize,
        title: String::from_utf8_lossy(title).into_owned(),
    })
}

/// The small picture, from the first `HEAD` blocks.
pub fn thumb(data: &[u8]) -> Option<Thumb> {
    head(data)?;
    let small = data.get(BLOCK..HEAD * BLOCK)?;
    if data[32..40] != sum(small).to_le_bytes() {
        return None;
    }
    Some(core::array::from_fn(|i| {
        let p = u16::from_le_bytes(number(small, 2 * i)) as u32;
        let (r, g, b) = (p >> 11, p >> 5 & 63, p & 31);
        (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | b << 3 | b >> 2
    }))
}

/// Bytes that `unpack` makes; 0: it takes them as they are.
pub fn unpacked_size(data: &[u8]) -> usize {
    head(data).filter(|_| data[..8] == *PACKED).map_or(0, |_| u32::from_le_bytes(number(data, UNPACKED)) as usize)
}

/// The state, if it is whole and there is memory for it.
pub fn unpack(data: &[u8]) -> Option<(Head, Cow<'_, [u8]>)> {
    let head = head(data)?;
    let state = data.get(HEAD * BLOCK..)?.get(..head.state)?;
    if data[40..48] != sum(state).to_le_bytes() {
        return None;
    }
    if data[..8] == *PLAIN {
        return Some((head, state.into()));
    }
    let size = u32::from_le_bytes(number(data, UNPACKED)) as usize;
    let mut all = Vec::new();
    if size > LARGEST || all.try_reserve_exact(size).is_err() {
        return None;
    }
    all.resize(size, 0);
    (lz4_flex::block::decompress_into(state, &mut all).ok()? == size).then_some((head, all.into()))
}
