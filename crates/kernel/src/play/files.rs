//! The files that an app gets to: the one it was given, its own folder, and all others if a person allows it. Which name means what
//! is in `beam_app::reach`.

use super::{Asking, PIECE};
use crate::{card::{Shelf, User}, nas, time};
use alloc::{format, string::{String, ToString}, vec::Vec};
use beam_app::reach::{self, Reach, UNFINISHED};
use core::task::{Poll, ready};
use luneo_beam_emu::{self as emu, System, Told, Wish};
use luneo_beam_home::{Answer, Caller, Door, Fault, Kind, May, Use, places};
use luneo_beam_storage::home;

/// So much stays free on the card for what Beam itself has to write, states above all.
const LEFT_FREE: u64 = 16 << 20;

/// Whether it may have files that nobody gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// It is Beam's own, or doesn't want anything like that.
    Needless,
    /// A person is to be asked; since when.
    Asks(u64),
    /// Only whether that was said before.
    Looks,
    Yes,
    No,
    /// It doesn't say in its description that it wants to.
    Unsaid,
}

impl Pass {
    pub fn of(wish: &Wish, system: System, who: &Caller) -> Self {
        let Some(file) = wish.file().or((*wish == Wish::Names).then_some("")).filter(|_| who.by.is_some()) else { return Pass::Needless };
        match Reach::of(file) {
            Some(Reach::Own(_) | Reach::Data) => Pass::Needless,
            _ if !system.other().is_some_and(|o| o.uses.files) => Pass::Unsaid,
            Some(Reach::Anywhere(_)) => Pass::Asks(time::micros()),
            _ => Pass::Looks,
        }
    }

    /// In every turn, for the wish that is waiting, if there is one.
    pub fn poll(pass: Option<&mut Pass>, door: &mut Door, now: u64) {
        let passes = &mut door.passes;
        match pass {
            Some(pass @ Pass::Asks(_)) => {
                let Pass::Asks(since) = *pass else { return };
                *pass = match passes.ask(Use::Files, door.ready, since, now) {
                    May::Waits => return,
                    May::Yes => Pass::Yes,
                    May::No => Pass::No,
                };
            }
            Some(pass @ Pass::Looks) => *pass = if passes.has(Use::Files) { Pass::Yes } else { Pass::No },
            _ => passes.forget(Use::Files),
        }
    }
}

/// Where an app keeps its own files, in the home.
fn folder(system: System, who: &Caller) -> String {
    // Whoever is only called like one of Beam's doesn't get that one's.
    let is_strange = who.by.is_some() && !system.is_other();
    format!("/home/apps/{}{}", system.folder(), if is_strange { " by others" } else { "" })
}

/// The path that something has on its own volume, for `replace`.
fn there(shelf: &Shelf, path: &str) -> Answer<String> {
    shelf.resolve(path).map_ok(|path| match nas::outside(&path) {
        Some((_, rest)) => format!("/{rest}"),
        None => path,
    })
}

/// Which folders are above this one, the outermost first.
fn above(path: &str, n: usize) -> Option<&str> {
    path.match_indices('/').skip(1).map(|(at, _)| &path[..at]).nth(n)
}

/// How far something is that is written, and the list of a folder.
#[derive(Default)]
pub struct Steps {
    step: u8,
    done: usize,
    /// Which of the folders above it is being made.
    folders: Option<usize>,
    made: bool,
    /// Where the file ended before.
    end: Option<u64>,
    /// Of the home's folders in the root.
    names: Option<Vec<(String, u64)>>,
}

impl Steps {
    /// A piece of something that is written to a new file from `at` on, after its folders were made if there are none. True: that was the last one.
    fn piece(&mut self, path: &str, data: &[u8], at: u64, shelf: &mut Shelf) -> Answer<bool> {
        if let Some(n) = self.folders {
            match above(path, n) {
                Some(folder) => {
                    match ready!(shelf.at(User::Guest, folder, |t, p| t.make_folder(p))) {
                        Ok(()) | Err(Fault::Exists) => {}
                        // The root of a disk is always there.
                        Err(_) if nas::outside(folder).is_some_and(|(_, rest)| rest.is_empty()) || folder.eq_ignore_ascii_case("/usb") => {}
                        Err(why) => return Poll::Ready(Err(why)),
                    }
                    self.folders = Some(n + 1);
                }
                None => (self.folders, self.made) = (None, true),
            }
            return Poll::Pending;
        }
        let piece = &data[self.done..data.len().min(self.done + PIECE)];
        match ready!(shelf.at(User::Guest, path, |t, p| t.write(p, at + self.done as u64, piece))) {
            Err(Fault::NotFound | Fault::NotAFolder) if self.done == 0 && !self.made => {
                self.folders = Some(0);
                return Poll::Pending;
            }
            done => done?,
        }
        self.done += piece.len();
        Poll::Ready(Ok(self.done == data.len()))
    }

