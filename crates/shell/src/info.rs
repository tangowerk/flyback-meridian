//! What there is and how it stands: `tree`, `stat`, `file`, `free`, `uptime`, `uname`, `hostname` and `cal`.

use crate::{
    commands::{say, say_all},
    fit::{self, Column},
    more::made,
    path,
    streams::{Fixed, Input},
    table::Flags,
    text,
    walk::{Walk, Way},
    when,
    work::{Ctx, Found, Res, Thing},
};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Entry, Ink, Kind, Line, Zone};

pub struct Tree {
    /// Hidden ones, too.
    pub all: bool,
    pub folders: bool,
    pub deepest: usize,
}

pub fn tree(ctx: &Ctx, starts: Vec<Found>, how: Tree) -> Input {
    let ctx = ctx.clone();
    made(move |mouth| async move {
        let keep = |folder: &str, mut all: Vec<Entry>| {
            all.retain(|e| (how.all || !path::is_aside(folder, &e.name)) && (!how.folders || e.kind == Kind::Folder));
            all
        };
        // A name that goes on below itself would look like a branch. In the deepest folders some letters have to do.
        let cut = |name: &str, front: usize| fit::middle(name, ctx.width().map_or(usize::MAX, |room| room.saturating_sub(front).max(6)));
        let (mut folders, mut files) = (0, 0);
        for start in starts {
            if !start.is_folder() {
                files += 1;
                mouth.line(&cut(&start.entry.name, 0)).await;
                continue;
            }
            mouth.line(&cut(&start.entry.name, 0)).await;
            folders += 1;
            let mut walk = Walk::new();
            // Of each folder: its path, and what stands in front of its names.
            walk.enter((start.path.clone(), String::new()), keep(&start.path, ctx.list(&start.path).await?))?;
            while let Some(way) = walk.next() {
                let Way::To((folder, front), entry) = way else { continue };
                let (place, front) = (path::join(folder, &entry.name), front.clone());
                let last = walk.is_last();
                mouth.line(&format!("{front}{}{}", if last { "└── " } else { "├── " }, cut(&entry.name, 4 * walk.depth()))).await;
                if entry.kind != Kind::Folder {
                    files += 1;
                    continue;
                }
                folders += 1;
                if walk.depth() < how.deepest {
                    let front = front + if last { "    " } else { "│   " };
                    match ctx.list(&place).await {
                        Ok(all) => {
                            let all = keep(&place, all);
                            walk.enter((place, front), all)?;
                        },
                        Err(why) => mouth.line(&format!("{front}[{why}]")).await,
                    }
                }
            }
        }
        let folders = if folders == 1 { "1 directory".into() } else { format!("{folders} directories") };
        mouth.line(&if how.folders { format!("\n{folders}") } else { format!("\n{folders}, {}", text::count(files, "file")) }).await;
        Ok(())
    })
}

/// What it is called in `stat`, as others say it: scripts compare it.
fn kind(e: &Entry) -> &'static str {
    match e.kind {
        Kind::Folder => "directory",
        Kind::Value => "value of a machine",
        _ if e.size == 0 => "regular empty file",
        _ => "regular file",
    }
}

/// `%n %s`
fn formatted(format: &str, name: &str, f: &Found, zone: Zone) -> Res<String> {
    let (mut out, mut rest) = (String::new(), format.chars());
    while let Some(c) = rest.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('n') => out += name,
            Some('s') => out += &format!("{}", f.entry.size),
            Some('F') => out += kind(&f.entry),
            Some('Y') => out += &format!("{}", f.entry.time),
            Some('y') => out += &when::date("%F %T %z", f.entry.time, zone)?,
            Some('%') => out.push('%'),
            c => return Err(format!("stat: %{} isn't known, only %n %s %F %y %Y", c.unwrap_or(' '))),
        }
    }
    Ok(out)
}

