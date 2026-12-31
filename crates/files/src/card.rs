//! Blocks and tables of the card.

use crate::{Device, Error, Result, work::{Open, Tail}};
use alloc::{boxed::Box, collections::BTreeMap, rc::Rc, string::ToString, vec, vec::Vec};
use core::cell::{Cell, RefCell};
use core::task::Poll;
use embedded_sdmmc::{Block, BlockIdx};
use luneo_beam_home::Fault;

pub(crate) const BLOCK: usize = 512;
pub(crate) type Data = [u8; BLOCK];

/// Blocks of the table that are remembered.
const TABLES: usize = 256;
/// While clusters are given back: no more than these wait to be written.
const WAITING: usize = 32;
/// The end of a chain, for both kinds of table.
const END: u32 = 0x0FFF_FFFF;

pub(crate) fn damaged() -> Fault {
    Fault::Other("the card is damaged".to_string())
}

pub(crate) fn no_files() -> Fault {
    Fault::Other("no FAT file system on the card".to_string())
}

pub(crate) fn short(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub(crate) fn long(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// What lies where, in blocks of the card.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub fat32: bool,
    pub from: u32,
    /// Behind the last one.
    pub to: u32,
    pub per_cluster: u32,
    /// The first table, how many copies there are, how long each is, and which one counts.
    pub tables: u32,
    pub copies: u32,
    pub table_len: u32,
    pub first_copy: u32,
    /// First cluster (FAT32) or block of the root folder.
    pub root: u32,
    /// 0: it is a chain like the others.
    pub root_blocks: u32,
    /// Where cluster 2 is.
    pub data: u32,
    /// How many, from 2 on.
    pub clusters: u32,
    /// Where the free clusters are noted.
    pub info: Option<u32>,
}

impl Shape {
    pub fn per_table(&self) -> u32 {
        if self.fat32 { 128 } else { 256 }
    }

    /// As much of it as there are clusters.
    pub fn blocks_of_table(&self) -> u32 {
        (self.clusters + 2).div_ceil(self.per_table())
    }

    /// By the block of the table that has this cluster.
    fn is_free(&self, data: &Data, cluster: u32) -> bool {
        let at = (cluster % self.per_table()) as usize;
        if self.fat32 { long(data, at * 4) & END == 0 } else { short(data, at * 2) == 0 }
    }

    pub fn cluster_size(&self) -> usize {
        self.per_cluster as usize * BLOCK
    }

    pub fn contains(&self, cluster: u32) -> bool {
        (2..self.clusters + 2).contains(&cluster)
    }

    pub fn block(&self, cluster: u32) -> u32 {
        self.data + (cluster - 2) * self.per_cluster
    }

    /// From the first block of the partition, which begins at `from` and has `len`.
    fn read(b: &Data, from: u32, len: u32) -> Option<Self> {
        let either = |at16: usize, at32: usize| if short(b, at16) != 0 { short(b, at16) as u32 } else { long(b, at32) };
        let (per_cluster, reserved, copies, entries) = (b[13] as u32, short(b, 14) as u32, b[16] as u32, short(b, 17) as u32);
        let (all, table_len) = (either(19, 32), either(22, 36));
        if short(b, 510) != 0xAA55 || short(b, 11) as usize != BLOCK || !per_cluster.is_power_of_two() || reserved == 0 || !(1..=2).contains(&copies) || table_len == 0 || table_len > 1 << 21 || all > len {
            return None;
        }
        let root_blocks = (entries * 32).div_ceil(BLOCK as u32);
        let before = reserved + copies * table_len + root_blocks;
        let fat32 = short(b, 22) == 0;
        let clusters = all.checked_sub(before)? / per_cluster;
        // FAT12 isn't on any card for a Pi.
        if clusters < 4085 || (clusters >= 65525) != fat32 || fat32 != (entries == 0) {
            return None;
        }
        // The table may be shorter than all clusters would need.
        let clusters = clusters.min(table_len * if fat32 { 128 } else { 256 } - 2);
        let info = short(b, 48) as u32;
        let shape = Self {
            fat32, from, to: from.checked_add(all)?, per_cluster, tables: from + reserved, copies, table_len,
            first_copy: if fat32 && b[40] & 0x80 != 0 { (b[40] & 15) as u32 } else { 0 },
            root: if fat32 { long(b, 44) } else { from + reserved + copies * table_len }, root_blocks, data: from + before, clusters,
            info: (fat32 && (1..reserved).contains(&info)).then_some(from + info),
        };
        (shape.first_copy < copies && (!fat32 || shape.contains(shape.root))).then_some(shape)
    }
}

struct Table {
    data: Box<Data>,
    changed: bool,
}

/// What follows a cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    To(u32),
    End,
    /// It doesn't belong to a chain at all, or to none that makes sense.
    Nothing,
}

