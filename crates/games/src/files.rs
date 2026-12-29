//! Folders and files on the card, read block by block with embedded-sdmmc.
//!
//! That library only finds things by their short names, a folder always from its start to its end, and it trusts the card. So
//! a `Guard` sits between it and the card: it opens folders and files alike by the place where they begin, as files to read from,
//! and it stops what a damaged card would let run forever or out of the partition.

use crate::folder;
use core::{cell::Cell, fmt};
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx, Mode, RawDirectory, RawFile, TimeSource, Timestamp, VolumeIdx, VolumeManager};

/// A folder can't be larger on a FAT card.
const FOLDER_SIZE: u32 = 65536 * folder::ENTRY as u32;
/// Blocks for finding a name in the root folder: 16000 entries, 0.3 s. It is done in one piece.
const ROOT_BLOCKS: u32 = 1024;
/// More than a block of a file and its place ever need.
const FEW_BLOCKS: u32 = 8;

/// Where the contents of a file are. Known without its name, so that thousands fit in little memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub cluster: u32,
    pub size: u32,
    /// 0: on the card. Else a number that a stick has as long as it is plugged in, and nobody after it.
    pub volume: u32,
}

impl Stored {
    pub const fn new(cluster: u32, size: u32) -> Self {
        Self { cluster, size, volume: 0 }
    }

    pub const fn on(self, volume: u32) -> Self {
        Self { volume, ..self }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The card doesn't answer.
    Card(E),
    /// No FAT file system in the first partition, or one that makes no sense at this place.
    Damaged,
    /// The buffer is too small for the file.
    TooLarge,
}

#[derive(Debug)]
struct NotRead<E>(Error<E>);

impl<E> fmt::Display for NotRead<E> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("not read")
    }
}
impl<E: fmt::Debug> core::error::Error for NotRead<E> {}

impl<E: core::error::Error> From<embedded_sdmmc::Error<NotRead<E>>> for Error<E> {
    fn from(e: embedded_sdmmc::Error<NotRead<E>>) -> Self {
        match e {
            embedded_sdmmc::Error::DeviceError(NotRead(e)) => e,
            _ => Self::Damaged,
        }
    }
}

struct Guard<D> {
    device: D,
    /// The partition: its first block, and the one after its last.
    from: Cell<u32>,
    to: Cell<u32>,
    fat32: Cell<bool>,
    /// Blocks that may still be read for the call that is running.
    left: Cell<u32>,
    last: Cell<u32>,
    /// While something is opened: every block is a folder with nothing but these in it.
    instead: Cell<Option<[Stored; 2]>>,
}

/// Numbers that a cluster can have.
const CLUSTERS: core::ops::Range<u32> = 2..0x0FFF_FFF0;
const NAMES: [&str; 2] = ["FOLDER", "FILE"];

impl<D: BlockDevice> Guard<D> {
    fn check(&self, index: u32, block: &Block) -> bool {
        let long = |i: usize| u32::from_le_bytes([block[i], block[i + 1], block[i + 2], block[i + 3]]);
        let short = |i: usize| u16::from_le_bytes([block[i], block[i + 1]]);
        if index == 0 {
            let (from, len) = (long(454), long(458));
            self.from.set(from);
            self.to.set(from.saturating_add(len));
            from > 0
        } else if index == self.from.get() {
            // The library divides by some of these, and panics for a wrong cluster.
            self.fat32.set(short(22) == 0);
            (short(22) != 0 || CLUSTERS.contains(&long(44))) && short(11) == Block::LEN as u16 && block[13].is_power_of_two() && short(14) > 0 && (1..=2).contains(&block[16])
        } else {
            true
        }
    }
}

