//! The hard disk of a PC as one file: a partition with FAT16 from which DOS starts, made from files that are all known before. So everything has
//! its place at once, and the whole is written from its first byte to its last. What makes it start (the code in its first sectors and the
//! files of DOS) comes from another such disk, [`Old`].

use crate::{
    folder::ENTRY,
    name::{self, New, Short},
};
use alloc::{string::String, vec, vec::Vec};
use luneo_beam_home::Fault;

pub const SECTOR: usize = 512;
/// Heads and sectors of a track, as the BIOS counts them up to 1024 cylinders.
const HEADS: u32 = 16;
const TRACK: u32 = 63;
const CYLINDER: u32 = HEADS * TRACK;
const CYLINDERS: u32 = 1024;
/// Where the partition begins: as long ago, at the second track.
const FROM: u32 = TRACK;
/// Entries of the root folder.
const ROOT: usize = 512;
/// Fewer clusters are FAT12, more need FAT32. A few from the edges, where not all programs count alike.
const CLUSTERS: core::ops::RangeInclusive<u32> = 4096..=65_500;
/// The largest that can be asked for, in bytes.
pub const LARGEST: u64 = (CYLINDERS * CYLINDER) as u64 * SECTOR as u64;

const FOLDER: u8 = 0x10;
const LABEL: u8 = 8;

fn u16_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u16_at(b, at) | u16_at(b, at + 2) << 16
}

fn put(b: &mut [u8], at: usize, value: &[u8]) {
    b[at..at + value.len()].copy_from_slice(value);
}

/// Name, attributes and time of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub name: Short,
    pub attributes: u8,
    /// Date and time of day.
    pub time: [u16; 2],
}

impl Head {
    pub fn is_folder(&self) -> bool {
        self.attributes & FOLDER != 0
    }

    pub fn text(&self) -> String {
        name::text(&self.name, 0)
    }
}

/// A file or folder, and what is in it for whoever writes the image: `None` of folders.
pub struct Node<T> {
    pub head: Head,
    pub size: u32,
    pub what: Option<T>,
    pub folder: usize,
    first: u32,
    /// Entries, of a folder.
    inside: u32,
}

/// What is to be on it. Number 0 is the root folder, and what is added first lies first: DOS wants that of its own files.
pub struct Tree<T> {
    pub nodes: Vec<Node<T>>,
    /// All of them with their folders, in order: hundreds of similar ones are looked for until one is free.
    names: Vec<(usize, Short)>,
}

impl<T> Default for Tree<T> {
    fn default() -> Self {
        let head = Head { name: [b' '; 11], attributes: FOLDER, time: [0; 2] };
        Self { nodes: vec![Node { head, size: 0, what: None, folder: 0, first: 0, inside: 0 }], names: Vec::new() }
    }
}

impl<T> Tree<T> {
    /// With the name that it has already.
    pub fn add(&mut self, folder: usize, head: Head, size: u32, what: Option<T>) -> usize {
        if let Err(at) = self.names.binary_search(&(folder, head.name)) {
            self.names.insert(at, (folder, head.name));
        }
        self.nodes[folder].inside += 1;
        self.nodes.push(Node { head, size, what, folder, first: 0, inside: 0 });
        self.nodes.len() - 1
    }

    /// The name that DOS gives to something with this one in that folder.
    pub fn name(&self, folder: usize, name: &str) -> Result<Short, Fault> {
        let mut new = New::of(&name.to_ascii_uppercase())?;
        let taken = |short: &Short| self.names.binary_search(&(folder, *short)).is_ok();
        let short = new.short(taken);
        if !taken(&short) {
            return Ok(short);
        }
        // It would fit, but it is another one's.
        new.long = vec![0];
        Ok(new.short(taken))
    }

    pub fn find(&self, folder: usize, name: &str) -> Option<usize> {
        self.nodes.iter().skip(1).position(|n| n.folder == folder && name::same(&n.head.text(), name)).map(|i| i + 1)
    }

