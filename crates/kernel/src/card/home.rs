//! Flyback's home on a USB disk, for the `Shelf`: looks for it after the start, and writes there what else goes to the card in one stream.

use super::{BLOCK, Error, Look, PIECE_US, Save, Shelf, Step, User, room_path, saves_folder};
use crate::{println, sticks, time};
use alloc::{format, string::String, vec, vec::Vec};
use core::task::{Poll, ready};
use flyback_home::{Answer, Fault, places};
use flyback_storage::home::{self, Home, Mark, Moved, Way};

/// Written at once.
const LARGE: usize = 64 << 10;

impl Shelf {
    pub fn home(&self) -> &Home {
        &self.home
    }

    /// Where a path leads: to the card, or into /usb.
    pub fn resolve(&self, path: &str) -> Answer<String> {
        match self.home.way(path) {
            Way::There(path) => Poll::Ready(Ok(path)),
            Way::Later => Poll::Pending,
            Way::Nowhere(why) => Poll::Ready(Err(Fault::Other(why))),
        }
    }

    /// Reads which one is the home, and looks for it among all that is plugged in.
    pub(super) fn poll_home(&mut self) {
        match &self.home {
            // The disk that Flyback was started from came late: it says where the home is, too.
            Home::Card if self.unseated && matches!(crate::seat::part(), Some(Ok(_))) => (self.home, self.unseated, self.start) = (Home::Unknown, false, time::micros()),
            Home::Card => return,
            #[cfg(feature = "bench")]
            Home::Unknown => self.home = Home::Wanted(Mark { id: home::Id(1), name: "BENCH".into() }),
            #[cfg(not(feature = "bench"))]
            Home::Unknown if self.look.is_some() => return self.look_here(),
            #[cfg(not(feature = "bench"))]
            Home::Unknown => {
                let mut data = [0; home::LONGEST];
                let read = match self.system() {
                    Poll::Ready(Ok(())) => self.tree(User::Home, |t| t.read(places::HOME, 0, &mut data)),
                    Poll::Ready(Err(why)) => Poll::Ready(Err(why)),
                    Poll::Pending => return,
                };
                let Poll::Ready(read) = read else { return };
                self.home = match read {
                    Ok(n) => match Mark::read(&data[..n]) {
                        Some(mark) => {
                            println!("home: looks for {}", mark.name);
                            Home::Wanted(mark)
                        }
                        None => {
                            self.sticks.tell(format!("The note of where Flyback's home is can't be read: it is the card. See {}", places::HOME));
                            Home::Card
                        }
                    },
                    // It may be the home of a card, too: started from it, it is the same one.
                    Err(Fault::NotFound) if crate::seat::is_usb() => return self.look = Some(Look { mount: 0, name: String::new(), mark: None, data: Vec::new() }),
                    Err(why @ (Fault::NotFound | Fault::NoCard)) => {
                        self.unseated = why == Fault::NoCard && crate::seat::is_usb();
                        Home::Card
                    }
                    Err(why) => {
                        println!("home: {why}");
                        Home::Card
                    }
                };
                return;
            }
            _ => {}
        }
        let is_there = |mount: u32| self.sticks.mounts.borrow().iter().any(|m| m.mount == mount);
        if let Some(text) = self.home.poll(since(self.start), is_there) {
            self.sticks.tell(text);
            self.known_anew();
        }
        self.looked.retain(|m| is_there(*m));
        if !self.home.looks() {
            return self.look = None;
        }
        self.look.take_if(|l| !is_there(l.mount));
        let look = match self.look.take() {
            Some(look) => look,
            None => {
                let next = self.sticks.mounts.borrow().iter().find(|m| !self.looked.contains(&m.mount)).map(|m| (m.mount, m.name.clone()));
                let Some((mount, name)) = next else { return };
                Look { mount, name, mark: None, data: Vec::new() }
            }
        };
        self.look_at(look);
    }

    /// The disk that Flyback was started from has all itself: which hard disks were copied there?
    fn look_here(&mut self) {
        let Some(mut look) = self.look.take() else { return };
        let mut piece = [0; 4096];
        let from = look.data.len();
        if from < Moved::LONGEST {
            match self.tree(User::Home, |t| t.read(Moved::FILE, from as u64, &mut piece)) {
                Poll::Pending => return self.look = Some(look),
                Poll::Ready(Ok(n)) if n > 0 => {
                    look.data.extend_from_slice(&piece[..n]);
                    return self.look = Some(look);
                }
                Poll::Ready(Ok(_) | Err(Fault::NotFound)) => {}
                Poll::Ready(Err(why)) => self.sticks.tell(format!("{} can't be read: {why}. Hard disks may not find their states", Moved::FILE)),
            }
        }
        self.moved = Moved::read(&look.data);
        println!("home: the disk that Flyback was started from, {} hard disks were copied there", self.moved.len());
        self.home = Home::Card;
    }