impl<D: BlockDevice> BlockDevice for Guard<D> {
    type Error = NotRead<D::Error>;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Self::Error> {
        for (block, index) in blocks.iter_mut().zip(start.0..) {
            if let Some(instead) = self.instead.get() {
                block.fill(0);
                for ((entry, stored), name) in block.as_chunks_mut::<{ folder::ENTRY }>().0.iter_mut().zip(instead).zip(NAMES) {
                    entry[..11].fill(b' ');
                    entry[..name.len()].copy_from_slice(name.as_bytes());
                    entry[11] = 0x20;
                    let cluster = stored.cluster.to_le_bytes();
                    entry[20..22].copy_from_slice(&cluster[2..]);
                    entry[26..28].copy_from_slice(&cluster[..2]);
                    entry[28..].copy_from_slice(&stored.size.to_le_bytes());
                }
                continue;
            }
            let left = self.left.get().checked_sub(1).ok_or(NotRead(Error::Damaged))?;
            self.left.set(left);
            if index != 0 && !(self.from.get()..self.to.get()).contains(&index) {
                return Err(NotRead(Error::Damaged));
            }
            self.device.read(core::slice::from_mut(block), BlockIdx(index)).map_err(|e| NotRead(Error::Card(e)))?;
            self.last.set(index);
            if !self.check(index, block) {
                return Err(NotRead(Error::Damaged));
            }
        }
        Ok(())
    }

    /// Never: whatever goes wrong here, the card stays as it is.
    fn write(&self, _: &[Block], _: BlockIdx) -> Result<(), Self::Error> {
        Err(NotRead(Error::Damaged))
    }

    fn num_blocks(&self) -> Result<BlockCount, Self::Error> {
        Ok(BlockCount(self.to.get()))
    }
}

struct NoTime;
impl TimeSource for NoTime {
    fn get_timestamp(&self) -> Timestamp {
        Timestamp { year_since_1970: 0, zero_indexed_month: 0, zero_indexed_day: 0, hours: 0, minutes: 0, seconds: 0 }
    }
}

/// What can be open at the same time: a game can be loaded while the list is read.
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Folder,
    File,
}

pub struct Files<D: BlockDevice> {
    manager: VolumeManager<Guard<D>, NoTime, 1, 2, 1>,
    root: RawDirectory,
    open: [Option<(RawFile, Stored)>; 2],
    /// More blocks for the next reading, which follows a file from its beginning.
    way: u32,
}

impl<D: BlockDevice> Files<D> {
    /// Reads a few blocks: what the partition looks like.
    pub fn new(device: D) -> Result<Self, Error<D::Error>> {
        let guard = Guard {
            device, from: Cell::new(0), to: Cell::new(0), fat32: Cell::new(false), left: Cell::new(FEW_BLOCKS), last: Cell::new(0), instead: Cell::new(None),
        };
        let manager = VolumeManager::new_with_limits(guard, NoTime, 1);
        // Never closed: closing writes to the card.
        let volume = manager.open_raw_volume(VolumeIdx(0))?;
        let root = manager.open_root_dir(volume)?;
        Ok(Self { manager, root, open: [None; 2], way: 0 })
    }

    /// The first cluster of a folder in the root folder. In one piece.
    pub(crate) fn find_folder(&self, name: &str) -> Result<Option<u32>, Error<D::Error>> {
        self.manager.device(|guard| guard.left.set(ROOT_BLOCKS));
        let entry = match self.manager.find_directory_entry(self.root, name) {
            Err(embedded_sdmmc::Error::NotFound) => return Ok(None),
            entry => entry?,
        };
        // The library keeps the cluster to itself.
        let mut block = [Block::new()];
        self.manager.device(|guard| {
            guard.left.set(1);
            guard.read(&mut block, entry.entry_block)
        }).map_err(|NotRead(e)| e)?;
        let entry = block[0].as_chunks::<{ folder::ENTRY }>().0.get(entry.entry_offset as usize / folder::ENTRY).ok_or(Error::Damaged)?;
        Ok(folder::is_folder(entry).then(|| folder::cluster(entry, self.is_fat32())))
    }

    pub(crate) fn is_fat32(&self) -> bool {
        self.manager.device(|guard| guard.fat32.get())
    }

    /// The block of the card that was read last. After a step of a `Load` it is one of the file.
    pub fn last_block(&self) -> u32 {
        self.manager.device(|guard| guard.last.get())
    }

    /// Somebody has changed something else on the card. A file that loads goes on where it is, as its chain is still the same; a folder may not be.
    pub fn others_wrote(&mut self) {
        self.close(Slot::Folder);
        // Asking for the device makes the library forget the block it has.
        self.manager.device(|_| ());
    }

    /// The file that loads isn't where it was: whoever goes on with it looks for its place from the beginning.
    pub fn lose_place(&mut self) {
        self.close(Slot::File);
    }

