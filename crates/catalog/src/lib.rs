//! Where programs are to be had in the network: how one asks archive.org, CSDb and sources that a person has written down, and what they answer. Only
//! addresses out and bytes in: who fetches them, and when, is the shell's `get`.
//!
//! All of it comes from strangers. Everything has a limit, no number is believed, and no text leaves here with something in it that isn't a letter.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod archive;
pub mod csdb;
pub mod own;

use alloc::{string::{String, ToString}, vec::Vec};
use luneo_beam_classic::{mime, text::{clean, short}};
use luneo_beam_web::{Json, Url};

/// Of a list, and files of one thing. More of them nobody goes through.
pub const MOST: usize = 200;
pub const MOST_FILES: usize = 500;
/// Letters of a title or a name, and of a longer text.
const LINE: usize = 200;
const WORDS: usize = 6000;

/// Something in a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub by: String,
    pub year: String,
    pub size: Option<u64>,
    /// Empty if nobody has said any.
    pub licence: String,
    /// What it is or for which machine, as its source says it.
    pub kind: String,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Its source has more to say about it.
    Item(String),
    /// The address of the file itself.
    File(String),
}

impl Default for Place {
    fn default() -> Self {
        Place::Item(String::new())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub found: Vec<Found>,
    /// How many there are, if there may be more than these.
    pub all: Option<u64>,
}

/// Everything that is known about one thing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    pub about: Found,
    /// What stands there about its rights, in the words of whoever has brought it.
    pub rights: String,
    /// Lines.
    pub text: String,
    pub files: Vec<File>,
    /// Files that can't be had.
    pub shut: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub address: String,
    pub size: Option<u64>,
    /// In small letters.
    pub md5: Option<String>,
}

/// A line for the screen.
pub fn line(text: &str) -> String {
    let words = clean(&text.replace(['\n', '\r'], " "));
    short(words.split_whitespace().collect::<Vec<_>>().join(" ").as_str(), LINE).trim_end().into()
}

/// A line that may be a piece of a page.
fn stripped(page: &str) -> String {
    line(&mime::strip(short(page, WORDS)))
}

/// A text of several lines, that may be a page.
fn text(page: &str) -> String {
    let page = short(page, WORDS);
    let words = if page.contains('<') || page.contains('&') { mime::strip(page) } else { page.into() };
    let lines: Vec<String> = words.lines().map(|l| clean(l).trim_end().to_string()).collect();
    let mut out = String::new();
    let mut empty = true;
    for l in lines {
        // One line apart is enough.
        if !l.trim().is_empty() || !empty {
            out += &l;
            out.push('\n');
        }
        empty = l.trim().is_empty();
    }
    out.trim_end().into()
}

/// One text, a number, or some of them.
fn words_of(value: Option<&Json>) -> String {
    match value {
        Some(Json::Text(text)) => text.clone(),
        // Years and numbers of things.
        Some(Json::Number(n)) if *n >= 0.0 && *n < 1e15 && *n == (*n as u64) as f64 => (*n as u64).to_string(),
        Some(Json::List(all)) => all.iter().take(5).map(|v| if let Json::List(_) = v { String::new() } else { words_of(Some(v)) }).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// Bytes: as a number, or as a text with a number.
fn size_of(value: Option<&Json>) -> Option<u64> {
    match value? {
        Json::Number(n) if (0.0..1e15).contains(n) => Some(*n as u64),
        Json::Text(text) => size(text),
        _ => None,
    }
}

fn size(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|n| *n < 1_000_000_000_000_000)
}

/// The year in "1993-01-01" or "19 May 1993".
fn year(text: &str) -> String {
    let is_year = |w: &&str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()) && ("1900".."2100").contains(w);
    text.split(|c: char| !c.is_ascii_digit()).find(is_year).unwrap_or_default().into()
}

/// The short name of a licence by its address, or the words as they are.
pub fn licence(text: &str) -> String {
    let text = text.trim();
    let Ok(url) = Url::parse(text) else { return line(text) };
    if !text.contains("://") {
        return line(text);
    }
    let host = url.host.trim_start_matches("www.");
    let mut parts = url.path.split(['/', '?']).filter(|p| !p.is_empty());
    let (first, which, version) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    match (host, first) {
        ("creativecommons.org", "publicdomain") if which == "zero" => "CC0".into(),
        ("creativecommons.org", "publicdomain") => "public domain".into(),
        ("creativecommons.org", "licenses") if which == "publicdomain" => "public domain".into(),
        ("creativecommons.org", "licenses") => line(&["CC", &which.to_ascii_uppercase(), version].join(" ")).trim_end().into(),
        ("gnu.org" | "fsf.org", _) if url.path.contains("gpl") => if url.path.contains("lgpl") { "LGPL" } else { "GPL" }.into(),
        _ => line(host),
    }
}

/// `%20` and so on in an address, for a name.
pub fn decoded(text: &str) -> String {
    let (mut out, bytes, mut at) = (Vec::new(), text.as_bytes(), 0);
    while at < bytes.len() {
        let two = || core::str::from_utf8(bytes.get(at + 1..at + 3)?).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[at] == b'%').then(two).flatten() {
            Some(b) => {
                out.push(b);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    luneo_beam_classic::text::decode(&out)
}

/// What the file at an address is called.
pub fn name_of(address: &str) -> String {
    let path = address.split_once("://").map_or(address, |a| a.1).split(['?', '#']).next().unwrap_or_default();
    line(&decoded(path.split_once('/').map_or("", |p| p.1).rsplit('/').next().unwrap_or_default()))
}
