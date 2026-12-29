//! Pieces of lines, sizes and times as a person reads them.

use alloc::{format, string::String, vec, vec::Vec};
use luneo_beam_home::{Ink, Line, Span, Zone, day};

pub fn span(ink: Ink, text: impl Into<String>) -> Span {
    Span { ink, text: text.into() }
}

pub fn line(ink: Ink, text: impl Into<String>) -> Line {
    vec![span(ink, text)]
}

pub fn flat(line: &Line) -> String {
    line.iter().map(|s| s.text.as_str()).collect()
}

/// Tabs become spaces, and what isn't a letter a dot: the screen only gets what it can draw.
pub fn clean(line: Line) -> Line {
    let mut at = 0;
    let mut piece = |mut s: Span| {
        if s.text.contains(char::is_control) {
            let mut text = String::new();
            for c in s.text.chars() {
                match c {
                    '\t' => (0..8 - at % 8).for_each(|_| {
                        text.push(' ');
                        at += 1;
                    }),
                    c => {
                        text.push(if c.is_control() { '.' } else { c });
                        at += 1;
                    }
                }
            }
            s.text = text;
        } else {
            at += s.text.chars().count();
        }
        s
    };
    line.into_iter().map(&mut piece).collect()
}

/// Not more letters than this.
pub fn short(mut text: String, most: usize) -> String {
    if let Some((at, _)) = text.char_indices().nth(most) {
        text.truncate(at);
        text += " ...";
    }
    text
}

pub fn size(bytes: u64) -> String {
    const K: u64 = 1024;
    let tenths = |unit: u64, name: char| match bytes * 10 / unit {
        t @ ..100 => format!("{}.{}{name}", t / 10, t % 10),
        t => format!("{}{name}", t / 10),
    };
    match bytes {
        ..1000 => format!("{bytes}"),
        1000..1_000_000 => tenths(K, 'k'),
        1_000_000..1_000_000_000 => tenths(K * K, 'M'),
        _ => tenths(K * K * K, 'G'),
    }
}

pub fn count(n: usize, thing: &str) -> String {
    format!("{n} {thing}{}", if n == 1 { "" } else { "s" })
}

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// How long ago, or the day it was there.
pub fn age(now: u64, then: u64, zone: Zone) -> String {
    if then == 0 {
        return String::new();
    }
    // A clock that isn't set yet, or was wrong once.
    match now.checked_sub(then) {
        Some(..MINUTE) => "just now".into(),
        Some(a @ ..HOUR) => format!("{} min ago", a / MINUTE),
        Some(a @ ..DAY) => format!("{} h ago", a / HOUR),
        Some(a) if a < 14 * DAY => format!("{} ago", count((a / DAY) as usize, "day")),
        _ => date(zone.local(then)),
    }
}

/// 2026-12-28
pub fn date(time: u64) -> String {
    let (y, m, d) = day(time);
    format!("{y}-{m:02}-{d:02}")
}

pub fn clock(time: u64) -> String {
    format!("{:02}:{:02}", time % DAY / HOUR, time % HOUR / MINUTE)
}

/// `12`, `$0400`, `0x400`
pub fn number(text: &str) -> Option<u64> {
    match text.strip_prefix('$').or_else(|| text.strip_prefix("0x")).or_else(|| text.strip_prefix("0X")) {
        Some(hex) if !hex.starts_with('+') => u64::from_str_radix(hex, 16).ok(),
        Some(_) => None,
        None => Some(text).filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).and_then(|t| t.parse().ok()),
    }
}

/// UTF-8, and what isn't is taken for Latin-1.
pub fn decode(mut bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    loop {
        match core::str::from_utf8(bytes) {
            Ok(good) => {
                text.push_str(good);
                return text;
            }
            Err(e) => {
                let (good, bad) = bytes.split_at(e.valid_up_to());
                text.push_str(core::str::from_utf8(good).unwrap_or(""));
                text.push(char::from(bad[0]));
                bytes = &bad[1..];
            }
        }
    }
}

