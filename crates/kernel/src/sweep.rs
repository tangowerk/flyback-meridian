//! Journals of hard disks take 8 MB each. Those whose image is gone make room when a new one is made.
//!
//! A file goes only if its contents say that it is a journal of ours and of which image, and the folder of that image can be read and doesn't have
//! it any more, nor does the list of games know it at another place. Whatever isn't sure stays.

use crate::{card::{Shelf, User}, play::whose, println};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_emu as emu;
use luneo_beam_games::{State, Stored};
use luneo_beam_home::{Fault, Kind};

const BLOCK: usize = 512;

#[derive(Default)]
pub struct Sweep {
    /// With their sizes, as soon as the folder is read.
    found: Option<Vec<(String, u64)>>,
    /// Of the last one: the number of its image, and where that was.
    image: Option<(u64, String)>,
    gone: bool,
}

/// What stands in a journal: the place of its image on the card, the size and the path.
pub fn note(found: &luneo_beam_files::Found, path: &str) -> String {
    format!("{} {} {path}", found.cluster, found.entry.size)
}

fn read(note: &str) -> Option<(Stored, &str)> {
    let mut parts = note.splitn(3, ' ');
    let stored = Stored::new(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    Some((stored, parts.next().filter(|p| p.starts_with('/'))?))
}

impl Sweep {
    /// Ready: that was all. `own` is the one that is to be made, `open` are those of open machines.
    pub fn poll(&mut self, folder: &str, own: &str, open: &[String], shelf: &mut Shelf) -> Poll<()> {
        // There is room for them on a disk, and what a journal says of its image is where that was on the card.
        if shelf.home().is_disk() {
            return Poll::Ready(());
        }
        let folder = format!("/SAVES/{}", folder.to_ascii_uppercase());
        let Some(found) = &mut self.found else {
            let list = ready!(shelf.tree(User::Guest, |t| t.list(&folder))).unwrap_or_default();
            let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
            let mut all: Vec<_> = list.into_iter().filter(|f| f.entry.kind != Kind::Folder && emu::has_ending(&f.entry.name, "LOG")).map(|f| (f.entry.name, f.entry.size)).collect();
            // Nothing new is made.
            if all.iter().any(|(name, _)| is(name, own)) {
                all.clear();
            }
            all.retain(|(name, _)| !open.iter().any(|o| is(o, name)));
            self.found = Some(all);
            return Poll::Pending;
        };
        let Some((name, size)) = found.last() else { return Poll::Ready(()) };
        let path = format!("{folder}/{name}");
        if self.gone {
            let done = ready!(shelf.tree(User::Guest, |t| t.remove(&path)));
            shelf.changed(&path);
            println!("{name}: its hard disk is gone, {}", done.map_or_else(|why| why.to_string(), |_| "removed".to_string()));
        } else if let Some((number, note)) = &self.image {
            let Some((stored, image)) = read(note) else { return self.next() };
            // One on a stick may only not be plugged in, and a server may be off.
            if crate::nas::outside(image).is_some() {
                return self.next();
            }
            let (folder, name) = image.rsplit_once('/').unwrap_or_default();
            let Ok(list) = ready!(shelf.tree(User::Guest, |t| t.list(if folder.is_empty() { "/" } else { folder }))) else { return self.next() };
            let library = shelf.library();
            let listed = library.state() != State::Ready || (0..library.len()).filter_map(|i| library.get(i)).any(|g| library.disks(g.id).any(|d| d.stored == stored));
            if !listed && !list.iter().any(|f| f.entry.name.eq_ignore_ascii_case(name) && whose(f, 0) == *number) {
                self.gone = true;
                return Poll::Pending;
            }
        } else {
            let mut first = [0; BLOCK];
            match ready!(shelf.tree(User::Guest, |t| t.read(&path, 0, &mut first))) {
                Ok(BLOCK) => {
                    if let Some((number, note)) = emu::journal_note(&first, *size) {
                        self.image = Some((number, note.to_string()));
                        return Poll::Pending;
                    }
                }
                Err(Fault::NoCard) => return Poll::Ready(()),
                _ => {}
            }
        }
        self.next()
    }

    fn next(&mut self) -> Poll<()> {
        self.found.iter_mut().for_each(|f| _ = f.pop());
        (self.image, self.gone) = (None, false);
        Poll::Pending
    }
}
