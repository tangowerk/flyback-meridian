//! FTP: what is said on the line of the commands (RFC 959, 2428, 3659), and the lists of files.

use crate::{Lines, escaped, place, text::{self, is_one_line, number, words}, unescaped};
use alloc::{format, string::{String, ToString}, vec::Vec};

pub const PORT: u16 = 21;
/// Lines of one answer that are kept: a greeting may be long.
const MOST_LINES: usize = 200;
const LONGEST: usize = 1000;

/// What a server says to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    /// Without the code, for the screen.
    pub lines: Vec<String>,
}

impl Reply {
    /// 1: it goes on, 2: done, 3: more is wanted, 4: not now, 5: no.
    pub fn kind(&self) -> u16 {
        self.code / 100
    }

    pub fn is_good(&self) -> bool {
        self.kind() == 2
    }

    /// Its last line, or the first with words.
    pub fn words(&self) -> &str {
        self.lines.last().filter(|l| !l.is_empty()).or(self.lines.iter().find(|l| !l.is_empty())).map_or("no", String::as_str)
    }

    /// The port that it opened for the data, after `EPSV` or `PASV`. The address in an answer to `PASV` isn't given to anybody: a server could
    /// lead us to another computer with it, one at home for example.
    pub fn port(&self) -> Option<u16> {
        let line = self.lines.last()?;
        let port = match self.code {
            229 => {
                let inside = line.split_once('(')?.1.split_once(')')?.0;
                let mark = inside.chars().next()?;
                let mut parts = inside.split(mark);
                let port = parts.nth(3)?;
                port.parse::<u16>().ok()?
            }
            227 => {
                let numbers = |text: &str| text.split(',').map(|n| n.trim().parse::<u8>().ok()).collect::<Option<Vec<u8>>>().filter(|n| n.len() == 6);
                // Not all have the brackets.
                let all = line.split(|c: char| !(c.is_ascii_digit() || c == ',')).find_map(numbers)?;
                u16::from_be_bytes([all[4], all[5]])
            }
            _ => return None,
        };
        Some(port).filter(|p| *p > 0)
    }

    /// What it says to `PWD`: `257 "/a ""b"""`.
    pub fn folder(&self) -> Option<String> {
        let mut rest = self.lines.last()?.split_once('"')?.1.chars();
        let mut out = String::new();
        while let Some(c) = rest.next() {
            if c == '"' && !rest.as_str().starts_with('"') {
                return Some(out);
            } else if c == '"' {
                rest.next();
            }
            out.push(c);
        }
        None
    }

    /// Of `SIZE`.
    pub fn size(&self) -> Option<u64> {
        number(self.lines.last()?.trim().as_bytes()).filter(|_| self.code == 213)
    }

    /// Whether `FEAT` names this one.
    pub fn has(&self, name: &str) -> bool {
        self.lines.iter().any(|l| l.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case(name)))
    }
}

/// Puts the answers together.
pub struct Replies {
    lines: Lines,
    /// One with several lines, that isn't whole yet.
    open: Option<Reply>,
}

impl Default for Replies {
    fn default() -> Self {
        Self { lines: Lines::new(LONGEST), open: None }
    }
}

impl Replies {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.lines.feed(bytes);
    }

    /// An error: whoever is there speaks something else.
    pub fn reply(&mut self) -> Result<Option<Reply>, &'static str> {
        while let Some(line) = self.lines.line() {
            let code = line.get(..3).and_then(number).filter(|c| (100..600).contains(c)).map(|c| c as u16);
            let mark = line.get(3).copied().unwrap_or(b' ');
            let words = |from: usize| text::line(line.get(from..).unwrap_or_default());
            match &mut self.open {
                Some(open) => {
                    let ends = code == Some(open.code) && mark == b' ';
                    // Some say the code again on every line.
                    let said = words(if code == Some(open.code) && matches!(mark, b' ' | b'-') { 4 } else { 0 });
                    if ends || open.lines.len() < MOST_LINES {
                        open.lines.push(said);
                    }
                    if ends {
                        return Ok(self.open.take());
                    }
                }
                None => {
                    let code = code.filter(|_| matches!(mark, b' ' | b'-')).ok_or("whoever answers there doesn't speak FTP")?;
                    let reply = Reply { code, lines: [words(4)].into() };
                    if mark == b' ' {
                        return Ok(Some(reply));
                    }
                    self.open = Some(reply);
                }
            }
        }
        Ok(None)
    }
}

