//! Whether a line that somebody offers can work here: the shell's own syntax, its commands with their options, and folders that are there.

use crate::{commands::unknown, errand::talk::About, parse::Word, path, syntax::{self, Command, List, Redirect, UNKNOWN, said}, table};
use alloc::{format, string::String, vec::Vec};

/// Lines of one answer, and letters of one.
pub const MOST: usize = 5;
const LONGEST: usize = 300;
/// What is always there, also if the card can't be read now.
const TOPS: [&str; 15] = ["games", "roms", "saves", "music", "pictures", "apps", "home", "tmp", "usb", "net", "dev", "open", "card", "system", "config.txt"];

/// Whether it can stand in the line at all: for the shell, which believes nobody.
pub fn is_line(line: &str) -> bool {
    !line.trim().is_empty() && line.chars().count() <= LONGEST && flyback_classic::text::clean(line) == line && read(line).is_ok()
}

/// Letters and lines of a text that he writes: somebody has to read it before.
const LARGEST: usize = 6000;
const ROWS: usize = 150;

/// Whether a text of his may be written there at all, for the shell as well.
pub fn is_file(path: &str, text: &str) -> bool {
    let is_there = ["/home", "/tmp"].iter().any(|f| path::inside(path, f).is_some_and(|rest| !rest.is_empty()));
    let is_clean = |line: &str| flyback_classic::text::clean(line) == line;
    is_there && path::whole("/", path) == path && is_clean(path) && !crate::deed::is_secret(path) && !text.trim().is_empty() && text.len() <= LARGEST && text.lines().count() <= ROWS && text.split('\n').all(is_clean)
}

/// At the prompt a quote may stay open. Here that is a mistake.
fn read(line: &str) -> Result<List, String> {
    syntax::parse(line, false)?;
    syntax::parse(line, true)
}

/// Whether a command in there is `ask`, also one whose words are taken: `$(ask ...)`.
fn asks(list: &List) -> bool {
    let word = |w: &syntax::Word| w.iter().any(|p| matches!(p, syntax::Piece::Run { list, .. } if asks(list)));
    let stage = |s: &syntax::Stage| match &s.command {
        Command::Simple { assigns, words } => words.first().is_some_and(|w| said(w).text == "ask") || words.iter().any(word) || assigns.iter().any(|a| word(&a.word)),
        Command::If { arms, or_else } => arms.iter().flat_map(|a| [&a.0, &a.1]).chain(or_else).any(|l| asks(l)),
        Command::For { body, .. } | Command::Count { body, .. } | Command::Group(body) | Command::Sub(body) => asks(body),
        Command::While { test, body, .. } => asks(test) || asks(body),
        Command::Case { arms, .. } => arms.iter().any(|a| asks(&a.1)),
        Command::Function(..) | Command::Math(_) | Command::Test(_) => false,
    };
    list.iter().flat_map(|c| core::iter::once(&c.first).chain(c.rest.iter().map(|r| &r.1))).flat_map(|p| &p.stages).any(|s| stage(s))
}

/// What stands for a name that he doesn't know, as `/usb/NAME`.
pub fn blank(line: &str) -> Option<&'static str> {
    let words = line.split(|c: char| !c.is_alphanumeric());
    words.into_iter().find_map(|w| ["NAME", "FOLDER", "FILE", "GAME", "SHARE", "ADDRESS", "USER", "STICK"].into_iter().find(|b| *b == w))
}

/// What there is besides the commands.
#[derive(Default)]
pub struct Known {
    /// Apps, scripts and settings: their names begin a line, too.
    names: Vec<String>,
    tops: Vec<String>,
    sticks: Vec<String>,
    shares: Vec<String>,
    modes: Vec<String>,
}

impl Known {
    pub fn new(about: &About) -> Self {
        Self { names: about.programs.iter().chain(&about.settings).cloned().collect(), tops: about.tops.clone(), sticks: about.sticks.clone(), shares: about.shares.clone(), modes: about.modes.clone() }
    }

    /// Why not, for him.
    pub fn check(&self, line: &str) -> Result<(), String> {
        if !is_line(line) {
            return Err(read(line).err().unwrap_or_else(|| "one short line, please".into()));
        }
        self.list(&read(line)?)
    }

    /// A text, and if it is a script whether that can work.
    pub fn file(&self, path: &str, text: &str) -> Result<(), String> {
        if !is_file(path, text) {
            return Err(format!("FILE writes one text of at most {ROWS} lines below /home, like FILE /home/bin/tidy.sh"));
        }
        if path::name(path).to_ascii_lowercase().ends_with(".sh") {
            let list = read(text)?;
            if asks(&list) {
                return Err("in a script ask asks you and not the person. For the person's words: read -p \"Your name? \" name".into());
            }
            self.list(&list)
        } else {
            Ok(())
        }
    }

