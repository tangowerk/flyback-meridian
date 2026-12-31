//! A ROM of our own for the Macintosh, as Apple's isn't here: it shows colours, reads and writes its hard disk, reads two CDs, and then counts.

use alloc::{vec, vec::Vec};

const ROM: usize = 1 << 20;

const SCSI: u32 = 0x50F1_0000;
const VIDEO: u32 = 0xF980_0000;
const VRAM: u32 = 0xF900_0000;

/// Where what was read is: sector 2 of the hard disk, the first ones of both CDs.
pub const FROM_DISK: usize = 0x2000;
pub const FROM_CDS: [usize; 2] = [0x3000, 0x4000];
/// What is counted up, as fast as it can, once all that is done.
pub const COUNTER: usize = 0x1000;

/// Writes the instructions of a 68040 one after the other.
#[derive(Default)]
struct Code(Vec<u8>);

impl Code {
    fn words(&mut self, words: &[u16]) {
        words.iter().for_each(|w| self.0.extend(w.to_be_bytes()));
    }

    fn at(&mut self, words: &[u16], at: u32) {
        self.words(words);
        self.0.extend(at.to_be_bytes());
    }

    /// MOVE.B #v,at
    fn put(&mut self, at: u32, v: u8) {
        self.at(&[0x13FC, v as u16], at);
    }

    /// MOVE.L #v,at
    fn put_long(&mut self, at: u32, v: u32) {
        self.at(&[0x23FC, (v >> 16) as u16, v as u16], at);
    }

    /// A branch with this condition back to there.
    fn back(&mut self, branch: u16, to: usize) {
        let way = to as i32 - (self.0.len() as i32 + 2);
        self.words(&[branch, way as i16 as u16]);
    }

    /// Waits until the SCSI chip has something to say. Its status is in D0 then.
    fn wait(&mut self) {
        let here = self.0.len();
        // MOVE.B status,D0; BPL.W; then what it was about: TST.B.
        self.at(&[0x1039], SCSI + 0x40);
        self.back(0x6A00, here);
        self.at(&[0x4A39], SCSI + 0x50);
    }

    fn begin(&mut self, drive: u8, command: &[u8]) {
        self.put(SCSI + 0x30, 1);
        self.put(SCSI + 0x40, drive);
        command.iter().for_each(|b| self.put(SCSI + 0x20, *b));
        self.put(SCSI + 0x30, 0x41);
        self.wait();
    }

    fn end(&mut self) {
        self.put(SCSI + 0x30, 0x11);
        self.wait();
        (0..2).for_each(|_| self.at(&[0x4A39], SCSI + 0x20));
        self.put(SCSI + 0x30, 0x12);
        self.wait();
    }

    /// So many bytes the fast way: from the drive to `ram`, or the other way.
    fn transfer(&mut self, bytes: u16, ram: usize, writes: bool) {
        self.put(SCSI, bytes as u8);
        self.put(SCSI + 0x10, (bytes >> 8) as u8);
        self.put(SCSI + 0x30, 0x90);
        // LEA ram,A0; LEA port,A1; MOVE.W #n,D1
        self.at(&[0x41F9], ram as u32);
        self.at(&[0x43F9], SCSI + 0x100);
        self.words(&[0x323C, bytes / 2 - 1]);
        let here = self.0.len();
        // MOVE.W (A0)+,(A1) or MOVE.W (A1),(A0)+; DBRA D1
        self.words(&[if writes { 0x3298 } else { 0x30D1 }]);
        self.back(0x51C9, here);
        self.wait();
    }

    /// Reads from a CD until there is one.
    fn read_cd(&mut self, drive: u8, ram: usize) {
        let again = self.0.len();
        self.begin(drive, &[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        // ANDI.B #7,D0; SUBQ.B #1,D0; MOVE.B D0,D7; BNE over the transfer.
        self.words(&[0x0200, 7, 0x5300, 0x1E00, 0x6600, 0]);
        let from = self.0.len();
        self.transfer(2048, ram, false);
        let way = (self.0.len() - from + 2) as u16;
        self.0[from - 2..from].copy_from_slice(&way.to_be_bytes());
        self.end();
        // TST.B D7; BNE
        self.words(&[0x4A07]);
        self.back(0x6600, again);
    }
}

pub fn rom() -> Vec<u8> {
    let mut c = Code::default();
    // 640 points in a line, 256 colours: the first is blue, the second white.
    [(0, 0), (4, 0), (8, 160), (0x220, 0x18), (0x200, 0), (0x210, 0), (0x210, 0), (0x210, 255), (0x210, 255), (0x210, 255), (0x210, 255)].iter().for_each(|(reg, v)| c.put_long(VIDEO + reg, *v));
    // Four white points at the beginning of line 2.
    c.put_long(VRAM + 1280, 0x0101_0101);
    c.begin(0, &[8, 0, 0, 2, 1, 0]);
    c.transfer(512, FROM_DISK, false);
    c.end();
    // Sector 3 gets the opposite: LEA, MOVE.W #127,D1, then NOT.L (A0)+ and DBRA.
    c.at(&[0x41F9], FROM_DISK as u32);
    c.words(&[0x323C, 127]);
    let here = c.0.len();
    c.words(&[0x4698]);
    c.back(0x51C9, here);
    c.begin(0, &[0x0A, 0, 0, 3, 1, 0]);
    c.transfer(512, FROM_DISK, true);
    c.end();
    // The second CD comes when a Finder is there.
    c.put_long(0x910, u32::from_be_bytes(*b"\x06Fin"));
    c.put_long(0x914, u32::from_be_bytes(*b"der\0"));
    c.read_cd(3, FROM_CDS[0]);
    c.read_cd(4, FROM_CDS[1]);
    // Counts, and shows the lowest byte in line 0: ADDQ.L #1,counter; MOVE.B counter+3,vram; BRA.
    let here = c.0.len();
    c.at(&[0x52B9], COUNTER as u32);
    c.at(&[0x13F9], COUNTER as u32 + 3);
    c.0.extend(VRAM.to_be_bytes());
    c.back(0x6000, here);

    let mut rom = vec![0; ROM];
    rom[4..8].copy_from_slice(&[0x40, 0, 0, 8]);
    rom[8..][..c.0.len()].copy_from_slice(&c.0);
    let sum = rom[4..].as_chunks::<2>().0.iter().fold(0u32, |sum, w| sum.wrapping_add(u16::from_be_bytes(*w) as u32));
    rom[..4].copy_from_slice(&sum.to_be_bytes());
    rom
}

/// A hard disk with numbers in it, one that a system could be on, or an empty one.
pub fn disk(is_formatted: bool) -> Vec<u8> {
    let mut disk: Vec<u8> = (0..1u32 << 20).map(|i| (i * 7 + (i >> 9)) as u8).collect();
    disk[..2].copy_from_slice(if is_formatted { b"ER" } else { &[0; 2] });
    disk
}

pub fn cd(n: u8) -> Vec<u8> {
    (0..1u32 << 18).map(|i| (i >> 3) as u8 ^ n).collect()
}