/// A line for the server. `None`: this can't be said in one line.
pub fn command(verb: &str, what: &str) -> Option<Vec<u8>> {
    is_one_line(what).then(|| if what.is_empty() { format!("{verb}\r\n") } else { format!("{verb} {what}\r\n") }.into_bytes())
}

/// Something in a folder there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// As the server has it. It is no path.
    pub name: String,
    pub is_folder: bool,
    /// A link of a Unix may be both.
    pub is_link: bool,
    pub size: Option<u64>,
}

fn entry(name: &str, is_folder: bool, is_link: bool, size: Option<u64>) -> Option<Entry> {
    (!matches!(name, "" | "." | "..") && !name.contains(['/', '\0'])).then(|| Entry { name: name.into(), is_folder, is_link, size })
}

/// A line of `MLSD`: `type=file;size=12;modify=...; name`.
pub fn told(line: &[u8]) -> Option<Entry> {
    let line = text::decode(line);
    let (facts, name) = line.split_once(' ')?;
    let fact = |wanted: &str| facts.split(';').find_map(|f| f.split_once('=').filter(|(n, _)| n.eq_ignore_ascii_case(wanted)).map(|(_, v)| v));
    let kind = fact("type")?.to_ascii_lowercase();
    if matches!(kind.as_str(), "cdir" | "pdir") {
        return None;
    }
    entry(name, kind == "dir", kind.starts_with("os.unix=s"), fact("size").and_then(|s| number(s.as_bytes())))
}

/// A line of `LIST`, as Unix and Windows write it. `None`: no entry, or one that nobody can read.
pub fn listed(line: &[u8]) -> Option<Entry> {
    let text = text::decode(line);
    let parts = words(text.as_bytes());
    // The name is all behind the first so many words: it may have spaces.
    let behind = |n: usize| {
        let mut rest = text.as_str();
        for _ in 0..n {
            rest = rest.trim_start();
            rest = &rest[rest.find(char::is_whitespace)?..];
        }
        rest.strip_prefix(char::is_whitespace)
    };
    let first = parts.first()?;
    if first.len() >= 10 && b"-dlbcps".contains(&first[0]) && first[1..10].iter().all(|b| b"rwxsStT-".contains(b)) {
        // Before the name are a month, a day, and a year or a time. Not all have a group.
        let is_month = |w: &[u8]| w.len() == 3 && w.iter().all(u8::is_ascii_alphabetic);
        let is_date = |i: usize| is_month(parts[i]) && number(parts[i + 1]).is_some_and(|d| (1..=31).contains(&d)) && parts[i + 2].len() >= 4;
        let at = (3..parts.len().saturating_sub(3)).find(|i| is_date(*i))?;
        let (is_folder, is_link) = (first[0] == b'd', first[0] == b'l');
        let mut name = behind(at + 3)?;
        if is_link {
            name = name.split_once(" -> ").map_or(name, |(n, _)| n);
        }
        return entry(name, is_folder, is_link, number(parts[at - 1]));
    }
    // 12-31-26  11:20PM  <DIR>  name
    let is_day = first.len() >= 8 && first.iter().filter(|b| **b == b'-').count() == 2 && first.iter().all(|b| b.is_ascii_digit() || *b == b'-');
    if is_day && parts.len() >= 4 && parts[1].contains(&b':') {
        let is_folder = parts[2].eq_ignore_ascii_case(b"<DIR>");
        return entry(behind(3)?.trim_start(), is_folder, false, number(parts[2]));
    }
    None
}

