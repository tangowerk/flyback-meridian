//! Folders of exFAT. A name has a set of entries there, with a sum over all of them: a set of which only a part was written isn't there at all.
//!
//! So the first two entries of a set, which have the sum and everything about the contents, have to be in one block: then one write
//! changes both. Our own sets are always like this. One of somebody else that isn't gets another place before it is changed: see `gather`.

use crate::card::{BLOCK, Core, Data, damaged, long, short};
use crate::exfat::{Cases, Chain, Shape};
use crate::folder::{ENTRY, PER_BLOCK, dos_time, seconds};
use crate::{Device, Result};
use alloc::{boxed::Box, rc::Rc, string::String, vec, vec::Vec};
use luneo_beam_home::{Fault, Zone};

pub(crate) type Raw = [u8; ENTRY];

/// Blocks of a folder: 262144 entries.
const MOST: u32 = 16 << 10;
/// Letters of a name, and those in one entry.
const LONGEST: usize = 255;
const LETTERS: usize = 15;

const FILE: u8 = 0x85;
const STREAM: u8 = 0xC0;
const NAME: u8 = 0xC1;
/// An entry that isn't in use: those from 0x80 on are.
const USED: u8 = 0x80;
const NOTHING: u8 = 0x05;

pub(crate) const LOCKED: u16 = 0x01;
const HIDDEN: u16 = 0x06;
pub(crate) const FOLDER: u16 = 0x10;
pub(crate) const ORDINARY: u16 = 0x20;

/// In a byte of the first entry that is reserved: another set may have the same contents, as the power went while the file was moved.
const TWIN: (usize, u8) = (31, 0x40);

/// The first day there is, if nobody knows better: zeros are no date.
const NO_DATE: u32 = (1 << 5 | 1) << 16;

/// What an entry says of the contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Contents {
    pub cluster: u32,
    pub straight: bool,
    pub size: u64,
    /// So much was written; behind it are zeros, whatever is there.
    pub valid: u64,
}

impl Contents {
    pub const NONE: Self = Self { cluster: 0, straight: false, size: 0, valid: 0 };

    pub fn chain(&self, s: &Shape) -> Option<Chain> {
        Some(Chain { first: self.cluster, straight: self.straight, count: if self.cluster == 0 { 0 } else { s.count(self.size)? } })
    }

    pub fn with(self, chain: Chain) -> Self {
        Self { cluster: chain.first, straight: chain.straight, ..self }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub name: String,
    pub kind: u16,
    pub contents: Contents,
    /// As the clock showed it, and in UTC.
    pub local: u64,
    pub time: u64,
    pub twin: bool,
    /// It has entries that nobody knows here.
    pub strange: bool,
    raw: Vec<Raw>,
    /// Its blocks, and where it begins in the first one.
    blocks: Vec<u32>,
    index: usize,
}

impl Item {
    pub fn is_folder(&self) -> bool {
        self.kind & FOLDER != 0
    }

    pub fn is_hidden(&self) -> bool {
        self.kind & HIDDEN != 0
    }

    pub fn place(&self) -> (u32, usize) {
        (self.blocks[0], self.index)
    }

    /// Contents that are known without their entries.
    pub fn nowhere(contents: Contents) -> Self {
        Self { name: String::new(), kind: ORDINARY, contents, local: 0, time: 0, twin: false, strange: false, raw: Vec::new(), blocks: vec![0], index: contents.cluster as usize }
    }

    pub fn is_nowhere(&self) -> bool {
        self.blocks[0] == 0
    }

    /// Its first two entries are in two blocks.
    fn is_torn(&self) -> bool {
        self.index + 1 == PER_BLOCK
    }

    /// It can be changed with one write, and nobody else has its contents.
    pub fn is_ours(&self) -> bool {
        !self.is_torn() && !self.twin
    }

    fn units(&self) -> Vec<u16> {
        units(&self.raw)
    }

    /// Clusters that belong to entries nobody knows.
    pub fn others(&self) -> impl Iterator<Item = Contents> {
        self.raw[1..].iter().filter(|e| !matches!(e[0], STREAM | NAME) && e[1] & 1 != 0).map(|e| {
            let size = quad(e, 24);
            Contents { cluster: long(e, 20), straight: e[1] & 2 != 0, size, valid: size }
        })
    }
}

fn quad(b: &[u8], at: usize) -> u64 {
    long(b, at) as u64 | (long(b, at + 4) as u64) << 32
}

fn units(raw: &[Raw]) -> Vec<u16> {
    let len = raw[1][3] as usize;
    raw[2..].iter().filter(|e| e[0] == NAME).flat_map(|e| e[2..].as_chunks::<2>().0).map(|b| u16::from_le_bytes(*b)).take(len).collect()
}

fn set_sum(raw: &[Raw]) -> u16 {
    raw.as_flattened().iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |sum, (_, b)| sum.rotate_right(1).wrapping_add(*b as u16))
}

