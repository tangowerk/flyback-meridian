//! exFAT: what lies where, which clusters are free, and which one follows another.
//!
//! The rules for the order of writing are those of the FAT part. In the bitmap and in the chains everything is written before an entry of a folder
//! knows of it, and given back after no entry knows of it any more. As long as something is on its way the volume says that it is "dirty". One
//! that is found like this is looked through before anything is changed there: see `check`.

use crate::card::{BLOCK, Core, Data, damaged, long, pause};
use crate::exwork::{Open, Tail};
use crate::{Device, Result};
use alloc::{boxed::Box, collections::BTreeMap, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use core::cell::{Cell, RefCell};
use luneo_beam_home::Fault;

/// Blocks of the bitmap and the table that are remembered, and how many may wait to be written.
const TABLES: usize = 64;
const WAITING: usize = 32;
const PER_TABLE: u32 = (BLOCK / 4) as u32;
/// Clusters by one block of the bitmap.
const PER_MAP: u32 = (BLOCK * 8) as u32;
const END: u32 = 0xFFFF_FFFF;
/// More clusters would need more than 31 bits, and one is for `STRAIGHT`.
const MOST_CLUSTERS: u32 = 0x7FFF_FFF0;
/// In `Found::cluster`: the clusters follow each other, and the table says nothing of them.
pub(crate) const STRAIGHT: u32 = 1 << 31;
/// In the volume's flags.
const DIRTY: u8 = 2;
const FLAGS: usize = 106;
const PERCENT: usize = 112;
/// Bytes of the table for upper and lower case.
const LONGEST_CASES: u64 = 128 << 10;

fn quad(b: &[u8], at: usize) -> u64 {
    long(b, at) as u64 | (long(b, at + 4) as u64) << 32
}

/// What there is to know of a volume before its files are used. All in blocks from its beginning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    pub serial: u32,
    pub blocks: u32,
    pub per_cluster: u32,
    /// Where the root folder begins.
    pub root: u32,
    /// Somebody was in the middle of a change.
    pub dirty: bool,
}

/// Where everything is, in blocks of the card.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub per_cluster: u32,
    table: u32,
    /// Where cluster 2 is.
    data: u32,
    pub clusters: u32,
    pub root: u32,
}

pub(crate) fn is_it(first: &Data) -> bool {
    first[3..11] == *b"EXFAT   "
}

/// Looks at the first block of a volume that has `len` blocks. `None`: it isn't exFAT. `Err`: it is, and why it can't be used.
pub fn read(first: &Data, len: u64) -> Option<core::result::Result<About, String>> {
    if !is_it(first) {
        return None;
    }
    if first[510..] != [0x55, 0xAA] {
        return Some(Err("exFAT whose first block is damaged".to_string()));
    }
    let blocks = quad(first, 72);
    Some(match shape(first, 0, len) {
        Ok(s) => Ok(About { serial: long(first, 100), blocks: blocks as u32, per_cluster: s.per_cluster, root: s.block(s.root), dirty: first[FLAGS] & DIRTY != 0 }),
        Err(why) => Err(why.to_string()),
    })
}

/// The sum over the first eleven blocks of a volume, which the twelfth one is full of. Begin with 0; block 0 comes first.
pub fn sum(sum: u32, block: &Data, index: usize) -> u32 {
    let counts = |i: usize| index != 0 || !matches!(i, 106 | 107 | 112);
    block.iter().enumerate().filter(|(i, _)| counts(*i)).fold(sum, |sum, (_, b)| sum.rotate_right(1).wrapping_add(*b as u32))
}

fn shape(b: &Data, from: u32, len: u64) -> core::result::Result<Shape, &'static str> {
    const NONSENSE: &str = "exFAT whose numbers make no sense";
    let (blocks, table, table_len, data, clusters, root) = (quad(b, 72), long(b, 80), long(b, 84), long(b, 88), long(b, 92), long(b, 96));
    let (block, cluster) = (b[108], b[109]);
    if block != 9 {
        return Err(if (10..=12).contains(&block) { "exFAT with sectors that aren't 512 bytes long: can't be read" } else { NONSENSE });
    }
    if b[110] != 1 {
        return Err("exFAT with two tables: can't be read");
    }
    if b[105] != 1 {
        return Err("exFAT of another version: can't be read");
    }
    if blocks > len {
        return Err("exFAT that says it is larger than its partition");
    }
    if from as u64 + blocks >= u32::MAX as u64 {
        return Err("exFAT larger than 2 TB: can't be read");
    }
    if cluster > 16 || clusters == 0 || clusters > MOST_CLUSTERS || table < 24 || !(2..clusters + 2).contains(&root) {
        return Err(NONSENSE);
    }
    let table_end = table as u64 + table_len as u64;
    if (table_len as u64 * PER_TABLE as u64) < clusters as u64 + 2 || table_end > data as u64 || data as u64 + ((clusters as u64) << cluster) > blocks {
        return Err(NONSENSE);
    }
    Ok(Shape { per_cluster: 1 << cluster, table: from + table, data: from + data, clusters, root })
}

