//! What a command outside of the kernel may do: what its own code needs, and no more. Most of them read what strangers write, and whoever found a hole
//! there would speak with the shell in its place. With whom it may speak is in `ways`.

use super::{Favour, STORY, TO_MODELS, TO_SEARCH, TO_TALK, talk::{Job, State, Tell}};
use crate::{get::{FOLDERS, SCRATCH}, gopher::PICTURE, parse, path, program::{is_state, seen_from}, safe, work::Port};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use flyback_app::reach;
use flyback_classic::ftp::{Address, known};
use flyback_home::{Entry, Fault, Kind as Sort, Way, places};
use flyback_systems::System;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Whether it is there.
    Look,
    Read,
    /// A folder, if there is none.
    Folder,
    Write,
    /// It is gone from there. Never a folder: `here` looks.
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `ed`: the files that a person names, and nothing else.
    Edits,
    /// `patch`: these, and what is below its folder.
    Patches,
    /// `cpio`: reads what is named to it, and writes below one folder, or one file.
    Packs,
    /// `floppy`: the one or two files that are named to it, and its own.
    Named,
    /// `diff`: reads what is named to it, files and whole folders, and can bring nothing of it anywhere.
    Reads,
    /// `bc`: has what comes through the pipe or from a person, and nothing else.
    Counts,
    /// These only ask somebody.
    Asks,
    /// Keeps its own files.
    Own,
    /// And saves something where a person wants to have it. Its own code asks for the place, so that isn't known here.
    Saves,
    /// Any file may be an image of a disk, and a new one goes where a person says.
    Images,
    /// Brings and takes any file.
    Carries,
}

pub struct Leave {
    command: &'static str,
    kind: Kind,
    own: &'static [&'static str],
    /// `get -g`: a file that is here already.
    gift: Option<String>,
    /// What the line that began it names, or is in.
    named: Vec<String>,
    /// And what was typed or came through the pipe since.
    said: VecDeque<String>,
    /// Files that `ftp` takes from here: folder and pattern.
    patterns: VecDeque<(String, String)>,
    /// Where `patch` is at work, or `ftp` after `lcd`.
    folder: String,
    /// `ask`, if the person has said where.
    searches: bool,
    /// `cpio -o`: the files whose names come.
    gives: bool,
    /// Where `lcd` leads, if that is there.
    leads_to: Option<String>,
    /// Of a script: a line that goes on in the next piece.
    rest: Vec<u8>,
}

const MOST_SAID: usize = 4096;
/// In one line.
const MOST_WORDS: usize = 256;
/// No disk takes a longer path.
const LONGEST: usize = 1024;

