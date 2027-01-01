//! What an app says about itself, as a text: the one that its author writes is the one in the file. Flyback's own apps are in a list of Flyback's; of all
//! others nobody knows more than this, and nothing of it is believed. What `About::read` lets through can be shown on the screen, be the name of a
//! folder and be counted without a further look. What an app `uses` is only what it may ask a person for.
//!
//! ```
//! let about = flyback_package::about::About::read("
//!     ## A line of its own like this one is for people.
//!     name: notes
//!     title: Notes for the sofa
//!     version: 1.2
//!     author: Somebody
//!     licence: MIT
//!     source: https://example.org/notes
//!     endings: txt md
//!     opens: gopher
//!     option: letters = small *normal large
//!     uses: files internet
//!     memory: 32
//! ").unwrap();
//! assert_eq!((about.name, about.options[0].standard, about.small), ("notes", 1, true));
//! ```

use alloc::vec::Vec;
use core::fmt;

use crate::{CHIP, COLOURS, GIVE, SMALL, WORDS};

/// Bytes of the whole text.
pub const MOST: usize = 4 << 10;
pub const MOST_NAME: usize = 8;
pub const MOST_TITLE: usize = 40;
pub const MOST_VERSION: usize = 16;
/// Of author and licence.
pub const MOST_WORDS: usize = 60;
pub const MOST_SOURCE: usize = 200;
pub const MOST_ENDINGS: usize = 8;
pub const MOST_ENDING: usize = 8;
/// Kinds of links, by their schemes.
pub const MOST_LINKS: usize = 4;
pub const MOST_SCHEME: usize = 12;
pub const MOST_OPTIONS: usize = 8;
pub const MOST_VALUES: usize = 16;
/// Of an option's name and of each of its values.
pub const MOST_VALUE: usize = 16;

/// Folders in Flyback's root, where a running app is one, too. The names of Flyback's own apps and emulators come besides.
const FOLDERS: [&str; 18] = ["apps", "beam", "card", "dev", "firmware", "flyback", "games", "home", "music", "net", "open", "pictures", "programs", "roms", "saves", "ssh", "system", "usb"];
/// No file can be called so on some PCs, whatever its ending.
const DEVICES: [&str; 4] = ["aux", "con", "nul", "prn"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About<'a> {
    /// Small letters and digits, a letter first: the same on every card, however that writes it.
    pub name: &'a str,
    pub title: &'a str,
    pub version: &'a str,
    pub author: &'a str,
    /// Its name. The whole text of it is another part of the file.
    pub licence: &'a str,
    /// Where its source or its author is to be found. Empty: it isn't said.
    pub source: &'a str,
    /// Of files that it opens: small letters and digits.
    pub endings: Vec<&'a str>,
    /// Schemes of links that it can open: `http`. Whether it gets any is up to a person.
    pub opens: Vec<&'a str>,
    /// What stands behind its name is for the app itself: `words: yes`, and whoever opens links takes words.
    pub words: bool,
    pub options: Vec<Choice<'a>>,
    pub uses: Uses,
    /// 32 MB of memory are enough for it, with its program: then it also runs on a Pi with 1 GB. Without a word it has 128.
    pub small: bool,
    /// The first line that this reader doesn't know: it may be for a later Flyback, or a slip of the pen. Whoever makes the file refuses it.
    pub unknown: Option<&'a str>,
}

/// Something that can be set, one of a few words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice<'a> {
    pub name: &'a str,
    pub values: Vec<&'a str>,
    /// Which of them holds if nobody has said anything.
    pub standard: usize,
}

/// What it wants beyond its own folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// Files that nobody has given it.
    pub files: bool,
    pub internet: bool,
    /// The graphics chip.
    pub chip: bool,
    /// To hand over files that it has loaded. A person says yes to each of them.
    pub give: bool,
    /// To look like the shell. Nobody is asked.
    pub colours: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<'a> {
    TooLong,
    /// Of this key there is no line.
    Missing(&'static str),
    Twice(&'a str),
    /// This line can't be like this.
    Line(&'a str),
    /// It uses something that this Flyback doesn't have.
    Newer(&'a str),
}

impl fmt::Display for Error<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::TooLong => write!(f, "longer than {MOST} bytes"),
            Error::Missing(key) => write!(f, "there is no line \"{key}: ...\""),
            Error::Twice(key) => write!(f, "\"{key}\" is there twice"),
            Error::Line(line) => write!(f, "this line can't be like this: {line}"),
            Error::Newer(what) => write!(f, "it wants \"{what}\", which this Flyback doesn't have"),
        }
    }
}

impl core::error::Error for Error<'_> {}

/// Whether two names are the same to a person who only has a glance at them: `rad1o` and `radio`, `PLAYER` and `player`.
pub fn is_alike(a: &str, b: &str) -> bool {
    let glance = |c: u8| match c.to_ascii_lowercase() {
        b'0' => b'o',
        b'1' | b'l' => b'i',
        b'5' => b's',
        b'8' => b'b',
        c => c,
    };
    a.len() == b.len() && a.bytes().map(glance).eq(b.bytes().map(glance))
}

/// Whether an app of somebody else may be called so. `ours`: the names of Flyback's own.
pub fn is_free<'a>(name: &str, ours: impl IntoIterator<Item = &'a str>) -> bool {
    let is_port = name.len() == 4 && matches!(&name.as_bytes()[..3], b"com" | b"lpt") && name.as_bytes()[3].is_ascii_digit();
    !is_port && !FOLDERS.into_iter().chain(DEVICES).chain(ours).any(|n| is_alike(n, name))
}