impl Shape {
    pub fn cluster_size(&self) -> u64 {
        self.per_cluster as u64 * BLOCK as u64
    }

    pub fn contains(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster - 2 < self.clusters
    }

    pub fn block(&self, cluster: u32) -> u32 {
        self.data + (cluster - 2) * self.per_cluster
    }

    /// How many clusters so many bytes need. `None`: more than there are.
    pub fn count(&self, size: u64) -> Option<u32> {
        u32::try_from(size.div_ceil(self.cluster_size())).ok().filter(|n| *n <= self.clusters)
    }

    fn blocks_of_map(&self) -> u32 {
        self.clusters.div_ceil(PER_MAP)
    }
}

/// The clusters of a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chain {
    /// 0: there are none.
    pub first: u32,
    /// They follow each other.
    pub straight: bool,
    /// What the size says; the root folder has as many as its chain.
    pub count: u32,
}

struct Table {
    data: Box<Data>,
    changed: bool,
}

/// What is known of upper and lower case: letters whose upper case is another one, in order.
#[derive(Default)]
pub(crate) struct Cases(Vec<(u16, u16)>);

impl Cases {
    pub fn up(&self, letter: u16) -> u16 {
        self.0.binary_search_by_key(&letter, |(small, _)| *small).map_or(letter, |i| self.0[i].1)
    }

