//! What one start tells the next, in a block of the old partition that belongs to no file and no file system: between the copy of the boot block
//! and the table.

use crate::{BLOCK, Disk, Error, Reason, Result, table::Place, whole};

/// mkfs.fat leaves 32 blocks before the table, and uses the first eight. Windows has its loader in the thirteenth.
const AT: u32 = 20;
const NAME: &[u8; 16] = b"luneo-beam grow\0";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// A person has asked for it.
    pub wanted: bool,
    pub tries: u8,
    pub last: Option<Reason>,
}

fn sum(data: &[u8]) -> u32 {
    data.iter().fold(0x811C_9DC5, |s, b| (s ^ *b as u32).wrapping_mul(0x0100_0193))
}

impl Note {
    /// A block that holds something else is no note.
    pub fn read<D: Disk>(disk: &mut D, old: Place) -> Result<Self, D::Error> {
        let block = whole(disk, old.from + AT)?;
        if block[..16] != *NAME || block[20..24] != sum(&block[..20]).to_le_bytes() {
            return Ok(Self::default());
        }
        Ok(Self { wanted: block[16] != 0, tries: block[17], last: Reason::ALL.into_iter().find(|r| *r as u8 == block[18]) })
    }

    pub fn write<D: Disk>(self, disk: &mut D, old: Place) -> Result<(), D::Error> {
        let first = whole(disk, old.from)?;
        // `Volume::read` has seen it, but this block is one of the old partition: twice is better.
        if u16::from_le_bytes([first[14], first[15]]) as u32 <= AT || first[510..] != [0x55, 0xAA] {
            return Err(Reason::OtherTable.into());
        }
        let mut block = [0; BLOCK];
        block[..16].copy_from_slice(NAME);
        (block[16], block[17], block[18]) = (self.wanted as u8, self.tries, self.last.map_or(0, |r| r as u8));
        let sum = sum(&block[..20]);
        block[20..24].copy_from_slice(&sum.to_le_bytes());
        disk.write(old.from + AT, &block).and_then(|()| disk.settle()).map_err(Error::Disk)
    }
}
