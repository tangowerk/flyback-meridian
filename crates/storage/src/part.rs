//! One volume of a medium, as a card with one partition: `flyback_files::Files` can't reach anything else.

use crate::{Disk, Error};
use alloc::rc::Rc;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use flyback_files::Device;

/// Blocks in one step of whoever uses the files.
const MANY: usize = 64;

#[derive(Clone)]
pub struct Part {
    disk: Rc<Disk>,
    from: u64,
    len: u32,
    writable: bool,
}

impl Part {
    pub(crate) fn new(disk: Rc<Disk>, from: u64, len: u32, writable: bool) -> Self {
        Self { disk, from, len, writable }
    }

    /// Its first block on the medium.
    pub fn from(&self) -> u64 {
        self.from
    }

    pub fn disk(&self) -> &Rc<Disk> {
        &self.disk
    }

    /// Where a block is on the medium. The first one is made up here.
    fn place(&self, at: BlockIdx) -> Option<u64> {
        at.0.checked_sub(1).filter(|i| *i < self.len).map(|i| self.from + i as u64)
    }
}

impl BlockDevice for Part {
    type Error = Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Error> {
        for (block, index) in blocks.iter_mut().zip(start.0..) {
            if index == 0 {
                block.contents = [0; 512];
                block.contents[450] = 0x0C;
                block.contents[454..458].copy_from_slice(&1u32.to_le_bytes());
                block.contents[458..462].copy_from_slice(&self.len.to_le_bytes());
                block.contents[510..].copy_from_slice(&[0x55, 0xAA]);
                continue;
            }
            let at = self.place(BlockIdx(index)).ok_or(Error::Read)?;
            if !self.disk.read(at, &mut block.contents)? {
                return Err(Error::Read);
            }
        }
        Ok(())
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Error> {
        if !self.writable {
            return Err(Error::Protected);
        }
        for (block, index) in blocks.iter().zip(start.0..) {
            self.disk.write(self.place(BlockIdx(index)).ok_or(Error::Write)?, &block.contents)?;
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, Error> {
        Ok(BlockCount(self.len.saturating_add(1)))
    }
}

impl Device for Part {
    fn stored(&self) -> Result<bool, Error> {
        self.disk.has_room()
    }

    fn fetch(&self, blocks: &mut [Block], at: BlockIdx) -> Result<bool, Error> {
        self.disk.why_dead().map_or(Ok(()), Err)?;
        for index in at.0..at.0.saturating_add(blocks.len() as u32) {
            if index > 0 && !self.disk.is_there(self.place(BlockIdx(index)).ok_or(Error::Read)?)? {
                return Ok(false);
            }
        }
        self.read(blocks, at).map(|()| true)
    }

    /// They only go to memory and come from there.
    fn reads(&self) -> usize {
        MANY
    }

    /// Nobody copies them.
    fn writes(&self) -> usize {
        MANY * 16
    }

    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> Result<(), Error> {
        let last = at.0.checked_add(count as u32).and_then(|end| self.place(BlockIdx(end.checked_sub(1)?)));
        match (self.place(at).filter(|_| self.writable), last) {
            (Some(place), Some(_)) => self.disk.write_many(place, count as u32, data, from),
            _ if !self.writable => Err(Error::Protected),
            _ => Err(Error::Write),
        }
    }

    fn is_lazy(&self, _: usize) -> bool {
        true
    }

    fn barrier(&self) {
        self.disk.barrier();
    }
}
