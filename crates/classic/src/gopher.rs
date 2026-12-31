//! Gopher (RFC 1436): one line goes there, a menu, a text or a file comes back, and that was it.

use crate::{Lines, escaped, gemini, place, text::{self, decode}, unescaped};
use alloc::{format, string::String, vec::Vec};

pub const PORT: u16 = 70;
/// Of a line in a menu, and lines in one.
const LONGEST: usize = 2000;
pub const MOST_ITEMS: usize = 10_000;
/// What is sent there.
const MOST_SENT: usize = 1000;

/// What is behind a line of a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Menu,
    Text,
    /// Wants a word first.
    Search,
    Picture,
    Sound,
    /// Anything else that is a file.
    File,
    /// A page of the web, as a file.
    Page,
    Telnet,
    /// Only a line to be read.
    Words,
    Fault,
    /// Somewhere in Gemini: what it is only its server knows. The others are lines of a page there.
    Gemini,
    Heading,
    Quote,
    /// Isn't joined with the next one.
    Line,
    /// Its places count, not its words.
    Drawn,
}

pub fn kind(letter: char) -> Kind {
    match letter {
        '1' => Kind::Menu,
        '0' | 'M' => Kind::Text,
        '7' => Kind::Search,
        'g' | 'I' | 'p' | ':' => Kind::Picture,
        's' | '<' => Kind::Sound,
        'h' => Kind::Page,
        '8' | 'T' => Kind::Telnet,
        'i' => Kind::Words,
        '3' => Kind::Fault,
        _ => Kind::File,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// Then the selector is the way with its question, escaped, and the letter says nothing.
    pub gemini: bool,
    pub host: String,
    pub port: u16,
    pub letter: char,
    /// As the server knows it.
    pub selector: Vec<u8>,
    pub search: Option<String>,
}

impl Address {
    pub fn kind(&self) -> Kind {
        if self.gemini { Kind::Gemini } else { kind(self.letter) }
    }

    fn usual(&self) -> u16 {
        if self.gemini { gemini::PORT } else { PORT }
    }

    /// The error is for a person. `gopher://` may be missing.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        const BAD: &str = "that is no address";
        let text = text.trim();
        let rest = match text.split_once("://") {
            Some((kind, rest)) if kind.eq_ignore_ascii_case("gopher") => rest,
            Some((kind, rest)) if kind.eq_ignore_ascii_case("gemini") => return gemini::parse(rest),
            Some((kind, _)) if kind.bytes().all(|b| b.is_ascii_alphanumeric()) => return Err("only addresses with gopher and gemini can be reached"),
            _ => text,
        };
        let (host, port, path) = place(rest)?;
        let path = path.strip_prefix('/').unwrap_or(path);
        let letter = path.chars().next().unwrap_or('1');
        if !letter.is_ascii_graphic() {
            return Err(BAD);
        }
        let mut selector = unescaped(path.get(1..).unwrap_or_default());
        let mut search = None;
        if let Some(tab) = selector.iter().position(|b| *b == b'\t') {
            search = Some(decode(&selector[tab + 1..]));
            selector.truncate(tab);
        }
        let address = Self { gemini: false, host, port: port.unwrap_or(PORT), letter, selector, search };
        address.request().map(|_| address).ok_or(BAD)
    }

    /// What is sent. `None`: this doesn't fit into one line.
    pub fn request(&self) -> Option<Vec<u8>> {
        if self.gemini {
            return Some(format!("{self}\r\n").into_bytes()).filter(|line| line.len() <= gemini::LONGEST + 2);
        }
        let mut line = self.selector.clone();
        if let Some(search) = &self.search {
            line.push(b'\t');
            line.extend(search.bytes());
        }
        let is_good = line.len() <= MOST_SENT && !line.iter().any(|b| matches!(b, b'\r' | b'\n' | 0)) && !self.selector.contains(&b'\t');
        line.extend(b"\r\n");
        is_good.then_some(line)
    }

    pub fn place(&self) -> String {
        if self.port == self.usual() { self.host.clone() } else { format!("{}:{}", self.host, self.port) }
    }

    /// The last part of its way, for a file. Not more than that: it may be anything.
    pub fn name(&self) -> String {
        let way = if self.gemini { text::line(&unescaped(&decode(self.selector.split(|b| *b == b'?').next().unwrap_or_default()))) } else { text::line(&self.selector) };
        way.trim_end_matches('/').rsplit('/').next().unwrap_or_default().into()
    }

    /// `URL:http://...`: it only leads to somewhere else.
    pub fn elsewhere(&self) -> Option<String> {
        let way = text::line(&self.selector);
        way.strip_prefix("URL:").or(way.strip_prefix("/URL:")).map(String::from)
    }
}

impl core::fmt::Display for Address {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        if self.gemini {
            return write!(f, "gemini://{}{}", self.place(), text::line(&self.selector));
        }
        write!(f, "gopher://{}/", self.place())?;
        if (self.letter, &self.selector[..], &self.search) != ('1', b"", &None) {
            write!(f, "{}{}", self.letter, escaped(&self.selector))?;
        }
        self.search.as_ref().map_or(Ok(()), |s| write!(f, "%09{}", escaped(s.as_bytes())))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// For the screen.
    pub name: String,
    /// `None`: it leads nowhere.
    pub to: Option<Address>,
}