    /// `\GAMES\CAVE`, or nothing for the root folder.
    pub fn path(&self, mut node: usize) -> String {
        let mut out = String::new();
        while node != 0 {
            out = alloc::format!("\\{}{out}", self.nodes[node].head.text());
            node = self.nodes[node].folder;
        }
        out
    }

    /// Clusters that a file or folder takes.
    fn clusters(&self, node: usize, per: u32) -> u32 {
        let n = &self.nodes[node];
        // With the entries for itself and for the folder above.
        let bytes = if n.head.is_folder() { (n.inside + 2) * ENTRY as u32 } else { n.size };
        bytes.div_ceil(per * SECTOR as u32)
    }

    fn all(&self, per: u32) -> u64 {
        (1..self.nodes.len()).map(|i| self.clusters(i, per) as u64).sum()
    }

    /// Gives everything its place, on a disk of `size` bytes, or on one with at least `spare` bytes to spare. `None`: it doesn't fit.
    pub fn lay(&mut self, size: Option<u64>, spare: u64) -> Option<Shape> {
        if self.nodes[0].inside as usize >= ROOT {
            return None;
        }
        // Counting takes long with many files, and there are few sizes of clusters.
        let mut counted: Vec<(u32, u64)> = Vec::new();
        let least = match size {
            Some(size) => (size / SECTOR as u64 / CYLINDER as u64) as u32,
            None => 1,
        };
        let shape = (least..=if size.is_some() { least.min(CYLINDERS) } else { CYLINDERS }).find_map(|cylinders| {
            let shape = Shape::new(cylinders * CYLINDER)?;
            let taken = match counted.iter().find(|c| c.0 == shape.per) {
                Some(c) => c.1,
                None => {
                    let all = self.all(shape.per);
                    counted.push((shape.per, all));
                    all
                }
            };
            let free = (shape.clusters as u64).checked_sub(taken)?;
            (size.is_some() || free * shape.cluster() as u64 >= spare).then_some(Shape { free: free as u32, ..shape })
        })?;
        let mut next = 2;
        for i in 1..self.nodes.len() {
            let n = self.clusters(i, shape.per);
            self.nodes[i].first = if n == 0 { 0 } else { next };
            next += n;
        }
        Some(shape)
    }

    /// All before the first cluster: `old` has the code, `serial` and `label` are new.
    pub fn begin(&self, shape: &Shape, old: &Old, serial: u32, label: &Short) -> Vec<u8> {
        let mut out = vec![0; (FROM + shape.data()) as usize * SECTOR];
        let len = shape.len();
        put(&mut out, 0, &old.start[..440]);
        put(&mut out, 440, &serial.to_le_bytes());
        let place = |at: u32| [(at / TRACK % HEADS) as u8, (at % TRACK + 1) as u8 | ((at / CYLINDER) >> 2) as u8 & 0xC0, (at / CYLINDER) as u8];
        put(&mut out, 446, &[0x80]);
        put(&mut out, 447, &place(FROM));
        put(&mut out, 450, &[if len < 65_536 { 4 } else { 6 }]);
        put(&mut out, 451, &place(FROM + len - 1));
        put(&mut out, 454, &FROM.to_le_bytes());
        put(&mut out, 458, &len.to_le_bytes());
        put(&mut out, 510, &[0x55, 0xAA]);

        let b = &mut out[FROM as usize * SECTOR..];
        put(b, 0, &old.boot);
        put(b, 11, &(SECTOR as u16).to_le_bytes());
        put(b, 13, &[shape.per as u8, 1, 0, 2]);
        put(b, 17, &(ROOT as u16).to_le_bytes());
        put(b, 19, &u16::try_from(len).unwrap_or(0).to_le_bytes());
        put(b, 21, &[0xF8]);
        put(b, 22, &(shape.table as u16).to_le_bytes());
        put(b, 24, &(TRACK as u16).to_le_bytes());
        put(b, 26, &(HEADS as u16).to_le_bytes());
        put(b, 28, &FROM.to_le_bytes());
        put(b, 32, &if len < 65_536 { 0 } else { len }.to_le_bytes());
        put(b, 36, &[0x80, 0, 0x29]);
        put(b, 39, &serial.to_le_bytes());
        put(b, 43, label);
        put(b, 54, b"FAT16   ");

        let table = shape.table as usize * SECTOR;
        let first = &mut b[SECTOR..][..table];
        put(first, 0, &[0xF8, 0xFF, 0xFF, 0xFF]);
        for (i, node) in self.nodes.iter().enumerate().skip(1) {
            let n = self.clusters(i, shape.per);
            for c in node.first..node.first + n {
                let next = if c + 1 < node.first + n { c as u16 + 1 } else { 0xFFFF };
                put(first, 2 * c as usize, &next.to_le_bytes());
            }
        }
        b.copy_within(SECTOR..SECTOR + table, SECTOR + table);
        // Behind the files, where nothing stands before what DOS looks for.
        let mut root = self.entries(0);
        root.extend(entry(&Head { name: *label, attributes: LABEL, time: [0; 2] }, 0, 0));
        put(b, SECTOR + 2 * table, &root);
        out
    }

