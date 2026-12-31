//! Makes the new file system with all files of the old one, and compares both.

use crate::{BLOCK, Disk, Error, Layout, MOST, Progress, Reason, Result, volume::{ENTRY, Entry, Run, TWIN, Volume, What}};
use alloc::{vec, vec::Vec};

/// Blocks at the beginning of the new partition that are written: what describes it, and nothing that somebody else has left there.
const HEAD: usize = 32;
/// One with two names that is in itself would never end.
const MOST_FOLDERS: usize = 100_000;
/// Their part of the table is made in memory: 32 MB.
const MOST_CLUSTERS: u32 = 8 << 20;
/// Bytes for all that is known of folders and files, some 200000 of them, and for what belongs to something already: the table takes that room
/// later. The kernel has 112 MB, and up to 20 more are needed for what was read lately.
const MOST_HELD: usize = 32 << 20;
/// How often each cluster may belong to something, on the whole. Moving something leaves two names, and what is in a folder has those, too.
const MOST_NAMES: u64 = 4;

enum Child {
    Folder(usize),
    File(usize),
}

#[derive(Default)]
struct Folder {
    /// Its entries, still with the old places.
    data: Vec<u8>,
    /// Where in `data` which one needs its new place.
    children: Vec<(usize, Child)>,
    parent: usize,
    first: u32,
}

struct File {
    runs: Vec<Run>,
    size: u32,
    first: u32,
}

/// All that is on the card, and where it goes.
struct Tree {
    folders: Vec<Folder>,
    files: Vec<File>,
    /// Behind the last cluster that is used.
    end: u32,
}

struct Meter<'a> {
    now: Progress,
    tell: &'a mut dyn FnMut(Progress),
}

impl Meter<'_> {
    fn done(&mut self, blocks: usize) {
        self.now.done += blocks as u64;
        (self.tell)(self.now);
    }
}

/// Clusters of the old one that belong to something already: to anything at all, and to something with a single name.
struct Seen {
    clusters: [Vec<u64>; 2],
    /// So many more may be taken: who goes through the same folder again and again would hardly come to an end.
    left: u64,
}

impl Seen {
    /// False: one of them belongs to something else, and not both say so.
    fn take(&mut self, runs: &[Run], twin: bool) -> bool {
        let count = runs.iter().map(|r| r.1 as u64).sum();
        let Some(left) = self.left.checked_sub(count) else { return false };
        self.left = left;
        let mut free = true;
        for cluster in runs.iter().flat_map(|(first, count)| *first..first + count) {
            let (word, bit) = (cluster as usize / 64, 1 << (cluster % 64));
            free &= self.clusters[twin as usize][word] & bit == 0;
            self.clusters[0][word] |= bit;
            if !twin {
                self.clusters[1][word] |= bit;
            }
        }
        free
    }
}