    fn list(&self, list: &List) -> Result<(), String> {
        for stage in list.iter().flat_map(|c| core::iter::once(&c.first).chain(c.rest.iter().map(|r| &r.1))).flat_map(|p| &p.stages) {
            for r in &stage.redirects {
                if let Redirect::In(w) | Redirect::Out(w, _) | Redirect::Error(w, _) | Redirect::Both(w, _) = r {
                    self.place(&said(w))?;
                }
            }
            match &stage.command {
                Command::Simple { words, .. } => self.command(words)?,
                Command::If { arms, or_else } => {
                    arms.iter().flat_map(|a| [&a.0, &a.1]).chain(or_else).try_for_each(|l| self.list(l))?;
                }
                Command::For { body, .. } | Command::Count { body, .. } | Command::Group(body) | Command::Sub(body) => self.list(body)?,
                Command::While { test, body, .. } => self.list(test).and_then(|()| self.list(body))?,
                Command::Case { arms, .. } => arms.iter().try_for_each(|a| self.list(&a.1))?,
                Command::Function(..) | Command::Math(_) | Command::Test(_) => (),
            }
        }
        Ok(())
    }

    fn command(&self, words: &[syntax::Word]) -> Result<(), String> {
        let mut words: Vec<Word> = words.iter().map(said).collect();
        words.iter().skip(1).try_for_each(|w| self.place(w))?;
        let Some(first) = words.first().cloned() else { return Ok(()) };
        if matches!(&*first.text, ":" | "[") {
            return Ok(());
        }
        // Only the run knows what it is.
        if first.text.contains(UNKNOWN) {
            return Ok(());
        }
        if first.text.starts_with(['/', '~', '.']) && first.text != "." {
            return self.place(&first);
        }
        let is_open = |w: &Word| matches!(&*w.text, "-exec" | "-ok" | "-execdir");
        if let Some(at) = words.iter().position(is_open).filter(|_| first.text == "find") && !words[at..].iter().any(|w| matches!(&*w.text, ";" | "+")) {
            return Err("the command behind -exec ends with \\; and the stroke before it belongs to it: find /home -name \"*.txt\" -exec wc -l {} \\;".into());
        }
        match table::resolve(&mut words, true) {
            Some(known) if matches!(known.name, "geometry" | "shape") && self.is_no_mode(&words) => Err(format!("{} begins with a mode or with what is to change: {}", known.name, known.usage)),
            Some(known) if known.name == "cp" && nested(&words).is_some() => Err(nested(&words).unwrap_or_default()),
            Some(known) if matches!(known.name, "cp" | "mv") && let Some(place) = self.bare(&words) => Err(format!("that makes a file called {}: the place is {place}", path::name(&place))),
            Some(_) if let Some(new) = table::old(&words) => Err(format!("that is now {new}")),
            Some(known) => match known.take(words.split_off(1))?.0.iter().find(|f| known.is_rash(f.0)) {
                // Before something is lost Flyback asks, whoever had the idea.
                Some(rash) => Err(format!("{} without -{}, so that Flyback asks first", known.name, rash.0)),
                None => Ok(()),
            },
            None if self.names.iter().any(|n| path::same(n, &first.text)) => Ok(()),
            None => Err(unknown(&first.text)),
        }
    }

    /// `cp a HOLIDAY`, and the stick of this name is in.
    fn bare(&self, words: &[Word]) -> Option<String> {
        let to = words.iter().skip(1).filter(|w| !w.text.starts_with('-')).nth(1).and(words.last())?.text.trim_end_matches('/');
        let of = |all: &[String], top: &str| all.iter().find(|n| path::same(n, to)).map(|n| format!("/{top}/{n}"));
        of(&self.sticks, "usb").or_else(|| of(&self.shares, "net"))
    }

    /// `geometry 0`: what would that be.
    fn is_no_mode(&self, words: &[Word]) -> bool {
        let Some(first) = words.get(1).map(|w| w.text.as_str()) else { return false };
        let parts = table::find(&words[0].text).map_or("", |c| c.words);
        !self.modes.is_empty() && !first.starts_with('-') && !parts.split(' ').chain(self.modes.iter().map(String::as_str)).any(|n| path::same(n, first))
    }

