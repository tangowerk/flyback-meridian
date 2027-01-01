//! Which file of an app counts, if there are some: on the card, in Flyback's home, and those of an update beside them.
//!
//! *Of the files that fit this Flyback the newest build counts; of two that are the same the home's.*

use super::{Error, HEAD, Head, MOST};
use alloc::{format, string::{String, ToString}, vec::Vec};

/// Where its folder with the apps is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Card,
    /// A disk.
    Home,
}

/// `neogeo.app`, and beside it what an update has brought and has replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// `.last`: it was there before the last update, for the kernel from before that. It only stands in for an `.app` that doesn't fit: whoever
    /// removes that wants to be rid of the app.
    Last,
    /// `.app`
    Now,
    /// `.next`: an update has brought it for the kernel that comes after it. The one that is there can't load it, or it would have become the `.app`.
    Next,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Last, Step::Now, Step::Next];

    pub fn ending(self) -> &'static str {
        match self {
            Step::Last => "last",
            Step::Now => super::ENDING,
            Step::Next => "next",
        }
    }

    /// The app that a file is of, and which one of its files.
    pub fn of(file: &str) -> Option<(&str, Step)> {
        let (app, ending) = file.rsplit_once('.').filter(|(app, _)| !app.is_empty())?;
        Self::ALL.into_iter().find(|s| s.ending().eq_ignore_ascii_case(ending)).map(|s| (app, s))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its name as it is there.
    pub name: String,
    pub place: Place,
    /// The build in its head, or why it can't be loaded.
    pub fits: Result<u64, Error>,
    /// It also runs in a small room.
    pub small: bool,
    pub parts: Parts,
    /// What it says about itself, if it was read already.
    pub about: String,
}

/// What lies where in the file of an app that fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// Bytes of the program, from the beginning on.
    pub program: usize,
    /// Its own data: where, and how much.
    pub own: (u64, u64),
    /// The same of what it says about itself. Nothing: Flyback knows it, or nobody does.
    pub about: (usize, usize),
}

impl File {
    /// `head`: how it begins, up to `HEAD` bytes. `app`: what the app is called that belongs into a file with this name, if there is one.
    pub fn new(name: &str, place: Place, size: u64, head: &[u8], app: Option<&str>) -> Self {
        let head = Head::read(head.get(..HEAD).unwrap_or(head)).and_then(|h| match app {
            _ if h.size > MOST => Err(Error::TooLarge),
            // Cut off, or somebody still copies it.
            _ if h.whole() != size => Err(Error::Damaged),
            Some(app) if !app.eq_ignore_ascii_case(h.name) => Err(Error::Other),
            _ => Ok(h),
        });
        let parts = head.map(|h| Parts { program: h.size, own: (h.own_at(), h.own), about: h.about }).unwrap_or_default();
        Self { name: name.to_string(), place, fits: head.map(|h| h.build), small: head.is_ok_and(|h| h.small), parts, about: String::new() }
    }

    fn step(&self) -> Option<Step> {
        Step::of(&self.name).map(|(_, s)| s)
    }

    fn is_of(&self, app: &str) -> bool {
        Step::of(&self.name).is_some_and(|(a, _)| a.eq_ignore_ascii_case(app))
    }
}

/// With files of the card's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chore {
    /// The first one takes the place of the second one.
    Replace(String, String),
    Remove(String),
}

/// All files of apps that there are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub files: Vec<File>,
    /// Of the last update, for lack of room: the app and its build.
    pub left_out: Vec<(String, u64)>,
    /// This Pi has no other rooms.
    pub only_small: bool,
}

impl Choice {
    /// The build of a file that this Pi can load, or why it can't. What is only too large for this Pi stays where it is: the card may go into another one.
    pub fn fits(&self, file: &File) -> Result<u64, Error> {
        file.fits.and_then(|build| if self.only_small && !file.small { Err(Error::Room) } else { Ok(build) })
    }

    /// The file that counts for the app, `neogeo` for example. If none fits it is one that somebody has put there.
    pub fn of(&self, app: &str) -> Option<&File> {
        let all = || self.files.iter().filter(|f| f.is_of(app));
        let key = |f: &&File| (f.fits.unwrap_or_default(), f.place == Place::Home, f.step());
        // In the middle of an update the `.app` may be gone already.
        let has_others = all().any(|f| f.step() != Some(Step::Last));
        let counts = |f: &&File| f.step() != Some(Step::Last) || has_others;
        all().filter(|f| self.fits(f).is_ok()).filter(counts).max_by_key(key).or_else(|| all().filter(|f| f.step() == Some(Step::Now)).max_by_key(key))
    }

