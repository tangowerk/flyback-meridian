//! Gemini, the younger brother of gopher: an address goes there over TLS, a line with a number comes back, and behind it a page whose links have lines
//! of their own.

use crate::{gopher::{Address, Item, Kind, MOST_ITEMS}, place, text::{self, decode}};
use alloc::{format, string::String, vec::Vec};

pub const PORT: u16 = 1965;
/// Of an address, and of the words behind the number.
pub(crate) const LONGEST: usize = 1024;

/// What the server says first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// Its first digit is what counts: 1 asks for something, 2 is good, 3 leads on, 4 and 5 are faults, 6 wants a certificate.
    pub code: u8,
    /// For the screen: a question, a kind of file, an address, or what is wrong.
    pub meta: String,
}

impl Head {
    /// Of all that has come; and how many bytes it has. `Ok(None)`: it isn't whole yet.
    pub fn read(data: &[u8]) -> Result<Option<(Self, usize)>, &'static str> {
        const BAD: &str = "it doesn't speak Gemini";
        let Some(end) = data.iter().take(LONGEST + 5).position(|b| *b == b'\n') else { return if data.len() > LONGEST + 5 { Err(BAD) } else { Ok(None) } };
        let line = data[..end].strip_suffix(b"\r").unwrap_or(&data[..end]);
        let (&[ten @ b'1'..=b'6', one @ b'0'..=b'9'], rest) = line.split_first_chunk().ok_or(BAD)? else { return Err(BAD) };
        if rest.first().is_some_and(|b| *b != b' ') {
            return Err(BAD);
        }
        Ok(Some((Self { code: (ten - b'0') * 10 + one - b'0', meta: text::line(rest).trim().into() }, end + 1)))
    }

    /// `text/gemini`; without a word it is that, too.
    pub fn kind(&self) -> String {
        let kind = self.meta.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        if kind.is_empty() { "text/gemini".into() } else { kind }
    }
}

/// As it goes over the line: without what is behind a `#`, and whatever isn't plain is escaped.
fn way(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for b in text.split('#').next().unwrap_or_default().bytes() {
        if b.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&b) { out.push(b) } else { out.extend(format!("%{b:02X}").bytes()) }
    }
    if out.first() != Some(&b'/') {
        out.insert(0, b'/');
    }
    out
}

/// What is behind `gemini://`.
pub(crate) fn parse(text: &str) -> Result<Address, &'static str> {
    // `host?query` has no way.
    let at = text.find(['/', '?', '#']).unwrap_or(text.len());
    let (host, port, _) = place(&text[..at])?;
    let address = Address { gemini: true, host, port: port.unwrap_or(PORT), letter: '1', selector: way(&text[at..]), search: None };
    address.request().map(|_| address).ok_or("that is no address")
}

/// Whether it begins with the name of a protocol: which one.
fn scheme(link: &str) -> Option<&str> {
    let (scheme, _) = link.split_once(':')?;
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))).then_some(scheme)
}

/// Without `.` and `..`.
fn straight(way: &str) -> String {
    let (way, query) = way.split_at(way.find('?').unwrap_or(way.len()));
    let mut parts: Vec<&str> = Vec::new();
    let mut all = way.split('/').skip(1).peekable();
    while let Some(part) = all.next() {
        let is_last = all.peek().is_none();
        match part {
            "." | ".." => {
                if part == ".." {
                    parts.pop();
                }
                if is_last {
                    parts.push("");
                }
            }
            part => parts.push(part),
        }
    }
    format!("/{}{query}", parts.join("/"))
}

/// Where a link on this page leads. `None`: nowhere.
pub fn join(from: &Address, link: &str) -> Option<Address> {
    let link = link.trim();
    match scheme(link) {
        Some(s) if s.eq_ignore_ascii_case("gemini") || s.eq_ignore_ascii_case("gopher") => return Address::parse(link).ok(),
        // Only told, as gopher does it.
        Some(_) => return Some(Address { gemini: false, letter: 'h', selector: format!("URL:{}", text::line(link.as_bytes())).into(), search: None, ..from.clone() }),
        None => (),
    }
    if let Some(rest) = link.strip_prefix("//") {
        return parse(rest).ok();
    }
    let here = String::from_utf8_lossy(&from.selector);
    let here = here.split('?').next().unwrap_or_default();
    let to = match link.chars().next() {
        None | Some('#') => here.into(),
        Some('/') => String::from(link),
        Some('?') => format!("{here}{link}"),
        Some(_) => format!("{}/{link}", here.rsplit_once('/').map_or("", |(folder, _)| folder)),
    };
    let address = Address { selector: straight(&String::from_utf8_lossy(&way(&to))).into(), ..from.clone() };
    address.request().map(|_| address)
}

