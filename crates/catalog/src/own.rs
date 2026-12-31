//! Sources that a person has written down, a line for each: a name, an address with `{words}` where the words go, and how it answers. Either a line for each
//! thing, `title | address | by | year | bytes | licence`, or JSON, and then the line says where in it everything is.

use crate::{Found, List, MOST, Place, licence, line, name_of, size, size_of, words_of, year};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use luneo_beam_classic::text::decode;
use luneo_beam_web::{Json, Url, encode};

/// Lines of the text that count.
const MOST_SOURCES: usize = 40;
pub const MOST_LIST: usize = 1 << 20;
const WORDS: &str = "{words}";
const FIELDS: [&str; 8] = ["list", "title", "file", "by", "year", "size", "licence", "kind"];
/// How the text begins that a person writes into.
pub const NEW: &str = "\
# Sources of your own for get, a line for each: a name, the address, and how it
# answers. {words} in the address is what you search for; without it all of a
# list is fetched, and searched here. What you may load from them is up to you.
#
# A text, a line for each thing:  title | address | by | year | bytes | licence
#   club https://example.org/search?q={words}
#   nas  http://nas/games.txt
#
# JSON: where the list is in it, and what its things call these.
#   shelf https://example.org/api?q={words} json list=results title=name file=url
# There are also by= year= size= licence= kind=; a.b is b in a, 0 the first one.
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    address: String,
    /// Where each of `FIELDS` is, if it answers with JSON.
    json: Option<Box<[String; 8]>>,
}

/// All of them, and what is wrong with the other lines.
pub fn sources(text: &str) -> (Vec<Source>, Vec<String>) {
    let (mut all, mut bad): (Vec<Source>, Vec<String>) = (Vec::new(), Vec::new());
    for (n, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if all.len() + bad.len() == MOST_SOURCES {
            break;
        }
        match Source::parse(l) {
            Ok(source) if all.iter().any(|s| s.name.eq_ignore_ascii_case(&source.name)) => bad.push(format!("line {}: there are two called {}", n + 1, source.name)),
            Ok(source) => all.push(source),
            Err(why) => bad.push(format!("line {}: {why}", n + 1)),
        }
    }
    (all, bad)
}

impl Source {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut words = text.split_whitespace();
        let name = words.next().unwrap_or_default();
        if name.len() > 20 || !name.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)) || ["archive", "csdb", "http", "https", "ftp"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
            return Err(format!("{}: a source can't have this name", line(name)));
        }
        let address = words.next().ok_or("the address is missing")?;
        Url::parse(&address.replace(WORDS, "x")).map_err(|why| format!("{}: {why}", line(address)))?;
        // Whoever is asked may not hang on what is searched for.
        if address.split_once("://").map_or(address, |a| a.1).split(['/', '?']).next().unwrap_or_default().contains(['{', '}']) {
            return Err("{words} goes behind the name of the server".into());
        }
        let json = match words.next() {
            None => None,
            Some("text") => None,
            Some("json") => {
                let mut fields = FIELDS.map(String::from);
                fields[0].clear();
                for word in words.by_ref() {
                    let (field, path) = word.split_once('=').filter(|w| !w.1.is_empty()).ok_or_else(|| format!("{}: isn't like title=name", line(word)))?;
                    let i = FIELDS.iter().position(|f| *f == field).ok_or_else(|| format!("{}: there is only {}", line(field), FIELDS.join(" ")))?;
                    fields[i] = path.into();
                }
                Some(Box::new(fields))
            }
            Some(other) => return Err(format!("{}: it answers with text or json", line(other))),
        };
        if words.next().is_some() {
            return Err("there is too much in it".into());
        }
        Ok(Self { name: name.into(), address: address.into(), json })
    }

    /// Who is asked, for people.
    pub fn place(&self) -> String {
        Url::parse(&self.ask("")).map(|u| u.place()).unwrap_or_default()
    }

    pub fn ask(&self, words: &str) -> String {
        self.address.replace(WORDS, &encode(&words.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

    /// `from`: where the answer came from in the end. Addresses in it may be short.
    pub fn list(&self, words: &str, from: &Url, answer: &[u8]) -> Result<List, String> {
        let is_whole = !self.address.contains(WORDS);
        let wanted: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let fits = |f: &Found| !is_whole || {
            let all = format!("{} {} {} {}", f.title, f.by, f.year, f.kind).to_lowercase();
            wanted.iter().all(|w| all.contains(w))
        };
        let mut found = Vec::new();
        let mut put = |f: Option<Found>| {
            found.extend(f.filter(fits));
            found.len() < MOST
        };
        match &self.json {
            Some(fields) => {
                let answer = Json::parse(answer).ok_or("its answer is no JSON")?;
                let Json::List(all) = at(&answer, &fields[0]).ok_or_else(|| format!("there is no {} in its answer", fields[0]))? else { return Err("list= doesn't lead to a list in its answer".into()) };
                for one in all {
                    if !put(of_json(fields, from, one)) {
                        break;
                    }
                }
            }
            None => {
                for l in decode(answer).lines() {
                    if !put(of_line(from, l)) {
                        break;
                    }
                }
            }
        }
        Ok(List { found, all: None })
    }
}

fn file(from: &Url, address: &str) -> Option<String> {
    let address = address.trim().replace(' ', "%20");
    if address.is_empty() { None } else { from.follow(&address).ok().map(|u| format!("{u}")) }
}

fn of_line(from: &Url, l: &str) -> Option<Found> {
    let l = l.trim();
    if l.is_empty() || l.starts_with('#') {
        return None;
    }
    let mut parts = l.split(if l.contains('|') { '|' } else { '\t' }).map(str::trim);
    let (mut title, address) = (line(parts.next()?), parts.next());
    // Only an address is enough.
    let address = file(from, address.unwrap_or(l))?;
    if !l.contains(['|', '\t']) || title.is_empty() {
        title = name_of(&address);
    }
    let mut next = || parts.next().unwrap_or_default();
    Some(Found { title, by: line(next()), year: year(next()), size: size(next()), licence: licence(next()), kind: String::new(), place: Place::File(address) })
}

/// `a.0.b`: b in the first of a. Nothing: all of it.
fn at<'a>(value: &'a Json, path: &str) -> Option<&'a Json> {
    path.split('.').filter(|p| !p.is_empty()).try_fold(value, |v, part| match v {
        Json::List(all) => all.get(part.parse::<usize>().ok()?),
        _ => v.get(part),
    })
}

fn of_json(fields: &[String; 8], from: &Url, one: &Json) -> Option<Found> {
    let [_, title, address, by, when, bytes, rights, kind] = fields;
    let words = |path: &str| words_of(at(one, path));
    let address = file(from, &words(address))?;
    let title = line(&words(title));
    Some(Found {
        title: if title.is_empty() { name_of(&address) } else { title },
        by: line(&words(by)),
        year: year(&words(when)),
        size: size_of(at(one, bytes)),
        licence: licence(&words(rights)),
        kind: line(&words(kind)),
        place: Place::File(address),
    })
}