    /// Folders of other systems (`/mnt`, `/Users`), and sticks that aren't there.
    fn place(&self, word: &Word) -> Result<(), String> {
        let Some(whole) = word.text.strip_prefix('/').filter(|w| !w.is_empty()) else { return Ok(()) };
        let mut parts = whole.split('/');
        let top = parts.next().unwrap_or_default();
        // A pattern or a value may be anything; `/word` of `sed` and `find` isn't a place either.
        let is_plain = !whole.contains(['*', '?', '[', UNKNOWN, ' ']) || whole.contains('/');
        if is_plain && !top.contains(['*', '?', '[', UNKNOWN]) && !TOPS.iter().any(|t| path::same(t, top)) && !self.tops.iter().any(|t| path::same(t, top)) {
            return Err(format!("there is no /{top} here"));
        }
        let name = parts.next().unwrap_or_default();
        let (all, what) = if path::same(top, "usb") { (&self.sticks, "sticks that are in") } else if path::same(top, "net") { (&self.shares, "drives of the network") } else { return Ok(()) };
        if !name.is_empty() && !name.contains(['*', '?', '[', UNKNOWN]) && !all.is_empty() && !all.iter().any(|s| path::same(s, name)) {
            return Err(format!("the {what} are called {}", all.join(", ")));
        }
        Ok(())
    }
}

/// `cp -r /usb/NAME/music /music` makes /music/music. Each model falls for it.
fn nested(words: &[Word]) -> Option<String> {
    // Without -r it is a file, and may have the same name there.
    words.iter().find(|w| w.text.starts_with('-') && w.text.contains(['r', 'R', 'a']))?;
    let names: Vec<&str> = words.iter().skip(1).filter(|w| !w.text.starts_with('-')).map(|w| w.text.trim_end_matches('/')).collect();
    let [from, to] = names[..] else { return None };
    let last = from.rsplit('/').next()?;
    let (above, name) = to.strip_prefix('/')?.rsplit_once('/').unwrap_or(("", to.strip_prefix('/')?));
    (from.contains('/') && from != to && !name.is_empty() && path::same(name, last)).then(|| format!("that makes {to}/{last}. To put it into the {to} that is there: cp -r {from} /{above}, and for some of its files cp {from}/*.END {to}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_works_here() {
        let about = About { sticks: ["SANDISK".into()].into(), shares: ["attic".into()].into(), modes: ["288p50".into()].into(), tops: ["work".into()].into(), programs: ["ringlet".into()].into(), settings: ["volume".into()].into(), ..About::default() };
        let known = Known::new(&about);
        for line in [
            "df", "rm -r /home/x", "tar -xf a.tar", "ls -lt /home", "dir", "cp -r /pictures /usb/SANDISK", "cp -r /usb/SANDISK/games /", "cp -r /usb/SANDISK/games/* /games", "cp /usb/SANDISK/a.sid /music", "cp '/games/c64/A B.d64' /usb/sandisk/", "set volume 40", "volume = 40", "ringlet", "for f in *.d64; do echo \"$f\"; done", "ls /work | grep -i x > /tmp/a",
            "x=$(ls /games); echo $x", "/games/c64/a.d64", "sed 's/a/b/' x", "wifi join", "find / -name '*.d64'", "ls /usb", "ls /usb/*", "if [ -e /home/a ]; then cat /home/a; fi", "$x a", "ls /net/attic/x", "geometry width 1", "geometry 288p50 x 2", "shape left 0", "geometry",
        ] {
            assert_eq!(known.check(line), Ok(()), "{line}");
        }
        for (line, why) in [
            ("apt install x", "no such command"), ("ls --human", "there is no --human"), ("format 1 exfat A", "that is now format -t"), ("reset new", "that is now reset -n"), ("ls -Q", "there is no -Q"), ("cp a /usb/STICK", "are called SANDISK"), ("ls /mnt/usb", "no /mnt"), ("ls /net/nas", "are called attic"), ("geometry 0", "begins with a mode"), ("geometry 240p", "begins with a mode"), ("cat a > /Users/x", "no /Users"), ("sudo rm a", "only one user"),
            ("for f in a; do nonsense; done", "no such command"), ("df | pbcopy", "no such command"), ("rm -rf /games", "without -f"), ("cp -f a b", "without -f"), ("unzip -o a", "without -o"), ("cp -r /usb/SANDISK/games /games", "cp -r /usb/SANDISK/games /"), ("cp -r /net/attic/a/SNES /games/snes", "/SNES /games, and"), ("cp /home/a.txt SANDISK", "the place is /usb/SANDISK"), ("echo 'a", ""), ("", ""), ("a\nb", ""), ("ls \u{1b}[2J", ""), ("ls \u{202e}x", ""),
        ] {
            let said = known.check(line);
            assert!(said.as_ref().is_err_and(|s| s.contains(why)), "{line}: {said:?}");
        }
        assert!(known.check(&format!("echo {}", "x".repeat(400))).is_err());
        // Without a stick any name stands for the one that will be there.
        assert_eq!(Known::default().check("ls /usb/NAME"), Ok(()));
    }
}
