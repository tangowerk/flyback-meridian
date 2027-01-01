//! How a line could go on: names of commands, settings, files.

use crate::{
    commands::is_script,
    parse::{self, Mark},
    path,
    table::{self, PAGES, TABLE},
};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Entry, Kind};

/// So many lines are offered one after the other.
const MOST: usize = 1000;

/// The word in front of the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Where it starts, in characters.
    start: usize,
    text: String,
    /// Of its command; empty: it is the command itself.
    command: String,
    /// The first word after the command, if this isn't it, and the second one.
    about: String,
    next: String,
    /// The one in front of this.
    last: String,
    /// Words between them.
    before: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Names {
    Options,
    Values(String),
    /// Of a setting: behind so many others, of which this is the first.
    Words { of: String, first: String, before: usize },
    Dial,
    /// Of the picture.
    Modes,
}

/// `text`: the word without quotes. `open`: it goes on, a folder.
struct Candidate {
    text: String,
    open: bool,
}

/// `before`: the line up to the cursor.
pub fn spot(before: &str) -> Option<Spot> {
    let tokens = parse::tokens(before);
    let end = before.chars().count();
    let last = tokens.last().filter(|t| t.mark == Mark::Word && t.end == end);
    let (start, text) = last.map_or((end, String::new()), |t| (t.start, t.text.clone()));
    let earlier = &tokens[..tokens.len() - last.is_some() as usize];
    let stage = earlier.iter().rposition(|t| t.mark != Mark::Word).map_or(0, |i| i + 1);
    let command = match earlier.get(stage) {
        Some(t) => t.text.to_lowercase(),
        // Behind a pipe comes a command, behind > a file.
        None if stage == 0 || earlier[stage - 1].mark == Mark::Pipe => String::new(),
        None => ">".into(),
    };
    let word = |i: usize| earlier.get(stage + i).map_or(String::new(), |t| t.text.to_lowercase());
    let (about, next) = (word(1), word(2));
    let last = if earlier.len() > stage + 1 { word(earlier.len() - stage - 1) } else { String::new() };
    Some(Spot { start, text, command, about, next, last, before: earlier.len().saturating_sub(stage + 1) })
}

impl Spot {
    fn wants_words(&self) -> bool {
        matches!(self.command.as_str(), "" | "help" | "set") && !self.text.contains('/')
    }

    /// What a line begins with, or the part behind a pipe.
    pub fn is_command(&self) -> bool {
        self.command.is_empty() && !self.text.contains('/')
    }

    /// Apps, songs and pictures may be meant from any folder.
    pub fn wants_apps(&self) -> bool {
        self.command == "run" && !self.text.contains('/')
    }

    /// The name of something that is open.
    fn wants_open(&self) -> bool {
        (matches!(self.command.as_str(), "go" | "stop") || matches!(self.command.as_str(), "save" | "load") && self.before == 1) && !self.text.contains('/')
    }