    /// Whoever writes and writes gets no further than this: Beam has something to write, too. A disk that isn't counted yet takes too long to ask.
    fn has_room(&mut self, path: &str, len: usize, shelf: &mut Shelf) -> Answer<()> {
        if self.step == 0 {
            if shelf.volume(path) == 0 && ready!(shelf.free(User::Guest))?.free < LEFT_FREE + len as u64 {
                return Poll::Ready(Err(Fault::Full));
            }
            self.step = 1;
        }
        Poll::Ready(Ok(()))
    }
}

impl Asking {
    /// `given`: the folder and the name of the file that it was started with.
    pub(super) fn app_file(&mut self, given: Option<(&str, &str)>, system: System, who: &Caller, shelf: &mut Shelf) -> Poll<Told> {
        let answer = ready!(self.app_wish(given, system, who, shelf));
        Poll::Ready(answer.unwrap_or_else(|why| Told::Failed(why.to_string())))
    }

    fn app_wish(&mut self, given: Option<(&str, &str)>, system: System, who: &Caller, shelf: &mut Shelf) -> Answer<Told> {
        let refuse = |why: &str| Poll::Ready(Err(Fault::Other(why.to_string())));
        // Those that it was given, or all beside it that it can open.
        let is_seen = |name: &str, given: &str| system.can_load(name) && (who.by.is_none() || self.pass == Pass::Yes || given.eq_ignore_ascii_case(name));
        if matches!(self.pass, Pass::Asks(_) | Pass::Looks) {
            return Poll::Pending;
        }
        if self.wish == Wish::Names {
            let Some((folder, given)) = given else { return refuse("it has no folder") };
            let list = ready!(shelf.list(User::Guest, if folder.is_empty() { "/" } else { folder }))?;
            let ours = list.into_iter().map(|f| f.entry).filter(|e| e.kind == Kind::File && is_seen(&e.name, given));
            return Poll::Ready(Ok(Told::Names(ours.map(|e| (e.name, e.size)).collect())));
        }
        let Some(file) = self.wish.file() else { return refuse("no such file") };
        let changes = self.wish.changes();
        let path = match Reach::of(file) {
            _ if who.by.is_none() && system.about().shared.contains(&file) && !changes => file.to_string(),
            Some(Reach::Own("")) if !changes => folder(system, who),
            Some(Reach::Own(path)) if !path.is_empty() => format!("{}/{path}", folder(system, who)),
            Some(Reach::Beside(name)) => match given {
                None => return refuse("it has no folder"),
                Some((folder, given)) if is_seen(name, given) => format!("{folder}/{name}"),
                _ => return refuse("no such file"),
            },
            Some(Reach::Anywhere(path)) => match self.pass {
                Pass::Yes => path.to_string(),
                Pass::Unsaid => return refuse("app.txt doesn't say \"uses: files\""),
                _ => return refuse("this app may not use your files"),
            },
            _ => return refuse("no such file"),
        };
        // Only the one that a person has opened with it may lie anywhere.
        let (is_anywhere, is_beside) = match Reach::of(file) {
            Some(Reach::Anywhere(_)) => (true, false),
            Some(Reach::Beside(name)) => (false, who.by.is_some() && !given.is_some_and(|(_, given)| given.eq_ignore_ascii_case(name))),
            _ => (false, false),
        };
        if (is_anywhere || is_beside) && !path.eq_ignore_ascii_case("/usb") {
            // A home on a disk is seen in two places, and each volume may be somebody's system.
            let real = ready!(shelf.resolve(&path))?;
            if is_anywhere && nas::split(&real).is_some() {
                return refuse("apps don't get to storage in the network");
            }
            let real = nas::outside(&real).map_or(&*real, |(_, rest)| rest);
            if !reach::is_open(real, changes) || places::is_ours(real) || !reach::is_open(&path, changes) || changes && reach::is_short(real) {
                return refuse(if changes { "can't be changed" } else { "nobody gets to see this" });
            }
        }
        match &self.wish {
            Wish::List(_) => self.list(&path, shelf),
            Wish::Read { .. } => self.read(&path, shelf),
            Wish::Write { .. } => self.patch(&path, shelf),
            Wish::Save { .. } => self.save(&path, shelf),
            Wish::Append { .. } => self.append(&path, shelf),
            Wish::Remove(_) => {
                ready!(shelf.at(User::Guest, &path, |t, p| t.remove(p)))?;
                shelf.changed(&path);
                Poll::Ready(Ok(Told::Written))
            }
            _ => refuse("no such file"),
        }
    }