pub(crate) struct Core<D> {
    device: D,
    shape: Cell<Option<Shape>>,
    /// Blocks that anybody may read and write: behind the first one of the partition, up to its end.
    bounds: Cell<(u32, u32)>,
    /// Which of the two kinds of file system it is, once that is known.
    pub is_ex: Cell<Option<bool>>,
    pub ex: crate::exfat::State,
    tables: RefCell<BTreeMap<u32, Table>>,
    /// Where to look for free clusters.
    next: Cell<u32>,
    /// So many blocks of the table are counted, and how many clusters are free there.
    counted: Cell<(u32, u32)>,
    /// How many more are free there since the operation that is running has begun.
    counted_now: Cell<i64>,
    /// Free clusters as they are noted on the card.
    noted: Cell<Option<u32>>,
    /// How many more are free than noted. The second one is that of the operation that is running.
    more: Cell<i64>,
    more_now: Cell<i64>,
    /// What a file has got that its folder doesn't know yet.
    pub tail: RefCell<Option<Tail>>,
    /// That is from before the card was started anew.
    pub doubts: Cell<bool>,
    /// It is to know soon.
    pub hurry: Cell<bool>,
    /// The files used last, the last one at the end.
    pub open: RefCell<Vec<Open>>,
    /// As on the card: local.
    pub time: Cell<u64>,
    pub zone: Cell<luneo_beam_home::Zone>,
    /// A block that somebody else has just read of a file, to go on from there: `LOST` as soon as its cluster is given back.
    pub place: RefCell<Rc<Cell<u32>>>,
    /// The one of the files that the Pi starts from which may be changed: only `exchange` does that.
    pub mine: RefCell<Option<alloc::string::String>>,
    /// The block that counts is written.
    pub committed: Cell<bool>,
    /// Something of the tables or a folder is written, and not yet all that belongs to it.
    pub halfway: Cell<bool>,
}

/// Lets the main loop turn.
/// A list whose order is made, some of it in each turn: with thousands of names their keys alone take long to throw away.
pub(crate) async fn in_order<K: Ord, V>(mut list: BTreeMap<K, V>) -> Vec<V> {
    const AT_ONCE: usize = 500;
    let mut all = Vec::with_capacity(list.len());
    while let Some((_, one)) = list.pop_first() {
        all.push(one);
        if all.len().is_multiple_of(AT_ONCE) {
            pause().await;
        }
    }
    all
}

pub(crate) async fn pause() {
    let mut turned = false;
    core::future::poll_fn(|_| if core::mem::replace(&mut turned, true) { Poll::Ready(()) } else { Poll::Pending }).await
}

impl<D: Device> Core<D> {
    pub fn new(device: D) -> Self {
        Self {
            device, place: RefCell::default(), mine: RefCell::default(), shape: Cell::new(None), bounds: Cell::new((0, 0)), is_ex: Cell::new(None), ex: Default::default(), tables: RefCell::default(), next: Cell::new(2), counted: Cell::new((0, 0)), counted_now: Cell::new(0), noted: Cell::new(None), more: Cell::new(0), more_now: Cell::new(0),
            tail: RefCell::default(), doubts: Cell::new(false), hurry: Cell::new(false), open: RefCell::default(), time: Cell::new(0), zone: Cell::default(), committed: Cell::new(false), halfway: Cell::new(false),
        }
    }

