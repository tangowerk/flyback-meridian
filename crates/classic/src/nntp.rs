//! News (NNTP, RFC 3977 and 5536): groups, what is in them, who answered to whom, and what somebody writes there.

use crate::{Lines, mime, text::{self, is_one_line, line as shown, number}};
use alloc::{collections::BTreeMap, format, string::{String, ToString}, vec, vec::Vec};

pub const PORT: u16 = 119;
pub const SECURE: u16 = 563;
/// Of a line that comes from there, and of one that goes there.
const LONGEST: usize = 8000;
const MOST_SENT: usize = 510;
/// Pieces in which the numbers of a group were read.
const MOST_RANGES: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub code: u16,
    /// As they are, for whoever reads numbers in them.
    pub raw: Vec<u8>,
}

impl Status {
    pub fn words(&self) -> String {
        shown(&self.raw)
    }

    pub fn is_good(&self) -> bool {
        self.code / 100 == 2
    }

    /// Of `GROUP`: how many, the first, the last, its name.
    pub fn group(&self) -> Option<Group> {
        let parts = text::words(&self.raw);
        let [count, first, last, name, ..] = parts[..] else { return None };
        let name = core::str::from_utf8(name).ok().filter(|n| is_group(n))?;
        let group = Group { name: name.into(), count: number(count)?, first: number(first)?, last: number(last)? };
        (self.code == 211).then_some(group)
    }
}

/// Takes apart what a server says: lines that say how it is, and texts that end with a point.
pub struct Answers(Lines);

impl Default for Answers {
    fn default() -> Self {
        Self(Lines::new(LONGEST))
    }
}

impl Answers {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.0.feed(bytes);
    }

    pub fn status(&mut self) -> Result<Option<Status>, &'static str> {
        let Some(line) = self.0.line() else { return Ok(None) };
        let code = line.get(..3).and_then(number).filter(|c| (100..600).contains(c) && line.get(3).is_none_or(|b| *b == b' '));
        code.map(|code| Some(Status { code: code as u16, raw: line.get(4..).unwrap_or_default().to_vec() })).ok_or("whoever answers there doesn't speak NNTP")
    }

    /// The next line of a text; `Some(None)`: that was all.
    pub fn row(&mut self) -> Option<Option<Vec<u8>>> {
        let mut line = self.0.line()?;
        if line == b"." {
            return Some(None);
        }
        if line.starts_with(b".") {
            line.remove(0);
        }
        Some(Some(line))
    }
}

/// A line for the server. `None`: this can't be said in one line.
pub fn command(words: &str) -> Option<Vec<u8>> {
    (is_one_line(words) && words.len() <= MOST_SENT).then(|| format!("{words}\r\n").into_bytes())
}

pub fn is_group(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-_.&".contains(&b) || b >= 0x80) && !name.chars().any(char::is_control)
}

/// The numbers may be old ones: articles go away again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub count: u64,
    pub first: u64,
    pub last: u64,
}

/// A line of `LIST ACTIVE`: `name last first y`.
pub fn active(line: &[u8]) -> Option<Group> {
    let parts = text::words(line);
    let name = core::str::from_utf8(parts.first()?).ok().filter(|n| is_group(n))?;
    let (last, first) = (number(parts.get(1)?)?, number(parts.get(2)?)?);
    Some(Group { name: name.into(), count: last.checked_sub(first).map_or(0, |n| n.saturating_add(1)), first, last })
}

/// What a list tells of an article.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub number: u64,
    pub subject: String,
    /// Only the name of who has written it.
    pub from: String,
    /// Seconds since 1970, in UTC.
    pub time: Option<u64>,
    pub id: String,
    /// Those that it answers to, the oldest first.
    pub answers: Vec<String>,
}

/// A line of `OVER`.
pub fn head(line: &[u8]) -> Option<Head> {
    let mut parts = line.split(|b| *b == b'\t');
    let mut next = || parts.next().unwrap_or_default();
    let number = number(next())?;
    let subject = text::clean(&mime::words(next()));
    let from = name(&text::clean(&mime::words(next())));
    let time = date(&text::decode(next()));
    let id = shown(next()).trim().to_string();
    let answers = ids(&text::decode(next()));
    Some(Head { number, subject: subject.trim().into(), from, time, id, answers })
}

