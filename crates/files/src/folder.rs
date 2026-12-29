//! The entries of folders: read, made and taken away.

use crate::card::{BLOCK, Core, Data, Next, Shape, damaged, long, short};
use crate::name::{self, LETTERS, New, Short};
use crate::{Device, Result};
use alloc::{collections::BTreeSet, string::String, vec, vec::Vec};
use luneo_beam_home::Fault;

pub(crate) const ENTRY: usize = 32;
pub(crate) const PER_BLOCK: usize = BLOCK / ENTRY;
/// Of the longest name.
const PARTS: usize = 20;
/// A folder can't have more: 65536 entries.
const MOST: u32 = 4096;

pub(crate) const LOCKED: u8 = 0x01;
const HIDDEN: u8 = 0x02;
const SYSTEM: u8 = 0x04;
const LABEL: u8 = 0x08;
pub(crate) const FOLDER: u8 = 0x10;
pub(crate) const FILE: u8 = 0x20;
const LONG: u8 = 0x0F;
/// In the byte for small letters, where nobody else has it: another entry may have the same contents, as the power went while the
/// file was moved. They are never given back then.
pub(crate) const TWIN: u8 = 0x40;
const GONE: u8 = 0xE5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    /// 0: the root folder of a FAT16.
    pub cluster: u32,
    pub root: bool,
}

/// What a folder has.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub name: String,
    pub short: Short,
    pub kind: u8,
    /// Small letters, and `TWIN`.
    pub flags: u8,
    pub cluster: u32,
    pub size: u32,
    pub time: u64,
    pub place: Place,
}

/// Where its entries are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The entry with everything but the long name.
    pub block: u32,
    pub index: usize,
    /// Those of the long name before it.
    pub parts: usize,
    /// The folder's blocks before this one, the nearest first.
    before: [u32; 2],
}

impl Place {
    /// Of contents that are known without their entry: no block that an entry could be in, but one for each.
    pub fn nowhere(cluster: u32) -> Self {
        Self { block: 0, index: cluster as usize, parts: 0, before: [0; 2] }
    }

    pub fn is_nowhere(&self) -> bool {
        self.block == 0
    }
}

impl Item {
    pub fn is_folder(&self) -> bool {
        self.kind & FOLDER != 0
    }

    pub fn is(&self, name: &str) -> bool {
        name::same(&self.name, name) || name::same(&name::text(&self.short, 0), name)
    }

    /// What other systems hide too.
    pub fn is_hidden(&self) -> bool {
        self.kind & (HIDDEN | SYSTEM) != 0
    }
}

/// The blocks of a folder, one after the other.
#[derive(Clone, Copy)]
pub(crate) struct Walk {
    folder: Folder,
    /// The cluster it is in.
    pub cluster: u32,
    /// Blocks of it that were read, and of all.
    within: u32,
    count: u32,
}

impl Walk {
    pub fn new(folder: Folder) -> Self {
        Self { folder, cluster: folder.cluster, within: 0, count: 0 }
    }
}

/// A long name on its way: its parts come before the file, the last one first.
struct Parts {
    letters: [u16; LETTERS * PARTS],
    next: usize,
    count: usize,
    sum: u8,
}

impl Parts {
    fn take(&mut self, entry: &[u8]) {
        let number = (entry[0] & 0x1F) as usize;
        if entry[0] & 0x40 != 0 && (1..=PARTS).contains(&number) {
            (self.next, self.count, self.sum) = (number, number, entry[13]);
        }
        if number == 0 || number != self.next || entry[13] != self.sum {
            (self.next, self.count) = (0, 0);
            return;
        }
        self.next -= 1;
        for (letter, at) in self.letters[self.next * LETTERS..].iter_mut().zip(places()) {
            *letter = short(entry, at);
        }
    }

