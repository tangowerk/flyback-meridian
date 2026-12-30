//! The apps that are files, for the `Shelf`: what there is on the card and in Beam's home, and which file of an app counts (crates/app, choice.rs).

use super::{SETTLED_US, Shelf, User};
use crate::{heap, println, sd, sticks, time};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_app::{ENDING, Error, HEAD, HELPERS, choice::{Choice, Chore, File, Parts, Place, Step, left_out, missing}};
use luneo_beam_emu::System;
use luneo_beam_home::{Answer, Entry, Kind};
use luneo_beam_storage::home::Home;

pub const FOLDER: &str = "/apps";
/// What the last update left out for lack of room.
pub const LEFT_OUT: &str = "/apps/left-out.txt";
/// More files of a folder aren't looked at.
const MOST: usize = 64;

/// What is known of the files.
pub struct Apps {
    choice: Choice,
    /// The same files as in the choice, in the same order.
    entries: Vec<Entry>,
    /// All of it is as it is there.
    known: bool,
    /// When something has changed, and whether somebody waits for what is there now.
    changed: u64,
    asked: bool,
    /// Which card that was.
    card: u32,
    step: Reads,
    /// What was found so far.
    new: Choice,
    new_entries: Vec<Entry>,
    /// This kernel stays: then what an update has brought gets its place.
    pub stays: bool,
    /// No update has brought anything since the start.
    first: bool,
    told: bool,
}

enum Reads {
    Folder(Place),
    /// The beginnings of these files, the last one first.
    Heads(Place, Vec<Entry>),
    LeftOut,
}

/// The file of an app that counts.
pub struct AppFile {
    pub path: String,
    pub fits: Result<u64, Error>,
    pub parts: Parts,
}

impl Default for Apps {
    fn default() -> Self {
        Self { choice: Choice::default(), entries: Vec::new(), known: false, changed: 0, asked: false, card: 0, step: Reads::Folder(Place::Card), new: Choice::default(), new_entries: Vec::new(), stays: false, first: true, told: false }
    }
}

impl Apps {
    /// As far as is known.
    pub(super) fn has(&self, app: &str) -> bool {
        self.choice.of(app).is_some()
    }

    pub(super) fn forget(&mut self) {
        (self.known, self.step, self.new) = (false, Reads::Folder(Place::Card), Choice::default());
        self.new_entries.clear();
        self.changed = time::micros();
    }
}

/// The name in the head of the file, if this Beam knows what belongs into it.
fn name(app: &str) -> Option<String> {
    let helper = || HELPERS.iter().find(|h| h.eq_ignore_ascii_case(app)).map(|h| h.to_uppercase());
    system(app).map(|s| s.about().name.to_string()).or_else(helper)
}

/// The system that a file of this name in `FOLDER` is for.
pub(super) fn system(app: &str) -> Option<System> {
    System::ALL.iter().copied().find(|s| s.folder().eq_ignore_ascii_case(app))
}

impl Shelf {
    /// Whether the path, one that `resolve` has given, is in one of the folders with apps.
    pub(super) fn has_apps(&self, path: &str) -> bool {
        let rest = sticks::split(path).map_or(Some(path), |(name, rest)| self.home.is_on(name).then_some(rest));
        rest.and_then(|r| r.trim_start_matches('/').split('/').next()).is_some_and(|f| f.eq_ignore_ascii_case(FOLDER.trim_start_matches('/')))
    }

    fn apps_folder(&self, place: Place) -> Option<String> {
        match (place, &self.home) {
            (Place::Card, _) => Some(FOLDER.to_string()),
            (Place::Home, Home::Here(_, _, name)) => Some(format!("/{}/{name}{FOLDER}", sticks::USB)),
            _ => None,
        }
    }

    /// Reads what there is, a piece in every turn.
    pub(super) fn poll_apps(&mut self) {
        if !self.home.is_known() {
            return;
        }
        if self.apps.card != sd::cards() {
            self.apps.forget();
            self.apps.card = sd::cards();
        }
        if self.apps.known && self.apps.stays && let Some(chore) = self.apps.choice.chore(self.apps.first) {
            return self.do_chore(chore);
        }
        // A test can change it.
        let only_small = heap::large().is_empty();
        self.apps.choice.only_small = only_small;
        // Whoever copies a file changes something again and again.
        if self.apps.known || !self.apps.asked && self.apps.told && time::micros() < self.apps.changed + SETTLED_US {
            return;
        }
        let step = core::mem::replace(&mut self.apps.step, Reads::LeftOut);
        if let Poll::Ready(next) = self.read_apps(step) {
            match next {
                Some(next) => self.apps.step = next,
                None => {
                    self.apps.choice = Choice { only_small, ..core::mem::take(&mut self.apps.new) };
                    self.apps.entries = core::mem::take(&mut self.apps.new_entries);
                    (self.apps.known, self.apps.asked, self.apps.step) = (true, false, Reads::Folder(Place::Card));
                    if !core::mem::replace(&mut self.apps.told, true) {
                        self.remarks().into_iter().for_each(|r| self.sticks.tell(r));
                        self.missing().inspect(|r| println!("apps: {r}"));
                    }
                }
            }
        }
    }