/// `ftp://user:word@host:port/path`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: String,
    pub port: u16,
    /// Without the first `/`: it begins where the server puts us. With another one it is a whole path.
    pub path: String,
}

impl Address {
    /// The error is for a person.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        const BAD: &str = "that is no address";
        let rest = text.get(..6).filter(|t| t.eq_ignore_ascii_case("ftp://")).map_or(text, |_| &text[6..]);
        if text.len() > 2000 || rest.contains("://") && !rest.contains('/') {
            return Err(BAD);
        }
        let end = rest.find('/').unwrap_or(rest.len());
        let (who, rest) = match rest[..end].rfind('@') {
            Some(at) => (Some(&rest[..at]), &rest[at + 1..]),
            None => (None, rest),
        };
        let word = |t: &str| String::from_utf8(unescaped(t)).ok().filter(|t| is_one_line(t)).ok_or(BAD);
        let (user, password) = match who.map(|w| w.split_once(':').map_or((w, None), |(u, p)| (u, Some(p)))) {
            Some((user, password)) => (Some(word(user)?).filter(|u| !u.is_empty()), password.map(word).transpose()?),
            None => (None, None),
        };
        let (host, port, path) = place(rest)?;
        // ;type=a of old addresses.
        let path = path.split_once(";type=").map_or(path, |(p, _)| p);
        Ok(Self { user, password, host, port: port.unwrap_or(PORT), path: word(path.strip_prefix('/').unwrap_or(path))? })
    }

    pub fn is_folder(&self) -> bool {
        self.path.is_empty() || self.path.ends_with('/')
    }

    pub fn place(&self) -> String {
        if self.port == PORT { self.host.clone() } else { format!("{}:{}", self.host, self.port) }
    }
}

impl core::fmt::Display for Address {
    /// Without a password.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let user = self.user.as_ref().map_or(String::new(), |u| escaped(u.as_bytes()).replace('@', "%40").replace(':', "%3A") + "@");
        write!(f, "ftp://{user}{}/{}", self.place(), escaped(self.path.as_bytes()).replace(";type=", "%3Btype="))
    }
}

/// Text goes over the line with CR LF at the end of its lines.
#[derive(Default)]
pub struct Ends {
    returned: bool,
}

impl Ends {
    pub fn here(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        for b in bytes {
            if core::mem::take(&mut self.returned) && *b != b'\n' {
                out.push(b'\r');
            }
            if *b == b'\r' { self.returned = true } else { out.push(*b) }
        }
        out
    }

    /// Of a file whose end isn't one of a line.
    pub fn last(&mut self) -> &'static [u8] {
        if core::mem::take(&mut self.returned) { b"\r" } else { b"" }
    }

    pub fn there(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 20);
        for b in bytes {
            if *b == b'\n' && !self.returned {
                out.push(b'\r');
            }
            self.returned = *b == b'\r';
            out.push(*b);
        }
        out
    }
}

/// What can be typed behind `ftp>`: the name, its other names, how it is used, what it does.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("ls dir", "[folder]", "what is there"),
    ("cd", "folder", "go there; cd .. up again"),
    ("cdup", "", "up one folder"),
    ("pwd", "", "where you are there"),
    ("lcd", "[folder]", "go to a folder here"),
    ("get recv", "file [name here]", "fetch one"),
    ("reget", "file [name here]", "go on with one that broke off"),
    ("mget", "file ...", "fetch several; * and ? work"),
    ("put send", "file [name there]", "bring one"),
    ("mput", "file ...", "bring several"),
    ("binary bin image", "", "files as they are, as at first"),
    ("ascii", "", "texts: the ends of lines become those of this side"),
    ("delete rm", "file", "away with one there"),
    ("mkdir", "folder", "make a folder there"),
    ("rmdir", "folder", "away with an empty one there"),
    ("rename mv", "old new", "another name"),
    ("size", "file", "how large it is"),
    ("prompt", "", "mget and mput ask for each file, or don't"),
    ("passive", "", "says who opens the lines for files"),
    ("status", "", "how it is set"),
    ("open", "host [port]", "another server"),
    ("user", "name", "come in as somebody else"),
    ("close", "", "hang up, and stay here"),
    ("quit bye exit", "", "the end"),
    ("help", "", "this"),
];

