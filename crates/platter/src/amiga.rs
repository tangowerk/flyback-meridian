//! The hard disks of an Amiga: the table of their partitions (a RigidDiskBlock, and a block for each partition, one leading to the next), and empty volumes with
//! the old file system or the fast one.
//!
//! Also here one block decides: a new partition is whole before the block that leads to it is written, and one that is made new has no name until all is there.

use crate::{BLOCK, Block, Medium, Res, big, block, change::Step, put, read, table::{Part, Table}, words};
use alloc::{format, string::String, vec, vec::Vec};

/// Blocks that are looked at for the table.
const FIRST: u64 = 16;
const PARTITIONS: usize = 32;
/// Blocks of one list, and of all: those of a file system in the table may be many.
const CHAIN: usize = 4096;
const NONE: u32 = u32::MAX;
/// How the tables made here count: 32 blocks a track, as images without a table have them, and two heads, so that the largest image has fewer than 65536 cylinders.
const TRACK: u32 = 32;
const HEADS: u32 = 2;
/// Cylinders that belong to the table.
const LOW: u32 = 2;
/// What a volume has before its first block: room for a program that starts it.
const RESERVED: u64 = 2;
/// Blocks of the smallest volume, and of the largest: a place is counted in bytes, with 32 bits.
const LEAST: u64 = 256;
const MOST: u64 = (1 << 32) / 512 - 1;
/// Maps that the root folder itself knows, and how many blocks one of them is for.
const MAPS: usize = 25;
const PER_MAP: u64 = 127 * 32;
/// Days from 1970 to 1978, where its time begins.
const EPOCH: u64 = 2922;
const LONGEST: usize = 30;

/// A partition as the table has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    at: u32,
    /// What the Amiga calls it: `DH0`.
    pub name: String,
    pub from: u64,
    pub len: u64,
    /// Blocks of 512 bytes in one of its own, and how many of those come before its contents.
    pub each: u64,
    pub reserved: u64,
    pub kind: u32,
    pub starts: bool,
    block: Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rigid {
    at: u32,
    head: Block,
    /// In the order of their list.
    pub parts: Vec<Entry>,
    /// Where partitions may be.
    pub room: (u64, u64),
    pub cylinder: u64,
    /// Its list ends where it shouldn't: there may be more of them.
    pub is_broken: bool,
}

fn set(b: &mut [u8], i: usize, value: u32) {
    put(b, i * 4, &value.to_be_bytes());
}

/// All numbers of a block together are 0.
pub(crate) fn is_right(b: &[u8]) -> bool {
    b.as_chunks::<4>().0.iter().fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w))) == 0
}

/// Makes them so, with the number at `i`.
fn seal(b: &mut [u8], i: usize) {
    set(b, i, 0);
    let sum = b.as_chunks::<4>().0.iter().fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w)));
    set(b, i, sum.wrapping_neg());
}

/// A list ends with any block that isn't there.
fn is_end(at: u32, blocks: u64) -> bool {
    at == NONE || at as u64 >= blocks
}

impl Entry {
    fn of(at: u32, b: Block) -> Self {
        let n = (b[36] as usize).min(31);
        // How a DosEnvec has them, each 4 bytes.
        let word = |i: usize| big(&b, 128 + i * 4) as u64;
        let (low, high, cylinder) = (word(9), word(10), word(3).saturating_mul(word(5)));
        Self {
            at, name: words(b[37..][..n].iter().map(|b| *b as char)), from: low.saturating_mul(cylinder), len: (high + 1).saturating_sub(low).saturating_mul(cylinder),
            each: (word(1) / 128 * word(4).max(1)).max(1), reserved: word(6), kind: word(16) as u32, starts: big(&b, 20) & 1 != 0, block: b,
        }
    }
}

