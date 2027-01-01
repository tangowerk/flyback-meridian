//! Tapes: TAP and TZX as a row of blocks, and the recorder that makes of them how long the line stays high or low.
//!
//! As the description of TZX 1.20 has it. What is in a file is looked at once, when it is read: everything that is played later lies within.

use alloc::{format, string::{String, ToString}, sync::Arc, vec::Vec};
use core::ops::Range;

use flyback_zip::inflate::{Inflate, Source};

use crate::Model;
use crate::state::{Keep, Keeper, kept};

/// Clocks in a thousandth of a second, for a tape: those of a 48K whatever plays it.
const MS: u32 = 3_500;
/// The times of the ROM's own routine: pilot, both halves of the edge that ends it, and half a wave of a 0 and of a 1.
const PILOT: u16 = 2168;
const SYNC: [u16; 2] = [667, 735];
const BITS: [u16; 2] = [855, 1710];
/// Most bytes of a recording that is unpacked, and most blocks: a tape for an hour and a half has less.
const MOST: usize = 16 << 20;
const BLOCKS: usize = 20_000;
/// So many blocks in a row that play nothing are a loop without an end.
const IDLE: usize = 4 * BLOCKS;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Block {
    Data { pilot: u16, pilots: u16, sync: [u16; 2], bits: [u16; 2], last: u8, pause: u16, data: Range<usize> },
    Tone { half: u16, count: u16 },
    /// Numbers of two bytes, each of them how long half a wave takes.
    Halves(Range<usize>),
    /// A bit for each sample.
    Direct { ticks: u16, last: u8, pause: u16, data: Range<usize> },
    /// Samples until it turns: a byte, or a 0 and four bytes.
    Runs { rate: u32, pause: u16, data: Range<usize> },
    General(General),
    Pause(u16),
    /// Until somebody starts it again; `only48`: only on a 48K.
    Stop { only48: bool },
    Level(bool),
    Loop(u16),
    Again,
    /// To this block.
    Jump(usize),
    Call(Vec<usize>),
    Return,
}

/// A block whose waves are in two tables of its own, for what comes before the data and for these.
#[derive(Clone, Debug, PartialEq, Eq)]
struct General {
    pause: u16,
    heads: Table,
    /// How often which of them comes: three bytes each.
    row: Range<usize>,
    bits: Table,
    count: u32,
    data: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Table {
    at: usize,
    /// Halves of a wave in each, and how many there are.
    halves: usize,
    all: usize,
}

impl Table {
    fn size(&self) -> usize {
        (2 * self.halves + 1) * self.all
    }

    /// How many bits say which one.
    fn bits(&self) -> u32 {
        self.all.max(1).next_power_of_two().trailing_zeros()
    }
}

/// How the tape stands, and what it is doing there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub block: u32,
    /// Which part of the block.
    part: u8,
    /// Within it.
    count: u32,
    half: u32,
    /// What the next half of a wave is.
    level: bool,
    /// The block behind the beginning of a loop, and how often it comes again; the block that has called, and which of its calls it was.
    begin: u32,
    again: u16,
    caller: u32,
    call: u32,
    calls: bool,
}
kept!(Place { block part count half level begin again caller call calls });

/// What the recorder says: the line is like this, for so long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wave {
    pub level: bool,
    pub clocks: u32,
}

#[derive(Clone)]
pub struct Tape {
    data: Arc<[u8]>,
    blocks: Arc<[Block]>,
    pub at: Place,
    /// A 128 is named as the one it was made for.
    pub wants: Option<Model>,
}

impl Keep for Tape {
    fn keep(&mut self, k: &mut Keeper) {
        self.at.keep(k);
    }
}

struct Reader<'a> {
    file: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<Range<usize>> {
        let range = self.at..self.at.checked_add(n).filter(|end| *end <= self.file.len())?;
        self.at = range.end;
        Some(range)
    }

    fn number(&mut self, bytes: usize) -> Option<u32> {
        let range = self.take(bytes)?;
        Some(self.file[range].iter().rev().fold(0, |all, b| all << 8 | *b as u32))
    }

    fn word(&mut self) -> Option<u16> {
        self.number(2).map(|n| n as u16)
    }
}

