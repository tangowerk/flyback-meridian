//! `format`: makes a USB disk or stick new. The only command that takes everything from somebody at once, so it asks twice, and the second time
//! a button isn't enough.

use crate::{
    fit, parse, path,
    streams::Input,
    table::how_to,
    text,
    work::{Ctx, Out, Res},
};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::Poll;
use flyback_home::{Format, Divide, Ink, Media};

const ERASE: &[&str] = &["Not now", "Go on"];
/// What the small partition is called that `format -t system` makes, see crates/storage.
const SYSTEM: &str = "FLYBACK-SYS";
/// Its name up to 0.2.0.
const OLD_SYSTEM: &str = "BEAM-SYSTEM";
/// How often a person hears how far it is, in percent.
const STEP: u64 = 5;

fn device(m: &Media) -> &str {
    if m.name.is_empty() { "(without a name)" } else { &m.name }
}

/// What a person types who means this disk. What people call it is the large one of two.
pub(crate) fn called<'a>(volumes: &[&'a str], device: &'a str) -> &'a str {
    let names = || volumes.iter().copied().filter(|n| !n.is_empty());
    names().find(|n| !n.starts_with(SYSTEM) && !n.starts_with(OLD_SYSTEM)).or(names().next()).unwrap_or(if device.is_empty() { "ERASE" } else { device })
}

/// What is on it, for a person who has to know which one it is.
fn contents(m: &Media) -> String {
    if m.volumes.is_empty() {
        return "nothing that is known here".into();
    }
    let one = |v: &flyback_home::Volume| match (v.name.as_str(), v.kind.as_str()) {
        ("", "") => "nothing that is known here".to_string(),
        ("", kind) => format!("{kind}, {}", text::size(v.bytes)),
        (name, kind) => format!("{name} ({kind}, {})", text::size(v.bytes)),
    };
    m.volumes.iter().map(one).collect::<Vec<_>>().join(" and ")
}

fn list(all: &[Media]) -> Vec<String> {
    all.iter().map(|m| format!("{}  {}  {}: {}{}", m.number, text::size(m.bytes), device(m), contents(m), if m.protected { ", write protected" } else { "" })).collect()
}

/// By its number in the list, or by the name of a volume on it.
fn which<'a>(all: &'a [Media], word: &str) -> Res<&'a Media> {
    let name = path::name(word.trim_end_matches('/'));
    let mut found = all.iter().filter(|m| m.volumes.iter().any(|v| !v.name.is_empty() && v.name.eq_ignore_ascii_case(name)) || word.parse() == Ok(m.number));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (Some(_), Some(_)) => Err(format!("format: {word} is the number of one and the name on another: use the other's number or name")),
        _ => Err(format!("format: there is no {word}. format alone shows what is plugged in")),
    }
}

pub async fn format(ctx: &Ctx, disk: Option<String>, kind: Option<String>, name: Option<String>) -> Res<Input> {
    let all = ctx.now(|w| w.media()).await;
    let Some(word) = disk else {
        if kind.is_some() || name.is_some() {
            return Err(format!("format: which disk? format alone shows them. {}", how_to("format")));
        }
        if all.is_empty() {
            return Ok(crate::commands::say("Nothing is plugged in that could be formatted."));
        }
        let mut lines: Vec<String> = list(&all).into_iter().flat_map(|l| fit::hanging(ctx, l, 3)).collect();
        lines.push(format!("format {} erases that one and makes it new. It asks before.", all[0].number));
        return Ok(crate::commands::say_all(lines));
    };
    let media = which(&all, &word)?.clone();
    if ctx.sure {
        return Err("format: only a person can do that, not a script".into());
    }
    let divide = match kind.map(|w| w.to_ascii_lowercase()).as_deref() {
        None | Some("fat32") => Divide::Fat32,
        Some("exfat") => Divide::Exfat,
        Some("system") => Divide::System,
        _ => return Err(format!("format: fat32, exfat or system? {}", how_to("format"))),
    };
    let names: Vec<&str> = media.volumes.iter().map(|v| v.name.as_str()).collect();
    let typed = called(&names, &media.name);
    let old = names.contains(&typed).then_some(typed);
    let label = |name: &str| {
        let (how, name) = (Format { divide, label: name.into() }, media.number);
        ctx.now(move |w| w.may_format(name, &how))
    };
    // The old name if there is one that fits.
    let label = match name {
        Some(name) => label(&name).await,
        None => match label(old.unwrap_or("FLYBACK")).await {
            Err(_) if old.is_some() => label("FLYBACK").await,
            done => done,
        },
    }
    .map_err(|f| format!("format: {}: {f}", device(&media)))?;
    let kind = if divide == Divide::Fat32 { "FAT32" } else { "exFAT" };
    let then = match divide {
        Divide::System => format!("a small partition with FAT32 for Flyback's system, {SYSTEM}, and all the rest with exFAT, named {label}"),
        _ => format!("one partition with {kind}, named {label}"),
    };
    let question = format!(
        "{}, {}. On it: {}. ALL OF IT WILL BE ERASED, for good. Then it is empty: {then}.",
        device(&media), text::size(media.bytes), contents(&media),
    );
    if ctx.ask(question, ERASE).await != 1 {
        return Ok(crate::commands::none());
    }
    ctx.out(Out::Lines(vec![text::line(Ink::Bright, format!("To erase it type its name: {typed}"))]));
    let answer = ctx.ask_line().await;
    if !answer.trim().eq_ignore_ascii_case(typed) {
        return Ok(crate::commands::say("That isn't its name. Nothing was changed."));
    }
    // The same number is the same one, never pulled out since.
    let (number, how) = (media.number, Format { divide, label });
    let mut told = 0;
    let name = loop {
        let how = how.clone();
        let step = ctx.world(move |w| {
            if let Poll::Ready(done) = w.format(number, &how) {
                return Poll::Ready(Err(done));
            }
            let percent = w.formatted().map_or(0, |(done, all)| done * 100 / all.max(1));
            if percent >= told + STEP { Poll::Ready(Ok(percent)) } else { Poll::Pending }
        });
        match step.await {
            Ok(percent) => {
                told = percent;
                ctx.status(format!("{percent} %"));
            }
            Err(done) => break done.map_err(|f| format!("format: {}: {f}", device(&media)))?,
        }
    };
    let shown = |name: &str| parse::quote(&path::shown(&path::join("/usb", name)), false);
    let all = shown(&name);
    let room = if divide == Divide::System { String::new() } else { format!(", {}", text::size(media.bytes)) };
    let mut lines = vec![format!("{all} is empty and ready, {kind}{room}")];
    if divide == Divide::System {
        for small in ctx.now(move |w| w.beside(&name)).await.0 {
            let small = shown(&small);
            lines.push(format!("{small} is the small one for the system, FAT32"));
            lines.push(format!("Next: home set {all} for games and states. After the restart: bootdisk {small}"));
        }
    }
    Ok(crate::commands::say_all(lines))
}