/// Bytes it needs, by and large.
pub fn bytes(line: &Line) -> usize {
    size_of::<Line>() + line.iter().map(|s| s.text.len() + size_of::<Span>()).sum::<usize>()
}

/// In pieces of so many letters.
pub fn cut(line: Line, most: usize) -> Vec<Line> {
    if line.iter().map(|s| s.text.len()).sum::<usize>() <= most {
        return vec![line];
    }
    let (mut all, mut now, mut room) = (Vec::new(), Vec::new(), most);
    for s in line {
        let mut rest = s.text.as_str();
        while !rest.is_empty() {
            if room == 0 {
                all.push(core::mem::take(&mut now));
                room = most;
            }
            let end = rest.char_indices().nth(room).map_or(rest.len(), |(i, _)| i);
            let (piece, behind) = rest.split_at(end);
            room -= piece.chars().count();
            now.push(span(s.ink, piece));
            rest = behind;
        }
    }
    all.push(now);
    all
}

/// Places that are marked in one line: each needs more than its letters.
const MOST_MARKS: usize = 100;

/// The line with every place, if there aren't too many, where `needle` (lower case) is in it, brighter. `None`: it isn't.
pub fn mark(line: &Line, needle: &[char]) -> Option<Line> {
    let text = flat(line);
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| crate::path::low(*c)).collect();
    if needle.is_empty() {
        return Some(line.clone());
    }
    let first = lower.windows(needle.len()).position(|w| w == needle)?;
    // Whoever has inks of its own keeps them.
    if line.len() != 1 {
        return Some(line.clone());
    }
    let (mut marked, mut from, mut at) = (Vec::new(), 0, first);
    let ink = line[0].ink;
    let mut push = |ink, piece: &[char]| {
        if !piece.is_empty() {
            marked.push(span(ink, piece.iter().collect::<String>()));
        }
    };
    let mut n = 0;
    while at + needle.len() <= lower.len() && n < MOST_MARKS {
        if lower[at..].starts_with(needle) {
            n += 1;
            push(ink, &chars[from..at]);
            push(Ink::Bright, &chars[at..at + needle.len()]);
            at += needle.len();
            from = at;
        } else {
            at += 1;
        }
    }
    push(ink, &chars[from..]);
    Some(marked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_times() {
        assert_eq!([0, 999, 1000, 174_848, 1 << 21, 30 << 30].map(size), ["0", "999", "0.9k", "170k", "2.0M", "30G"]);
        assert_eq!((number("$0400"), number("0x10"), number("12"), number("x"), number("+1"), number("$")), (Some(1024), Some(16), Some(12), None, None, None));
        assert_eq!((date(1_798_416_000), clock(1_798_416_000 + 3_720)), ("2026-12-28".into(), "01:02".into()));
        assert_eq!(age(10_000, 9_990, Zone::Utc), "just now");
        assert_eq!((age(100_000, 10_000, Zone::Utc), age(5, 86_400, Zone::Utc), age(5, 0, Zone::Utc)), ("1 day ago".into(), "1970-01-02".into(), "".into()));
    }

    #[test]
    fn letters() {
        assert_eq!(decode(b"a\xC3\xA4b\xE4"), "aäbä");
        assert_eq!(flat(&clean(line(Ink::Normal, "a\tb\u{1}"))), "a       b.");
        let marked = mark(&line(Ink::Normal, "a Big big"), &['b', 'i', 'g']).unwrap();
        assert_eq!(marked.iter().map(|s| (s.ink, s.text.as_str())).collect::<Vec<_>>(), [(Ink::Normal, "a "), (Ink::Bright, "Big"), (Ink::Normal, " "), (Ink::Bright, "big")]);
        assert!(mark(&line(Ink::Normal, "abc"), &['x']).is_none());
    }
}
