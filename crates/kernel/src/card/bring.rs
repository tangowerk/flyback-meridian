//! An app that an update brings: from the package onto the card, whole or not at all, while everything goes on.

use super::{Shelf, User, apps::{FOLDER, LEFT_OUT}};
use crate::println;
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::{Poll, ready};
use flyback_package::{App, Head, choice::{Step as Kept, left_out_text}};
use flyback_home::{Answer, Fault};
use sha2::{Digest, Sha256};

/// So much stays free on the card: states and settings are written there, too.
const LEAVES: u64 = 4 << 20;
const PIECE: usize = 16 << 10;

enum Step {
    // One question to the card each: a second one would begin anew in every turn.
    Room,
    /// So much is free, which is too little.
    Full(u64),
    /// With what is to be noted, if there is no room.
    Folder(Option<(Vec<u8>, String)>),
    Write,
    Settle,
    /// Is it what was written?
    Check,
    /// It is Flyback's own from now on.
    Trust(u8),
    Replace,
    /// The card has no room for it: that is noted for `ls /apps`, and then this is the answer.
    Note(Vec<u8>, String),
    Store(Result<String, String>),
}

pub struct Bring {
    /// `neogeo`
    app: String,
    build: u64,
    keep: Kept,
    step: Step,
    at: usize,
    /// Of its program, as far as it was checked: by its sum an app is known as Flyback's own.
    sum: Sha256,
    program: (String, usize),
}

impl Bring {
    /// `file`: all of it. One for another Flyback waits for the kernel that comes after it.
    pub fn new(app: &str, build: u64, file: &[u8]) -> Result<Self, String> {
        let keep = match App::read(file) {
            Ok(a) if a.parts.name.eq_ignore_ascii_case(app) || super::apps::system(app).is_some_and(|s| s.about().name.eq_ignore_ascii_case(a.parts.name)) => Kept::Now,
            Ok(_) => return Err(format!("{app}.app has another app in it")),
            Err(flyback_package::Error::Contract(_) | flyback_package::Error::Needs(_)) => Kept::Next,
            Err(why) => return Err(format!("{app}.app: {why}")),
        };
        // Of one for another contract nobody knows here what is in it: the kernel that it is for does.
        let program = Head::read(file).map(|h| (h.name.to_string(), h.size)).unwrap_or_default();
        Ok(Self { app: app.to_string(), build, keep, step: Step::Room, at: 0, sum: Sha256::new(), program })
    }

    fn path(&self, ending: &str) -> String {
        format!("{FOLDER}/{}.{ending}", self.app)
    }

    /// What was left out before, and now this one.
    fn note(&self, shelf: &mut Shelf) -> Answer<Vec<u8>> {
        let mut all = ready!(shelf.left_out())?;
        all.retain(|(a, _)| !a.eq_ignore_ascii_case(&self.app));
        all.push((self.app.clone(), self.build));
        Poll::Ready(Ok(left_out_text(&all).into_bytes()))
    }

    /// Call in every turn, with the same file. What the sender is told.
    pub fn poll(&mut self, shelf: &mut Shelf, file: &[u8]) -> Poll<Result<String, String>> {
        let fault = |why: Fault| format!("could not write to the card: {why}");
        let new = self.path("new");
        let need = file.len() as u64 + LEAVES;
        self.step = match &mut self.step {
            Step::Room => {
                let free = match ready!(shelf.free(User::Update)) {
                    Ok(room) => room.free,
                    Err(why) => return Poll::Ready(Err(fault(why))),
                };
                if free < need { Step::Full(free) } else { Step::Folder(None) }
            }
            Step::Full(free) => {
                let why = format!("no room for {}.app: the card has {} KB free, it needs {} KB", self.app, *free >> 10, need >> 10);
                match ready!(self.note(shelf)) {
                    Ok(text) => Step::Folder(Some((text, why))),
                    Err(why) => return Poll::Ready(Err(fault(why))),
                }
            }
            Step::Folder(note) => match ready!(shelf.tree(User::Update, |t| t.make_folder(FOLDER))) {
                Ok(()) | Err(Fault::Exists) => note.take().map_or(Step::Write, |(text, why)| Step::Note(text, why)),
                Err(why) => return Poll::Ready(Err(fault(why))),
            },
            Step::Write => {
                let piece = &file[self.at..file.len().min(self.at + PIECE)];
                let at = self.at as u64;
                match ready!(shelf.tree(User::Update, |t| t.write(&new, at, piece))) {
                    Ok(()) => self.at += piece.len(),
                    Err(why) => return Poll::Ready(Err(fault(why))),
                }
                if self.at < file.len() {
                    return Poll::Pending;
                }
                self.at = 0;
                Step::Settle
            }
            Step::Settle => match ready!(shelf.settled(User::Update, &new)) {
                Ok(()) => Step::Check,
                Err(why) => return Poll::Ready(Err(fault(why))),
            },
            Step::Check => {
                let mut data = vec![0; PIECE];
                let at = self.at as u64;
                let n = match ready!(shelf.tree(User::Update, |t| t.read(&new, at, &mut data))) {
                    Ok(n) => n,
                    Err(why) => return Poll::Ready(Err(fault(why))),
                };
                if n == 0 && self.at != file.len() || file.get(self.at..self.at + n) != Some(&data[..n]) {
                    return Poll::Ready(Err("the card didn't keep what was written".to_string()));
                }
                self.sum.update(&data[..n.min(self.program.1.saturating_sub(self.at))]);
                self.at += n;
                if n > 0 {
                    return Poll::Pending;
                }
                Step::Trust(0)
            }
            Step::Trust(step) => {
                if self.program.1 > 0
                    && let Err(why) = ready!(shelf.note_ours(step, &self.program.0, &self.sum.clone().finalize().into()))
                {
                    return Poll::Ready(Err(fault(why)));
                }
                Step::Replace
            }
            Step::Replace => {
                let to = self.path(self.keep.ending());
                if let Err(why) = ready!(shelf.tree(User::Update, |t| t.replace(&new, &to))) {
                    return Poll::Ready(Err(fault(why)));
                }
                println!("{to}: build {}, {} bytes", self.build, file.len());
                shelf.apps_came();
                let said = format!("{}.app is on the card{}", self.app, if self.keep == Kept::Next { ", for the kernel that comes next" } else { "" });
                Step::Store(Ok(said))
            }
            Step::Note(text, why) => {
                if let Err(why) = ready!(shelf.tree(User::Update, |t| t.write(LEFT_OUT, 0, text))) {
                    println!("{LEFT_OUT}: {why}");
                }
                shelf.apps_came();
                Step::Store(Err(core::mem::take(why)))
            }
            Step::Store(said) => {
                let stored = ready!(shelf.settled(User::Update, FOLDER));
                return Poll::Ready(stored.map_err(fault).and_then(|()| said.clone()));
            }
        };
        Poll::Pending
    }
}
