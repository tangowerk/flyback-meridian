//! Blocks and tables of the card.

use crate::{Device, Error, Result, work::Open};
use alloc::{boxed::Box, collections::BTreeMap, string::ToString, vec::Vec};
use core::cell::{Cell, RefCell};
use core::task::Poll;
use embedded_sdmmc::{Block, BlockIdx};
use luneo_beam_home::Fault;

pub(crate) const BLOCK: usize = 512;
pub(crate) type Data = [u8; BLOCK];

/// Blocks of the table that are remembered.
const TABLES: usize = 64;
/// While clusters are given back: no more than these wait to be written.
const WAITING: usize = 32;
/// The end of a chain, for both kinds of table.
const END: u32 = 0x0FFF_FFFF;

pub(crate) fn damaged() -> Fault {
    Fault::Other("the card is damaged".to_string())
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
    tables: RefCell<BTreeMap<u32, Table>>,
    /// Where to look for free clusters.
    next: Cell<u32>,
    /// Free clusters, once they were counted; and as they are noted on the card.
    counted: Cell<Option<u32>>,
    noted: Cell<Option<u32>>,
    /// How many more are free than noted. The second one is that of the operation that is running.
    more: Cell<i64>,
    more_now: Cell<i64>,
    /// The files used last, the last one at the end.
    pub open: RefCell<Vec<Open>>,
    /// As on the card: local.
    pub time: Cell<u64>,
    pub zone: Cell<luneo_beam_home::Zone>,
    /// The block that counts is written.
    pub committed: Cell<bool>,
    /// Something of the tables or a folder is written, and not yet all that belongs to it.
    pub halfway: Cell<bool>,
}

/// Lets the main loop turn.
pub(crate) async fn pause() {
    let mut turned = false;
    core::future::poll_fn(|_| if core::mem::replace(&mut turned, true) { Poll::Ready(()) } else { Poll::Pending }).await
}

impl<D: Device> Core<D> {
    pub fn new(device: D) -> Self {
        Self {
            device, shape: Cell::new(None), tables: RefCell::default(), next: Cell::new(2), counted: Cell::new(None), noted: Cell::new(None), more: Cell::new(0), more_now: Cell::new(0),
            open: RefCell::default(), time: Cell::new(0), zone: Cell::default(), committed: Cell::new(false), halfway: Cell::new(false),
        }
    }

    async fn read_any(&self, block: u32) -> Result<Data, D::Error> {
        while !self.device.ready(BlockIdx(block)).map_err(Error::Card)? {
            pause().await;
        }
        let mut data = [Block::new()];
        self.device.read(&mut data, BlockIdx(block)).map_err(Error::Card)?;
        pause().await;
        let [data] = data;
        Ok(data.contents)
    }

    pub async fn read_block(&self, block: u32) -> Result<Data, D::Error> {
        self.check(block)?;
        self.read_any(block).await
    }

    fn check(&self, block: u32) -> Result<(), D::Error> {
        // Never the first block, whatever the tables say: it describes the rest.
        if self.shape.get().is_some_and(|s| (s.from + 1..s.to).contains(&block)) { Ok(()) } else { Err(damaged().into()) }
    }