    /// Apps that aren't `ours` are made known: `learn` takes what the file that counts says about itself. One that can't be known counts no more.
    pub fn introduce(&mut self, ours: impl Fn(&str) -> bool, mut learn: impl FnMut(&str) -> Result<(), Error>) {
        for app in self.apps() {
            if ours(&app) {
                // Flyback's own ones say nothing.
                self.files.iter_mut().filter(|f| f.is_of(&app) && f.parts.about.1 > 0).for_each(|f| f.fits = Err(Error::Taken));
                continue;
            }
            while let Some(at) = self.of(&app).and_then(|f| self.files.iter().position(|o| core::ptr::eq(o, f))).filter(|i| self.files[*i].fits.is_ok()) {
                let file = &mut self.files[at];
                match if file.parts.about.1 == 0 { Err(Error::Silent) } else { learn(&file.about) } {
                    Ok(()) => break,
                    Err(why) => file.fits = Err(why),
                }
            }
        }
    }

    /// What people should know of the app, and what they can do.
    pub fn remark(&self, app: &str) -> Option<String> {
        let file = self.of(app);
        let build = file.and_then(|f| f.fits.ok());
        if self.left_out.iter().any(|(a, b)| a.eq_ignore_ascii_case(app) && build.is_none_or(|build| build < *b)) {
            return Some(format!("{app}: the card had no room for the one of the last update. Make some, then update again"));
        }
        let Some(file) = file else { return Some(missing(&[app])) };
        let why = match self.fits(file).err()? {
            Error::Contract(n) if n > super::CONTRACT => "is for a newer Flyback: update Flyback",
            Error::Needs(_) => "is for a newer Flyback: update Flyback",
            Error::Contract(_) => "is for an older Flyback: copy the one of this Flyback into /apps",
            Error::NoApp => "is no app",
            Error::Damaged => "is damaged: copy it again",
            Error::TooLarge => "is too large",
            Error::Other => "has another app in it",
            Error::Silent => "doesn't say what it is: make it with flyback app",
            Error::Taken => "is by others and has a name of Flyback's: it needs another one",
            Error::Many => "is one too many, or was changed too often: start Flyback again",
            Error::Room => "needs a Pi with 2 GB or more",
        };
        Some(format!("{app}.{} {why}", super::ENDING))
    }

    /// What is to be done on the card so that what an update has brought gets its place; again and again, until there is nothing more. Only for a
    /// kernel that stays. `first`: nothing has come since it started. Whenever the power goes, each kernel finds the file that it can load.
    pub fn chore(&self, first: bool) -> Option<Chore> {
        let card = |step| move |f: &&File| f.place == Place::Card && f.step() == Some(step);
        self.files.iter().filter(card(Step::Next)).find_map(|next| {
            let app = Step::of(&next.name)?.0;
            let Ok(build) = next.fits else {
                // It was for a kernel that has failed its trial, or never came.
                return first.then(|| Chore::Remove(next.name.clone()));
            };
            Some(match self.files.iter().filter(card(Step::Now)).find(|f| f.is_of(app)) {
                Some(now) if now.fits.is_err() => Chore::Replace(now.name.clone(), format!("{app}.{}", Step::Last.ending())),
                Some(now) if now.fits.is_ok_and(|b| b >= build) => Chore::Remove(next.name.clone()),
                _ => Chore::Replace(next.name.clone(), format!("{app}.{}", Step::Now.ending())),
            })
        })
    }

    /// Everything that has a file or was left out, each once.
    pub fn apps(&self) -> Vec<String> {
        let mut all: Vec<String> = self.files.iter().filter_map(|f| Step::of(&f.name)).map(|(a, _)| a.to_lowercase()).chain(self.left_out.iter().map(|(a, _)| a.to_lowercase())).collect();
        all.sort();
        all.dedup();
        all
    }
}

/// Of apps that run only from a file.
pub fn missing(apps: &[&str]) -> String {
    let names: Vec<String> = apps.iter().map(|a| format!("{a}.{}", super::ENDING)).collect();
    let (is, it) = if apps.len() == 1 { ("is", "it") } else { ("are", "them") };
    format!("{} {is} missing: update Flyback again, or copy {it} into /apps", names.join(", "))
}

/// What a card says that has had these apps, which were in the kernel once: whoever removes one of them later wants to be rid of it.
pub fn had_text(apps: &[&str]) -> String {
    format!("In the kernel once, files in /apps now: {}. This card has had them.\n", apps.join(", "))
}

/// Whether it says so of this one. 0.3.0 wrote `The C64, the Amiga and the NES are files in /apps`, and nothing of those that left the kernel after it.
pub fn had(text: &[u8], app: &str) -> bool {
    text.split(|b| !b.is_ascii_alphanumeric()).any(|word| word.eq_ignore_ascii_case(app.as_bytes()))
}

/// The file with what was left out: a line for each app, with its build. Nobody's words are believed: what is no line of ours is no line.
pub fn left_out(text: &[u8]) -> Vec<(String, u64)> {
    let line = |l: &str| {
        let (app, build) = l.split_once(' ')?;
        let is_name = (1..=8).contains(&app.len()) && app.bytes().all(|b| b.is_ascii_alphanumeric());
        is_name.then_some((app.to_string(), build.trim().parse().ok()?))
    };
    core::str::from_utf8(text).unwrap_or_default().lines().filter_map(line).take(32).collect()
}

pub fn left_out_text(all: &[(String, u64)]) -> String {
    all.iter().map(|(app, build)| format!("{app} {build}\n")).collect()
}