fn standard(data: Range<usize>, flag: u8, pause: u16) -> Block {
    Block::Data { pilot: PILOT, pilots: if flag < 128 { 8063 } else { 3223 }, sync: SYNC, bits: BITS, last: 8, pause, data }
}

const SIGN: &[u8] = b"ZXTape!\x1A";

/// Whether this is a tape for sure, whatever its name: in collections some have the ending of a snapshot. A TAP begins with the head of a program, whose sum is right.
pub fn is_one(file: &[u8]) -> bool {
    file.starts_with(SIGN) || file.starts_with(&[19, 0, 0]) && file.get(2..21).is_some_and(|head| head.iter().fold(0, |all, b| all ^ b) == 0)
}

impl Tape {
    /// Of a file, whichever of the two it is.
    pub fn new(file: &[u8]) -> Result<Self, String> {
        if file.starts_with(SIGN) { Self::tzx(file) } else { Self::tap(file) }
    }

    fn of(data: Arc<[u8]>, blocks: Vec<Block>, wants: Option<Model>) -> Result<Self, String> {
        let plays = |b: &Block| matches!(b, Block::Data { .. } | Block::Tone { .. } | Block::Halves(_) | Block::Direct { .. } | Block::Runs { .. } | Block::General(_));
        if !blocks.iter().any(plays) {
            return Err("there is nothing on this tape".to_string());
        }
        Ok(Self { data, blocks: blocks.into(), at: Place::default(), wants })
    }

    fn tap(file: &[u8]) -> Result<Self, String> {
        let (mut r, mut blocks) = (Reader { file, at: 0 }, Vec::new());
        while r.at < file.len() && blocks.len() < BLOCKS {
            // The last one may be cut off: what there is of it is played, and the ROM says what is wrong.
            let Some(size) = r.word() else { break };
            if blocks.is_empty() && size as usize > file.len() - r.at {
                return Err("this is no tape of a ZX Spectrum".to_string());
            }
            let data = r.take((size as usize).min(file.len() - r.at)).unwrap_or_default();
            if let Some(flag) = file[data.clone()].first() {
                blocks.push(standard(data, *flag, 1000));
            }
        }
        Self::of(file.into(), blocks, None)
    }

    fn tzx(file: &[u8]) -> Result<Self, String> {
        let mut data = Vec::from(file);
        let (mut r, mut blocks, mut wants) = (Reader { file, at: SIGN.len() + 2 }, Vec::new(), None);
        // Blocks are counted with those that nothing is made of.
        while r.at < file.len() && blocks.len() < BLOCKS {
            match Self::block(&mut r, blocks.len(), &mut data, &mut wants) {
                Ok(Some(block)) => blocks.push(block),
                // The end is missing, and with it what would have come then.
                Ok(None) => break,
                Err(why) => return Err(why),
            }
        }
        let count = blocks.len();
        for block in &mut blocks {
            match block {
                Block::Jump(to) => *to = (*to).min(count),
                Block::Call(all) => all.retain(|to| *to < count),
                _ => {}
            }
        }
        Self::of(data.into(), blocks, wants)
    }

