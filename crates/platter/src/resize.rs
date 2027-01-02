//! Makes a partition with FAT32 or exFAT larger or smaller, with everything on it.
//!
//! 1. What has to stand elsewhere or read differently is copied to clusters that are free before and after. Nobody knows of these copies yet.
//! 2. The new first blocks and the new table of clusters are written to such a place too, as a journal.
//! 3. The partition's entry in block 0 turns into one that leads to the journal. This single block decides.
//! 4. The journal is written to where it belongs, and the entry gets its new length.
//!
//! If the power goes before 3, all is as it was. After that `finish` does 4 again, as often as it takes; until then the entry has a kind that nobody takes for a file
//! system, so that no PC changes something half done.

use crate::{
    BLOCK, Bits, Block, MOST, Medium, Part, Res, Shape, Table, block, change::Step, check::check, crc, exfat, fat, long, put, quad, read,
    table::{ALIGN, CUT},
    tree::{Chains, END, items},
    volume::volume,
    write,
};
use alloc::{collections::{BTreeMap, BTreeSet}, format, string::String, vec, vec::Vec};

const MAGIC: &[u8; 16] = b"FLYBACK PART 1\0\0";
/// Places in a journal's first block.
const RECORDS: usize = 72;
const MOST_RECORDS: usize = 30;
/// Blocks of a table that is made here: it is in memory as a whole. Enough for 1 TB with clusters as they are usual.
const LARGEST: u32 = 96 << 10;
const SMALL: &str = "there isn't enough free on it to do that safely";

/// The same volume with another length, and how many clusters make way for a longer table.
fn layout(old: &Shape, len: u64) -> Res<(Shape, u32)> {
    let len32 = u32::try_from(len).map_err(|_| "an MBR only knows the first 2 TB")?;
    let too_small = || String::from("that is too small for what it is");
    let step = (ALIGN as u32).max(old.per_cluster());
    for i in 0.. {
        let data = old.data().checked_add(step * i).ok_or_else(too_small)?;
        let clusters = len32.checked_sub(data).ok_or_else(too_small)? / old.per_cluster();
        let needed = (clusters + 2).div_ceil(128);
        let shift = step * i / old.per_cluster();
        match old {
            Shape::Fat(f) => {
                if f.bits != 32 {
                    return Err(format!("{} stays as large as it is: only FAT32 and exFAT can be changed", f.kind()));
                }
                if clusters < 65_525 {
                    return Err("that is too small for FAT32".into());
                }
                let table_len = needed.max(f.table_len);
                let Some(reserved) = data.checked_sub(f.copies * table_len).filter(|r| *r >= f.reserved.min(32) && *r <= u16::MAX as u32) else { continue };
                if reserved <= f.info.max(f.backup) + if f.backup > 0 { f.info } else { 0 } {
                    continue;
                }
                return Ok((Shape::Fat(fat::Fat { blocks: len, reserved, table_len, data, clusters, ..f.clone() }), shift));
            }
            Shape::Exfat(x) => {
                let table_len = needed.max(x.table_len);
                if x.table + table_len > data {
                    continue;
                }
                return Ok((Shape::Exfat(exfat::Exfat { blocks: len, table_len, data, clusters, ..x.clone() }), shift));
            }
        }
    }
    Err(too_small())
}

struct Folder {
    clusters: Vec<u32>,
    bytes: Vec<u8>,
}

/// What stands where, before and after.
struct Map {
    shift: u32,
    clusters: u32,
    moved: BTreeMap<u32, u32>,
    /// Of the new ones: in use before or after.
    taken: Bits,
    next: u32,
}

impl Map {
    /// The number that the same place has afterwards, if it is still one.
    fn stays(&self, old: u32) -> Option<u32> {
        old.checked_sub(self.shift).filter(|n| *n >= 2 && n - 2 < self.clusters)
    }

    fn of(&self, old: u32) -> Option<u32> {
        self.moved.get(&old).copied().or_else(|| self.stays(old))
    }

    fn one(&mut self) -> Res<u32> {
        while self.taken.get(self.next) {
            self.next += 1;
        }
        if self.next >= self.clusters {
            return Err(SMALL.into());
        }
        self.taken.set(self.next, true);
        Ok(self.next + 2)
    }

