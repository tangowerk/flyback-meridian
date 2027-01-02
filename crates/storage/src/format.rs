//! Makes a medium new: a table with one partition or two, and an empty file system in each.
//!
//! The table is an MBR, as every PC, TV set, camera and the firmware of a Raspberry Pi reads it; what it can't tell, more than 2 TB, nobody here
//! could use anyway. The old table goes first and the new one comes last, each stored before anything else is written: if the power
//! goes in the middle there is nothing on the medium that looks as if it could be used.

use crate::{Disk, Error, pause};
use alloc::{boxed::Box, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use core::cell::Cell;
use flyback_files::exfat;

type Block = [u8; 512];

/// 4 MB: partitions and their first cluster begin at such a place, as flash memory wants it.
const ALIGN: u32 = 8192;
/// Smaller ones aren't worth it, and a FAT32 needs a number of clusters: 64 MB, as they are sold.
const LEAST: u64 = 60_000_000 / 512;
/// At the end of the medium, for the second copy of an old GPT.
const END: u64 = 34;
const MB: u32 = 2048;
/// Zeros that are handed over at once.
const PIECE: u32 = 1024;
/// With fewer clusters it would be a FAT16.
const LEAST_FAT32: u32 = 65_525 + 100;
/// The table of upper and lower case that the specification of exFAT recommends, packed as it describes it.
const UPCASE: &[u8] = include_bytes!("upcase.bin");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fat32,
    Exfat,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Fat32 => "FAT32",
            Kind::Exfat => "exFAT",
        }
    }
}

/// The name of the small one, see `Plan::system`.
pub const SYSTEM: &str = "FLYBACK-SYS";
/// Firmware, two kernels, settings and apps are far less. Of a smaller medium it is a quarter.
const SYSTEM_LEN: u32 = 1024 * MB;
/// Else that quarter would be too small for a FAT32. Below 400 MB or so it hasn't room for all apps and the film: `bootdisk` says so.
const LEAST_TWO: u64 = 260 * MB as u64;

/// What is to be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub kind: Kind,
    /// Before it a small partition with FAT32, for the system: a Raspberry Pi starts from the first one that it can read.
    pub system: bool,
    /// See `label`.
    pub label: String,
    /// Any number: the volume is known by it.
    pub serial: u32,
}

/// The name as this kind of file system can have it.
pub fn label(kind: Kind, name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    match kind {
        _ if name.is_empty() => Err("a name is needed"),
        Kind::Fat32 if name.len() > 11 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b" -_".contains(&b)) => Err("a name for FAT32 has up to 11 letters, digits, spaces, - or _"),
        Kind::Fat32 => Ok(name.to_ascii_uppercase()),
        Kind::Exfat if name.encode_utf16().count() > 11 || name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)) => Err("a name has up to 11 letters, without / \\ : * ? \" < > |"),
        Kind::Exfat => Ok(name.to_string()),
    }
}

/// Where the partition is: `None` if the medium is too small.
fn place(blocks: u64) -> Option<(u32, u32)> {
    let end = (blocks.checked_sub(END)?.min(u32::MAX as u64) as u32) / ALIGN * ALIGN;
    (blocks >= LEAST).then_some((ALIGN, end - ALIGN))
}

/// The partitions with what is to be in each, or why that can't be.
fn parts(plan: &Plan, blocks: u64) -> Result<Vec<Part>, String> {
    let (from, len) = place(blocks).ok_or("it is too small: 64 MB are needed")?;
    let one = |from, len, plan: Plan| {
        let shape: Box<dyn Shape> = match plan.kind {
            Kind::Fat32 => Box::new(Fat32::new(len).ok_or("it is too small for FAT32")?),
            Kind::Exfat => Box::new(Exfat::new(len)),
        };
        Ok::<_, String>(Part { from, len, plan, shape })
    };
    if !plan.system {
        return Ok(vec![one(from, len, plan.clone())?]);
    }
    if blocks < LEAST_TWO {
        return Err("it is too small for two partitions: 260 MB are needed".into());
    }
    let small = SYSTEM_LEN.min(len / 4 / ALIGN * ALIGN);
    let system = Plan { kind: Kind::Fat32, system: false, label: SYSTEM.into(), serial: plan.serial.wrapping_add(1) };
    Ok(vec![one(from, small, system)?, one(from + small, len - small, plan.clone())?])
}