fn scan<D: Disk>(disk: &mut D, old: &mut Volume, layout: &Layout, tell: &mut dyn FnMut(Progress)) -> Result<Tree, D::Error> {
    let each = layout.per_cluster as usize * BLOCK;
    if old.clusters as usize / 8 * 2 > MOST_HELD {
        return Err(Reason::TooFull.into());
    }
    let mut seen = Seen { clusters: [(); 2].map(|()| vec![0; old.clusters as usize / 64 + 1]), left: old.clusters as u64 * MOST_NAMES };
    let mut tree = Tree { folders: vec![Folder::default()], files: Vec::new(), end: 2 };
    // Of each folder of the tree: where it is, and whether it, or one above it, has two names.
    let mut places = vec![(old.root, false)];
    let mut room = layout.clusters.min(MOST_CLUSTERS);
    let mut take = |clusters: usize| {
        room = u32::try_from(clusters).ok().and_then(|n| room.checked_sub(n)).ok_or(Reason::TooFull)?;
        core::result::Result::<_, Reason>::Ok(())
    };
    let mut memory = MOST_HELD;
    let mut hold = |bytes: usize| {
        memory = memory.checked_sub(bytes).ok_or(Reason::TooFull)?;
        core::result::Result::<_, Reason>::Ok(())
    };
    let mut at = 0;
    while let Some(&(cluster, twin)) = places.get(at) {
        tell(Progress::default());
        let (runs, items) = old.folder(disk, cluster)?;
        if !seen.take(&runs, twin) {
            return Err(Reason::Damaged.into());
        }
        // Itself, and what it is in `places`: both lists may have twice the room that they need.
        hold(2 * (size_of::<Folder>() + size_of::<(u32, bool)>()) + items.iter().map(|i| size_of_val(&i.entries[..])).sum::<usize>())?;
        let mut data = Vec::with_capacity(items.iter().map(|i| size_of_val(&i.entries[..])).sum::<usize>() + 2 * ENTRY);
        if at > 0 {
            data.resize(2 * ENTRY, 0);
        }
        let mut children = Vec::new();
        for item in items {
            data.extend_from_slice(item.entries.as_flattened());
            let place = data.len() - ENTRY;
            let twin = twin || item.is_twin();
            match item.what() {
                What::Label => {}
                What::Folder => {
                    children.push((place, Child::Folder(places.len())));
                    places.push((item.cluster(), twin));
                    tree.folders.push(Folder { parent: at, ..Folder::default() });
                    if places.len() > MOST_FOLDERS {
                        return Err(Reason::Damaged.into());
                    }
                }
                What::File => {
                    // The firmware would look for its files where that says, and no longer in the first partition.
                    if at == 0 && item.own()[..11] == *b"AUTOBOOTTXT" {
                        return Err(Reason::OwnRules.into());
                    }
                    if item.size() == 0 {
                        // It may have room that it doesn't need yet.
                        data[place + 20..place + 22].fill(0);
                        data[place + 26..place + 28].fill(0);
                        data[place + 12] &= !TWIN;
                        continue;
                    }
                    let runs = old.file(disk, &item)?;
                    if !seen.take(&runs, twin) {
                        return Err(Reason::Damaged.into());
                    }
                    take((item.size() as usize).div_ceil(each))?;
                    hold(2 * size_of::<File>() + size_of_val(&runs[..]))?;
                    children.push((place, Child::File(tree.files.len())));
                    tree.files.push(File { runs, size: item.size(), first: 0 });
                }
            }
        }
        children.shrink_to_fit();
        hold(size_of_val(&children[..]))?;
        // The end of a folder that fills its last cluster is that of its chain.
        take(data.len().div_ceil(each).max(1))?;
        (tree.folders[at].data, tree.folders[at].children) = (data, children);
        at += 1;
    }
    for folder in &mut tree.folders {
        folder.first = tree.end;
        tree.end += folder.data.len().div_ceil(each).max(1) as u32;
    }
    for file in &mut tree.files {
        file.first = tree.end;
        tree.end += (file.size as usize).div_ceil(each) as u32;
    }
    Ok(tree)
}

fn set_place(entry: &mut [u8], cluster: u32) {
    let c = cluster.to_le_bytes();
    entry[20..22].copy_from_slice(&c[2..]);
    entry[26..28].copy_from_slice(&c[..2]);
}

impl Tree {
    /// The new clusters of everything, each as its first one and how many: they follow each other.
    fn pieces(&self, each: usize) -> impl Iterator<Item = u32> {
        let folders = self.folders.iter().map(move |f| f.data.len().div_ceil(each).max(1) as u32);
        folders.chain(self.files.iter().map(move |f| (f.size as usize).div_ceil(each) as u32))
    }

    /// The entries of a folder with the new places, in whole clusters.
    fn contents(&self, i: usize, each: usize) -> Vec<u8> {
        let folder = &self.folders[i];
        let mut data = folder.data.clone();
        if i > 0 {
            // Its own entry has its date.
            let parent = &self.folders[folder.parent];
            let own = parent.children.iter().find(|(_, c)| matches!(c, Child::Folder(n) if *n == i)).map_or([0; ENTRY], |(at, _)| core::array::from_fn(|k| parent.data[at + k]));
            let up = if folder.parent == 0 { 0 } else { parent.first };
            for (entry, (name, cluster)) in data.as_chunks_mut::<ENTRY>().0.iter_mut().zip([(b".          ", folder.first), (b"..         ", up)]) {
                *entry = own;
                entry[..11].copy_from_slice(name);
                (entry[11], entry[12]) = (0x10, 0);
                set_place(entry, cluster);
            }
        }
        for (at, child) in &folder.children {
            let entry: &mut Entry = data[*at..].first_chunk_mut().expect("a whole entry");
            entry[12] &= !TWIN;
            set_place(entry, match child {
                Child::Folder(n) => self.folders[*n].first,
                Child::File(n) => self.files[*n].first,
            });
        }
        data.resize(data.len().div_ceil(each).max(1) * each, 0);
        data
    }
}

/// Writes one block after the other in large pieces.
struct Writer {
    at: u32,
    data: Vec<u8>,
}

impl Writer {
    fn push<D: Disk>(&mut self, disk: &mut D, mut data: &[u8], meter: &mut Meter) -> Result<(), D::Error> {
        while !data.is_empty() {
            let (now, rest) = data.split_at(data.len().min(MOST * BLOCK - self.data.len()));
            self.data.extend_from_slice(now);
            data = rest;
            if self.data.len() == MOST * BLOCK {
                self.flush(disk, meter)?;
            }
        }
        Ok(())
    }