    fn look_at(&mut self, mut look: Look) {
        let on = format!("/{}/{}", sticks::USB, look.name);
        if look.mark.is_none() {
            let mut data = [0; home::LONGEST];
            let Poll::Ready(read) = self.at(User::Home, &format!("{on}{}", home::FILE), |t, p| t.read(p, 0, &mut data)) else { return self.look = Some(look) };
            look.mark = read.ok().and_then(|n| Mark::read(&data[..n])).filter(|m| self.home.mark().is_some_and(|h| h.id == m.id));
            if look.mark.is_none() {
                return self.looked.push(look.mount);
            }
        }
        let mut piece = [0; 4096];
        let from = look.data.len();
        if from < Moved::LONGEST {
            match self.at(User::Home, &format!("{on}{}", Moved::FILE), |t, p| t.read(p, from as u64, &mut piece)) {
                Poll::Pending => return self.look = Some(look),
                Poll::Ready(Ok(n)) if n > 0 => {
                    look.data.extend_from_slice(&piece[..n]);
                    return self.look = Some(look);
                }
                Poll::Ready(Ok(_) | Err(Fault::NotFound)) => {}
                // Without it a hard disk would seem to be another one, with old contents.
                Poll::Ready(Err(why)) => {
                    self.sticks.tell(format!("{on} is Flyback's home, but can't be read: {why}"));
                    return self.looked.push(look.mount);
                }
            }
        }
        self.looked.push(look.mount);
        let locked = self.sticks.mounts.borrow().iter().find(|m| m.mount == look.mount).and_then(|m| m.locked);
        if let Some(text) = self.home.found(look.mark.as_ref(), look.mount, &look.name, locked) {
            self.sticks.tell(text);
        }
        if self.home.mount() == Some(look.mount) {
            self.moved = Moved::read(&look.data);
            self.known_anew();
        }
    }

    /// The home is another one than before: so are games and states.
    fn known_anew(&mut self) {
        (self.making, self.folders) = (None, 0);
        self.long.clear();
        self.apps.forget();
        self.states = self.states.wrapping_add(1);
        self.wanted.set(true);
    }

    /// Makes the folder for the states of a system in the home.
    pub fn make_saves(&mut self, user: User, folder: &str) -> Answer<()> {
        while self.folders < 2 {
            let path = if self.folders == 0 { "/saves".into() } else { saves_folder(folder) };
            match ready!(self.at(user, &path, |t, p| t.make_folder(p))) {
                Ok(()) | Err(Fault::Exists) => self.folders += 1,
                Err(why) => {
                    self.folders = 0;
                    return Poll::Ready(Err(why));
                }
            }
        }
        self.folders = 0;
        Poll::Ready(Ok(()))
    }

    /// `room` for a home that is a disk: a file of that length, new parts with nothing in them.
    pub(super) fn room_at_home(&mut self, folder: &'static str, name: &str, blocks: usize) -> Answer<usize> {
        let path = room_path(folder, name);
        let Some(mount) = self.home.mount() else { return Poll::Ready(Err(ready!(self.resolve(&path)).err().unwrap_or(Fault::NoCard))) };
        if let Some(known) = self.long.iter().find(|l| l.0 == mount && l.1 == path && l.2 >= blocks) {
            return Poll::Ready(Ok(known.2));
        }
        let all = (blocks * BLOCK) as u64;
        let (mut step, mut at) = match self.making.take() {
            Some((p, step, at)) if p == path => (step, at),
            _ => {
                let size = match ready!(self.find(User::Home, &path)) {
                    Ok(found) => found.entry.size,
                    Err(Fault::NotFound | Fault::NotAFolder) => 0,
                    Err(why) => return Poll::Ready(Err(why)),
                };
                (if size >= all { Step::Store } else { Step::Write }, size)
            }
        };
        let end = time::micros() + PIECE_US;
        let zeros = vec![0; LARGE];
        let done = loop {
            let answer = match step {
                Step::Write => self.at(User::Home, &path, |t, p| t.write(p, at, &zeros[..(all - at).min(LARGE as u64) as usize])),
                Step::Folders => self.make_saves(User::Home, folder),
                _ => self.settled(User::Home, &path),
            };
            match (step, answer) {
                (_, Poll::Pending) => break Poll::Pending,
                (Step::Write, Poll::Ready(Ok(()))) => {
                    at += (all - at).min(LARGE as u64);
                    step = if at < all { Step::Write } else { Step::Store };
                }
                (Step::Write, Poll::Ready(Err(Fault::NotFound))) if at == 0 => step = Step::Folders,
                (Step::Folders, Poll::Ready(Ok(()))) => step = Step::Write,
                (_, Poll::Ready(Ok(()))) => break Poll::Ready(Ok(())),
                (_, Poll::Ready(Err(why))) => break Poll::Ready(Err(why)),
            }
            if time::micros() > end {
                break Poll::Pending;
            }
        };
        if done.is_pending() {
            self.making = Some((path, step, at));
            return Poll::Pending;
        }
        ready!(done)?;
        let blocks = blocks.max((at / BLOCK as u64) as usize);
        println!("room for {name}: {blocks} blocks at home");
        self.long.push((mount, path, blocks));
        Poll::Ready(Ok(blocks))
    }