impl Leave {
    pub fn new(command: &'static str, job: &Job) -> Self {
        let (kind, own): (_, &[&str]) = match command {
            "ed" => (Kind::Edits, &[]),
            "patch" => (Kind::Patches, &[]),
            "cpio" => (Kind::Packs, &[]),
            "gopher" | "gemini" => (Kind::Saves, &[places::GOPHER, places::GEMINI]),
            "news" => (Kind::Saves, &[places::NEWS, places::NEWS_READ, places::NEWS_DRAFT]),
            "get" => (Kind::Saves, &[places::SOURCES]),
            "ftp" => (Kind::Carries, &[]),
            // Only for addresses with ftp://.
            "curl" | "wget" => (Kind::Carries, &[]),
            "part" | "hdimage" => (Kind::Images, &[]),
            "diff" => (Kind::Reads, &[]),
            "bc" | "man" => (Kind::Counts, &[]),
            "irc" => (Kind::Own, &[places::IRC]),
            "ask" => (Kind::Own, &[places::TALK]),
            "floppy" => (Kind::Named, &[places::FLOPPY]),
            STORY => (Kind::Own, &[crate::story::FOLDER]),
            _ => (Kind::Asks, &[]),
        };
        let has = |c| job.flags.iter().any(|f| f.0 == c);
        let mut folder = job.flags.iter().rfind(|f| kind == Kind::Patches && f.0 == 'd' || kind == Kind::Packs && f.0 == 'D').map_or_else(|| job.folder.clone(), |f| path::whole(&job.folder, &f.1));
        let words = job.flags.iter().filter(|f| match kind {
            Kind::Patches => f.0 == 'o',
            Kind::Packs => f.0 == 'F',
            Kind::Named | Kind::Reads => false,
            _ => true,
        });
        let words = words.map(|f| &f.1).chain(job.words.iter().filter(|_| kind != Kind::Packs).map(|w| &w.0));
        let mut named: Vec<String> = words.map(|w| path::whole(&job.folder, w)).collect();
        if kind == Kind::Carries {
            // In an address the name may be written in another way.
            named.extend(job.words.iter().filter_map(|w| Address::parse(&w.0).ok()).map(|a| path::whole("/", &a.path)));
        }
        if kind == Kind::Packs {
            match job.words.first() {
                _ if has('i') && !has('t') => (),
                Some(to) if has('p') => folder = path::whole(&folder, &to.0),
                // Nothing is below no folder.
                _ => folder.clear(),
            }
        }
        if kind == Kind::Named {
            // The first word says what is to be done. Without an ending the new file gets one.
            named = named.into_iter().skip(1).take(2).collect();
            folder = match (job.words.first(), named.last()) {
                (Some(verb), Some(to)) if ["read", "convert"].iter().any(|v| path::same(v, &verb.0)) => if path::name(to).contains('.') { to.clone() } else { format!("{to}.scp") },
                // Nothing is called like no file.
                _ => String::new(),
            };
        } else if !matches!(kind, Kind::Edits | Kind::Patches | Kind::Packs | Kind::Reads) {
            named.push(job.folder.clone());
        }
        let gift = job.flags.iter().rfind(|f| command == "get" && f.0 == 'g').map(|f| path::whole(&job.folder, &f.1)).filter(|p| !is_beams(p) && !reach::is_short(p));
        let mut leave = Self { command, kind, own, gift, named, said: VecDeque::new(), patterns: VecDeque::new(), folder, searches: job.about.as_ref().is_some_and(|a| a.search), gives: has('o') || has('p'), leads_to: None, rest: Vec::new() };
        if kind == Kind::Carries && job.flags.iter().any(|f| f.0 == 'u') {
            // The first one is where they go.
            job.words.iter().skip(1).filter(|w| !w.1).for_each(|w| leave.takes(&w.0));
        }
        leave
    }

    fn is_named(&self, is: impl Fn(&str) -> bool) -> bool {
        self.named.iter().chain(&self.said).any(|n| is(n))
    }

    fn says(&mut self, name: String) {
        if self.said.len() == MOST_SAID {
            self.said.pop_front();
        }
        self.said.push_back(name);
    }

    /// What fits there may be read, if it is a pattern.
    fn takes(&mut self, word: &str) {
        let whole = path::whole(&self.folder, word);
        if path::is_pattern(path::name(&whole)) {
            if self.patterns.len() == MOST_SAID {
                self.patterns.pop_front();
            }
            self.patterns.push_back((path::parent(&whole).into(), path::name(&whole).into()));
        }
    }

    /// A command for `ftp`. `script`: the first one that fails ends it, so if there is a next one this one went well.
    fn says_to_ftp(&mut self, line: &str, script: bool) {
        self.leads_to = None;
        let mut words = parse::tokens(line).into_iter().filter(|t| t.mark == parse::Mark::Word).map(|t| t.text);
        let Some(command) = words.next().and_then(|w| known(&w).ok()) else { return };
        match command {
            "lcd" => {
                let to = path::whole(&self.folder, &words.next().unwrap_or(".".into()));
                self.says(to.clone());
                if script || to == "/" { self.folder = to } else { self.leads_to = Some(to) }
            }
            "put" | "mput" | "get" | "reget" | "mget" => {
                for word in words.take(MOST_WORDS) {
                    if command == "mput" {
                        self.takes(&word);
                    }
                    self.says(path::whole(&self.folder, &word));
                }
            }
            _ => (),
        }
    }

    /// A person has typed this for it.
    pub fn typed(&mut self, folder: &str, line: &str) {
        self.line(folder, line, false);
    }

    fn line(&mut self, folder: &str, line: &str, script: bool) {
        match self.kind {
            Kind::Edits => {
                if let Some(name) = name_for_ed(line) {
                    self.says(path::whole(folder, name));
                }
                return;
            }
            Kind::Carries => return self.says_to_ftp(line, script),
            _ => (),
        }
        let bare = |w: &str| path::whole(folder, w.trim_matches(['"', '\'']));
        let words: Vec<String> = line.split_whitespace().take(16).map(bare).chain(line.trim().split_once(' ').map(|l| bare(l.1.trim()))).collect();
        words.into_iter().for_each(|w| self.says(w));
    }

