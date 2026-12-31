//! What a command outside of the kernel may do: what its own code needs, and no more. Most of them read what strangers write, and whoever found a hole
//! there would speak with the shell in its place.

use super::{Favour, STORY, talk::Job};
use crate::{path, program::seen_from, safe};
use alloc::{format, string::String, vec::Vec};
use beam_app::reach;
use luneo_beam_home::{Fault, Way, places};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Whether it is there.
    Look,
    Read,
    /// A folder, if there is none.
    Folder,
    Write,
    /// It is gone from there, or has another name.
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// With files that a person names, and nothing else.
    Near,
    /// These only ask somebody.
    Asks,
    /// Keeps its own files.
    Own,
    /// And saves something where a person wants to have it. Its own code asks for the place, so that isn't known here.
    Saves,
    /// Brings and takes any file.
    Carries,
}

pub struct Leave {
    command: &'static str,
    kind: Kind,
    own: &'static [&'static str],
    /// What a person has named, or is in.
    named: Vec<String>,
    /// What it has written, and where that ends.
    made: Vec<(String, u64)>,
}

/// More files than anybody gets at a time.
const MOST_MADE: usize = 4096;

impl Leave {
    pub fn new(command: &'static str, job: &Job) -> Self {
        let (kind, own): (_, &[&str]) = match command {
            "ed" | "patch" => (Kind::Near, &[]),
            "gopher" | "gemini" => (Kind::Saves, &[places::GOPHER, places::GEMINI]),
            "news" => (Kind::Saves, &[places::NEWS, places::NEWS_READ, places::NEWS_DRAFT]),
            "ftp" => (Kind::Carries, &[]),
            "irc" => (Kind::Own, &[places::IRC]),
            STORY => (Kind::Own, &[crate::story::FOLDER]),
            _ => (Kind::Asks, &[]),
        };
        let words = job.words.iter().map(|w| &w.0).chain(job.flags.iter().map(|f| &f.1));
        let named = words.map(|w| path::whole(&job.folder, w)).chain([job.folder.clone()]).collect();
        Self { command, kind, own, named, made: Vec::new() }
    }

    /// A person has typed this for it.
    pub fn typed(&mut self, folder: &str, line: &str) {
        self.named.extend(line.split_whitespace().take(16).map(|w| path::whole(folder, w)));
        let old = self.named.len().saturating_sub(MOST_MADE);
        self.named.drain(..old);
    }

    /// Why not, if not.
    pub fn file(&mut self, path: &str, deed: Deed) -> Result<(), Fault> {
        if path::whole("/", path) != path {
            return Err(Fault::NotFound);
        }
        let is_own = self.own.iter().any(|o| path::inside(path, o).is_some() || path::same(path::parent(path), path::parent(o)) && safe::is_beside(path::name(path), path::name(o)));
        let is_made = || self.made.iter().any(|m| path::same(&m.0, path));
        // Not all it has written: that may have been there before.
        let is_scratch = || matches!(self.command, "gopher" | "gemini") && path::behind(path, crate::gopher::PICTURE).is_some_and(|p| !p.contains('/'));
        let may = is_own && !reach::is_short(path) || match (self.kind, deed) {
            (Kind::Near, _) => true,
            (Kind::Asks, _) => false,
            // On the way to its own.
            (Kind::Own | Kind::Saves, Deed::Look | Deed::Folder) if self.own.iter().any(|o| path::inside(o, path).is_some()) => true,
            // Somebody has started it with this file.
            (Kind::Own, Deed::Look | Deed::Read) => self.command == STORY && self.named.first().is_some_and(|n| path::same(n, path)),
            (Kind::Own, _) | (Kind::Saves, Deed::Folder) => false,
            (Kind::Saves | Kind::Carries, Deed::Look) => !is_beams(path),
            (Kind::Saves, Deed::Read) => is_scratch(),
            (Kind::Saves, Deed::Remove) => is_made() || is_scratch(),
            (Kind::Carries, Deed::Read) => !is_beams(path),
            (Kind::Saves | Kind::Carries, _) => !is_beams(path) && !reach::is_short(path) && (!starts(path) || self.named.iter().any(|n| starts(n) && path::inside(path, n).is_some())),
        };
        if !may {
            return Err(Fault::Other(match self.kind {
                Kind::Saves | Kind::Carries if starts(path) => format!("{} may not write there, as Beam starts what is there: save it elsewhere, and cp brings it there", self.command),
                _ => format!("{} has no business there", self.command),
            }));
        }
        if deed == Deed::Write && self.made.len() < MOST_MADE && !is_made() {
            self.made.push((path.into(), 0));
        }
        if deed == Deed::Remove && let Some(m) = self.made.iter_mut().find(|m| path::same(&m.0, path)) {
            // Whatever is there next has another end.
            m.1 = 0;
        }
        Ok(())
    }

    /// More of a file. False: whether it ends there has to be looked up first.
    pub fn goes_on(&mut self, path: &str, from: u64, len: usize) -> bool {
        let Some(m) = self.made.iter_mut().find(|m| path::same(&m.0, path)) else { return from == 0 };
        let is_known = from == 0 || from == m.1;
        m.1 = from.saturating_add(len as u64);
        is_known
    }

    /// The shell removes these if the command is stopped.
    pub fn unfinished(&self, path: &String) -> bool {
        self.made.iter().any(|m| m.0 == *path)
    }

    pub fn way(&self, way: &Way) -> bool {
        match way {
            _ if self.kind == Kind::Near || self.command == STORY => false,
            // Names of computers.
            Way::Udp(None) | Way::Tcp(_) => true,
            Way::Trust { .. } => matches!(self.command, "gopher" | "gemini"),
            Way::Private { .. } => matches!(self.command, "news" | "irc" | "ftp"),
            _ => false,
        }
    }

    pub fn favour(&self, what: &Favour) -> bool {
        match (self.command, what) {
            ("news", Favour::Edit(path)) => path == places::NEWS_DRAFT,
            // A picture, and never what else is there.
            ("gopher" | "gemini", Favour::Launch(path)) => path.strip_prefix(crate::gopher::PICTURE).and_then(|p| p.strip_prefix('.')).is_some_and(|ending| crate::gopher::PICTURES.iter().any(|p| p.1 == ending)),
            ("gopher" | "gemini", Favour::Telnet { .. }) => true,
            _ => false,
        }
    }
}

fn is_beams(path: &str) -> bool {
    seen_from(path).any(|p| places::is_ours(&p))
}

/// Whether Beam or the Pi starts or loads by itself what is there, or a folder on the way to it.
fn starts(path: &str) -> bool {
    seen_from(path).any(|path| {
        let root = path.trim_matches('/');
        let is_first = !root.contains('/') && (places::is_vital(root) || places::is_inner(root) && !path::same(&path, places::TMP) || places::is_firmware(root));
        is_first || path::inside(&path, "/overlays").is_some() || [places::AUTOEXEC, places::BIN, places::OLD_BIN, "/apps"].iter().any(|p| path::inside(&path, p).is_some())
    })
}
