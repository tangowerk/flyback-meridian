//! The operations.

use crate::card::{BLOCK, Core, Next, Shape, damaged, in_order, pause};
use crate::folder::{ENTRY, FILE, FOLDER, Folder, Item, LOCKED, Place, Survey, TWIN, entry};
use crate::name::{self, New};
use crate::{Device, Done, Error, Found, Request, Result, Run};
use alloc::{collections::{BTreeMap, BTreeSet}, format, rc::Rc, string::{String, ToString}, vec::Vec};
use flyback_home::{Entry, Fault, Kind, Room, Zone};

/// Files that are remembered: a guest's, and those of others beside it.
const OPEN: usize = 4;
/// Clusters from one mark to the next.
const STEP: u32 = 128;
/// Blocks of the table that are counted at once, whatever is noted: half a second.
const SOON: u32 = 1024;
const TOO_LONG: &str = "with FAT32 a file has to be smaller than 4 GB: only a disk with exFAT takes it";
/// A file grows by so many clusters at a time: less has to be remembered, and less is lost if the power goes.
const GROW: usize = 2048;

/// A file that was used: whoever goes on with it needn't look for it again.
pub(crate) struct Open {
    path: String,
    item: Item,
    /// One of its clusters, and which one that is.
    at: Option<(u32, u32)>,
    /// Every so many clusters the one that is there, as far as anybody has been: the chain can't be followed backwards.
    marks: Vec<u32>,
}

impl Open {
    fn new(path: &str, item: Item) -> Self {
        Self { path: path.to_string(), item, at: None, marks: Vec::new() }
    }
}

/// The end of a file that grows, as long as only the memory knows of it. Its clusters are still free for everybody who reads the card: if the
/// power goes the file is as long as it was, and nothing is lost but these last pieces.
#[derive(Clone)]
pub(crate) struct Tail {
    path: String,
    /// As it is in the folder, but for the size.
    item: Item,
    /// The last cluster that its chain has on the card.
    last: u32,
    /// Those behind it, in their order.
    list: Vec<u32>,
    /// The same, to be found quickly.
    pub new: BTreeSet<u32>,
    pub size: u32,
}

/// So many bytes or clusters of a tail at most.
const LONGEST: usize = 8 << 20;
const MOST: usize = 2048;

fn found(item: Item, zone: Zone) -> Found {
    let folder = item.is_folder();
    let entry = Entry { name: item.name, kind: if folder { Kind::Folder } else { Kind::File }, size: if folder { 0 } else { item.size as u64 }, time: zone.utc(item.time) };
    Found { entry, cluster: item.cluster, stamp: item.time }
}

impl Folder {
    fn of(shape: &Shape, item: &Item) -> Self {
        // Some systems note the root folder as 0.
        if item.cluster == 0 { Self::root(shape) } else { Self { cluster: item.cluster, root: false } }
    }

    fn root(shape: &Shape) -> Self {
        Self { cluster: if shape.fat32 { shape.root } else { 0 }, root: true }
    }
}

