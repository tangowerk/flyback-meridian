//! The apps that are files, for the `Shelf`: what there is on the card and in Flyback's home, and which file of an app counts (crates/app, choice.rs).

use super::{SETTLED_US, Shelf, User};
use crate::{heap, println, sd, sticks, time};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::{Poll, ready};
use flyback_package::{ABOUT, ENDING, Error, HEAD, HELPERS, about, trust::{self, Noted, Sum}, choice::{Choice, Chore, File, Parts, Place, Step, had, had_text, left_out, missing}};
use flyback_emu::{System, others::{self, Why}};
use flyback_home::{Answer, Entry, Kind, places::{APART, PROGRAMS, SYSTEM}};
use flyback_storage::home::Home;

pub const FOLDER: &str = "/apps";
/// What the last update left out for lack of room.
pub const LEFT_OUT: &str = "/apps/left-out.txt";
/// Those that were built with this kernel.
static BUILT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/programs.bin"));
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
    /// How often it was read what there is.
    pub times: u32,
    /// `PROGRAMS`, if it was read.
    noted: Option<Noted>,
    left: Left,
    told_left: bool,
}

/// What is known of the apps that were once in the kernel (`System::has_left`).
#[derive(Default)]
enum Left {
    #[default]
    Unknown,
    /// All there, and to be noted once this kernel stays.
    There,
    Noted,
    /// Not all, and what to say.
    Lost(String),
}

enum Reads {
    Folder(Place),
    /// The beginnings of these files, the last one first.
    Heads(Place, Vec<Entry>),
    /// What the last file says about itself.
    Says(Place, Vec<Entry>),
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
        Self { choice: Choice::default(), entries: Vec::new(), known: false, changed: 0, asked: false, card: 0, step: Reads::Folder(Place::Card), new: Choice::default(), new_entries: Vec::new(), stays: false, first: true, told: false, times: 0, noted: None, left: Left::Unknown, told_left: false }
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
        (self.noted, self.left) = (None, Left::Unknown);
        self.changed = time::micros();
    }
}

/// The name in the head of the file, if it is one of Flyback's own.
fn name(app: &str) -> Option<String> {
    let helper = || HELPERS.iter().find(|h| h.eq_ignore_ascii_case(app)).map(|h| h.to_uppercase());
    system(app).filter(|s| !s.is_other()).map(|s| s.about().name.to_string()).or_else(helper)
}

/// What an app of others says about itself, for the lists.
fn learn(text: &str) -> Result<(), Error> {
    others::learn(text).map(|_| ()).map_err(|why| match why {
        Why::Unclear => Error::Damaged,
        Why::Newer => Error::Needs(ABOUT),
        Why::Taken => Error::Taken,
        Why::Full => Error::Many,
    })
}

/// The apps that were in the kernel once.
fn left() -> impl Iterator<Item = &'static str> {
    System::ALL.iter().filter(|s| s.has_left()).map(|s| s.folder())
}

