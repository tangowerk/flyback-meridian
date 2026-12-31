//! What hangs on the SCSI bus: hard disks and CD-ROM drives. They know their commands, and ask the owner of the machine for sectors.

use luneo_beam_keep::{Keep, Keeper, kept};
use alloc::vec::Vec;

pub const SECTOR: usize = 512;

/// Whole sectors of 512 bytes, also of a CD, at most 64 KB at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Read { from: u64, len: usize },
    Write { from: u64, data: Vec<u8> },
}

/// What comes of a command.
#[derive(Clone, Debug)]
pub enum Next {
    /// Bytes for the machine, then the status.
    Send(Vec<u8>),
    /// So many from the machine.
    Take(usize),
    Ask(Asked),
    Done(u8),
}

const GOOD: u8 = 0;
const CHECK: u8 = 2;

/// Why something didn't work: key and code of the answer to REQUEST SENSE.
const NOT_READY: (u8, u8) = (2, 0x3A);
const BROKEN: (u8, u8) = (4, 0x44);
const NO_COMMAND: (u8, u8) = (5, 0x20);
const NO_PLACE: (u8, u8) = (5, 0x21);
const NO_FIELD: (u8, u8) = (5, 0x24);
const CHANGED: (u8, u8) = (6, 0x28);
const PROTECTED: (u8, u8) = (7, 0x27);

/// More at once than any system asks for: 8 MB.
const MOST: u64 = 0x4000;

#[derive(Clone, Debug)]
pub struct Drive {
    is_cd: bool,
    /// Of 512 bytes. 0: no disk is in it.
    sectors: u64,
    /// Bytes of a block as the machine counts them.
    block: u32,
    sense: (u8, u8),
    /// How large the disk is that the machine has thrown out. It lies in the tray, and goes back in when the machine starts again.
    thrown_out: u64,
    /// Somebody has put another disk in, and that isn't told yet.
    changed: bool,
    command: [u8; 12],
}

impl Drive {
    pub fn new(is_cd: bool, sectors: u64) -> Self {
        Self { is_cd, sectors, block: if is_cd { 2048 } else { 512 }, sense: (0, 0), thrown_out: 0, changed: false, command: [0; 12] }
    }

    /// The bus was reset: blocks are as long as at the beginning. Mac OS 8.1 throws out the CD it starts from when it has to start again with
    /// 32 bit addresses.
    pub fn reset(&mut self) {
        self.block = if self.is_cd { 2048 } else { 512 };
        self.sense = (0, 0);
        if self.sectors == 0 {
            self.sectors = core::mem::take(&mut self.thrown_out);
        }
    }

    /// Another disk, or none.
    pub fn insert(&mut self, sectors: u64) {
        (self.sectors, self.thrown_out) = (sectors, 0);
        self.block = if self.is_cd { 2048 } else { 512 };
        self.changed = sectors != 0;
    }

    fn fail(&mut self, why: (u8, u8)) -> Next {
        self.sense = why;
        Next::Done(CHECK)
    }

    fn cut(mut data: Vec<u8>, len: usize) -> Next {
        data.truncate(len);
        if data.is_empty() { Next::Done(GOOD) } else { Next::Send(data) }
    }

    /// Bytes of a command by its first one.
    pub fn length(first: u8) -> usize {
        match first >> 5 {
            0 => 6,
            1 | 2 | 6 => 10,
            _ => 12,
        }
    }

    /// Whether a disk is in it.
    pub fn is_full(&self) -> bool {
        self.sectors != 0
    }

