//! Games out of .zips that somebody else reads, in small steps. What comes out is the game as if its files lay there: its states and settings, which
//! go by the sum of its first file, are the same ones.

use crate::zipped::{self, File, Picked, is_called, pick};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_systems::{System, has_ending, is_zip};
use luneo_beam_zip::{Entries, Entry, Fault, List, TAIL, Unpack, find};

/// The end of most .zips says it all. Only if something long is written behind it more is read.
const END: usize = 4096;
/// Names looked at in a step.
const SOME: usize = 16;

/// Which file of a .zip a game is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inside {
    pub name: String,
    /// The .zip alone says which one is meant.
    pub only: bool,
}

impl Inside {
    /// Whether somebody who has chosen `wanted` in the same .zip means this one, too.
    pub fn is(&self, wanted: Option<&str>) -> bool {
        wanted.map_or(self.only, |name| is_called(&self.name, name))
    }
}

/// The game in one .zip, or in several with a disk each.
pub struct Unzip {
    path: String,
    wanted: Option<String>,
    /// How many there are, which one was chosen, and which one is being unpacked.
    count: usize,
    chosen: usize,
    at: usize,
    /// So many bytes all files of a game with such a name may have.
    most: fn(&str) -> usize,
    /// Where its list is, as long as that is being read.
    list: Option<(usize, Entries)>,
    all: Vec<Entry>,
    /// How many of them were looked at, and those that are of a game.
    seen: usize,
    games: Vec<File>,
    /// Those to unpack, the next one last.
    todo: Vec<usize>,
    unpack: Option<Unpack>,
    out: Out,
}

/// The files of a game.
#[derive(Debug, PartialEq, Eq)]
pub struct Out {
    pub system: System,
    /// Of the one it starts with, without folders.
    pub name: String,
    pub disks: Vec<Vec<u8>>,
    pub first: usize,
    pub inside: Inside,
    /// What all of them will have.
    pub size: usize,
}

impl Unzip {
    /// `path`: of the chosen one, whose folder says which system is meant if in doubt. `wanted`: the name in it, if somebody has said one.
    pub fn new(path: String, wanted: Option<String>, count: usize, chosen: usize, most: fn(&str) -> usize) -> Self {
        let out = Out { system: System::ALL[0], name: String::new(), disks: Vec::new(), first: 0, inside: Inside { name: String::new(), only: true }, size: 0 };
        Self { path, wanted, count, chosen, at: 0, most, list: None, all: Vec::new(), seen: 0, games: Vec::new(), todo: Vec::new(), unpack: None, out }
    }

    /// The next .zip is there. An error is for people.
    pub fn open(&mut self, zip: &[u8]) -> Result<(), String> {
        let list = find(&zip[zip.len().saturating_sub(TAIL)..], zip.len() as u64).map_err(|why| why.to_string())?;
        let at = usize::try_from(list.at).map_err(|_| Fault::Damaged.to_string())?;
        (self.list, self.seen, self.games) = (Some((at, Entries::new(&list))), 0, Vec::new());
        Ok(())
    }

    /// All names were looked at: which files are the game?
    fn choose(&mut self) -> Result<(), String> {
        if self.games.is_empty() && self.all.iter().any(|e| is_zip(&e.name)) {
            return Err("only other .zips are in it: unpack it".to_string());
        }
        let is_chosen = self.at == self.chosen;
        let Picked { system, files, first, only } = pick(&self.path, &self.games, self.wanted.as_deref().filter(|_| is_chosen))?;
        let (about, out) = (system.about(), &mut self.out);
        if let Some(e) = files.iter().map(|i| &self.all[*i]).find(|e| e.size as usize > about.zip_kb << 10) {
            return Err(format!("{} would have {} KB, more than any game for the {}", e.name, e.size.div_ceil(1024), about.title));
        }
        let name = &self.all[files[first]].name;
        let is_disk = about.endings.iter().any(|e| e.disk && has_ending(name, e.name));
        if self.at > 0 && out.system != system || self.count > 1 && !is_disk {
            return Err("the .zips of this game have different things in them".to_string());
        }
        out.system = system;
        if is_chosen {
            (out.first, out.inside) = (out.disks.len() + first, Inside { name: name.clone(), only });
            out.name = zipped::last(name).to_string();
        }
        out.size += files.iter().map(|i| self.all[*i].size as usize).sum::<usize>();
        let most = (self.most)(name);
        if out.size > most {
            return Err(format!("{} MB are too much, at most {} MB: all disks of a game count", out.size.div_ceil(1 << 20), most >> 20));
        }
        self.todo = files;
        self.todo.reverse();
        Ok(())
    }

