//! The menu's part of `/home/autoexec.sh`: two lines mark it, and between them stands what somebody has set, as the lines they would type. All other
//! lines of the file are the user's, and stay as they are, byte for byte. So does whatever they have written between the two: only the lines of a
//! setting that was changed are changed.
//!
//! The part comes first in the file. What the user's own lines say comes later and wins, and the menu tells it (`Against`).

use crate::{knobs::Knob, lines::COMMANDS, settings::Settings};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{PLACE, SHAPE};
use flyback_proto::Mode;

/// How the mode at the start was typed up to 0.3.0: what stands so in the menu's part is written anew, see `modern`.
const OLD_START: &str = "mode start";

pub const BEGIN: &str = "# --- settings from the menu ---";
pub const END: &str = "# --- end of the menu's settings ---";
/// For whoever reads the file.
const ABOUT: [&str; 2] = ["# Flyback changes the lines of this part when you set something in the menu.", "# Your own lines go below it: they run later and win."];
const BOM: &[u8] = b"\xEF\xBB\xBF";
/// No script is larger.
pub const LARGEST: usize = 64 << 10;

/// Why the file is left as it is. Nothing is lost by that: the settings are on the card, too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    NoBegin,
    NoEnd,
    Twice,
    NoText,
    TooLarge,
}

impl Left {
    /// Behind "autoexec.sh: ".
    pub fn why(self) -> &'static str {
        match self {
            Self::NoBegin => "the line before the menu's settings is missing",
            Self::NoEnd => "the line behind the menu's settings is missing",
            Self::Twice => "the menu's settings are there twice",
            Self::NoText => "it isn't a text",
            Self::TooLarge => "it is too large",
        }
    }
}

/// A line of the user's own that sets something else than it is now, and with each start again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Against {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    /// The whole file, if it isn't to stay as it is.
    pub text: Option<Vec<u8>>,
    /// The part wasn't there before.
    pub is_new: bool,
    pub against: Vec<Against>,
}

/// A line that sets something and does nothing else.
struct Sets<'a> {
    /// The command, or the mode that it is for: lines with the same one belong together.
    key: String,
    words: Vec<&'a str>,
}

impl<'a> Sets<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let line = line[..comment(line)].trim();
        if line.contains(|c: char| c.is_control() && c != '\t' || "\"'\\$`;&|<>(){}*?[]~!".contains(c)) {
            return None;
        }
        // `volume = 40` and `volume=40` are the same.
        let (before, after) = line.split_once('=').map_or((line, ""), |(a, b)| (a, b));
        let mut words: Vec<&str> = before.split_whitespace().chain(after.split_whitespace()).collect();
        if after.contains('=') {
            return None;
        }
        let set = words.first() == Some(&"set");
        if set {
            words.remove(0);
        }
        let (first, rest) = words.split_first()?;
        let key: String = match (*first, rest) {
            ("zone", [_]) if !set => "zone".into(),
            ("mode", ["-s", _]) if !set => OLD_START.into(),
            // Up to 0.3.0 it was typed so.
            ("mode", ["start", _]) if !set => OLD_START.into(),
            ("geometry" | "shape", [mode, pairs @ ..]) if !set && !pairs.is_empty() && pairs.len() % 2 == 0 && !PLACE.contains(mode) && !SHAPE.contains(mode) => format!("{first} {mode}"),
            (_, []) | (_, ["ask"]) => return None,
            (name, [word, ..]) => {
                let knob = Knob::of(name)?;
                // The commands of these names do more, but for that.
                if COMMANDS.contains(&name) && !set && !(name != "saver" && matches!(*word, "on" | "off")) {
                    return None;
                }
                knob.whole().map_or(name, |w| w.0).into()
            }
        };
        Some(Self { key, words })
    }

    /// Whether all that it says is as it is now.
    fn agrees(&self, now: &Settings) -> bool {
        let same = |a: &str, b: &str| a.trim_end_matches('%').trim_start_matches('+').eq_ignore_ascii_case(b.trim_end_matches('%').trim_start_matches('+'));
        let [first, rest @ ..] = &self.words[..] else { return true };
        match (*first, rest) {
            ("zone", [zone]) => flyback_home::Zone::parse(zone) == Some(now.zone),
            ("mode", [_, name]) => now.start.map_or(same(name, "none"), |s| same(name, s)),
            (first @ ("geometry" | "shape"), [name, pairs @ ..]) => {
                let is_shape = first == "shape";
                let Some(mode) = Mode::PRESETS.into_iter().chain(now.made()).find(|m| m.0 == *name) else { return true };
                let (values, names) = (now.geometry(mode.1, false, is_shape).values, if is_shape { &SHAPE[..] } else { &PLACE[..] });
                pairs.chunks(2).all(|pair| {
                    let at = names.iter().position(|n| same(n, pair[0]));
                    at.and_then(|i| Some((i, values.get(i)?))).is_none_or(|(i, v)| same(pair[1], &if is_shape || i < 2 { format!("{v}") } else { crate::percent(*v) }))
                })
            }
            (name, mut words) => {
                let is = |name: &str, word: &str| Knob::of(name).is_none_or(|k| same(&k.word(now), word));
                if words.len() % 2 == 1 {
                    if !is(name, words[0]) {
                        return false;
                    }
                    words = &words[1..];
                }
                words.chunks(2).all(|pair| is(&format!("{name}-{}", pair[0]), pair[1]))
            }
        }
    }
}