    pub fn command(&mut self, command: &[u8]) -> Next {
        self.command = [0; 12];
        let len = command.len().min(12);
        self.command[..len].copy_from_slice(&command[..len]);
        let c = self.command;
        let long = |at: usize| u32::from_be_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]);
        let short = |at: usize| u16::from_be_bytes([c[at], c[at + 1]]) as usize;
        let is_empty = self.sectors == 0;
        match c[0] {
            // What a drive without a disk can do as well.
            0x03 => {
                let (key, code) = core::mem::take(&mut self.sense);
                let mut data = alloc::vec![0; 18];
                (data[0], data[2], data[7], data[12]) = (0x70, key, 10, code);
                Self::cut(data, if c[4] == 0 { 4 } else { c[4] as usize })
            }
            0x12 => Self::cut(self.about(), c[4] as usize),
            _ if core::mem::take(&mut self.changed) => self.fail(CHANGED),
            0x1E | 0x01 | 0x0B | 0x2B | 0x16 | 0x17 => Next::Done(GOOD),
            0x1B => {
                if c[4] & 3 == 2 && self.is_cd && self.sectors != 0 {
                    self.thrown_out = core::mem::take(&mut self.sectors);
                }
                Next::Done(GOOD)
            }
            // Apple's driver asks an empty drive, too, who has made it, and never comes back to one that doesn't say so.
            0x15 => if c[4] == 0 { Next::Done(GOOD) } else { Next::Take(c[4] as usize) },
            0x1A => match self.pages(c[2] & 0x3F) {
                Some(data) => Self::cut(data, c[4] as usize),
                None => self.fail(NO_FIELD),
            },
            _ if is_empty => self.fail(NOT_READY),
            0x00 | 0x2F | 0x04 | 0x07 => Next::Done(GOOD),
            0x25 => {
                let blocks = self.sectors * SECTOR as u64 / self.block as u64;
                let mut data = ((blocks.max(1) - 1) as u32).to_be_bytes().to_vec();
                data.extend(self.block.to_be_bytes());
                Next::Send(data)
            }
            0x08 => self.read(((c[1] & 31) as u64) << 16 | short(2) as u64, if c[4] == 0 { 256 } else { c[4] as u64 }),
            0x28 => self.read(long(2) as u64, short(7) as u64),
            0xA8 => self.read(long(2) as u64, long(6) as u64),
            0x0A | 0x2A | 0x2E if self.is_cd => self.fail(PROTECTED),
            0x0A | 0x2A | 0x2E => match self.place() {
                Some((_, 0)) => Next::Done(GOOD),
                Some((_, n)) => Next::Take(n as usize * SECTOR),
                None => self.fail(NO_PLACE),
            },
            0x43 if self.is_cd => {
                // Which list: newer drives have it in the third byte, older ones in the last.
                let kind = if c[2] & 15 != 0 { c[2] & 15 } else { c[9] >> 6 };
                let data = self.contents(c[1] & 2 != 0, c[6], kind);
                Self::cut(data, short(7))
            }
            0x42 if self.is_cd => {
                let mut data = alloc::vec![0, 0x15, 0, 0];
                data.resize(16, 0);
                Self::cut(data, short(7))
            }
            _ => self.fail(NO_COMMAND),
        }
    }

    /// Of a command that writes: from which sector, and how many.
    fn place(&self) -> Option<(u64, u64)> {
        let c = self.command;
        let (from, n) = if c[0] == 0x0A {
            ((c[1] as u64 & 31) << 16 | (c[2] as u64) << 8 | c[3] as u64, if c[4] == 0 { 256 } else { c[4] as u64 })
        } else {
            (u32::from_be_bytes([c[2], c[3], c[4], c[5]]) as u64, u16::from_be_bytes([c[7], c[8]]) as u64)
        };
        let each = self.block as u64 / SECTOR as u64;
        ((from + n) * each <= self.sectors && n * each <= MOST).then_some((from * each, n * each))
    }

    fn read(&mut self, from: u64, n: u64) -> Next {
        let each = self.block as u64 / SECTOR as u64;
        if n == 0 {
            return Next::Done(GOOD);
        }
        if (from + n) * each > self.sectors || n * each > MOST {
            return self.fail(NO_PLACE);
        }
        Next::Ask(Asked::Read { from: from * each, len: (n * each) as usize * SECTOR })
    }

    /// The bytes that it wanted have come.
    pub fn taken(&mut self, data: Vec<u8>) -> Next {
        if self.command[0] == 0x15 {
            // MODE SELECT: only the length of a block counts, that of a CD may be 512.
            if data.len() >= 12 && data[3] == 8 && self.is_cd {
                let block = u32::from_be_bytes([0, data[9], data[10], data[11]]);
                if matches!(block, 512 | 1024 | 2048) {
                    self.block = block;
                }
            }
            return Next::Done(GOOD);
        }
        match self.place() {
            Some((from, n)) if n as usize * SECTOR == data.len() => Next::Ask(Asked::Write { from, data }),
            _ => self.fail(NO_PLACE),
        }
    }

    /// The owner has read or written. `None`: it didn't work.
    pub fn answered(&mut self, data: Option<Vec<u8>>) -> Next {
        match data {
            None => self.fail(BROKEN),
            Some(data) if data.is_empty() => Next::Done(GOOD),
            Some(data) => Next::Send(data),
        }
    }

    fn about(&self) -> Vec<u8> {
        // The systems' own drivers and tools look for drives by these names. Of this hard disk they take the size that it says itself.
        let mut data = alloc::vec![if self.is_cd { 5 } else { 0 }, if self.is_cd { 0x80 } else { 0 }, 2, 2, 31, 0, 0, 0];
        data.extend(if self.is_cd { b"SONY    CD-ROM CDU-8003A1.9a" } else { b"SEAGATE ST1480          1.0 " });
        data
    }

    fn pages(&self, page: u8) -> Option<Vec<u8>> {
        let blocks = (self.sectors * SECTOR as u64 / self.block as u64) as u32;
        let mut data = alloc::vec![0, 0, if self.is_cd { 0x80 } else { 0 }, 8];
        data.extend((blocks & 0xFF_FFFF).to_be_bytes());
        data.extend(self.block.to_be_bytes());
        let mut one = |n: u8, bytes: &[u8]| {
            data.extend([n, bytes.len() as u8]);
            data.extend(bytes);
        };
        let all = page == 0x3F;
        let mut known = all || page == 0;
        if all || page == 1 {
            one(1, &[0; 10]);
            known = true;
        }
        if !self.is_cd && (all || page == 3) {
            let mut v = [0; 22];
            (v[9], v[10]) = (63, 2);
            one(3, &v);
            known = true;
        }
        if !self.is_cd && (all || page == 4) {
            let cylinders = (blocks / (63 * 16)).to_be_bytes();
            let mut v = [0; 22];
            v[..3].copy_from_slice(&cylinders[1..]);
            v[3] = 16;
            one(4, &v);
            known = true;
        }
        if self.is_cd && (all || page == 14) {
            one(14, &[4, 0, 0, 0, 0, 75, 1, 255, 2, 255, 0, 0, 0, 0]);
            known = true;
        }
        if all || page == 0x30 {
            one(0x30, b"APPLE COMPUTER, INC   ");
            known = true;
        }
        data[0] = data.len() as u8 - 1;
        known.then_some(data)
    }

    /// Of the CD: one track with data.
    fn contents(&self, msf: bool, first: u8, kind: u8) -> Vec<u8> {
        let time = |block: u32| [0, ((block + 150) / 4500) as u8, ((block + 150) / 75 % 60) as u8, ((block + 150) % 75) as u8];
        let place = |block: u32| if msf { time(block) } else { block.to_be_bytes() };
        let end = (self.sectors / 4) as u32;
        let mut data = alloc::vec![0, 0, 1, 1];
        if kind == 2 {
            // As it stands on the disc: the first track, the last one, the end, and every track.
            for (point, at) in [(0xA0, [0, 1, 0, 0]), (0xA1, [0, 1, 0, 0]), (0xA2, time(end)), (1, time(0))] {
                data.extend([1, 0x14, 0, point, 0, 0, 0]);
                data.extend(at);
            }
        } else if kind == 1 || first <= 1 {
            data.extend([0, 0x14, 1, 0]);
            data.extend(place(0));
        }
        if kind == 0 {
            data.extend([0, 0x14, 0xAA, 0]);
            data.extend(place(end));
        }
        data[1] = data.len() as u8 - 2;
        data
    }
}

