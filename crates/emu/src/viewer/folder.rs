//! The files of the folder, and the pictures that were read from them: the one that is looked at, and the next one before anybody asks for it.

use alloc::{boxed::Box, format, string::{String, ToString}, sync::Arc, vec::Vec};

use luneo_beam_pictures::{Decoder, Goal, Picture};

use crate::{MOST, System, Told, Wish};

/// Bytes for all pictures and the file that is being read. The screen's own come to it, and the whole guest has 32 MB.
const ROOM: usize = 25 << 20;
/// What reading a picture needs at least.
const LEAST: usize = 6 << 20;
/// A larger file has no room.
const LARGEST: u64 = 12 << 20;

#[derive(Clone)]
pub struct Kept {
    pub name: String,
    pub what: Result<Arc<Picture>, String>,
    /// There is no more of it to be had.
    pub fine: bool,
}

impl Kept {
    fn bytes(&self) -> usize {
        self.what.as_ref().map_or(0, |p| p.pixels.len() * 3)
    }
}

enum Work {
    Read(Vec<u8>, u64),
    Decode(Box<Decoder>),
}

struct Load {
    name: String,
    fine: bool,
    work: Work,
}

#[derive(Clone, PartialEq)]
enum Asked {
    Names,
    Read(String, usize),
}

#[derive(Default)]
pub struct Folder {
    /// In the order in which they were told. `None`: nobody has told them yet.
    names: Option<Arc<Vec<(String, u64)>>>,
    kept: Vec<Kept>,
    load: Option<Load>,
    asked: Option<Asked>,
    /// A file was taken apart in this picture of the screen: enough work for it.
    begun: bool,
}

impl Folder {
    /// With the file it was started with, which is there already.
    pub fn new(name: &str, data: &[u8]) -> Result<Self, String> {
        let decoder = Decoder::new(Arc::new(data.to_vec()), Goal::Screen, ROOM.saturating_sub(data.len()))?;
        Ok(Self { names: None, load: Some(Load { name: name.into(), fine: false, work: Work::Decode(Box::new(decoder)) }), ..Self::default() })
    }

    /// Another one that waits for nothing. What isn't read yet it reads itself: work that is half done weighs a lot.
    pub fn copy(&self) -> Self {
        Self { names: self.names.clone(), kept: self.kept.clone(), ..Self::default() }
    }

    /// Nobody answers what was asked before.
    pub fn ask_again(&mut self) {
        self.asked = None;
    }

    pub fn get(&self, name: &str) -> Option<&Kept> {
        self.kept.iter().find(|k| k.name == name)
    }

    pub fn count(&self) -> usize {
        self.names.as_ref().map_or(1, |n| n.len())
    }

    /// From 1.
    pub fn number(&self, name: &str) -> usize {
        self.names.as_ref().and_then(|n| n.iter().position(|n| n.0 == name)).map_or(1, |i| i + 1)
    }