    /// The next one of a TZX. `None`: it is cut off.
    fn block(r: &mut Reader, number: usize, store: &mut Vec<u8>, wants: &mut Option<Model>) -> Result<Option<Block>, String> {
        // What only says something.
        const NOTHING: Block = Block::Pause(0);
        let Some(id) = r.number(1) else { return Ok(None) };
        let to = |by: u16| (number as i64 + by as i16 as i64).max(0) as usize;
        let mut read = || -> Option<Result<Block, String>> {
            Some(Ok(match id {
                0x10 => {
                    let (pause, size) = (r.word()?, r.number(2)?);
                    let data = r.take(size as usize)?;
                    let flag = r.file.get(data.start).filter(|_| size > 0).copied().unwrap_or(0xFF);
                    standard(data, flag, pause)
                }
                0x11 => {
                    let [pilot, one, other, zero, set, pilots] = [r.word()?, r.word()?, r.word()?, r.word()?, r.word()?, r.word()?];
                    let (last, pause, size) = (r.number(1)? as u8, r.word()?, r.number(3)?);
                    Block::Data { pilot, pilots, sync: [one, other], bits: [zero, set], last, pause, data: r.take(size as usize)? }
                }
                0x12 => Block::Tone { half: r.word()?, count: r.word()? },
                0x13 => {
                    let count = r.number(1)? as usize;
                    Block::Halves(r.take(2 * count)?)
                }
                0x14 => {
                    let bits = [r.word()?, r.word()?];
                    let (last, pause, size) = (r.number(1)? as u8, r.word()?, r.number(3)?);
                    Block::Data { pilot: 0, pilots: 0, sync: [0; 2], bits, last, pause, data: r.take(size as usize)? }
                }
                0x15 => {
                    let (ticks, pause, last, size) = (r.word()?, r.word()?, r.number(1)? as u8, r.number(3)?);
                    Block::Direct { ticks: ticks.max(1), last, pause, data: r.take(size as usize)? }
                }
                0x18 => {
                    let size = r.number(4)? as usize;
                    let end = r.at.checked_add(size)?;
                    let (pause, rate, kind, _) = (r.word()?, r.number(3)?, r.number(1)?, r.number(4)?);
                    let data = r.take(end.checked_sub(r.at)?)?;
                    match kind {
                        _ if rate == 0 => NOTHING,
                        2 => match unpacked(&r.file[data]) {
                            Some(all) if store.len() + all.len() <= MOST => {
                                let from = store.len();
                                store.extend(all);
                                Block::Runs { rate, pause, data: from..store.len() }
                            }
                            _ => return Some(Err("a recording on this tape is damaged".to_string())),
                        },
                        _ => Block::Runs { rate, pause, data },
                    }
                }
                0x19 => {
                    let size = r.number(4)? as usize;
                    let whole = r.at..r.at.checked_add(size)?;
                    let (pause, heads, head_halves, head_kinds) = (r.word()?, r.number(4)?, r.number(1)?, r.number(1)?);
                    let (count, bit_halves, bit_kinds) = (r.number(4)?, r.number(1)?, r.number(1)?);
                    let kinds = |n: u32| if n == 0 { 256 } else { n as usize };
                    let table = |r: &mut Reader, used: u32, halves: u32, all: u32| -> Option<Table> {
                        let mut table = Table { at: r.at, halves: halves as usize, all: if used == 0 { 0 } else { kinds(all) } };
                        table.at = r.take(table.size())?.start;
                        Some(table)
                    };
                    let heads_of = table(r, heads, head_halves, head_kinds)?;
                    let row = r.take((heads as usize).checked_mul(3)?)?;
                    let bits = table(r, count, bit_halves, bit_kinds)?;
                    let data = r.take((count as u64 * bits.bits() as u64).div_ceil(8) as usize)?;
                    r.at = whole.start;
                    r.take(whole.len())?;
                    Block::General(General { pause, heads: heads_of, row, bits, count, data })
                }
                0x20 => match r.word()? {
                    0 => Block::Stop { only48: false },
                    ms => Block::Pause(ms),
                },
                0x23 => Block::Jump(to(r.word()?)),
                0x24 => Block::Loop(r.word()?),
                0x25 => Block::Again,
                0x26 => {
                    let count = r.word()?;
                    Block::Call((0..count).map(|_| r.word().map(to)).collect::<Option<_>>()?)
                }
                0x27 => Block::Return,
                0x2A => {
                    r.number(4)?;
                    Block::Stop { only48: true }
                }
                0x2B => {
                    let size = r.number(4)? as usize;
                    let data = r.take(size)?;
                    Block::Level(r.file[data].first().is_some_and(|b| *b != 0))
                }
                // Which machines it is for: 3 bytes each, and the first kind are whole machines.
                0x33 => {
                    let count = r.number(1)? as usize;
                    let data = r.take(3 * count)?;
                    let all = r.file[data].as_chunks::<3>().0;
                    let has = |how: u8| all.iter().any(|[kind, which, says]| *kind == 0 && matches!(which, 3 | 4 | 5 | 0x0E) && *says == how);
                    if has(1) || has(0) && all.iter().any(|[kind, which, says]| *kind == 0 && *which == 1 && *says == 3) {
                        *wants = Some(Model::K128);
                    } else if has(3) {
                        *wants = Some(Model::K48);
                    }
                    NOTHING
                }
                // Names, texts and the like: only how long they are matters.
                _ => {
                    let size = match id {
                        0x21 | 0x30 => r.number(1)?,
                        0x22 => 0,
                        0x28 | 0x32 => r.number(2)?,
                        0x31 => r.number(2)? >> 8,
                        0x34 => 8,
                        0x35 => {
                            r.take(16)?;
                            r.number(4)?
                        }
                        0x40 => r.number(4)? >> 8,
                        0x5A => 9,
                        // All that came later begin with their length.
                        _ => r.number(4)?,
                    };
                    r.take(size as usize)?;
                    NOTHING
                }
            }))
        };
        read().transpose()
    }

