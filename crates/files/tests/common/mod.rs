//! What the tests of both file systems have in common: a card that writes down what comes, and things to do with it.
#![allow(dead_code)]

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use luneo_beam_files::{Answer, Error, Files};
use luneo_beam_home::{Fault, Kind};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::process::Command;
use std::rc::Rc;
use std::task::Poll;

pub const START: u32 = 2048;
pub const TIME: u64 = 1_798_471_502;

pub type Writes = Rc<RefCell<Vec<(u32, [u8; 512])>>>;

/// A sparse file with the partition only, as fsck.fat wants it. Notes what is written, and lets only one block pass at a time.
#[derive(Clone)]
pub struct Card {
    pub file: Rc<File>,
    pub writes: Writes,
    pub touched: Rc<RefCell<u32>>,
    pub stores: Rc<std::cell::Cell<u32>>,
    /// How often somebody asked for something before a block was stored.
    pub hurried: Rc<std::cell::Cell<u32>>,
    /// How many blocks it takes and gives at once.
    pub most: Rc<Cell<usize>>,
    /// The first block of the partition may be written, too.
    pub first: bool,
    /// From how many bytes on a piece may wait for its folder.
    pub lazy: Rc<Cell<usize>>,
    /// Commands for reading and for writing.
    pub commands: Rc<Cell<(u32, u32)>>,
}

impl Card {
    pub fn new(file: Rc<File>, most: usize) -> Self {
        Self { file, writes: Rc::default(), touched: Rc::default(), stores: Rc::default(), hurried: Rc::default(), most: Rc::new(Cell::new(most)), first: false, lazy: Rc::new(Cell::new(usize::MAX)), commands: Rc::default() }
    }

    pub fn hurry(&self) {
        if self.stores.replace(0) > 0 {
            self.hurried.set(self.hurried.get() + 1);
        }
    }
}

impl BlockDevice for Card {
    type Error = std::io::Error;
    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), std::io::Error> {
        assert!((1..=self.most.get()).contains(&blocks.len()));
        self.hurry();
        *self.touched.borrow_mut() += blocks.len() as u32;
        self.commands.update(|(r, w)| (r + 1, w));
        let Some(at) = start.0.checked_sub(START) else {
            assert_eq!(blocks.len(), 1);
            blocks[0].contents = [0; 512];
            blocks[0].contents[454..458].copy_from_slice(&START.to_le_bytes());
            blocks[0].contents[458..462].copy_from_slice(&((self.file.metadata()?.len() / 512) as u32).to_le_bytes());
            blocks[0].contents[510..].copy_from_slice(&[0x55, 0xAA]);
            return Ok(());
        };
        blocks.iter_mut().zip(at..).try_for_each(|(b, at)| self.file.read_exact_at(&mut b.contents, at as u64 * 512))
    }
    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), std::io::Error> {
        assert_eq!(blocks.len(), 1);
        self.hurry();
        assert!(start.0 > START - self.first as u32);
        *self.touched.borrow_mut() += 1;
        self.commands.update(|(r, w)| (r, w + 1));
        self.writes.borrow_mut().push((start.0, blocks[0].contents));
        self.file.write_all_at(&blocks[0].contents, (start.0 - START) as u64 * 512)
    }
    fn num_blocks(&self) -> Result<BlockCount, std::io::Error> {
        Ok(BlockCount(u32::MAX))
    }
}

impl luneo_beam_files::Device for Card {
    /// Takes its time to store a block.
    fn begin(&self, block: &Block, at: BlockIdx) -> Result<(), std::io::Error> {
        self.write(std::slice::from_ref(block), at)?;
        self.stores.set(3);
        Ok(())
    }
    fn begin_many(&self, data: &Rc<[u8]>, from: usize, count: usize, at: BlockIdx) -> Result<(), std::io::Error> {
        assert!((2..=self.most.get()).contains(&count));
        let (reads, writes) = self.commands.get();
        for (data, at) in data[from..][..count * 512].chunks(512).zip(at.0..) {
            let mut block = Block::new();
            block.contents.copy_from_slice(data);
            self.write(std::slice::from_ref(&block), BlockIdx(at))?;
        }
        self.commands.set((reads, writes + 1));
        self.stores.set(3);
        Ok(())
    }
    fn is_lazy(&self, len: usize) -> bool {
        len >= self.lazy.get()
    }
    fn reads(&self) -> usize {
        self.most.get()
    }
    fn writes(&self) -> usize {
        self.most.get()
    }
    fn stored(&self) -> Result<bool, std::io::Error> {
        self.stores.set(self.stores.get().saturating_sub(1));
        Ok(self.stores.get() == 0)
    }
}