fn seal(raw: &mut [Raw]) {
    let sum = set_sum(raw).to_le_bytes();
    raw[0][2..4].copy_from_slice(&sum);
}

fn put_contents(e: &mut Raw, c: Contents) {
    // Nothing follows from the second bit if there are no clusters.
    e[1] = 1 | if c.straight && c.cluster != 0 { 2 } else { 0 };
    e[8..16].copy_from_slice(&c.valid.to_le_bytes());
    e[20..24].copy_from_slice(&c.cluster.to_le_bytes());
    e[24..32].copy_from_slice(&c.size.to_le_bytes());
}

/// Its bytes for the time, those for the odd second, and the zone.
fn stamp(local: u64, zone: Zone) -> ([u8; 4], u8, u8) {
    let [date, clock] = dos_time(local);
    let quarters = (local as i64 - zone.utc(local) as i64) / 900;
    let known = date != 0;
    (if known { (date as u32) << 16 | clock as u32 } else { NO_DATE }.to_le_bytes(), if known { (local % 2) as u8 * 100 } else { 0 }, if known { 0x80 | (quarters as u8 & 0x7F) } else { 0 })
}

fn put_times(raw: &mut Raw, local: u64, zone: Zone, is_new: bool) {
    let (time, odd, offset) = stamp(local, zone);
    raw[12..16].copy_from_slice(&time);
    raw[16..20].copy_from_slice(&time);
    (raw[21], raw[23], raw[24]) = (odd, offset, offset);
    if is_new {
        raw[8..12].copy_from_slice(&time);
        (raw[20], raw[22]) = (odd, offset);
    }
}

/// A name for something new, as others can have it, too.
pub(crate) fn check_name(name: &str) -> core::result::Result<Vec<u16>, Fault> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let bad = |c: char| c < ' ' || c == '\u{7F}' || "\"*/:<>?\\|".contains(c);
    if name.is_empty() || units.len() > LONGEST || name.chars().any(bad) || name.ends_with(['.', ' ']) { Err(Fault::BadName) } else { Ok(units) }
}

/// The entries of something new.
pub(crate) fn make(cases: &Cases, name: &[u16], kind: u16, contents: Contents, local: u64, zone: Zone) -> Vec<Raw> {
    let (mut file, mut stream) = ([0; ENTRY], [0; ENTRY]);
    (file[0], stream[0]) = (FILE, STREAM);
    file[4..6].copy_from_slice(&kind.to_le_bytes());
    put_times(&mut file, local, zone, true);
    put_contents(&mut stream, contents);
    named(cases, file, stream, name, false)
}

/// The same entries with another name.
fn named(cases: &Cases, mut file: Raw, mut stream: Raw, name: &[u16], twin: bool) -> Vec<Raw> {
    let parts = name.chunks(LETTERS);
    file[1] = 1 + parts.len() as u8;
    file[TWIN.0] = if twin { TWIN.1 } else { 0 };
    stream[3] = name.len() as u8;
    stream[4..6].copy_from_slice(&hash(cases, name).to_le_bytes());
    let mut raw = vec![file, stream];
    for part in parts {
        let mut e = [0; ENTRY];
        e[0] = NAME;
        e[2..].as_chunks_mut::<2>().0.iter_mut().zip(part).for_each(|(b, u)| *b = u.to_le_bytes());
        raw.push(e);
    }
    seal(&mut raw);
    raw
}

fn hash(cases: &Cases, name: &[u16]) -> u16 {
    name.iter().flat_map(|u| cases.up(*u).to_le_bytes()).fold(0u16, |hash, b| hash.rotate_right(1).wrapping_add(b as u16))
}

fn same(cases: &Cases, a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| cases.up(*a) == cases.up(*b))
}