/// Words for people. They stand in questions that Flyback asks, in quotes: so they are on one line, all of it to be seen, in letters that look like
/// no others, and nothing in them ends the quotes.
fn is_seen(text: &str, most: usize) -> bool {
    let is_letter = |c: char| matches!(c, ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{17f}') && c != '"';
    !text.is_empty() && text.len() <= most && text.trim() == text && !text.contains("  ") && text.chars().all(is_letter)
}

fn is_small(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn is_name(text: &str) -> bool {
    is_small(text, MOST_NAME) && text.as_bytes()[0].is_ascii_lowercase()
}

/// As those of Flyback's own options: small letters, digits and `-`.
fn is_word(text: &str) -> bool {
    (1..=MOST_VALUE).contains(&text.len()) && !text.starts_with('-') && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `letters = small *normal large`: the one with the star holds at first, without one the first.
fn choice(text: &str) -> Option<Choice<'_>> {
    let (name, values) = text.split_once('=')?;
    let name = name.trim();
    let mut choice = Choice { name, values: Vec::new(), standard: 0 };
    let mut starred = false;
    for value in values.split_whitespace() {
        let word = value.strip_prefix('*').unwrap_or(value);
        if word.len() < value.len() {
            if starred {
                return None;
            }
            (choice.standard, starred) = (choice.values.len(), true);
        }
        if !is_word(word) || choice.values.contains(&word) || choice.values.len() == MOST_VALUES {
            return None;
        }
        choice.values.push(word);
    }
    (is_word(name) && choice.values.len() > 1).then_some(choice)
}

/// Different ones, not too many, of small letters.
fn some(text: &str, most: usize, longest: usize) -> Option<Vec<&str>> {
    let mut all = Vec::new();
    for one in text.split_whitespace() {
        if !is_small(one, longest) || all.contains(&one) || all.len() == most {
            return None;
        }
        all.push(one);
    }
    (!all.is_empty()).then_some(all)
}

impl<'a> About<'a> {
    pub fn read(text: &'a str) -> Result<Self, Error<'a>> {
        const SINGLE: [&str; 6] = ["name", "title", "version", "author", "licence", "source"];
        if text.len() > MOST {
            return Err(Error::TooLong);
        }
        let mut single = [None; SINGLE.len()];
        let (mut endings, mut links, mut words, mut options, mut uses, mut small, mut unknown) = (None, None, None, Vec::<Choice>::new(), None, None, None);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let wrong = Error::Line(line);
            let (key, value) = line.split_once(':').map(|(k, v)| (k.trim(), v.trim())).ok_or(wrong)?;
            if let Some(i) = SINGLE.iter().position(|k| *k == key) {
                let good = match key {
                    "name" => is_name(value),
                    "title" => is_seen(value, MOST_TITLE),
                    "version" => is_seen(value, MOST_VERSION),
                    "source" => is_seen(value, MOST_SOURCE) && value.is_ascii(),
                    _ => is_seen(value, MOST_WORDS),
                };
                if !good {
                    return Err(wrong);
                }
                if single[i].replace(value).is_some() {
                    return Err(Error::Twice(key));
                }
                continue;
            }
            match key {
                "endings" => {
                    if endings.replace(some(value, MOST_ENDINGS, MOST_ENDING).ok_or(wrong)?).is_some() {
                        return Err(Error::Twice(key));
                    }
                }
                "opens" => {
                    let all = some(value, MOST_LINKS, MOST_SCHEME).filter(|all| all.iter().all(|s| s.as_bytes()[0].is_ascii_lowercase())).ok_or(wrong)?;
                    if links.replace(all).is_some() {
                        return Err(Error::Twice(key));
                    }
                }
                "words" => {
                    let takes = match value {
                        "yes" => true,
                        "no" => false,
                        _ => return Err(wrong),
                    };
                    if words.replace(takes).is_some() {
                        return Err(Error::Twice(key));
                    }
                }
                "option" => {
                    let new = choice(value).filter(|_| options.len() < MOST_OPTIONS).ok_or(wrong)?;
                    if options.iter().any(|o| o.name == new.name) {
                        return Err(Error::Twice(new.name));
                    }
                    options.push(new);
                }
                "uses" => {
                    let mut all = Uses::default();
                    for word in value.split_whitespace() {
                        *match word {
                            "files" => &mut all.files,
                            "internet" => &mut all.internet,
                            "chip" => &mut all.chip,
                            "give" => &mut all.give,
                            "colours" => &mut all.colours,
                            _ => return Err(Error::Newer(word)),
                        } = true;
                    }
                    if uses.replace(all).is_some() {
                        return Err(Error::Twice(key));
                    }
                }
                "memory" => {
                    let is_small = match value {
                        "32" => true,
                        "128" => false,
                        _ => return Err(Error::Newer(value)),
                    };
                    if small.replace(is_small).is_some() {
                        return Err(Error::Twice(key));
                    }
                }
                _ => unknown = unknown.or(Some(line)),
            }
        }
        let [name, title, version, author, licence, source] = single;
        let there = |i: usize, value: Option<&'a str>| value.ok_or(Error::Missing(SINGLE[i]));
        Ok(Self {
            name: there(0, name)?, title: there(1, title)?, version: there(2, version)?, author: there(3, author)?, licence: there(4, licence)?, source: source.unwrap_or_default(),
            endings: endings.unwrap_or_default(), words: words.unwrap_or(false) || links.is_some(), opens: links.unwrap_or_default(), options, uses: uses.unwrap_or_default(), small: small.unwrap_or(false), unknown,
        })
    }

    /// The bits of `Parts::needs` that its file has to have for this.
    pub fn needs(&self) -> u32 {
        [(self.uses.chip, CHIP), (self.small, SMALL), (self.words, WORDS), (self.uses.give, GIVE), (self.uses.colours, COLOURS)].iter().filter(|n| n.0).map(|n| n.1).sum()
    }
}