    pub fn blocks(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_over(&self) -> bool {
        self.at.block as usize >= self.blocks.len()
    }

    /// Back to its beginning.
    pub fn rewind(&mut self) {
        self.at = Place::default();
    }

    /// Anybody may have written the place: one that isn't on this tape is its end.
    pub fn check(&self) -> bool {
        let Place { block, half, begin, caller, .. } = self.at;
        let on_it = |n: u32| n as usize <= self.blocks.len();
        on_it(block) && on_it(begin) && on_it(caller) && half <= 1 << 16
    }

    fn go(&mut self, to: usize) {
        (self.at.block, self.at.part, self.at.count, self.at.half) = (to.min(self.blocks.len()) as u32, 0, 0, 0);
    }

    fn next_block(&mut self) {
        self.go(self.at.block as usize + 1);
    }

    /// Blocks that play nothing are done. False: here it stops.
    fn arrive(&mut self, model: Model) -> bool {
        let blocks = self.blocks.clone();
        for _ in 0..IDLE {
            let now = self.at.block as usize;
            let Some(block) = blocks.get(now) else { return false };
            match block {
                Block::Pause(0) => self.next_block(),
                Block::Stop { only48 } => {
                    self.next_block();
                    if !*only48 || model == Model::K48 {
                        return false;
                    }
                }
                Block::Level(level) => {
                    self.at.level = *level;
                    self.next_block();
                }
                Block::Loop(count) => {
                    (self.at.begin, self.at.again) = (now as u32 + 1, count.saturating_sub(1));
                    self.next_block();
                }
                Block::Again if self.at.again > 0 => {
                    self.at.again -= 1;
                    self.go(self.at.begin as usize);
                }
                Block::Jump(to) if *to != now => self.go(*to),
                Block::Jump(_) => {
                    self.go(blocks.len());
                    return false;
                }
                Block::Call(all) => match all.first() {
                    Some(to) => {
                        (self.at.caller, self.at.call, self.at.calls) = (now as u32, 0, true);
                        self.go(*to);
                    }
                    None => self.next_block(),
                },
                Block::Return if self.at.calls => {
                    self.at.call += 1;
                    let next = if let Some(Block::Call(all)) = blocks.get(self.at.caller as usize) { all.get(self.at.call as usize) } else { None };
                    if let Some(to) = next {
                        self.go(*to);
                    } else {
                        self.at.calls = false;
                        self.go(self.at.caller as usize + 1);
                    }
                }
                Block::Again | Block::Return => self.next_block(),
                _ => return true,
            }
        }
        self.go(blocks.len());
        false
    }

    /// The bytes of the next block, if it is one as the ROM writes them and nothing of it was played yet: the tape is behind it then.
    pub fn whole_block(&mut self, model: Model) -> Option<&[u8]> {
        if self.at.part > 0 || self.at.count > 0 || self.at.half > 0 {
            return None;
        }
        // Silence before it needs nobody to hear it. A stop was reached by whoever asks for more.
        for _ in 0..IDLE {
            if !self.arrive(model) && self.is_over() {
                return None;
            }
            match self.blocks.get(self.at.block as usize)? {
                Block::Pause(_) => self.next_block(),
                Block::Stop { .. } => {}
                _ => break,
            }
        }
        let blocks = self.blocks.clone();
        let Block::Data { pilot, pilots, bits, last: 8, data, .. } = blocks.get(self.at.block as usize)? else { return None };
        let near = |is: u16, want: u16| is.abs_diff(want) <= want / 8;
        if *pilots < 256 || !near(*pilot, PILOT) || !near(bits[0], BITS[0]) || !near(bits[1], BITS[1]) {
            return None;
        }
        self.next_block();
        self.data.get(data.clone())
    }

    /// Half a wave, and the next one will be the other half.
    fn half(&mut self, clocks: u32) -> Option<Wave> {
        let level = self.at.level;
        self.at.level = !level;
        Some(Wave { level, clocks })
    }

    fn part(&mut self, n: u8) {
        (self.at.part, self.at.count, self.at.half) = (n, 0, 0);
    }

    /// What is on the line next. `None`: the tape has stopped, at its end or because it says so.
    pub fn wave(&mut self, model: Model) -> Option<Wave> {
        const PAUSES: u8 = 100;
        let blocks = self.blocks.clone();
        for _ in 0..IDLE {
            if self.at.part == 0 && !self.arrive(model) {
                return None;
            }
            let block = blocks.get(self.at.block as usize)?;
            if self.at.part >= PAUSES {
                // The last half of a wave needs an end, which a real one is given after a moment of silence; then it is low.
                let ms = match block {
                    Block::Data { pause, .. } | Block::Direct { pause, .. } | Block::Runs { pause, .. } | Block::General(General { pause, .. }) | Block::Pause(pause) => *pause as u32,
                    _ => 0,
                };
                if ms > 0 && self.at.part == PAUSES {
                    self.part(PAUSES + 1);
                    return Some(Wave { level: self.at.level, clocks: MS });
                }
                self.next_block();
                if ms > 1 {
                    self.at.level = false;
                    return Some(Wave { level: false, clocks: (ms - 1) * MS });
                }
                continue;
            }
            let wave = self.play(block);
            if wave.is_some() {
                return wave;
            }
            if self.at.part == 0 {
                self.part(PAUSES);
            }
        }
        None
    }

    /// The next of a block. `None`: this part of it is over, and if the next one is 0, all of it.
    fn play(&mut self, block: &Block) -> Option<Wave> {
        let data = self.data.clone();
        let count = self.at.count;
        match block {
            Block::Tone { half, count: all } => {
                self.at.part = 1;
                if count < *all as u32 {
                    self.at.count += 1;
                    return self.half(*half as u32);
                }
            }
            Block::Halves(range) => {
                self.at.part = 1;
                if let Some([low, high]) = data[range.clone()].as_chunks::<2>().0.get(count as usize) {
                    self.at.count += 1;
                    return self.half(u16::from_le_bytes([*low, *high]) as u32);
                }
            }
            Block::Data { pilot, pilots, sync, bits, last, data: range, .. } => match self.at.part {
                0 => {
                    self.part(1);
                    return self.play(block);
                }
                1 => {
                    if count < *pilots as u32 {
                        self.at.count += 1;
                        return self.half(*pilot as u32);
                    }
                    self.part(2);
                    return self.play(block);
                }
                2 => {
                    self.at.count += 1;
                    match sync.get(count as usize) {
                        Some(0) => return self.play(block),
                        Some(half) => return self.half(*half as u32),
                        None => self.part(3),
                    }
                    return self.play(block);
                }
                _ => {
                    if count < bits_of(range, *last) {
                        let bit = data[range.start + (count >> 3) as usize] >> (7 - (count & 7)) & 1;
                        (self.at.half, self.at.count) = if self.at.half == 0 { (1, count) } else { (0, count + 1) };
                        return self.half(bits[bit as usize] as u32);
                    }
                }
            },
            Block::Direct { ticks, last, data: range, .. } => {
                self.at.part = 1;
                let all = bits_of(range, *last);
                if count < all {
                    let bit = |n: u32| data[range.start + (n >> 3) as usize] >> (7 - (n & 7)) & 1 != 0;
                    let level = bit(count);
                    let same = (count..all.min(count + 4096)).take_while(|n| bit(*n) == level).count() as u32;
                    self.at.count += same;
                    self.at.level = level;
                    return Some(Wave { level, clocks: same * *ticks as u32 });
                }
            }
            Block::Runs { rate, data: range, .. } => {
                self.at.part = 1;
                let all = &data[range.clone()];
                if let Some(first) = all.get(count as usize) {
                    let long = all.get(count as usize + 1..).and_then(|rest| rest.first_chunk::<4>());
                    let (samples, bytes) = match (first, long) {
                        (0, Some(long)) => (u32::from_le_bytes(*long), 5),
                        // Cut off in the middle of a number.
                        (0, None) => (0, all.len() as u32),
                        (n, _) => (*n as u32, 1),
                    };
                    self.at.count += bytes;
                    // What is less than a clock goes on to the next one, of 65536 parts.
                    let parts = ((samples as u64 * 3_500_000) << 16) / *rate as u64 + self.at.half as u64;
                    self.at.half = (parts & 0xFFFF) as u32;
                    return self.half((parts >> 16).min(1 << 30) as u32);
                }
                // The level stays as it was last.
                self.at.level = !self.at.level;
            }
            Block::General(g) => return self.general(g, &data),
            _ => self.at.part = 1,
        }
        self.at.part = 0;
        None
    }

    fn general(&mut self, g: &General, data: &[u8]) -> Option<Wave> {
        if self.at.part == 0 {
            self.part(1);
        }
        loop {
            let (table, symbol) = if self.at.part == 1 {
                // `count` has the place in the row above, and how often it was done below.
                let Some([symbol, low, high]) = data[g.row.clone()].as_chunks::<3>().0.get((self.at.count >> 16) as usize) else {
                    self.part(2);
                    continue;
                };
                if self.at.count & 0xFFFF >= u16::from_le_bytes([*low, *high]) as u32 {
                    self.at.count = ((self.at.count >> 16) + 1) << 16;
                    continue;
                }
                (&g.heads, *symbol as usize)
            } else {
                if self.at.count >= g.count {
                    self.part(0);
                    return None;
                }
                let bits = g.bits.bits();
                let from = self.at.count as u64 * bits as u64;
                let symbol = (from..from + bits as u64).fold(0, |all, n| all << 1 | (data[g.data.start + (n >> 3) as usize] >> (7 - (n & 7)) & 1) as usize);
                (&g.bits, symbol)
            };
            let halves = if symbol < table.all { &data[table.at + symbol * (2 * table.halves + 1)..][..2 * table.halves + 1] } else { &[0][..] };
            let clocks = halves[1..].as_chunks::<2>().0.get(self.at.half as usize).map_or(0, |h| u16::from_le_bytes(*h));
            if clocks == 0 {
                (self.at.half, self.at.count) = (0, self.at.count + 1);
                continue;
            }
            if self.at.half == 0 {
                match halves[0] & 3 {
                    0 => {}
                    // No edge: as it was.
                    1 => self.at.level = !self.at.level,
                    n => self.at.level = n == 3,
                }
            }
            self.at.half += 1;
            return self.half(clocks as u32);
        }
    }

    /// For people.
    pub fn told(&self) -> String {
        format!("{} of {}", (self.at.block as usize + 1).min(self.blocks.len()), self.blocks.len())
    }
}

/// The last byte may not be used up.
fn bits_of(range: &Range<usize>, last: u8) -> u32 {
    (range.len() as u32 * 8).saturating_sub(8 - if (1..8).contains(&last) { last as u32 } else { 8 })
}

/// What zlib has packed, with its two bytes in front.
fn unpacked(data: &[u8]) -> Option<Vec<u8>> {
    let (mut inflate, mut out, mut source) = (Inflate::new(), Vec::new(), Source { data, at: 0, end: data.len() });
    while let Some(piece) = inflate.more(4096, &mut source).ok()? {
        out.extend_from_slice(piece);
        if out.len() > MOST {
            return None;
        }
    }
    Some(out)
}