    pub fn kind(&self) -> Option<&'static str> {
        if self.is_ex.get() == Some(true) { Some("exFAT") } else { self.shape.get().map(|s| if s.fat32 { "FAT32" } else { "FAT16" }) }
    }

    async fn read_any(&self, block: u32) -> Result<Data, D::Error> {
        let mut data = [Block::new()];
        while !self.device.fetch(&mut data, BlockIdx(block)).map_err(Error::Card)? {
            pause().await;
        }
        pause().await;
        let [data] = data;
        Ok(data.contents)
    }

    pub async fn read_block(&self, block: u32) -> Result<Data, D::Error> {
        self.check(block)?;
        self.read_any(block).await
    }

    /// Blocks that follow each other: `count` of them, or as many as the card gives at once.
    pub async fn read_blocks(&self, block: u32, count: usize) -> Result<Vec<Block>, D::Error> {
        let count = count.clamp(1, self.most_read());
        self.check_all(block, count)?;
        let mut data = vec![Block::new(); count];
        while !self.device.fetch(&mut data, BlockIdx(block)).map_err(Error::Card)? {
            pause().await;
        }
        pause().await;
        Ok(data)
    }

    pub fn most_read(&self) -> usize {
        self.device.reads().max(1)
    }

    fn check_all(&self, block: u32, count: usize) -> Result<(), D::Error> {
        self.check(block)?;
        self.check(u32::try_from(count - 1).ok().and_then(|n| block.checked_add(n)).ok_or_else(damaged)?)
    }

    fn check(&self, block: u32) -> Result<(), D::Error> {
        // Never the first block, whatever the tables say: it describes the rest.
        let (from, to) = self.bounds.get();
        if block > from && block < to { Ok(()) } else { Err(damaged().into()) }
    }

    /// `counts`: the operation counts from when the card has this block, also if it is started anew before it says so.
    async fn put(&self, block: u32, data: &Data, counts: bool) -> Result<(), D::Error> {
        self.check(block)?;
        self.put_any(block, data, counts).await
    }

    async fn put_any(&self, block: u32, data: &Data, counts: bool) -> Result<(), D::Error> {
        let mut out = Block::new();
        out.contents = *data;
        while !self.device.is_free() {
            pause().await;
        }
        if counts {
            self.device.barrier();
        }
        self.device.begin(&out, BlockIdx(block)).map_err(Error::Card)?;
        if counts {
            self.device.barrier();
        }
        self.committed.set(self.committed.get() || counts);
        self.halfway.set(self.halfway.get() || counts);
        loop {
            pause().await;
            match self.device.stored() {
                Ok(true) => return Ok(()),
                Ok(false) => (),
                Err(e) => {
                    self.committed.set(self.committed.get() && !counts);
                    return Err(Error::Card(e));
                }
            }
        }
    }

    pub async fn write_block(&self, block: u32, data: &Data) -> Result<(), D::Error> {
        self.put(block, data, false).await
    }

    /// The first block of the partition, which nobody else may touch: `change` gets it as it is.
    pub async fn change_first(&self, change: impl FnOnce(&mut Data)) -> Result<(), D::Error> {
        let from = self.bounds.get().0;
        let mut data = self.read_any(from).await?;
        change(&mut data);
        self.fence();
        self.put_any(from, &data, false).await?;
        self.fence();
        Ok(())
    }

    /// What was written until now is on the medium before what comes after.
    pub fn fence(&self) {
        self.device.barrier();
    }

    /// Writes blocks that follow each other: `len` bytes of `data` from byte `from` on, the last block filled up with zeros.
    pub async fn write_blocks(&self, block: u32, data: &Rc<[u8]>, from: usize, len: usize) -> Result<(), D::Error> {
        let most = self.device.writes().max(1);
        let mut done = 0;
        while done < len {
            let (at, from, left) = (block + (done / BLOCK) as u32, from + done, len - done);
            let count = (left / BLOCK).min(most);
            if count < 2 {
                let n = left.min(BLOCK);
                let mut one = [0; BLOCK];
                one[..n].copy_from_slice(&data[from..][..n]);
                self.write_block(at, &one).await?;
                done += n;
                continue;
            }
            self.check_all(at, count)?;
            while !self.device.is_free() {
                pause().await;
            }
            self.device.begin_many(data, from, count, BlockIdx(at)).map_err(Error::Card)?;
            pause().await;
            while !self.device.stored().map_err(Error::Card)? {
                pause().await;
            }
            done += count * BLOCK;
        }
        Ok(())
    }

    /// Zeros. A cluster of exFAT may be larger than what is good for one piece of memory.
    pub async fn clear_blocks(&self, block: u32, count: u32) -> Result<(), D::Error> {
        const PIECE: u32 = 128;
        let zeros: Rc<[u8]> = vec![0; count.min(PIECE) as usize * BLOCK].into();
        for from in (0..count).step_by(PIECE as usize) {
            self.write_blocks(block + from, &zeros, 0, (count - from).min(PIECE) as usize * BLOCK).await?;
        }
        Ok(())
    }

    /// Writes the block after which the operation counts.
    pub async fn commit(&self, block: u32, data: &Data) -> Result<(), D::Error> {
        self.put(block, data, true).await
    }

    /// Forgets what isn't on the card.
    pub fn forget(&self) {
        self.tables.borrow_mut().retain(|_, t| !t.changed);
        self.more_now.set(0);
        self.counted_now.set(0);
        self.ex.forget();
    }

    /// The operation is complete.
    pub fn done(&self) {
        self.halfway.set(false);
        self.ex.done();
        let more = self.more_now.take();
        self.more.set(self.more.get() + more);
        let (blocks, free) = self.counted.get();
        self.counted.set((blocks, (free as i64 + self.counted_now.take()) as u32));
    }

    /// The first block of the partition, where that begins, and how long it is.
    pub async fn first(&self) -> Result<(Data, u32, u32), D::Error> {
        let first = self.read_any(0).await?;
        let (from, len) = (long(&first, 454), long(&first, 458));
        if short(&first, 510) != 0xAA55 || from == 0 || from.checked_add(len).is_none() {
            return Err(no_files().into());
        }
        Ok((self.read_any(from).await?, from, len))
    }

    pub fn set_bounds(&self, from: u32, to: u32) {
        self.bounds.set((from, to));
    }

    pub async fn shape(&self) -> Result<Shape, D::Error> {
        if let Some(shape) = self.shape.get() {
            return Ok(shape);
        }
        let (first, from, len) = self.first().await?;
        self.shape_of(&first, from, len).await
    }

    /// The same if the first block is known already.
    pub async fn shape_of(&self, first: &Data, from: u32, len: u32) -> Result<Shape, D::Error> {
        let shape = Shape::read(first, from, len).ok_or_else(no_files)?;
        self.set_bounds(shape.from, shape.to);
        self.shape.set(Some(shape));
        if let Some(info) = shape.info {
            let data = self.read_block(info).await?;
            if is_info(&data) {
                self.noted.set(Some(long(&data, 488)).filter(|n| *n <= shape.clusters));
                self.next.set(Some(long(&data, 492)).filter(|n| shape.contains(*n)).unwrap_or(2));
            }
        }
        Ok(shape)
    }

    /// Reads a block of the table, if it isn't there yet.
    async fn table(&self, shape: &Shape, index: u32) -> Result<(), D::Error> {
        if self.tables.borrow().contains_key(&index) {
            return Ok(());
        }
        let data = self.read_block(shape.tables + shape.first_copy * shape.table_len + index).await?;
        self.keep(index, &data);
        Ok(())
    }

    fn keep(&self, index: u32, data: &Data) {
        let mut tables = self.tables.borrow_mut();
        if tables.len() >= TABLES {
            tables.retain(|_, t| t.changed);
        }
        tables.entry(index).or_insert_with(|| Table { data: Box::new(*data), changed: false });
    }

    /// Blocks of the table from `index` on, only for looking at them: at least one, at most `count`.
    async fn peek(&self, shape: &Shape, index: u32, count: usize) -> Result<Vec<Data>, D::Error> {
        // What is remembered may be newer than the card.
        let known = |index| self.tables.borrow().get(&index).map(|t| *t.data);
        if let Some(first) = known(index) {
            return Ok(vec![first]);
        }
        let count = count.min((shape.blocks_of_table() - index) as usize);
        let blocks = self.read_blocks(shape.tables + shape.first_copy * shape.table_len + index, count).await?;
        Ok(blocks.iter().zip(index..).map(|(block, index)| known(index).unwrap_or(block.contents)).collect())
    }

    pub async fn value(&self, shape: &Shape, cluster: u32) -> Result<u32, D::Error> {
        let (index, at) = (cluster / shape.per_table(), (cluster % shape.per_table()) as usize);
        self.table(shape, index).await?;
        Ok(self.tables.borrow().get(&index).map_or(END, |t| if shape.fat32 { long(&t.data[..], at * 4) & END } else { short(&t.data[..], at * 2) as u32 }))
    }

    pub async fn next(&self, shape: &Shape, cluster: u32) -> Result<Next, D::Error> {
        if !shape.contains(cluster) {
            return Ok(Next::Nothing);
        }
        let value = self.value(shape, cluster).await?;
        let end = if shape.fat32 { 0x0FFF_FFF8 } else { 0xFFF8 };
        Ok(if value >= end { Next::End } else if shape.contains(value) { Next::To(value) } else { Next::Nothing })
    }

    /// Only in memory, until `flush`.
    async fn set(&self, shape: &Shape, cluster: u32, value: u32) -> Result<(), D::Error> {
        let (index, at) = (cluster / shape.per_table(), (cluster % shape.per_table()) as usize);
        self.table(shape, index).await?;
        if let Some(t) = self.tables.borrow_mut().get_mut(&index) {
            t.changed = true;
            let place = self.place.borrow();
            if value == 0 && place.get().wrapping_sub(shape.block(cluster)) < shape.per_cluster {
                place.set(crate::LOST);
            }
            // Those that aren't counted yet will be.
            if index < self.counted.get().0 {
                self.counted_now.set(self.counted_now.get() + (value == 0) as i64 - shape.is_free(&t.data, cluster) as i64);
            }
            if shape.fat32 {
                // The upper four bits aren't ours.
                let value = long(&t.data[..], at * 4) & !END | value & END;
                t.data[at * 4..][..4].copy_from_slice(&value.to_le_bytes());
            } else {
                t.data[at * 2..][..2].copy_from_slice(&(value as u16).to_le_bytes());
            }
        }
        Ok(())
    }

    /// Writes the changed blocks of the table, each once per copy. They are on the card before whatever is written next.
    pub async fn flush(&self, shape: &Shape) -> Result<(), D::Error> {
        let changed: Vec<u32> = self.tables.borrow().iter().filter(|(_, t)| t.changed).map(|(i, _)| *i).collect();
        self.halfway.set(self.halfway.get() || !changed.is_empty());
        let any = !changed.is_empty();
        // Those that follow each other at once.
        for run in changed.chunk_by(|a, b| a + 1 == *b) {
            let data: Vec<u8> = {
                let tables = self.tables.borrow();
                run.iter().filter_map(|i| tables.get(i)).flat_map(|t| *t.data).collect()
            };
            let data: Rc<[u8]> = data.into();
            for copy in 0..shape.copies {
                // First the one that counts.
                let copy = (shape.first_copy + copy) % shape.copies;
                self.write_blocks(shape.tables + copy * shape.table_len + run[0], &data, 0, data.len()).await?;
            }
            let mut tables = self.tables.borrow_mut();
            for index in run {
                if let Some(t) = tables.get_mut(index) {
                    t.changed = false;
                }
            }
        }
        if any {
            self.device.barrier();
        }
        Ok(())
    }

    /// Free clusters, made into a chain in memory.
    pub async fn take(&self, shape: &Shape, count: usize) -> Result<Vec<u32>, D::Error> {
        let found = self.find_free(shape, count).await?;
        self.chain(shape, &found).await?;
        Ok(found)
    }

    /// Free clusters that belong to nobody yet. They are free as long as nothing says otherwise: see `Tail`.
    pub async fn find_free(&self, shape: &Shape, count: usize) -> Result<Vec<u32>, D::Error> {
        let taken = |c: &u32| self.tail.borrow().as_ref().is_some_and(|t| t.new.contains(c));
        let many = self.tail.borrow().as_ref().map_or(0, |t| t.new.len());
        // Then nobody has to look through the whole table.
        if self.free_counted(shape).is_some_and(|free| (free as usize) < count + many) {
            return Err(Fault::Full.into());
        }
        let mut found = Vec::new();
        let per = shape.per_table();
        let mut at = self.next.get();
        let mut left = shape.clusters;
        // Usually the first block has them.
        let mut most = 1;
        while found.len() < count && left > 0 {
            let first = at / per;
            for (data, index) in self.peek(shape, first, most).await?.iter().zip(first..) {
                // To the end of this block of the table.
                let end = ((index + 1) * per).min(shape.clusters + 2).min(at + left);
                left -= end - at;
                let before = found.len();
                found.extend((at..end).filter(|c| shape.is_free(data, *c) && !taken(c)).take(count - before));
                if found.len() > before {
                    self.keep(index, data);
                }
                at = if end >= shape.clusters + 2 { 2 } else { end };
                if found.len() == count || left == 0 || at == 2 {
                    break;
                }
            }
            most = usize::MAX;
        }
        if found.len() < count {
            return Err(Fault::Full.into());
        }
        if let Some(last) = found.last() {
            self.next.set(if shape.contains(last + 1) { last + 1 } else { 2 });
        }
        Ok(found)
    }

    /// Makes them a chain, only in memory.
    pub async fn chain(&self, shape: &Shape, clusters: &[u32]) -> Result<(), D::Error> {
        for (i, cluster) in clusters.iter().enumerate() {
            self.set(shape, *cluster, clusters.get(i + 1).copied().unwrap_or(END)).await?;
            if i % 512 == 511 {
                pause().await;
            }
        }
        self.more_now.set(self.more_now.get() - clusters.len() as i64);
        Ok(())
    }

    /// Only in memory.
    pub async fn link(&self, shape: &Shape, cluster: u32, to: Option<u32>) -> Result<(), D::Error> {
        self.set(shape, cluster, to.unwrap_or(END)).await
    }

    /// Gives back a chain, on the card too.
    pub async fn give_back(&self, shape: &Shape, mut cluster: u32) -> Result<(), D::Error> {
        // A chain that comes back to itself ends there, as that cluster is free by then.
        while shape.contains(cluster) {
            let value = self.value(shape, cluster).await?;
            if value == 0 {
                break;
            }
            self.set(shape, cluster, 0).await?;
            self.more_now.set(self.more_now.get() + 1);
            // Whenever it goes on in another block of the table: looking through all of them each time takes longer than the rest.
            if value / shape.per_table() != cluster / shape.per_table() {
                if self.tables.borrow().values().filter(|t| t.changed).count() >= WAITING {
                    self.flush(shape).await?;
                }
                pause().await;
            }
            cluster = value;
        }
        self.flush(shape).await
    }

    /// Free clusters. After somebody gave up in the middle it goes on there.
    pub async fn count(&self, shape: &Shape) -> Result<u32, D::Error> {
        loop {
            if let Some(free) = self.free_counted(shape) {
                return Ok(free);
            }
            let (index, free) = self.counted.get();
            let (blocks, per) = (self.peek(shape, index, usize::MAX).await?, shape.per_table());
            let mut more = 0;
            for (data, index) in blocks.iter().zip(index..) {
                let last = (shape.clusters + 2 - index * per).min(per) as usize;
                more += if shape.fat32 {
                    data.as_chunks::<4>().0[..last].iter().filter(|v| u32::from_le_bytes(**v) & END == 0).count()
                } else {
                    data.as_chunks::<2>().0[..last].iter().filter(|v| **v == [0; 2]).count()
                };
            }
            self.counted.set((index + blocks.len() as u32, free + more as u32));
        }
    }

    /// `None`: not all of the table is counted.
    fn free_counted(&self, shape: &Shape) -> Option<u32> {
        let (blocks, free) = self.counted.get();
        (blocks == shape.blocks_of_table()).then_some(free)
    }

    /// Free clusters without counting, and whether that is only what is noted.
    pub fn free_now(&self, shape: &Shape) -> Option<(u32, bool)> {
        self.free_counted(shape).map(|free| (free, false)).or_else(|| Some((self.free()?.min(shape.clusters), true)))
    }

    /// Whether a file has more than its folder knows.
    pub fn is_behind(&self) -> bool {
        self.tail.borrow().is_some() || self.ex.tail.borrow().is_some()
    }

    pub fn behind(&self) -> Option<u64> {
        self.tail.borrow().as_ref().map(|t| t.size as u64).or_else(|| self.ex.tail.borrow().as_ref().map(|t| t.size))
    }

    pub fn is_lazy(&self, len: usize) -> bool {
        self.device.is_lazy(len)
    }

    pub fn is_untidy(&self) -> bool {
        self.is_behind() || self.ex.is_marked() || self.shape.get().is_some_and(|s| s.info.is_some()) && self.free() != self.noted.get()
    }

    /// Free clusters, as far as anybody knows.
    fn free(&self) -> Option<u32> {
        self.free_counted(&self.shape.get()?).or_else(|| u32::try_from(self.noted.get()? as i64 + self.more.get()).ok())
    }

    pub async fn tidy(&self, shape: &Shape) -> Result<(), D::Error> {
        let free = self.free();
        if let Some(info) = shape.info.filter(|_| self.is_untidy()) {
            let mut data = self.read_block(info).await?;
            if is_info(&data) {
                data[488..492].copy_from_slice(&free.unwrap_or(u32::MAX).to_le_bytes());
                data[492..496].copy_from_slice(&self.next.get().to_le_bytes());
                self.write_block(info, &data).await?;
            }
        }
        self.noted.set(free);
        self.more.set(0);
        Ok(())
    }
}

fn is_info(data: &Data) -> bool {
    data[..4] == *b"RRaA" && data[484..488] == *b"rrAa" && short(data, 510) == 0xAA55
}