/// From a whole set, if it is one.
fn item(raw: Vec<Raw>, blocks: Vec<u32>, index: usize, zone: Zone) -> Option<Item> {
    if raw.len() < 3 || raw[1][0] != STREAM || set_sum(&raw) != short(&raw[0], 2) {
        return None;
    }
    let units = units(&raw);
    let (file, stream) = (&raw[0], &raw[1]);
    if units.is_empty() || units.len() != stream[3] as usize {
        return None;
    }
    let names = units.len().div_ceil(LETTERS);
    // A name that a path would misunderstand.
    let name: String = char::decode_utf16(units.iter().copied()).map(|c| c.ok().filter(|c| *c != '/' && *c != '\0').unwrap_or('\u{FFFD}')).collect();
    if name == "." || name == ".." {
        return None;
    }
    let has_clusters = stream[1] & 1 != 0;
    let size = quad(stream, 24);
    let contents = if has_clusters { Contents { cluster: long(stream, 20), straight: stream[1] & 2 != 0, size, valid: quad(stream, 8).min(size) } } else { Contents::NONE };
    let unknown = long(file, 12) == NO_DATE && file[23] & 0x80 == 0;
    let local = if unknown { 0 } else { seconds(short(file, 14), short(file, 12)) + (file[21] / 100).min(1) as u64 };
    // Quarters of an hour with a sign, in seven bits.
    let quarters = ((file[23] << 1) as i8 >> 1) as i64;
    let time = if file[23] & 0x80 != 0 { local.saturating_add_signed(-quarters * 900) } else { zone.utc(local) };
    let strange = raw[2..].iter().filter(|e| e[0] == NAME).count() != names || raw.len() != 2 + names;
    Some(Item { name, kind: short(file, 4), contents, local, time, twin: file[TWIN.0] & TWIN.1 != 0, strange, raw, blocks, index })
}

/// A folder and the way to it: when it grows, that is written in the one above.
#[derive(Clone, Debug)]
pub(crate) struct Folder {
    chain: Chain,
    /// `None`: the root.
    pub of: Option<Rc<(Folder, Item)>>,
}

impl Folder {
    pub fn root(s: &Shape) -> Self {
        Self { chain: Chain { first: s.root, straight: false, count: u32::MAX }, of: None }
    }

    pub fn new(s: &Shape, above: Folder, item: Item) -> core::result::Result<Self, Fault> {
        let chain = item.contents.chain(s).ok_or_else(damaged)?;
        Ok(Self { chain, of: Some(Rc::new((above, item))) })
    }

    /// Whether it is this one: everyone has clusters of its own.
    pub fn is(&self, cluster: u32) -> bool {
        self.chain.first == cluster
    }

    pub fn first(&self) -> u32 {
        self.chain.first
    }
}

/// The blocks of a folder, one after the other.
#[derive(Clone, Copy)]
pub(crate) struct Walk {
    chain: Chain,
    /// The last cluster it was in, and how many before it.
    cluster: u32,
    clusters: u32,
    within: u32,
    count: u32,
}

/// All that is needed to put something into a folder, from one look at it.
pub(crate) struct Survey {
    /// All with this name: there may be two if the power went.
    pub found: Vec<Item>,
    /// Free entries in one block, enough for the set.
    hole: Option<(u32, usize)>,
    /// The first entry that was never used.
    end: Option<(u32, usize)>,
    walk: Walk,
}

fn end_of(data: &Data) -> usize {
    (0..PER_BLOCK).find(|i| data[i * ENTRY] == 0).unwrap_or(PER_BLOCK)
}

/// Where `need` entries in one block are free. Behind `end` all are.
fn hole(data: &Data, end: usize, need: usize) -> Option<usize> {
    let mut run = 0;
    (0..PER_BLOCK).find_map(|i| {
        run = if i >= end || data[i * ENTRY] < USED { run + 1 } else { 0 };
        (run == need).then(|| i + 1 - need)
    })
}

impl<D: Device> Core<D> {
    async fn ex_next_block(&self, s: &Shape, walk: &mut Walk) -> Result<Option<u32>, D::Error> {
        if walk.chain.count == 0 {
            return Ok(None);
        }
        if walk.within == s.per_cluster {
            if walk.clusters + 1 >= walk.chain.count {
                return Ok(None);
            }
            let next = if walk.chain.straight { Some(walk.cluster + 1).filter(|c| s.contains(*c)) } else { self.ex_next(s, walk.cluster).await? };
            match next {
                Some(cluster) => (walk.cluster, walk.clusters, walk.within) = (cluster, walk.clusters + 1, 0),
                // The size of the root folder is that of its chain.
                None if walk.chain.count == u32::MAX => return Ok(None),
                None => return Err(damaged().into()),
            }
        }
        // Also if the chain comes back to itself.
        if walk.count >= MOST || !s.contains(walk.cluster) {
            return Err(damaged().into());
        }
        (walk.within, walk.count) = (walk.within + 1, walk.count + 1);
        Ok(Some(s.block(walk.cluster) + walk.within - 1))
    }

