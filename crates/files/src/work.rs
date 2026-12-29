//! The operations.

use crate::card::{BLOCK, Core, Next, Shape, damaged, pause};
use crate::folder::{ENTRY, FILE, FOLDER, Folder, Item, LOCKED, Place, Survey, TWIN, entry};
use crate::name::{self, New};
use crate::{Device, Done, Error, Found, Request, Result, Run};
use alloc::{collections::BTreeMap, string::{String, ToString}, vec::Vec};
use luneo_beam_home::{Entry, Fault, Kind, Zone};

/// Files that are remembered: a guest's, and those of others beside it.
const OPEN: usize = 4;
/// Clusters from one mark to the next.
const STEP: u32 = 128;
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

fn found(item: Item, zone: Zone) -> Found {
    let folder = item.is_folder();
    let entry = Entry { name: item.name, kind: if folder { Kind::Folder } else { Kind::File }, size: if folder { 0 } else { item.size as u64 }, time: zone.utc(item.time), picture: None };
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
        let shape = &self.shape().await?;
        // Whose contents they are isn't known: they may be others now.
        if !request.only_reads() {
            self.open.borrow_mut().retain(|o| !o.item.place.is_nowhere());
        }
        let done = match request {
            Request::List(path) => Done::List(self.list(shape, &path).await?),
            Request::Find(path) => match name::split(&path) {
                None => Done::Found(Found { entry: Entry { name: "/".to_string(), kind: Kind::Folder, size: 0, time: 0, picture: None }, cluster: 0, stamp: 0 }),
                Some(_) => Done::Found(found(self.item(shape, &path).await?.1, self.zone.get())),
            },
            Request::Read(path, from, len) => Done::Data(self.read(shape, &path, from, len).await?),
            Request::Contents(cluster, size, from, len) => {
                let place = Place::nowhere(cluster);
                let mut open = match self.known(place).filter(|o| o.item.size == size) {
                    Some(open) => open,
                    // No path is like this.
                    None => Open::new("?", Item { name: String::new(), short: [0; 11], kind: FILE, flags: 0, cluster, size, time: 0, place }),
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
            Request::Reserve(path, size) => Done::Runs(self.reserve(shape, &path, size).await?),
            Request::MakeFolder(path) => self.make_folder(shape, &path).await?,
            Request::Remove(path) => self.remove(shape, &path).await?,
            Request::Rename(from, to) => self.rename(shape, &from, &to).await?,
            Request::Replace(from, to) => self.replace(shape, &from, &to).await?,
            Request::Room => {
                let free = self.count(shape).await?;
                let size = shape.cluster_size() as u64;
                Done::Room(free as u64 * size, shape.clusters as u64 * size)
            }
            Request::Tidy => {
                self.tidy(shape).await?;
                Done::Nothing
            }
        };
        self.done();
        Ok(done)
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
        Ok(list.into_values().collect())
    }

    /// Finds a file, or knows it already.
    async fn open(&self, shape: &Shape, path: &str) -> Result<Open, D::Error> {
        // Whoever gives up leaves nothing behind that may be wrong.
        if let Some(open) = self.open.borrow_mut().extract_if(.., |o| o.path == path).next() {
            return Ok(open);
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
            let cluster = self.seek(shape, open, (at / shape.cluster_size()) as u32).await?;
            let data = self.read_block(shape.block(cluster) + (at % shape.cluster_size() / BLOCK) as u32).await?;
            let piece = &data[at % BLOCK..];
            out.extend_from_slice(&piece[..piece.len().min(len - out.len())]);
        }
        Ok(out)
    }

    async fn patch(&self, shape: &Shape, path: &str, from: u64, data: &[u8]) -> Result<(), D::Error> {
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
        let mut done = 0;
        while done < data.len() {
            let at = from as usize + done;
            let cluster = self.seek(shape, &mut open, (at / shape.cluster_size()) as u32).await?;
            let (block, first) = (shape.block(cluster) + (at % shape.cluster_size() / BLOCK) as u32, at % BLOCK);
            let n = (BLOCK - first).min(data.len() - done);
            let mut new = if n == BLOCK { [0; BLOCK] } else { self.read_block(block).await? };
            new[first..first + n].copy_from_slice(&data[done..done + n]);
            self.write_block(block, &new).await?;
            done += n;
        }
        self.remember(open);
        Ok(())
    }

    /// Checks whether something may be changed.
    fn may_change(&self, folder: Folder, name: &str, item: Option<&Item>) -> Result<(), D::Error> {
        let vital = folder.root && (name::is_vital(name) || item.is_some_and(|i| name::is_vital(&i.name)));
        if vital || item.is_some_and(|i| i.kind & LOCKED != 0) { Err(Fault::ReadOnly.into()) } else { Ok(()) }
    }

    /// Writes `data` to clusters, from their first block on.
    async fn fill(&self, shape: &Shape, clusters: &[u32], data: &[u8]) -> Result<(), D::Error> {
        for (cluster, data) in clusters.iter().zip(data.chunks(shape.cluster_size())) {
            for (i, piece) in data.chunks(BLOCK).enumerate() {
                let mut block = [0; BLOCK];
                block[..piece.len()].copy_from_slice(piece);
                self.write_block(shape.block(*cluster) + i as u32, &block).await?;
            }
        }
        Ok(())
    }

    fn fits(&self, size: u64) -> Result<u32, D::Error> {
        u32::try_from(size).map_err(|_| Error::Fault(Fault::Full))
    }

    async fn write_new(&self, shape: &Shape, path: &str, data: &[u8]) -> Result<(), D::Error> {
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
        self.fill(shape, &clusters, data).await?;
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

    async fn write_on(&self, shape: &Shape, path: &str, from: u64, data: &[u8]) -> Result<(), D::Error> {
        let mut open = self.open(shape, path).await?;
        let (folder, file) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = if name::parts(folder).next().is_none() { Folder::root(shape) } else { Folder { cluster: 0, root: false } };
        self.may_change(folder, file, Some(&open.item))?;
        let old = open.item.size as u64;
        if from > old {
            return Err(Fault::Other("a file has no gaps".to_string()).into());
        }
        let (size, each) = (self.fits(from + data.len() as u64)?, shape.cluster_size());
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
        clusters.extend(self.take(shape, count - there).await?);
        let (mut at, mut data) = (from as usize - last as usize * each, data);
        while !data.is_empty() {
            let place = shape.block(clusters[at / each]) + (at % each / BLOCK) as u32;
            let (begin, n) = (at % BLOCK, data.len().min(BLOCK - at % BLOCK));
            let mut block = if begin > 0 { self.read_block(place).await? } else { [0; BLOCK] };
            block[begin..begin + n].copy_from_slice(&data[..n]);
            self.write_block(place, &block).await?;
            (at, data) = (at + n, &data[n..]);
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
                self.write_new(shape, path, &[]).await?;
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
        for i in (0..shape.per_cluster).rev() {
            let mut data = [0; BLOCK];
            if i == 0 {
                let dots = [(b".          ", cluster), (b"..         ", if folder.root { 0 } else { folder.cluster })];
                for (e, (name, cluster)) in data.as_chunks_mut::<ENTRY>().0.iter_mut().zip(dots) {
                    *e = entry(name, FOLDER, 0, cluster, 0, self.time.get());
                }
            }
            self.write_block(shape.block(cluster) + i, &data).await?;
        }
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