struct Part {
    from: u32,
    len: u32,
    plan: Plan,
    shape: Box<dyn Shape>,
}

/// Blocks to be written one after the other, and how far that is.
struct Writer<'a> {
    disk: &'a Disk,
    done: &'a Cell<(u64, u64)>,
}

impl Writer<'_> {
    async fn put(&self, at: u64, data: &Rc<[u8]>, count: u32) -> Result<(), Error> {
        while !self.disk.has_room()? {
            pause().await;
        }
        self.disk.write_many(at, count, data, 0)?;
        let (done, all) = self.done.get();
        self.done.set((done + count as u64, all));
        Ok(())
    }

    async fn block(&self, at: u64, block: &Block) -> Result<(), Error> {
        self.put(at, &Rc::from(&block[..]), 1).await
    }

    async fn zeros(&self, from: u64, count: u64) -> Result<(), Error> {
        let zeros: Rc<[u8]> = vec![0; PIECE as usize * 512].into();
        let mut at = 0;
        while at < count {
            let n = (count - at).min(PIECE as u64) as u32;
            self.put(from + at, &zeros, n).await?;
            at += n as u64;
            pause().await;
        }
        Ok(())
    }

    async fn bytes(&self, at: u64, bytes: &[u8]) -> Result<(), Error> {
        for (piece, i) in bytes.chunks(PIECE as usize * 512).zip(0..) {
            let mut data = piece.to_vec();
            data.resize(piece.len().next_multiple_of(512), 0);
            let count = (data.len() / 512) as u32;
            self.put(at + i * PIECE as u64, &data.into(), count).await?;
            pause().await;
        }
        Ok(())
    }

    /// All of it is on the medium before anything else.
    async fn store(&self) -> Result<(), Error> {
        self.disk.barrier();
        while !self.disk.is_stored()? {
            pause().await;
        }
        Ok(())
    }
}

fn put(b: &mut [u8], at: usize, value: &[u8]) {
    b[at..at + value.len()].copy_from_slice(value);
}

/// `done`: blocks that are written, and how many there will be.
pub(crate) async fn format(disk: Rc<Disk>, plan: Plan, done: Rc<Cell<(u64, u64)>>) -> Result<(), String> {
    let parts = parts(&plan, disk.about.blocks)?;
    let w = Writer { disk: &disk, done: &done };
    done.set((0, parts.iter().map(|p| p.shape.head() as u64 + 8).sum::<u64>() + ALIGN as u64 + END));
    let write = async {
        w.zeros(0, 1).await?;
        w.store().await?;
        // Whatever else says what this medium was: a second table, file systems without a partition. Then all that isn't contents.
        w.zeros(1, ALIGN as u64 - 1).await?;
        for p in &parts {
            w.zeros(p.from as u64, p.shape.head() as u64).await?;
        }
        w.zeros(disk.about.blocks - END, END).await?;
        w.store().await?;
        for p in &parts {
            for (at, data) in p.shape.blocks(p.from, &p.plan) {
                w.bytes(p.from as u64 + at as u64, &data).await?;
            }
        }
        w.store().await?;
        w.block(0, &table(&parts, plan.serial)).await?;
        w.store().await
    };
    write.await.map_err(|e| e.to_string())
}

fn table(parts: &[Part], serial: u32) -> Block {
    let mut b = [0; 512];
    put(&mut b, 440, &serial.to_le_bytes());
    // Places in cylinders and heads, which nobody has used for decades, say that they can't tell.
    for (p, at) in parts.iter().zip((446..).step_by(16)) {
        put(&mut b, at, &[0, 0xFE, 0xFF, 0xFF, if p.plan.kind == Kind::Fat32 { 0x0C } else { 0x07 }, 0xFE, 0xFF, 0xFF]);
        put(&mut b, at + 8, &p.from.to_le_bytes());
        put(&mut b, at + 12, &p.len.to_le_bytes());
    }
    put(&mut b, 510, &[0x55, 0xAA]);
    b
}

