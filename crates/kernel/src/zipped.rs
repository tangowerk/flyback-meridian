//! Games in .zips. A `.zip` is read whole and unpacked in memory, in pieces of a turn; what comes out is the game as if its file lay there, so that
//! its states and settings are the same ones. Whoever only wants to know what is in one gets the end of the file read.

use crate::{card::{Shelf, User}, play::{fetch, most}, println, time};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_emu::{System, has_ending};
use luneo_beam_games::{Load, Picked, Stored, is_called, pick};
use luneo_beam_home::{Entry, Fault, Kind};
use luneo_beam_zip as zip;

/// Of a turn, for unpacking.
const PIECE_US: u64 = 400;
/// The end of most files says it all. Only if something long is written behind it more is read.
const END: usize = 4096;

/// Which file of a .zip a game is.
#[derive(Clone, Debug)]
pub struct Inside {
    pub name: String,
    /// The .zip alone says which one is meant.
    pub only: bool,
}

/// Whether somebody who has chosen `wanted` in a .zip means the game that is `inside`.
pub fn is_same(inside: Option<&Inside>, wanted: Option<&str>) -> bool {
    match (inside, wanted) {
        (Some(i), Some(name)) => is_called(&i.name, name),
        (Some(i), None) => i.only,
        (None, wanted) => wanted.is_none(),
    }
}

/// The game in one .zip, or in several with a disk each.
pub struct Packed {
    path: String,
    wanted: Option<String>,
    /// The last one first.
    loads: Vec<Load>,
    /// The one that was chosen, as `loads` counts them.
    chosen: usize,
    data: Vec<u8>,
    now: Option<Now>,
    out: Option<Out>,
    began: u64,
}

/// A .zip that is being unpacked.
struct Now {
    all: Vec<zip::Entry>,
    /// Those to unpack, the next one last.
    todo: Vec<usize>,
    unpack: Option<zip::Unpack>,
}

pub struct Out {
    pub system: System,
    /// Only its ending says something.
    pub name: String,
    pub disks: Vec<Vec<u8>>,
    pub first: usize,
    pub inside: Inside,
    /// What all of them will have.
    size: usize,
}

impl Packed {
    /// `path`: of the chosen one, its folder says which system is meant if in doubt. `set`: all .zips of the game, `chosen` is one of them.
    pub fn new(path: String, wanted: Option<String>, set: &[Stored], chosen: usize) -> Self {
        Self { path, wanted, loads: set.iter().rev().map(|d| Load::new(*d)).collect(), chosen: set.len() - 1 - chosen, data: Vec::new(), now: None, out: None, began: 0 }
    }

    /// Call until there is something. An error is for people.
    pub fn poll(&mut self, shelf: &mut Shelf) -> Result<Option<Out>, String> {
        let Some(now) = &mut self.now else {
            let Some(load) = self.loads.last_mut() else { return Ok(self.out.take()) };
            if fetch(load, &mut self.data, shelf)? {
                self.now = Some(self.open()?);
            }
            return Ok(None);
        };
        let start = time::micros();
        while time::micros() < start + PIECE_US {
            if let Some(unpack) = &mut now.unpack {
                if unpack.step(&self.data).map_err(|why| why.to_string())?
                    && let (Some(done), Some(out)) = (now.unpack.take(), &mut self.out)
                {
                    out.disks.push(done.finish());
                }
                continue;
            }
            let Some(entry) = now.todo.pop().and_then(|i| now.all.get(i)) else {
                let bytes = self.out.as_ref().map_or(0, |o| o.disks.iter().map(Vec::len).sum::<usize>());
                println!("{} KB unpacked to {} KB in {} ms", self.data.len().div_ceil(1024), bytes.div_ceil(1024), (time::micros() - self.began).div_ceil(1000));
                (self.now, self.data) = (None, Vec::new());
                self.loads.pop();
                return Ok(None);
            };
            now.unpack = Some(zip::Unpack::new(&self.data, entry, entry.size as usize).map_err(|why| why.to_string())?);
        }
        Ok(None)
    }

    /// Looks what is in the one that was read, and whether there is room for it.
    fn open(&mut self) -> Result<Now, String> {
        self.began = time::micros();
        let data = &self.data[..];
        let list = zip::find(&data[data.len().saturating_sub(zip::TAIL)..], data.len() as u64).map_err(|why| why.to_string())?;
        let all = usize::try_from(list.at).ok().and_then(|at| data.get(at..)).ok_or(zip::Fault::Damaged).and_then(|d| zip::entries(d, &list)).map_err(|why| why.to_string())?;
        let names: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
        let is_chosen = self.loads.len() - 1 == self.chosen;
        let Picked { system, files, first, only } = pick(&self.path, &names, self.wanted.as_deref().filter(|_| is_chosen))?;
        let about = system.about();
        if let Some(e) = files.iter().map(|i| &all[*i]).find(|e| e.size as usize > about.zip_kb << 10) {
            return Err(format!("{} would have {} KB, more than any game for the {}", e.name, e.size.div_ceil(1024), about.title));
        }
        let name = &all[files[first]].name;
        let is_disk = about.endings.iter().any(|e| e.disk && has_ending(name, e.name));
        let out = self.out.get_or_insert_with(|| Out { system, name: String::new(), disks: Vec::new(), first: 0, inside: Inside { name: String::new(), only: true }, size: 0 });
        if out.system != system || !is_disk && (self.loads.len() > 1 || !out.disks.is_empty()) {
            return Err("the .zips of this game have different things in them".to_string());
        }
        if is_chosen {
            (out.first, out.inside) = (out.disks.len() + first, Inside { name: name.clone(), only });
            out.name = name.rsplit('/').next().unwrap_or_default().to_string();
        }
        out.size += files.iter().map(|i| all[*i].size as usize).sum::<usize>();
        let most = most(name);
        if out.size > most {
            return Err(format!("{} MB are too much, at most {} MB: all disks of a game count", out.size.div_ceil(1 << 20), most >> 20));
        }
        let todo = files.into_iter().rev().collect();
        Ok(Now { all, todo, unpack: None })
    }
}