    /// The contents of a folder other than the root.
    pub fn folder(&self, node: usize) -> Vec<u8> {
        let n = &self.nodes[node];
        let own = |name: &Short, at: usize| entry(&Head { name: *name, ..n.head }, self.nodes[at].first, 0);
        let mut out = own(b".          ", node).to_vec();
        out.extend(own(b"..         ", n.folder));
        out.extend(self.entries(node));
        out
    }

    fn entries(&self, folder: usize) -> Vec<u8> {
        let mut all = Vec::new();
        for n in self.nodes.iter().skip(1).filter(|n| n.folder == folder) {
            all.extend_from_slice(&entry(&n.head, n.first, n.size));
        }
        all
    }
}

fn entry(head: &Head, first: u32, size: u32) -> [u8; ENTRY] {
    let mut e = [0; ENTRY];
    put(&mut e, 0, &head.name);
    e[11] = head.attributes;
    put(&mut e, 22, &head.time[1].to_le_bytes());
    put(&mut e, 24, &head.time[0].to_le_bytes());
    put(&mut e, 26, &(first as u16).to_le_bytes());
    put(&mut e, 28, &size.to_le_bytes());
    e
}

/// Where everything lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Of the whole disk.
    sectors: u32,
    /// Sectors of a cluster.
    per: u32,
    /// Sectors of a table; there are two.
    table: u32,
    clusters: u32,
    /// Clusters.
    free: u32,
}

impl Shape {
    fn new(sectors: u32) -> Option<Self> {
        let len = sectors.checked_sub(FROM)?;
        // As DOS does it, but with smaller ones below 16 MB, where it takes FAT12.
        [4, 8, 16, 2, 1].into_iter().find_map(|per| {
            // A little too long, never too short.
            let table = (len / per + 2).div_ceil(256);
            let clusters = len.checked_sub(1 + 2 * table + 32)? / per;
            CLUSTERS.contains(&clusters).then_some(Self { sectors, per, table, clusters, free: 0 })
        })
    }

    /// Sectors of the partition.
    fn len(&self) -> u32 {
        self.sectors - FROM
    }

    /// Where the clusters begin in it.
    fn data(&self) -> u32 {
        1 + 2 * self.table + (ROOT * ENTRY / SECTOR) as u32
    }

    /// Bytes of a cluster.
    pub fn cluster(&self) -> usize {
        self.per as usize * SECTOR
    }

    /// Bytes of all.
    pub fn size(&self) -> u64 {
        self.sectors as u64 * SECTOR as u64
    }

    pub fn free(&self) -> u64 {
        self.free as u64 * self.cluster() as u64
    }
}

/// A disk with DOS, to be read.
pub struct Old {
    start: Vec<u8>,
    boot: Vec<u8>,
    from: u64,
}

/// Why it is of no use, for a person.
pub type Useless = &'static str;

const NO_DISK: Useless = "isn't the image of a hard disk from which a PC starts";