trait Shape {
    /// Blocks from the start of the partition on that are to be empty before `blocks` are written.
    fn head(&self) -> u32;
    /// What is to be written where, counted from the start of the partition `from`.
    fn blocks(&self, from: u32, plan: &Plan) -> Vec<(u32, Vec<u8>)>;
}

struct Fat32 {
    len: u32,
    per_cluster: u32,
    reserved: u32,
    table_len: u32,
    clusters: u32,
}

impl Fat32 {
    fn new(len: u32) -> Option<Self> {
        // As other systems choose it, 32 KB a little earlier. Never more than that: the bootloader of a Raspberry Pi is known to read those, and of larger ones nobody
        // says so. On 2 TB the tables have 256 MB each then, which nobody has to read as a whole.
        let per_cluster = match len / MB {
            ..264 => 1,
            264..8_300 => 8,
            8_300..16_600 => 16,
            _ => 64,
        };
        // A little too long, never too short.
        let table_len = (len / per_cluster + 2).div_ceil(128);
        let data = (32 + 2 * table_len).next_multiple_of(ALIGN);
        let clusters = len.checked_sub(data)? / per_cluster;
        (clusters >= LEAST_FAT32).then_some(Self { len, per_cluster, reserved: data - 2 * table_len, table_len, clusters })
    }
}

impl Shape for Fat32 {
    fn head(&self) -> u32 {
        self.reserved + 2 * self.table_len + self.per_cluster
    }

    fn blocks(&self, from: u32, plan: &Plan) -> Vec<(u32, Vec<u8>)> {
        let mut name = [b' '; 11];
        put(&mut name, 0, plan.label.as_bytes());
        let mut first = vec![0; 512];
        put(&mut first, 0, b"\xEB\x58\x90MSWIN4.1");
        put(&mut first, 11, &512u16.to_le_bytes());
        first[13] = self.per_cluster as u8;
        put(&mut first, 14, &(self.reserved as u16).to_le_bytes());
        (first[16], first[21]) = (2, 0xF8);
        put(&mut first, 24, &63u16.to_le_bytes());
        put(&mut first, 26, &255u16.to_le_bytes());
        put(&mut first, 28, &from.to_le_bytes());
        put(&mut first, 32, &self.len.to_le_bytes());
        put(&mut first, 36, &self.table_len.to_le_bytes());
        (first[44], first[48], first[50], first[64], first[66]) = (2, 1, 6, 0x80, 0x29);
        put(&mut first, 67, &plan.serial.to_le_bytes());
        put(&mut first, 71, &name);
        put(&mut first, 82, b"FAT32   ");
        // A PC that starts from it goes on with the next medium.
        put(&mut first, 90, &[0xCD, 0x18, 0xEB, 0xFE]);
        put(&mut first, 510, &[0x55, 0xAA]);
        let mut info = vec![0; 512];
        put(&mut info, 0, b"RRaA");
        put(&mut info, 484, b"rrAa");
        put(&mut info, 488, &(self.clusters - 1).to_le_bytes());
        put(&mut info, 492, &3u32.to_le_bytes());
        put(&mut info, 510, &[0x55, 0xAA]);
        let mut last = vec![0; 512];
        put(&mut last, 510, &[0x55, 0xAA]);
        let start = [first, info, last].concat();
        let table: Vec<u8> = [0x0FFF_FFF8u32, 0x0FFF_FFFF, 0x0FFF_FFFF].iter().flat_map(|e| e.to_le_bytes()).collect();
        let mut root = name.to_vec();
        root.push(0x08);
        vec![
            (0, start.clone()), (6, start), (self.reserved, table.clone()), (self.reserved + self.table_len, table), (self.reserved + 2 * self.table_len, root),
        ]
    }
}

struct Exfat {
    len: u32,
    shift: u32,
    table_len: u32,
    heap: u32,
    clusters: u32,
}

impl Exfat {
    /// Where the table begins, as other systems do it.
    const TABLE: u32 = 2048;