    /// As it is written in the folder.
    pub fn find(&self, name: &str) -> Option<&str> {
        self.names.as_ref()?.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.0.as_str())
    }

    /// The one before or behind it, round in a circle.
    pub fn beside(&self, name: &str, forward: bool) -> Option<&str> {
        let names = self.names.as_ref()?;
        let at = names.iter().position(|n| n.0 == name);
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % names.len(),
            (Some(at), false) => (at + names.len() - 1) % names.len(),
            (None, _) => 0,
        };
        names.get(next).map(|n| n.0.as_str()).filter(|n| *n != name)
    }

    /// Some of the work for the first of these that isn't there: names, and whether all of its pixels are wanted. The others may go if there is no room.
    pub fn work(&mut self, wanted: &[(&str, bool)], steps: usize) {
        let missing = wanted.iter().find(|(name, fine)| !self.get(name).is_some_and(|k| k.fine || !fine || k.what.is_err()));
        let Some(&(name, fine)) = missing else {
            self.load = None;
            return;
        };
        if self.load.as_ref().is_none_or(|l| l.name != name || l.fine != fine) {
            // Until the names are there nobody knows its size.
            self.load = None;
            let Some(names) = &self.names else { return };
            match names.iter().find(|n| n.0 == name).map(|n| n.1) {
                None => return self.done(name, fine, Err("the file isn't there any more".to_string())),
                Some(size) if size > LARGEST => {
                    return self.done(name, fine, Err(format!("{} MB: only files up to {} MB fit", size.div_ceil(1 << 20), LARGEST >> 20)));
                }
                Some(size) => {
                    let needed = size as usize + LEAST;
                    self.make_room(wanted, ROOM - needed);
                    // Then it has to wait until it is its turn.
                    if self.used() + needed > ROOM && name != wanted[0].0 {
                        return;
                    }
                    self.load = Some(Load { name: name.into(), fine, work: Work::Read(Vec::with_capacity(size as usize), size) });
                }
            }
        }
        let steps = if core::mem::take(&mut self.begun) { 0 } else { steps };
        for _ in 0..steps {
            let Some(Load { work: Work::Decode(decoder), .. }) = &mut self.load else { return };
            if decoder.step() {
                let Some(Load { work: Work::Decode(decoder), .. }) = self.load.take() else { return };
                return self.done(name, fine, decoder.finish().map(Arc::new).map_err(|e| e.to_string()));
            }
        }
    }

    /// Whether the work for this one is only computation.
    pub fn is_decoding(&self, wanted: &str) -> bool {
        matches!(&self.load, Some(Load { name, work: Work::Decode(_), .. }) if name == wanted)
    }

    fn used(&self) -> usize {
        self.kept.iter().map(Kept::bytes).sum()
    }

    /// Those that nobody wants go first, the first one never.
    fn make_room(&mut self, wanted: &[(&str, bool)], most: usize) {
        while self.used() > most || self.kept.len() > 3 {
            let rank = |k: &Kept| wanted.iter().position(|w| w.0 == k.name).unwrap_or(usize::MAX);
            // The one that has been here longest.
            let mut last = None;
            for (i, k) in self.kept.iter().enumerate() {
                if last.is_none_or(|(_, r)| rank(k) > r) {
                    last = Some((i, rank(k)));
                }
            }
            match last {
                Some((i, rank)) if rank > 0 => _ = self.kept.remove(i),
                _ => return,
            }
        }
    }

    fn done(&mut self, name: &str, fine: bool, what: Result<Arc<Picture>, String>) {
        let fine = fine || what.as_ref().is_ok_and(|p| p.width >= p.head.width);
        // What was good enough before is better than nothing.
        match self.kept.iter_mut().find(|k| k.name == name) {
            Some(kept) => {
                kept.fine = true;
                if what.as_ref().is_ok_and(|new| kept.what.as_ref().is_ok_and(|old| new.width > old.width)) {
                    kept.what = what;
                }
            }
            None => self.kept.push(Kept { name: name.into(), what, fine }),
        }
    }

    /// The whole file is there.
    fn begin(&mut self) {
        let left = ROOM.saturating_sub(self.used());
        let Some(load) = &mut self.load else { return };
        let Work::Read(data, size) = &mut load.work else { return };
        if (data.len() as u64) < *size {
            return;
        }
        let data = core::mem::take(data);
        self.begun = true;
        let room = left.saturating_sub(data.len());
        match Decoder::new(Arc::new(data), if load.fine { Goal::Fine } else { Goal::Screen }, room) {
            Ok(decoder) => load.work = Work::Decode(Box::new(decoder)),
            Err(why) => self.failed(why),
        }
    }

    fn failed(&mut self, why: &str) {
        if let Some(load) = self.load.take() {
            self.done(&load.name, load.fine, Err(why.to_string()));
        }
    }

    pub fn wants(&mut self) -> Option<Wish> {
        if self.asked.is_some() {
            return None;
        }
        if self.names.is_none() {
            self.asked = Some(Asked::Names);
            return Some(Wish::Names);
        }
        let Some(Load { name, work: Work::Read(data, size), .. }) = &self.load else { return None };
        let (from, len) = (data.len(), (*size as usize - data.len()).min(MOST));
        self.asked = Some(Asked::Read(name.clone(), from));
        Some(Wish::Read { file: name.clone(), from: from as u64, len })
    }

    /// `first`: the file it was started with, which is there whatever the card says.
    pub fn told(&mut self, answer: &Told, first: &str) {
        match (self.asked.take(), answer) {
            (Some(Asked::Names), answer) => {
                let mut names = if let Told::Names(names) = answer { names.clone() } else { Vec::new() };
                names.retain(|n| System::Viewer.can_load(&n.0));
                if names.is_empty() {
                    names.push((first.into(), 0));
                }
                self.names = Some(Arc::new(names));
            }
            (Some(Asked::Read(name, from)), answer) => {
                let Some(Load { name: loading, work: Work::Read(data, size), .. }) = &mut self.load else { return };
                // Meanwhile somebody may have gone on.
                if *loading != name || data.len() != from {
                    return;
                }
                match answer {
                    Told::Read(more) => {
                        data.extend_from_slice(&more[..more.len().min(*size as usize - from)]);
                        if more.is_empty() {
                            *size = from as u64;
                        }
                        self.begin();
                    }
                    Told::Failed(why) => self.failed(why),
                    _ => {}
                }
            }
            (None, _) => {}
        }
    }
}