/// `None`: there is no such table.
pub(crate) async fn table(m: &impl Medium) -> Res<Option<Rigid>> {
    let blocks = m.blocks();
    let start = read(m, 0, FIRST.min(blocks)).await?;
    let Some((at, head)) = start.as_chunks::<BLOCK>().0.iter().enumerate().find(|(_, b)| b[..4] == *b"RDSK" && is_right(&b[..])) else { return Ok(None) };
    let (mut next, mut parts, mut is_broken) = (big(head, 28), Vec::new(), false);
    while !is_end(next, blocks) {
        let b = block(m, next as u64).await?;
        if b[..4] != *b"PART" || !is_right(&b) || parts.len() == PARTITIONS {
            is_broken = true;
            break;
        }
        parts.push(Entry::of(next, b));
        next = big(&b, 16);
    }
    let cylinder = big(head, 72) as u64 * big(head, 68) as u64;
    let (low, high) = (big(head, 136) as u64, big(head, 140) as u64);
    let end = (high + 1).saturating_mul(cylinder).min(blocks);
    Ok(Some(Rigid { at: at as u32, head: *head, parts, room: (low.saturating_mul(cylinder).min(end), end), cylinder, is_broken }))
}

/// A table without partitions.
pub(crate) fn blank(blocks: u64) -> Res<Rigid> {
    let cylinder = (HEADS * TRACK) as u64;
    let all = u32::try_from(blocks / cylinder).ok().filter(|_| blocks <= MOST).ok_or("an Amiga's disk is smaller than 4 GB here")?;
    if (all as u64) < LOW as u64 + LEAST / cylinder {
        return Err("it is too small for a table of partitions".into());
    }
    let mut b = [0; BLOCK];
    put(&mut b, 0, b"RDSK");
    // The last disk of the last unit of the last target, and it has a name.
    [(1, 64), (3, 7), (4, 512), (5, 0x17)].into_iter().for_each(|(i, n)| set(&mut b, i, n));
    (6..16).for_each(|i| set(&mut b, i, NONE));
    [(16, all), (17, TRACK), (18, HEADS), (19, 1), (20, all), (24, all), (25, all), (26, 3)].into_iter().for_each(|(i, n)| set(&mut b, i, n));
    [(33, LOW * HEADS * TRACK - 1), (34, LOW), (35, all - 1), (36, HEADS * TRACK)].into_iter().for_each(|(i, n)| set(&mut b, i, n));
    put(&mut b, 160, b"FLYBACK IMAGE           1.0 ");
    seal(&mut b, 2);
    Ok(Rigid { at: 0, head: b, parts: Vec::new(), room: (LOW as u64 * cylinder, all as u64 * cylinder), cylinder, is_broken: false })
}

impl Rigid {
    /// Takes the place of whatever was there.
    pub async fn store(&self, m: &impl Medium) -> Res<()> {
        crate::wipe(m).await?;
        m.write(self.at as u64, self.head.to_vec()).await?;
        m.store().await
    }

    /// A block for a partition, where nothing of the table is: also other systems' drivers and lists of bad blocks may be there.
    async fn place(&self, m: &impl Medium) -> Res<u32> {
        let odd = || String::from("its table has something that isn't known here: it stays as it is");
        let (low, high) = (big(&self.head, 128), big(&self.head, 132).min((self.room.0.saturating_sub(1)) as u32));
        let mut taken: Vec<u32> = self.parts.iter().map(|p| p.at).collect();
        taken.push(self.at);
        // Lists, and with file systems where each has one of its own.
        let mut lists: Vec<(u32, [u8; 4])> = vec![(big(&self.head, 24), *b"BADB"), (big(&self.head, 32), *b"FSHD"), (big(&self.head, 36), *b"LSEG")];
        while let Some((mut at, kind)) = lists.pop() {
            while at != NONE {
                if at as u64 >= m.blocks() || taken.len() > CHAIN {
                    return Err(odd());
                }
                let b = block(m, at as u64).await?;
                if b[..4] != kind || !is_right(&b) {
                    return Err(odd());
                }
                taken.push(at);
                if kind == *b"FSHD" {
                    lists.push((big(&b, 72), *b"LSEG"));
                }
                at = big(&b, 16);
            }
        }
        (low.max(self.at + 1)..=high).find(|at| !taken.contains(at)).ok_or_else(|| "its table has no room for one more".into())
    }