    /// The name and its entries, if it belongs to this short one.
    fn name(&mut self, of: &Short) -> Option<(String, usize)> {
        let (count, whole) = (core::mem::take(&mut self.count), self.next == 0 && self.sum == name::sum(of));
        if count == 0 || !whole {
            return None;
        }
        let letters = &self.letters[..count * LETTERS];
        let end = letters.iter().position(|l| *l == 0).unwrap_or(letters.len());
        Some((char::decode_utf16(letters[..end].iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')).collect(), count))
    }
}

/// Where the letters are in an entry.
fn places() -> impl Iterator<Item = usize> {
    (1..11).step_by(2).chain((14..26).step_by(2)).chain((28..32).step_by(2))
}

/// All that is needed to put something into a folder, from one look at it.
pub(crate) struct Survey {
    /// With the same name.
    pub found: Option<Item>,
    shorts: BTreeSet<Short>,
    /// Free entries in one block, enough for the name.
    hole: Option<(u32, usize)>,
    /// The first entry that was never used, and the way on from its block.
    end: Option<(u32, usize)>,
    walk: Walk,
}

/// Where `need` entries in one block are free. `end`: from there on all are.
fn hole(data: &Data, end: usize, need: usize) -> Option<usize> {
    let mut run = 0;
    (0..PER_BLOCK).find_map(|i| {
        run = if i >= end || data[i * ENTRY] == GONE { run + 1 } else { 0 };
        (run == need).then(|| i + 1 - need)
    })
}

fn end_of(data: &Data) -> usize {
    (0..PER_BLOCK).find(|i| data[i * ENTRY] == 0).unwrap_or(PER_BLOCK)
}

/// The bytes of a short entry.
pub(crate) fn entry(short: &Short, kind: u8, flags: u8, cluster: u32, size: u32, time: u64) -> [u8; ENTRY] {
    let mut e = [0; ENTRY];
    e[..11].copy_from_slice(short);
    (e[11], e[12]) = (kind, flags);
    let [date, clock] = dos_time(time).map(u16::to_le_bytes);
    e[14..16].copy_from_slice(&clock);
    e[16..18].copy_from_slice(&date);
    e[18..20].copy_from_slice(&date);
    e[22..24].copy_from_slice(&clock);
    e[24..26].copy_from_slice(&date);
    set_contents(&mut e, cluster, size);
    e
}

fn set_contents(e: &mut [u8], cluster: u32, size: u32) {
    let c = cluster.to_le_bytes();
    e[20..22].copy_from_slice(&c[2..]);
    e[26..28].copy_from_slice(&c[..2]);
    e[28..32].copy_from_slice(&size.to_le_bytes());
}

impl<D: Device> Core<D> {
    /// The short name, first cluster and size that an entry has now. `None`: there is none.
    pub async fn item_at(&self, shape: &Shape, place: Place) -> Result<Option<(Short, u32, u32)>, D::Error> {
        let data = self.read_block(place.block).await?;
        let e = &data[place.index * ENTRY..][..ENTRY];
        let cluster = (if shape.fat32 { short(e, 20) as u32 } else { 0 }) << 16 | short(e, 26) as u32;
        Ok((!matches!(e[0], 0 | GONE)).then(|| (core::array::from_fn(|i| e[i]), cluster, long(e, 28))))
    }

    /// The next block of a folder. `None`: there is no more.
    pub async fn next_block(&self, shape: &Shape, walk: &mut Walk) -> Result<Option<u32>, D::Error> {
        if walk.folder.cluster == 0 {
            walk.count += 1;
            return Ok((walk.count <= shape.root_blocks).then(|| shape.root + walk.count - 1));
        }
        if walk.within == shape.per_cluster {
            match self.next(shape, walk.cluster).await? {
                Next::To(cluster) => (walk.cluster, walk.within) = (cluster, 0),
                Next::End => return Ok(None),
                Next::Nothing => return Err(damaged().into()),
            }
        }
        // Also if the chain comes back to itself.
        if walk.count >= MOST || !shape.contains(walk.cluster) {
            return Err(damaged().into());
        }
        (walk.within, walk.count) = (walk.within + 1, walk.count + 1);
        Ok(Some(shape.block(walk.cluster) + walk.within - 1))
    }

    /// Shows `see` every block with what it has, until the folder's end or until it says false. Returns how far that was.
    pub async fn look(&self, shape: &Shape, folder: Folder, mut see: impl FnMut(u32, &Data, Vec<Item>) -> bool) -> Result<Walk, D::Error> {
        let mut walk = Walk::new(folder);
        let mut parts = Parts { letters: [0; LETTERS * PARTS], next: 0, count: 0, sum: 0 };
        let mut before = [0; 2];
        while let Some(block) = self.next_block(shape, &mut walk).await? {
            let data = self.read_block(block).await?;
            let mut items = Vec::new();
            let end = end_of(&data);
            for (index, e) in data.as_chunks::<ENTRY>().0[..end].iter().enumerate() {
                if e[0] == GONE {
                    parts.count = 0;
                } else if e[11] & 0x3F == LONG {
                    parts.take(e);
                } else {
                    let short: Short = core::array::from_fn(|i| e[i]);
                    let long_name = parts.name(&short);
                    if e[11] & LABEL != 0 || e[0] == b'.' {
                        continue;
                    }
                    let (name, count) = long_name.unwrap_or_else(|| (name::text(&short, e[12]), 0));
                    let cluster = (if shape.fat32 { self::short(e, 20) as u32 } else { 0 }) << 16 | self::short(e, 26) as u32;
                    items.push(Item {
                        name, short, kind: e[11], flags: e[12], cluster, size: long(e, 28), time: seconds(self::short(e, 24), self::short(e, 22)),
                        place: Place { block, index, parts: count, before },
                    });
                }
            }
            if !see(block, &data, items) || end < PER_BLOCK {
                break;
            }
            before = [block, before[0]];
        }
        Ok(walk)
    }

    pub async fn find_in(&self, shape: &Shape, folder: Folder, name: &str) -> Result<Option<Item>, D::Error> {
        let mut found = None;
        self.look(shape, folder, |_, _, items| {
            found = items.into_iter().find(|i| i.is(name));
            found.is_none()
        }).await?;
        Ok(found)
    }

    pub async fn survey(&self, shape: &Shape, folder: Folder, name: &str, new: &New) -> Result<Survey, D::Error> {
        let (mut found, mut shorts, mut first, mut end_at) = (None, BTreeSet::new(), None, None);
        let walk = self.look(shape, folder, |block, data, items| {
            for item in items {
                if item.short.contains(&b'~') {
                    shorts.insert(item.short);
                }
                if found.is_none() && item.is(name) {
                    found = Some(item);
                }
            }
            let end = end_of(data);
            if first.is_none() {
                first = hole(data, end, new.entries()).map(|i| (block, i));
            }
            if end < PER_BLOCK {
                end_at = Some((block, end));
            }
            true
        }).await?;
        Ok(Survey { found, shorts, hole: first, end: end_at, walk })
    }

    /// The first entry of the block that follows has to say that nothing comes after, when this block has no more room to say it. Usually it
    /// does.
    async fn end_after(&self, shape: &Shape, mut walk: Walk) -> Result<(), D::Error> {
        if let Some(block) = self.next_block(shape, &mut walk).await?
            && self.read_block(block).await?[0] != 0
        {
            self.write_block(block, &[0; BLOCK]).await?;
        }
        Ok(())
    }

    /// Puts something into a folder. All of its contents are on the card already. Returns where its short entry is.
    pub async fn add(&self, shape: &Shape, survey: &Survey, new: &New, item: [u8; ENTRY]) -> Result<(u32, usize), D::Error> {
        let entries = entries(new, |s| survey.shorts.contains(s), item);
        let need = entries.len();
        if let Some((block, at)) = survey.hole {
            let mut data = self.read_block(block).await?;
            data[at * ENTRY..][..need * ENTRY].copy_from_slice(entries.as_flattened());
            if let Some((_, end)) = survey.end.filter(|(b, end)| *b == block && at + need > *end) {
                data[(at + need).max(end) * ENTRY..].fill(0);
                if at + need == PER_BLOCK {
                    self.end_after(shape, survey.walk).await?;
                }
            }
            self.commit(block, &data).await?;
            return Ok((block, at + need - 1));
        }
        // From the beginning of the next block on. Nobody sees it as long as the end is still before it.
        let mut walk = survey.walk;
        let count = need.div_ceil(PER_BLOCK);
        let mut blocks = Vec::new();
        while blocks.len() < count {
            let Some(block) = self.next_block(shape, &mut walk).await? else { break };
            blocks.push(block);
        }
        let missing = (count - blocks.len()) as u32;
        let mut link = None;
        if missing > 0 {
            let clusters = missing.div_ceil(shape.per_cluster);
            if walk.folder.cluster == 0 || walk.count + clusters * shape.per_cluster > MOST {
                return Err(Fault::Full.into());
            }
            let taken = self.take(shape, clusters as usize).await?;
            for cluster in &taken {
                let own = ((count - blocks.len()) as u32).min(shape.per_cluster);
                blocks.extend((0..own).map(|i| shape.block(*cluster) + i));
                self.clear_blocks(shape.block(*cluster) + own, shape.per_cluster - own).await?;
            }
            link = Some((walk.cluster, taken[0]));
        } else if need == count * PER_BLOCK {
            self.end_after(shape, walk).await?;
        }
        self.halfway.set(true);
        for (block, part) in blocks.iter().zip(entries.chunks(PER_BLOCK)).rev() {
            let mut data = [0; BLOCK];
            data[..part.len() * ENTRY].copy_from_slice(part.as_flattened());
            self.write_block(*block, &data).await?;
        }
        if let Some((from, to)) = link {
            // The new ones are whole before the folder goes on there.
            self.flush(shape).await?;
            self.link(shape, from, Some(to)).await?;
            self.flush(shape).await?;
        }
        if let Some((block, end)) = survey.end {
            let mut data = self.read_block(block).await?;
            data[end * ENTRY..].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] = GONE);
            self.commit(block, &data).await?;
        }
        self.committed.set(true);
        Ok((blocks[count - 1], (need - 1) % PER_BLOCK))
    }

    /// Changes what an entry says of its contents, in one write.
    pub async fn change(&self, place: Place, flags: u8, cluster: u32, size: u32) -> Result<(), D::Error> {
        let mut data = self.read_block(place.block).await?;
        let e = &mut data[place.index * ENTRY..][..ENTRY];
        let [date, clock] = dos_time(self.time.get()).map(u16::to_le_bytes);
        e[12] = flags;
        e[18..20].copy_from_slice(&date);
        e[22..24].copy_from_slice(&clock);
        e[24..26].copy_from_slice(&date);
        // Backups go by it.
        e[11] |= FILE;
        set_contents(e, cluster, size);
        self.commit(place.block, &data).await
    }

    pub async fn set_flags(&self, block: u32, index: usize, flags: u8) -> Result<(), D::Error> {
        self.halfway.set(true);
        let mut data = self.read_block(block).await?;
        data[index * ENTRY + 12] = flags;
        self.write_block(block, &data).await
    }

    /// Takes the entries away, the one that counts first.
    pub async fn cross_out(&self, place: Place) -> Result<(), D::Error> {
        let mut left = place.parts + 1;
        let mut end = place.index + 1;
        for block in [place.block, place.before[0], place.before[1]] {
            let count = left.min(end);
            let mut data = self.read_block(block).await?;
            data[(end - count) * ENTRY..end * ENTRY].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] = GONE);
            self.commit(block, &data).await?;
            (left, end) = (left - count, PER_BLOCK);
            if left == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Gives something another name in its folder with a single write, if all of it fits into its block. False: nothing was done.
    pub async fn rename_in_place(&self, shape: &Shape, survey: &Survey, old: &Item, new: &New, item: [u8; ENTRY]) -> Result<bool, D::Error> {
        let Place { block, index, parts, .. } = old.place;
        if parts > index {
            return Ok(false);
        }
        let mut data = self.read_block(block).await?;
        let end = end_of(&data);
        data[(index - parts) * ENTRY..(index + 1) * ENTRY].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] = GONE);
        let need = new.entries();
        let Some(at) = hole(&data, end, need) else { return Ok(false) };
        // Its own short name may stay.
        let entries = entries(new, |s| survey.shorts.contains(s) && *s != old.short, item);
        data[at * ENTRY..][..need * ENTRY].copy_from_slice(entries.as_flattened());
        if at + need > end {
            data[(at + need) * ENTRY..].fill(0);
            if at + need == PER_BLOCK {
                self.end_after(shape, survey.walk).await?;
            }
        }
        self.commit(block, &data).await?;
        Ok(true)
    }
}