pub async fn stat(ctx: &Ctx, all: Vec<Found>, format: Option<&str>) -> Res<Input> {
    let zone = ctx.now(|w| w.zone()).await;
    let (format, ctx) = (format.map(String::from), ctx.clone());
    Ok(made(move |mouth| async move {
        for f in all {
            if let Some(format) = &format {
                mouth.line(&formatted(format, &f.entry.name, &f, zone)?).await;
                continue;
            }
            let time = if f.entry.time == 0 { "unknown".into() } else { when::date("%F %T %z", f.entry.time, zone)? };
            // Here the whole name is to be seen.
            for line in fit::hanging(&ctx, format!("  File: {}", f.entry.name), 8) {
                mouth.line(&line).await;
            }
            mouth.line(&format!("  Size: {}\n  Type: {}\nModify: {time}", f.entry.size, kind(&f.entry))).await;
        }
        Ok(())
    }))
}

/// Where these bytes stand in a file, and what it is then.
const MAGIC: &[(usize, &[u8], &str)] = &[
    (0, b"\x89PNG\r\n\x1a\n", "PNG image data"),
    (0, b"\xFF\xD8\xFF", "JPEG image data"),
    (0, b"GIF8", "GIF image data"),
    (0, b"BM", "PC bitmap"),
    (0, b"PK\x03\x04", "Zip archive data"),
    (0, b"\x1F\x8B", "gzip compressed data"),
    (0, b"BZh", "bzip2 compressed data"),
    (0, b"\xFD7zXZ\0", "XZ compressed data"),
    (0, b"7z\xBC\xAF\x27\x1C", "7-zip archive data"),
    (257, b"ustar", "tar archive"),
    (8, b"WAVE", "WAVE audio"),
    (0, b"ID3", "MP3 audio"),
    (0, b"\xFF\xFB", "MP3 audio"),
    (0, b"OggS", "Ogg data"),
    (0, b"fLaC", "FLAC audio"),
    (0, b"PSID", "SID tune of a C64"),
    (0, b"RSID", "SID tune of a C64"),
    (0, b"Extended Module: ", "XM module"),
    (1080, b"M.K.", "MOD module"),
    (0, b"C64 CARTRIDGE", "cartridge of a C64"),
    (0, b"NES\x1A", "cartridge of a NES"),
    (0, b"DOS", "disk of an Amiga"),
    (0, b"%PDF-", "PDF document"),
    (0, b"\x7FELF", "ELF, a program or library"),
    (0, b"MZ", "program for DOS or Windows"),
    (510, b"\x55\xAA", "boot sector, a disk or its image"),
];

fn content(name: &str, size: u64, start: &[u8]) -> String {
    if start.is_empty() {
        return "empty".into();
    }
    if let Some((_, _, what)) = MAGIC.iter().find(|(at, bytes, _)| start.get(*at..).is_some_and(|s| s.starts_with(bytes))) {
        // Where every PNG has its size.
        if let Some([a, b, c, d, e, f, g, h]) = start.get(16..24).filter(|_| start.starts_with(b"\x89PNG")) {
            return format!("{what}, {} x {}", u32::from_be_bytes([*a, *b, *c, *d]), u32::from_be_bytes([*e, *f, *g, *h]));
        }
        return (*what).into();
    }
    // A letter may be cut in two at the end of what was read.
    let whole = match core::str::from_utf8(start) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && (start.len() as u64) < size,
    };
    if crate::streams::is_binary(start) || !whole && start.iter().any(|b| (0x80..0xA0).contains(b)) {
        // These have no mark, only a size of their own.
        return match size {
            174_848 | 175_531 | 196_608 => "disk of a C64",
            901_120 => "disk of an Amiga",
            _ if name.to_ascii_lowercase().ends_with(".prg") => "program of a C64",
            _ => "data",
        }.into();
    }
    let letters = if start.is_ascii() { "ASCII text" } else if whole { "Unicode text, UTF-8 text" } else { "ISO-8859 text" };
    let ends = if start.windows(2).any(|w| w == b"\r\n") { ", with CRLF line terminators" } else { "" };
    let script = start.strip_prefix(b"#!").and_then(|s| s.split(|b| *b == b'\n').next()).map(text::decode).unwrap_or_default();
    // `#!/usr/bin/env python3`
    let by = script.split_whitespace().map(path::name).find(|w| *w != "env" && !w.is_empty());
    by.map_or_else(|| format!("{letters}{ends}"), |by| format!("{by} script, {letters}{ends}"))
}