    /// `counts`: the operation counts from when the card has this block, also if it is started anew before it says so.
    async fn put(&self, block: u32, data: &Data, counts: bool) -> Result<(), D::Error> {
        self.check(block)?;
        let mut out = Block::new();
        out.contents = *data;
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

    /// Writes the block after which the operation counts.
    pub async fn commit(&self, block: u32, data: &Data) -> Result<(), D::Error> {
        self.put(block, data, true).await
    }

    /// Forgets what isn't on the card.
    pub fn forget(&self) {
        self.tables.borrow_mut().retain(|_, t| !t.changed);
        self.more_now.set(0);
    }

    /// The operation is complete.
    pub fn done(&self) {
        self.halfway.set(false);
        let more = self.more_now.take();
        self.more.set(self.more.get() + more);
        self.counted.set(self.counted.get().map(|n| (n as i64 + more) as u32));
    }

    pub async fn shape(&self) -> Result<Shape, D::Error> {
        if let Some(shape) = self.shape.get() {
            return Ok(shape);
        }
        let first = self.read_any(0).await?;
        let (from, len) = (long(&first, 454), long(&first, 458));
        let no_files = || Fault::Other("no FAT file system on the card".to_string());
        if short(&first, 510) != 0xAA55 || from == 0 || from.checked_add(len).is_none() {
            return Err(no_files().into());
        }
        let shape = Shape::read(&self.read_any(from).await?, from, len).ok_or_else(no_files)?;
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
        let data = Box::new(self.read_block(shape.tables + shape.first_copy * shape.table_len + index).await?);
        let mut tables = self.tables.borrow_mut();
        if tables.len() >= TABLES {
            tables.retain(|_, t| t.changed);
        }
        tables.insert(index, Table { data, changed: false });
        Ok(())
    }

    async fn value(&self, shape: &Shape, cluster: u32) -> Result<u32, D::Error> {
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
        for index in changed {
            let Some(data) = self.tables.borrow().get(&index).map(|t| t.data.clone()) else { continue };
            for copy in 0..shape.copies {
                // First the one that counts.
                let copy = (shape.first_copy + copy) % shape.copies;
                self.write_block(shape.tables + copy * shape.table_len + index, &data).await?;
            }
            if let Some(t) = self.tables.borrow_mut().get_mut(&index) {
                t.changed = false;
            }
        }
        if any {
            self.device.barrier();
        }
        Ok(())
    }

    /// Free clusters, made into a chain in memory.
    pub async fn take(&self, shape: &Shape, count: usize) -> Result<Vec<u32>, D::Error> {
        let mut found = Vec::new();
        let (first, per) = (self.next.get(), shape.per_table());
        let mut at = first;
        let mut left = shape.clusters;
        while found.len() < count && left > 0 {
            self.table(shape, at / per).await?;
            let tables = self.tables.borrow();
            let Some(t) = tables.get(&(at / per)) else { break };
            // To the end of this block of the table.
            let end = ((at / per + 1) * per).min(shape.clusters + 2).min(at + left);
            left -= end - at;
            for cluster in at..end {
                let i = (cluster % per) as usize;
                if found.len() < count && if shape.fat32 { long(&t.data[..], i * 4) & END == 0 } else { short(&t.data[..], i * 2) == 0 } {
                    found.push(cluster);
                }
            }
            at = if end >= shape.clusters + 2 { 2 } else { end };
        }
        if found.len() < count {
            return Err(Fault::Full.into());
        }
        for (i, cluster) in found.iter().enumerate() {
            self.set(shape, *cluster, found.get(i + 1).copied().unwrap_or(END)).await?;
        }
        if let Some(last) = found.last() {
            self.next.set(if shape.contains(last + 1) { last + 1 } else { 2 });
        }
        self.more_now.set(self.more_now.get() - count as i64);
        Ok(found)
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
            if self.tables.borrow().values().filter(|t| t.changed).count() >= WAITING {
                self.flush(shape).await?;
            }
            cluster = value;
        }
        self.flush(shape).await
    }

    pub async fn count(&self, shape: &Shape) -> Result<u32, D::Error> {
        if let Some(free) = self.counted.get() {
            return Ok(free);
        }
        let (mut free, per) = (0, shape.per_table());
        for index in 0..(shape.clusters + 2).div_ceil(per) {
            self.table(shape, index).await?;
            let last = (shape.clusters + 2 - index * per).min(per) as usize;
            if let Some(t) = self.tables.borrow().get(&index) {
                free += if shape.fat32 {
                    t.data.as_chunks::<4>().0[..last].iter().filter(|v| u32::from_le_bytes(**v) & END == 0).count()
                } else {
                    t.data.as_chunks::<2>().0[..last].iter().filter(|v| **v == [0; 2]).count()
                };
            }
        }
        self.counted.set(Some(free as u32));
        Ok(free as u32)
    }

    pub fn is_untidy(&self) -> bool {
        self.shape.get().is_some_and(|s| s.info.is_some()) && self.free() != self.noted.get()
    }

    /// Free clusters, as far as anybody knows.
    fn free(&self) -> Option<u32> {
        self.counted.get().or_else(|| u32::try_from(self.noted.get()? as i64 + self.more.get()).ok())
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