pub fn run(command: &mut Command) -> (bool, String) {
    let out = command.env("LC_ALL", "C.UTF-8").env("MTOOLS_SKIP_CHECK", "1").output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

pub type Outcome<T> = Result<T, Fault>;

/// Asks until there is an answer, at most one block in each step.
pub fn wait<T>(card: &Card, mut ask: impl FnMut() -> Answer<T, std::io::Error>) -> Outcome<T> {
    loop {
        *card.touched.borrow_mut() = 0;
        let answer = ask();
        assert!(*card.touched.borrow() <= card.most.get() as u32);
        match answer {
            Poll::Pending => {}
            Poll::Ready(Ok(done)) => return Ok(done),
            Poll::Ready(Err(Error::Fault(why))) => return Err(why),
            Poll::Ready(Err(Error::Card(e))) => panic!("{e}"),
        }
    }
}

/// Contents by path; `None`: a folder.
pub type Tree = BTreeMap<String, Option<Vec<u8>>>;

#[derive(Clone, Debug)]
pub enum Action {
    Write(String, Vec<u8>),
    /// At the end of the file.
    More(String, Vec<u8>),
    /// From somewhere in it, after which it ends.
    Over(String, usize, Vec<u8>),
    Folder(String),
    Remove(String),
    Rename(String, String),
    /// To one that is there.
    Replace(String, String),
}

pub fn act(card: &Card, files: &mut Files<Card>, tree: &Tree, action: &Action) -> Outcome<()> {
    let len = |path: &str| tree.get(path).and_then(|c| c.as_ref()).map_or(0, |c| c.len()) as u64;
    match action {
        Action::Write(path, data) => wait(card, || files.write(path, 0, data)),
        Action::More(path, data) => {
            let from = len(path);
            wait(card, || files.write(path, from, data))
        }
        Action::Over(path, from, data) => wait(card, || files.write(path, *from as u64, data)),
        Action::Folder(path) => wait(card, || files.make_folder(path)),
        Action::Remove(path) => wait(card, || files.remove(path)),
        Action::Rename(from, to) => wait(card, || files.rename(from, to)),
        Action::Replace(from, to) => wait(card, || files.replace(from, to)),
    }
}

/// How the tree is to look afterwards.
pub fn expect(tree: &Tree, action: &Action) -> Tree {
    let mut tree = tree.clone();
    match action {
        Action::Write(path, data) => _ = tree.insert(path.clone(), Some(data.clone())),
        Action::More(path, data) => tree.get_mut(path).unwrap().as_mut().unwrap().extend(data),
        Action::Over(path, from, data) => {
            let old = tree.get_mut(path).unwrap().as_mut().unwrap();
            old.truncate(*from);
            old.extend(data);
        }
        Action::Folder(path) => _ = tree.insert(path.clone(), None),
        Action::Remove(path) => _ = tree.remove(path),
        Action::Rename(from, to) => {
            let moved: Vec<String> = tree.keys().filter(|k| *k == from || k.starts_with(&format!("{from}/"))).cloned().collect();
            let moved: Vec<_> = moved.into_iter().map(|k| (format!("{to}{}", &k[from.len()..]), tree.remove(&k).unwrap())).collect();
            tree.extend(moved);
        }
        Action::Replace(from, to) => {
            let content = tree.remove(from).unwrap();
            tree.insert(to.clone(), content);
        }
    }
    tree
}

/// Reads the whole tree through what is tested.
pub fn whole(card: &Card, files: &mut Files<Card>, path: &str, piece: usize) -> Tree {
    let mut tree = Tree::new();
    for found in wait(card, || files.list(if path.is_empty() { "/" } else { path })).unwrap() {
        let path = format!("{path}/{}", found.entry.name);
        if found.entry.kind == Kind::Folder {
            tree.extend(whole(card, files, &path, piece));
            tree.insert(path, None);
            continue;
        }
        let (mut data, mut buffer) = (vec![], vec![0; piece]);
        loop {
            match wait(card, || files.read(&path, data.len() as u64, &mut buffer)).unwrap() {
                0 => break,
                n => data.extend(&buffer[..n]),
            }
        }
        assert_eq!(data.len() as u64, found.entry.size);
        tree.insert(path, Some(data));
    }
    tree
}

pub struct Random(pub u32);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 3) as usize % n
    }

    pub fn data(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.below(256) as u8).collect()
    }

    pub fn name(&mut self) -> String {
        let long = "Käsekuchen Überraschung für Jürgen und noch viel mehr Text, der in keinen einzelnen Block eines Ordners passt, weil er so lang ist, dass er zwanzig Teile braucht und damit einundzwanzig Einträge: ganz schön viel für eine Datei, oder etwa nicht";
        let long: String = long.chars().filter(|c| *c != ':').collect();
        let n = self.below(40);
        match self.below(8) {
            0 => format!("F{n}.TXT"),
            1 => format!("f{n}.txt"),
            2 | 3 => format!("Größe {n}.d64"),
            4 => format!("A name of middle length, number {n}.prg"),
            5 => format!("{n} {}", long.chars().take(60 + n * 4).collect::<String>().trim_end()),
            6 => format!("日本 {n}"),
            _ => format!("{n}.{n}.{n}"),
        }
    }
}