/// Where the partition begins from which it starts, in bytes. `start`: the first sector.
pub fn partition(start: &[u8]) -> Result<u64, Useless> {
    let table = start.get(446..510).filter(|_| u16_at(start, 510) == 0xAA55 && start[..4] != [0; 4]).ok_or(NO_DISK)?;
    let active = table.chunks(16).find(|p| p[0] == 0x80).ok_or(NO_DISK)?;
    match active[4] {
        4 | 6 | 0x0E => Ok(u32_at(active, 8) as u64 * SECTOR as u64),
        _ => Err("has no FAT16, which this needs: make its partition 32 to 500 MB large, then DOS takes FAT16"),
    }
}

impl Old {
    /// `from`: as [`partition`] said, and `boot` is the sector there.
    pub fn new(start: Vec<u8>, boot: Vec<u8>, from: u64) -> Result<Self, Useless> {
        // The code begins behind the numbers that get other values here.
        let is_code = boot.len() == SECTOR && start.len() == SECTOR && (boot[0] == 0xEB && (0x3C..0x7E).contains(&boot[1]) || boot[0] == 0xE9);
        let old = Self { start, boot, from };
        let good = is_code && u16_at(&old.boot, 510) == 0xAA55 && u16_at(&old.boot, 11) == SECTOR as u32 && old.boot[13].is_power_of_two() && (1..=2).contains(&old.boot[16]) && (1..=256).contains(&u16_at(&old.boot, 22)) && u16_at(&old.boot, 17) > 0;
        if good { Ok(old) } else { Err(NO_DISK) }
    }

    fn at(&self, sector: u32) -> u64 {
        self.from + sector as u64 * SECTOR as u64
    }

    /// Where its table is, and how long.
    pub fn table(&self) -> (u64, usize) {
        (self.at(u16_at(&self.boot, 14)), u16_at(&self.boot, 22) as usize * SECTOR)
    }

    fn root_at(&self) -> u32 {
        u16_at(&self.boot, 14) + self.boot[16] as u32 * u16_at(&self.boot, 22)
    }

    /// The same of its root folder.
    pub fn root(&self) -> (u64, usize) {
        (self.at(self.root_at()), u16_at(&self.boot, 17) as usize * ENTRY)
    }

    /// Where the pieces of a file are and how long, or of a folder (`size` is `None`). `None`: the table is damaged.
    pub fn pieces(&self, table: &[u8], first: u32, size: Option<u32>) -> Option<Vec<(u64, usize)>> {
        let cluster = self.boot[13] as usize * SECTOR;
        let data = self.root_at() + (self.root().1).div_ceil(SECTOR) as u32;
        let (mut all, mut next, mut left) = (Vec::<(u64, usize)>::new(), first, size.unwrap_or(FOLDER_MOST) as usize);
        while left > 0 && !(size.is_none() && next >= 0xFFF8) {
            if !(2..0xFFF0).contains(&next) || 2 * next as usize + 2 > table.len() {
                return None;
            }
            let (at, len) = (self.at(data + (next - 2) * self.boot[13] as u32), cluster.min(left));
            match all.last_mut() {
                Some((from, n)) if *from + *n as u64 == at => *n += len,
                _ => all.push((at, len)),
            }
            left -= len;
            next = u16_at(table, 2 * next as usize);
        }
        // One that never ends.
        (size.is_some() || left > 0).then_some(all)
    }
}

/// Bytes: DOS itself has no more than 65536 entries in one.
const FOLDER_MOST: u32 = 65_536 * ENTRY as u32;

/// What is in a folder of a disk with DOS: with the first cluster and the size.
pub fn entries(data: &[u8]) -> Vec<(Head, u32, u32)> {
    let mut all = Vec::new();
    for e in data.as_chunks::<ENTRY>().0 {
        if e[0] == 0 {
            break;
        }
        if e[0] != 0xE5 && e[0] != b'.' && e[11] & LABEL == 0 {
            let mut head = Head { name: [0; 11], attributes: e[11] & 0x37, time: [u16_at(e, 24) as u16, u16_at(e, 22) as u16] };
            head.name.copy_from_slice(&e[..11]);
            all.push((head, u16_at(e, 26), u32_at(e, 28)));
        }
    }
    all
}