    /// This has come through the pipe, `None`: that was all. For `ed` and `ftp` it is what a person could type.
    pub fn piped(&mut self, folder: &str, data: Option<&[u8]>) {
        let firsts: &[u8] = match self.kind {
            Kind::Edits => b"wWreEfgv/?'",
            Kind::Carries => b"lLpPgGmMrRsS\"'\\",
            _ => return,
        };
        for line in data.unwrap_or(b"\n").split_inclusive(|b| *b == b'\n') {
            // Most of them are text: that is seen without a copy.
            let is_whole = line.ends_with(b"\n");
            let first = line.iter().find(|b| !b.is_ascii_digit() && !b" \t.$%,;+-^".contains(b));
            if self.rest.is_empty() && is_whole && !first.is_some_and(|b| firsts.contains(b)) {
                continue;
            }
            let room = (2 * LONGEST).saturating_sub(self.rest.len());
            self.rest.extend(&line[..line.len().min(room)]);
            if is_whole {
                let line = crate::text::decode(&core::mem::take(&mut self.rest));
                self.line(folder, line.trim_end_matches('\n'), true);
            }
        }
    }

    /// Something that was looked for is there. A FAT disk has two names for some files.
    pub fn is_there(&mut self, path: &str, entry: &Entry) {
        if matches!(self.kind, Kind::Edits | Kind::Named) && !path::same(path::name(path), &entry.name) && self.is_named(|n| path::same(n, path)) {
            self.says(path::join(path::parent(path), &entry.name));
        }
        if entry.kind == Sort::Folder && self.leads_to.as_ref().is_some_and(|to| path::same(to, path)) {
            self.folder = self.leads_to.take().unwrap_or_default();
        }
    }

    pub fn is_own(&self, path: &str) -> bool {
        !reach::is_short(path) && self.own.iter().any(|own| path::inside(path, own).is_some() || is_beside(path, own))
    }

    /// Not all it has written: that may have been there before.
    fn is_scratch(&self, path: &str) -> bool {
        let is_picture = || path::behind(path, PICTURE).is_some_and(|rest| rest.is_empty() || rest.strip_prefix('.').is_some_and(|ending| crate::gopher::PICTURES.iter().any(|p| p.1 == ending)));
        match self.command {
            "gopher" | "gemini" => is_picture() || is_beside(path, PICTURE),
            "get" => path::same(path, SCRATCH) || is_beside(path, SCRATCH),
            _ => false,
        }
    }

    /// Whether something may be written there.
    fn is_open(&self, path: &str) -> bool {
        let called = |path: &str| self.is_named(|n| path::same(n, path) || is_beside(path, n));
        match self.kind {
            Kind::Edits => called(path),
            Kind::Named => !self.folder.is_empty() && !is_kept(path) && !is_beams(path) && !reach::is_short(path) && (path::same(path, &self.folder) || is_beside(path, &self.folder)),
            Kind::Patches => {
                let before = [".orig", ".rej"].iter().find_map(|e| path.strip_suffix(e).or_else(|| path.rsplit_once(".new").and_then(|p| p.0.strip_suffix(e))));
                called(path) || before.is_some_and(called) || self.is_below(path) && (!is_kept(path) || is_kept(&self.folder))
            }
            Kind::Packs => self.gives && self.folder.is_empty() && called(path) || self.is_below(path) && (!is_kept(path) || is_kept(&self.folder)),
            Kind::Asks | Kind::Own | Kind::Reads | Kind::Counts => false,
            // One disk, and a person has said where, or it goes to the others.
            Kind::Images if self.command == "hdimage" && !called(path) && path::inside(path, crate::hdimage::GAMES).is_none() => false,
            Kind::Saves | Kind::Carries | Kind::Images => !is_beams(path) && !reach::is_short(path) && !leads(path) && self.may_touch(path),
        }
    }

    fn is_gift(&self, path: &str) -> bool {
        self.gift.as_ref().is_some_and(|g| path::same(g, path))
    }

    /// Where `get` puts what it loads, and may make folders.
    fn is_for_games(&self, path: &str) -> bool {
        self.command == "get" && FOLDERS.iter().any(|f| path::inside(path, f).is_some()) && !is_kept(path) && !reach::is_short(path)
    }