    fn new(len: u32) -> Self {
        // 4 KB, 32 KB, 128 KB.
        let shift = match len / MB {
            ..256 => 3,
            256..33_200 => 6,
            _ => 8,
        };
        let table_len = ((len >> shift) + 2).div_ceil(128);
        let heap = (Self::TABLE + table_len).next_multiple_of(ALIGN);
        Self { len, shift, table_len, heap, clusters: (len - heap) >> shift }
    }

    /// Clusters for so many bytes.
    fn count(&self, bytes: usize) -> u32 {
        (bytes as u32).div_ceil(512 << self.shift)
    }

    fn block(&self, cluster: u32) -> u32 {
        self.heap + ((cluster - 2) << self.shift)
    }

    /// First clusters of the upper case table and of the root folder. The map of what is used comes before.
    fn places(&self) -> (u32, u32) {
        let upcase = 2 + self.count(self.clusters.div_ceil(8) as usize);
        (upcase, upcase + self.count(UPCASE.len()))
    }
}

impl Shape for Exfat {
    fn head(&self) -> u32 {
        self.block(self.places().1 + 1)
    }

    fn blocks(&self, from: u32, plan: &Plan) -> Vec<(u32, Vec<u8>)> {
        let (upcase, root) = self.places();
        let mut first = vec![0; 512];
        put(&mut first, 0, b"\xEB\x76\x90EXFAT   ");
        put(&mut first, 64, &(from as u64).to_le_bytes());
        put(&mut first, 72, &(self.len as u64).to_le_bytes());
        for (at, value) in [(80, Self::TABLE), (84, self.table_len), (88, self.heap), (92, self.clusters), (96, root), (100, plan.serial)] {
            put(&mut first, at, &value.to_le_bytes());
        }
        // Version 1.0, no flags, blocks of 512 bytes, one table.
        put(&mut first, 104, &[0, 1, 0, 0, 9, self.shift as u8, 1, 0x80]);
        put(&mut first, 120, &[0xCD, 0x18, 0xEB, 0xFE]);
        put(&mut first, 510, &[0x55, 0xAA]);
        let mut start = first;
        for _ in 1..9 {
            let at = start.len();
            start.resize(at + 512, 0);
            put(&mut start, at + 510, &[0x55, 0xAA]);
        }
        start.resize(11 * 512, 0);
        let sum = start.chunks(512).enumerate().fold(0, |sum, (i, b)| b.try_into().map_or(sum, |b: &Block| exfat::sum(sum, b, i)));
        start.extend((0..128).flat_map(|_| sum.to_le_bytes()));

        let mut table: Vec<u8> = [0xFFFF_FFF8u32, u32::MAX].iter().flat_map(|e| e.to_le_bytes()).collect();
        for cluster in 2..=root {
            let next = if cluster + 1 == upcase || cluster + 1 == root || cluster == root { u32::MAX } else { cluster + 1 };
            table.extend_from_slice(&next.to_le_bytes());
        }
        let used = root - 1;
        let mut map = vec![0xFF; (used / 8) as usize];
        map.push((1 << (used % 8)) - 1);

        let sum = UPCASE.iter().fold(0u32, |sum, b| sum.rotate_right(1).wrapping_add(*b as u32));
        let mut folder = vec![0; 96];
        folder[0] = 0x83;
        let letters: Vec<u8> = plan.label.encode_utf16().take(11).flat_map(|u| u.to_le_bytes()).collect();
        folder[1] = (letters.len() / 2) as u8;
        put(&mut folder, 2, &letters);
        let mut entry = |at: usize, kind: u8, cluster: u32, size: u32| {
            folder[at] = kind;
            put(&mut folder, at + 20, &cluster.to_le_bytes());
            put(&mut folder, at + 24, &(size as u64).to_le_bytes());
        };
        entry(32, 0x81, 2, self.clusters.div_ceil(8));
        entry(64, 0x82, upcase, UPCASE.len() as u32);
        put(&mut folder, 68, &sum.to_le_bytes());
        vec![(0, start.clone()), (12, start), (Self::TABLE, table), (self.block(2), map), (self.block(upcase), UPCASE.to_vec()), (self.block(root), folder)]
    }
}

/// An empty file system in a partition of its own.
pub struct Fresh {
    /// Blocks from its start on that have to be empty before the others are written.
    pub head: u32,
    /// What is to be written where, counted from its start. The first one has its first block.
    pub blocks: Vec<(u32, Vec<u8>)>,
}