/// Somebody looks what is in a .zip.
pub struct Look {
    pub user: User,
    path: String,
    size: Option<u64>,
    list: Option<zip::List>,
    /// What is read from `at` on, and how much of it is there.
    data: Vec<u8>,
    at: u64,
    got: usize,
    asked: u64,
}

/// After this long nobody asks any more, and the file may be another one.
const LEFT_US: u64 = 1_000_000;

impl Look {
    pub fn new(user: User, path: &str) -> Self {
        Self { user, path: path.to_string(), size: None, list: None, data: Vec::new(), at: 0, got: 0, asked: time::micros() }
    }

    pub fn is_wanted(&self) -> bool {
        time::micros() < self.asked + LEFT_US
    }

    pub fn is_at(&self, user: User, path: &str) -> bool {
        self.user == user && self.path == path
    }

    /// All files in it.
    pub fn poll(&mut self, shelf: &mut Shelf) -> Poll<Result<Vec<zip::Entry>, Fault>> {
        self.asked = time::micros();
        let (user, path) = (self.user, &self.path[..]);
        let Some(size) = self.size else {
            let found = ready!(shelf.at(user, path, |t, p| t.find(p)))?;
            if found.entry.kind == Kind::Folder {
                return Poll::Ready(Err(Fault::NotFound));
            }
            self.size = Some(found.entry.size);
            self.read(found.entry.size.saturating_sub(END as u64), found.entry.size.min(END as u64) as usize);
            return Poll::Pending;
        };
        let end = time::micros() + PIECE_US;
        while self.got < self.data.len() {
            let (from, rest) = (self.at + self.got as u64, &mut self.data[self.got..]);
            match ready!(shelf.at(user, &self.path, |t, p| t.read(p, from, rest)))? {
                0 => return Poll::Ready(Err(wrong(zip::Fault::Damaged))),
                n => self.got += n,
            }
            if time::micros() > end {
                return Poll::Pending;
            }
        }
        if let Some(list) = &self.list {
            return Poll::Ready(zip::entries(&self.data, list).map_err(wrong));
        }
        match zip::find(&self.data, size) {
            // What is there already needn't be read again.
            Ok(list) if list.at >= self.at => return Poll::Ready(zip::entries(&self.data[(list.at - self.at) as usize..], &list).map_err(wrong)),
            Ok(list) => {
                self.list = Some(list);
                self.read(list.at, list.len);
            }
            Err(zip::Fault::NotAZip) if self.at > 0 && self.data.len() < zip::TAIL => self.read(size.saturating_sub(zip::TAIL as u64), size.min(zip::TAIL as u64) as usize),
            Err(why) => return Poll::Ready(Err(wrong(why))),
        }
        Poll::Pending
    }

    fn read(&mut self, at: u64, len: usize) {
        (self.at, self.got, self.data) = (at, 0, vec![0; len]);
    }
}

fn wrong(why: zip::Fault) -> Fault {
    Fault::Other(why.to_string())
}

/// What is in this folder of a .zip, `""`: in the .zip itself. Folders first, then by name, as on the card. `None`: there is no such folder.
pub fn list(all: &[zip::Entry], zip: &str, folder: &str) -> Option<Vec<Entry>> {
    let mut list: Vec<Entry> = Vec::new();
    let folder = folder.trim_matches('/');
    for e in all {
        let Some(rest) = inside(&e.name, folder) else { continue };
        let entry = match rest.split_once('/') {
            Some((name, _)) => Entry { name: name.to_string(), kind: Kind::Folder, size: 0, time: 0 },
            None => file(e, zip, rest),
        };
        list.push(entry);
    }
    if list.is_empty() && !folder.is_empty() {
        return None;
    }
    list.sort_by_cached_key(|e| (e.kind != Kind::Folder, e.name.to_lowercase()));
    list.dedup_by(|a, b| a.kind == Kind::Folder && b.kind == Kind::Folder && a.name.eq_ignore_ascii_case(&b.name));
    Some(list)
}

/// A file or folder in a .zip.
pub fn entry(all: &[zip::Entry], zip: &str, name: &str) -> Option<Entry> {
    let name = name.trim_matches('/');
    let last = name.rsplit('/').next().unwrap_or(name);
    if let Some(e) = all.iter().find(|e| e.name.eq_ignore_ascii_case(name)) {
        return Some(file(e, zip, last));
    }
    all.iter().any(|e| inside(&e.name, name).is_some()).then(|| Entry { name: last.to_string(), kind: Kind::Folder, size: 0, time: 0 })
}

fn file(e: &zip::Entry, zip: &str, name: &str) -> Entry {
    let is_game = System::of_path(&format!("{zip}/{}", e.name)).is_some_and(|s| !s.about().app);
    Entry { name: name.to_string(), kind: if is_game { Kind::Game } else { Kind::File }, size: e.size.into(), time: 0 }
}

/// `name` without `folder` before it.
fn inside<'a>(name: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(name);
    }
    let (start, rest) = (name.get(..folder.len())?, &name[folder.len()..]);
    rest.strip_prefix('/').filter(|_| start.eq_ignore_ascii_case(folder))
}
