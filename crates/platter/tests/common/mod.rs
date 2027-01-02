//! Disks for tests: images made by the tools of other people, and one whose power goes.
#![allow(dead_code)]

use flyback_platter::{BLOCK, Medium, Res};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    pin::pin,
    process::Command,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    task::{Context, Poll, Waker},
};

pub fn run<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    loop {
        if let Poll::Ready(done) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return done;
        }
    }
}

type Blocks = BTreeMap<u64, [u8; BLOCK]>;

/// Where, and what.
pub type Written = (u64, [u8; BLOCK]);

/// What was written lies over an image that stays as it is, so that a copy costs nothing.
#[derive(Clone)]
pub struct Disk {
    base: Rc<Vec<u8>>,
    there: RefCell<Blocks>,
    /// Written, and not stored yet: in this order.
    cache: RefCell<Vec<(u64, [u8; BLOCK])>>,
    /// After so many blocks the power goes.
    pub left: Cell<usize>,
    pub written: Cell<usize>,
    /// Partitions in it are for an old PC.
    pub is_image: Cell<bool>,
    /// All of it, `None`: what came before was stored.
    pub log: RefCell<Vec<Option<Written>>>,
}

impl Disk {
    pub fn new(base: Vec<u8>) -> Self {
        Self { base: Rc::new(base), there: RefCell::default(), cache: RefCell::default(), left: Cell::new(usize::MAX), written: Cell::new(0), is_image: Cell::new(false), log: RefCell::default() }
    }

    /// The power comes back. `keep`: which of the blocks that weren't stored are there.
    pub fn back(&self, keep: impl Fn(usize) -> bool) -> Self {
        let new = self.clone();
        for (_, (at, b)) in new.cache.take().into_iter().enumerate().filter(|(i, _)| keep(*i)) {
            new.there.borrow_mut().insert(at, b);
        }
        new.left.set(usize::MAX);
        new.written.set(0);
        new.log.take();
        new
    }

    /// Puts these there, as if they had always been.
    pub fn with(&self, blocks: impl IntoIterator<Item = (u64, [u8; BLOCK])>) -> Self {
        let new = self.back(|_| true);
        new.there.borrow_mut().extend(blocks);
        new
    }

    pub fn is_same(&self, other: &Self) -> bool {
        let all: std::collections::BTreeSet<u64> = self.there.borrow().keys().chain(other.there.borrow().keys()).copied().collect();
        all.into_iter().all(|i| run(self.read(i, 1)).unwrap() == run(other.read(i, 1)).unwrap())
    }

    pub fn image(&self) -> Vec<u8> {
        let mut all = (*self.base).clone();
        for (at, b) in self.there.borrow().iter().map(|(a, b)| (*a, b)).chain(self.cache.borrow().iter().map(|(a, b)| (*a, b))) {
            all[at as usize * BLOCK..][..BLOCK].copy_from_slice(b);
        }
        all
    }
}

impl Medium for Disk {
    fn blocks(&self) -> u64 {
        (self.base.len() / BLOCK) as u64
    }

    fn is_image(&self) -> bool {
        self.is_image.get()
    }

    async fn read(&self, at: u64, count: u32) -> Res<Vec<u8>> {
        assert!((1..=flyback_platter::MOST).contains(&count) && at + count as u64 <= self.blocks());
        let mut all = self.base[at as usize * BLOCK..][..count as usize * BLOCK].to_vec();
        let mut lay = |i: u64, b: &[u8; BLOCK]| {
            if (at..at + count as u64).contains(&i) {
                all[(i - at) as usize * BLOCK..][..BLOCK].copy_from_slice(b);
            }
        };
        self.there.borrow().range(at..at + count as u64).for_each(|(i, b)| lay(*i, b));
        self.cache.borrow().iter().for_each(|(i, b)| lay(*i, b));
        Ok(all)
    }