/// That one for a partition at this place, as `format` makes them.
pub fn fresh(from: u32, len: u32, plan: &Plan) -> Result<Fresh, String> {
    if (len as u64) < LEAST / ALIGN as u64 * ALIGN as u64 {
        return Err("it is too small: 64 MB are needed".into());
    }
    let shape: Box<dyn Shape> = match plan.kind {
        Kind::Fat32 => Box::new(Fat32::new(len).ok_or("it is too small for FAT32")?),
        Kind::Exfat => Box::new(Exfat::new(len)),
    };
    Ok(Fresh { head: shape.head(), blocks: shape.blocks(from, plan) })
}

/// For whoever is asked whether it may be: how that medium would be divided.
pub fn fits(plan: &Plan, blocks: u64) -> Result<(), String> {
    parts(plan, blocks).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(label(Kind::Fat32, " games 1"), Ok("GAMES 1".into()));
        assert_eq!(label(Kind::Exfat, "Größe"), Ok("Größe".into()));
        for (kind, bad) in [(Kind::Fat32, "Größe"), (Kind::Fat32, "twelve chars"), (Kind::Fat32, ""), (Kind::Exfat, "a/b"), (Kind::Exfat, "twelve chars"), (Kind::Exfat, " ")] {
            assert!(label(kind, bad).is_err(), "{bad}");
        }
    }

    /// Every size from a small stick to a disk of 20 TB.
    #[test]
    fn sizes() {
        let mut blocks = LEAST;
        while blocks < 40 << 30 {
            let (from, len) = place(blocks).unwrap();
            assert!(from as u64 + len as u64 + END <= blocks && len % ALIGN == 0, "{blocks}");
            let x = Exfat::new(len);
            assert!(x.table_len * 128 >= x.clusters + 2 && x.block(x.clusters + 2) <= len && x.heap >= Exfat::TABLE + x.table_len && x.places().1 < x.clusters, "{blocks}");
            let f = Fat32::new(len).unwrap();
            assert!(f.table_len * 128 >= f.clusters + 2 && f.reserved >= 32 && f.reserved < 65536 && f.clusters < 0x0FFF_FFF5, "{blocks}");
            assert!(f.reserved as u64 + 2 * f.table_len as u64 + f.clusters as u64 * f.per_cluster as u64 <= len as u64);
            assert_eq!((f.reserved + 2 * f.table_len) % ALIGN, 0);
            blocks += blocks / 7 + 12_345;
        }
        assert_eq!((place(LEAST - 1), place(0)), (None, None));
        // Where the clusters get larger there are enough of them, too.
        assert!((64..2000).step_by(4).all(|mb| Fat32::new(mb * MB).is_some()));
    }

    #[test]
    fn two_of_them() {
        let plan = Plan { kind: Kind::Exfat, system: true, label: "T7".into(), serial: u32::MAX };
        let mut blocks = LEAST_TWO;
        while blocks < 40 << 30 {
            let parts = parts(&plan, blocks).unwrap();
            let [a, b] = &parts[..] else { panic!() };
            assert!(a.from == ALIGN && b.from == a.from + a.len && a.len % ALIGN == 0 && b.len % ALIGN == 0 && b.len >= 2 * a.len, "{blocks}");
            assert!(b.from as u64 + b.len as u64 + END <= blocks && (b.from as u64 + b.len as u64 + END + 2 * ALIGN as u64 > blocks || blocks > u32::MAX as u64), "{blocks}");
            assert!(a.len == SYSTEM_LEN || blocks < 4 * SYSTEM_LEN as u64 + 3 * ALIGN as u64);
            assert_eq!((a.plan.kind, &*a.plan.label, b.plan.kind, &*b.plan.label, label(Kind::Fat32, SYSTEM).as_deref()), (Kind::Fat32, SYSTEM, Kind::Exfat, "T7", Ok(SYSTEM)));
            blocks += blocks / 7 + 12_345;
        }
        assert!(fits(&plan, LEAST_TWO - 1).is_err() && fits(&Plan { system: false, ..plan }, LEAST).is_ok());
    }
}