pub async fn file(ctx: &Ctx, all: Vec<Found>, brief: bool) -> Res<Input> {
    let longest = all.iter().map(|f| f.entry.name.chars().count() + 1).max().unwrap_or(0);
    // What is in them isn't known yet: the longest that is often said, and a name that can be told from others.
    let widths = fit::widths(&[Column::Name, Column::Words], &[longest, 30], 1, ctx.width().unwrap_or(usize::MAX), 17);
    let most = ctx.width().map_or(usize::MAX, |room| room.saturating_sub(widths[0] + 1));
    let ctx = ctx.clone();
    Ok(made(move |mouth| async move {
        for f in all {
            let what = match f.entry.kind {
                Kind::Folder => "directory".into(),
                Kind::Value => kind(&f.entry).into(),
                Kind::State => "state of a game".into(),
                Kind::File | Kind::Game => match ctx.read(&f.path, 0, 4096).await {
                    Ok(start) => content(&f.entry.name, f.entry.size, &start),
                    Err(why) => {
                        ctx.fault(why);
                        continue;
                    }
                },
            };
            let name = fit::middle(&f.entry.name, widths[0].saturating_sub(1)) + ":";
            mouth.line(&if brief { what } else { format!("{name:<0$} {1}", widths[0], fit::end(&what, most)) }).await;
        }
        Ok(())
    }))
}

pub async fn free(ctx: &Ctx, unit: Option<char>) -> Input {
    let size = |n: u64| match unit {
        Some('b') => format!("{n}"),
        Some('k') => format!("{}", n >> 10),
        Some('m') => format!("{}", n >> 20),
        _ => text::size(n),
    };
    let mut rows = vec![(String::new(), ["total", "used", "free"].map(String::from))];
    rows.extend(ctx.now(|w| w.memory()).await.into_iter().map(|(name, used, all)| (format!("{name}:"), [all, used, all.saturating_sub(used)].map(size))));
    // Bytes of a large Pi have ten digits.
    let width = rows.iter().flat_map(|r| &r.1).map(|n| n.len() + 1).max().unwrap_or(0).max(9);
    say_all(rows.into_iter().map(|(name, [all, used, free])| format!("{name:<7}{all:>width$}{used:>width$}{free:>width$}")))
}

/// `18:03:11 up 2:07`
pub async fn up(ctx: &Ctx) -> Res<String> {
    let up = ctx.port.borrow().now / 1_000_000;
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    let (days, hours, minutes) = (up / 86_400, up / 3600 % 24, up / 60 % 60);
    let clock = if now == 0 { String::new() } else { when::date("%T ", now, zone)? };
    let days = if days > 0 { format!("{}, ", text::count(days as usize, "day")) } else { String::new() };
    let time = if hours > 0 { format!("{hours}:{minutes:02}") } else { format!("{minutes} min") };
    Ok(format!("{clock}up {days}{time}"))
}

/// `pretty` as `-p` has it, `since` as `-s`.
pub async fn uptime(ctx: &Ctx, pretty: bool, since: bool) -> Res<Input> {
    let up = ctx.port.borrow().now / 1_000_000;
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    if since {
        if now == 0 {
            return Err("uptime: the clock isn't set".into());
        }
        return Ok(say(when::date("%F %T", now.saturating_sub(up), zone)?));
    }
    let (days, hours, minutes) = (up / 86_400, up / 3600 % 24, up / 60 % 60);
    if pretty {
        let parts = [(days, "day"), (hours, "hour"), (minutes, "minute")];
        let words: Vec<String> = parts.iter().filter(|(n, what)| *n > 0 || up < 60 && *what == "minute").map(|(n, what)| text::count(*n as usize, what)).collect();
        return Ok(say(format!("up {}", words.join(", "))));
    }
    Ok(say(self::up(ctx).await?))
}