    /// A number in place of a whole run says how many letters stay as they are.
    fn read(bytes: &[u8]) -> Self {
        let (mut all, mut letter, mut skips) = (Vec::new(), 0u32, false);
        for unit in bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)) {
            if letter > 0xFFFF {
                break;
            }
            if core::mem::take(&mut skips) {
                letter += unit as u32;
            } else if unit == 0xFFFF && letter != 0xFFFF {
                skips = true;
            } else {
                if unit as u32 != letter {
                    all.push((letter as u16, unit));
                }
                letter += 1;
            }
        }
        Self(all)
    }

    /// For a volume whose own table is damaged.
    fn plain() -> Self {
        Self((b'a'..=b'z').map(|b| (b as u16, b.to_ascii_uppercase() as u16)).collect())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Flag {
    #[default]
    Clean,
    /// By us.
    Marked,
    /// By somebody who didn't come to an end.
    Found,
    /// It isn't safe to change anything.
    Bad,
}

/// What is known of an exFAT volume.
#[derive(Default)]
pub(crate) struct State {
    shape: Cell<Option<Shape>>,
    /// Where the bitmap is: first blocks and how many follow each other.
    map: RefCell<Vec<(u32, u32)>>,
    pub cases: RefCell<Rc<Cases>>,
    tables: RefCell<BTreeMap<u32, Table>>,
    next: Cell<u32>,
    /// Blocks of the bitmap that are counted, and how many clusters are free there; and how many more since the operation began.
    counted: Cell<(u32, u32)>,
    counted_now: Cell<i64>,
    flag: Cell<Flag>,
    /// Files whose last part was never written, by their first cluster: how much of them was.
    pub partial: RefCell<BTreeMap<u32, u64>>,
    pub tail: RefCell<Option<Tail>>,
    pub open: RefCell<Vec<Open>>,
    /// Clusters of the bitmap and the table for upper and lower case.
    pub own: RefCell<Vec<u32>>,
}

impl State {
    pub fn forget(&self) {
        self.tables.borrow_mut().retain(|_, t| !t.changed);
        self.counted_now.set(0);
    }

    pub fn done(&self) {
        let (blocks, free) = self.counted.get();
        self.counted.set((blocks, (free as i64 + self.counted_now.take()).max(0) as u32));
    }

    pub fn is_marked(&self) -> bool {
        self.flag.get() == Flag::Marked
    }
}

impl<D: Device> Core<D> {
    pub async fn ex_shape(&self) -> Result<Shape, D::Error> {
        if let Some(shape) = self.ex.shape.get() {
            return Ok(shape);
        }
        let (first, from, len) = self.first().await?;
        let s = shape(&first, from, len as u64).map_err(|why| Fault::Other(why.to_string()))?;
        self.set_bounds(from, from + quad(&first, 72) as u32);
        self.ex.flag.set(if first[FLAGS] & DIRTY != 0 { Flag::Found } else { Flag::Clean });
        let (mut map, mut cases, mut at) = (None, None, Some(s.root));
        // Both are among the first entries, wherever somebody has put them.
        let mut left = s.clusters.min(1024);
        'clusters: while let Some(cluster) = at.filter(|_| left > 0) {
            for i in 0..s.per_cluster {
                let data = self.read_block(s.block(cluster) + i).await?;
                for e in data.as_chunks::<32>().0 {
                    match e[0] {
                        0 => break 'clusters,
                        0x81 if e[1] & 1 == 0 && map.is_none() => map = Some((long(e, 20), quad(e, 24))),
                        0x82 if cases.is_none() => cases = Some((long(e, 20), quad(e, 24), long(e, 4))),
                        _ => {}
                    }
                }
                if map.is_some() && cases.is_some() {
                    break 'clusters;
                }
            }
            at = self.ex_next(&s, cluster).await?;
            left -= 1;
        }
        let (cluster, size) = map.filter(|(_, size)| *size >= (s.clusters as u64).div_ceil(8)).ok_or_else(damaged)?;
        let clusters = self.ex_follow(&s, cluster, s.count(size).ok_or_else(damaged)?).await?.ok_or_else(damaged)?;
        let mut own = clusters.clone();
        *self.ex.map.borrow_mut() = clusters.chunk_by(|a, b| a + 1 == *b).map(|run| (s.block(run[0]), run.len() as u32 * s.per_cluster)).collect();
        let mut known = None;
        if let Some((cluster, size, sum)) = cases.filter(|(_, size, _)| (2..=LONGEST_CASES).contains(size))
            && let Some(clusters) = self.ex_follow(&s, cluster, s.count(size).ok_or_else(damaged)?).await?
        {
            let mut bytes = Vec::with_capacity(size as usize + BLOCK);
            for block in clusters.iter().flat_map(|c| (0..s.per_cluster).map(|i| s.block(*c) + i)).take(size.div_ceil(BLOCK as u64) as usize) {
                bytes.extend_from_slice(&self.read_block(block).await?);
            }
            bytes.truncate(size as usize);
            own.extend(clusters);
            if bytes.iter().fold(0u32, |sum, b| sum.rotate_right(1).wrapping_add(*b as u32)) == sum {
                known = Some(Cases::read(&bytes));
            }
        }
        if known.is_none() {
            // Names may be found, but none could be written that others find.
            self.ex.flag.set(Flag::Bad);
        }
        *self.ex.cases.borrow_mut() = Rc::new(known.unwrap_or_else(Cases::plain));
        *self.ex.own.borrow_mut() = own;
        self.ex.next.set(2);
        self.ex.shape.set(Some(s));
        Ok(s)
    }

    /// Before the first change: the volume says that somebody is at it.
    pub async fn ex_begin(&self, s: &Shape) -> Result<(), D::Error> {
        match self.ex.flag.get() {
            Flag::Marked => return Ok(()),
            Flag::Bad => return Err(Fault::Other("it is damaged and can only be read: check it on a PC".to_string()).into()),
            Flag::Clean => self.change_first(|b| b[FLAGS] |= DIRTY).await?,
            Flag::Found => {
                if !self.ex_check(s).await? {
                    self.ex.flag.set(Flag::Bad);
                    return Err(Fault::Other("it is damaged and can only be read: check it on a PC".to_string()).into());
                }
            }
        }
        self.ex.flag.set(Flag::Marked);
        Ok(())
    }

    /// Everything that was begun is done.
    pub async fn ex_tidy(&self, s: &Shape) -> Result<(), D::Error> {
        if self.ex.is_marked() {
            let percent = self.ex_free(s).map_or(0xFF, |free| ((s.clusters - free.min(s.clusters)) as u64 * 100 / s.clusters as u64) as u8);
            self.change_first(|b| (b[FLAGS], b[PERCENT]) = (b[FLAGS] & !DIRTY, percent)).await?;
            self.ex.flag.set(Flag::Clean);
        }
        Ok(())
    }

    /// Reads a block of the bitmap or of the table, if it isn't there yet.
    async fn ex_table(&self, block: u32) -> Result<(), D::Error> {
        if !self.ex.tables.borrow().contains_key(&block) {
            let data = self.read_block(block).await?;
            let mut tables = self.ex.tables.borrow_mut();
            if tables.len() >= TABLES {
                tables.retain(|_, t| t.changed);
            }
            tables.insert(block, Table { data: Box::new(data), changed: false });
        }
        Ok(())
    }

    /// Changes a block of them, only in memory until `ex_flush`.
    async fn ex_alter<T>(&self, block: u32, change: impl FnOnce(&mut Data) -> T) -> Result<Option<T>, D::Error> {
        self.ex_table(block).await?;
        Ok(self.ex.tables.borrow_mut().get_mut(&block).map(|t| {
            t.changed = true;
            change(&mut t.data)
        }))
    }

    /// Writes what was changed there. It is on the medium before whatever is written next.
    pub async fn ex_flush(&self) -> Result<(), D::Error> {
        let changed: Vec<u32> = self.ex.tables.borrow().iter().filter(|(_, t)| t.changed).map(|(i, _)| *i).collect();
        if changed.is_empty() {
            return Ok(());
        }
        self.halfway.set(true);
        // What they speak of was written before.
        self.fence();
        for run in changed.chunk_by(|a, b| a + 1 == *b) {
            let data: Vec<u8> = {
                let tables = self.ex.tables.borrow();
                run.iter().filter_map(|i| tables.get(i)).flat_map(|t| *t.data).collect()
            };
            let len = data.len();
            self.write_blocks(run[0], &data.into(), 0, len).await?;
            let mut tables = self.ex.tables.borrow_mut();
            run.iter().for_each(|i| _ = tables.get_mut(i).map(|t| t.changed = false));
        }
        self.fence();
        Ok(())
    }

    /// The same when much is waiting. Only for what nobody knows of yet, or not any more.
    async fn ex_flush_some(&self) -> Result<(), D::Error> {
        if self.ex.tables.borrow().values().filter(|t| t.changed).count() >= WAITING { self.ex_flush().await } else { Ok(()) }
    }

    /// The cluster that the table has behind this one. `None`: the end, or nothing that makes sense.
    pub async fn ex_next(&self, s: &Shape, cluster: u32) -> Result<Option<u32>, D::Error> {
        let block = s.table + cluster / PER_TABLE;
        self.ex_table(block).await?;
        let next = self.ex.tables.borrow().get(&block).map_or(END, |t| long(&t.data[..], (cluster % PER_TABLE) as usize * 4));
        Ok(Some(next).filter(|n| s.contains(*n)))
    }

    /// The first `count` clusters of a chain in the table; `None`: it is shorter.
    async fn ex_follow(&self, s: &Shape, first: u32, count: u32) -> Result<Option<Vec<u32>>, D::Error> {
        let (mut all, mut at) = (Vec::new(), Some(first).filter(|c| s.contains(*c)));
        while (all.len() as u32) < count {
            let Some(cluster) = at else { return Ok(None) };
            all.push(cluster);
            at = self.ex_next(s, cluster).await?;
        }
        Ok(Some(all))
    }

    /// `to`: `None` is the end.
    pub async fn ex_link(&self, s: &Shape, cluster: u32, to: Option<u32>) -> Result<(), D::Error> {
        let at = (cluster % PER_TABLE) as usize * 4;
        self.ex_alter(s.table + cluster / PER_TABLE, |t| t[at..at + 4].copy_from_slice(&to.unwrap_or(END).to_le_bytes())).await?;
        Ok(())
    }

    /// Makes them a chain that nobody knows of yet. Some of it may be written already.
    async fn ex_chain(&self, s: &Shape, clusters: impl Iterator<Item = u32>) -> Result<(), D::Error> {
        let mut clusters = clusters.peekable();
        let mut n = 0u32;
        while let Some(cluster) = clusters.next() {
            self.ex_link(s, cluster, clusters.peek().copied()).await?;
            n += 1;
            if n.is_multiple_of(512) {
                self.ex_flush_some().await?;
                pause().await;
            }
        }
        Ok(())
    }

    /// The block of the bitmap with this number.
    fn ex_map(&self, index: u32) -> Option<u32> {
        let mut left = index;
        self.ex.map.borrow().iter().find_map(|(from, count)| {
            if left < *count {
                return Some(from + left);
            }
            left -= count;
            None
        })
    }

    /// Says of `count` clusters from this one on that they are used, or free.
    pub async fn ex_mark(&self, s: &Shape, first: u32, count: u32, used: bool) -> Result<(), D::Error> {
        let (mut at, end) = (first - 2, first - 2 + count);
        while at < end {
            let index = at / PER_MAP;
            let to = end.min((index + 1) * PER_MAP);
            let changed = self.ex_alter(self.ex_map(index).ok_or_else(damaged)?, |map| {
                (at..to).filter(|c| {
                    let (byte, bit) = (&mut map[(c % PER_MAP / 8) as usize], 1 << (c % 8));
                    let was = *byte & bit != 0;
                    *byte = if used { *byte | bit } else { *byte & !bit };
                    was != used
                }).count()
            }).await?.unwrap_or(0) as i64;
            if index < self.ex.counted.get().0 {
                self.ex.counted_now.set(self.ex.counted_now.get() + if used { -changed } else { changed });
            }
            at = to;
            self.ex_flush_some().await?;
        }
        debug_assert!(s.contains(first));
        Ok(())
    }

    /// Blocks of the bitmap from `index` on, as they are now: at least one.
    async fn ex_peek(&self, s: &Shape, index: u32, most: usize) -> Result<Vec<Data>, D::Error> {
        let first = self.ex_map(index).ok_or_else(damaged)?;
        let known = |block: u32| self.ex.tables.borrow().get(&block).map(|t| *t.data);
        if let Some(data) = known(first) {
            return Ok(vec![data]);
        }
        let mut count = 1;
        let most = most.min((s.blocks_of_map() - index) as usize).min(self.most_read());
        while count < most && self.ex_map(index + count as u32) == Some(first + count as u32) {
            count += 1;
        }
        let blocks = self.read_blocks(first, count).await?;
        Ok(blocks.iter().zip(first..).map(|(b, block)| known(block).unwrap_or(b.contents)).collect())
    }

    /// Free clusters that belong to nobody yet, if possible behind `near`.
    pub async fn ex_find_free(&self, s: &Shape, count: u32, near: Option<u32>) -> Result<Vec<u32>, D::Error> {
        let many = self.ex.tail.borrow().as_ref().map_or(0, |t| t.new.len());
        if count > s.clusters || self.ex_free(s).is_some_and(|free| (free as usize) < count as usize + many) {
            return Err(Fault::Full.into());
        }
        let taken = |c: u32| self.ex.tail.borrow().as_ref().is_some_and(|t| t.new.contains(&c));
        let mut found = Vec::new();
        // Without the two that don't exist.
        let mut at = near.map(|c| c + 1).filter(|c| s.contains(*c)).unwrap_or(self.ex.next.get()) - 2;
        let (mut left, mut most) = (s.clusters, 1);
        while (found.len() as u32) < count && left > 0 {
            let first = at / PER_MAP;
            for (map, index) in self.ex_peek(s, first, most).await?.iter().zip(first..) {
                let end = ((index + 1) * PER_MAP).min(s.clusters).min(at + left);
                left -= end - at;
                while at < end && (found.len() as u32) < count {
                    let byte = map[(at % PER_MAP / 8) as usize];
                    if byte == 0xFF {
                        at = (at / 8 + 1) * 8;
                        continue;
                    }
                    if byte & 1 << (at % 8) == 0 && !taken(at + 2) {
                        found.push(at + 2);
                    }
                    at += 1;
                }
                at = if end == s.clusters { 0 } else { end };
                if found.len() as u32 == count || left == 0 || at == 0 {
                    break;
                }
            }
            most = usize::MAX;
        }
        if (found.len() as u32) < count {
            return Err(Fault::Full.into());
        }
        if let Some(last) = found.last() {
            self.ex.next.set(if s.contains(last + 1) { last + 1 } else { 2 });
        }
        Ok(found)
    }

    /// Gives new clusters, which are full already, to something that has those of `chain`, whose last one is `last`. After that an entry may say so. What
    /// that is to say of them comes back.
    pub async fn ex_grow(&self, s: &Shape, chain: Chain, last: u32, new: &[u32]) -> Result<Chain, D::Error> {
        let Some(first) = new.first().copied() else { return Ok(chain) };
        for run in new.chunk_by(|a, b| a + 1 == *b) {
            self.ex_mark(s, run[0], run.len() as u32, true).await?;
        }
        let is_straight = new.is_sorted_by(|a, b| a + 1 == *b);
        let count = chain.count.saturating_add(new.len() as u32);
        let grown = match chain {
            Chain { count: 0, .. } => {
                if !is_straight {
                    self.ex_chain(s, new.iter().copied()).await?;
                }
                Chain { first, straight: is_straight, count }
            }
            Chain { straight: true, .. } if is_straight && first == last + 1 => Chain { count, ..chain },
            Chain { straight: true, .. } => {
                // The table says nothing of the old ones yet, and nobody reads it for them.
                self.ex_chain(s, (chain.first..=last).chain(new.iter().copied())).await?;
                Chain { straight: false, count, ..chain }
            }
            Chain { straight: false, .. } => {
                self.ex_chain(s, new.iter().copied()).await?;
                self.ex_flush().await?;
                self.ex_link(s, last, Some(first)).await?;
                Chain { count, ..chain }
            }
        };
        self.ex_flush().await?;
        Ok(grown)
    }

    /// Gives back all clusters of a chain that no entry has any more.
    pub async fn ex_give_back(&self, s: &Shape, chain: Chain) -> Result<(), D::Error> {
        if chain.straight {
            if chain.count > 0 && s.contains(chain.first) && s.contains(chain.first + (chain.count - 1)) {
                self.ex_mark(s, chain.first, chain.count, false).await?;
            }
            return self.ex_flush().await;
        }
        let (mut at, mut left) = (Some(chain.first).filter(|c| s.contains(*c)), chain.count);
        while let Some(cluster) = at.filter(|_| left > 0) {
            self.ex_mark(s, cluster, 1, false).await?;
            at = self.ex_next(s, cluster).await?;
            left -= 1;
            if left.is_multiple_of(512) {
                pause().await;
            }
        }
        self.ex_flush().await
    }

    /// Free clusters. After somebody gave up in the middle it goes on there.
    pub async fn ex_count(&self, s: &Shape) -> Result<u32, D::Error> {
        loop {
            if let Some(free) = self.ex_free(s) {
                return Ok(free);
            }
            let (index, free) = self.ex.counted.get();
            let maps = self.ex_peek(s, index, usize::MAX).await?;
            let mut more = 0;
            for (map, index) in maps.iter().zip(index..) {
                let last = (s.clusters - index * PER_MAP).min(PER_MAP);
                let used: u32 = map[..(last / 8) as usize].iter().map(|b| b.count_ones()).sum();
                let rest = if last.is_multiple_of(8) { 0 } else { (map[(last / 8) as usize] & ((1 << (last % 8)) - 1)).count_ones() };
                more += last - used - rest;
            }
            self.ex.counted.set((index + maps.len() as u32, free + more));
        }
    }

    fn ex_free(&self, s: &Shape) -> Option<u32> {
        let (blocks, free) = self.ex.counted.get();
        (blocks == s.blocks_of_map()).then_some(free)
    }

    /// Marks clusters as used that `used` has and the bitmap hasn't.
    pub async fn ex_repair(&self, s: &Shape, used: &[u64]) -> Result<(), D::Error> {
        for index in 0..s.blocks_of_map() {
            let map = self.ex_peek(s, index, 1).await?[0];
            let words = &used[(index as usize * BLOCK / 8).min(used.len())..];
            let missing = |bytes: &[u8; 8], word: u64| word & !u64::from_le_bytes(*bytes);
            if map.as_chunks::<8>().0.iter().zip(words).any(|(b, w)| missing(b, *w) != 0) {
                let block = self.ex_map(index).ok_or_else(damaged)?;
                self.ex_alter(block, |map| map.as_chunks_mut::<8>().0.iter_mut().zip(words).for_each(|(b, w)| *b = (u64::from_le_bytes(*b) | w).to_le_bytes())).await?;
                self.ex_flush_some().await?;
            }
        }
        self.ex_flush().await?;
        self.ex.counted.set((0, 0));
        self.ex.counted_now.set(0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upper_and_lower_case() {
        // Two letters, 95 that stay, a b, and nothing more.
        let units = [0u16, 1, 0xFFFF, 95, 0x41, 0x42, 0x63];
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let cases = Cases::read(&bytes);
        assert_eq!([0, 0x61, 0x62, 0x63, 0xFFFF].map(|l| cases.up(l)), [0, 0x41, 0x42, 0x63, 0xFFFF]);
        assert_eq!(Cases::plain().up(b'z' as u16), b'Z' as u16);
        // Whatever the numbers say.
        for n in 0..=0xFFFFu16 {
            Cases::read(&[n.to_le_bytes(), n.to_le_bytes(), [0xFF; 2], n.to_le_bytes(), [1, 2]].concat());
        }
    }
}