    fn is_below(&self, path: &str) -> bool {
        !self.folder.is_empty() && path::inside(path, &self.folder).is_some_and(|rest| !rest.is_empty()) && !is_beams(path) && !reach::is_short(path)
    }

    /// What Flyback starts, or a game or an app keeps, is only for a person who names it, or is there.
    fn may_touch(&self, path: &str) -> bool {
        !is_kept(path) || self.is_named(|n| is_kept(n) && path::inside(path, n).is_some())
    }

    /// Whether it fits a pattern of what is to go to the server, or is the folder of one.
    fn is_taken(&self, path: &str) -> bool {
        self.patterns.iter().any(|(folder, pattern)| path::same(folder, path) || path::same(folder, path::parent(path)) && path::fits(pattern, path::name(path)))
    }

    fn no(&self, path: &str, deed: Deed) -> Fault {
        if self.kind == Kind::Carries && deed == Deed::Read && is_kept(path) {
            let who = if starts(path) { "Flyback starts what is there" } else { "a game or an app keeps it" };
            return Fault::Other(format!("{} may not read that, as {who}, unless you name it", self.command));
        }
        let more = match self.kind {
            _ if matches!(deed, Deed::Look | Deed::Read) => return Fault::Other(format!("{} has no business there", self.command)),
            Kind::Edits | Kind::Patches | Kind::Packs | Kind::Named | Kind::Saves | Kind::Carries | Kind::Images if starts(path) => "may not write there, as Flyback starts what is there",
            Kind::Patches | Kind::Packs | Kind::Named | Kind::Saves | Kind::Carries | Kind::Images if is_kept(path) => "may not write there, as a game or an app keeps it",
            _ => return Fault::Other(format!("{} has no business there", self.command)),
        };
        Fault::Other(match self.kind {
            Kind::Edits | Kind::Patches => format!("{} {more}, unless you name the file", self.command),
            Kind::Packs => format!("{} {more}, unless you go into that folder", self.command),
            _ => format!("{} {more}: save it elsewhere, and cp brings it there", self.command),
        })
    }

    /// Why not, if not.
    pub fn file(&self, path: &str, deed: Deed, made: &Made) -> Result<(), Fault> {
        if path.len() > LONGEST || path::whole("/", path) != path {
            return Err(Fault::NotFound);
        }
        let on_the_way = || self.own.iter().any(|own| path::inside(own, path).is_some());
        let may = self.is_own(path) || match (self.kind, deed) {
            (Kind::Edits | Kind::Patches, Deed::Look | Deed::Read) => true,
            (Kind::Reads, Deed::Look) => true,
            // A pattern says which files of its folder, and that is read for it.
            (Kind::Reads, Deed::Read) => self.is_named(|n| {
                let (folder, pattern) = (path::parent(n), path::name(n));
                path::inside(path, n).is_some() || path::is_pattern(pattern) && (path::same(path, folder) || path::same(path::parent(path), folder) && path::fits(pattern, path::name(path)))
            }),
            (Kind::Edits | Kind::Named, Deed::Folder) | (Kind::Asks | Kind::Counts | Kind::Reads, _) => false,
            (Kind::Named, Deed::Look | Deed::Read) if !is_beams(path) && self.is_named(|n| path::same(n, path)) => true,
            (Kind::Named, Deed::Remove) => self.is_open(path) && made.has(path),
            (Kind::Named, _) => self.is_open(path),
            (Kind::Packs, Deed::Look) => true,
            (Kind::Images, Deed::Look | Deed::Read) => !is_beams(path),
            // Of a copy in several files, those of the one that was there before.
            (Kind::Images, Deed::Remove) => self.is_open(path) && (made.has(path) || self.has_disks() && stem(path).is_some_and(|s| made.files.iter().any(|m| path::behind(m, s).and_then(|rest| rest.get(..4)).is_some_and(|n| stem(n).is_some())))),
            // Where it puts them if nobody says anything else.
            (Kind::Images, Deed::Folder) => self.command == "hdimage" && path::inside(crate::hdimage::GAMES, path).is_some(),
            (Kind::Images, _) => deed == Deed::Write && self.is_open(path),
            // What a person keeps secret there is no business of an archive.
            (Kind::Packs, Deed::Read) => !is_beams(path) && (self.gives || self.is_named(|n| path::same(n, path)) || self.is_open(path)),
            (Kind::Packs, Deed::Folder) if !is_beams(path) && path::inside(&self.folder, path).is_some() => true,
            (Kind::Packs, Deed::Remove) => self.is_open(path) && made.has(path),
            (Kind::Packs, _) => self.is_open(path),
            (Kind::Edits | Kind::Patches, _) => self.is_open(path),
            (Kind::Own | Kind::Saves, Deed::Look | Deed::Folder) if on_the_way() => true,
            // Somebody has started it with this file.
            (Kind::Own, Deed::Look | Deed::Read) => self.command == STORY && self.named.first().is_some_and(|n| path::same(n, path)),
            (Kind::Saves, Deed::Folder) => self.is_for_games(path) || self.command == "get" && path::same(path, path::parent(SCRATCH)),
            (Kind::Own, _) | (_, Deed::Folder) => false,
            (Kind::Saves | Kind::Carries, Deed::Look) => !is_beams(path),
            (Kind::Saves, Deed::Read | Deed::Remove) if self.is_gift(path) => true,
            (Kind::Saves, Deed::Read) => self.is_scratch(path),
            // These two only bring something.
            (Kind::Carries, Deed::Read) if self.command != "ftp" => false,
            (Kind::Carries, Deed::Read) => !is_beams(path) && (self.may_touch(path) || self.is_taken(path)),
            (Kind::Saves | Kind::Carries, Deed::Write) => self.is_open(path),
            (Kind::Saves | Kind::Carries, Deed::Remove) => self.is_open(path) && (made.has(path) || self.is_scratch(path) || self.kind == Kind::Carries && path.ends_with(".part")),
        };
        if may { Ok(()) } else { Err(self.no(path, deed)) }
    }