    /// A partition that is filled already. It is the last one then.
    pub async fn add(&self, m: &impl Medium, part: &Part, kind: u8) -> Res<()> {
        let at = self.place(m).await?;
        let (track, heads) = (big(&self.head, 68), big(&self.head, 72));
        let name = (0..).map(|n| format!("DH{n}")).find(|n| !self.parts.iter().any(|p| p.name.eq_ignore_ascii_case(n))).unwrap_or_default();
        let mut b = [0; BLOCK];
        put(&mut b, 0, b"PART");
        [(1, 64), (3, 7), (4, NONE), (5, part.starts as u32)].into_iter().for_each(|(i, n)| set(&mut b, i, n));
        b[36] = name.len() as u8;
        put(&mut b, 37, name.as_bytes());
        let (low, high) = ((part.from / self.cylinder) as u32, (part.end() / self.cylinder - 1) as u32);
        // Its length, blocks of 128 numbers, heads, blocks in one, a track, those before the contents, cylinders, buffers, any memory, and how much at once and where.
        let words = [16, 128, 0, heads, 1, track, RESERVED as u32, 0, 0, low, high, 30, 0, 0x7FFF_FFFF, 0x7FFF_FFFE, 0, dos_type(kind)];
        words.into_iter().enumerate().for_each(|(i, n)| set(&mut b, 32 + i, n));
        seal(&mut b, 2);
        m.write(at as u64, b.to_vec()).await?;
        m.store().await?;
        let mut head = self.head;
        let highest = big(&head, 152).max(at);
        set(&mut head, 38, highest);
        if self.parts.is_empty() {
            set(&mut head, 7, at);
        }
        seal(&mut head, 2);
        m.write(self.at as u64, head.to_vec()).await?;
        m.store().await?;
        if let Some(last) = self.parts.last() {
            let mut b = last.block;
            set(&mut b, 4, at);
            seal(&mut b, 2);
            m.write(last.at as u64, b.to_vec()).await?;
            m.store().await?;
        }
        Ok(())
    }

    /// Whoever led to it leads to the next one.
    pub async fn remove(&self, m: &impl Medium, number: u32) -> Res<()> {
        let i = self.index(number)?;
        let (at, mut b, place) = if i == 0 { (self.at, self.head, 7) } else { (self.parts[i - 1].at, self.parts[i - 1].block, 4) };
        set(&mut b, place, big(&self.parts[i].block, 16));
        seal(&mut b, 2);
        m.write(at as u64, b.to_vec()).await?;
        m.store().await
    }

    /// What the table says about its file system.
    pub async fn say(&self, m: &impl Medium, number: u32, kind: u8) -> Res<()> {
        let p = &self.parts[self.index(number)?];
        if p.each != 1 || p.reserved != RESERVED {
            return Err("its blocks aren't the usual ones: format it on an Amiga".into());
        }
        let mut b = p.block;
        set(&mut b, 48, dos_type(kind));
        seal(&mut b, 2);
        m.write(p.at as u64, b.to_vec()).await?;
        m.store().await
    }

    fn index(&self, number: u32) -> Res<usize> {
        (number as usize).checked_sub(1).filter(|i| *i < self.parts.len()).ok_or_else(|| format!("it has no partition {number}"))
    }
}

/// Whether a volume begins with this.
pub(crate) fn is_volume(first: &[u8]) -> bool {
    first[..3] == *b"DOS" && first[3] < 8
}

/// 0: the old file system, 1: the fast one.
fn dos_type(kind: u8) -> u32 {
    u32::from_be_bytes([b'D', b'O', b'S', kind])
}

/// The name as an Amiga can have it, in its letters.
pub fn label(name: &str) -> Res<String> {
    let name = name.trim();
    let is_good = |c: char| !c.is_control() && !":/".contains(c) && u8::try_from(c).is_ok();
    if (1..=LONGEST).contains(&name.chars().count()) && name.chars().all(is_good) { Ok(name.into()) } else { Err("a name for an Amiga has up to 30 letters, without : or /".into()) }
}

fn set_name(root: &mut [u8], name: &str) {
    root[432..464].fill(0);
    let letters = name.chars().filter_map(|c| u8::try_from(c).ok()).take(LONGEST);
    root[432] = letters.zip(&mut root[433..]).map(|(c, to)| *to = c).count() as u8;
}

/// Where its root folder is: in the middle.
fn root(len: u64) -> u64 {
    (RESERVED + len - 1) / 2
}

/// As long as an image without a table counts: Flyback's Amiga and others take tracks of 32 blocks.
pub fn whole(blocks: u64) -> u64 {
    blocks / TRACK as u64 * TRACK as u64
}