kept!(Drive { is_cd sectors block sense thrown_out changed command });

impl Default for Drive {
    fn default() -> Self {
        Self::new(false, 0)
    }
}

impl Drive {
    pub fn is_possible(&self) -> bool {
        let is_disk = |n: u64| n < 1 << 40;
        (if self.is_cd { matches!(self.block, 512 | 1024 | 2048) } else { self.block == 512 }) && is_disk(self.sectors) && is_disk(self.thrown_out)
    }

    /// Whether it is a drive for CDs, and how large the disk in it or in its tray is.
    pub fn kind(&self) -> (bool, u64) {
        (self.is_cd, self.sectors.max(self.thrown_out))
    }
}

impl Default for Asked {
    fn default() -> Self {
        Self::Read { from: 0, len: 0 }
    }
}

impl Keep for Asked {
    fn keep(&mut self, k: &mut Keeper) {
        let mut writes = matches!(self, Self::Write { .. });
        writes.keep(k);
        if writes != matches!(self, Self::Write { .. }) {
            *self = Self::Write { from: 0, data: Vec::new() };
        }
        match self {
            Self::Read { from, len } => {
                from.keep(k);
                len.keep(k);
            }
            Self::Write { from, data } => {
                from.keep(k);
                data.keep(k);
            }
        }
    }
}