    /// Whether what is here already may get there.
    fn moves(&self, to: &str, made: &Made) -> Result<(), Fault> {
        if self.is_for_games(to) { self.file(to, Deed::Write, made) } else { Err(self.no(to, Deed::Write)) }
    }

    /// Whether one takes the place of the other: only what was written beside it for that.
    pub fn replaces(&self, from: &str, to: &str, made: &Made) -> Result<(), Fault> {
        if self.is_gift(from) {
            return self.moves(to, made);
        }
        let is_its = is_beside(from, to) || self.is_scratch(from) && self.is_scratch(to) || self.kind == Kind::Carries && is_part(from, to);
        self.file(from, Deed::Write, made).and_then(|()| self.file(to, Deed::Write, made)).and_then(|()| if is_its { Ok(()) } else { Err(self.no(from, Deed::Write)) })
    }

    /// Whether one gets the name of the other, where nothing is yet: a new file that is whole now, as `safe::Writer` does it. It has written that itself, but a part
    /// may be from the last time. And `reget` goes on with a file that somebody else has begun.
    pub fn renames(&self, from: &str, to: &str, made: &Made) -> Result<(), Fault> {
        if self.is_gift(from) {
            return self.moves(to, made);
        }
        let is_called = || self.is_named(|n| path::same(path::name(n), path::name(from)));
        let is_its = is_beside(from, to) && made.has(from) || self.kind == Kind::Carries && (is_part(from, to) || is_part(to, from) && is_called());
        self.file(from, Deed::Write, made).and_then(|()| self.file(to, Deed::Write, made)).and_then(|()| if is_its { Ok(()) } else { Err(self.no(from, Deed::Write)) })
    }

    pub fn way(&self, way: &Way) -> bool {
        match way {
            // The drives, and nothing in the network.
            _ if self.command == "floppy" || *way == Way::Floppy => self.command == "floppy" && *way == Way::Floppy,
            // To one computer, and only the shell knows which.
            _ if self.command == "ask" => match way {
                Way::Tcp(TO_TALK | TO_MODELS) => true,
                // `here` looks where that is.
                Way::Tcp(_) | Way::Tls { .. } | Way::Udp(None) => self.searches,
                _ => false,
            },
            // And nobody else gets there: the key of the person would go with it.
            Way::Tcp(TO_TALK | TO_MODELS | TO_SEARCH) => false,
            _ if matches!(self.kind, Kind::Edits | Kind::Patches | Kind::Packs | Kind::Images | Kind::Reads | Kind::Counts) || self.command == STORY => false,
            // Names of computers.
            Way::Udp(None) | Way::Tcp(_) => true,
            Way::Trust { .. } => matches!(self.command, "gopher" | "gemini"),
            Way::Private { .. } => matches!(self.command, "news" | "irc" | "ftp"),
            Way::Tls { .. } => matches!(self.command, "art" | "get"),
            _ => false,
        }
    }

