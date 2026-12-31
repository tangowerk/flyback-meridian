//! IRC (RFC 1459, 2812 and what is usual today): lines from a server, colours in texts, and words that fit into a line.

use crate::{Lines, text::{self, clean, is_one_line}};
use alloc::{borrow::ToOwned, format, string::{String, ToString}, vec::Vec};

pub const PORT: u16 = 6667;
pub const SECURE: u16 = 6697;
/// Of a line that comes from there; tags may be long.
const LONGEST: usize = 9000;
/// Of a line that goes there: 512 with its end, and the server puts who it is from in front for the others.
const MOST_SENT: usize = 510;
const MOST_WORDS: usize = 400;

/// `:nick!user@host COMMAND one two :all of the rest`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// The nick, or the name of the server.
    pub from: String,
    pub command: String,
    pub words: Vec<String>,
}

impl Message {
    pub fn parse(line: &[u8]) -> Option<Self> {
        // Colours are read later, so the text stays as it is.
        let line = text::decode(line);
        let mut rest = line.trim_start_matches(' ');
        if rest.starts_with('@') {
            rest = rest.split_once(' ')?.1.trim_start_matches(' ');
        }
        let mut from = "";
        if let Some(r) = rest.strip_prefix(':') {
            (from, rest) = r.split_once(' ')?;
        }
        let mut words = Vec::new();
        loop {
            rest = rest.trim_start_matches(' ');
            if let Some(last) = rest.strip_prefix(':').filter(|_| !words.is_empty()) {
                words.push(last.to_owned());
                break;
            }
            let (word, more) = rest.split_once(' ').unwrap_or((rest, ""));
            if word.is_empty() {
                break;
            }
            words.push(word.to_owned());
            // Nobody sends more than fifteen.
            if words.len() > 20 {
                break;
            }
            rest = more;
        }
        if words.is_empty() {
            return None;
        }
        let command = words.remove(0).to_ascii_uppercase();
        let is_one = command.bytes().all(|b| b.is_ascii_alphanumeric());
        is_one.then(|| Self { from: clean(from.split(['!', '@']).next().unwrap_or_default()), command, words })
    }

    pub fn word(&self, n: usize) -> &str {
        self.words.get(n).map_or("", String::as_str)
    }

    /// The last word, where the text is.
    pub fn text(&self) -> &str {
        self.words.last().map_or("", String::as_str)
    }
}

pub struct Incoming(Lines);

impl Default for Incoming {
    fn default() -> Self {
        Self(Lines::new(LONGEST))
    }
}

impl Incoming {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.0.feed(bytes);
    }

    /// The next one that can be read.
    pub fn message(&mut self) -> Option<Message> {
        loop {
            if let Some(message) = Message::parse(&self.0.line()?) {
                return Some(message);
            }
        }
    }
}

/// A line for the server. `None`: that is more than one, or too long.
pub fn command(words: &str) -> Option<Vec<u8>> {
    (is_one_line(words) && !words.is_empty() && words.len() <= MOST_SENT).then(|| format!("{words}\r\n").into_bytes())
}

/// What somebody says, in pieces that arrive whole: broken between words if there are some.
pub fn pieces(to: &str, words: &str) -> Vec<String> {
    // `:nick!user@host PRIVMSG to :`, with the longest names that are usual.
    let room = (MOST_SENT - 110).saturating_sub(to.len()).max(100);
    let mut all = Vec::new();
    for line in words.lines() {
        let mut rest = line;
        while rest.len() > room {
            let mut end = room;
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let end = rest[..end].rfind(' ').filter(|e| *e > room / 2).unwrap_or(end);
            all.push(rest[..end].to_string());
            rest = rest[end..].trim_start();
        }
        if !rest.is_empty() {
            all.push(rest.to_string());
        }
    }
    all
}

pub fn is_channel(name: &str) -> bool {
    name.starts_with(['#', '&', '+', '!']) && name.len() > 1 && is_target(name)
}

/// A nick or a channel, as one word that means nothing else.
pub fn is_target(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with(':') && !name.chars().any(|c| c.is_control() || c == ' ' || c == ',')
}

pub fn is_nick(name: &str) -> bool {
    let inside = |c: char| c.is_ascii_alphanumeric() || "-_[]\\`^{}|".contains(c);
    name.len() <= 30 && name.chars().all(inside) && name.starts_with(|c: char| inside(c) && !c.is_ascii_digit() && c != '-')
}

fn low(c: char) -> char {
    match c {
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        '~' => '^',
        c => c.to_ascii_lowercase(),
    }
}

/// Names count as the same without regard to case; `[]\~` are the large ones of `{}|^` there.
pub fn same(a: &str, b: &str) -> bool {
    a.chars().map(low).eq(b.chars().map(low))
}

/// The one way to write a name that counts, for looking it up.
pub fn folded(name: &str) -> String {
    name.chars().map(low).collect()
}

/// Whether somebody is called by name in this.
pub fn names(words: &str, nick: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "-_[]\\`^{}|".contains(c);
    !nick.is_empty() && words.split(|c: char| !is_part(c)).any(|w| same(w, nick))
}