/// Where a comment begins behind something, or else the length of the line.
fn comment(line: &str) -> usize {
    line.char_indices().find(|(i, c)| *c == '#' && line[..*i].chars().next_back().is_none_or(char::is_whitespace)).map_or(line.len(), |(i, _)| i)
}

/// The same with the space before it.
fn tail(line: &str) -> &str {
    &line[line[..comment(line)].trim_end().len()..]
}

/// A line without its end.
fn bare(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// What one sees of it. Some editors begin a file with a sign of their own.
fn seen(line: &[u8]) -> &[u8] {
    line.strip_prefix(BOM).unwrap_or(line).trim_ascii()
}

fn sets(line: &[u8]) -> Option<Sets<'_>> {
    Sets::read(core::str::from_utf8(bare(line)).ok()?)
}

/// Where the part begins and ends: the numbers of the two lines.
fn find(lines: &[&[u8]]) -> Result<Option<(usize, usize)>, Left> {
    let all = |mark: &str| lines.iter().enumerate().filter(|(_, l)| seen(l).eq_ignore_ascii_case(mark.as_bytes())).map(|(i, _)| i).collect::<Vec<_>>();
    match (&all(BEGIN)[..], &all(END)[..]) {
        ([], []) => Ok(None),
        ([begin], [end]) if begin < end => Ok(Some((*begin, *end))),
        ([], _) => Err(Left::NoBegin),
        (_, []) => Err(Left::NoEnd),
        ([begin], [end]) if begin > end => Err(Left::NoBegin),
        _ => Err(Left::Twice),
    }
}

fn split(file: &[u8]) -> Result<Vec<&[u8]>, Left> {
    if file.len() > LARGEST {
        return Err(Left::TooLarge);
    }
    if file.contains(&0) {
        return Err(Left::NoText);
    }
    Ok(file.split_inclusive(|b| *b == b'\n').collect())
}

/// Whether nothing stands in the file but the part, and there nothing but settings. Running it can't stop the device, nor is there anything to see.
pub fn is_alone(file: &[u8]) -> bool {
    let Ok(lines) = split(file) else { return false };
    let Ok(Some((begin, end))) = find(&lines) else { return false };
    let is_empty = |line: &[u8]| matches!(seen(line), [] | [b'#', ..]);
    lines.iter().enumerate().all(|(i, line)| is_empty(line) || (begin..end).contains(&i) && sets(line).is_some())
}

/// The line as it is typed now, if the menu wrote it as it was typed up to 0.3.0.
fn renewed(line: &[u8]) -> Option<Vec<u8>> {
    sets(line).filter(|s| s.words.starts_with(&["mode", "start"]))?;
    let text = core::str::from_utf8(line).ok()?;
    Some(text.replacen("start", "-s", 1).into_bytes())
}

/// Whether the menu's part has lines that no longer work: then `update` writes them anew, also if nothing was changed.
pub fn is_old(file: &[u8]) -> bool {
    let Ok(lines) = split(file) else { return false };
    matches!(find(&lines), Ok(Some((begin, end))) if lines[begin..end].iter().any(|l| renewed(l).is_some()))
}

/// What of them stands in the file. The switch of the file itself isn't there: switched off it wouldn't run to say so.
fn wanted(now: &Settings) -> Vec<(String, String)> {
    now.lines(true).into_iter().filter_map(|line| Some((Sets::read(&line)?.key, line))).collect()
}

/// The settings that `a` and `b` have in another way, as they are typed.
pub fn differing(a: &Settings, b: &Settings) -> Vec<String> {
    let (a, b) = (wanted(a), wanted(b));
    let mut keys: Vec<String> = Vec::new();
    for (key, _) in a.iter().chain(&b) {
        let of = |all: &[(String, String)]| all.iter().filter(|l| l.0 == *key).map(|l| l.1.clone()).collect::<Vec<_>>();
        if !keys.contains(key) && of(&a) != of(&b) {
            keys.push(key.clone());
        }
    }
    keys
}