    /// Whether it may lead somewhere at home that nobody has named, once a person agrees. Whoever only asks one server never does.
    pub fn may_ask(&self) -> bool {
        !matches!(self.kind, Kind::Asks | Kind::Named | Kind::Reads | Kind::Counts) && self.command != "ask"
    }

    /// Whether it keeps addresses from one time to the next.
    pub fn has_notes(&self) -> bool {
        matches!(self.kind, Kind::Own | Kind::Saves) && !matches!(self.command, STORY | "ask")
    }

    pub fn favour(&self, what: &Favour) -> bool {
        match (self.command, what) {
            ("news", Favour::Edit(path)) => path == places::NEWS_DRAFT,
            ("get", Favour::Edit(path)) => path == places::SOURCES,
            // The shell asks before it does that.
            ("get", Favour::Launch(path)) => self.is_for_games(path) && path::whole("/", path) == *path && System::of_path(path).is_some_and(|s| !s.is_text()),
            ("get", Favour::Placed(path)) => self.gift.is_some() && self.is_for_games(path) && path::whole("/", path) == *path,
            // A picture, and never what else is there.
            ("gopher" | "gemini", Favour::Launch(path)) => path.starts_with(PICTURE) && path != PICTURE && !path.ends_with('~') && self.is_scratch(path),
            ("gopher" | "gemini", Favour::Telnet { .. }) => true,
            // The shell shows it and asks first.
            ("gopher" | "gemini" | "news" | "irc", Favour::Open(_)) => true,
            // They come from a stranger: what only looks like a line never gets there.
            ("part", Favour::Takes(..)) => true,
            ("part", Favour::Alters(path, _)) => self.may_touch(path) && !is_beams(path) && !reach::is_short(path),
            ("ask", Favour::See(line) | Favour::Check(line) | Favour::Weigh(line)) => crate::ask::is_line(line),
            ("ask", Favour::Search(words) | Favour::Page(words)) => self.searches && crate::ask::is_query(words),
            ("ask", Favour::Offer(plan)) => plan.lines.len() <= crate::ask::MOST_OFFERED && plan.lines.iter().all(|l| crate::ask::is_line(l)) && plan.file.as_ref().is_none_or(|(path, text)| crate::ask::is_file(path, text)),
            _ => false,
        }
    }

    /// It may see disks down to their blocks.
    pub fn has_disks(&self) -> bool {
        self.command == "part"
    }

    /// It may look at the screen, and wish for keys.
    pub fn steers(&self) -> bool {
        matches!(self.command, "screen" | "press" | "ask")
    }

    /// With the whole screen, and the keys.
    fn has_screen(&self) -> bool {
        matches!(self.command, "gopher" | "gemini" | "news" | "irc" | "get" | "part" | STORY)
    }

    pub fn tell(&self, tell: &Tell) -> bool {
        match tell {
            Tell::Cells(cells) => self.has_screen() || self.command == "art" && !cells.open,
            Tell::Rescue(..) => self.command == "ed",
            Tell::Bells(_) => self.command == STORY,
            Tell::Question(..) => matches!(self.kind, Kind::Named | Kind::Saves | Kind::Carries | Kind::Images),
            _ => true,
        }
    }

    pub fn state(&self, state: &State) -> bool {
        let call = match state.call {
            0 => true,
            1 => self.has_screen() && self.command != STORY,
            2 => self.command == STORY,
            _ => false,
        };
        call && (!state.awake || self.command == "irc") && (!state.secret || self.command == "ftp") && (!state.reading || matches!(self.command, "ed" | "ftp" | "ask" | "bc")) && (!state.escape || matches!(self.command, "ask" | "part"))
            && (state.farewell.is_empty() && !state.has_read || self.command == "ed") && (state.failure.is_none() || matches!(self.command, "ftp" | "curl" | "wget"))
    }
}

/// What a command has written. The shell removes it if the command is stopped in the middle of it.
#[derive(Default)]
pub struct Made {
    /// Files that weren't there before.
    files: Vec<String>,
    /// Where it wrote last, and up to where.
    last: Option<(String, u64)>,
    /// What it calls unfinished, and what of that the shell knows.
    pub wanted: Vec<String>,
    known: Vec<String>,
}