/// Names of articles in a line, at most the first and the last few.
fn ids(line: &str) -> Vec<String> {
    let mut all: Vec<String> = line.split_whitespace().filter(|i| is_id(i)).map(String::from).collect();
    if all.len() > 20 {
        all.drain(1..all.len() - 19);
    }
    all
}

pub fn is_id(id: &str) -> bool {
    id.len() > 2 && id.len() <= 250 && id.starts_with('<') && id.ends_with('>') && id.bytes().all(|b| b.is_ascii_graphic())
}

/// `Kim <kim@a.example>`, `kim@a.example (Kim)` and the like.
pub fn name(from: &str) -> String {
    let inside = |a: char, b: char| from.split_once(a).and_then(|(front, rest)| rest.rsplit_once(b).map(|(inside, _)| (front, inside)));
    let (front, address) = inside('<', '>').unwrap_or((from, ""));
    let name = front.trim().trim_matches('"').trim();
    let name = if address.is_empty() { inside('(', ')').map_or(name, |i| i.1.trim()) } else { name };
    if name.is_empty() { address.into() } else { name.into() }
}

/// `Thu, 31 Dec 2026 18:05:09 +0100`
pub fn date(text: &str) -> Option<u64> {
    let text = text.split_once(',').map_or(text, |t| t.1);
    let mut parts = text.split_whitespace();
    let day: u64 = parts.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    let month = parts.next()?.to_ascii_lowercase();
    let month = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| month.starts_with(m))? as u64 + 1;
    let year: u64 = parts.next()?.parse().ok()?;
    let year = match year {
        0..50 => year + 2000,
        50..100 => year + 1900,
        1970..3000 => year,
        _ => return None,
    };
    let mut clock = parts.next().unwrap_or("0:0").split(':').map(|n| n.parse::<u64>().unwrap_or(0));
    let mut next = |most: u64| clock.next().unwrap_or(0).min(most);
    let seconds = next(23) * 3600 + next(59) * 60 + next(60);
    // Days since 1970, with years that begin in March.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = (y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1).checked_sub(719_468)?;
    let zone = parts.next().unwrap_or_default();
    let shift = zone.get(1..5).and_then(|z| z.parse::<u64>().ok()).map_or(0, |z| (z / 100).min(14) * 3600 + z % 100 * 60);
    let time = days * 86_400 + seconds;
    if zone.starts_with('-') { Some(time + shift) } else { time.checked_sub(shift) }
}

/// Without `Re:`, for comparing.
fn bare(subject: &str) -> String {
    let mut subject = subject.trim();
    while let Some((front, rest)) = subject.split_once(':').filter(|(f, _)| ["re", "aw", "sv", "antw"].iter().any(|r| f.trim().eq_ignore_ascii_case(r))) {
        let _ = front;
        subject = rest.trim_start();
    }
    subject.to_lowercase()
}

/// The order in which they are shown, and how deep each stands below the one it answers: what is talked of just now comes first.
/// `heads` are in the order of their numbers, and nothing answers to what came later: so no answer leads in a circle.
pub fn threads(heads: &[Head]) -> Vec<(usize, usize)> {
    let (mut by_id, mut by_subject): (BTreeMap<&str, usize>, BTreeMap<String, usize>) = Default::default();
    // The beginning of its thread, and when somebody wrote there last.
    let (mut root, mut latest) = (Vec::with_capacity(heads.len()), vec![(0, 0); heads.len()]);
    let mut below: Vec<Vec<usize>> = vec![Vec::new(); heads.len()];
    for (i, h) in heads.iter().enumerate() {
        let subject = bare(&h.subject);
        let is_answer = subject.len() < h.subject.trim().len();
        let parent = h.answers.iter().rev().find_map(|a| by_id.get(a.as_str())).or_else(|| by_subject.get(&subject).filter(|_| is_answer)).copied();
        match parent {
            Some(p) => {
                below[p].push(i);
                root.push(root[p]);
            }
            None => {
                by_subject.insert(subject, i);
                root.push(i);
            }
        }
        by_id.insert(&h.id, i);
        let last = &mut latest[root[i]];
        *last = (*last).max((h.time.unwrap_or(0), h.number));
    }
    let mut roots: Vec<usize> = (0..heads.len()).filter(|i| root[*i] == *i).collect();
    roots.sort_by_key(|r| core::cmp::Reverse(latest[*r]));
    let mut all = Vec::with_capacity(heads.len());
    for r in roots {
        let mut open = vec![(r, 0)];
        while let Some((i, deep)) = open.pop() {
            all.push((i, deep));
            open.extend(below[i].iter().rev().map(|b| (*b, deep + 1)));
        }
    }
    all
}