/// The same place with an answer to its question.
pub fn with_answer(a: &Address, answer: &str) -> Option<Address> {
    let mut selector: Vec<u8> = a.selector.split(|b| *b == b'?').next().unwrap_or_default().into();
    selector.push(b'?');
    selector.extend(answer.bytes().flat_map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { [b].to_vec() } else { format!("%{b:02X}").into_bytes() }));
    let address = Address { selector, ..a.clone() };
    address.request().map(|_| address)
}

/// The lines of a page.
pub fn page(data: &[u8], from: &Address) -> Vec<Item> {
    let text = decode(data);
    let mut drawn = false;
    let mut all = Vec::new();
    for line in text.lines() {
        if all.len() >= MOST_ITEMS {
            break;
        }
        if line.starts_with("```") {
            drawn = !drawn;
            continue;
        }
        let clean = |text: &str| text::clean(text.trim());
        let (kind, name, to) = match line {
            _ if drawn => (Kind::Drawn, text::clean(line), None),
            _ if line.starts_with("=>") => {
                let link = line[2..].trim();
                let (to, name) = link.split_once([' ', '\t']).unwrap_or((link, ""));
                let (to, name) = (join(from, to), clean(if name.trim().is_empty() { to } else { name }));
                (to.as_ref().map_or(Kind::Page, Address::kind), name, to)
            }
            _ if line.starts_with('#') => (Kind::Heading, clean(line.trim_start_matches('#')), None),
            _ if line.starts_with('>') => (Kind::Quote, format!("> {}", clean(&line[1..])), None),
            _ if line.starts_with("* ") => (Kind::Line, format!("• {}", clean(&line[2..])), None),
            _ => (Kind::Line, clean(line), None),
        };
        all.push(Item { kind, name, to });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn heads() {
        let read = |text: &str| Head::read(text.as_bytes()).map(|h| h.map(|(h, n)| (h.code, h.kind(), n)));
        assert_eq!(read("20 text/gemini; lang=en\r\n# x"), Ok(Some((20, "text/gemini".into(), 25))));
        assert_eq!((read("20\r\n"), read("51 No\x1b[2J\n"), read("20 text/pl")), (Ok(Some((20, "text/gemini".into(), 4))), Ok(Some((51, "no".into(), 10))), Ok(None)));
        for bad in ["HTTP/1.1 400\r\n", "2 x\r\n", "70 x\r\n", "200 x\r\n", "\r\n", &"x".repeat(1100)] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn links() {
        let from = Address::parse("gemini://a.example/x/y.gmi?q").unwrap();
        for (link, to) in [
            ("z.gmi", "gemini://a.example/x/z.gmi"), ("/z", "gemini://a.example/z"), ("../../../z/./w/..", "gemini://a.example/z/"), ("?a=b", "gemini://a.example/x/y.gmi?a=b"), ("", "gemini://a.example/x/y.gmi"),
            ("#top", "gemini://a.example/x/y.gmi"), ("//B.example:1966", "gemini://b.example:1966/"), ("gemini://b.example?x/../y", "gemini://b.example/?x/../y"), ("GOPHER://b.example/0/t", "gopher://b.example/0/t"),
            ("a b/ü", "gemini://a.example/x/a%20b/%C3%BC"), ("x:y", "x:y"), ("https://b.example/", "https://b.example/"),
        ] {
            let a = join(&from, link).unwrap();
            assert_eq!(a.elsewhere().unwrap_or(a.to_string()), to, "{link}");
            if a.gemini {
                assert_eq!((a.kind(), a.request().unwrap()), (Kind::Gemini, format!("{to}\r\n").into_bytes()));
                assert_eq!(Address::parse(to), Ok(a));
            }
        }
        for bad in ["gemini://", "gemini://a b/", "//:0/", &"x".repeat(1100)] {
            assert_eq!(join(&from, bad), None, "{bad}");
        }
        assert_eq!(with_answer(&from, "a b&c").unwrap().to_string(), "gemini://a.example/x/y.gmi?a%20b%26c");
        assert_eq!((from.name(), Address::parse("gemini://a/b%20c/").unwrap().name()), ("y.gmi".into(), "b c".into()));
    }

    #[test]
    fn pages() {
        let from = Address::parse("gemini://a.example/x/").unwrap();
        let all = page(b"# A \x1b[31mtitle\r\nwords\r\n=> y.gmi  The next\r\n=>https://b/\n* one\n> said\n```art\n=> /\\ \n```\n\n=>", &from);
        let short: Vec<_> = all.iter().map(|i| (i.kind, i.name.as_str())).collect();
        assert_eq!(short, [(Kind::Heading, "A title"), (Kind::Line, "words"), (Kind::Gemini, "The next"), (Kind::Page, "https://b/"), (Kind::Line, "• one"), (Kind::Quote, "> said"), (Kind::Drawn, "=> /\\ "), (Kind::Line, ""), (Kind::Gemini, "")]);
        assert_eq!(page(&b"a\n".repeat(20_000), &from).len(), MOST_ITEMS);
    }
}