    /// `write` for a home that is a disk, and for what is written beside an old one. What is told to be written is stored.
    pub(super) fn write_beside(&mut self) -> Option<(Option<u8>, Result<(), Error>)> {
        let mut save = self.saves.pop_front()?;
        // They keep others from the card, but not this one.
        let rest = core::mem::take(&mut self.saves);
        let end = time::micros() + PIECE_US;
        let result = loop {
            match self.step_at_home(&mut save) {
                Poll::Pending => break None,
                Poll::Ready(Ok(false)) if time::micros() > end => break None,
                Poll::Ready(Ok(false)) => {}
                Poll::Ready(Ok(true)) => break Some(Ok(())),
                Poll::Ready(Err(why)) => break Some(Err(why)),
            }
        };
        self.saves = rest;
        let Some(result) = result else {
            self.saves.push_front(save);
            return None;
        };
        if let Err(why) = &result {
            println!("{} not written: {why}", save.name);
            match save.part {
                Some(part) => self.tickets.1 = part.ticket,
                None => self.lost = Some((save.name.clone(), why.clone())),
            }
        } else if save.part.is_none() {
            self.states = self.states.wrapping_add(1);
            println!("{}: {} KB written in {} ms{}", save.name, save.data.len() >> 10, (time::micros() - save.began) / 1000, if self.home.is_disk() { ", at home" } else { "" });
        }
        Some((save.asked, result.map_err(Error::Fault)))
    }

    /// True: all of it is stored.
    fn step_at_home(&mut self, save: &mut Save) -> Answer<bool> {
        let path = room_path(save.folder, &save.name);
        let new = format!("{path}.new");
        let at = save.at * BLOCK;
        save.step = match (save.step, save.part) {
            (Step::Write, part) => {
                let piece = &save.data[at..save.data.len().min(at + LARGE)];
                let done = match part {
                    Some(part) => ready!(self.at(User::Home, &path, |t, p| t.patch(p, ((part.first + save.at) * BLOCK) as u64, piece))),
                    None => ready!(self.at(User::Home, &new, |t, p| t.write(p, at as u64, piece))),
                };
                match done {
                    Err(Fault::NotFound) if at == 0 && part.is_none() => Step::Folders,
                    done => {
                        done?;
                        save.at += piece.len() / BLOCK;
                        if save.at * BLOCK < save.data.len() { Step::Write } else { Step::Store }
                    }
                }
            }
            (Step::Folders, _) => {
                ready!(self.make_saves(User::Home, save.folder))?;
                Step::Write
            }
            (Step::Store, part) => {
                ready!(self.settled(User::Home, if part.is_some() { &path } else { &new }))?;
                if part.is_some() {
                    return Poll::Ready(Ok(true));
                }
                Step::Replace
            }
            (Step::Replace, _) => {
                // Both are paths of the home, which is one volume.
                let whole = ready!(self.resolve(&path))?;
                let to = sticks::split(&whole).map(|(_, rest)| format!("/{rest}"));
                let is_card = to.is_none();
                let to = to.unwrap_or(whole);
                ready!(self.at(User::Home, &new, |t, p| t.replace(p, &to)))?;
                if is_card {
                    // Its file is another one now.
                    self.changed(&path);
                }
                Step::Last
            }
            (Step::Last, _) => {
                ready!(self.settled(User::Home, &path))?;
                return Poll::Ready(Ok(true));
            }
        };
        Poll::Ready(Ok(false))
    }
}

/// Tests plug in by hand, and their processors have much to do.
fn since(start: u64) -> u64 {
    let since = time::micros() - start;
    if cfg!(feature = "usb-sim") { since / 3 } else { since }
}
