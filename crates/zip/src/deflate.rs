//! Packs with deflate (RFC 1951), in small steps: as large as others with middle effort make it, by and large.
//!
//! What was seen lately is found by the next three bytes. A copy waits for one byte, in case a longer one begins there. Each block is written in the
//! shortest of the three ways that there are.

use crate::inflate::LENGTHS;
use alloc::{vec, vec::Vec};

/// How far back it may copy from.
const BACK: usize = 1 << 15;
const HASH: u32 = 15;
const LEAST: usize = 3;
const MOST: usize = 258;
/// Earlier places that are looked at. Files made to have thousands of them take no longer.
const LOOKS: usize = 32;
/// Long enough not to look for a longer one.
const GOOD: usize = 64;
/// Letters and copies of a block, and the bytes they stand for: a block that isn't packed has at most 65535.
const MARKS: usize = 1 << 14;
const RAW: usize = 60_000;

/// The codes for lengths, in the order in which a block has them.
pub(crate) const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Bits, the lowest first.
#[derive(Default)]
struct Bits {
    held: u64,
    count: u32,
    out: Vec<u8>,
}

impl Bits {
    /// At most 32 at once.
    fn put(&mut self, bits: u32, n: u32) {
        self.held |= (bits as u64) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    fn fill_byte(&mut self) {
        self.put(0, (8 - self.count) % 8);
    }
}

pub struct Deflate {
    /// What may be copied from, and what is still to be packed, from `at` on.
    data: Vec<u8>,
    at: usize,
    /// Place of `data[0]` in all that came; it may begin again at 0, as every place is looked at before it is believed.
    shift: u32,
    /// The last place with this sum of three bytes, and for each place the one before with the same.
    last: Vec<u32>,
    before: Vec<u32>,
    /// Where the block begins in `data`.
    from: usize,
    /// Letters, or length << 16 | distance.
    marks: Vec<u32>,
    /// A copy that waits for a longer one at the next byte: length and distance.
    waits: Option<(usize, usize)>,
    bits: Bits,
}

impl Default for Deflate {
    fn default() -> Self {
        Self::new()
    }
}

impl Deflate {
    pub fn new() -> Self {
        Self { data: Vec::new(), at: 0, shift: 0, last: vec![0; 1 << HASH], before: vec![0; BACK], from: 0, marks: Vec::new(), waits: None, bits: Bits::default() }
    }

    /// Takes these bytes, and gives what is packed by now: often nothing.
    pub fn add(&mut self, data: &[u8]) -> Vec<u8> {
        self.data.extend_from_slice(data);
        self.run(MOST + LEAST);
        core::mem::take(&mut self.bits.out)
    }

    /// The rest.
    pub fn finish(mut self) -> Vec<u8> {
        self.run(0);
        self.block(true);
        self.bits.fill_byte();
        self.bits.out
    }

    /// Packs until only `keep` bytes are left.
    fn run(&mut self, keep: usize) {
        while self.at + keep < self.data.len() {
            let (len, back) = self.find();
            match self.waits.take() {
                // It begins one byte before this place.
                Some((l, b)) if l >= len => self.copy(l, b),
                waited => {
                    if waited.is_some() {
                        self.marks.push(self.data[self.at - 1] as u32);
                    }
                    self.note();
                    if len >= GOOD {
                        self.at += 1;
                        self.copy(len, back);
                    } else {
                        if len >= LEAST {
                            self.waits = Some((len, back));
                        } else {
                            self.marks.push(self.data[self.at] as u32);
                        }
                        self.at += 1;
                    }
                }
            }
            if self.waits.is_none() && (self.marks.len() >= MARKS || self.at - self.from >= RAW) {
                self.block(false);
            }
        }
        if self.from > 2 * BACK {
            let old = self.from - BACK;
            self.data.drain(..old);
            (self.at, self.from, self.shift) = (self.at - old, self.from - old, self.shift.wrapping_add(old as u32));
        }
    }

    /// A copy that began one byte before `at`.
    fn copy(&mut self, len: usize, back: usize) {
        self.marks.push((len << 16 | back) as u32);
        for _ in 1..len {
            self.note();
            self.at += 1;
        }
    }

    fn sum(&self) -> Option<usize> {
        let b = self.data.get(self.at..self.at + LEAST)?;
        Some(((b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16).wrapping_mul(0x9E37_79B1) >> (32 - HASH)) as usize)
    }

    fn note(&mut self) {
        let Some(sum) = self.sum() else { return };
        let place = self.shift.wrapping_add(self.at as u32);
        self.before[place as usize % BACK] = core::mem::replace(&mut self.last[sum], place);
    }