/// More than it has open at a time: whole ones it needs no more.
pub const MOST_MADE: usize = 200;

impl Made {
    fn has(&self, path: &str) -> bool {
        self.files.iter().any(|m| path::same(m, path))
    }

    pub fn ends_at(&self, path: &str, at: u64) -> bool {
        self.last.as_ref().is_some_and(|l| l.1 == at && path::same(&l.0, path))
    }

    /// `is_new`: there was no such file.
    pub fn begins(&mut self, path: &str, is_new: bool) {
        // Nobody else gives such names: what has one was left when the power went.
        if (is_new || safe::is_new(path::name(path))) && !self.has(path) {
            if self.files.len() == MOST_MADE {
                self.files.remove(0);
            }
            self.files.push(path.into());
        }
    }

    pub fn wrote(&mut self, path: &str, to: u64) {
        self.last = Some((path.into(), to));
    }

    pub fn ends_nowhere(&mut self) {
        self.last = None;
    }

    /// It isn't there any more.
    pub fn is_gone(&mut self, path: &str) {
        self.files.retain(|m| !path::same(m, path));
        self.last = None;
    }

    pub fn tell(&mut self, port: &mut Port) {
        port.unfinished.retain(|p| !self.known.contains(p));
        self.known = self.wanted.iter().filter(|p| self.has(p)).cloned().collect();
        port.unfinished.extend(self.known.iter().cloned());
    }
}

/// Without the number of `part copy -b`, as `.001`.
pub fn stem(path: &str) -> Option<&str> {
    path.rsplit_once('.').filter(|(_, n)| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit())).map(|p| p.0)
}

/// Whether `path` is what is written for `to` until it is whole.
fn is_beside(path: &str, to: &str) -> bool {
    path::same(path::parent(path), path::parent(to)) && safe::is_beside(path::name(path), path::name(to))
}

fn is_part(path: &str, to: &str) -> bool {
    path::behind(path, to) == Some(".part")
}

pub(crate) fn is_beams(path: &str) -> bool {
    seen_from(path).any(|p| places::is_ours(&p))
}

/// Whether Flyback or the Pi starts or loads by itself what is there.
pub(crate) fn starts(path: &str) -> bool {
    seen_from(path).any(|path| {
        let root = path.trim_matches('/');
        let is_first = !root.contains('/') && (places::is_vital(root) || places::is_inner(root) && !path::same(&path, places::TMP) || places::is_firmware(root));
        is_first || path::inside(&path, "/overlays").is_some() || [places::AUTOEXEC, places::BIN, places::OLD_BIN, "/apps"].iter().any(|p| path::inside(&path, p).is_some())
    })
}

/// A folder in which one of these is: whoever moved it would move that.
pub(crate) fn leads(path: &str) -> bool {
    seen_from(path).any(|path| [places::AUTOEXEC, places::BIN].iter().any(|p| path::inside(p, &path).is_some_and(|rest| !rest.is_empty())))
}

/// That, and what games and apps keep.
fn is_kept(path: &str) -> bool {
    starts(path) || seen_from(path).any(|path| !reach::is_open(&path, false) || is_state(path.trim_matches('/')))
}