/// The file with what is set `now`, where `keys` were changed. `file`: as it is, `None` if there is none.
pub fn update(file: Option<&[u8]>, now: &Settings, keys: &[String]) -> Result<Update, Left> {
    let old = file.unwrap_or_default();
    let lines = split(old)?;
    let part = find(&lines)?;
    let wanted = wanted(now);
    let begin = part.map_or(0, |p| p.0);
    let end: &[u8] = match lines.get(begin) {
        Some(line) if line.ends_with(b"\r\n") => b"\r\n",
        _ => b"\n",
    };
    let mut new: Vec<u8> = Vec::with_capacity(old.len() + 1024);
    let add = |new: &mut Vec<u8>, line: &str| {
        new.extend_from_slice(line.as_bytes());
        new.extend_from_slice(end);
    };
    let Some((begin, last)) = part else {
        if wanted.is_empty() || keys.is_empty() {
            return Ok(Update { text: None, is_new: false, against: against(&lines, now, keys) });
        }
        // The signs of an editor and the name of the shell only count at the very beginning.
        let bom = if old.starts_with(BOM) { BOM.len() } else { 0 };
        let at = if old[bom..].starts_with(b"#!") { lines[0].len() } else { bom };
        new.extend_from_slice(&old[..at]);
        if at > bom && !new.ends_with(b"\n") {
            new.extend_from_slice(end);
        }
        [BEGIN].iter().chain(&ABOUT).for_each(|l| add(&mut new, l));
        wanted.iter().for_each(|l| add(&mut new, &l.1));
        add(&mut new, END);
        new.extend_from_slice(&old[at..]);
        return done(new, true, now, keys);
    };
    lines[..=begin].iter().for_each(|l| new.extend_from_slice(l));
    // Each line of the part as it will be, and what it sets.
    let mut inner: Vec<(Option<String>, Vec<u8>)> = lines[begin + 1..last].iter().map(|l| (sets(l).map(|s| s.key), renewed(l).unwrap_or_else(|| l.to_vec()))).collect();
    let rank = |key: &str| wanted.iter().position(|w| w.0 == key);
    for key in keys {
        let mut fresh: Vec<String> = wanted.iter().filter(|w| w.0 == *key).map(|w| w.1.clone()).collect();
        let theirs: Vec<usize> = inner.iter().enumerate().filter(|(_, l)| l.0.as_ref() == Some(key)).map(|(i, _)| i).collect();
        let at = match theirs.first() {
            Some(first) => {
                // What somebody has noted behind a line stays.
                for (n, i) in theirs.iter().enumerate() {
                    let note = core::str::from_utf8(bare(&inner[*i].1)).map_or("", tail);
                    if note.trim().is_empty() {
                        continue;
                    }
                    match fresh.get_mut(n) {
                        Some(line) => line.push_str(note),
                        None => fresh.push(note.trim().into()),
                    }
                }
                *first
            }
            // In the order in which they build on each other.
            None => inner.iter().position(|l| l.0.as_ref().and_then(|k| rank(k)) > rank(key)).unwrap_or(inner.len()),
        };
        theirs.iter().rev().for_each(|i| _ = inner.remove(*i));
        for (n, line) in fresh.iter().enumerate() {
            let mut data = Vec::new();
            add(&mut data, line);
            inner.insert(at + n, (Sets::read(line).map(|s| s.key), data));
        }
    }
    inner.iter().for_each(|l| new.extend_from_slice(&l.1));
    lines[last..].iter().for_each(|l| new.extend_from_slice(l));
    if new == old {
        return Ok(Update { text: None, is_new: false, against: against(&lines, now, keys) });
    }
    done(new, false, now, keys)
}

fn done(new: Vec<u8>, is_new: bool, now: &Settings, keys: &[String]) -> Result<Update, Left> {
    let lines = split(&new)?;
    // What was a note behind something may look like one of the two lines once it is alone.
    find(&lines)?;
    let against = against(&lines, now, keys);
    Ok(Update { text: Some(new), is_new, against })
}

/// The user's own lines below the part that set one of these to something else. Of several only the last one counts. One that is further in may only
/// run at times: nothing is said about it.
fn against(lines: &[&[u8]], now: &Settings, keys: &[String]) -> Vec<Against> {
    let from = find(lines).ok().flatten().map_or(0, |p| p.1);
    let own = |key: &String| {
        let all = lines.iter().enumerate().skip(from).filter(|(_, l)| !l.first().is_some_and(u8::is_ascii_whitespace));
        let (i, line, found) = all.filter_map(|(i, l)| Some((i, l, sets(l).filter(|s| s.key == *key)?))).next_back()?;
        let text = core::str::from_utf8(bare(line)).unwrap_or_default();
        (!found.agrees(now)).then(|| Against { line: i + 1, text: text[..comment(text)].trim().into() })
    };
    keys.iter().filter_map(own).collect()
}
