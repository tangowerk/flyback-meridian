//! How a line could go on: names of commands, settings, files.

use crate::{
    commands::{COMMANDS, GRAMMAR, is_script},
    parse::{self, Mark},
    path,
    script::QUICK,
};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::{Entry, Kind, Zone};

/// The word in front of the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Where it starts, in characters.
    start: usize,
    text: String,
    /// Of its command; empty: it is the command itself.
    command: String,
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
    Some(Spot { start, text, command })
}

impl Spot {
    fn wants_words(&self) -> bool {
        matches!(self.command.as_str(), "" | "help" | "set" | "zone") && !self.text.contains('/')
    }

    /// Apps, songs and pictures may be meant from any folder.
    pub fn wants_apps(&self) -> bool {
        self.command == "run" && !self.text.contains('/')
    }

    /// The folder whose entries could be meant.
    pub fn folder(&self, here: &str) -> String {
        let dir = self.text.rfind('/').map_or("", |i| &self.text[..=i]);
        path::whole(here, dir)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn candidates(&self, settings: &[&str], entries: &[Entry]) -> Vec<Candidate> {
        let mut all = Vec::new();
        if self.wants_words() {
            if self.command == "zone" {
                let fitting = Zone::NAMED.iter().filter(|z| path::behind(z.0, &self.text).is_some());
                return fitting.map(|z| Candidate { text: z.0.into(), open: false }).collect();
            }
            let topics = GRAMMAR.iter().filter(|_| self.command == "help").flat_map(|g| g.0.split(' '));
            let commands = COMMANDS.iter().chain(QUICK).map(|c| c.0).chain(topics).filter(|_| self.command != "set");
            let settings = settings.iter().copied().filter(|_| self.command != "help");
            let fitting = commands.chain(settings).filter(|c| path::behind(c, &self.text).is_some());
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
            "cd" | "mkdir" => e.kind == Kind::Folder,
            "run" => matches!(e.kind, Kind::Folder | Kind::Game | Kind::State) || is_script(&e.name),
            _ => true,
        };
        let fitting = entries.iter().filter(fits).filter(|e| path::behind(&e.name, start).is_some() && (start.starts_with('.') || !path::is_hidden(&e.name)));
        all.extend(fitting.map(|e| {
            let open = e.kind == Kind::Folder;
            Candidate { text: format!("{dir}{}{}", e.name, if open { "/" } else { "" }), open }
        }));
        all
    }

    /// The whole line and its cursor, with the word changed.
    fn with(&self, line: &str, cursor: usize, c: &Candidate) -> (String, usize) {
        let before: String = line.chars().take(self.start).collect();
        let after: String = line.chars().skip(cursor).collect();
        let mut new = before + &parse::quote(&c.text, c.open);
        if !c.open && !after.starts_with(' ') {
            new.push(' ');
        }
        let cursor = new.chars().count();
        (new + &after, cursor)
    }

    /// Lines for Tab, one after the other. If all go on with the same letters, first the line with these.
    pub fn lines(&self, line: &str, cursor: usize, settings: &[&str], entries: &[Entry]) -> Vec<(String, usize)> {
        let all = self.candidates(settings, entries);
        let mut lines: Vec<_> = all.iter().map(|c| self.with(line, cursor, c)).collect();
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
    pub fn hint(&self, line: &str, settings: &[&str], entries: &[Entry]) -> Option<(String, String)> {
        let all = self.candidates(settings, entries);
        let first = all.iter().find(|c| c.text.chars().count() > self.text.chars().count())?;
        let rest = path::behind(&first.text, &self.text)?;
        Some((rest.into(), self.with(line, line.chars().count(), first).0.trim_end().into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry { name: name.into(), kind, size: 1, time: 0, picture: None }
    }

    fn all(line: &str) -> Vec<String> {
        let entries = [entry("My Games", Kind::Folder), entry("My Songs", Kind::Folder), entry("mirror.txt", Kind::File), entry("Über.d64", Kind::Game)];
        let n = line.chars().count();
        spot(line).unwrap().lines(line, n, &["volume"], &entries).into_iter().map(|l| l.0).collect()
    }

    #[test]
    fn lines() {
        assert_eq!(all("vo"), ["volume "]);
        assert_eq!(all("ls | gr"), ["ls | grep "]);
        assert_eq!(all("run ü"), ["run Über.d64 "]);
        assert_eq!(all("ls MY"), ["ls \"My ", "ls \"My Games/", "ls \"My Songs/"]);
        assert_eq!(all("ls \"my g"), ["ls \"My Games/"]);
        assert_eq!(all("cd mi"), [""; 0]);
        assert_eq!(all("cat a/mi"), ["cat a/mirror.txt "]);
        assert_eq!(all("echo x > mi"), ["echo x > mirror.txt "]);
        assert_eq!(all("ls ~"), ["ls ~/"]);
        assert_eq!(all("help mk"), ["help mkdir "]);
        assert_eq!(all("zone c"), ["zone cet "]);
        assert_eq!(all("help wh"), ["help while "]);
        assert_eq!(all("for f in *; do pw"), ["for f in *; do pwd "]);
        assert_eq!(all("x=$(pw"), ["x=$(pwd "]);
        assert_eq!(all("mirr"), ["mirror.txt "]);
        assert_eq!(all("he"), ["hex ", "head ", "help "]);
    }

    #[test]
    fn hints() {
        let entries = [entry("My Games", Kind::Folder)];
        let s = spot("ls my").unwrap();
        assert_eq!(s.hint("ls my", &[], &entries), Some((" Games/".into(), "ls \"My Games/".into())));
        assert_eq!((s.folder("/a"), spot("ls ../x/y").unwrap().folder("/a/b")), ("/a".into(), "/a/x".into()));
    }
}