/// A name's entries in their order on the card, with `item` as the last one but for its short name.
fn entries(new: &New, taken: impl Fn(&Short) -> bool, mut item: [u8; ENTRY]) -> Vec<[u8; ENTRY]> {
    let short = new.short(taken);
    let mut out = vec![];
    for (i, letters) in new.long.chunks(LETTERS).enumerate().rev() {
        let mut e = [0; ENTRY];
        let last = (i + 1) * LETTERS >= new.long.len();
        (e[0], e[11], e[13]) = ((i + 1) as u8 | if last { 0x40 } else { 0 }, LONG, name::sum(&short));
        // A zero ends it, if there is room for one, and then nothing.
        let letters = letters.iter().copied().chain([0]).chain(core::iter::repeat(0xFFFF));
        places().zip(letters).for_each(|(at, l)| e[at..at + 2].copy_from_slice(&l.to_le_bytes()));
        out.push(e);
    }
    item[..11].copy_from_slice(&short);
    item[12] = item[12] & TWIN | new.small;
    out.push(item);
    out
}

/// Date and time of day as entries have them. Zeros: unknown.
pub fn dos_time(seconds: u64) -> [u16; 2] {
    let (days, s) = (seconds / 86400, seconds % 86400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as u64;
    if !(1980..2108).contains(&year) {
        return [0; 2];
    }
    [((year - 1980) << 9 | month << 5 | (doy - (153 * mp + 2) / 5 + 1)) as u16, ((s / 3600) << 11 | (s / 60 % 60) << 5 | (s % 60 / 2)) as u16]
}

pub(crate) fn seconds(date: u16, clock: u16) -> u64 {
    let (date, clock) = (date as u64, clock as u64);
    let (year, month, day) = (1980 + (date >> 9), date >> 5 & 15, date & 31);
    if !(1..=12).contains(&month) || day == 0 {
        return 0;
    }
    // Howard Hinnant's days_from_civil.
    let y = year - (month <= 2) as u64;
    let doy = (153 * (month + if month > 2 { 0 } else { 12 } - 3) + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + doy - 719_468;
    days * 86400 + (clock >> 11) * 3600 + (clock >> 5 & 63) * 60 + (clock & 31) * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_come_back() {
        for time in [315_532_800, 951_782_400, 1_798_471_502, 1_803_859_198, 4_102_444_798] {
            let [date, clock] = dos_time(time);
            assert_eq!(seconds(date, clock), time);
        }
        assert_eq!((dos_time(0), seconds(0, 0), dos_time(1_798_471_502)[0]), ([0; 2], 0, 46 << 9 | 12 << 5 | 28));
    }

    #[test]
    fn holes() {
        let mut data = [b'A'; BLOCK];
        assert_eq!((hole(&data, 16, 1), hole(&data, 14, 2), hole(&data, 14, 3)), (None, Some(14), None));
        data[5 * ENTRY] = GONE;
        data[13 * ENTRY] = GONE;
        assert_eq!((hole(&data, 16, 1), hole(&data, 14, 2), hole(&data, 14, 3), hole(&data, 16, 2)), (Some(5), Some(13), Some(13), None));
    }
}