/// An empty volume. `now`: seconds since 1970, as the clock on the wall shows them.
pub(crate) async fn fresh(m: &impl Medium, from: u64, len: u64, kind: u8, name: &str, now: u64, step: Step<'_>) -> Res<()> {
    fits(len)?;
    let root_at = root(len);
    let maps = (len - RESERVED).div_ceil(PER_MAP) as usize;
    let more = maps.saturating_sub(MAPS).div_ceil(127);
    let (first_map, first_more) = (root_at + 1, root_at + 1 + maps as u64);
    // What is there is none any more.
    m.write(from, vec![0; RESERVED as usize * BLOCK]).await?;
    m.store().await?;
    let taken = root_at..first_more + more as u64;
    let all = maps as u64;
    for (piece, n) in (0..all).collect::<Vec<_>>().chunks(crate::MOST as usize).zip(0..) {
        let mut data = vec![0; piece.len() * BLOCK];
        for (b, map) in data.as_chunks_mut::<BLOCK>().0.iter_mut().zip(piece) {
            let start = RESERVED + map * PER_MAP;
            for i in 0..PER_MAP.min(len - start) {
                if !taken.contains(&(start + i)) {
                    let at = 4 + i as usize / 32 * 4;
                    let word = big(b, at) | 1 << (i % 32);
                    put(b, at, &word.to_be_bytes());
                }
            }
            seal(b, 0);
        }
        m.write(from + first_map + n * crate::MOST as u64, data).await?;
        step(n * crate::MOST as u64 + piece.len() as u64, all);
    }
    for i in 0..more {
        let mut b = [0; BLOCK];
        let left = maps - MAPS - i * 127;
        (0..left.min(127)).for_each(|k| set(&mut b, k, (first_map as usize + MAPS + i * 127 + k) as u32));
        if i + 1 < more {
            set(&mut b, 127, (first_more + i as u64 + 1) as u32);
        }
        m.write(from + first_more + i as u64, b.to_vec()).await?;
    }
    let mut b = [0; BLOCK];
    [(0, 2), (3, 72), (78, NONE), (104, if more > 0 { first_more as u32 } else { 0 }), (127, 1)].into_iter().for_each(|(i, n)| set(&mut b, i, n));
    (0..maps.min(MAPS)).for_each(|i| set(&mut b, 79 + i, (first_map + i as u64) as u32));
    let (days, rest) = ((now / 86_400).saturating_sub(EPOCH) as u32, (now % 86_400) as u32);
    for at in [105, 121, 124] {
        [days, rest / 60, rest % 60 * 50].into_iter().enumerate().for_each(|(i, n)| set(&mut b, at + i, n));
    }
    set_name(&mut b, name);
    seal(&mut b, 5);
    m.write(from + root_at, b.to_vec()).await?;
    m.store().await?;
    let mut first = vec![0; BLOCK];
    set(&mut first, 0, dos_type(kind));
    m.write(from, first).await?;
    m.store().await
}

/// Whether a volume can have this length.
pub fn fits(len: u64) -> Res<()> {
    match len {
        ..LEAST => Err("it is too small: 128 KB are needed".into()),
        LEAST..=MOST => Ok(()),
        _ => Err("an Amiga's volume is smaller than 4 GB here".into()),
    }
}

/// Another name for a volume with the usual blocks.
pub(crate) async fn name(m: &impl Medium, part: &Part, name: &str) -> Res<String> {
    let name = label(name)?;
    let len = if part.number == 0 { whole(part.len) } else { part.len };
    fits(len)?;
    let at = part.from + root(len);
    let mut b = block(m, at).await?;
    if big(&b, 0) != 2 || big(&b, 508) != 1 || !is_right(&b) {
        return Err("its root folder isn't where it should be: the name stays".into());
    }
    set_name(&mut b, &name);
    seal(&mut b, 5);
    m.write(at, b.to_vec()).await?;
    m.store().await?;
    Ok(name)
}

/// As `Table` has them.
pub(crate) fn parts(r: &Rigid) -> Vec<Part> {
    r.parts.iter().zip(1..).map(|(p, number)| Part { number, from: p.from, len: p.len, kind: 0, name: p.name.clone(), starts: p.starts }).collect()
}

/// For `change`: that of this disk, if it can be changed.
pub(crate) fn of(table: &Table) -> Option<&Rigid> {
    table.rigid.as_ref()
}
