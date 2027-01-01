//! Files that apps hand over (`Wish::Give`): from the app to the shell, which asks a person, and the answer back, wherever the app is by then.
//!
//! An app may lie about all of it. So nothing happens without a yes; one file at a time, of all apps together; the file is one in its own folder, and stays as
//! it is while somebody is asked; and whoever got a no is quiet for a while, also if it is started anew.

use super::{Asking, Play, Stage, files};
use crate::{card::{Shelf, User}, println, time};
use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_app::reach::{self, Reach};
use core::task::{Poll, ready};
use flyback_emu::{self as emu, System, Told, Wish};
use flyback_home::{Gift, Given, Kind, Waiting};

/// After a no.
const CALM_US: u64 = 10_000_000;
/// No disk of ours takes more in one file.
const LARGEST: u64 = u32::MAX as u64;
/// So long an app that is in front again waits for an answer that somebody has to give in the shell.
const PATIENCE_US: u64 = if cfg!(feature = "test-keys") { 15_000_000 } else { 180_000_000 };

struct Open {
    id: u32,
    system: System,
    file: String,
    waiting: Waiting,
    /// How long it was in front since then, as of when.
    waited: u64,
    looked: u64,
}

#[derive(Default)]
pub(super) struct Gifts {
    open: Option<Open>,
    /// For the shell.
    news: Option<Gift>,
    /// What became of them, for apps that haven't heard it yet.
    ends: Vec<(u32, Told)>,
    calm: Vec<(System, u64)>,
    /// This one may be in front again.
    back: Option<u32>,
}

impl Gifts {
    /// `front`: it runs, and everybody sees it.
    fn poll(&mut self, front: Option<u32>, is_open: impl Fn(u32) -> bool) {
        let Some(open) = &mut self.open else { return };
        let now = time::micros();
        let past = now.saturating_sub(core::mem::replace(&mut open.looked, now));
        open.waited += if front == Some(open.id) { past } else { 0 };
        let late = || (open.waited > PATIENCE_US).then(|| Given::No("nobody has answered".to_string()));
        let Some(given) = open.waiting.poll().or_else(late) else { return };
        let Some(open) = self.open.take() else { return };
        self.news = None;
        // Who is in front already isn't brought there, or the next way to the shell would end in the app.
        let back = Some(open.id).filter(|id| front != Some(*id));
        let told = match given {
            Given::Kept { path, started } => {
                println!("{} is {path} now{}", open.file, if started { ", and started" } else { "" });
                if !started {
                    self.back = back;
                }
                Told::Given { path, started }
            }
            Given::No(why) => {
                println!("{} stays where it is: {why}", open.file);
                let now = time::micros();
                self.calm.retain(|(system, until)| *system != open.system && *until > now);
                self.calm.push((open.system, now + CALM_US));
                self.back = back;
                Told::Failed(why)
            }
        };
        self.ends.retain(|(id, _)| *id != open.id && is_open(*id));
        if is_open(open.id) {
            self.ends.push((open.id, told));
        }
    }

    fn end_of(&mut self, id: u32) -> Option<Told> {
        self.ends.iter().position(|e| e.0 == id).map(|at| self.ends.remove(at).1)
    }

    /// Whether a file of this app is being handed over: until that is done nothing in its folder changes.
    pub fn holds(&self, system: System) -> bool {
        self.open.as_ref().is_some_and(|o| o.system == system)
    }
}

impl Play {
    pub(super) fn poll_gifts(&mut self) {
        let Self { gifts, parked, id, stage, frozen, .. } = self;
        let is_here = !matches!(stage, Stage::Idle);
        let front = Some(*id).filter(|_| is_here && !*frozen);
        gifts.poll(front, |one| is_here && *id == one || parked.iter().any(|p| p.id == one));
    }

    /// For the shell, once.
    pub fn take_gift(&mut self) -> Option<Gift> {
        self.gifts.news.take()
    }

    /// An app whose file is done with, if it still stands still right behind the shell.
    pub fn take_giver(&mut self) -> Option<u32> {
        self.gifts.back.take().filter(|id| self.frozen && self.runs() && self.id == *id)
    }

    /// `Wish::Give` of the app in front.
    pub(super) fn hand_over(&mut self, shelf: &mut Shelf) -> Poll<Told> {
        let no = |why: &str| Poll::Ready(Told::Failed(why.to_string()));
        let Some(Asking { wish: Wish::Give { file, from }, .. }) = &self.asking else { return Poll::Pending };
        if let Some(told) = self.gifts.end_of(self.id) {
            return Poll::Ready(told);
        }
        if let Some(open) = &self.gifts.open {
            return if open.id == self.id && open.file == *file { Poll::Pending } else { no("another file is still being handed over") };
        }
        // Somebody is elsewhere: it isn't its turn.
        if self.frozen {
            return Poll::Pending;
        }
        if !self.system.other().is_some_and(|o| o.uses.give) {
            return no("app.txt doesn't say \"uses: give\"");
        }
        let now = time::micros();
        if let Some((_, until)) = self.gifts.calm.iter().find(|(system, until)| *system == self.system && *until > now) {
            return Poll::Ready(Told::Failed(format!("the last one wasn't wanted: wait {} s", (until - now).div_ceil(1_000_000))));
        }
        let path = match Reach::of(file) {
            Some(Reach::Own(path)) if !path.is_empty() => format!("{}/{path}", files::folder(self.system, &self.memory.caller)),
            _ => return no("only files of its own folder can be handed over"),
        };
        // A short name may stand for something else.
        if reach::is_short(&path) {
            return no("no such file");
        }
        let entry = match ready!(shelf.find(User::Guest, &path)) {
            Ok(found) => found.entry,
            Err(why) => return Poll::Ready(Told::Failed(why.to_string())),
        };
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        match entry.size {
            _ if entry.kind != Kind::File || !entry.name.eq_ignore_ascii_case(name) => return no("no such file"),
            0 => return no("it is empty"),
            size if size > LARGEST => return no("it is too large"),
            _ => {}
        }
        // It stands in a sentence of ours, in quotes.
        let from: String = from.chars().filter(|c| !c.is_control() && *c != '"').take(emu::MOST_FROM).collect();
        let (gift, waiting) = Gift::new(self.memory.caller.title.clone(), format!("{folder}/{}", entry.name), from.trim().to_string());
        println!("{} hands over {}", gift.title, gift.path);
        self.gifts.open = Some(Open { id: self.id, system: self.system, file: file.clone(), waiting, waited: 0, looked: now });
        self.gifts.news = Some(gift);
        Poll::Pending
    }

    /// For one that has asked before its state was written to the card, and doesn't wait for it any more.
    pub(super) fn say_given(&mut self) {
        let waits = |wish: &Wish| matches!(wish, Wish::Give { .. });
        if self.asking.as_ref().is_some_and(|a| waits(&a.wish)) || self.frozen {
            return;
        }
        if let Some(bench) = self.bench.as_mut().filter(|b| b.whole && b.told.is_none() && !b.wish.as_ref().is_some_and(waits))
            && let Some(told @ Told::Given { .. }) = self.gifts.end_of(self.id)
        {
            bench.told = Some(told);
        }
    }
}