    /// The name of a stick or of storage in the network, without its folder: that folder.
    fn wants_storage(&self) -> Option<&'static str> {
        match self.command.as_str() {
            _ if self.text.contains('/') => None,
            "eject" | "bootdisk" | "format" => Some("/usb"),
            "home" if self.before == 1 && self.about == "set" => Some("/usb"),
            "umount" => Some(crate::share::NET),
            _ => None,
        }
    }

    /// Names that are in no folder: settings of the guest and their values, and who is in the list of `dial`.
    pub fn names(&self, settings: &[&str]) -> Option<Names> {
        match (self.command.as_str(), self.before) {
            ("option", 0) => Some(Names::Options),
            ("option", 1) => Some(Names::Values(self.about.clone())),
            ("set", 1..) => Some(Names::Words { of: self.about.clone(), first: self.next.clone(), before: self.before - 1 }),
            ("dial", 0) => Some(Names::Dial),
            ("mode" | "geometry" | "shape", 0) => Some(Names::Modes),
            ("mode", 1) if self.about == "-s" => Some(Names::Modes),
            ("dial", 1) if self.about == "remove" => Some(Names::Dial),
            (name, before) if table::find(name).is_none() && settings.iter().any(|s| path::same(s, name)) => Some(Names::Words { of: name.into(), first: self.about.clone(), before }),
            _ => None,
        }
    }

    /// The folder whose entries could be meant.
    pub fn folder(&self, here: &str) -> String {
        if self.wants_open() {
            return "/open".into();
        }
        if let Some(folder) = self.wants_storage() {
            return folder.into();
        }
        let dir = self.text.rfind('/').map_or("", |i| &self.text[..=i]);
        path::whole(here, dir)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn candidates(&self, settings: &[&str], entries: &[Entry], root: bool, most: usize) -> Vec<Candidate> {
        let mut all: Vec<Candidate> = Vec::new();
        let fits = |entries: &[Entry]| entries.iter().filter(|e| path::behind(&e.name, &self.text).is_some()).map(|e| Candidate { text: e.name.clone(), open: false }).collect::<Vec<_>>();
        let known = table::find(&self.command);
        if let Some(known) = known.filter(|_| self.text.starts_with('-')) {
            let names = known.shown().flat_map(|o| o.0.split(' ')).filter(|n| path::behind(n, &self.text).is_some());
            all.extend(names.chain(["--help"]).filter(|n| n.starts_with('-') && path::behind(n, &self.text).is_some()).map(|n| Candidate { text: n.into(), open: false }));
            return all;
        }
        // What an option can be: `-t fat32|exfat`. A value of another kind is nobody's guess, unless files may stand here.
        let values = known.and_then(|k| k.shown().find(|o| o.0.split(' ').any(|n| n.starts_with('-') && n == self.last))?.0.split(' ').next_back()).filter(|v| v.contains('|'));
        let second = match (self.command.as_str(), self.about.as_str()) {
            _ if values.is_some() => values.unwrap_or_default(),
            _ if self.before != 1 => "",
            ("home", "set") => "card",
            ("allow", "set") => "weather|radio",
            ("mode", "-s") => "none",
            _ => "",
        };
        all.extend(second.split('|').filter(|w| !w.is_empty() && path::behind(w, &self.text).is_some()).map(|w| Candidate { text: w.into(), open: false }));
        if values.is_some() {
            return all;
        }
        if let Some(known) = known.filter(|c| !self.wants_open() && self.wants_storage().is_none() && !c.takes_files() && self.command != "set") {
            // Of several names with a value each, and a mode before them.
            let is_name = || matches!(known.name, "geometry" | "shape") && self.before % 2 == !known.words.split(' ').any(|w| path::same(w, &self.about)) as usize;
            let fitting = known.words.split(' ').filter(|w| !w.is_empty() && (self.before == 0 || is_name()) && path::behind(w, &self.text).is_some());
            all.extend(fitting.map(|w| Candidate { text: w.into(), open: false }));
            if self.names(settings).is_some() {
                all.extend(fits(entries));
            }
            return all;
        }
        if let Some(Names::Words { .. }) = self.names(settings) {
            all.extend(fits(entries));
            return all;
        }
        if self.wants_words() {
            if self.before > 0 {
                return all;
            }
            let groups = TABLE.iter().map(|g| g.0).chain(["all"]).filter(|_| self.command == "help");
            let topics = PAGES.iter().filter(|_| self.command == "help").flat_map(|g| g.0.split(' '));
            let commands = table::all().map(|c| c.name).chain(topics).filter(|_| self.command != "set");
            let fitting = commands.chain(settings.iter().copied()).chain(groups).filter(|c| path::behind(c, &self.text).is_some());
            all.extend(fitting.map(|c| Candidate { text: c.into(), open: false }));
            if !all.is_empty() || !self.command.is_empty() || self.is_empty() {
                return all;
            }
        }
        if self.text == "~" {
            return Vec::from([Candidate { text: "~/".into(), open: true }]);
        }
        let (dir, start) = self.text.split_at(self.text.rfind('/').map_or(0, |i| i + 1));
        let fits = |e: &&Entry| match self.command.as_str() {
            "cd" | "mkdir" | "eject" | "umount" | "format" | "home" | "bootdisk" => e.kind == Kind::Folder,
            "run" => matches!(e.kind, Kind::Folder | Kind::Game | Kind::State) || is_script(&e.name),
            _ => true,
        };
        let fitting = entries.iter().filter(fits).filter(|e| path::behind(&e.name, start).is_some() && (start.starts_with('.') || !path::is_hidden(&e.name)) && !(root && start.is_empty() && flyback_home::places::is_inner(&e.name)));
        all.extend(fitting.take(most).map(|e| {
            let open = e.kind == Kind::Folder && !self.wants_open() && self.wants_storage().is_none();
            Candidate { text: format!("{dir}{}{}", e.name, if open { "/" } else { "" }), open }
        }));
        all
    }

    /// The whole line and its cursor, with the word changed.
    fn with(&self, line: &str, cursor: usize, c: &Candidate) -> (String, usize) {
        let before: String = line.chars().take(self.start).collect();
        let after: String = line.chars().skip(cursor).collect();
        // Options are none with quotes.
        let mut new = if self.text.starts_with('-') { before + &c.text } else { before + &parse::quote(&c.text, c.open) };
        if !c.open && !after.starts_with(' ') {
            new.push(' ');
        }
        let cursor = new.chars().count();
        (new + &after, cursor)
    }

    /// Lines for Tab, one after the other. `root`: the entries are those of the root, where some aren't the user's. If all go on with the same letters, first the line with these.
    pub fn lines(&self, line: &str, cursor: usize, settings: &[&str], entries: &[Entry], root: bool) -> Vec<(String, usize)> {
        let all = self.candidates(settings, entries, root, usize::MAX);
        let mut lines: Vec<_> = all.iter().take(MOST).map(|c| self.with(line, cursor, c)).collect();
        if let [first, _, ..] = &all[..] {
            let mut common = first.text.chars().count();
            for c in &all {
                common = common.min(first.text.chars().zip(c.text.chars()).take_while(|(a, b)| path::low(*a) == path::low(*b)).count());
            }
            if common > self.text.chars().count() {
                let text = first.text.chars().take(common).collect();
                lines.insert(0, self.with(line, cursor, &Candidate { text, open: true }));
            }
        }
        lines
    }

    /// The rest of the first one, and the whole line with it.
    pub fn hint(&self, line: &str, settings: &[&str], entries: &[Entry], root: bool) -> Option<(String, String)> {
        // Which option is nobody's guess.
        if self.text == "-" {
            return None;
        }
        // Shorter than what is typed is none, and as long only the same with other letters.
        let all = self.candidates(settings, entries, root, 10);
        let first = all.iter().find(|c| c.text.chars().count() > self.text.chars().count())?;
        let rest = path::behind(&first.text, &self.text)?;
        Some((rest.into(), self.with(line, line.chars().count(), first).0.trim_end().into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry { name: name.into(), kind, size: 1, time: 0 }
    }

    fn all(line: &str) -> Vec<String> {
        let entries = [entry("My Games", Kind::Folder), entry("My Songs", Kind::Folder), entry("mirror.txt", Kind::File), entry("Über.d64", Kind::Game)];
        let n = line.chars().count();
        spot(line).unwrap().lines(line, n, &["volume"], &entries, false).into_iter().map(|l| l.0).collect()
    }

    #[test]
    fn lines() {
        assert_eq!(all("vo"), ["volume "]);
        assert_eq!(all("ls | gre"), ["ls | grep "]);
        assert_eq!(all("run ü"), ["run Über.d64 "]);
        assert_eq!(all("ls MY"), ["ls \"My ", "ls \"My Games/", "ls \"My Songs/"]);
        assert_eq!(all("ls \"my g"), ["ls \"My Games/"]);
        assert_eq!(all("cd mi"), [""; 0]);
        assert_eq!(all("eject \"my g"), ["eject \"My Games\" "]);
        assert_eq!(all("cat a/mi"), ["cat a/mirror.txt "]);
        assert_eq!(all("echo x > mi"), ["echo x > mirror.txt "]);
        assert_eq!(all("ls ~"), ["ls ~/"]);
        assert_eq!(all("help mkdir"), ["help mkdir "]);
        assert_eq!(all("zone c"), ["zone cet "]);
        assert_eq!(all("tee -"), ["tee -a ", "tee --help "]);
        assert_eq!(all("sort --h"), ["sort --help "]);
        assert_eq!(all("help whil"), ["help while "]);
        for (line, whole) in [
            ("help vo", "help volume "), ("format -t ex", "format -t exfat "), ("mode --", "mode --help "), ("home s", "home set "), ("home set ca", "home set card "), ("allow set we", "allow set weather "), ("tftp pu", "tftp put "), ("mode -s no", "mode -s none "), ("dial l", "dial list "), ("bluetooth rem", "bluetooth remove "), ("help net", "help network "), ("set vo", "set volume "), ("ssh pa", "ssh pair "), ("dial a", "dial add "), ("geometry wi", "geometry width "), ("geometry x 2 h", "geometry x 2 height "), ("geometry 576i50 h", "geometry 576i50 height "), ("shape pin", "shape pincushion "), ("stop \"my g", "stop \"My Games\" "),
        ] {
            assert_eq!(all(line), [whole], "{line}");
        }
        // No files where none are meant.
        for line in ["ping m", "geometry x ", "geometry 576i50 x ", "geometry x 2 y ", "ssh me@there m", "date ", "zone cet "] {
            assert_eq!(all(line), [""; 0], "{line}");
        }
        // Behind a setting are its words, and whoever asks brings these instead of files.
        for (line, before) in [("volume ", 0), ("set volume ", 0), ("volume pitch 3 ", 2)] {
            assert!(matches!(spot(line).unwrap().names(&["volume"]), Some(Names::Words { of, before: n, .. }) if of == "volume" && n == before), "{line}");
        }
        assert_eq!(spot("stop my").unwrap().folder("/a"), "/open");
        assert_eq!(all("for f in *; do pw"), ["for f in *; do pwd "]);
        assert_eq!(all("x=$(pw"), ["x=$(pwd "]);
        assert_eq!(all("mirr"), ["mirror.txt "]);
        assert_eq!(all("he"), ["help ", "head ", "hex "]);
    }

    #[test]
    fn hints() {
        let entries = [entry("My Games", Kind::Folder)];
        let s = spot("ls my").unwrap();
        assert_eq!(s.hint("ls my", &[], &entries, false), Some((" Games/".into(), "ls \"My Games/".into())));
        assert_eq!((s.folder("/a"), spot("ls ../x/y").unwrap().folder("/a/b")), ("/a".into(), "/a/x".into()));
    }
}
