//! `format`: makes a USB disk or stick new. The only command that takes everything from somebody at once, so it asks twice, and the second time
//! a button isn't enough.

use crate::{
    commands::usage,
    parse, path,
    streams::Input,
    text,
    work::{Ctx, Out, Res},
};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::Poll;
use luneo_beam_home::{Format, Ink, Media};

const ERASE: &[&str] = &["Not now", "Go on"];
/// How often a person hears how far it is, in percent.
const STEP: u64 = 5;

fn device(m: &Media) -> &str {
    if m.name.is_empty() { "(without a name)" } else { &m.name }
}

/// What is on it, for a person who has to know which one it is.
fn contents(m: &Media) -> String {
    if m.volumes.is_empty() {
        return "nothing that is known here".into();
    }
    let one = |v: &luneo_beam_home::Volume| match (v.name.as_str(), v.kind.as_str()) {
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

pub async fn format(ctx: &Ctx, words: Vec<String>) -> Res<Input> {
    let all = ctx.now(|w| w.media()).await;
    let Some(word) = words.first() else {
        if all.is_empty() {
            return Ok(crate::commands::say("Nothing is plugged in that could be formatted."));
        }
        let mut lines = list(&all);
        lines.push(format!("format {} erases that one and makes it new. It asks before.", all[0].number));
        return Ok(crate::commands::say_all(lines));
    };
    let media = which(&all, word)?.clone();
    if ctx.sure {
        return Err("format: only a person can do that, not a script".into());
    }
    let (exfat, name) = match words[1..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => (false, None),
        [kind] if kind.eq_ignore_ascii_case("fat32") => (false, None),
        [kind] if kind.eq_ignore_ascii_case("exfat") => (true, None),
        [kind, name] if kind.eq_ignore_ascii_case("fat32") => (false, Some(name)),
        [kind, name] if kind.eq_ignore_ascii_case("exfat") => (true, Some(name)),
        _ => return Err(format!("format: fat32 or exfat? {}", usage("format"))),
    };
    let old = media.volumes.iter().map(|v| v.name.as_str()).find(|n| !n.is_empty());
    let label = |name: &str| {
        let (how, name) = (Format { exfat, label: name.into() }, media.number);
        ctx.now(move |w| w.may_format(name, &how))
    };
    // The old name if there is one that fits.
    let label = match name {
        Some(name) => label(name).await,
        None => match label(old.unwrap_or("BEAM")).await {
            Err(_) if old.is_some() => label("BEAM").await,
            done => done,
        },
    }
    .map_err(|f| format!("format: {}: {f}", device(&media)))?;
    let kind = if exfat { "exFAT" } else { "FAT32" };
    let question = format!(
        "{}, {}. On it: {}. ALL OF IT WILL BE ERASED, for good. Then it is empty: one partition with {kind}, named {label}.",
        device(&media), text::size(media.bytes), contents(&media),
    );
    if ctx.ask(question, ERASE).await != 1 {
        return Ok(crate::commands::none());
    }
    // What is on it, or what it is.
    let typed = old.unwrap_or(if media.name.is_empty() { "ERASE" } else { &media.name });
    ctx.out(Out::Lines(vec![text::line(Ink::Bright, format!("To erase it type its name: {typed}"))]));
    let answer = ctx.ask_line().await;
    if !answer.trim().eq_ignore_ascii_case(typed) {
        return Ok(crate::commands::say("That isn't its name. Nothing was changed."));
    }
    // The same number is the same one, never pulled out since.
    let (number, how) = (media.number, Format { exfat, label });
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
    let path = path::join("/usb", &name);
    Ok(crate::commands::say(format!("{} is empty and ready, {kind}", parse::quote(&path::shown(&path), false))))
}