    /// On the card. What can't be done is tried again with the next start.
    fn do_chore(&mut self, chore: Chore) {
        let path = |name: &str| format!("{FOLDER}/{name}");
        let done = match &chore {
            Chore::Replace(from, to) => self.tree(User::Apps, |t| t.replace(&path(from), &path(to))),
            Chore::Remove(name) => self.tree(User::Apps, |t| t.remove(&path(name))),
        };
        let Poll::Ready(done) = done else { return };
        println!("apps: {chore:?}{}", done.as_ref().err().map_or(String::new(), |why| format!(": {why}")));
        self.apps.stays = done.is_ok();
        self.changed(FOLDER);
    }

    /// An update has brought something.
    pub(super) fn apps_came(&mut self) {
        self.apps.first = false;
        self.changed(FOLDER);
    }

    /// What updates have left out.
    pub(super) fn left_out(&mut self) -> Answer<Vec<(String, u64)>> {
        ready!(self.app(""))?;
        Poll::Ready(Ok(self.apps.choice.left_out.clone()))
    }

    /// The apps that have a file on the card.
    pub fn card_apps(&mut self) -> Answer<Vec<String>> {
        ready!(self.app(""))?;
        let on_card = |f: &&File| f.place == Place::Card;
        Poll::Ready(Ok(self.apps.choice.files.iter().filter(on_card).filter_map(|f| Step::of(&f.name)).filter(|(_, step)| *step == Step::Now).map(|(app, _)| app.to_ascii_lowercase()).collect()))
    }

    /// The next step; `None`: that was all. While it is pending the step is back in its place.
    fn read_apps(&mut self, step: Reads) -> Poll<Option<Reads>> {
        Poll::Ready(Some(match step {
            Reads::Folder(place) => {
                let list = match self.apps_folder(place).map(|f| self.list(User::Apps, &f)) {
                    Some(Poll::Pending) => {
                        self.apps.step = Reads::Folder(place);
                        return Poll::Pending;
                    }
                    Some(Poll::Ready(Ok(list))) => list,
                    // No such folder, or no card.
                    _ => Vec::new(),
                };
                let files = list.into_iter().map(|f| f.entry).filter(|e| e.kind != Kind::Folder && Step::of(&e.name).is_some());
                Reads::Heads(place, files.take(MOST).collect())
            }
            Reads::Heads(place, mut files) => {
                let Some(entry) = files.pop() else {
                    return Poll::Ready(Some(if place == Place::Card { Reads::Folder(Place::Home) } else { Reads::LeftOut }));
                };
                let name = &entry.name;
                let mut head = [0; HEAD];
                let path = format!("{}/{name}", self.apps_folder(place).unwrap_or_default());
                let read = match self.at(User::Apps, &path, |t, p| t.read(p, 0, &mut head)) {
                    Poll::Pending => {
                        files.push(entry);
                        self.apps.step = Reads::Heads(place, files);
                        return Poll::Pending;
                    }
                    Poll::Ready(read) => read.unwrap_or(0),
                };
                let app = Step::of(name).and_then(|(app, _)| self::name(app));
                self.apps.new.files.push(File::new(name, place, entry.size, &head[..read], app.as_deref()));
                self.apps.new_entries.push(entry);
                Reads::Heads(place, files)
            }
            Reads::LeftOut => {
                let mut text = [0; 512];
                let read = ready!(self.at(User::Apps, LEFT_OUT, |t, p| t.read(p, 0, &mut text)));
                self.apps.new.left_out = left_out(&text[..read.unwrap_or(0)]);
                return Poll::Ready(None);
            }
        }))
    }

    /// The file that counts for the app with this folder. `None`: there is none.
    pub fn app(&mut self, app: &str) -> Answer<Option<AppFile>> {
        self.apps.asked = true;
        if !self.apps.known {
            return Poll::Pending;
        }
        self.apps.asked = false;
        let file = self.apps.choice.of(app);
        Poll::Ready(Ok(file.and_then(|f| Some(AppFile { path: format!("{}/{}", self.apps_folder(f.place)?, f.name), fits: self.apps.choice.fits(f), parts: f.parts }))))
    }

    /// For each app that has a file the one that counts, as it is called in `FOLDER`.
    pub fn apps(&mut self) -> Answer<Vec<Entry>> {
        ready!(self.app(""))?;
        let Apps { choice, entries, .. } = &self.apps;
        let entry = |app: String| {
            let file = choice.of(&app)?;
            let at = choice.files.iter().position(|f| core::ptr::eq(f, file))?;
            Some(Entry { name: format!("{app}.{ENDING}"), ..entries.get(at)?.clone() })
        };
        Poll::Ready(Ok(choice.apps().into_iter().filter_map(entry).collect()))
    }

    /// What people should know of the app's files.
    pub fn remark(&self, app: &str) -> Option<String> {
        name(app)?;
        let system = system(app);
        if system.is_some_and(|s| s.is_extra()) && self.apps.choice.of(app).is_none() {
            return Some(format!("{app}.{ENDING} is missing: it is in a .zip beside the release. Copy it into /apps"));
        }
        self.apps.choice.remark(app, system.is_some_and(|s| s.is_built_in()))
    }

    /// The apps that run only from a file and have none.
    pub fn missing(&self) -> Option<String> {
        let there = self.apps.choice.apps();
        let mut all: Vec<&str> = System::ALL.iter().filter(|s| !s.is_built_in() && !s.is_extra()).map(|s| s.folder()).chain(HELPERS).filter(|a| !there.iter().any(|t| t == a)).collect();
        all.sort();
        (!all.is_empty()).then(|| missing(&all))
    }

    pub fn remarks(&self) -> Vec<String> {
        self.apps.choice.apps().iter().filter_map(|a| self.remark(a)).collect()
    }
}
