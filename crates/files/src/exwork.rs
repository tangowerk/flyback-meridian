//! The operations on exFAT. They go the same way as those on FAT in work.rs, and promise the same.

use crate::card::{BLOCK, Core, damaged, in_order, pause};
use crate::exdir::{Contents, FOLDER, Folder, Item, LOCKED, ORDINARY, Raw, Survey, check_name, make};
use crate::exfat::{Chain, STRAIGHT, Shape};
use crate::name;
use crate::{Device, Done, Error, Found, Request, Result};
use alloc::{collections::{BTreeMap, BTreeSet}, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use flyback_home::{Entry, Fault, Kind, Room};

/// Files that are remembered.
const OPEN: usize = 4;
/// Clusters from one mark to the next.
const STEP: u32 = 128;
/// So many bytes or clusters of a tail at most.
const LONGEST: u64 = 8 << 20;
const MOST: usize = 2048;
/// More clusters than these would need too much memory to be looked at all together.
const MOST_CHECKED: u32 = 1 << 28;
/// Folders in folders, and folders at all that a check goes through.
const MOST_FOLDERS: usize = 1 << 20;

/// A file that was used: whoever goes on with it needn't look for it again.
pub(crate) struct Open {
    path: String,
    item: Item,
    /// One of its clusters, and which one that is.
    at: Option<(u32, u32)>,
    /// Every so many clusters the one that is there, as far as anybody has been.
    marks: Vec<u32>,
}

impl Open {
    fn new(path: &str, item: Item) -> Self {
        Self { path: path.to_string(), item, at: None, marks: Vec::new() }
    }
}

/// The end of a file that grows, as long as only the memory knows of it. Its clusters are still free for everybody who reads the medium.
#[derive(Clone)]
pub(crate) struct Tail {
    path: String,
    /// As it is in the folder.
    item: Item,
    /// The last cluster that it has there.
    last: u32,
    /// Those behind it, in their order, and the same to be found quickly.
    list: Vec<u32>,
    pub new: BTreeSet<u32>,
    pub size: u64,
}

/// Clusters that somebody has, one bit for each.
struct Used {
    bits: Vec<u64>,
    clusters: u32,
}

impl Used {
    /// False: somebody has it already.
    fn take(&mut self, cluster: u32) -> bool {
        let at = cluster - 2;
        let (word, bit) = (&mut self.bits[(at / 64) as usize], 1 << (at % 64));
        let is_free = *word & bit == 0;
        *word |= bit;
        is_free && at < self.clusters
    }
}

impl<D: Device> Core<D> {
    pub async fn run_ex(&self, request: Request) -> Result<Done, D::Error> {
        let s = &self.ex_shape().await?;
        if !request.only_reads() {
            self.ex.open.borrow_mut().retain(|o| !o.item.is_nowhere());
        }
        if !self.ex_leaves_tail(&request) {
            self.ex_settle(s).await?;
        }
        if !request.only_reads() && !matches!(request, Request::Settle | Request::Tidy | Request::Reserve(..)) {
            self.ex_begin(s).await?;
        }
        let done = match request {
            Request::Settle => Done::Nothing,
            Request::List(path) => Done::List(self.ex_list(s, &path).await?),
            Request::Find(path) => match name::split(&path) {
                None => Done::Found(Found { entry: Entry { name: "/".to_string(), kind: Kind::Folder, size: 0, time: 0 }, cluster: 0, stamp: 0 }),
                Some(_) => Done::Found(self.ex_found(self.ex_item(s, &path).await?.1)),
            },
            Request::Read(path, from, len) => {
                let mut open = self.ex_open(s, &path).await?;
                Done::Data(self.ex_read(s, &mut open, from, len).await.inspect(|_| self.ex_remember(open))?)
            }
            Request::Contents(cluster, size, from, len) => {
                let (cluster, straight) = (cluster & !STRAIGHT, cluster & STRAIGHT != 0);
                let valid = self.ex.partial.borrow().get(&cluster).map_or(size, |valid| size.min(*valid));
                let contents = Contents { cluster, straight, size, valid };
                let known = self.ex.open.borrow_mut().extract_if(.., |o| o.item.is_nowhere() && o.item.contents == contents).next();
                let mut open = known.unwrap_or_else(|| Open::new("?", Item::nowhere(contents)));
                Done::Data(self.ex_read(s, &mut open, from, len).await.inspect(|_| self.ex_remember(open))?)
            }
            Request::Write(path, from, data) => {
                match from {
                    0 => self.ex_write_new(s, &path, &data).await?,
                    _ => self.ex_write_on(s, &path, from, &data).await?,
                }
                Done::Nothing
            }
            Request::Patch(path, from, data) => self.ex_patch(s, &path, from, &data).await?,
            // The bootloader doesn't know exFAT: Flyback is never started from there.
            Request::Keep(..) => return Err(Fault::ReadOnly.into()),
            Request::Reserve(..) => return Err(Fault::Other("a file can't get its room in advance on exFAT".to_string()).into()),
            Request::MakeFolder(path) => self.ex_make_folder(s, &path).await?,
            Request::Remove(path) => self.ex_remove(s, &path).await?,
            Request::Rename(from, to) => self.ex_rename(s, &from, &to).await?,
            Request::Replace(from, to) => self.ex_replace(s, &from, &to).await?,
            Request::Room(_) => {
                let free = self.ex_count(s).await?;
                Done::Room(Room { free: free as u64 * s.cluster_size(), all: s.clusters as u64 * s.cluster_size(), about: false })
            }
            Request::Tidy => {
                self.ex_tidy(s).await?;
                Done::Nothing
            }
        };
        self.done();
        Ok(done)
    }

    fn ex_found(&self, item: Item) -> Found {
        let folder = item.is_folder();
        let c = item.contents;
        if c.valid < c.size {
            self.ex.partial.borrow_mut().insert(c.cluster, c.valid);
        } else {
            self.ex.partial.borrow_mut().remove(&c.cluster);
        }
        let entry = Entry { name: item.name, kind: if folder { Kind::Folder } else { Kind::File }, size: if folder { 0 } else { c.size }, time: item.time };
        Found { entry, cluster: c.cluster & !STRAIGHT | if c.straight { STRAIGHT } else { 0 }, stamp: item.local }
    }

    /// Whether something can be done although the folder doesn't know yet how long a file is.
    fn ex_leaves_tail(&self, request: &Request) -> bool {
        let tail = self.ex.tail.borrow();
        let Some(tail) = &*tail else { return true };
        match request {
            Request::Write(path, from, _) => *path == tail.path && *from == tail.size,
            // Another one, whose place is known.
            Request::Read(path, ..) => *path != tail.path && self.ex.open.borrow().iter().any(|o| o.path == *path),
            Request::Contents(cluster, ..) => cluster & !STRAIGHT != tail.item.contents.cluster,
            _ => false,
        }
    }

    /// Tells the folder of the tail.
    async fn ex_settle(&self, s: &Shape) -> Result<(), D::Error> {
        let Some(tail) = self.ex.tail.borrow().clone() else { return Ok(()) };
        let chain = self.ex_grow(s, self.ex_chain_of(s, &tail.item)?, tail.last, &tail.list).await?;
        let item = self.ex_change(&tail.item, Contents { size: tail.size, valid: tail.size, ..tail.item.contents.with(chain) }, tail.item.twin).await?;
        let last = tail.list.last().copied().unwrap_or(tail.last);
        self.ex_remember(Open { at: Some((chain.count - 1, last)), ..Open::new(&tail.path, item) });
        self.ex.tail.take();
        self.hurry.set(false);
        self.done();
        // That was it: what comes now hasn't begun yet.
        self.committed.set(false);
        Ok(())
    }

    fn ex_chain_of(&self, s: &Shape, item: &Item) -> Result<Chain, D::Error> {
        Ok(item.contents.chain(s).ok_or_else(damaged)?)
    }

    async fn ex_folder(&self, s: &Shape, path: &str) -> Result<Folder, D::Error> {
        let mut folder = Folder::root(s);
        for part in name::parts(path) {
            let item = self.ex_find_in(s, &folder, part).await?.ok_or(Fault::NotFound)?;
            if !item.is_folder() {
                return Err(Fault::NotAFolder.into());
            }
            folder = Folder::new(s, folder, item)?;
        }
        Ok(folder)
    }

    /// Something and the folder it is in.
    async fn ex_item(&self, s: &Shape, path: &str) -> Result<(Folder, Item), D::Error> {
        let (folder, name) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.ex_folder(s, folder).await?;
        let item = self.ex_find_in(s, &folder, name).await?.ok_or(Fault::NotFound)?;
        Ok((folder, item))
    }

    /// The same for a change: its set is in one piece afterwards, and there only once.
    async fn ex_mine(&self, s: &Shape, path: &str) -> Result<(Folder, Item), D::Error> {
        let (folder, name) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.ex_folder(s, folder).await?;
        let mut survey = self.ex_survey(s, &folder, &name.encode_utf16().collect::<Vec<_>>(), 1).await?;
        let item = self.ex_only(&mut survey).await?.ok_or(Fault::NotFound)?;
        self.ex_may_change(&item)?;
        let item = self.ex_gather(s, &folder, &item).await?;
        Ok((folder, item))
    }

    /// What a survey has found. If the power went while its set got another place it is there twice: then one goes.
    async fn ex_only(&self, survey: &mut Survey) -> Result<Option<Item>, D::Error> {
        while survey.found.len() > 1 {
            let (a, b) = (&survey.found[0], &survey.found[1]);
            // Those without contents have no mark.
            if a.contents.cluster != b.contents.cluster || a.contents.cluster != 0 && !(a.twin && b.twin) {
                return Err(Fault::Other("this name is there twice: check it on a PC".to_string()).into());
            }
            let old = survey.found.remove(1);
            self.ex_cross_out(&old).await?;
            if survey.found.len() == 1 {
                self.ex_set_twin(&survey.found[0], false).await?;
                survey.found[0].twin = false;
            }
        }
        Ok(survey.found.pop())
    }

    fn ex_may_change(&self, item: &Item) -> Result<(), D::Error> {
        if item.kind & LOCKED != 0 || item.strange { Err(Fault::ReadOnly.into()) } else { Ok(()) }
    }

    async fn ex_list(&self, s: &Shape, path: &str) -> Result<Vec<Found>, D::Error> {
        let folder = self.ex_folder(s, path).await?;
        // Always in order: sorting thousands at the end would take too long for one turn.
        let mut list = BTreeMap::new();
        self.ex_look(s, &folder, |_, _, items| {
            for item in items.into_iter().filter(|i| !i.is_hidden()) {
                list.insert((!item.is_folder(), item.name.to_lowercase(), item.name.clone()), self.ex_found(item));
            }
            true
        }).await?;
        Ok(in_order(list).await)
    }

    /// Finds a file, or knows it already.
    async fn ex_open(&self, s: &Shape, path: &str) -> Result<Open, D::Error> {
        // Whoever gives up leaves nothing behind that may be wrong.
        if let Some(open) = self.ex.open.borrow_mut().extract_if(.., |o| o.path == path).next() {
            return Ok(open);
        }
        let (_, item) = self.ex_item(s, path).await?;
        if item.is_folder() { Err(Fault::IsAFolder.into()) } else { Ok(Open::new(path, item)) }
    }

    /// The same for a change. One that is known and whole needn't be looked for again: a hard disk of a guest is written all the time.
    async fn ex_open_mine(&self, s: &Shape, path: &str) -> Result<Open, D::Error> {
        let known = self.ex.open.borrow_mut().extract_if(.., |o| o.path == path).next();
        // Its folder has an older length.
        if let Some(tail) = self.ex.tail.borrow().as_ref().filter(|t| t.path == path) {
            return Ok(Open::new(path, tail.item.clone()));
        }
        if let Some(known) = known.filter(|k| k.item.is_ours() && self.ex_may_change(&k.item).is_ok()) {
            return Ok(known);
        }
        let (_, item) = self.ex_mine(s, path).await?;
        if item.is_folder() { Err(Fault::IsAFolder.into()) } else { Ok(Open::new(path, item)) }
    }

    fn ex_remember(&self, open: Open) {
        let all = &mut self.ex.open.borrow_mut();
        // The same file may have been asked for with another spelling.
        all.retain(|o| o.item.place() != open.item.place());
        if all.len() >= OPEN {
            all.remove(0);
        }
        all.push(open);
    }

    /// The cluster of this number in a file.
    async fn ex_seek(&self, s: &Shape, open: &mut Open, number: u32) -> Result<u32, D::Error> {
        let c = open.item.contents;
        if c.straight {
            return Ok(c.cluster.checked_add(number).filter(|n| s.contains(c.cluster) && s.contains(*n)).ok_or_else(damaged)?);
        }
        let mark = (number / STEP).min((open.marks.len() as u32).saturating_sub(1));
        let marked = open.marks.get(mark as usize).map_or((0, c.cluster), |cluster| (mark * STEP, *cluster));
        let (mut at, mut cluster) = open.at.filter(|(at, _)| (marked.0..=number).contains(at)).unwrap_or(marked);
        if !s.contains(cluster) {
            return Err(damaged().into());
        }
        loop {
            if at == open.marks.len() as u32 * STEP {
                open.marks.push(cluster);
            }
            if at >= number {
                break;
            }
            (at, cluster) = (at + 1, self.ex_next(s, cluster).await?.ok_or_else(damaged)?);
        }
        open.at = Some((at, cluster));
        Ok(cluster)
    }

    async fn ex_read(&self, s: &Shape, open: &mut Open, from: u64, len: usize) -> Result<Vec<u8>, D::Error> {
        let Contents { size, valid, .. } = open.item.contents;
        let len = size.saturating_sub(from).min(len as u64) as usize;
        let mut out = Vec::with_capacity(len);
        // The rest was never written.
        let there = valid.saturating_sub(from).min(len as u64) as usize;
        while out.len() < there {
            let at = from + out.len() as u64;
            let (block, count) = self.ex_stretch(s, open, at, there - out.len()).await?;
            for block in self.read_blocks(block, count).await? {
                let piece = &block.contents[((from + out.len() as u64) % BLOCK as u64) as usize..];
                out.extend_from_slice(&piece[..piece.len().min(there - out.len())]);
            }
        }
        out.resize(len, 0);
        Ok(out)
    }

    /// The block that has byte `at` of a file, and how many of those for `len` bytes follow it, as far as they are read at once.
    async fn ex_stretch(&self, s: &Shape, open: &mut Open, at: u64, len: usize) -> Result<(u32, usize), D::Error> {
        let number = (at / s.cluster_size()) as u32;
        let cluster = self.ex_seek(s, open, number).await?;
        let within = (at % s.cluster_size()) as usize / BLOCK;
        let want = ((at % BLOCK as u64) as usize + len).div_ceil(BLOCK).min(self.most_read());
        let (mut there, mut last) = (s.per_cluster as usize - within, cluster);
        while there < want {
            let follows = if open.item.contents.straight { s.contains(last + 1) } else { self.ex_next(s, last).await? == Some(last + 1) };
            if !follows {
                break;
            }
            (last, there) = (last + 1, there + s.per_cluster as usize);
        }
        Ok((s.block(cluster) + within as u32, there.min(want)))
    }

    /// Writes over a part of a file whose clusters are there.
    async fn ex_over(&self, s: &Shape, open: &mut Open, from: u64, data: &Rc<[u8]>, len: usize) -> Result<(), D::Error> {
        let mut done = 0;
        while done < len {
            let at = from + done as u64;
            let within = at % s.cluster_size();
            let cluster = self.ex_seek(s, open, (at / s.cluster_size()) as u32).await?;
            let (block, first, left) = (s.block(cluster) + (within / BLOCK as u64) as u32, (at % BLOCK as u64) as usize, len - done);
            done += if first > 0 || left < BLOCK {
                let n = (BLOCK - first).min(left);
                let mut new = self.read_block(block).await?;
                new[first..first + n].copy_from_slice(&data[done..done + n]);
                self.write_block(block, &new).await?;
                n
            } else {
                let n = (left as u64).min(s.cluster_size() - within) as usize / BLOCK * BLOCK;
                self.write_blocks(block, data, done, n).await?;
                n
            };
        }
        Ok(())
    }

    /// Zeros where nobody has written yet, up to byte `to`. The entry still has to say so.
    async fn ex_zeros(&self, s: &Shape, open: &mut Open, to: u64) -> Result<(), D::Error> {
        const PIECE: u64 = 64 << 10;
        let mut at = open.item.contents.valid;
        if at >= to {
            return Ok(());
        }
        let zeros: Rc<[u8]> = vec![0; PIECE as usize].into();
        while at < to {
            // To the next even place, then whole pieces.
            let len = (PIECE - at % PIECE).min(to - at);
            self.ex_over(s, open, at, &zeros, len as usize).await?;
            at += len;
        }
        Ok(())
    }

    async fn ex_patch(&self, s: &Shape, path: &str, from: u64, data: &Rc<[u8]>) -> Result<Done, D::Error> {
        let mut open = self.ex_open_mine(s, path).await?;
        // Two names for the same blocks, left by a power cut.
        if open.item.twin {
            return Err(Fault::ReadOnly.into());
        }
        let c = open.item.contents;
        let end = from.checked_add(data.len() as u64).filter(|end| *end <= c.size).ok_or(Fault::Full)?;
        if data.is_empty() {
            let _later = self.later(open.item.local);
            self.ex_change(&open.item, c, false).await?;
            return Ok(Done::Nothing);
        }
        self.ex_zeros(s, &mut open, from).await?;
        self.ex_over(s, &mut open, from, data, data.len()).await?;
        if end > c.valid {
            open.item = self.ex_change(&open.item, Contents { valid: end, ..c }, false).await?;
        }
        self.ex_remember(open);
        Ok(Done::Nothing)
    }

    /// Writes `data` to clusters, from the first block of the first one on.
    async fn ex_fill(&self, s: &Shape, clusters: &[u32], data: &Rc<[u8]>, mut from: usize) -> Result<(), D::Error> {
        for run in clusters.chunk_by(|a, b| a + 1 == *b) {
            let len = (run.len() as u64 * s.cluster_size()).min((data.len() - from) as u64) as usize;
            self.write_blocks(s.block(run[0]), data, from, len).await?;
            from += len;
        }
        Ok(())
    }

    /// The set for something new.
    fn ex_make(&self, name: &[u16], kind: u16, contents: Contents) -> Vec<Raw> {
        make(&self.ex.cases.borrow(), name, kind, contents, self.time.get(), self.zone.get())
    }

    async fn ex_write_new(&self, s: &Shape, path: &str, data: &Rc<[u8]>) -> Result<(), D::Error> {
        let (folder, file) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.ex_folder(s, folder).await?;
        let name = check_name(file)?;
        let need = self.ex_make(&name, ORDINARY, Contents::NONE).len();
        let mut survey = self.ex_survey(s, &folder, &name, need).await?;
        let mut old = self.ex_only(&mut survey).await?;
        if let Some(item) = &mut old {
            if item.is_folder() {
                return Err(Fault::IsAFolder.into());
            }
            self.ex_may_change(item)?;
            // The others stay as they are.
            self.ex.open.borrow_mut().retain(|o| o.item.place() != item.place());
            *item = self.ex_gather(s, &folder, item).await?;
        }
        let size = data.len() as u64;
        let clusters = self.ex_find_free(s, s.count(size).ok_or(Fault::Full)?, None).await?;
        self.ex_fill(s, &clusters, data, 0).await?;
        let chain = self.ex_grow(s, Chain { first: 0, straight: false, count: 0 }, 0, &clusters).await?;
        let contents = Contents { size, valid: size, ..Contents::NONE.with(chain) };
        let item = match old {
            Some(old) => {
                // From here on the contents are its own.
                let new = self.ex_change(&old, contents, false).await?;
                if !old.twin {
                    self.ex_give_back(s, self.ex_chain_of(s, &old)?).await?;
                }
                new
            }
            None => self.ex_add_new(s, &folder, &survey, self.ex_make(&name, ORDINARY, contents), chain).await?,
        };
        let at = clusters.last().map(|c| (clusters.len() as u32 - 1, *c));
        self.ex_remember(Open { at, ..Open::new(path, item) });
        Ok(())
    }

    /// Puts something new into a folder. If that has no room, its contents have no use any more.
    async fn ex_add_new(&self, s: &Shape, folder: &Folder, survey: &Survey, raw: Vec<Raw>, chain: Chain) -> Result<Item, D::Error> {
        let added = self.ex_add(s, folder, survey, raw).await;
        if let Err(Error::Fault(why)) = added {
            self.ex_give_back(s, chain).await?;
            self.done();
            return Err(why.into());
        }
        added
    }

    async fn ex_write_on(&self, s: &Shape, path: &str, from: u64, data: &Rc<[u8]>) -> Result<(), D::Error> {
        let mut open = self.ex_open_mine(s, path).await?;
        let c = open.item.contents;
        let old = self.ex.tail.borrow().as_ref().map_or(c.size, |t| t.size);
        if from > old {
            return Err(Fault::Other("a file has no gaps".to_string()).into());
        }
        let size = from + data.len() as u64;
        let each = s.cluster_size();
        let count = s.count(size).ok_or(Fault::Full)?;
        let there = s.count(old).ok_or_else(damaged)?;
        if there == 0 || c.cluster == 0 {
            return Err(damaged().into());
        }
        // Whoever knows only the entry needs the last cluster that this one has.
        let tail_last = self.ex.tail.borrow().as_ref().map(|t| t.list.last().copied().unwrap_or(t.last));
        let last = match tail_last {
            Some(last) => last,
            None => self.ex_seek(s, &mut open, there - 1).await?,
        };
        // Before anything is written: there may be no more.
        let new = self.ex_find_free(s, count.saturating_sub(there), Some(last)).await?;
        let lazy = (tail_last.is_some() || self.is_lazy(data.len())) && from == old && c.valid == c.size && !open.item.twin;
        // What fits into the clusters that are there, then the rest.
        let inside = (there as u64 * each).saturating_sub(from).min(data.len() as u64) as usize;
        if tail_last.is_some() || from == old {
            self.ex_zeros(s, &mut open, if tail_last.is_some() { 0 } else { from }).await?;
            self.ex_to_last(s, last, from % each, data, inside).await?;
        } else {
            self.ex_zeros(s, &mut open, from).await?;
            self.ex_over(s, &mut open, from, data, inside).await?;
        }
        if inside < data.len() {
            self.ex_fill(s, &new, data, inside).await?;
        }
        if lazy {
            let much = {
                let mut tail = self.ex.tail.borrow_mut();
                let tail = tail.get_or_insert_with(|| Tail { path: path.to_string(), item: open.item.clone(), last, list: Vec::new(), new: BTreeSet::new(), size });
                tail.list.extend(&new);
                tail.new.extend(&new);
                tail.size = size;
                tail.list.len() >= MOST || size - tail.item.contents.size >= LONGEST
            };
            return if much || self.hurry.get() { self.ex_settle(s).await } else { Ok(()) };
        }
        let chain = self.ex_grow(s, self.ex_chain_of(s, &open.item)?, last, &new).await?;
        // It has a byte at least.
        let kept = Chain { count, ..chain };
        // The rest of a chain, before nothing says any more where it is.
        let end = if count < there { Some(self.ex_seek(s, &mut open, count - 1).await?) } else { None };
        let rest = match end {
            Some(end) if chain.straight => Chain { first: end + 1, straight: true, count: there - count },
            Some(end) => Chain { first: self.ex_next(s, end).await?.ok_or_else(damaged)?, straight: false, count: there - count },
            None => chain,
        };
        let contents = Contents { size, valid: size, ..c.with(kept) };
        open.item = self.ex_change(&open.item, contents, open.item.twin).await?;
        if count < there && !open.item.twin {
            if let Some(end) = end.filter(|_| !chain.straight) {
                self.ex_link(s, end, None).await?;
                self.ex_flush().await?;
            }
            self.ex_give_back(s, rest).await?;
        }
        open.marks.truncate((count as usize).div_ceil(STEP as usize));
        open.at = None;
        self.ex_remember(open);
        Ok(())
    }

    /// Goes on in the last cluster of a file, `within` bytes from its beginning.
    async fn ex_to_last(&self, s: &Shape, last: u32, within: u64, data: &Rc<[u8]>, len: usize) -> Result<(), D::Error> {
        if len == 0 {
            return Ok(());
        }
        let (block, begin) = (s.block(last) + (within / BLOCK as u64) as u32, (within % BLOCK as u64) as usize);
        let mut done = 0;
        if begin > 0 {
            done = len.min(BLOCK - begin);
            let mut old = self.read_block(block).await?;
            old[begin..begin + done].copy_from_slice(&data[..done]);
            self.write_block(block, &old).await?;
        }
        if done < len {
            self.write_blocks(block + (begin > 0) as u32, data, done, len - done).await?;
        }
        Ok(())
    }

    async fn ex_make_folder(&self, s: &Shape, path: &str) -> Result<Done, D::Error> {
        self.ex.open.take();
        let (folder, name) = name::split(path).ok_or(Fault::Exists)?;
        let folder = self.ex_folder(s, folder).await?;
        let name = check_name(name)?;
        let need = self.ex_make(&name, FOLDER, Contents::NONE).len();
        let survey = self.ex_survey(s, &folder, &name, need).await?;
        if !survey.found.is_empty() {
            return Err(Fault::Exists.into());
        }
        let new = self.ex_find_free(s, 1, None).await?;
        self.clear_blocks(s.block(new[0]), s.per_cluster).await?;
        let chain = self.ex_grow(s, Chain { first: 0, straight: false, count: 0 }, 0, &new).await?;
        let contents = Contents { size: s.cluster_size(), valid: s.cluster_size(), ..Contents::NONE.with(chain) };
        self.ex_add_new(s, &folder, &survey, self.ex_make(&name, FOLDER, contents), chain).await?;
        Ok(Done::Nothing)
    }

    async fn ex_remove(&self, s: &Shape, path: &str) -> Result<Done, D::Error> {
        self.ex.open.take();
        // A set needn't be in one piece to go, but a name that is there twice would only go once.
        let (folder, name) = name::split(path).ok_or(Fault::IsAFolder)?;
        let folder = self.ex_folder(s, folder).await?;
        let mut survey = self.ex_survey(s, &folder, &name.encode_utf16().collect::<Vec<_>>(), 1).await?;
        let item = self.ex_only(&mut survey).await?.ok_or(Fault::NotFound)?;
        self.ex_may_change(&item)?;
        if item.is_folder() {
            let mut empty = true;
            self.ex_look(s, &Folder::new(s, folder.clone(), item.clone())?, |_, _, items| {
                empty &= items.is_empty();
                empty
            }).await?;
            if !empty {
                return Err(Fault::NotEmpty.into());
            }
        }
        self.ex_cross_out(&item).await?;
        if !item.twin {
            self.ex_give_back(s, self.ex_chain_of(s, &item)?).await?;
        }
        Ok(Done::Nothing)
    }

    async fn ex_replace(&self, s: &Shape, from: &str, to: &str) -> Result<Done, D::Error> {
        self.ex.open.take();
        let (_, name) = name::split(to).ok_or(Fault::IsAFolder)?;
        check_name(name)?;
        match self.ex_item(s, to).await {
            Err(Error::Fault(Fault::NotFound)) => return self.ex_rename(s, from, to).await,
            there => there?,
        };
        let (_, old) = self.ex_mine(s, to).await?;
        // Only now: its set may just have made room for the other one.
        let (_, new) = self.ex_mine(s, from).await?;
        if new.is_folder() || old.is_folder() {
            return Err(Fault::IsAFolder.into());
        }
        if new.place() == old.place() {
            return Ok(Done::Nothing);
        }
        // For a moment two names have the same contents: neither may give them back.
        let marked = new.contents.cluster != 0;
        if marked {
            self.ex_set_twin(&new, true).await?;
        }
        let changed = self.ex_change(&old, new.contents, marked).await?;
        self.ex_cross_out(&new).await?;
        if marked && !new.twin {
            self.ex_set_twin(&changed, false).await?;
        }
        if !old.twin {
            self.ex_give_back(s, self.ex_chain_of(s, &old)?).await?;
        }
        Ok(Done::Nothing)
    }

    async fn ex_rename(&self, s: &Shape, from: &str, to: &str) -> Result<Done, D::Error> {
        self.ex.open.take();
        let (old_folder, old) = self.ex_mine(s, from).await?;
        let (folder, name) = name::split(to).ok_or(Fault::Exists)?;
        let folder = self.ex_folder(s, folder).await?;
        if old.is_folder() {
            // Into itself: it would be gone.
            let mut above = Some(folder.clone());
            while let Some(f) = above {
                if f.is(old.contents.cluster) {
                    return Err(Fault::Other("a folder can't be in itself".to_string()).into());
                }
                above = f.of.map(|of| of.0.clone());
            }
        }
        let name = check_name(name)?;
        let raw = self.ex_renamed(&old, &name, old.twin);
        let survey = self.ex_survey(s, &folder, &name, raw.len()).await?;
        if survey.found.iter().any(|f| f.place() != old.place()) {
            return Err(Fault::Exists.into());
        }
        if folder.is(old_folder.first()) && self.ex_rename_in_place(s, &survey, &old, &raw).await? {
            return Ok(Done::Nothing);
        }
        // Two blocks have to change. Until both have, neither name may give the contents back.
        let marked = old.contents.cluster != 0;
        if marked {
            self.ex_set_twin(&old, true).await?;
        }
        let new = match self.ex_add(s, &folder, &survey, self.ex_renamed(&old, &name, marked)).await {
            Err(Error::Fault(why)) => {
                self.ex_set_twin(&old, old.twin).await?;
                return Err(why.into());
            }
            new => new?,
        };
        self.ex_cross_out(&old).await?;
        if marked && !old.twin {
            self.ex_set_twin(&new, false).await?;
        }
        Ok(Done::Nothing)
    }

    /// Looks through a volume that somebody has left in the middle of a change: which clusters all its files and folders have. Those that the
    /// bitmap calls free although somebody has them are marked, or the next new file would be written over them. What nobody has stays
    /// lost. False: two have the same cluster, or a chain ends too early. Then nothing may be changed.
    pub async fn ex_check(&self, s: &Shape) -> Result<bool, D::Error> {
        if s.clusters > MOST_CHECKED {
            return Ok(false);
        }
        let mut used = Used { bits: vec![0; s.clusters.div_ceil(64) as usize], clusters: s.clusters };
        for cluster in self.ex.own.borrow().iter() {
            if !used.take(*cluster) {
                return Ok(false);
            }
        }
        // As long as its chain is, but it can't have more than there are.
        let mut at = Some(s.root);
        while let Some(cluster) = at {
            if !used.take(cluster) {
                return Ok(false);
            }
            at = self.ex_next(s, cluster).await?;
        }
        let (mut folders, mut seen) = (vec![(Folder::root(s), false)], BTreeSet::new());
        let mut twins: BTreeMap<u32, Vec<Item>> = BTreeMap::new();
        while let Some((folder, is_twin)) = folders.pop() {
            let mut items = Vec::new();
            match self.ex_look(s, &folder, |_, _, new| {
                items.extend(new);
                true
            }).await {
                Err(Error::Fault(_)) => return Ok(false),
                walk => _ = walk?,
            }
            for item in items {
                let is_twin = is_twin || item.twin;
                for contents in [item.contents].into_iter().chain(item.others()) {
                    if !self.ex_claim(s, &mut used, contents, is_twin).await? {
                        return Ok(false);
                    }
                }
                if item.twin {
                    twins.entry(item.contents.cluster).or_default().push(item.clone());
                }
                if item.is_folder() && item.contents.cluster != 0 {
                    // One with two names is looked at once.
                    if !seen.insert(item.contents.cluster) {
                        continue;
                    }
                    if folders.len() >= MOST_FOLDERS {
                        return Ok(false);
                    }
                    let Ok(folder) = Folder::new(s, folder.clone(), item) else { return Ok(false) };
                    folders.push((folder, is_twin));
                }
            }
        }
        self.ex_repair(s, &used.bits).await?;
        // The other name is gone already, only the mark is still there.
        for item in twins.into_values().filter(|all| all.len() == 1).flatten() {
            self.ex_set_twin(&item, false).await?;
        }
        Ok(true)
    }

    /// False: these clusters can't be what they are said to be. `is_twin`: somebody else may have them, too.
    async fn ex_claim(&self, s: &Shape, used: &mut Used, contents: Contents, is_twin: bool) -> Result<bool, D::Error> {
        let Some(chain) = contents.chain(s) else { return Ok(false) };
        if chain.count == 0 {
            return Ok(contents.size == 0);
        }
        let mut cluster = chain.first;
        for i in 0..chain.count {
            if !s.contains(cluster) || !used.take(cluster) && !is_twin {
                return Ok(false);
            }
            if i + 1 == chain.count {
                break;
            }
            cluster = if chain.straight {
                cluster + 1
            } else {
                match self.ex_next(s, cluster).await? {
                    Some(next) => next,
                    None => return Ok(false),
                }
            };
            if i % 16384 == 16383 {
                pause().await;
            }
        }
        Ok(true)
    }
}