/// The file that a line for `ed` names: `w name`, `1,5w name`, `/x/;+3W name`, `g/x/w name`. A line of a text may look the same, and that is no harm.
fn name_for_ed(line: &str) -> Option<&str> {
    /// Behind `/this/`.
    fn behind(text: &str) -> Option<&str> {
        let sign = text.chars().next()?;
        let mut escaped = false;
        let end = text.char_indices().skip(1).find(|(_, c)| {
            let is_end = *c == sign && !escaped;
            escaped = *c == '\\' && !escaped;
            is_end
        })?;
        Some(&text[end.0 + sign.len_utf8()..])
    }
    fn command(mut text: &str) -> Option<&str> {
        loop {
            text = text.trim_start_matches(|c: char| c.is_ascii_digit() || c.is_whitespace() || ".$%,;+-^".contains(c));
            text = match text.chars().next()? {
                '\'' => text.char_indices().nth(2).map(|(i, _)| &text[i..])?,
                '/' | '?' => behind(text)?,
                _ => return Some(text),
            };
        }
    }
    let mut text = command(line)?;
    if let Some(rest) = text.strip_prefix(['g', 'v']) {
        text = command(behind(rest)?)?;
    }
    let rest = text.strip_prefix(['w', 'W', 'r', 'e', 'E', 'f'])?;
    let name = rest.strip_prefix('q').unwrap_or(rest);
    Some(name.trim()).filter(|n| !n.is_empty() && name.starts_with(char::is_whitespace) && n.len() <= LONGEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_ed() {
        for (line, name) in [
            ("w my file", Some("my file")), ("1,5w a", Some("a")), ("  $ W a.txt ", Some("a.txt")), ("/a w b/,/x\\/y/+3w c", Some("c")), ("'a,'bw d", Some("d")), ("wq e", Some("e")), ("g/x/w f", Some("f")), ("v,x,.w f", Some("f")),
            ("e g", Some("g")), ("f h", Some("h")), ("r i", Some("i")), ("w", None), ("wq", None), ("were here", None), ("", None), ("a", None), ("/w a", None), ("'", None), ("g", None), ("ö w x", None),
        ] {
            assert_eq!(name_for_ed(line), name, "{line}");
        }
    }

    #[test]
    fn what_is_kept() {
        for (path, kept, way) in [
            ("/home/autoexec.sh", true, false), ("/home", false, true), ("/", false, true), ("/card/home", false, true), ("/usb/1/home", false, true), ("/home/bin", true, false), ("/home/bin/x", true, false), ("/home/binary", false, false),
            ("/saves", true, false), ("/usb/1/saves/C64/a", true, false), ("/home/apps/x", true, false), ("/c64/states/1", true, false), ("/games/a", false, false), ("/tmp/a", false, false), ("/home/a.txt", false, false),
        ] {
            assert_eq!((is_kept(path), leads(path)), (kept, way), "{path}");
        }
    }

    #[test]
    fn floppy_has_what_was_named() {
        let job = |words: &[&str]| {
            let words = words.iter().map(|w| (String::from(*w), false)).collect();
            Job { command: "floppy".into(), flags: Vec::from([('t', "secret".into())]), words, folder: "/home".into(), columns: 80, screen: true, elsewhere: false, sure: false, before: false, input: None, reads: Vec::new(), zone: Default::default(), about: None }
        };
        let of = |words: &[&str]| Leave::new("floppy", &job(words));
        let made = Made::default();
        let may = |leave: &Leave, path: &str, deed| leave.file(path, deed, &made).is_ok();

        let read = of(&["read", "a.adf"]);
        assert!(may(&read, "/home/a.adf", Deed::Look) && may(&read, "/home/a.adf", Deed::Write) && may(&read, places::FLOPPY, Deed::Write));
        // Nothing beside it, no folder, nothing that it hasn't made, and no word of an option.
        assert!(!may(&read, "/home/b.adf", Deed::Read) && !may(&read, "/home/b.adf", Deed::Write) && !may(&read, "/home/a.adf", Deed::Remove) && !may(&read, "/home/x", Deed::Folder) && !may(&read, "/home/secret", Deed::Look));
        assert!(may(&of(&["read", "a"]), "/home/a.scp", Deed::Write));
        // What is written to a disk is only read, also if it is called like a verb.
        let write = of(&["write", "read"]);
        assert!(may(&write, "/home/read", Deed::Read) && !may(&write, "/home/read", Deed::Write) && !may(&write, "/home/write", Deed::Look));
        let convert = of(&["convert", "a.scp", "b.adf"]);
        assert!(may(&convert, "/home/a.scp", Deed::Read) && !may(&convert, "/home/a.scp", Deed::Write) && may(&convert, "/home/b.adf", Deed::Write));
        // Neither what Flyback starts nor what it keeps secret.
        assert!(!may(&of(&["read", "autoexec.sh"]), "/home/autoexec.sh", Deed::Write) && !may(&of(&["write", "/system/ssh/key"]), "/system/ssh/key", Deed::Read));

        // And the drives are all that it reaches, and nobody else reaches them.
        let to = core::net::SocketAddrV4::new(core::net::Ipv4Addr::new(198, 51, 100, 7), 80);
        assert!(read.way(&Way::Floppy) && !read.way(&Way::Tcp(to)) && !read.way(&Way::Listen(80)) && !read.may_ask());
        assert!(!Leave::new("nc", &job(&[])).way(&Way::Floppy));
    }
}
