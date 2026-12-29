//! Folders of the card for the menu: files for an app, read a piece in every turn of the main loop.

use crate::{card::{Shelf, User}, println, time};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::Poll;
use luneo_beam_emu::System;
use luneo_beam_games::State;
use luneo_beam_home::{Fault, Kind};
use luneo_beam_menu::{Folder, Item};

/// What the device has in the first folder for itself: nobody looks for songs there.
const OURS: [&str; 4] = ["overlays", "roms", "saves", "ssh"];

/// What the menu wants.
pub enum Wish {
    Files(System),
    Into(usize),
    Up,
    Again,
}

#[derive(Default)]
pub struct Browse {
    folder: Folder,
    /// The name of the item that is to be marked.
    marked: String,
    /// For each app the folder where it was last, and what was chosen there.
    last: Vec<(System, String, String)>,
    began: u64,
    longest: u64,
}

fn parent(path: &str) -> (&str, &str) {
    let (folder, name) = path.trim_end_matches('/').rsplit_once('/').unwrap_or(("", path));
    (if folder.is_empty() { "/" } else { folder }, name)
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

impl Browse {
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    fn read(&mut self, system: System, path: String, marked: String) {
        self.folder.read(system, path);
        (self.marked, self.began, self.longest) = (marked, time::micros(), 0);
    }

    /// `open`: the path of the file that this app has open. Returns the path of a file to be opened.
    pub fn wish(&mut self, wish: Wish, open: Option<&str>) -> Option<String> {
        let (system, path) = (self.folder.system, self.folder.path.clone());
        match wish {
            Wish::Files(system) => {
                let last = self.last.iter().find(|l| l.0 == system).map(|l| (l.1.clone(), l.2.clone()));
                let open = open.map(parent).map(|(folder, name)| (folder.to_string(), name.to_string()));
                let (path, marked) = open.or(last).unwrap_or_else(|| (format!("/{}", system.about().home), String::new()));
                self.read(system, path, marked);
            }
            Wish::Into(i) => {
                let Item { name, is_folder } = self.folder.item(i)?.clone();
                self.last.retain(|l| l.0 != system);
                self.last.push((system, path.clone(), name.clone()));
                if !is_folder {
                    return Some(join(&path, &name));
                }
                self.read(system, join(&path, &name), String::new());
            }
            Wish::Up => {
                let (folder, name) = parent(&path);
                self.read(system, folder.to_string(), name.to_string());
            }
            Wish::Again => self.read(system, path, String::new()),
        }
        None
    }

    /// Call in every turn. True: there is something new to see.
    pub fn poll(&mut self, is_open: bool, shelf: &mut Shelf) -> bool {
        if !is_open {
            // Nobody looks at it: its memory is for others.
            if self.folder.state != State::New {
                self.folder = Folder::new();
            }
            return false;
        }
        if self.folder.state != State::Reading {
            return false;
        }
        let begin = time::micros();
        let (path, system) = (self.folder.path.clone(), self.folder.system);
        let top = self.folder.is_top();
        let new = match shelf.tree(User::Menu, |t| t.list(&path)) {
            Poll::Pending => false,
            Poll::Ready(Ok(list)) => {
                let ours = |name: &str| name.starts_with('.') || top && OURS.iter().any(|o| o.eq_ignore_ascii_case(name));
                let items = list.into_iter().map(|f| Item { is_folder: f.entry.kind == Kind::Folder, name: f.entry.name });
                let items: Vec<Item> = items.filter(|i| if i.is_folder { !ours(&i.name) } else { !i.name.starts_with('.') && system.can_load(&i.name) }).collect();
                println!("folder {path}: {} for {}, read in {} ms, longest piece {} us", items.len(), system.name(), (begin - self.began) / 1000, self.longest.max(time::micros() - begin));
                self.folder.fill(items, &self.marked);
                true
            }
            // It isn't there any more, or never was: what is above it.
            Poll::Ready(Err(Fault::NotFound | Fault::NotAFolder)) if !top => {
                self.read(system, parent(&path).0.to_string(), String::new());
                true
            }
            Poll::Ready(Err(why)) => {
                println!("folder {path}: {why}");
                self.folder.fail();
                true
            }
        };
        self.longest = self.longest.max(time::micros() - begin);
        new
    }
}