impl<D: Device> Core<D> {
    pub async fn run(&self, request: Request) -> Result<Done, D::Error> {
        if self.is_ex.get().is_none() {
            let (first, from, len) = self.first().await?;
            self.is_ex.set(Some(crate::exfat::is_it(&first)));
            if self.is_ex.get() == Some(false) {
                self.shape_of(&first, from, len).await?;
            }
        }
        if self.is_ex.get() == Some(true) {
            return self.run_ex(request).await;
        }
        let shape = &self.shape().await?;
        // Whose contents they are isn't known: they may be others now.
        if !request.only_reads() {
            self.open.borrow_mut().retain(|o| !o.item.place.is_nowhere());
        }
        if self.doubts.take() {
            self.look_at_tail(shape).await.inspect_err(|_| self.doubts.set(self.tail.borrow().is_some()))?;
        }
        if !self.leaves_tail(&request) {
            self.settle(shape).await?;
        }
        let done = match request {
            Request::Settle => Done::Nothing,
            Request::List(path) => Done::List(self.list(shape, &path).await?),
            Request::Find(path) => match name::split(&path) {
                None => Done::Found(Found { entry: Entry { name: "/".to_string(), kind: Kind::Folder, size: 0, time: 0 }, cluster: 0, stamp: 0 }),
                Some(_) => Done::Found(found(self.item(shape, &path).await?.1, self.zone.get())),
            },
            Request::Read(path, from, len) => Done::Data(self.read(shape, &path, from, len).await?),
            Request::Contents(cluster, size, from, len) => {
                let place = Place::nowhere(cluster);
                let mut open = match self.known(place).filter(|o| o.item.size as u64 == size) {
                    Some(open) => open,
                    // No path is like this.
                    None => Open::new("?", Item { name: String::new(), short: [0; 11], kind: FILE, flags: 0, cluster, size: self.fits(size)?, time: 0, place }),
                };
                Done::Data(self.read_open(shape, &mut open, from, len).await.inspect(|_| self.remember(open))?)
            }
            Request::Write(path, from, data) => {
                match from {
                    0 => self.write_new(shape, &path, &data).await?,
                    _ => self.write_on(shape, &path, from, &data).await?,
                }
                Done::Nothing
            }
            Request::Patch(path, from, data) => {
                self.patch(shape, &path, from, &data).await?;
                Done::Nothing
            }
            Request::Keep(path, data) => {
                // A fault is found before anything is written.
                match self.patch(shape, &path, 0, &data).await {
                    Err(Error::Fault(_)) => self.write_new(shape, &path, &data).await?,
                    done => done?,
                }
                if self.read(shape, &path, 0, data.len()).await? != data[..] {
                    return Err(Fault::Other("the card has something else than was written".to_string()).into());
                }
                Done::Nothing
            }
            Request::Reserve(path, size) => Done::Runs(self.reserve(shape, &path, size).await?),
            Request::MakeFolder(path) => self.make_folder(shape, &path).await?,
            Request::Remove(path) => self.remove(shape, &path).await?,
            Request::Rename(from, to) => self.rename(shape, &from, &to).await?,
            Request::Replace(from, to) => self.replace(shape, &from, &to).await?,
            Request::Room(counted) => {
                let (free, about) = match self.free_now(shape).filter(|_| !counted && shape.blocks_of_table() > SOON) {
                    Some(known) => known,
                    None => (self.count(shape).await?, false),
                };
                let size = shape.cluster_size() as u64;
                Done::Room(Room { free: free as u64 * size, all: shape.clusters as u64 * size, about })
            }
            Request::Tidy => {
                self.tidy(shape).await?;
                Done::Nothing
            }
        };
        self.done();
        Ok(done)
    }

    /// After a new start of the card: whether the tail still belongs to what is there. If not, nothing of it may be written.
    async fn look_at_tail(&self, shape: &Shape) -> Result<(), D::Error> {
        let Some(tail) = self.tail.borrow().clone() else { return Ok(()) };
        let there = self.item_at(shape, tail.item.place).await?;
        let is_it = there.is_some_and(|(short, cluster, _)| short == tail.item.short && cluster == tail.item.cluster);
        let size = there.map_or(0, |t| t.2);
        if is_it && size == tail.size {
            // It was just told, and nobody has heard of that.
            self.tail.take();
            return Ok(());
        }
        let mut good = is_it && size == tail.item.size;
        // Its chain may be there already, or a part of it, but nothing else.
        let chain = core::iter::once(&tail.last).chain(&tail.list);
        for (i, cluster) in chain.enumerate() {
            if !good {
                break;
            }
            good = match self.next(shape, *cluster).await? {
                Next::To(next) => tail.list.get(i) == Some(&next),
                Next::End => i == 0 || i == tail.list.len(),
                Next::Nothing => i > 0 && self.value(shape, *cluster).await? == 0,
            };
        }
        if !good {
            self.tail.take();
            return Err(Fault::Other(format!("{}: the card isn't as it was, the end is missing", tail.path)).into());
        }
        Ok(())
    }

    /// Whether something can be done although the folder doesn't know yet how long a file is.
    fn leaves_tail(&self, request: &Request) -> bool {
        let tail = self.tail.borrow();
        let Some(tail) = &*tail else { return true };
        match request {
            Request::Write(path, from, _) => *path == tail.path && *from == tail.size as u64,
            // Another one, whose place is known.
            Request::Read(path, ..) => *path != tail.path && self.open.borrow().iter().any(|o| o.path == *path),
            Request::Contents(cluster, ..) => *cluster != tail.item.cluster,
            _ => false,
        }
    }