/// The lines of a menu, also of one that isn't quite right. Those without tabs are words.
pub fn menu(data: &[u8]) -> Vec<Item> {
    let mut lines = Lines::new(LONGEST);
    lines.feed(data);
    let mut all = Vec::new();
    while all.len() < MOST_ITEMS {
        let line = match lines.line() {
            Some(line) => line,
            None if lines.is_empty() => break,
            None => lines.rest(),
        };
        if line == b"." {
            break;
        }
        all.push(item(&line));
    }
    while all.last().is_some_and(|i: &Item| i.name.is_empty() && i.to.is_none()) {
        all.pop();
    }
    all
}

fn item(line: &[u8]) -> Item {
    let mut parts = line.split(|b| *b == b'\t');
    let first = parts.next().unwrap_or_default();
    let rest: Vec<_> = parts.collect();
    let words = |bytes: &[u8]| Item { kind: Kind::Words, name: text::line(bytes), to: None };
    let Some((letter, name)) = first.split_first().filter(|f| f.0.is_ascii_graphic()) else { return words(first) };
    if rest.is_empty() {
        // A server that has forgotten what it speaks.
        return words(if *letter == b'i' { name } else { first });
    }
    let kind = kind(char::from(*letter));
    if matches!(kind, Kind::Words | Kind::Fault) {
        return Item { kind, ..words(name) };
    }
    let host = rest.get(1).and_then(|h| core::str::from_utf8(h).ok()).map(str::trim).unwrap_or_default();
    let port = rest.get(2).and_then(|p| core::str::from_utf8(p).ok()).and_then(|p| p.trim().parse().ok()).unwrap_or(PORT);
    let to = Address { gemini: false, host: host.to_ascii_lowercase(), port, letter: char::from(*letter), selector: rest[0].to_vec(), search: None };
    let is_good = crate::is_host(host) && port > 0 && to.request().is_some();
    Item { kind, name: text::line(name), to: is_good.then_some(to) }
}

/// A text without the signs of the old rule: a point alone ends it, and a line that begins with one has another before it.
pub fn plain(data: &[u8]) -> String {
    let text = decode(data);
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.iter().rev().take(2).any(|l| *l == ".") {
        while lines.pop().is_some_and(|l| l != ".") {}
    }
    let mut out = String::with_capacity(text.len());
    for line in lines {
        out += &text::clean(line.strip_prefix('.').filter(|l| l.starts_with('.')).unwrap_or(line));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (text, letter, selector, whole) in [
            ("gopher.example", '1', "", "gopher://gopher.example/"), ("gopher://Gopher.example:7070/0/a%20b.txt", '0', "/a b.txt", "gopher://gopher.example:7070/0/a%20b.txt"), ("GOPHER://a/1", '1', "", "gopher://a/"),
            ("gopher://a/0", '0', "", "gopher://a/0"),
        ] {
            let a = Address::parse(text).unwrap();
            assert_eq!((a.letter, a.selector.as_slice(), a.to_string_().as_str()), (letter, selector.as_bytes(), whole));
            assert_eq!(Address::parse(whole), Ok(a));
        }
        let a = Address::parse("gopher://a/7/find%09two%20words").unwrap();
        assert_eq!((a.search.as_deref(), a.request(), a.kind()), (Some("two words"), Some(b"/find\ttwo words\r\n".to_vec()), Kind::Search));
        for bad in ["", "http://a/", "gopher://a/0x%0d%0aHELO", "gopher://a:0/", "gopher://a b/", "gopher://a/0%00", "gopher://a/ö"] {
            assert!(Address::parse(bad).is_err(), "{bad}");
        }
        assert_eq!((Address::parse("a/9/x/y.zip").unwrap().name(), Address::parse("a/hURL:http://b/").unwrap().elsewhere()), ("y.zip".into(), Some("http://b/".into())));
    }

    impl Address {
        fn to_string_(&self) -> String {
            format!("{self}")
        }
    }

    #[test]
    fn menus() {
        let all = menu(b"iWelcome\t\terror.host\t1\r\n1A \x1b[31mmenu\t/a\tHost.example\t70\r\n0Text\t/t\thost.example\t7070\t+\r\n9bad\t/x\t\t70\r\n3No\t\t\t\r\nno tabs\r\nhWeb\tURL:http://x/\th\t70\r\n1x\t/y\th y\t70\r\n.\r\n1never\t\ta\t70\r\n");
        let of = |i: usize| (all[i].kind, all[i].name.as_str(), all[i].to.as_ref().map(|a| (a.host.as_str(), a.port)));
        assert_eq!(of(0), (Kind::Words, "Welcome", None));
        assert_eq!(of(1), (Kind::Menu, "A menu", Some(("host.example", 70))));
        assert_eq!(of(2), (Kind::Text, "Text", Some(("host.example", 7070))));
        assert_eq!((of(3).2, of(4).0, of(5), of(6).0, of(7).2, all.len()), (None, Kind::Fault, (Kind::Words, "no tabs", None), Kind::Page, None, 8));
        assert_eq!((menu(b"").len(), menu(b"iend").len(), menu(&b"ix\t\n".repeat(20_000)).len()), (0, 1, MOST_ITEMS));
        assert_eq!((plain(b"a\r\n..b\r\n.c\r\n.\r\n"), plain(b"a\n.\nb\nc\n"), plain(b"x\x1b[2J")), ("a\n.b\n.c\n".into(), "a\n.\nb\nc\n".into(), "x\n".into()));
    }
}
