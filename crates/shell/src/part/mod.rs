//! `part`: disks, their partitions and file systems. What it knows of those is in crates/platter; here is how people name them, what they read, and the program
//! with the whole screen (`screen`), which does the same with the same code.
//!
//! It is one of the commands outside of the kernel. It may read every block, and write none before the shell itself has asked a person twice (`errand::here`).

mod alter;
mod copy;
pub(crate) mod place;
mod screen;

use crate::{
    commands::{none, say_all},
    fit,
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use flyback_platter::{Sort, Table, Volume, check, image, table, volume};
use alter::Act;
use place::{Place, Seen, Spot, survey};

pub async fn part(ctx: &Ctx, flags: Flags, words: Vec<crate::parse::Word>) -> Res<Input> {
    let words: Vec<String> = words.into_iter().map(|w| w.text).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let value = |f: char| flags.iter().rfind(|o| o.0 == f).map(|o| o.1.as_str());
    let (verb, rest) = words.split_first().map_or(("list", &[][..]), |(v, rest)| (*v, rest));
    // What each of them has use for.
    let takes = match verb {
        "list" | "show" | "check" | "screen" => "",
        "copy" => "ab",
        "add" => "tns",
        "format" => "tn",
        "remove" | "name" | "resize" | "finish" => "",
        _ => return Err(format!("there is no {verb}. {}", how_to("part"))),
    };
    if let Some((f, _)) = flags.iter().find(|f| !takes.contains(f.0)) {
        return Err(format!("{verb} has no -{f}. {}", how_to("part")));
    }
    match (verb, rest) {
        ("list", []) => {
            let all = survey(ctx).await;
            Ok(say_all(list(ctx, &all)))
        }
        ("show", [what]) => show(ctx, what).await.map(say_all),
        ("check", [what]) => {
            let place = Place::find(ctx, what).await?;
            let (from, volume) = place.volume(false).await?;
            let name = place.name.clone();
            let Some(shape) = &volume.shape else { return Err(format!("{name}: {}", unknown(&volume))) };
            let report = check::check(&place.source, from, shape, |n| ctx.status(format!("{n} files and folders"))).await.map_err(|why| format!("{name}: {why}"))?;
            let (good, lines) = said(&name, &report);
            if !good {
                ctx.code(1);
            }
            Ok(say_all(lines))
        }
        ("copy", [from, to]) => {
            let each = value('b').map(|n| copy::size(n).filter(|n| *n >= 1 << 20).ok_or(format!("-b {n}: how large is each file? 1M at least, like 650M or 2G"))).transpose()?;
            let how = copy::How { all: value('a').is_some(), each, sure: ctx.sure };
            let done = copy::copy(&mut copy::Tell::new(ctx, None), from, to, how).await?;
            Ok(say_all(fit::hanging(ctx, done, 0)))
        }
        ("add" | "format" | "remove" | "finish", [disk]) | ("name" | "resize", [disk, _]) | ("resize", [disk]) => {
            let (form, name) = (value('t').map(alter::form).transpose(), || String::from(value('n').unwrap_or("FLYBACK")));
            let act = match verb {
                "add" => Act::Add { form: form?, name: name(), size: value('s').map(String::from), from: None },
                "format" => Act::Format { form: form?, name: name() },
                "remove" => Act::Remove,
                "finish" => Act::Finish,
                "name" => Act::Name(rest[1].into()),
                _ => Act::Resize(rest.get(1).map(|s| String::from(*s))),
            };
            let done = alter::alter(&mut copy::Tell::new(ctx, None), disk, act).await?;
            Ok(say_all(fit::hanging(ctx, done, 0)))
        }
        ("add" | "finish", _) => Err(format!("{verb}: which disk? part alone shows them. {}", how_to("part"))),
        ("format" | "remove" | "name" | "resize", _) => Err(format!("{verb}: which partition, like 1:2? part alone shows them. {}", how_to("part"))),
        ("copy", _) => Err(format!("copy what, and where to? part copy 1 /net/nas/stick.img.gz. {}", how_to("part"))),
        ("screen", [] | [_]) => screen::screen(ctx, rest.first().copied()).await.map(|()| none()),
        ("show" | "check", _) => Err(format!("{verb} what? part alone shows what there is: a disk is 1, its first partition 1:1. {}", how_to("part"))),
        _ => Err(format!("too many words. {}", how_to("part"))),
    }
}

/// Of the folder only what differs, where there is little room.
fn short(mut spot: String) -> String {
    if let Some(at) = spot.find("/usb/") {
        spot.replace_range(at..at + 5, "");
    }
    spot
}

/// What is wrong with a volume, or that nothing is.
fn said(name: &str, r: &check::Report) -> (bool, Vec<String>) {
    let what = format!("{} and {}", text::count(r.files as usize, "file"), text::count(r.folders as usize, "folder"));
    if r.is_good() {
        return (true, Vec::from([format!("{name}: all is in order, {what}")]));
    }
    let mut lines = r.faults.clone();
    if r.more > 0 {
        lines.push(format!("and {} more like these", r.more));
    }
    if r.lost > 0 {
        lines.push(format!("{} are taken, and no file has them", text::size(r.lost)));
    }
    lines.push(format!("{name}: {what}. Nothing was changed. Copy what you need; then format makes it new, or a PC repairs it"));
    (false, lines)
}

fn unknown(v: &Volume) -> String {
    match (v.kind, v.why.as_str()) {
        ("", "") => "no file system that is known here".into(),
        (kind, "") => format!("{kind}: only its name is known here"),
        ("", why) => why.into(),
        (kind, why) => format!("{kind}: {why}"),
    }
}

fn sort(t: &Table) -> &'static str {
    match t.sort {
        Sort::Empty if t.is_riddle() => "no table, and something unknown",
        Sort::None => "no table",
        Sort::Mbr => "MBR",
        Sort::Gpt => "GPT",
        Sort::Rigid => "RDB",
        Sort::Empty => "empty",
    }
}