    /// Shows `see` every block with the sets that end there, until the folder's end or until it says false.
    pub async fn ex_look(&self, s: &Shape, folder: &Folder, mut see: impl FnMut(u32, &Data, Vec<Item>) -> bool) -> Result<Walk, D::Error> {
        let mut walk = Walk { chain: folder.chain, cluster: folder.chain.first, clusters: 0, within: 0, count: 0 };
        // The set that goes on: its entries, blocks, where it began, and how many are missing.
        let mut open: Option<(Vec<Raw>, Vec<u32>, usize, usize)> = None;
        while let Some(block) = self.ex_next_block(s, &mut walk).await? {
            let data = self.read_block(block).await?;
            let end = end_of(&data);
            let mut items = Vec::new();
            for (index, e) in data.as_chunks::<ENTRY>().0[..end].iter().enumerate() {
                if e[0] == FILE {
                    open = Some((vec![*e], vec![block], index, e[1] as usize));
                } else if e[0] >= STREAM
                    && let Some((raw, blocks, _, left)) = &mut open
                {
                    raw.push(*e);
                    if blocks.last() != Some(&block) {
                        blocks.push(block);
                    }
                    *left = left.saturating_sub(1);
                } else {
                    open = None;
                }
                if let Some((raw, blocks, at, _)) = open.take_if(|o| o.3 == 0) {
                    items.extend(item(raw, blocks, at, self.zone.get()));
                }
            }
            if !see(block, &data, items) || end < PER_BLOCK {
                break;
            }
        }
        Ok(walk)
    }

    pub async fn ex_find_in(&self, s: &Shape, folder: &Folder, name: &str) -> Result<Option<Item>, D::Error> {
        let (cases, name) = (self.ex.cases.borrow().clone(), name.encode_utf16().collect::<Vec<_>>());
        let mut found = None;
        self.ex_look(s, folder, |_, _, items| {
            found = items.into_iter().find(|i| same(&cases, &i.units(), &name));
            found.is_none()
        }).await?;
        Ok(found)
    }

    /// `need`: entries of what is to be put there.
    pub async fn ex_survey(&self, s: &Shape, folder: &Folder, name: &[u16], need: usize) -> Result<Survey, D::Error> {
        let cases = self.ex.cases.borrow().clone();
        let (mut found, mut first, mut end_at) = (Vec::new(), None, None);
        let walk = self.ex_look(s, folder, |block, data, items| {
            found.extend(items.into_iter().filter(|i| same(&cases, &i.units(), name)));
            let end = end_of(data);
            if first.is_none() {
                first = hole(data, end, need).map(|i| (block, i));
            }
            if end < PER_BLOCK {
                end_at = Some((block, end));
            }
            true
        }).await?;
        Ok(Survey { found, hole: first, end: end_at, walk })
    }

    /// The first entry of the block that follows has to say that nothing comes after.
    async fn ex_end_after(&self, s: &Shape, mut walk: Walk) -> Result<(), D::Error> {
        if let Some(block) = self.ex_next_block(s, &mut walk).await?
            && self.read_block(block).await?[0] != 0
        {
            self.write_block(block, &[0; BLOCK]).await?;
        }
        Ok(())
    }

