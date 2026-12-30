//! Games in .zips: reads them, a `.zip` as a whole and in pieces of a turn, and lets `luneo_beam_games` unpack them. Whoever only wants to know what
//! is in one gets the end of the file read.

use crate::{card::{Shelf, User}, play::{fetch, most}, println, time};
use alloc::{string::{String, ToString}, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_games::{self as games, Load, Member, Out, Stored, Unzip};
use luneo_beam_home::{Entry, Fault, Kind};
use luneo_beam_zip as zip;

/// Of a turn, for unpacking.
const PIECE_US: u64 = 400;

/// The game in one .zip, or in several with a disk each.
pub struct Packed {
    unzip: Option<Unzip>,
    /// The last one first.
    loads: Vec<Load>,
    data: Vec<u8>,
    /// The one in `data` is open.
    is_open: bool,
    began: u64,
    /// The longest piece of a turn that it took.
    longest: u64,
}

impl Packed {
    /// `path`: of the chosen one. `set`: all .zips of the game, `chosen` is one of them.
    pub fn new(path: String, wanted: Option<String>, set: &[Stored], chosen: usize) -> Self {
        Self { unzip: Some(Unzip::new(path, wanted, set.len(), chosen, most)), loads: set.iter().rev().map(|d| Load::new(*d)).collect(), data: Vec::new(), is_open: false, began: 0, longest: 0 }
    }

    /// Call until there is something. An error is for people.
    #[inline(never)]
    pub fn poll(&mut self, shelf: &mut Shelf) -> Result<Option<Out>, String> {
        let Some(load) = self.loads.last_mut() else { return Ok(self.unzip.take().map(Unzip::finish)) };
        let Some(unzip) = &mut self.unzip else { return Ok(None) };
        if self.data.len() != load.len() || load.got() != load.len() {
            fetch(load, &mut self.data, shelf)?;
            return Ok(None);
        }
        let start = time::micros();
        if !self.is_open {
            self.began = start;
            unzip.open(&self.data)?;
            self.is_open = true;
            return Ok(None);
        }
        while time::micros() < start + PIECE_US {
            let is_done = unzip.step(&self.data)?;
            self.longest = self.longest.max(time::micros() - start);
            if is_done {
                println!("a .zip of {} KB unpacked in {} us, at most {} us in a turn", self.data.len().div_ceil(1024), time::micros() - self.began, self.longest);
                (self.data, self.is_open) = (Vec::new(), false);
                self.loads.pop();
                break;
            }
        }
        Ok(None)
    }
}

/// Somebody looks what is in a .zip.
pub struct Look {
    pub user: User,
    path: String,
    /// `None`: how large it is isn't known yet.
    look: Option<games::Look>,
    asked: u64,
}

/// After this long nobody asks any more, and the file may be another one.
const LEFT_US: u64 = 1_000_000;

impl Look {
    pub fn new(user: User, path: &str) -> Self {
        Self { user, path: path.to_string(), look: None, asked: time::micros() }
    }

    pub fn is_wanted(&self) -> bool {
        time::micros() < self.asked + LEFT_US
    }

    pub fn is_at(&self, user: User, path: &str) -> bool {
        self.user == user && self.path == path
    }

    /// All files in it.
    #[inline(never)]
    pub fn poll(&mut self, shelf: &mut Shelf) -> Poll<Result<Vec<zip::Entry>, Fault>> {
        let wrong = |why: zip::Fault| Fault::Other(why.to_string());
        self.asked = time::micros();
        let Some(look) = &mut self.look else {
            let found = ready!(shelf.find(self.user, &self.path))?;
            if found.entry.kind == Kind::Folder {
                return Poll::Ready(Err(Fault::NotFound));
            }
            self.look = Some(games::Look::new(found.entry.size));
            return Poll::Pending;
        };
        while time::micros() < self.asked + PIECE_US {
            let (from, rest) = look.rest();
            if rest.is_empty() {
                match look.poll().map_err(wrong)? {
                    Some(all) => return Poll::Ready(Ok(all)),
                    None => continue,
                }
            }
            match ready!(shelf.at(self.user, &self.path, |t, p| t.read(p, from, rest)))? {
                0 => return Poll::Ready(Err(wrong(zip::Fault::Damaged))),
                n => look.add(n),
            }
        }
        Poll::Pending
    }
}

pub fn entry(m: Member) -> Entry {
    Entry { name: m.name, kind: if m.is_folder { Kind::Folder } else if m.is_game { Kind::Game } else { Kind::File }, size: m.size.into(), time: 0 }
}