/// `FAT32  20G of 32G free  HOLIDAY`
fn about(spot: &Spot) -> String {
    let (Some(part), Some(v)) = (&spot.part, &spot.volume) else { return "free".into() };
    let mut all: Vec<String> = Vec::new();
    all.push(match (v.kind, table::kind(part.kind)) {
        ("", "") => "unknown".into(),
        ("", kind) => kind.into(),
        (kind, _) => kind.into(),
    });
    all.extend(v.free.map(|free| format!("{} free", text::size(free))));
    all.push(if spot.folder.is_empty() { v.label.clone() } else { spot.folder.clone() });
    all.push(part.name.clone());
    all.extend((!v.why.is_empty()).then(|| format!("({})", v.why)));
    all.retain(|s| !s.is_empty());
    all.join("  ")
}

fn list(ctx: &Ctx, all: &[Seen]) -> Vec<String> {
    if all.is_empty() {
        return Vec::from(["There is no disk here.".into()]);
    }
    let mut lines = Vec::new();
    for d in all {
        let size = text::size(d.blocks * 512);
        match &d.table {
            Err(why) => lines.extend(fit::hanging(ctx, format!("{}  {size}  {}: {why}", d.word, d.name), 3)),
            Ok(t) => {
                let doubt = t.doubt.map(|why| format!(", {why}")).unwrap_or_default();
                lines.extend(fit::hanging(ctx, format!("{}  {size}  {}, {}{doubt}", d.word, d.name, sort(t)), 3));
            }
        }
        for s in &d.spots {
            let word = if s.part.is_some() { s.word.as_str() } else { "-" };
            lines.extend(fit::hanging(ctx, format!("  {word:<6} {:>5}  {}", text::size(s.len * 512), about(s)), 9));
        }
    }
    lines
}