    fn flush<D: Disk>(&mut self, disk: &mut D, meter: &mut Meter) -> Result<(), D::Error> {
        if !self.data.is_empty() {
            disk.write(self.at, &self.data).map_err(Error::Disk)?;
            self.at += (self.data.len() / BLOCK) as u32;
            meter.done(self.data.len() / BLOCK);
            self.data.clear();
        }
        Ok(())
    }
}

/// The blocks that describe the new file system.
fn head(old: &Volume, layout: &Layout, used: u32) -> Vec<u8> {
    let mut out = vec![0; HEAD * BLOCK];
    let mut b = [0; BLOCK];
    b[..13].copy_from_slice(b"\xEB\x58\x90LUNEO1.0\x00\x02");
    (b[13], b[16], b[21], b[24], b[26]) = (layout.per_cluster as u8, 2, 0xF8, 63, 255);
    b[14..16].copy_from_slice(&(layout.reserved as u16).to_le_bytes());
    b[28..32].copy_from_slice(&layout.from.to_le_bytes());
    b[32..36].copy_from_slice(&layout.len.to_le_bytes());
    b[36..40].copy_from_slice(&layout.table_len.to_le_bytes());
    // The root folder's cluster, the block with what is free, the copy of this one, a disk, what follows is there.
    (b[44], b[48], b[50], b[64], b[66]) = (2, 1, 6, 0x80, 0x29);
    b[67..71].copy_from_slice(&old.id.to_le_bytes());
    b[71..82].copy_from_slice(&old.label);
    b[82..90].copy_from_slice(b"FAT32   ");
    // For a PC that tries to start from it: stop.
    b[90..93].copy_from_slice(&[0xF4, 0xEB, 0xFD]);
    b[510..].copy_from_slice(&[0x55, 0xAA]);
    let mut info = [0; BLOCK];
    info[..4].copy_from_slice(b"RRaA");
    info[484..488].copy_from_slice(b"rrAa");
    info[488..492].copy_from_slice(&(layout.clusters + 2 - used).to_le_bytes());
    info[492..496].copy_from_slice(&used.to_le_bytes());
    info[510..].copy_from_slice(&[0x55, 0xAA]);
    for (at, block) in [(0, &b), (1, &info), (6, &b), (7, &info)] {
        out[at * BLOCK..][..BLOCK].copy_from_slice(block);
    }
    out
}

/// The part of the new table that isn't zero, in whole blocks.
fn table(tree: &Tree, each: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(tree.end as usize * 4 + BLOCK);
    out.extend_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    out.extend_from_slice(&u32::MAX.to_le_bytes());
    let mut at = 2u32;
    for count in tree.pieces(each) {
        for i in 1..=count {
            at += 1;
            out.extend_from_slice(&if i == count { 0x0FFF_FFFF } else { at }.to_le_bytes());
        }
    }
    out.resize(out.len().next_multiple_of(BLOCK), 0);
    out
}

/// What belongs into a piece of the two tables: blocks from the first one on.
fn piece_of_tables(table: &[u8], table_len: u32, at: u32, out: &mut [u8]) {
    for (block, at) in out.as_chunks_mut::<BLOCK>().0.iter_mut().zip(at..) {
        match table.get((at % table_len) as usize * BLOCK..).and_then(|t| t.get(..BLOCK)) {
            Some(data) => block.copy_from_slice(data),
            None => block.fill(0),
        }
    }
}