    fn list(&mut self, path: &str, shelf: &mut Shelf) -> Answer<Told> {
        if path.eq_ignore_ascii_case("/usb") {
            return Poll::Ready(Ok(Told::Names(shelf.sticks.mounts.borrow().iter().map(|m| (format!("{}/", m.name), 0)).collect())));
        }
        let is_root = path == "/";
        // The home's folders are in the root, wherever they are.
        if let (None, true, home::Home::Here(_, _, name)) = (&self.steps.names, is_root, shelf.home()) {
            let root = format!("/usb/{name}");
            let list = ready!(shelf.list(User::Guest, &root))?;
            self.steps.names = Some(list.into_iter().map(|f| f.entry).filter(|e| home::moves(&e.name)).filter_map(|e| reach::shown(e.name, e.kind == Kind::Folder, e.size)).collect());
        }
        let list = match ready!(shelf.list(User::Guest, path)) {
            // Its own folder is there as soon as something is in it.
            Err(Fault::NotFound) if Reach::of(self.wish.file().unwrap_or_default()) == Some(Reach::Own("")) => Vec::new(),
            list => list?,
        };
        let mut names = self.steps.names.take().unwrap_or_default();
        let has_home = is_root && shelf.home().is_disk();
        let entries = list.into_iter().map(|f| f.entry).filter(|e| !(has_home && home::moves(&e.name)));
        names.extend(entries.filter_map(|e| reach::shown(e.name, e.kind == Kind::Folder, e.size)));
        if is_root && !shelf.sticks.mounts.borrow().is_empty() {
            names.push(("usb/".to_string(), 0));
        }
        if Reach::of(self.wish.file().unwrap_or_default()).is_some_and(|r| matches!(r, Reach::Anywhere(_))) {
            names.retain(|(name, _)| reach::is_open(&format!("{path}/{name}"), false));
        }
        names.sort();
        Poll::Ready(Ok(Told::Names(names)))
    }

    fn read(&mut self, path: &str, shelf: &mut Shelf) -> Answer<Told> {
        let Wish::Read { from, len, .. } = self.wish else { return Poll::Pending };
        let len = len.min(emu::MOST);
        let mut piece = [0; PIECE];
        let n = PIECE.min(len - self.data.len());
        let got = match n {
            0 => 0,
            _ => ready!(shelf.at(User::Guest, path, |t, p| t.read(p, from + self.data.len() as u64, &mut piece[..n])))?,
        };
        self.data.extend_from_slice(&piece[..got]);
        if got == 0 || self.data.len() == len { Poll::Ready(Ok(Told::Read(core::mem::take(&mut self.data)))) } else { Poll::Pending }
    }

    fn patch(&mut self, path: &str, shelf: &mut Shelf) -> Answer<Told> {
        let Wish::Write { from, data, .. } = &self.wish else { return Poll::Pending };
        if self.done < data.len() {
            let piece = &data[self.done..data.len().min(self.done + PIECE)];
            ready!(shelf.at(User::Guest, path, |t, p| t.patch(p, from + self.done as u64, piece)))?;
            self.done += piece.len();
            return Poll::Pending;
        }
        ready!(shelf.settled(User::Guest, path))?;
        Poll::Ready(Ok(Told::Written))
    }

    fn save(&mut self, path: &str, shelf: &mut Shelf) -> Answer<Told> {
        let Wish::Save { data, .. } = &self.wish else { return Poll::Pending };
        let steps = &mut self.steps;
        ready!(steps.has_room(path, data.len(), shelf))?;
        let new = format!("{path}{UNFINISHED}");
        match steps.step {
            1 => {
                if ready!(steps.piece(&new, data, 0, shelf))? {
                    steps.step = 2;
                }
            }
            2 => {
                ready!(shelf.settled(User::Guest, &new))?;
                steps.step = 3;
            }
            3 => {
                let to = ready!(there(shelf, path))?;
                ready!(shelf.at(User::Guest, &new, |t, p| t.replace(p, &to)))?;
                shelf.changed(path);
                steps.step = 4;
            }
            _ => {
                ready!(shelf.settled(User::Guest, path))?;
                return Poll::Ready(Ok(Told::Written));
            }
        }
        Poll::Pending
    }

    fn append(&mut self, path: &str, shelf: &mut Shelf) -> Answer<Told> {
        let Wish::Append { data, .. } = &self.wish else { return Poll::Pending };
        let steps = &mut self.steps;
        ready!(steps.has_room(path, data.len(), shelf))?;
        let Some(end) = steps.end else {
            steps.end = Some(match ready!(shelf.find(User::Guest, path)) {
                Ok(found) if found.entry.kind == Kind::Folder => return Poll::Ready(Err(Fault::IsAFolder)),
                Ok(found) => found.entry.size,
                Err(Fault::NotFound | Fault::NotAFolder) => 0,
                Err(why) => return Poll::Ready(Err(why)),
            });
            return Poll::Pending;
        };
        // Nothing behind what is there: `write` would begin anew at 0.
        if data.is_empty() && end > 0 {
            return Poll::Ready(Ok(Told::Written));
        }
        if ready!(steps.piece(path, data, end, shelf))? {
            shelf.changed(path);
            return Poll::Ready(Ok(Told::Written));
        }
        Poll::Pending
    }
}