/// All that is known of one.
async fn show(ctx: &Ctx, what: &str) -> Res<Vec<String>> {
    let place = Place::find(ctx, what).await?;
    let mut lines = Vec::new();
    let row = |name: &str, value: String| if value.is_empty() { Vec::new() } else { fit::hanging(ctx, format!("{name:<10}{value}"), 10) };
    let whole = |bytes: u64| if bytes < 1000 { format!("{bytes} bytes") } else { format!("{} ({bytes} bytes)", text::size(bytes)) };
    let of_volume = |v: &Volume| {
        let mut all = row("holds", if v.kind.is_empty() && v.why.is_empty() { "nothing that is known here".into() } else { v.kind.into() });
        all.extend(row("name", v.label.clone()));
        all.extend(row("serial", volume::serial(v.serial)));
        if v.cluster > 0 {
            all.extend(row("clusters", format!("{} of {}", v.clusters, text::size(v.cluster as u64))));
        }
        all.extend(v.free.map(|f| row("free", whole(f))).unwrap_or_default());
        all.extend(row("note", v.why.clone()));
        all
    };
    let places = |from: u64, len: u64| row("blocks", format!("{from} to {}", (from + len).saturating_sub(1)));
    // Images of other computers have tables of their own.
    if place.is_image() && place.table.sort != Sort::Rigid && place.part.as_ref().is_none_or(|p| p.number == 0) {
        let found = image::look(&place.source, place.bytes).await.map_err(|why| format!("{}: {why}", place.name))?;
        if copy::is_packed(&place.name) {
            lines.extend(row("image", format!("{}, {}", place.name, whole(place.bytes))));
            lines.extend(row("note", "it is packed: part copy writes it to a disk, gunzip makes it an image that can be looked at".into()));
            return Ok(lines);
        }
        if !found.is_empty() {
            lines.extend(row("image", format!("{}, {}", place.name, whole(place.bytes))));
            for f in found {
                if !f.place.is_empty() {
                    lines.push(String::new());
                    lines.extend(row("partition", f.place.clone()));
                    lines.extend(places(f.from, f.volume.bytes / 512));
                }
                lines.extend(of_volume(&f.volume));
            }
            return Ok(lines);
        }
    }
    let t = &place.table;
    match &place.part {
        Some(p) => {
            let (_, v) = place.volume(true).await?;
            lines.extend(row(if p.number == 0 { "disk" } else { "partition" }, format!("{}, {}", place.name, whole(p.len * 512))));
            lines.extend(row("folder", place.folder.clone()));
            lines.extend(places(p.from, p.len));
            if p.kind != 0 {
                lines.extend(row("type", format!("{:02X}, {}{}", p.kind, table::kind(p.kind), if p.starts { ", a PC starts from it" } else { "" })));
            }
            lines.extend(row("called", p.name.clone()));
            lines.extend(of_volume(&v));
        }
        None => {
            lines.extend(row(if place.is_image() { "image" } else { "disk" }, format!("{}, {}", place.name, whole(place.bytes))));
            lines.extend(row("device", place.device.clone()));
            lines.extend(row("table", sort(t).into()));
            lines.extend(row("note", t.doubt.map(String::from).unwrap_or_default()));
            lines.extend(row("locked", place.locked.clone()));
            for p in &t.parts {
                let v = volume::volume(&place.source, p.from, p.len, false).await.unwrap_or_default();
                let spot = Spot::new(&place.name, p.clone(), v, String::new());
                lines.extend(fit::hanging(ctx, format!("  {:<3} {:>10} {:>5}  {}", p.number, p.from, text::size(p.len * 512), about(&spot)), 9));
            }
            for (from, len) in t.gaps() {
                lines.push(format!("  -   {from:>10} {:>5}  free", text::size(len * 512)));
            }
        }
    }
    Ok(lines)
}