    /// Looks at some names, or unpacks some thousand bytes. True: all of this .zip is there, and the next one can come.
    pub fn step(&mut self, zip: &[u8]) -> Result<bool, String> {
        let why = |why: Fault| why.to_string();
        if let Some((at, entries)) = &mut self.list {
            if let Some(all) = entries.step(zip.get(*at..).unwrap_or_default()).map_err(why)? {
                (self.all, self.list) = (all, None);
                if self.all.is_empty() {
                    self.choose()?;
                }
            }
            return Ok(false);
        }
        if self.seen < self.all.len() {
            let to = self.all.len().min(self.seen + SOME);
            self.games.extend((self.seen..to).filter_map(|i| zipped::file(&self.path, i, &self.all[i].name)));
            self.seen = to;
            if to == self.all.len() {
                self.choose()?;
            }
            return Ok(false);
        }
        if let Some(unpack) = &mut self.unpack {
            if unpack.step(zip).map_err(why)?
                && let Some(done) = self.unpack.take()
            {
                self.out.disks.push(done.finish());
            }
            return Ok(false);
        }
        let Some(entry) = self.todo.pop().and_then(|i| self.all.get(i)) else {
            self.at += 1;
            return Ok(true);
        };
        self.unpack = Some(Unpack::new(zip, entry, entry.size as usize).map_err(why)?);
        Ok(false)
    }

    /// After the last one.
    pub fn finish(self) -> Out {
        self.out
    }
}

/// What is in a .zip, from as little of it as is needed.
pub struct Look {
    size: u64,
    list: Option<(List, Entries)>,
    /// What is wanted from `at` on, and how much of it is there.
    data: Vec<u8>,
    at: u64,
    got: usize,
}

impl Look {
    pub fn new(size: u64) -> Self {
        let mut look = Self { size, list: None, data: Vec::new(), at: 0, got: 0 };
        look.end(END);
        look
    }

    fn end(&mut self, len: usize) {
        let len = self.size.min(len as u64);
        self.want(self.size - len, len as usize);
    }

    fn want(&mut self, at: u64, len: usize) {
        (self.at, self.got, self.data) = (at, 0, vec![0; len]);
    }

    /// Where to read on, and into what. Empty: all of it is there.
    pub fn rest(&mut self) -> (u64, &mut [u8]) {
        (self.at + self.got as u64, &mut self.data[self.got..])
    }

    /// So much of `rest` was read.
    pub fn add(&mut self, bytes: usize) {
        self.got = (self.got + bytes).min(self.data.len());
    }

    /// Once `rest` is empty: all files in it, or `None` if there is more to do.
    pub fn poll(&mut self) -> Result<Option<Vec<Entry>>, Fault> {
        if let Some((list, entries)) = &mut self.list {
            return entries.step(&self.data[(list.at - self.at) as usize..]);
        }
        match find(&self.data, self.size) {
            Ok(list) => {
                // What is there already needn't be read again.
                if list.at < self.at {
                    self.want(list.at, list.len);
                }
                self.list = Some((list, Entries::new(&list)));
            }
            Err(Fault::NotAZip) if self.at > 0 && self.data.len() < TAIL => self.end(TAIL),
            Err(why) => return Err(why),
        }
        Ok(None)
    }
}

/// Something in a folder of a .zip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub is_folder: bool,
    pub is_game: bool,
    pub size: u32,
}

impl Member {
    fn folder(name: &str) -> Self {
        Self { name: name.to_string(), is_folder: true, is_game: false, size: 0 }
    }

    /// `zip`: its path.
    fn file(e: &Entry, zip: &str) -> Self {
        let is_game = System::of_path(&format!("{zip}/{}", e.name)).is_some_and(|s| !s.about().app);
        Self { name: zipped::last(&e.name).to_string(), is_folder: false, is_game, size: e.size }
    }
}

/// Folders first, then by the name in small letters.
type Key = (bool, String);

/// What is in this folder of the .zip at the path `zip`, `""`: in the .zip itself. Folders first, then by name. `None`: there is no such folder.
pub fn members(all: &[Entry], zip: &str, folder: &str) -> Option<Vec<Member>> {
    let folder = folder.trim_matches('/');
    // Made once, not whenever two are compared.
    let key = |m: &Member| -> Key { (!m.is_folder, m.name.to_lowercase()) };
    let (mut list, mut order): (Vec<(Key, Member)>, Vec<u16>) = (Vec::new(), Vec::new());
    for e in all {
        let Some(rest) = inside(&e.name, folder) else { continue };
        let member = rest.split_once('/').map_or_else(|| Member::file(e, zip), |(name, _)| Member::folder(name));
        // In order all the time, and only their numbers move.
        let key = key(&member);
        let at = order.partition_point(|i| list[*i as usize].0 < key);
        let is_there = member.is_folder && order.get(at).is_some_and(|i| list[*i as usize].0 == key);
        if !is_there {
            order.insert(at, list.len() as u16);
            list.push((key, member));
        }
    }
    (!list.is_empty() || folder.is_empty()).then(|| order.into_iter().map(|i| list[i as usize].1.clone()).collect())
}

/// The file or folder of this name in a .zip.
pub fn member(all: &[Entry], zip: &str, name: &str) -> Option<Member> {
    let name = name.trim_matches('/');
    match all.iter().find(|e| e.name.eq_ignore_ascii_case(name)) {
        Some(e) => Some(Member::file(e, zip)),
        None => all.iter().any(|e| inside(&e.name, name).is_some()).then(|| Member::folder(zipped::last(name))),
    }
}

/// `name` without `folder` before it.
fn inside<'a>(name: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(name);
    }
    let (start, rest) = (name.get(..folder.len())?, name.get(folder.len()..)?);
    rest.strip_prefix('/').filter(|_| start.eq_ignore_ascii_case(folder))
}