/// The first name of a command, also by its beginning if that is enough.
pub fn known(typed: &str) -> Result<&'static str, String> {
    let typed = typed.to_ascii_lowercase();
    if typed == "?" {
        return Ok("help");
    }
    let names = || COMMANDS.iter().flat_map(|c| c.0.split(' ').map(move |n| (n, c.0.split(' ').next().unwrap_or(n))));
    if let Some((_, first)) = names().find(|n| n.0 == typed) {
        return Ok(first);
    }
    let mut fits: Vec<_> = names().filter(|n| n.0.starts_with(&typed)).map(|n| n.1).collect();
    fits.sort_unstable();
    fits.dedup();
    match fits[..] {
        [one] => Ok(one),
        [] => Err("help shows what there is".to_string()),
        _ => Err(format!("which one: {}?", fits.join(", "))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn replies(text: &[u8], size: usize) -> Result<Vec<Reply>, &'static str> {
        let (mut r, mut all) = (Replies::default(), Vec::new());
        for piece in text.chunks(size) {
            r.feed(piece);
            while let Some(reply) = r.reply()? {
                all.push(reply);
            }
        }
        Ok(all)
    }

    #[test]
    fn answers() {
        let text = b"220-Welcome\r\n220-to \x1b[31mus\r\n 220 not yet\r\n221 nor this\r\n220 end\r\n331 Password?\r\n230\r\n";
        for size in [1, 3, 100] {
            let all = replies(text, size).unwrap();
            assert_eq!(all[0], Reply { code: 220, lines: ["Welcome", "to us", " 220 not yet", "221 nor this", "end"].map(String::from).into() });
            assert_eq!((all[1].kind(), all[1].words(), all[2].code, all.len()), (3, "Password?", 230, 3));
        }
        assert!(replies(b"SSH-2.0-OpenSSH\r\n", 100).is_err() && replies(b"099 x\n", 9).is_err() && replies(b"200x\n", 9).is_err());
        let long = [&b"220-a\r\n"[..], &b"b\r\n".repeat(10_000), b"220 c\r\n"].concat();
        assert_eq!(replies(&long, 500).unwrap()[0].lines.len(), MOST_LINES + 1);
    }

    #[test]
    fn ports() {
        let port = |line: &str| replies(format!("{line}\r\n").as_bytes(), 100).unwrap()[0].port();
        for (line, is) in [
            ("229 Entering Extended Passive Mode (|||6446|)", Some(6446)), ("229 ok (!!!80!)", Some(80)), ("229 (|||0|)", None), ("229 (|||70000|)", None), ("229 (", None), ("229 ()", None), ("229 (é)", None),
            ("227 Entering Passive Mode (192,168,1,2,19,137).", Some(5001)), ("227 =1,2,3,4,0,21", Some(21)), ("227 (1,2,3,4,5)", None), ("227 (1,2,3,4,300,1)", None), ("227 (1,2,3,4,0,0)", None), ("200 (|||6446|)", None),
        ] {
            assert_eq!(port(line), is, "{line}");
        }
        let one = |line: &str| replies(format!("{line}\r\n").as_bytes(), 100).unwrap().remove(0);
        assert_eq!((one("257 \"/a \"\"b\"\"\" is it").folder().as_deref(), one("257 \"/a").folder(), one("213 77").size(), one("213 -1").size()), (Some("/a \"b\""), None, Some(77), None));
        assert!(one("211-x\r\n MLST type*;\r\n UTF8\r\n211 end").has("mlst"));
    }

    #[test]
    fn lists() {
        let of = |line: &str| listed(line.as_bytes()).map(|e| (e.name, e.is_folder, e.is_link, e.size));
        for (line, name, folder, link, size) in [
            ("-rw-r--r--    1 ftp      ftp          1234 Dec 31 12:00 a file.txt", "a file.txt", false, false, Some(1234)),
            ("drwxr-xr-x   2 0        0            4096 Jan  5  2020 pub", "pub", true, false, Some(4096)),
            ("lrwxrwxrwx 1 root wheel 7 Jan 5 2020 new -> pub/new", "new", false, true, Some(7)),
            ("-rw-r--r--+ 1 nogroup 55 Feb 1 2021  led", " led", false, false, Some(55)),
            ("12-31-26  11:20PM       <DIR>          My Games", "My Games", true, false, None),
            ("12-31-2026  11:20PM             99 a.zip", "a.zip", false, false, Some(99)),
        ] {
            assert_eq!(of(line), Some((name.into(), folder, link, size)), "{line}");
        }
        for line in ["total 12", "", "-rw-r--r--", "-rw-r--r-- 1 a b 5 Jan 1 2020 ../x", "drwxr-xr-x 1 a b 5 Jan 1 2020 .", "12-31-26 11:20PM <DIR>", "é é é é é", "-rw-r--r-- é é é é é é é é é"] {
            assert_eq!(of(line), None, "{line}");
        }
        let e = told(b"Type=file;Size=12;modify=20200101000000; a b;c").unwrap();
        assert_eq!((e.name.as_str(), e.is_folder, e.size), ("a b;c", false, Some(12)));
        assert!(told(b"type=dir; x").unwrap().is_folder && told(b"type=cdir; .").is_none() && told(b"type=file; a/b").is_none() && told(b"x").is_none());
    }

    #[test]
    fn addresses() {
        let a = Address::parse("ftp://kim%40home:a%2Fb@FTP.example:2121/pub/a%20b.txt;type=i").unwrap();
        assert_eq!((a.user.as_deref(), a.password.as_deref(), a.host.as_str(), a.port, a.path.as_str()), (Some("kim@home"), Some("a/b"), "ftp.example", 2121, "pub/a b.txt"));
        assert_eq!(a.to_string(), "ftp://kim%40home@ftp.example:2121/pub/a%20b.txt");
        let a = Address::parse("ftp://a/b%3Btype=i").unwrap();
        assert!(a.path == "b;type=i" && Address::parse(&a.to_string()).unwrap() == a);
        assert!(Address::parse("ftp.example").unwrap().is_folder() && Address::parse("ftp://a/%2Fetc/").unwrap().path == "/etc/");
        for bad in ["ftp://", "ftp://a b/", "ftp://a:0/", "ftp://a/x%0D%0ADELE%20y", "ftp://a%0A@b/", "ftp://[::1]/", "ftp://a:x/"] {
            assert!(Address::parse(bad).is_err(), "{bad}");
        }
        assert_eq!((command("RETR", "a b"), command("RETR", "a\r\nDELE b"), command("PWD", "")), (Some(b"RETR a b\r\n".to_vec()), None, Some(b"PWD\r\n".to_vec())));
    }

    #[test]
    fn ends_of_lines() {
        for size in 1..9 {
            let (mut a, mut b) = (Ends::default(), Ends::default());
            let here: Vec<u8> = b"a\r\nb\r\r\nc\rd\r".chunks(size).flat_map(|p| a.here(p)).collect();
            assert_eq!([&here[..], a.last()].concat(), b"a\nb\r\nc\rd\r");
            let there: Vec<u8> = b"a\nb\r\n\n".chunks(size).flat_map(|p| b.there(p)).collect();
            assert_eq!(there, b"a\r\nb\r\n\r\n");
        }
        assert_eq!(["bin", "g", "bye", "?", "re"].map(known), [Ok("binary"), Ok("get"), Ok("quit"), Ok("help"), Err("which one: get, reget, rename?".into())]);
        assert_eq!(known("zz").err().map(|e| vec![e].len()), Some(1));
    }
}