/// Numbers of articles that were read: `1-512,514`. In order, without gaps between two that touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read(Vec<(u64, u64)>);

impl Read {
    pub fn parse(text: &str) -> Self {
        let mut all = Self::default();
        for part in text.split(',').take(MOST_RANGES) {
            let (a, b) = part.trim().split_once('-').unwrap_or((part.trim(), part.trim()));
            if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
                all.add(a, b);
            }
        }
        all
    }

    pub fn has(&self, n: u64) -> bool {
        self.0.iter().any(|r| (r.0..=r.1).contains(&n))
    }

    pub fn add(&mut self, from: u64, to: u64) {
        if from > to {
            return;
        }
        let (mut from, mut to) = (from, to);
        self.0.retain(|r| {
            let touches = r.0 <= to.saturating_add(1) && from <= r.1.saturating_add(1);
            if touches {
                (from, to) = (from.min(r.0), to.max(r.1));
            }
            !touches
        });
        let at = self.0.partition_point(|r| r.0 < from);
        self.0.insert(at, (from, to));
        if self.0.len() > MOST_RANGES {
            // The oldest ones count as read.
            self.0[1].0 = self.0[0].0;
            self.0.remove(0);
        }
    }

    pub fn remove(&mut self, n: u64) {
        let Some(at) = self.0.iter().position(|r| (r.0..=r.1).contains(&n)) else { return };
        let (from, to) = self.0.remove(at);
        if n < to {
            self.0.insert(at, (n + 1, to));
        }
        if from < n {
            self.0.insert(at, (from, n - 1));
        }
    }

    /// How many of these weren't.
    pub fn unread(&self, first: u64, last: u64) -> u64 {
        if last < first {
            return 0;
        }
        let read: u64 = self.0.iter().map(|r| r.1.min(last).checked_sub(r.0.max(first)).map_or(0, |n| n.saturating_add(1))).fold(0, u64::saturating_add);
        (last - first).saturating_add(1).saturating_sub(read)
    }
}

impl core::fmt::Display for Read {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        for (i, (a, b)) in self.0.iter().enumerate() {
            let comma = if i > 0 { "," } else { "" };
            if a == b { write!(f, "{comma}{a}")? } else { write!(f, "{comma}{a}-{b}")? }
        }
        Ok(())
    }
}

/// Its writer wants answers by mail and not in the group.
pub fn wants_mail(m: &mime::Message) -> bool {
    m.header("followup-to").trim().eq_ignore_ascii_case("poster")
}

/// A text to begin with, for whoever writes to a group, or answers to an article there.
pub fn draft(group: &str, who: &str, to: Option<&mime::Message>) -> String {
    let Some(m) = to else { return format!("Newsgroups: {group}\nSubject: \nFrom: {who}\n\n") };
    let raw = |name: &str| m.raw(name).map_or(String::new(), text::decode);
    let subject = m.header("subject");
    let subject = if bare(&subject).len() < subject.trim().len() { subject } else { format!("Re: {subject}") };
    // Where its writer wants the answers, if that is a group.
    let wanted = raw("followup-to");
    let group = Some(wanted.trim()).filter(|w| !w.is_empty() && !wants_mail(m) && w.split(',').all(|g| is_group(g.trim()))).unwrap_or(group);
    let mut answers = ids(&raw("references"));
    answers.extend(Some(raw("message-id").trim().to_string()).filter(|i| is_id(i)));
    let mut out = format!("Newsgroups: {group}\nSubject: {subject}\nFrom: {who}\nReferences: {}\n\n{} wrote:\n", answers.join(" "), name(&m.header("from")));
    // Nobody wants the signature again.
    for line in m.text().0.lines().take_while(|l| l.trim_end_matches('\r') != "-- ") {
        let line = text::clean(line);
        out += &format!("{}{}\n", if line.starts_with('>') { ">" } else { "> " }, line.trim_end());
    }
    out + "\n"
}