    async fn write(&self, at: u64, data: Vec<u8>) -> Res<()> {
        assert!(data.len().is_multiple_of(BLOCK) && !data.is_empty() && data.len() <= flyback_platter::MOST as usize * BLOCK);
        for (b, i) in data.as_chunks::<BLOCK>().0.iter().zip(at..) {
            assert!(i < self.blocks());
            if self.left.get() == 0 {
                return Err("the power is gone".into());
            }
            self.left.set(self.left.get() - 1);
            self.written.set(self.written.get() + 1);
            self.cache.borrow_mut().push((i, *b));
            self.log.borrow_mut().push(Some((i, *b)));
        }
        Ok(())
    }

    async fn store(&self) -> Res<()> {
        if self.left.get() == 0 {
            return Err("the power is gone".into());
        }
        self.there.borrow_mut().extend(self.cache.take());
        self.log.borrow_mut().push(None);
        Ok(())
    }
}

/// A file that goes away again.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(data: &[u8]) -> Self {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("platter-{}-{}", std::process::id(), MADE.fetch_add(1, Relaxed)));
        std::fs::write(&path, data).unwrap();
        Self(path)
    }

    pub fn read(&self) -> Vec<u8> {
        std::fs::read(&self.0).unwrap()
    }

    /// The name of the file in the place of `@`.
    pub fn tool(&self, line: &[&str]) -> (bool, String) {
        let path = self.0.to_str().unwrap();
        let out = Command::new(line[0]).args(line[1..].iter().map(|w| w.replace('@', path))).env("LC_ALL", "C.UTF-8").env("MTOOLS_SKIP_CHECK", "1").env("PATH", "/usr/sbin:/sbin:/usr/bin:/bin").stdin(std::process::Stdio::null()).output().unwrap_or_else(|e| panic!("{line:?}: {e}"));
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    pub fn must(&self, line: &[&str]) -> String {
        let (ok, said) = self.tool(line);
        assert!(ok, "{line:?}: {said}");
        said
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A file system made by others, of so many blocks.
pub fn made(blocks: u64, line: &[&str]) -> Vec<u8> {
    let s = Scratch::new(&[]);
    std::fs::File::create(&s.0).unwrap().set_len(blocks * 512).unwrap();
    s.must(line);
    s.read()
}

/// Files and folders, each with its contents, as `flyback_files` writes them. Some are in pieces.
pub fn fill(image: Vec<u8>, files: usize) -> (Vec<u8>, BTreeMap<String, Vec<u8>>) {
    use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
    #[derive(Clone)]
    struct Memory(Rc<RefCell<Vec<u8>>>);
    impl BlockDevice for Memory {
        type Error = std::convert::Infallible;
        fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Self::Error> {
            blocks.iter_mut().zip(start.0 as usize..).for_each(|(b, i)| b.contents.copy_from_slice(&self.0.borrow()[i * 512..][..512]));
            Ok(())
        }
        fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Self::Error> {
            blocks.iter().zip(start.0 as usize..).for_each(|(b, i)| self.0.borrow_mut()[i * 512..][..512].copy_from_slice(&b.contents));
            Ok(())
        }
        fn num_blocks(&self) -> Result<BlockCount, Self::Error> {
            Ok(BlockCount((self.0.borrow().len() / 512) as u32))
        }
    }
    impl flyback_files::Device for Memory {}
    fn wait<T, E: std::fmt::Debug>(mut ask: impl FnMut() -> Poll<Result<T, E>>) -> T {
        loop {
            if let Poll::Ready(done) = ask() {
                return done.unwrap();
            }
        }
    }
    // As a card with one partition.
    let len = image.len() / 512;
    let mut card = vec![0; 512];
    card[450] = 0x0C;
    card[454..458].copy_from_slice(&1u32.to_le_bytes());
    card[458..462].copy_from_slice(&(len as u32).to_le_bytes());
    card[510..].copy_from_slice(&[0x55, 0xAA]);
    card.extend(image);
    let memory = Memory(Rc::new(RefCell::new(card)));
    let mut all = BTreeMap::new();
    {
        let mut f = flyback_files::Files::new(memory.clone());
        for folder in ["/games", "/games/A longer name of a folder", "/games/A longer name of a folder/deep", "/keep"] {
            wait(|| f.make_folder(folder));
        }
        let mut seed = 7u32;
        let mut bytes = |n: usize| -> Vec<u8> {
            (0..n).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            }).collect()
        };
        // Two at a time, so that they are in pieces.
        for i in 0..files {
            let folder = ["", "/games", "/games/A longer name of a folder/deep", "/keep"][i % 4];
            let names = [format!("{folder}/Number {i} of them.bin"), format!("/keep/F{i}.DAT")];
            let sizes = [(i * 7919) % 90_000 + 1, (i * 104_729) % 40_000];
            let data = sizes.map(&mut bytes);
            let mut at = [0, 0];
            while (0..2).any(|k| at[k] < data[k].len()) || at == [0, 0] {
                for k in 0..2 {
                    let n = (data[k].len() - at[k]).min(20_000);
                    if n > 0 || at[k] == 0 && data[k].is_empty() {
                        wait(|| f.write(&names[k], at[k] as u64, &data[k][at[k]..at[k] + n]));
                    }
                    at[k] += n;
                }
                if data.iter().all(|d| d.is_empty()) {
                    break;
                }
            }
            for (name, data) in names.into_iter().zip(data) {
                all.insert(name, data);
            }
        }
        // And holes between them.
        for i in (0..files).step_by(5) {
            let name = format!("/keep/F{i}.DAT");
            wait(|| f.remove(&name));
            all.remove(&name);
        }
        wait(|| f.settle());
        while f.is_untidy() && f.tidy().is_pending() {}
    }
    let image = memory.0.borrow()[512..].to_vec();
    (image, all)
}