    pub(crate) fn open_folder(&mut self, cluster: u32) -> Result<(), Error<D::Error>> {
        self.open(Slot::Folder, Stored::new(cluster, FOLDER_SIZE))
    }

    fn open(&mut self, slot: Slot, stored: Stored) -> Result<(), Error<D::Error>> {
        self.close(slot);
        // The library panics for numbers beyond what a FAT can have.
        if !CLUSTERS.contains(&stored.cluster) {
            return Err(Error::Damaged);
        }
        // Asking for the device also makes the library forget the block it has.
        self.manager.device(|guard| guard.instead.set(Some([stored; 2])));
        let file = self.manager.open_file_in_dir(self.root, NAMES[slot as usize], Mode::ReadOnly);
        self.manager.device(|guard| guard.instead.set(None));
        self.open[slot as usize] = Some((file?, stored));
        Ok(())
    }

    fn go_to(&mut self, slot: Slot, at: usize) -> Result<(), Error<D::Error>> {
        let (file, _) = self.open[slot as usize].ok_or(Error::Damaged)?;
        // At most one for each link: clusters of one block that lie all over the card.
        self.way = (at / Block::LEN) as u32;
        self.manager.file_seek_from_start(file, at as u32).map_err(|_| Error::Damaged)
    }

    fn is_open(&self, slot: Slot, stored: Stored) -> bool {
        self.open[slot as usize].is_some_and(|(_, s)| s == stored)
    }

    pub(crate) fn close(&mut self, slot: Slot) {
        if let Some((file, _)) = self.open[slot as usize].take() {
            let _ = self.manager.close_file(file);
        }
    }

    /// The next block of what is open. `None` at the end, for a file that is shorter than it should be too.
    pub(crate) fn read(&mut self, slot: Slot, data: &mut [u8]) -> Result<Option<usize>, Error<D::Error>> {
        let (file, _) = self.open[slot as usize].ok_or(Error::Damaged)?;
        let blocks = FEW_BLOCKS + core::mem::take(&mut self.way);
        self.manager.device(|guard| guard.left.set(blocks));
        match self.manager.read(file, data) {
            Ok(0) | Err(embedded_sdmmc::Error::EndOfFile) => Ok(None),
            Ok(n) => Ok(Some(n)),
            Err(e) => Err(e.into()),
        }
    }
}

/// A file on its way into memory. One at a time.
#[derive(Debug)]
pub struct Load {
    stored: Stored,
    got: usize,
    open: bool,
}

impl Load {
    pub const fn new(stored: Stored) -> Self {
        Self { stored, got: 0, open: false }
    }

    pub fn len(&self) -> usize {
        self.stored.size as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stored(&self) -> Stored {
        self.stored
    }

    /// For whoever reads by other means: the part of the buffer that is still to be filled. `None`: the buffer is too small.
    pub fn rest<'b>(&self, buffer: &'b mut [u8]) -> Option<&'b mut [u8]> {
        buffer.get_mut(self.got..self.len())
    }

    /// So much of `rest` is there now. True: the file is complete.
    pub fn add(&mut self, bytes: usize) -> bool {
        self.got = (self.got + bytes).min(self.len());
        self.got == self.len()
    }

    /// Bytes that are there.
    pub fn got(&self) -> usize {
        self.got
    }

    /// Reads one more block to its place in `buffer`, which has to be the same every time. True when the file is complete:
    /// it is in the first `len()` bytes then.
    pub fn step<D: BlockDevice>(&mut self, files: &mut Files<D>, buffer: &mut [u8]) -> Result<bool, Error<D::Error>> {
        let buffer = buffer.get_mut(..self.len()).ok_or(Error::TooLarge)?;
        if self.got == buffer.len() {
            files.close(Slot::File);
            return Ok(true);
        }
        // Whoever writes to the card makes all others forget theirs, and another one may load beside this: on from where it was.
        if !self.open || !files.is_open(Slot::File, self.stored) {
            files.open(Slot::File, self.stored)?;
            files.go_to(Slot::File, self.got)?;
            self.open = true;
        }
        let end = (self.got + Block::LEN).min(buffer.len());
        self.got += files.read(Slot::File, &mut buffer[self.got..end])?.ok_or(Error::Damaged)?;
        Ok(self.got == buffer.len())
    }
}