    /// The longest copy that could begin here: its length, and how far back it is.
    fn find(&self) -> (usize, usize) {
        let Some(sum) = self.sum() else { return (0, 0) };
        let place = self.shift.wrapping_add(self.at as u32);
        let here = &self.data[self.at..self.data.len().min(self.at + MOST)];
        let (mut best, mut far, mut next, mut least) = (LEAST - 1, 0, self.last[sum], 0);
        for _ in 0..LOOKS {
            let back = place.wrapping_sub(next) as usize;
            // Those before are further away each time, or they are left from long ago.
            if back <= least || back > BACK || back > self.at {
                break;
            }
            least = back;
            let there = &self.data[self.at - back..];
            if best < here.len() && there[best] == here[best] {
                let len = here.iter().zip(there).take_while(|(a, b)| a == b).count();
                // Three bytes from far away cost more than three letters.
                if len > best && (len > LEAST || back <= 4096) {
                    (best, far) = (len, back);
                    if len >= GOOD || len == here.len() {
                        break;
                    }
                }
            }
            next = self.before[next as usize % BACK];
        }
        if far == 0 { (0, 0) } else { (best, far) }
    }

    fn block(&mut self, last: bool) {
        let marks = core::mem::take(&mut self.marks);
        let (mut letters, mut backs) = ([0u32; 286], [0u32; 30]);
        letters[256] = 1;
        // Bits that belong to lengths and distances: the same in both ways.
        let mut more = 0;
        for &mark in &marks {
            match mark >> 16 {
                0 => letters[mark as usize] += 1,
                len => {
                    let ((l, _, a), (d, _, b)) = (length(len), distance(mark & 0xFFFF));
                    letters[257 + l] += 1;
                    backs[d] += 1;
                    more += a + b;
                }
            }
        }
        let (mut letter_lens, mut back_lens) = ([0u8; 286], [0u8; 30]);
        lengths(&letters, 15, &mut letter_lens);
        lengths(&backs, 15, &mut back_lens);
        let cost = |counts: &[u32], lens: &[u8]| counts.iter().zip(lens).map(|(n, l)| n * *l as u32).sum::<u32>();
        let table = Table::of(&letter_lens, &back_lens);
        let own = table.bits + cost(&letters, &letter_lens) + cost(&backs, &back_lens);
        let known: [u8; 288] = core::array::from_fn(|i| match i {
            144..256 => 9,
            256..280 => 7,
            _ => 8,
        });
        let fixed = cost(&letters, &known) + cost(&backs, &[5; 30]);
        let raw = &self.data[self.from..self.at];
        self.bits.put(last as u32, 1);
        if raw.len() as u32 * 8 + 40 < more + own.min(fixed) {
            self.bits.put(0, 2);
            self.bits.fill_byte();
            self.bits.put(raw.len() as u32 | !(raw.len() as u32) << 16, 32);
            self.bits.out.extend_from_slice(raw);
        } else {
            let (l, b) = if own < fixed {
                self.bits.put(2, 2);
                table.write(&mut self.bits);
                (&letter_lens[..], &back_lens[..])
            } else {
                self.bits.put(1, 2);
                (&known[..], &[5; 30][..])
            };
            let (letter_codes, back_codes) = (codes::<288>(l), codes::<30>(b));
            for mark in marks.into_iter().chain([256]) {
                let len = mark >> 16;
                let symbol = if len == 0 { mark as usize } else { 257 + length(len).0 };
                self.bits.put(letter_codes[symbol], l[symbol] as u32);
                if len > 0 {
                    let ((_, rest, n), (d, far, m)) = (length(len), distance(mark & 0xFFFF));
                    self.bits.put(rest, n);
                    self.bits.put(back_codes[d], b[d] as u32);
                    self.bits.put(far, m);
                }
            }
        }
        self.from = self.at;
    }
}

/// Its code, what is added to it, and in how many bits.
fn length(len: u32) -> (usize, u32, u32) {
    let code = LENGTHS.partition_point(|l| l.0 as u32 <= len) - 1;
    (code, len - LENGTHS[code].0 as u32, LENGTHS[code].1 as u32)
}

fn distance(back: u32) -> (usize, u32, u32) {
    let n = back - 1;
    if n < 4 {
        return (n as usize, 0, 0);
    }
    let bits = n.ilog2() - 1;
    ((2 * bits + (n >> bits)) as usize, n & ((1 << bits) - 1), bits)
}

/// The best lengths of codes for things that come so often, none longer than `most` bits. At least two get one: some programs want that.
fn lengths(counts: &[u32], most: usize, lens: &mut [u8]) {
    let mut order: Vec<(u32, usize)> = counts.iter().enumerate().filter(|c| *c.1 > 0).map(|(i, n)| (*n, i)).collect();
    let spare = (0..2).filter(|i| counts[*i] == 0);
    order.extend(spare.take(2usize.saturating_sub(order.len())).map(|i| (1, i)).collect::<Vec<_>>());
    order.sort_unstable();
    let n = order.len();
    // The two that come least become one, again and again: first the things, then what was made of them, both in order.
    let mut nodes: Vec<(u32, usize)> = order.iter().map(|o| (o.0, 0)).collect();
    let (mut thing, mut made) = (0, n);
    for new in n..2 * n - 1 {
        let mut least = || {
            let i = if thing < n && (made >= new || nodes[thing].0 <= nodes[made].0) { &mut thing } else { &mut made };
            *i += 1;
            *i - 1
        };
        let (a, b) = (least(), least());
        (nodes[a].1, nodes[b].1) = (new, new);
        nodes.push((nodes[a].0 + nodes[b].0, 0));
    }
    // How deep each lies: those above come behind.
    let mut per = [0usize; 16];
    let mut deep = vec![0usize; 2 * n - 1];
    for i in (0..2 * n - 2).rev() {
        deep[i] = deep[nodes[i].1] + 1;
        if i < n {
            per[deep[i].min(most)] += 1;
        }
    }
    // Those that were cut take more than there is: one goes down below another, until it fits.
    let mut used: usize = (1..=most).map(|l| per[l] << (most - l)).sum();
    while used > 1 << most {
        per[most] -= 1;
        if let Some(l) = (1..most).rev().find(|l| per[*l] > 0) {
            per[l] -= 1;
            per[l + 1] += 2;
        }
        used -= 1;
    }
    let mut things = order.iter();
    for l in (1..=most).rev() {
        things.by_ref().take(per[l]).for_each(|t| lens[t.1] = l as u8);
    }
}

/// The codes that belong to the lengths, turned round as they are written.
fn codes<const N: usize>(lens: &[u8]) -> [u32; N] {
    let mut next = [0u32; 17];
    for l in 1..16 {
        next[l + 1] = (next[l] + lens.iter().filter(|n| **n as usize == l).count() as u32) << 1;
    }
    let mut all = [0; N];
    for (code, &l) in all.iter_mut().zip(lens).filter(|(_, l)| **l > 0) {
        *code = next[l as usize].reverse_bits() >> (32 - l as u32);
        next[l as usize] += 1;
    }
    all
}

/// The lengths of a block's codes, as they stand in front of it.
struct Table {
    letters: usize,
    backs: usize,
    /// Each with what is added to it, and in how many bits.
    parts: Vec<(usize, u32, u32)>,
    lens: [u8; 19],
    count: usize,
    bits: u32,
}

impl Table {
    fn of(letters: &[u8], backs: &[u8]) -> Self {
        let used = |all: &[u8], least: usize| all.iter().rposition(|l| *l > 0).map_or(least, |i| least.max(i + 1));
        let (l, b) = (used(letters, 257), used(backs, 1));
        let all: Vec<u8> = letters[..l].iter().chain(&backs[..b]).copied().collect();
        let mut parts = Vec::new();
        let mut at = 0;
        while at < all.len() {
            let value = all[at];
            let mut run = all[at..].iter().take_while(|v| **v == value).count();
            at += run;
            if value > 0 {
                parts.push((value as usize, 0, 0));
                run -= 1;
            }
            while run > 0 {
                let n = match run {
                    0..3 => 1,
                    _ if value > 0 => run.min(6),
                    _ => run.min(138),
                };
                parts.push(match n {
                    1 => (value as usize, 0, 0),
                    _ if value > 0 => (16, n as u32 - 3, 2),
                    3..11 => (17, n as u32 - 3, 3),
                    _ => (18, n as u32 - 11, 7),
                });
                run -= n;
            }
        }
        let mut counts = [0; 19];
        parts.iter().for_each(|p| counts[p.0] += 1);
        let mut lens = [0; 19];
        lengths(&counts, 7, &mut lens);
        let count = ORDER.iter().rposition(|i| lens[*i] > 0).map_or(4, |i| (i + 1).max(4));
        let bits = 14 + 3 * count as u32 + parts.iter().map(|p| lens[p.0] as u32 + p.2).sum::<u32>();
        Self { letters: l, backs: b, parts, lens, count, bits }
    }

    fn write(&self, to: &mut Bits) {
        to.put(self.letters as u32 - 257, 5);
        to.put(self.backs as u32 - 1, 5);
        to.put(self.count as u32 - 4, 4);
        ORDER[..self.count].iter().for_each(|i| to.put(self.lens[*i] as u32, 3));
        let codes = codes::<19>(&self.lens);
        for &(symbol, more, n) in &self.parts {
            to.put(codes[symbol], self.lens[symbol] as u32);
            to.put(more, n);
        }
    }
}