    /// Puts a set into a folder. All of its contents are on the medium already.
    pub async fn ex_add(&self, s: &Shape, folder: &Folder, survey: &Survey, raw: Vec<Raw>) -> Result<Item, D::Error> {
        let need = raw.len();
        let done = |raw, blocks, index| item(raw, blocks, index, self.zone.get()).ok_or_else(|| damaged().into());
        if let Some((block, at)) = survey.hole {
            let mut data = self.read_block(block).await?;
            data[at * ENTRY..][..need * ENTRY].copy_from_slice(raw.as_flattened());
            if let Some((_, end)) = survey.end.filter(|(b, end)| *b == block && at + need > *end) {
                data[(at + need).max(end) * ENTRY..].fill(0);
                if at + need == PER_BLOCK {
                    self.ex_end_after(s, survey.walk).await?;
                }
            }
            self.commit(block, &data).await?;
            return done(raw, vec![block], at);
        }
        // From the beginning of the next block on. Nobody sees it as long as the end is before it.
        let mut walk = survey.walk;
        let count = need.div_ceil(PER_BLOCK);
        let mut blocks = Vec::new();
        while blocks.len() < count {
            let Some(block) = self.ex_next_block(s, &mut walk).await? else { break };
            blocks.push(block);
        }
        let mut new = Vec::new();
        if blocks.len() < count {
            let clusters = ((count - blocks.len()) as u32).div_ceil(s.per_cluster);
            if walk.count + clusters * s.per_cluster > MOST {
                return Err(Fault::Other("this folder is full".into()).into());
            }
            new = self.ex_find_free(s, clusters, (walk.chain.count > 0).then_some(walk.cluster)).await?;
            for cluster in &new {
                let own = ((count - blocks.len()) as u32).min(s.per_cluster);
                blocks.extend((0..own).map(|i| s.block(*cluster) + i));
                self.clear_blocks(s.block(*cluster) + own, s.per_cluster - own).await?;
            }
        } else if need == count * PER_BLOCK {
            self.ex_end_after(s, walk).await?;
        }
        self.halfway.set(true);
        for (block, part) in blocks.iter().zip(raw.chunks(PER_BLOCK)).rev() {
            let mut data = [0; BLOCK];
            data[..part.len() * ENTRY].copy_from_slice(part.as_flattened());
            // The first one is seen, if the block before it has no end.
            self.fence();
            self.write_block(*block, &data).await?;
        }
        self.fence();
        if !new.is_empty() {
            self.ex_extend(s, folder, walk, &new).await?;
        }
        if let Some((block, end)) = survey.end {
            let mut data = self.read_block(block).await?;
            data[end * ENTRY..].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] = NOTHING);
            self.commit(block, &data).await?;
        }
        self.committed.set(true);
        done(raw, blocks, 0)
    }

    /// Gives a folder more clusters, which have their contents already.
    async fn ex_extend(&self, s: &Shape, folder: &Folder, walk: Walk, new: &[u32]) -> Result<(), D::Error> {
        let Some(of) = &folder.of else {
            // How long the root folder is only its chain says.
            let chain = Chain { first: s.root, straight: false, count: walk.clusters + 1 };
            self.ex_grow(s, chain, walk.cluster, new).await?;
            return Ok(());
        };
        let (above, item) = &**of;
        let moved;
        let item = if item.is_torn() {
            // That may make the folder above grow, too, and so on up to the root.
            moved = Box::pin(self.ex_gather(s, above, item)).await?;
            &moved
        } else {
            item
        };
        let chain = self.ex_grow(s, folder.chain, walk.cluster, new).await?;
        let size = chain.count as u64 * s.cluster_size();
        self.ex_change(item, Contents { size, valid: size, ..item.contents.with(chain) }, item.twin).await?;
        Ok(())
    }

    /// Moves a set whose first two entries are in two blocks to a place where they are in one. For a moment the name is there twice.
    pub async fn ex_gather(&self, s: &Shape, folder: &Folder, item: &Item) -> Result<Item, D::Error> {
        if !item.is_torn() {
            return Ok(item.clone());
        }
        let marked = item.contents.cluster != 0;
        let survey = self.ex_survey(s, folder, &[], item.raw.len()).await?;
        if marked {
            self.ex_set_twin(item, true).await?;
        }
        let mut raw = item.raw.clone();
        raw[0][TWIN.0] = if marked { TWIN.1 } else { 0 };
        seal(&mut raw);
        let new = match self.ex_add(s, folder, &survey, raw).await {
            Err(crate::Error::Fault(why)) => {
                self.ex_set_twin(item, item.twin).await?;
                return Err(why.into());
            }
            new => new?,
        };
        self.ex_cross_out(item).await?;
        if marked && !item.twin {
            self.ex_set_twin(&new, false).await?;
        }
        Ok(Item { twin: item.twin, ..new })
    }

    /// Writes the entries of a set that are in its first block: `raw` differs from what is there only in the first two, if those are in one.
    async fn ex_write_head(&self, item: &Item, raw: &[Raw], counts: bool) -> Result<(), D::Error> {
        let mut data = self.read_block(item.blocks[0]).await?;
        let n = raw.len().min(PER_BLOCK - item.index);
        data[item.index * ENTRY..][..n * ENTRY].copy_from_slice(raw[..n].as_flattened());
        if counts { self.commit(item.blocks[0], &data).await } else { self.write_block(item.blocks[0], &data).await }
    }

    /// Changes what a set says of its contents, in one write.
    pub async fn ex_change(&self, item: &Item, contents: Contents, twin: bool) -> Result<Item, D::Error> {
        if item.is_torn() || item.strange {
            return Err(Fault::ReadOnly.into());
        }
        let mut new = Item { contents, twin, ..item.clone() };
        put_times(&mut new.raw[0], self.time.get(), self.zone.get(), false);
        if !item.is_folder() {
            // Backups go by it.
            new.raw[0][4] |= ORDINARY as u8;
        }
        new.raw[0][TWIN.0] = if twin { TWIN.1 } else { 0 };
        put_contents(&mut new.raw[1], contents);
        seal(&mut new.raw);
        self.ex_write_head(item, &new.raw, true).await?;
        Ok(new)
    }

    /// The mark and the sum are in the same entry, so this one may be torn. The set stays what it is otherwise.
    pub async fn ex_set_twin(&self, item: &Item, twin: bool) -> Result<(), D::Error> {
        self.halfway.set(true);
        // It may have been changed since it was looked at, but for its place.
        let mut raw = item.raw.clone();
        raw[0][TWIN.0] = if twin { TWIN.1 } else { 0 };
        seal(&mut raw);
        self.fence();
        self.ex_write_head(item, &raw, false).await?;
        self.fence();
        Ok(())
    }

    /// Takes a set away, the entry that counts first.
    pub async fn ex_cross_out(&self, item: &Item) -> Result<(), D::Error> {
        let (mut left, mut at) = (item.raw.len(), item.index);
        for block in &item.blocks {
            let count = left.min(PER_BLOCK - at);
            let mut data = self.read_block(*block).await?;
            data[at * ENTRY..][..count * ENTRY].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] &= !USED);
            self.commit(*block, &data).await?;
            (left, at) = (left - count, 0);
        }
        Ok(())
    }

    /// The entries of `item` under another name.
    pub fn ex_renamed(&self, item: &Item, name: &[u16], twin: bool) -> Vec<Raw> {
        named(&self.ex.cases.borrow(), item.raw[0], item.raw[1], name, twin)
    }

    /// Gives something another name in its folder with a single write, if all of it fits into its block. False: nothing was done.
    pub async fn ex_rename_in_place(&self, s: &Shape, survey: &Survey, old: &Item, raw: &[Raw]) -> Result<bool, D::Error> {
        let [block] = old.blocks[..] else { return Ok(false) };
        let mut data = self.read_block(block).await?;
        let end = end_of(&data);
        data[old.index * ENTRY..][..old.raw.len() * ENTRY].as_chunks_mut::<ENTRY>().0.iter_mut().for_each(|e| e[0] &= !USED);
        let need = raw.len();
        let Some(at) = hole(&data, end, need) else { return Ok(false) };
        data[at * ENTRY..][..need * ENTRY].copy_from_slice(raw.as_flattened());
        if at + need > end {
            data[(at + need) * ENTRY..].fill(0);
            if at + need == PER_BLOCK {
                self.ex_end_after(s, survey.walk).await?;
            }
        }
        self.commit(block, &data).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_come_back() {
        let cases = Cases::default();
        for (time, zone) in [(1_798_471_503, Zone::Utc), (1_798_471_502, Zone::Fixed(-210)), (1_798_471_501, Zone::Central)] {
            let name: Vec<u16> = "Größe und noch mehr 日本.d64".encode_utf16().collect();
            let contents = Contents { cluster: 77, straight: true, size: 5 << 32, valid: 9 };
            let raw = make(&cases, &name, ORDINARY, contents, zone.local(time), zone);
            // In another zone it is still the same moment.
            let back = item(raw.clone(), vec![5], 3, Zone::Uk).unwrap();
            assert_eq!((back.name.as_str(), back.contents, back.time, back.local, back.kind), ("Größe und noch mehr 日本.d64", contents, time, zone.local(time), ORDINARY));
            for i in 0..raw.len() * ENTRY {
                let mut bad = raw.clone();
                bad.as_flattened_mut()[i] ^= 0x10;
                assert!(item(bad, vec![5], 3, zone).is_none(), "{i}");
            }
        }
    }
}
