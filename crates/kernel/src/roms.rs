//! The ROMs of a system from its folder on the card, as it is right now: the list of games may be older than a file that somebody has
//! just copied.

use crate::card::{Shelf, User};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::Poll;
use luneo_beam_emu::{Rom, Roms, Search, System};
use luneo_beam_games::{Load, Stored};
use luneo_beam_home::{Fault, Kind};

pub struct Finder {
    folder: String,
    search: Search,
    /// Those to read, the best one last; `None`: nobody has looked yet.
    loads: Option<Vec<(String, Load)>>,
    data: Vec<u8>,
}

impl Finder {
    pub fn new(system: System, needs: impl Iterator<Item = &'static Rom>) -> Self {
        Self { folder: format!("/roms/{}", system.folder()), search: Search::new(system, needs), loads: None, data: Vec::new() }
    }

    /// Call until it is ready. An error is for people.
    pub fn poll(&mut self, user: User, shelf: &mut Shelf) -> Poll<Result<(), String>> {
        if self.search.is_done() {
            return Poll::Ready(Ok(()));
        }
        let Some(loads) = &mut self.loads else {
            let volume = shelf.volume(&self.folder);
            let list = match shelf.at(user, &self.folder, |t, p| t.list(p)) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(Fault::NotFound)) => Vec::new(),
                Poll::Ready(Err(why)) => return Poll::Ready(Err(format!("{}: {why}", self.folder))),
                Poll::Ready(Ok(list)) => list,
            };
            let files = list.into_iter().filter(|f| f.entry.kind != Kind::Folder).map(|f| (Stored::new(f.cluster, f.size()).on(volume), f.entry)).map(|(stored, e)| (e.name, e.size as usize, stored));
            let mut chosen: Vec<_> = self.search.choose(files).into_iter().map(|(name, stored)| (name, Load::new(stored))).collect();
            chosen.reverse();
            self.loads = Some(chosen);
            return Poll::Pending;
        };
        let Some((name, load)) = loads.last_mut() else { return Poll::Ready(Ok(())) };
        if self.data.len() != load.len() {
            self.data = vec![0; load.len()];
        }
        match shelf.load(load, &mut self.data) {
            Ok(false) => {}
            Ok(true) => {
                self.search.offer(core::mem::take(name), &self.data);
                loads.pop();
            }
            Err(e) => {
                crate::println!("{name}: {e:?}");
                return Poll::Ready(Err("the card can't be read".to_string()));
            }
        }
        Poll::Pending
    }

    /// Once it is ready: the ROMs, or what a person has to do.
    pub fn finish(self) -> Result<Roms, String> {
        self.search.finish()
    }
}