    /// So many behind each other.
    fn run(&mut self, count: u32) -> Res<u32> {
        let at = self.taken.room(0, self.clusters, count).ok_or(SMALL)?;
        (at..at + count).for_each(|i| _ = self.taken.set(i, true));
        Ok(at + 2)
    }

    fn is_broken(&self, first: u32, count: u32) -> bool {
        self.moved.range(first..first.saturating_add(count)).next().is_some()
    }
}

/// From cluster to cluster, as many as there are.
async fn chain(chains: &Chains<'_, impl Medium>, first: u32, straight: Option<u32>) -> Res<Vec<u32>> {
    if let Some(count) = straight {
        return Ok((first..first.saturating_add(count)).collect());
    }
    let (mut at, mut all) = (first, Vec::new());
    while at != END {
        if !chains.shape.is_inside(at) || all.len() as u32 >= chains.shape.clusters() {
            return Err("a chain of it is damaged".into());
        }
        all.push(at);
        at = chains.next(at).await?;
    }
    Ok(all)
}

/// `len`: blocks that the partition is to have. Its first block stays where it is.
pub async fn resize(m: &impl Medium, number: u32, len: u64, step: Step<'_>) -> Res<()> {
    let table = Table::of(m).await?;
    table.may_change()?;
    let part = table.find(number).cloned().ok_or_else(|| format!("it has no partition {number}"))?;
    let entry = table.with(number, Some(&Part { len, ..part.clone() }))?;
    if len > table.reach(&part) {
        return Err("there isn't so much room behind it".into());
    }
    let from = part.from;
    let v = volume(m, from, part.len, true).await?;
    let old = v.shape.ok_or_else(|| if v.kind.is_empty() { "it has no FAT32 and no exFAT".into() } else { format!("{}: only FAT32 and exFAT can be changed", v.kind) })?;
    if old.blocks() == len && part.len == len {
        return Ok(());
    }
    // Whoever moves things has to know all of them.
    let report = check(m, from, &old, |_| ()).await?;
    if !report.is_good() {
        return Err(format!("there are faults in it, so nothing is changed: {}", report.faults.first().map_or("something is taken that no file has", |f| f)));
    }
    let (new, shift) = layout(&old, len)?;
    let table_len = match &new {
        Shape::Fat(f) => f.table_len,
        Shape::Exfat(x) => x.table_len,
    };
    if table_len > LARGEST {
        return Err("it is too large to be changed here".into());
    }
    let used = old.used(m, from).await?;
    let mut map = Map { shift, clusters: new.clusters(), moved: BTreeMap::new(), taken: Bits::new(new.clusters())?, next: 0 };
    for i in 0..old.clusters().saturating_sub(shift).min(new.clusters()) {
        map.taken.set(i, used.get(i + shift));
    }
    let per = new.per_cluster();
    let size = per as usize * BLOCK;
    let chains = Chains::new(m, &old, from);

    // What loses its place.
    let mut lost = BTreeSet::new();
    old.entries(m, from, |n, e| {
        if n >= 2 && used.get(n - 2) && map.stays(n).is_none() && !(matches!(old, Shape::Fat(_)) && e == fat::BAD) {
            lost.insert(n);
        }
    }).await?;
    let moves = shift > 0 || !lost.is_empty();

    // The map of exFAT is a new one each time. It and the table of capital letters have to be in one piece.
    let (mut dropped, mut bits) = (BTreeSet::new(), (0, 0));
    if let Shape::Exfat(x) = &old {
        let (_, root) = x.root(m, from).await?;
        for i in items(&old, &root).into_iter().filter(|i| !i.counts) {
            let clusters = chain(&chains, i.first, None).await?;
            if i.is_map {
                dropped.extend(clusters);
            } else if clusters.iter().any(|c| lost.contains(c)) {
                let to = map.run(clusters.len() as u32)?;
                map.moved.extend(clusters.iter().copied().zip(to..));
            }
        }
        let count = (new.clusters().div_ceil(8) as usize).div_ceil(size) as u32;
        bits = (map.run(count)?, count);
    }

    // Folders say where things are, so each of them is written anew when anything moves.
    let root = match &old {
        Shape::Fat(f) => f.root,
        Shape::Exfat(x) => x.root,
    };
    let mut folders = Vec::new();
    if moves || matches!(old, Shape::Exfat(_)) {
        let mut waiting = vec![(root, None)];
        while let Some((first, straight)) = waiting.pop() {
            let clusters = chain(&chains, first, straight).await?;
            let mut bytes = Vec::with_capacity(clusters.len() * size);
            for c in &clusters {
                bytes.extend(read(m, from + old.place(*c), per as u64).await?);
                let to = map.one()?;
                map.moved.insert(*c, to);
            }
            if moves {
                waiting.extend(items(&old, &bytes).into_iter().filter(|i| i.counts && i.is_folder && i.first != 0).map(|i| (i.first, i.straight.then(|| i.size.div_ceil(size as u64) as u32))));
            }
            folders.push(Folder { clusters, bytes });
        }
    }
    let of_folders: BTreeSet<u32> = folders.iter().flat_map(|f| f.clusters.iter().copied()).collect();
    for c in lost.into_iter().filter(|c| !dropped.contains(c) && !of_folders.contains(c)) {
        if !map.moved.contains_key(&c) {
            let to = map.one()?;
            map.moved.insert(c, to);
        }
    }

    // 1: the copies.
    let all = map.moved.len() as u64 * per as u64 + 3 * table_len as u64;
    let mut done = 0;
    for (c, to) in map.moved.iter().filter(|(c, _)| !of_folders.contains(c)) {
        let data = read(m, from + old.place(*c), per as u64).await?;
        write(m, from + new.place(*to), &data).await?;
        done += per as u64;
        step(done, all);
    }
    // Files in one piece that aren't any more: the table has to know them from now on.
    let mut pieces = Vec::new();
    for f in &mut folders {
        for i in items(&old, &f.bytes) {
            if i.first == 0 {
                continue;
            }
            let first = if i.is_map { bits.0 } else { map.of(i.first).ok_or("something has no place any more")? };
            match &old {
                Shape::Fat(_) => {
                    put(&mut f.bytes, i.at + 20, &(first >> 16).to_le_bytes()[..2]);
                    put(&mut f.bytes, i.at + 26, &first.to_le_bytes()[..2]);
                }
                Shape::Exfat(_) if !i.counts => {
                    put(&mut f.bytes, i.at + 20, &first.to_le_bytes());
                    if i.is_map {
                        put(&mut f.bytes, i.at + 24, &(new.clusters().div_ceil(8) as u64).to_le_bytes());
                    }
                }
                Shape::Exfat(_) => {
                    let set = &mut f.bytes[i.at..][..i.entries * 32];
                    put(set, 32 + 20, &first.to_le_bytes());
                    let count = i.size.div_ceil(size as u64) as u32;
                    if i.straight && map.is_broken(i.first, count) {
                        set[33] &= !2;
                        pieces.push((i.first, count));
                    }
                    let sum = exfat::set_sum(set);
                    put(set, 2, &sum.to_le_bytes());
                }
            }
        }
        for (c, data) in f.clusters.iter().zip(f.bytes.chunks(size)) {
            write(m, from + new.place(map.of(*c).ok_or(SMALL)?), data).await?;
            done += per as u64;
            step(done, all);
        }
    }

    // The new table, and the new map.
    let mut entries = vec![0; table_len as usize * BLOCK];
    let mut set = |n: u32, e: u32| put(&mut entries, n as usize * 4, &e.to_le_bytes());
    let mut free = Bits::new(new.clusters())?;
    old.entries(m, from, |n, e| {
        if n < 2 {
            return set(n, e);
        }
        if !used.get(n - 2) || dropped.contains(&n) {
            return;
        }
        if let Some(to) = map.of(n) {
            free.set(to - 2, true);
            set(to, if old.is_inside(e) { map.of(e).unwrap_or(0) } else if e >= fat::BAD { e } else { 0 });
        }
    }).await?;
    if let Shape::Fat(f) = &old {
        // These two aren't as the others: a kind, and whether all was in order.
        let first = read(m, from + f.reserved as u64, 1).await?;
        set(0, long(&first, 0));
        set(1, long(&first, 4));
    }
    for (first, count) in pieces {
        for i in 0..count {
            let next = if i + 1 == count { Some(exfat::END) } else { map.of(first + i + 1) };
            set(map.of(first + i).ok_or(SMALL)?, next.ok_or(SMALL)?);
        }
    }
    for i in 0..bits.1 {
        free.set(bits.0 - 2 + i, true);
        set(bits.0 + i, if i + 1 == bits.1 { exfat::END } else { bits.0 + i + 1 });
    }
    if bits.1 > 0 {
        let mut data = free.bytes().to_vec();
        data.resize(bits.1 as usize * size, 0);
        write(m, from + new.place(bits.0), &data).await?;
    }

    // 2: the journal. First what goes to the beginning of the partition, then the table.
    let root = map.of(root).ok_or(SMALL)?;
    let (mut start, mut records) = (Vec::new(), Vec::new());
    match &new {
        Shape::Fat(f) => {
            let mut b = block(m, from).await?;
            put(&mut b, 14, &(f.reserved as u16).to_le_bytes());
            put(&mut b, 19, &[0, 0]);
            put(&mut b, 32, &(len as u32).to_le_bytes());
            put(&mut b, 36, &f.table_len.to_le_bytes());
            put(&mut b, 44, &root.to_le_bytes());
            start.extend(b);
            records.push((0, 1, 0));
            if f.backup > 0 {
                records.push((f.backup, 1, 0));
            }
            if f.info > 0 {
                let mut b = block(m, from + f.info as u64).await?;
                if b[..4] == *b"RRaA" {
                    put(&mut b, 488, &(f.clusters - free.count()).to_le_bytes());
                    put(&mut b, 492, &2u32.to_le_bytes());
                    start.extend(b);
                    records.push((f.info, 1, 1));
                    if f.backup > 0 {
                        records.push((f.backup + f.info, 1, 1));
                    }
                }
            }
            let at = start.len() as u32 / 512;
            records.extend((0..f.copies).map(|i| (f.reserved + i * f.table_len, f.table_len, at)));
        }
        Shape::Exfat(x) => {
            start = read(m, from, 11).await?;
            put(&mut start, 72, &len.to_le_bytes());
            for (at, value) in [(84, x.table_len), (88, x.data), (92, x.clusters), (96, root)] {
                put(&mut start, at, &value.to_le_bytes());
            }
            start[112] = (free.count() as u64 * 100 / x.clusters as u64) as u8;
            let sum = exfat::sum(&start);
            start.extend((0..128).flat_map(|_| sum.to_le_bytes()));
            records.extend([(0, 12, 0), (12, 12, 0), (x.table, x.table_len, 12)]);
        }
    }
    let payload = start.len() / BLOCK + table_len as usize;
    let at = map.taken.room(0, map.clusters, (payload as u32 + 1).div_ceil(per)).ok_or(SMALL)?;
    let at = from + new.place(at + 2);
    write(m, at + 1, &start).await?;
    let mut sum = crc(0, &start);
    for (piece, i) in entries.chunks(MOST as usize * BLOCK).zip(0..) {
        sum = crc(sum, piece);
        m.write(at + 1 + start.len() as u64 / 512 + i * MOST as u64, piece.to_vec()).await?;
        done += piece.len() as u64 / 512;
        step(done, all);
    }
    let mut head = [0; BLOCK];
    put(&mut head, 0, MAGIC);
    let after = Table { first: entry, ..table.clone() };
    put(&mut head, 16, &table.raw(number));
    put(&mut head, 32, &after.raw(number));
    put(&mut head, 48, &from.to_le_bytes());
    for (i, value) in [payload as u32, sum, records.len() as u32].into_iter().enumerate() {
        put(&mut head, 56 + i * 4, &value.to_le_bytes());
    }
    for ((to, count, source), i) in records.into_iter().zip(0..) {
        for (value, k) in [to, count, source].into_iter().zip(0..) {
            put(&mut head, RECORDS + i * 12 + k * 4, &u32::to_le_bytes(value));
        }
    }
    let sum = crc(0, &head[..508]);
    put(&mut head, 508, &sum.to_le_bytes());
    m.write(at, head.to_vec()).await?;
    m.store().await?;
    // What decides has to lead to something that can be read.
    let journal = Journal::read(m, at).await?;

    // 3.
    let (Ok(at), Ok(count)) = (u32::try_from(at), u32::try_from(payload + 1)) else { return Err("an MBR only knows the first 2 TB".into()) };
    let mut cut = [0, 0xFE, 0xFF, 0xFF, CUT, 0xFE, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0];
    put(&mut cut, 8, &at.to_le_bytes());
    put(&mut cut, 12, &count.to_le_bytes());
    m.write(0, table.with_raw(number, &cut).to_vec()).await?;
    m.store().await?;

    // 4.
    journal.replay(m, number, &mut |n| step(done + n, all)).await
}