/// All files of a volume with their contents, as this crate reads them.
pub fn contents(m: &Disk, from: u64, len: u64) -> Result<BTreeMap<String, Vec<u8>>, String> {
    use flyback_platter::{Shape, tree::{Chains, items}, volume::volume};
    run(async {
        let v = volume(m, from, len, true).await?;
        let shape = v.shape.ok_or(format!("no volume: {} {}", v.kind, v.why))?;
        let chains = Chains::new(m, &shape, from);
        let whole = async |first: u32, size: Option<u64>, straight: bool| -> Res<Vec<u8>> {
            let (mut at, mut all) = (first, Vec::new());
            while shape.is_inside(at) && size.is_none_or(|s| (all.len() as u64) < s) {
                all.extend(flyback_platter::read(m, from + shape.place(at), shape.per_cluster() as u64).await?);
                at = if straight { at + 1 } else { chains.next(at).await? };
            }
            if let Some(size) = size {
                all.truncate(size as usize);
            }
            Ok(all)
        };
        let root = match &shape {
            Shape::Fat(f) if f.bits != 32 => flyback_platter::read(m, from + (f.reserved + f.copies * f.table_len) as u64, f.root_blocks as u64).await?,
            Shape::Fat(f) => whole(f.root, None, false).await?,
            Shape::Exfat(x) => x.root(m, from).await?.1,
        };
        let (mut all, mut folders) = (BTreeMap::new(), vec![(String::new(), root)]);
        while let Some((path, folder)) = folders.pop() {
            for i in items(&shape, &folder).into_iter().filter(|i| i.counts) {
                let name = format!("{path}/{}", i.name);
                let is_fat = matches!(shape, Shape::Fat(_));
                let data = whole(i.first, (!i.is_folder || !is_fat).then_some(i.size), i.straight).await?;
                if i.is_folder { folders.push((name, data)) } else { assert!(all.insert(name, data).is_none()) }
            }
        }
        Ok(all)
    })
}