    /// Tells the folder of the tail, in the same order as if it had been written in one piece: the clusters are full and have their chain, then the
    /// file has them, then it is longer.
    async fn settle(&self, shape: &Shape) -> Result<(), D::Error> {
        let Some(tail) = self.tail.borrow().clone() else { return Ok(()) };
        if let Some(first) = tail.list.first() {
            self.chain(shape, &tail.list).await?;
            self.flush(shape).await?;
            self.link(shape, tail.last, Some(*first)).await?;
            self.flush(shape).await?;
        }
        self.change(tail.item.place, tail.item.flags, tail.item.cluster, tail.size).await?;
        self.tail.take();
        self.hurry.set(false);
        self.done();
        // That was it: what comes now hasn't begun yet.
        self.committed.set(false);
        Ok(())
    }

    async fn folder(&self, shape: &Shape, path: &str) -> Result<Folder, D::Error> {
        let mut folder = Folder::root(shape);
        for part in name::parts(path) {
            let item = self.find_in(shape, folder, part).await?.ok_or(Fault::NotFound)?;
            if !item.is_folder() {
                return Err(Fault::NotAFolder.into());
            }
            folder = Folder::of(shape, &item);
        }
        Ok(folder)
    }

    /// Something and the folder it is in.
    async fn item(&self, shape: &Shape, path: &str) -> Result<(Folder, Item), D::Error> {
        let (folder, name) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.folder(shape, folder).await?;
        Ok((folder, self.find_in(shape, folder, name).await?.ok_or(Fault::NotFound)?))
    }

    async fn list(&self, shape: &Shape, path: &str) -> Result<Vec<Found>, D::Error> {
        let folder = self.folder(shape, path).await?;
        // Always in order: sorting thousands at the end would take too long for one turn.
        let mut list = BTreeMap::new();
        self.look(shape, folder, |_, _, items| {
            for item in items.into_iter().filter(|i| !i.is_hidden()) {
                list.insert((!item.is_folder(), item.name.to_lowercase(), item.short), found(item, self.zone.get()));
            }
            true
        }).await?;
        Ok(in_order(list).await)
    }

    /// Finds a file, or knows it already.
    async fn open(&self, shape: &Shape, path: &str) -> Result<Open, D::Error> {
        // Whoever gives up leaves nothing behind that may be wrong.
        if let Some(open) = self.open.borrow_mut().extract_if(.., |o| o.path == path).next() {
            return Ok(open);
        }
        // Its folder has an older length.
        if let Some(tail) = self.tail.borrow().as_ref().filter(|t| t.path == path) {
            let last = tail.list.last().copied().unwrap_or(tail.last);
            let at = Some(((tail.size - 1) / shape.cluster_size() as u32, last));
            return Ok(Open { at, ..Open::new(path, Item { size: tail.size, ..tail.item.clone() }) });
        }
        let (_, item) = self.item(shape, path).await?;
        if item.is_folder() { Err(Fault::IsAFolder.into()) } else { Ok(Open::new(path, item)) }
    }

    fn known(&self, place: Place) -> Option<Open> {
        self.open.borrow_mut().extract_if(.., |o| o.item.place == place).next()
    }

    fn remember(&self, open: Open) {
        let all = &mut self.open.borrow_mut();
        // The same file may have been asked for with another spelling.
        all.retain(|o| o.item.place != open.item.place);
        if all.len() >= OPEN {
            all.remove(0);
        }
        all.push(open);
    }

    /// The cluster of this number in a file.
    async fn seek(&self, shape: &Shape, open: &mut Open, number: u32) -> Result<u32, D::Error> {
        let mark = (number / STEP).min((open.marks.len() as u32).saturating_sub(1));
        let marked = open.marks.get(mark as usize).map_or((0, open.item.cluster), |cluster| (mark * STEP, *cluster));
        let (mut at, mut cluster) = open.at.filter(|(at, _)| (marked.0..=number).contains(at)).unwrap_or(marked);
        loop {
            if at == open.marks.len() as u32 * STEP {
                open.marks.push(cluster);
            }
            if at >= number {
                break;
            }
            let Next::To(next) = self.next(shape, cluster).await? else { return Err(damaged().into()) };
            (at, cluster) = (at + 1, next);
        }
        if !shape.contains(cluster) {
            return Err(damaged().into());
        }
        open.at = Some((at, cluster));
        Ok(cluster)
    }