/// Whether a change of this disk was cut off.
pub async fn is_cut(m: &impl Medium) -> Res<bool> {
    Ok(Table::of(m).await?.parts.iter().any(|p| p.kind == CUT && p.number <= 4))
}

/// Goes on with a change that was cut off.
pub async fn finish(m: &impl Medium, step: Step<'_>) -> Res<()> {
    let table = Table::of(m).await?;
    let cut: Vec<&Part> = table.parts.iter().filter(|p| p.kind == CUT && p.number <= 4).collect();
    if cut.is_empty() {
        return Err("no change was cut off there".into());
    }
    for p in cut {
        let journal = Journal::read(m, p.from).await?;
        let all = 2 * journal.len as u64;
        journal.replay(m, p.number, &mut |n| step(n.min(all), all)).await?;
    }
    Ok(())
}

struct Journal {
    /// Its first block.
    at: u64,
    len: u32,
    after: [u8; 16],
    from: u64,
    records: Vec<(u32, u32, u32)>,
}

impl Journal {
    /// All of it is looked at before anything is written: the place where it should be may have anything.
    async fn read(m: &impl Medium, at: u64) -> Res<Self> {
        const BAD: &str = "what is needed to go on is damaged: nothing was written";
        let head: Block = block(m, at).await?;
        let n = long(&head, 64) as usize;
        if head[..16] != *MAGIC || crc(0, &head[..508]) != long(&head, 508) || !(1..=MOST_RECORDS).contains(&n) {
            return Err(BAD.into());
        }
        let mut after = [0; 16];
        after.copy_from_slice(&head[32..48]);
        let records: Vec<_> = (0..n).map(|i| RECORDS + i * 12).map(|i| (long(&head, i), long(&head, i + 4), long(&head, i + 8))).collect();
        let j = Self { at, len: long(&head, 56), after, from: quad(&head, 48), records };
        let end = j.from + long(&after, 12) as u64;
        let (own, own_end) = (at, at + 1 + j.len as u64);
        let is_right = j.from > 0 && j.from == long(&after, 8) as u64 && end <= m.blocks() && own_end <= m.blocks() && j.records.iter().all(|(to, count, source)| {
            let (to, last) = (j.from + *to as u64, j.from + *to as u64 + *count as u64);
            last <= end && (last <= own || to >= own_end) && source.checked_add(*count).is_some_and(|last| last <= j.len)
        });
        if !is_right {
            return Err(BAD.into());
        }
        let (mut sum, mut done) = (0, 0);
        while done < j.len {
            let n = (j.len - done).min(MOST);
            sum = crc(sum, &read(m, at + 1 + done as u64, n as u64).await?);
            done += n;
        }
        if sum != long(&head, 60) { Err(BAD.into()) } else { Ok(j) }
    }

    async fn replay(&self, m: &impl Medium, number: u32, step: &mut dyn FnMut(u64)) -> Res<()> {
        let mut all = 0;
        for (to, count, source) in &self.records {
            let mut done = 0;
            while done < *count {
                let n = (count - done).min(MOST);
                let data = read(m, self.at + 1 + (source + done) as u64, n as u64).await?;
                m.write(self.from + (to + done) as u64, data).await?;
                done += n;
                all += n as u64;
                step(all);
            }
        }
        m.store().await?;
        // Others may have changed the other entries since.
        let table = Table::of(m).await?;
        m.write(0, table.with_raw(number, &self.after).to_vec()).await?;
        m.store().await
    }
}