pub async fn uname(ctx: &Ctx, flags: &Flags) -> Input {
    let name = ctx.now(|w| w.door().name.clone()).await;
    let has = |c: char| flags.iter().any(|f| f.0 == c || f.0 == 'a');
    let all = [('s', "Flyback"), ('n', &name), ('r', env!("CARGO_PKG_VERSION")), ('m', "aarch64")];
    let words: Vec<&str> = all.iter().filter(|(c, _)| has(*c) || flags.is_empty() && *c == 's').map(|w| w.1).collect();
    say(words.join(" "))
}

pub async fn ver(ctx: &Ctx) -> Input {
    let make = ctx.now(|w| w.make()).await;
    let name = if make.codename.is_empty() { String::new() } else { format!(" \"{}\"", make.codename) };
    let mut lines = vec![format!("Flyback {}{name}", env!("CARGO_PKG_VERSION"))];
    // As it was where it was built: the clock here has nothing to do with it.
    lines.extend(make.built.map(|at| {
        let at = Zone::default().local(at);
        format!("built {} {} UTC", text::date(at), text::clock(at))
    }));
    lines.push(match make.kernel.as_str() {
        "" => "started from RAM".into(),
        file => format!("{file} on the {}{}", if make.from_usb { "USB disk" } else { "card" }, if make.on_trial { ", on trial" } else { "" }),
    });
    if make.board != 0 {
        lines.push(board(make.board));
    }
    say_all(lines)
}

/// From the number that is burnt into each: what it is, its revision and its memory.
fn board(code: u32) -> String {
    const NAMES: [(u32, &str); 5] = [(0x11, "4 Model B"), (0x13, "400"), (0x14, "Compute Module 4"), (0x15, "Compute Module 4S"), (0x17, "5")];
    // Before 2012 it was only a number.
    if code & 1 << 23 == 0 {
        return format!("Raspberry Pi ({code:x})");
    }
    let name = NAMES.iter().find(|n| n.0 == code >> 4 & 0xFF).map_or("", |n| n.1);
    let memory = match code >> 20 & 7 {
        n @ 0..2 => format!("{} MB", 256 << n),
        n => format!("{} GB", 1 << (n - 2)),
    };
    format!("Raspberry Pi {name} 1.{}, {memory} ({code:x})", code & 15).replace("  ", " ")
}

