//! The room of a file on the card, without writing what is in it.
//!
//! embedded-sdmmc knows how to make a file, but neither how to make one without contents nor where it lies. So it writes blocks
//! full of a mark, and a device between it and the card keeps these back and notes where they were to go.

use crate::BLOCK;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx, Error, Mode, TimeSource, VolumeIdx, VolumeManager};

/// Blocks one after the other on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub count: u32,
}

/// Where a file's blocks are, in their order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room(pub Vec<Run>);

impl Room {
    pub fn blocks(&self) -> usize {
        self.0.iter().map(|r| r.count as usize).sum()
    }

    fn push(&mut self, block: u32) {
        match self.0.last_mut() {
            Some(run) if run.start + run.count == block => run.count += 1,
            _ => self.0.push(Run { start: block, count: 1 }),
        }
    }

    /// The part of the file from block `at` that lies in one piece: its place, and how many.
    pub fn at(&self, mut at: usize) -> Option<Run> {
        for run in &self.0 {
            if at < run.count as usize {
                return Some(Run { start: run.start + at as u32, count: run.count - at as u32 });
            }
            at -= run.count as usize;
        }
        None
    }
}

struct Noting<D> {
    device: D,
    room: RefCell<Room>,
    /// Nothing at all is written.
    dry: Cell<bool>,
}

/// No table of a file system and no folder looks like this.
const fn mark() -> [u8; BLOCK] {
    let mut mark = [0; BLOCK];
    let mut i = 0;
    while i < BLOCK {
        mark[i] = (i * 151 + i / 256 * 89 + 77) as u8;
        i += 1;
    }
    mark
}
const MARK: [u8; BLOCK] = mark();

impl<D: BlockDevice> BlockDevice for Noting<D> {
    type Error = D::Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), D::Error> {
        self.device.read(blocks, start)
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), D::Error> {
        for (block, i) in blocks.iter().zip(start.0..) {
            if block.contents == MARK {
                self.room.borrow_mut().push(i);
            } else if !self.dry.get() {
                self.device.write(core::slice::from_ref(block), BlockIdx(i))?;
            }
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, D::Error> {
        self.device.num_blocks()
    }
}

/// Finds the file `folders/name` in the first partition, with room for `blocks`; makes it, or makes it larger, if it has to be.
/// A file that is large enough isn't touched.
pub fn reserve<D: BlockDevice, T: TimeSource>(device: D, time: T, folders: &[&str], name: &str, blocks: usize) -> Result<Room, Error<D::Error>> {
    let manager = VolumeManager::<_, _, 4, 4, 1>::new_with_limits(Noting { device, room: RefCell::default(), dry: Cell::new(false) }, time, 1);
    let volume = manager.open_volume(VolumeIdx(0))?;
    let mut folder = volume.open_root_dir()?;
    for name in folders {
        match folder.make_dir_in_dir(*name) {
            Ok(()) | Err(Error::DirAlreadyExists) => {}
            Err(e) => return Err(e),
        }
        folder.change_dir(*name)?;
    }
    let file = folder.open_file_in_dir(name, Mode::ReadWriteCreateOrAppend)?;
    // Not only for speed: nothing in the tables may change without need.
    let dry = file.length() as usize >= blocks * BLOCK;
    manager.device(|d| d.dry.set(dry));
    file.seek_from_start(0)?;
    for _ in 0..blocks {
        file.write(&MARK)?;
    }
    file.close()?;
    Ok(manager.device(|d| d.room.take()))
}