    async fn read(&self, shape: &Shape, path: &str, from: u64, len: usize) -> Result<Vec<u8>, D::Error> {
        let mut open = self.open(shape, path).await?;
        let out = self.read_open(shape, &mut open, from, len).await?;
        self.remember(open);
        Ok(out)
    }

    async fn read_open(&self, shape: &Shape, open: &mut Open, from: u64, len: usize) -> Result<Vec<u8>, D::Error> {
        let len = (open.item.size as u64).saturating_sub(from).min(len as u64) as usize;
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let at = from as usize + out.len();
            let (block, count) = self.stretch(shape, open, at, len - out.len()).await?;
            for block in self.read_blocks(block, count).await? {
                let piece = &block.contents[(from as usize + out.len()) % BLOCK..];
                out.extend_from_slice(&piece[..piece.len().min(len - out.len())]);
            }
        }
        Ok(out)
    }

    /// The block that has byte `at` of a file, and how many of those for `len` bytes follow it on the card, as far as they are read at once.
    async fn stretch(&self, shape: &Shape, open: &mut Open, at: usize, len: usize) -> Result<(u32, usize), D::Error> {
        let cluster = self.seek(shape, open, (at / shape.cluster_size()) as u32).await?;
        let within = at % shape.cluster_size() / BLOCK;
        let want = (at % BLOCK + len).div_ceil(BLOCK).min(self.most_read());
        let (mut there, mut last) = (shape.per_cluster as usize - within, cluster);
        while there < want && self.next(shape, last).await? == Next::To(last + 1) {
            (last, there) = (last + 1, there + shape.per_cluster as usize);
        }
        Ok((shape.block(cluster) + within as u32, there.min(want)))
    }

    /// The time of whatever is written while this is held: now, or the next one that differs from `before` on the card, which counts in steps of two seconds.
    pub fn later(&self, before: u64) -> impl Drop + '_ {
        struct Back<'a>(&'a core::cell::Cell<u64>, u64);
        impl Drop for Back<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        /// The first time that the card knows, in 1980. Nobody knows the time if it is before.
        const FIRST: u64 = 315_532_800;
        let now = self.time.get();
        if now < FIRST || now / 2 == before / 2 {
            self.time.set(before.max(FIRST) + 2);
        }
        Back(&self.time, now)
    }

    async fn patch(&self, shape: &Shape, path: &str, from: u64, data: &Rc<[u8]>) -> Result<(), D::Error> {
        let mut open = self.open(shape, path).await?;
        let (folder, file) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = if name::parts(folder).next().is_none() { Folder::root(shape) } else { Folder { cluster: 0, root: false } };
        self.may_change(folder, file, Some(&open.item))?;
        // Two names for the same blocks, left by a power cut.
        if open.item.flags & TWIN != 0 {
            return Err(Fault::ReadOnly.into());
        }
        if from.saturating_add(data.len() as u64) > open.item.size as u64 {
            return Err(Fault::Full.into());
        }
        if data.is_empty() {
            let _later = self.later(open.item.time);
            return self.change(open.item.place, open.item.flags, open.item.cluster, open.item.size).await;
        }
        let mut done = 0;
        while done < data.len() {
            let at = from as usize + done;
            let within = at % shape.cluster_size();
            let cluster = self.seek(shape, &mut open, (at / shape.cluster_size()) as u32).await?;
            let (block, first, left) = (shape.block(cluster) + (within / BLOCK) as u32, at % BLOCK, data.len() - done);
            done += if first > 0 || left < BLOCK {
                let n = (BLOCK - first).min(left);
                let mut new = self.read_block(block).await?;
                new[first..first + n].copy_from_slice(&data[done..done + n]);
                self.write_block(block, &new).await?;
                n
            } else {
                let n = left.min(shape.cluster_size() - within) / BLOCK * BLOCK;
                self.write_blocks(block, data, done, n).await?;
                n
            };
        }
        self.remember(open);
        Ok(())
    }

    /// Checks whether something may be changed.
    fn may_change(&self, folder: Folder, name: &str, item: Option<&Item>) -> Result<(), D::Error> {
        let vital = |name: &str| name::is_vital(name) && !self.mine.borrow().as_ref().is_some_and(|m| name::same(m, name));
        let vital = folder.root && (vital(name) || item.is_some_and(|i| vital(&i.name)));
        if vital || item.is_some_and(|i| i.kind & LOCKED != 0) { Err(Fault::ReadOnly.into()) } else { Ok(()) }
    }

    /// Writes `data` from byte `from` on to clusters, from the first block of the first one on.
    async fn fill(&self, shape: &Shape, clusters: &[u32], data: &Rc<[u8]>, mut from: usize) -> Result<(), D::Error> {
        for run in clusters.chunk_by(|a, b| a + 1 == *b) {
            let len = (run.len() * shape.cluster_size()).min(data.len() - from);
            self.write_blocks(shape.block(run[0]), data, from, len).await?;
            from += len;
        }
        Ok(())
    }

    fn fits(&self, size: u64) -> Result<u32, D::Error> {
        u32::try_from(size).map_err(|_| Error::Fault(Fault::Other(TOO_LONG.into())))
    }

    async fn write_new(&self, shape: &Shape, path: &str, data: &Rc<[u8]>) -> Result<(), D::Error> {
        let (folder, file) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.folder(shape, folder).await?;
        let new = New::of(file)?;
        let mut survey = self.survey(shape, folder, file, &new).await?;
        self.may_change(folder, file, survey.found.as_ref())?;
        // The others stay as they are.
        self.open.borrow_mut().retain(|o| survey.found.as_ref().is_none_or(|f| f.place != o.item.place));
        if survey.found.as_ref().is_some_and(Item::is_folder) {
            return Err(Fault::IsAFolder.into());
        }
        let size = self.fits(data.len() as u64)?;
        let clusters = self.take(shape, data.len().div_ceil(shape.cluster_size())).await?;
        self.fill(shape, &clusters, data, 0).await?;
        self.flush(shape).await?;
        let first = clusters.first().copied().unwrap_or(0);
        let mut open = match survey.found.take() {
            Some(old) => {
                // From here on the contents are its own.
                self.change(old.place, old.flags & !TWIN, first, size).await?;
                if old.flags & TWIN == 0 {
                    self.give_back(shape, old.cluster).await?;
                }
                Open::new(path, Item { cluster: first, size, flags: old.flags & !TWIN, ..old })
            }
            None => {
                return self.add_new(shape, &survey, &new, FILE, first, size).await;
            }
        };
        open.at = clusters.last().map(|c| (clusters.len() as u32 - 1, *c));
        self.remember(open);
        Ok(())
    }

    /// Puts something new into a folder. If that has no room, its contents have no use any more.
    async fn add_new(&self, shape: &Shape, survey: &Survey, new: &New, kind: u8, cluster: u32, size: u32) -> Result<(), D::Error> {
        let added = self.add(shape, survey, new, entry(&[0; 11], kind, 0, cluster, size, self.time.get())).await;
        if let Err(Error::Fault(why)) = added {
            self.give_back(shape, cluster).await?;
            self.done();
            return Err(why.into());
        }
        added.map(|_| ())
    }

    async fn write_on(&self, shape: &Shape, path: &str, from: u64, data: &Rc<[u8]>) -> Result<(), D::Error> {
        let mut open = self.open(shape, path).await?;
        let (folder, file) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = if name::parts(folder).next().is_none() { Folder::root(shape) } else { Folder { cluster: 0, root: false } };
        self.may_change(folder, file, Some(&open.item))?;
        let old = open.item.size as u64;
        if from > old {
            return Err(Fault::Other("a file has no gaps".to_string()).into());
        }
        let (size, each) = (self.fits(from + data.len() as u64)?, shape.cluster_size());
        // The rest of what is behind already comes to it.
        let lazy = (self.tail.borrow().is_some() || self.is_lazy(data.len())) && from == old && open.item.flags & TWIN == 0;
        // The cluster with the last byte that stays, those behind it (only while something is written again there are any), and new ones.
        let last = ((from - 1) / each as u64) as u32;
        let mut clusters = Vec::from([self.seek(shape, &mut open, last).await?]);
        let count = ((size.max(1) - 1) / each as u32 - last) as usize + 1;
        while clusters.len() < count && from < old {
            let Next::To(next) = self.next(shape, clusters[clusters.len() - 1]).await? else { break };
            clusters.push(next);
        }
        let there = clusters.len();
        // Before anything is written: there may be no more.
        clusters.extend(if lazy { self.find_free(shape, count - there).await? } else { self.take(shape, count - there).await? });
        // To the end of the block where it begins, to the end of that cluster, then whole ones.
        let (mut at, mut done) = (from as usize - last as usize * each, 0);
        let (place, begin) = (shape.block(clusters[0]), at % BLOCK);
        if begin > 0 {
            let place = place + (at / BLOCK) as u32;
            let mut block = self.read_block(place).await?;
            done = data.len().min(BLOCK - begin);
            block[begin..begin + done].copy_from_slice(&data[..done]);
            self.write_block(place, &block).await?;
            at += done;
        }
        if done < data.len() && at < each {
            let len = (data.len() - done).min(each - at);
            self.write_blocks(place + (at / BLOCK) as u32, data, done, len).await?;
            done += len;
        }
        if done < data.len() {
            self.fill(shape, &clusters[1..], data, done).await?;
        }
        if lazy {
            let new = &clusters[there..];
            let much = {
                let mut tail = self.tail.borrow_mut();
                let tail = tail.get_or_insert_with(|| Tail { path: path.to_string(), item: open.item.clone(), last: clusters[0], list: Vec::new(), new: BTreeSet::new(), size });
                tail.list.extend(new);
                tail.new.extend(new);
                tail.size = size;
                tail.list.len() >= MOST || (size - tail.item.size) as usize >= LONGEST
            };
            open.item.size = size;
            open.at = Some(((size - 1) / each as u32, clusters[count - 1]));
            self.remember(open);
            return if much || self.hurry.get() { self.settle(shape).await } else { Ok(()) };
        }
        if count > there {
            // The one before keeps its end until the new ones are all there.
            self.flush(shape).await?;
            self.link(shape, clusters[there - 1], Some(clusters[there])).await?;
            self.flush(shape).await?;
        }
        let cluster = clusters[count - 1];
        self.change(open.item.place, open.item.flags, open.item.cluster, size).await?;
        if (size as u64) < old && open.item.flags & TWIN == 0
            && let Next::To(rest) = self.next(shape, cluster).await?
        {
            self.link(shape, cluster, None).await?;
            self.flush(shape).await?;
            self.give_back(shape, rest).await?;
        }
        if (size as u64) < old {
            open.marks.truncate(size.saturating_sub(1) as usize / each / STEP as usize + 1);
        }
        open.item.size = size;
        open.at = (size > 0).then_some(((size - 1) / each as u32, cluster));
        self.remember(open);
        Ok(())
    }

    async fn reserve(&self, shape: &Shape, path: &str, size: u64) -> Result<Vec<Run>, D::Error> {
        let (size, each) = (self.fits(size)?, shape.cluster_size());
        let (folder, _) = name::split(path).ok_or(Fault::IsAFolder)?;
        let mut above = String::new();
        for part in name::parts(folder) {
            above = above + "/" + part;
            if let Err(Error::Fault(Fault::NotFound)) = self.folder(shape, &above).await {
                self.make_folder(shape, &above).await?;
                self.done();
            }
        }
        let mut is_new = false;
        let mut item = match self.item(shape, path).await {
            Err(Error::Fault(Fault::NotFound)) => {
                is_new = true;
                self.write_new(shape, path, &Rc::from([])).await?;
                self.done();
                self.item(shape, path).await?.1
            }
            item => item?.1,
        };
        if item.is_folder() {
            return Err(Fault::IsAFolder.into());
        }
        if item.flags & TWIN != 0 {
            return Err(Fault::ReadOnly.into());
        }
        // There may be more than its size says, if the power went at the right moment.
        let (mut runs, mut count, mut last): (Vec<Run>, usize, Option<u32>) = (Vec::new(), 0, None);
        let add = |runs: &mut Vec<Run>, cluster: u32| match runs.last_mut() {
            Some((start, n)) if *start + *n == shape.block(cluster) => *n += shape.per_cluster,
            _ => runs.push((shape.block(cluster), shape.per_cluster)),
        };
        let want = (size as usize).div_ceil(each);
        let mut next = if item.cluster == 0 { Next::End } else { Next::To(item.cluster) };
        while count < want && let Next::To(cluster) = next {
            if !shape.contains(cluster) {
                return Err(damaged().into());
            }
            add(&mut runs, cluster);
            (count, last) = (count + 1, Some(cluster));
            next = self.next(shape, cluster).await?;
            if count.is_multiple_of(256) {
                pause().await;
            }
        }
        if size <= item.size {
            return if count < want { Err(damaged().into()) } else { Ok(runs) };
        }
        self.open.borrow_mut().retain(|o| o.item.place != item.place);
        // Where it ended, for the case that there isn't enough.
        let (old, old_last) = (item.size, last);
        while count < want {
            let new = match self.take(shape, (want - count).min(GROW)).await {
                Err(Error::Fault(why)) => {
                    if is_new {
                        self.remove(shape, path).await?;
                    } else if last != old_last {
                        self.change(item.place, item.flags, if old_last.is_some() { item.cluster } else { 0 }, old).await?;
                        let rest = match old_last {
                            Some(end) => match self.next(shape, end).await? {
                                Next::To(rest) => {
                                    self.link(shape, end, None).await?;
                                    self.flush(shape).await?;
                                    rest
                                }
                                _ => 0,
                            },
                            None => item.cluster,
                        };
                        self.give_back(shape, rest).await?;
                    }
                    self.done();
                    return Err(why.into());
                }
                new => new?,
            };
            self.flush(shape).await?;
            match last {
                Some(last) => {
                    self.link(shape, last, Some(new[0])).await?;
                    self.flush(shape).await?;
                }
                None => item.cluster = new[0],
            }
            new.iter().for_each(|cluster| add(&mut runs, *cluster));
            (count, last) = (count + new.len(), new.last().copied());
            // Each time it is a whole file.
            self.change(item.place, item.flags, item.cluster, size.min((count * each).min(u32::MAX as usize) as u32)).await?;
            self.done();
        }
        if old_last == last {
            self.change(item.place, item.flags, item.cluster, size).await?;
        }
        Ok(runs)
    }

    async fn make_folder(&self, shape: &Shape, path: &str) -> Result<Done, D::Error> {
        self.open.take();
        let (folder, name) = name::split(path).ok_or(Fault::Exists)?;
        let folder = self.folder(shape, folder).await?;
        let new = New::of(name)?;
        let survey = self.survey(shape, folder, name, &new).await?;
        if survey.found.is_some() {
            return Err(Fault::Exists.into());
        }
        self.may_change(folder, name, None)?;
        let cluster = self.take(shape, 1).await?[0];
        let mut data = [0; BLOCK];
        let dots = [(b".          ", cluster), (b"..         ", if folder.root { 0 } else { folder.cluster })];
        for (e, (name, cluster)) in data.as_chunks_mut::<ENTRY>().0.iter_mut().zip(dots) {
            *e = entry(name, FOLDER, 0, cluster, 0, self.time.get());
        }
        self.clear_blocks(shape.block(cluster) + 1, shape.per_cluster - 1).await?;
        self.write_block(shape.block(cluster), &data).await?;
        self.flush(shape).await?;
        self.add_new(shape, &survey, &new, FOLDER, cluster, 0).await?;
        Ok(Done::Nothing)
    }

    async fn remove(&self, shape: &Shape, path: &str) -> Result<Done, D::Error> {
        self.open.take();
        let (folder, item) = self.item(shape, path).await?;
        self.may_change(folder, &item.name, Some(&item))?;
        if item.is_folder() {
            let mut empty = true;
            self.look(shape, Folder::of(shape, &item), |_, _, items| {
                empty &= items.is_empty();
                empty
            }).await?;
            if !empty {
                return Err(Fault::NotEmpty.into());
            }
        }
        self.cross_out(item.place).await?;
        if item.flags & TWIN == 0 {
            self.give_back(shape, item.cluster).await?;
        }
        Ok(Done::Nothing)
    }

    async fn replace(&self, shape: &Shape, from: &str, to: &str) -> Result<Done, D::Error> {
        self.open.take();
        let (from_folder, new) = self.item(shape, from).await?;
        let (folder, name) = name::split(to).ok_or(Fault::IsAFolder)?;
        let folder = self.folder(shape, folder).await?;
        let Some(old) = self.find_in(shape, folder, name).await? else { return self.rename(shape, from, to).await };
        if new.is_folder() || old.is_folder() {
            return Err(Fault::IsAFolder.into());
        }
        self.may_change(from_folder, &new.name, Some(&new))?;
        self.may_change(folder, name, Some(&old))?;
        if new.place == old.place {
            return Ok(Done::Nothing);
        }
        // For a moment two names have the same contents: neither may give them back.
        let marked = new.cluster != 0;
        if marked {
            self.set_flags(new.place.block, new.place.index, new.flags | TWIN).await?;
        }
        let flags = old.flags & !TWIN;
        self.change(old.place, if marked { flags | TWIN } else { flags }, new.cluster, new.size).await?;
        self.cross_out(new.place).await?;
        if marked && new.flags & TWIN == 0 {
            self.set_flags(old.place.block, old.place.index, flags).await?;
        }
        if old.flags & TWIN == 0 {
            self.give_back(shape, old.cluster).await?;
        }
        Ok(Done::Nothing)
    }

    async fn rename(&self, shape: &Shape, from: &str, to: &str) -> Result<Done, D::Error> {
        self.open.take();
        let (old_folder, old) = self.item(shape, from).await?;
        self.may_change(old_folder, &old.name, Some(&old))?;
        let (folder, name) = name::split(to).ok_or(Fault::Exists)?;
        if old.is_folder() {
            // Into itself: it would be gone.
            let mut inside = name::parts(folder);
            if name::parts(from).all(|p| inside.next().is_some_and(|i| name::same(i, p))) {
                return Err(Fault::Other("a folder can't be in itself".to_string()).into());
            }
        }
        let folder = self.folder(shape, folder).await?;
        if old.is_folder() && folder == Folder::of(shape, &old) {
            return Err(Fault::Other("a folder can't be in itself".to_string()).into());
        }
        let new = New::of(name)?;
        let survey = self.survey(shape, folder, name, &new).await?;
        if survey.found.as_ref().is_some_and(|f| f.place != old.place) {
            return Err(Fault::Exists.into());
        }
        self.may_change(folder, name, None)?;
        let flags = old.flags & TWIN;
        let item = |flags| entry(&[0; 11], old.kind, flags, old.cluster, old.size, old.time);
        if folder == old_folder && self.rename_in_place(shape, &survey, &old, &new, item(flags)).await? {
            return Ok(Done::Nothing);
        }
        // Two blocks have to change. Until both have, neither name may give the contents back.
        let marked = old.cluster != 0;
        if marked {
            self.set_flags(old.place.block, old.place.index, old.flags | TWIN).await?;
        }
        let (block, index) = match self.add(shape, &survey, &new, item(if marked { TWIN } else { 0 })).await {
            Err(Error::Fault(why)) if marked => {
                self.set_flags(old.place.block, old.place.index, old.flags).await?;
                return Err(why.into());
            }
            place => place?,
        };
        if old.is_folder() && folder != old_folder {
            let first = shape.block(old.cluster);
            let mut data = self.read_block(first).await?;
            let parent = data[ENTRY..].first_chunk_mut::<ENTRY>().filter(|e| e[..2] == *b"..");
            if let Some(e) = parent {
                let c = if folder.root { 0 } else { folder.cluster }.to_le_bytes();
                e[20..22].copy_from_slice(&c[2..]);
                e[26..28].copy_from_slice(&c[..2]);
                self.write_block(first, &data).await?;
            }
        }
        self.cross_out(old.place).await?;
        if marked && flags == 0 {
            self.set_flags(block, index, new.small).await?;
        }
        Ok(Done::Nothing)
    }
}