/// A piece of a text in one colour: one of the 16 of IRC, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub color: Option<u8>,
    pub bold: bool,
    pub text: String,
}

/// Takes colours and the like out of a text; what else controls something goes.
pub fn spans(words: &str) -> Vec<Span> {
    let mut all: Vec<Span> = Vec::new();
    let (mut color, mut bold) = (None, false);
    let mut letters = words.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '\x02' => bold = !bold,
            '\x0F' => (color, bold) = (None, false),
            '\x03' => {
                let mut number = || {
                    let mut n = None;
                    for _ in 0..2 {
                        let Some(d) = letters.peek().and_then(|c| c.to_digit(10)) else { break };
                        letters.next();
                        n = Some(n.unwrap_or(0) * 10 + d as u8);
                    }
                    n
                };
                let ink = number();
                color = ink.filter(|i| *i < 16);
                // Paper is read and forgotten.
                let mut ahead = letters.clone();
                if ink.is_some() && ahead.next() == Some(',') && ahead.next().is_some_and(|c| c.is_ascii_digit()) {
                    letters.next();
                    (0..2).for_each(|_| _ = letters.next_if(char::is_ascii_digit));
                }
            }
            '\x04' => (0..6).for_each(|_| _ = letters.next_if(char::is_ascii_hexdigit)),
            // `clean` takes those of a terminal away, and needs their first sign for it.
            c if (c as u32) < 32 && c != '\t' && c != '\x1b' => (),
            c => match all.last_mut().filter(|s| s.color == color && s.bold == bold) {
                Some(last) => last.text.push(c),
                None => all.push(Span { color, bold, text: c.into() }),
            },
        }
        if all.len() > MOST_WORDS {
            break;
        }
    }
    all.iter_mut().for_each(|s| s.text = clean(&s.text));
    all
}

pub fn plain(words: &str) -> String {
    spans(words).into_iter().map(|s| s.text).collect()
}

/// `\x01ACTION waves\x01`: its name in capitals, and the rest.
pub fn ctcp(words: &str) -> Option<(String, &str)> {
    let inside = words.strip_prefix('\x01')?;
    let inside = inside.strip_suffix('\x01').unwrap_or(inside);
    let (name, rest) = inside.split_once(' ').unwrap_or((inside, ""));
    Some((clean(name).to_ascii_uppercase(), rest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn lines() {
        let m = Message::parse(b"@time=1;x=y :Kim!kim@a.example PRIVMSG #tv :hello  all :)").unwrap();
        assert_eq!((m.from.as_str(), m.command.as_str(), m.word(0), m.text()), ("Kim", "PRIVMSG", "#tv", "hello  all :)"));
        assert_eq!(Message::parse(b"PING :a b").unwrap().words, vec!["a b"]);
        assert_eq!(Message::parse(b":irc.example 001 kim").unwrap().from, "irc.example");
        assert_eq!(Message::parse(b"MODE #a  +o kim").unwrap().words, vec!["#a", "+o", "kim"]);
        for bad in [&b""[..], b" ", b":", b":a", b"@a", b":a ", b"PR\x1bIV x"] {
            assert_eq!(Message::parse(bad), None, "{bad:?}");
        }
        assert!(command("PRIVMSG #a :x\r\nQUIT").is_none() && command(&"x".repeat(511)).is_none() && command("PING").is_some());
    }

    #[test]
    fn colours() {
        let s = spans("a\x02b\x02 \x0304,12red\x03 \x033,x \x0399n\x0F\x1b[2J\x04ff00ffz");
        let all: Vec<_> = s.iter().map(|s| (s.color, s.bold, s.text.as_str())).collect();
        assert_eq!(all, [(None, false, "a"), (None, true, "b"), (None, false, " "), (Some(4), false, "red"), (None, false, " "), (Some(3), false, ",x "), (None, false, "nz")]);
        assert_eq!(ctcp("\x01action waves a lot\x01"), Some(("ACTION".into(), "waves a lot")));
        assert_eq!((ctcp("x"), ctcp("\x01VERSION")), (None, Some(("VERSION".into(), ""))));
    }

    #[test]
    fn long_ones_and_names() {
        let words = "wörd ".repeat(200);
        let all = pieces("#tv", &words);
        assert!(all.len() == 4 && all.iter().all(|p| p.len() <= 400 && !p.starts_with(' ')) && all.join(" ").trim() == words.trim());
        assert_eq!(pieces("#tv", &"ü".repeat(300)).concat(), "ü".repeat(300));
        assert_eq!(pieces("#tv", "a\n\nb"), ["a", "b"]);
        assert!(is_channel("#a") && !is_channel("#a,#b") && !is_channel("#") && !is_channel("kim") && is_nick("beam_1") && !is_nick("1a") && !is_nick("") && !is_nick("a b"));
        assert!(same("Kim[1]", "kIM{1}") && names("hey KIM: look", "kim") && !names("kimono", "kim") && !names("x", ""));
    }
}