pub async fn hostname(ctx: &Ctx, address: bool) -> Res<Input> {
    let (name, at) = ctx.now(|w| (w.door().name.clone(), w.door().address.clone())).await;
    if address { at.map(say).ok_or_else(|| "hostname: there is no address yet".into()) } else { Ok(say(name)) }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// Letters of a month in a calendar, and between two.
const WIDTH: usize = 20;
const GAP: usize = 3;

pub fn days(year: u64, month: u64) -> u64 {
    match month {
        2 => 28 + (year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)) as u64,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Of the first of a month, 0: Sunday.
fn weekday(year: u64, month: u64) -> u64 {
    // January and February belong to the year before, so that the odd day is at its end.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    (y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + 3) % 7
}

/// What is left over goes to the front, as others do it.
fn centre(title: &str, width: usize) -> String {
    let before = width.saturating_sub(title.len()).div_ceil(2);
    format!("{:before$}{title:<1$}", "", width - before)
}

/// Eight lines of a month.
fn month(year: u64, month: u64, title: &str, today: Option<u64>, sunday: bool) -> Vec<Line> {
    let mut all = vec![text::line(Ink::Bright, centre(title, WIDTH)), text::line(Ink::Dim, if sunday { "Su Mo Tu We Th Fr Sa" } else { "Mo Tu We Th Fr Sa Su" })];
    let empty = (weekday(year, month) + if sunday { 0 } else { 6 }) % 7;
    for week in 0..6u64 {
        let mut line = Line::new();
        for at in week * 7..week * 7 + 7 {
            let day = (at + 1).checked_sub(empty).filter(|d| (1..=days(year, month)).contains(d));
            let gap = if at % 7 > 0 { " " } else { "" };
            line.push(text::span(Ink::Normal, gap));
            let ink = if day.is_some() && day == today { Ink::Bright } else { Ink::Normal };
            line.push(text::span(ink, day.map_or("  ".into(), |d| format!("{d:2}"))));
        }
        all.push(line);
    }
    all
}

/// `cal`, `cal 2027`, `cal 2 2027`.
pub async fn cal(ctx: &Ctx, words: &[&str], sunday: bool, whole: bool) -> Res<Input> {
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    let today = if now == 0 { None } else { Some(flyback_home::day(zone.local(now))) };
    let year = |w: &str| w.parse().ok().filter(|y| (1753..=9999).contains(y)).map_or_else(|| ctx.misused(format!("cal: {w} isn't a year from 1753 to 9999")), Ok);
    let unset = || String::from("cal: the clock isn't set. Which year? cal 2027");
    let (y, m) = match words {
        [] => today.map(|t| (t.0, (!whole).then_some(t.1))).ok_or_else(unset)?,
        [y] => (year(y)?, None),
        [m, y, ..] => {
            let named = MONTHS.iter().position(|n| m.len() >= 3 && n.get(..m.len()).is_some_and(|n| n.eq_ignore_ascii_case(m))).map(|i| i as u64 + 1);
            let m = named.or(m.parse().ok()).filter(|m| (1..=12).contains(m)).ok_or_else(|| format!("cal: {m} isn't a month"))?;
            (year(y)?, (!whole).then_some(m))
        }
    };
    let is_today = |m: u64| today.filter(|t| (t.0, t.1) == (y, m)).map(|t| t.2);
    let name = |m: u64| MONTHS[m as usize - 1];
    let mut lines = Vec::new();
    if let Some(m) = m {
        lines = month(y, m, &format!("{} {y}", name(m)), is_today(m), sunday);
    } else {
        // Three beside each other, or as many as there is room for.
        let across = ((ctx.columns + GAP) / (WIDTH + GAP)).clamp(1, 3);
        let width = across * (WIDTH + GAP) - GAP;
        lines.push(text::line(Ink::Bright, centre(&format!("{y}"), width)));
        lines.push(Line::new());
        for row in (1..=12).collect::<Vec<u64>>().chunks(across) {
            let mut all: Vec<Line> = vec![Line::new(); 8];
            for (i, m) in row.iter().enumerate() {
                for (line, part) in all.iter_mut().zip(month(y, *m, name(*m), is_today(*m), sunday)) {
                    if i > 0 {
                        line.push(text::span(Ink::Normal, " ".repeat(GAP)));
                    }
                    line.extend(part);
                }
            }
            lines.extend(all);
        }
    }
    Ok(Fixed::of(lines.into_iter().map(|l| Thing::Row(l, None))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_of_the_week() {
        // The same as counting from one that is known.
        let mut day = weekday(1753, 1);
        assert_eq!(day, 1);
        for year in 1753..2800 {
            for month in 1..=12 {
                assert_eq!(weekday(year, month), day, "{year}-{month}");
                day = (day + days(year, month)) % 7;
            }
        }
        assert_eq!(weekday(2026, 12), 2);
    }

    #[test]
    fn contents() {
        for (bytes, what) in [
            (&b""[..], "empty"), (b"a\n", "ASCII text"), ("\u{e4}\n".as_bytes(), "Unicode text, UTF-8 text"), (b"a\r\nb\r\n", "ASCII text, with CRLF line terminators"), (b"#!/bin/sh\necho\n", "sh script, ASCII text"),
            (b"#!/usr/bin/env python3\n", "python3 script, ASCII text"), (b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\x40\0\0\0\xc8", "PNG image data, 320 x 200"), (b"\0\x01\x02", "data"), (b"gr\xfc\xdfe\n", "ISO-8859 text"),
        ] {
            assert_eq!(content("x", bytes.len() as u64, bytes), what);
        }
        assert_eq!(content("x", 174_848, &[0; 600]), "disk of a C64");
        assert_eq!(content("x", 5000, "ä".repeat(10).as_bytes().split_last().unwrap().1), "Unicode text, UTF-8 text");
    }
}