/// What is sent, made of the text that somebody has written. The error is for a person.
pub fn article(draft: &str, agent: &str) -> Result<Vec<u8>, &'static str> {
    let draft = draft.replace("\r\n", "\n");
    let (head, body) = draft.split_once("\n\n").ok_or("an empty line has to part the head from the text")?;
    let mut out = String::new();
    let (mut has_groups, mut has_subject, mut has_from) = (false, false, false);
    for line in head.lines().filter(|l| !l.trim().is_empty()) {
        let (name, value) = line.split_once(':').ok_or("the lines of the head are like \"Subject: words\"")?;
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || value.chars().any(char::is_control) {
            return Err("the lines of the head are like \"Subject: words\"");
        }
        if value.is_empty() {
            continue;
        }
        let value = match name.to_ascii_lowercase().as_str() {
            "newsgroups" => {
                has_groups = value.split(',').all(|g| is_group(g.trim()));
                value.split(',').map(str::trim).collect::<Vec<_>>().join(",")
            }
            "subject" => {
                has_subject = true;
                mime::to_words(value)
            }
            "from" => {
                let (name, address) = value.split_once('<').unwrap_or(("", value));
                let bare = address.trim_end_matches('>').trim();
                has_from = bare.contains('@') && bare.bytes().all(|b| b.is_ascii_graphic());
                if name.trim().is_empty() { bare.into() } else { format!("{} <{bare}>", mime::to_words(name.trim())) }
            }
            "references" => ids(value).join("\r\n "),
            _ => mime::to_words(value),
        };
        out += &format!("{name}: {value}\r\n");
    }
    match () {
        _ if !has_groups => return Err("Newsgroups: has to say a group"),
        _ if !has_subject => return Err("it has no Subject"),
        _ if !has_from => return Err("From: has to be like Kim <kim@example.org>"),
        _ if !body.lines().any(|l| !l.trim().is_empty() && !l.starts_with('>') && !l.ends_with(" wrote:")) => return Err("there is nothing new in it"),
        _ => (),
    }
    out += &format!("User-Agent: {agent}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n");
    for line in body.trim_end().lines() {
        if line.starts_with('.') {
            out.push('.');
        }
        out.extend(line.chars().filter(|c| !matches!(c, '\r' | '\0')));
        out += "\r\n";
    }
    Ok((out + ".\r\n").into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_server_says() {
        let mut a = Answers::default();
        a.feed(b"200 hello\r\n211 3 10 12 comp.sys.pi\r\n1\r\n..x\r\n.\r\n");
        assert_eq!(a.status().unwrap().map(|s| (s.code, s.words(), s.is_good())), Some((200, "hello".into(), true)));
        assert_eq!(a.status().unwrap().and_then(|s| s.group()), Some(Group { name: "comp.sys.pi".into(), count: 3, first: 10, last: 12 }));
        assert_eq!((a.row(), a.row(), a.row(), a.row()), (Some(Some(b"1".to_vec())), Some(Some(b".x".to_vec())), Some(None), None));
        a.feed(b"HTTP/1.1 400\r\n");
        assert!(a.status().is_err());
        assert_eq!(active(b"a.b 12 10 y"), Some(Group { name: "a.b".into(), count: 3, first: 10, last: 12 }));
        assert!(active(b"a.b 9 10 y").unwrap().count == 0 && active(b"a\x1b 1 2 y").is_none() && active(b"a").is_none());
        assert!(command("GROUP a\r\nPOST").is_none() && command(&"x".repeat(600)).is_none());
    }

    #[test]
    fn dates_and_names() {
        for (text, time) in [
            ("Thu, 31 Dec 2026 18:05:09 +0100", Some(1_798_736_709)), ("1 Jan 1970 00:00:00 GMT", Some(0)), ("29 Feb 24 12:00 -0500", Some(1_709_226_000)), ("1 Jan 1970 00:00 +0100", None), ("x", None), ("99 Jan 2020", None), ("1 Jan 99999999999", None),
        ] {
            assert_eq!(date(text), time, "{text}");
        }
        assert_eq!(["Kim <k@a>", "\"Kim A\" <k@a>", "k@a (Kim)", "<k@a>", "k@a", ""].map(name), ["Kim", "Kim A", "Kim", "k@a", "k@a", ""]);
    }

    fn one(number: u64, subject: &str, answers: &[u64]) -> Head {
        Head { number, subject: subject.into(), id: format!("<{number}@a>"), answers: answers.iter().map(|a| format!("<{a}@a>")).collect(), time: Some(number), ..Head::default() }
    }

    #[test]
    fn who_answers_whom() {
        let all = [one(1, "A", &[]), one(2, "B", &[]), one(3, "Re: A", &[1]), one(4, "Re: A", &[1, 3]), one(5, "Re: B", &[99]), one(6, "Re: A", &[1]), one(7, "C", &[7]), one(8, "D", &[9]), one(9, "E", &[8])];
        assert_eq!(threads(&all).iter().map(|(i, d)| (all[*i].number, *d)).collect::<Vec<_>>(), [(8, 0), (9, 1), (7, 0), (1, 0), (3, 1), (4, 2), (6, 1), (2, 0), (5, 1)]);
        let h = head(b"5\tRe: =?utf-8?Q?=C3=A4?=\t=?utf-8?Q?J=C3=B6?= <j@a>\t1 Jan 1970 00:00:05 GMT\t<5@a>\t<1@a> x <2@a>\t100\t3").unwrap();
        assert_eq!((h.subject.as_str(), h.from.as_str(), h.time, h.answers.len()), ("Re: ä", "Jö", Some(5), 2));
        assert!(head(b"x\ty").is_none() && head(b"5").is_some());
        // Very deep ones don't take the stack.
        let deep: Vec<_> = (1..5000).map(|n| one(n, "x", &[n - 1])).collect();
        assert_eq!(threads(&deep).last(), Some(&(4998, 4998)));
    }

    #[test]
    fn what_was_read() {
        let mut r = Read::parse("1-5, 7,x,9-8,20-30");
        assert_eq!((r.to_string().as_str(), r.unread(1, 10), r.has(6), r.unread(5, 1), r.unread(25, 40)), ("1-5,7,20-30", 4, false, 0, 10));
        r.add(6, 6);
        r.add(8, 19);
        assert_eq!(r.to_string(), "1-30");
        r.remove(10);
        r.remove(1);
        assert_eq!(r.to_string(), "2-9,11-30");
        r.add(0, u64::MAX);
        assert_eq!(r.unread(0, u64::MAX), 0);
        let mut many = Read::default();
        (0..3000).for_each(|n| many.add(n * 2, n * 2));
        assert_eq!((many.0.len(), many.has(5000)), (MOST_RANGES, true));
    }

    #[test]
    fn writing() {
        let m = mime::Message::read(b"From: Jo <jo@a>\r\nSubject: =?utf-8?Q?=C3=A4?=\r\nMessage-ID: <2@a>\r\nReferences: <1@a>\r\nFollowup-To: poster\r\n\r\nhello\r\n> before\r\n-- \r\nJo\r\n");
        let text = draft("a.b", "Kim <kim@a.example>", Some(&m));
        assert!(wants_mail(&m));
        assert_eq!(text, "Newsgroups: a.b\nSubject: Re: ä\nFrom: Kim <kim@a.example>\nReferences: <1@a> <2@a>\n\nJo wrote:\n> hello\n>> before\n\n");
        assert_eq!(article(&text, "x"), Err("there is nothing new in it"));
        let sent = String::from_utf8(article(&(text + ".hidden ü\n"), "Flyback").unwrap()).unwrap();
        assert!(sent.contains("Subject: =?UTF-8?B?") && sent.contains("References: <1@a>\r\n <2@a>\r\n") && sent.ends_with("\r\n..hidden ü\r\n.\r\n") && !sent.contains("\n.\r\nx"), "{sent}");
        for (head, why) in [("Newsgroups: a.b\nSubject: x\nFrom: kim", "From"), ("Subject: x\nFrom: a@b", "Newsgroups"), ("Newsgroups: a.b\nSubject:\nFrom: a@b", "Subject"), ("rubbish", "head")] {
            assert!(article(&format!("{head}\n\ntext"), "x").unwrap_err().contains(why), "{head}");
        }
    }
}