/// The system that a file of this name in `FOLDER` is for.
pub(super) fn system(app: &str) -> Option<System> {
    System::of_folder(app)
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
        if self.apps.known {
            self.look_for_left();
        }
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
                    self.apps.choice.introduce(|app| name(app).is_some(), learn);
                    self.apps.times += 1;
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

    /// Flyback's own apps that have a file on the card.
    pub fn card_apps(&mut self) -> Answer<Vec<String>> {
        ready!(self.app(""))?;
        let on_card = |f: &&File| f.place == Place::Card;
        Poll::Ready(Ok(self.apps.choice.files.iter().filter(on_card).filter_map(|f| Step::of(&f.name)).filter(|(_, step)| *step == Step::Now).map(|(app, _)| app.to_ascii_lowercase()).filter(|app| name(app).is_some()).collect()))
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
                let app = Step::of(name).map(|(app, _)| self::name(app).unwrap_or(app.to_string()));
                let file = File::new(name, place, entry.size, &head[..read], app.as_deref());
                let says = file.parts.about.1 > 0;
                self.apps.new.files.push(file);
                self.apps.new_entries.push(entry);
                if says { Reads::Says(place, files) } else { Reads::Heads(place, files) }
            }
            Reads::Says(place, files) => {
                let Some(file) = self.apps.new.files.last() else { return Poll::Ready(Some(Reads::Heads(place, files))) };
                let (path, (at, len)) = (format!("{}/{}", self.apps_folder(place).unwrap_or_default(), file.name), file.parts.about);
                let mut text = vec![0; len.min(about::MOST)];
                let read = match self.at(User::Apps, &path, |t, p| t.read(p, at as u64, &mut text)) {
                    Poll::Pending => {
                        self.apps.step = Reads::Says(place, files);
                        return Poll::Pending;
                    }
                    Poll::Ready(read) => read.unwrap_or(0),
                };
                if let Some(file) = self.apps.new.files.last_mut() {
                    match String::from_utf8(text) {
                        Ok(text) if read == len => file.about = text,
                        _ => file.fits = Err(Error::Damaged),
                    }
                }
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
        if name(app).is_none() {
            // An update can't bring it.
            self.apps.choice.of(app)?;
            return self.apps.choice.remark(app);
        }
        if system(app).is_some_and(|s| s.is_extra()) && self.apps.choice.of(app).is_none() {
            return Some(format!("{app}.{ENDING} is missing: it is in a .zip beside the release. Copy it into /apps"));
        }
        self.apps.choice.remark(app)
    }

    /// Whether this program is Flyback's own: one that was built with this kernel, or that a signed update has brought.
    pub fn is_ours(&mut self, name: &str, sum: &Sum) -> Poll<bool> {
        Poll::Ready(trust::knows(BUILT, name, sum) || ready!(self.noted()).has(name, sum))
    }

    fn noted(&mut self) -> Poll<Noted> {
        if self.apps.noted.is_none() {
            let mut text = vec![0; trust::MOST_TEXT];
            let read = ready!(self.tree(User::Apps, |t| t.read(PROGRAMS, 0, &mut text)));
            self.apps.noted = Some(Noted::read(&text[..read.unwrap_or(0)]));
        }
        Poll::Ready(self.apps.noted.clone().unwrap_or_default())
    }

    /// Notes one that a signed update brings, before it gets its place. In every turn, with a step that begins as 0; whoever is interrupted begins anew.
    pub(super) fn note_ours(&mut self, step: &mut u8, name: &str, sum: &Sum) -> Answer<()> {
        let mut noted = ready!(self.noted());
        let new = format!("{PROGRAMS}.new");
        match step {
            _ if *step < 2 && (noted.has(name, sum) || trust::knows(BUILT, name, sum)) => return Poll::Ready(Ok(())),
            0 => match ready!(self.tree(User::Update, |t| t.make_folder(SYSTEM))) {
                Ok(()) | Err(flyback_home::Fault::Exists) => {}
                Err(why) => return Poll::Ready(Err(why)),
            },
            1 => {
                noted.add(name, sum);
                let text = noted.text();
                ready!(self.tree(User::Update, |t| t.write(&new, 0, text.as_bytes())))?;
            }
            2 => ready!(self.settled(User::Update, &new))?,
            _ => {
                ready!(self.tree(User::Update, |t| t.replace(&new, PROGRAMS)))?;
                self.apps.noted = None;
                return Poll::Ready(Ok(()));
            }
        }
        *step += 1;
        Poll::Pending
    }

    /// The apps that run only from a file and have none.
    pub fn missing(&self) -> Option<String> {
        let there = self.apps.choice.apps();
        let mut all: Vec<&str> = System::ALL.iter().filter(|s| !s.is_built_in() && !s.is_extra()).map(|s| s.folder()).chain(HELPERS).filter(|a| !there.iter().any(|t| t == a)).collect();
        all.sort();
        (!all.is_empty()).then(|| missing(&all))
    }

    /// Looks whether the apps that older kernels had in themselves are there. Once they were it is noted, and whoever removes one later wanted that.
    fn look_for_left(&mut self) {
        if !matches!(self.system(), Poll::Ready(Ok(()))) {
            return;
        }
        match &self.apps.left {
            Left::Unknown => {
                let mut text = [0; 512];
                let Poll::Ready(read) = self.tree(User::Apps, |t| t.read(APART, 0, &mut text)) else { return };
                let noted = match read {
                    Ok(read) => &text[..read],
                    Err(flyback_home::Fault::NotFound) => &[],
                    // A fault of the card is no reason to refuse an update.
                    Err(_) => return self.apps.left = Left::Noted,
                };
                let new: Vec<&str> = left().filter(|a| !had(noted, a)).collect();
                self.apps.left = if new.is_empty() { Left::Noted } else { self.lost(new).map_or(Left::There, Left::Lost) };
            }
            Left::There if self.apps.stays => {
                let mut all: Vec<&str> = left().collect();
                all.sort();
                let Poll::Ready(done) = self.keep(APART, had_text(&all).as_bytes()) else { return };
                done.unwrap_or_else(|why| println!("{APART}: {why}"));
                self.apps.left = Left::Noted;
            }
            Left::Lost(why) if self.apps.stays && !self.apps.told_left => {
                self.sticks.tell(why.clone());
                self.apps.told_left = true;
            }
            _ => {}
        }
    }

    /// What to say if not all of these run.
    fn lost(&self, mut lost: Vec<&str>) -> Option<String> {
        lost.retain(|a| !self.apps.choice.of(a).is_some_and(|f| self.apps.choice.fits(f).is_ok()));
        lost.sort();
        // Those that have a file can say more.
        if lost.iter().all(|a| self.apps.choice.of(a).is_none() && self.apps.choice.left_out.is_empty()) {
            return (!lost.is_empty()).then(|| missing(&lost));
        }
        lost.into_iter().filter_map(|a| self.remark(a)).reduce(|all, one| all + ". " + &one)
    }

    /// Whether somebody who comes from an older kernel would lose apps with this one, and what they should know. Pending until it is known.
    pub fn loses(&self) -> Poll<Option<String>> {
        match &self.apps.left {
            Left::Unknown => Poll::Pending,
            Left::Lost(why) => Poll::Ready(Some(why.clone())),
            _ => Poll::Ready(None),
        }
    }

    pub fn remarks(&self) -> Vec<String> {
        self.apps.choice.apps().iter().filter_map(|a| self.remark(a)).collect()
    }
}