/// Something that is possible, or nothing.
pub fn something(random: &mut Random, tree: &Tree, cluster: usize) -> Option<Action> {
    let folders: Vec<&str> = [""].into_iter().chain(tree.iter().filter(|(_, c)| c.is_none()).map(|(p, _)| p.as_str())).collect();
    let files: Vec<&String> = tree.iter().filter(|(_, c)| c.is_some()).map(|(p, _)| p).collect();
    let all: Vec<&String> = tree.keys().collect();
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let new = |random: &mut Random| Some(format!("{}/{}", folders[random.below(folders.len())], random.name())).filter(|p| !tree.keys().any(|k| same(k, p)));
    // Sizes around whole blocks and clusters.
    let size = |random: &mut Random| match random.below(5) {
        0 => 0,
        1 => random.below(600),
        2 => cluster * (1 + random.below(2)),
        3 => cluster + random.below(1000),
        _ => random.below(3000),
    };
    Some(match random.below(13) {
        0..4 => {
            let (path, size) = (new(random)?, size(random));
            Action::Write(path, random.data(size))
        }
        4 => {
            let size = size(random);
            Action::Write(files.get(random.below(files.len().max(1)))?.to_string(), random.data(size))
        }
        5 | 6 => {
            let path = files.get(random.below(files.len().max(1)))?.to_string();
            let size = size(random).max(1);
            (!tree[&path].as_ref()?.is_empty()).then(|| Action::More(path, random.data(size)))?
        }
        7 => {
            let path = files.get(random.below(files.len().max(1)))?.to_string();
            let (len, size) = (tree[&path].as_ref()?.len(), size(random));
            (len > 0).then(|| Action::Over(path, 1 + random.below(len), random.data(size)))?
        }
        8 => Action::Folder(new(random)?),
        9 => {
            let path = all.get(random.below(all.len().max(1)))?.to_string();
            (!tree.keys().any(|k| k.starts_with(&format!("{path}/")))).then_some(Action::Remove(path))?
        }
        10 => {
            let (from, to) = (files.get(random.below(files.len().max(1)))?.to_string(), files[random.below(files.len())].to_string());
            (from != to).then_some(Action::Replace(from, to))?
        }
        _ => {
            let (from, to) = (all.get(random.below(all.len().max(1)))?.to_string(), new(random)?);
            (!to.starts_with(&format!("{from}/"))).then_some(Action::Rename(from, to))?
        }
    })
}


/// Several who write the same file in turns and know nothing of each other, as `> x | > x` in a shell would: each goes on where its own last piece
/// ended. Others grow beside it. Whatever comes of that file, it is what the pieces make of it, one after the other, and the others are whole.
/// `look`: reads everything without any of the code that is tested, after nothing waits any more.
pub fn many_writers(card: &Card, files: &mut Files<Card>, random: &mut Random, cluster: usize, look: impl Fn(&str) -> Tree) {
    // The same file, however it is written.
    let names = ["/both.txt", "/BOTH.TXT", "/both.txt", "/one.txt", "/two.txt"];
    let mut tree = Tree::new();
    let mut writers = [0u64; 5];
    let (mut gaps, mut short) = (0, 0);
    for step in 0..600 {
        // From which size on a piece waits for its folder.
        card.lazy.set([1, cluster, usize::MAX][random.below(3)]);
        let who = random.below(names.len());
        let (path, at) = (names[who], writers[who]);
        let same = path.to_lowercase();
        let len = [1 + random.below(700), cluster, cluster * 3 + random.below(500)][random.below(3)];
        let data = random.data(len);
        let what = format!("step {step}: {len} bytes at {at} of {path}");
        let there = tree.get(&same).map(|c: &Option<Vec<u8>>| c.as_ref().unwrap().len() as u64);
        let done = wait(card, || files.write(path, at, &data));
        match there {
            Some(size) if at > size => {
                assert!(matches!(done, Err(Fault::Other(_))), "{what}: {done:?}");
                gaps += 1;
            }
            None if at > 0 => assert_eq!(done, Err(Fault::NotFound), "{what}"),
            _ => {
                assert_eq!(done, Ok(()), "{what}");
                short += there.is_some_and(|size| at > 0 && at < size) as u32;
                let content = tree.entry(same.clone()).or_insert(Some(Vec::new())).as_mut().unwrap();
                content.truncate(at as usize);
                content.extend(&data);
            }
        }
        writers[who] = match (&done, random.below(12)) {
            (Ok(()), 1..) => at + len as u64,
            // The next one begins anew, or behind what is there.
            (_, 0..6) => 0,
            _ => tree.get(&same).map_or(0, |c| c.as_ref().unwrap().len() as u64),
        };
        // Whoever fails takes away what it made.
        if done.is_err() && random.below(2) == 0 && tree.remove(&same).is_some() {
            wait(card, || files.remove(path)).unwrap();
        }
        if random.below(10) == 0 {
            wait(card, || files.settle()).unwrap();
            let now: Tree = look(&what).into_iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
            assert!(now == tree, "{what}");
        }
    }
    assert!(gaps > 10 && short > 10, "{gaps} {short}");
    wait(card, || files.settle()).unwrap();
}