/// Copies everything, and doesn't believe the card any of it before it was read again. Returns the end of what was written, a block of the card.
pub fn copy<D: Disk>(disk: &mut D, mut old: Volume, layout: &Layout, tell: &mut dyn FnMut(Progress)) -> Result<u32, D::Error> {
    let tree = scan(disk, &mut old, layout, tell)?;
    let each = layout.per_cluster as usize * BLOCK;
    let (contents, tables) = (tree.files.iter().map(|f| (f.size as u64).div_ceil(BLOCK as u64)).sum::<u64>(), 2 * layout.table_len);
    let new = (tree.end - 2) as u64 * layout.per_cluster as u64;
    // Read and written, then read in both places; the tables are read, and more of them if they have to be written.
    let mut meter = Meter { now: Progress { done: 0, all: contents + new + 2 * contents + tables as u64 }, tell };

    let mut writer = Writer { at: layout.data(), data: Vec::with_capacity(MOST * BLOCK) };
    for i in 0..tree.folders.len() {
        writer.push(disk, &tree.contents(i, each), &mut meter)?;
    }
    let mut buffer = vec![0; MOST * BLOCK];
    for file in &tree.files {
        let mut left = file.size as usize;
        for (block, count) in old.pieces_of(&file.runs, left) {
            let data = &mut buffer[..count * BLOCK];
            disk.read(block, data).map_err(Error::Disk)?;
            meter.done(count);
            let n = left.min(data.len());
            // What is behind the end of a file is nobody's business.
            data[n..].fill(0);
            writer.push(disk, data, &mut meter)?;
            left -= n;
        }
        let blocks = (file.size as usize).div_ceil(BLOCK);
        writer.push(disk, &vec![0; (blocks.next_multiple_of(layout.per_cluster as usize) - blocks) * BLOCK], &mut meter)?;
    }
    writer.flush(disk, &mut meter)?;

    let table = table(&tree, each);
    let (mut there, mut empty, mut written) = (vec![0; MOST * BLOCK], true, Vec::new());
    for at in (0..tables).step_by(MOST) {
        let count = (tables - at).min(MOST as u32) as usize;
        let (want, there) = (&mut buffer[..count * BLOCK], &mut there[..count * BLOCK]);
        piece_of_tables(&table, layout.table_len, at, want);
        // A new card has zeros there, and reading takes nothing out of it. After the first piece that hasn't nobody looks any more.
        let zeros = want.iter().all(|b| *b == 0);
        if zeros && empty {
            disk.read(layout.tables() + at, there).map_err(Error::Disk)?;
            empty = there == want;
        }
        if !zeros || !empty {
            disk.write(layout.tables() + at, want).map_err(Error::Disk)?;
            written.push(at);
            meter.now.all += count as u64;
        }
        meter.done(count);
    }
    // Last, so that half of a file system never looks like one.
    let head = head(&old, layout, tree.end);
    disk.write(layout.from, &head).map_err(Error::Disk)?;

    disk.settle().map_err(Error::Disk)?;
    let mut again = vec![0; HEAD * BLOCK];
    disk.read(layout.from, &mut again).map_err(Error::Disk)?;
    if again != head {
        return Err(Reason::Faulty.into());
    }
    // What was empty and stays so was read once already.
    for at in written {
        let count = (tables - at).min(MOST as u32) as usize;
        let (want, there) = (&mut buffer[..count * BLOCK], &mut there[..count * BLOCK]);
        piece_of_tables(&table, layout.table_len, at, want);
        disk.read(layout.tables() + at, there).map_err(Error::Disk)?;
        if there != want {
            return Err(Reason::Faulty.into());
        }
        meter.done(count);
    }
    let new = Volume::read(disk, layout.place()).map_err(|e| if let Error::Stays(_) = e { Reason::Faulty.into() } else { e })?;
    let end = layout.data() + (tree.end - 2) * layout.per_cluster;
    // Both take much of the memory, and now two file systems are read.
    drop((tree, table));
    compare(disk, old, new, &mut meter)?;
    Ok(end)
}

/// Goes through both, folder by folder, as somebody would who has never heard of the copying.
fn compare<D: Disk>(disk: &mut D, mut old: Volume, mut new: Volume, meter: &mut Meter) -> Result<(), D::Error> {
    let mut folders = vec![(old.root, new.root)];
    let (mut a, mut b) = (vec![0; MOST * BLOCK], vec![0; MOST * BLOCK]);
    // The old one was in order a moment ago.
    let faulty = |e| if let Error::Stays(_) = e { Error::Stays(Reason::Faulty) } else { e };
    while let Some((x, y)) = folders.pop() {
        let (was, is) = (old.folder(disk, x).map_err(faulty)?.1, new.folder(disk, y).map_err(faulty)?.1);
        if was.len() != is.len() {
            return Err(Reason::Faulty.into());
        }
        for (was, is) in was.iter().zip(&is) {
            if !was.is_same(is) {
                return Err(Reason::Faulty.into());
            }
            match was.what() {
                What::Label => {}
                What::Folder => folders.push((was.cluster(), is.cluster())),
                What::File => {
                    let size = was.size() as usize;
                    let (from, to) = (old.file(disk, was).map_err(faulty)?, new.file(disk, is).map_err(faulty)?);
                    let mut to = to.iter().map(|(first, count)| (new.block(*first), (count * new.per_cluster) as usize)).collect::<Vec<_>>().into_iter();
                    let mut there = (0, 0);
                    let mut left = size;
                    for (block, count) in old.pieces_of(&from, size) {
                        disk.read(block, &mut a[..count * BLOCK]).map_err(Error::Disk)?;
                        let mut got = 0;
                        while got < count {
                            if there.1 == 0 {
                                there = to.next().ok_or(Reason::Faulty)?;
                            }
                            let n = there.1.min(count - got);
                            disk.read(there.0, &mut b[got * BLOCK..][..n * BLOCK]).map_err(Error::Disk)?;
                            there = (there.0 + n as u32, there.1 - n);
                            got += n;
                        }
                        let n = left.min(count * BLOCK);
                        if a[..n] != b[..n] {
                            return Err(Reason::Faulty.into());
                        }
                        left -= n;
                        meter.done(2 * count);
                    }
                }
            }
        }
    }
    Ok(())
}
