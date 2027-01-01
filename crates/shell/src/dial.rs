//! `dial`: a list of BBS systems and computers to call. It is a text on the card, a line for each: `Name: telnet -t petscii bbs.example 6400`.

use crate::{
    call, notes, parse, path,
    streams::{Fixed, Input},
    table::how_to,
    text,
    work::{Ctx, Out, Res, Target},
};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Ink, Item, places};

pub const FILE: &str = places::DIAL;
const KINDS: &[&str] = &["PC", "C64", "Amiga", "SSH"];
const NEW: &str = "# Who dial calls, a line for each. Name: telnet [-t petscii|amiga] address [port], or Name: ssh user@address\n";

struct Entry {
    name: String,
    line: String,
}

fn entry(line: &str) -> Option<Entry> {
    let (name, line) = line.split_once(':')?;
    let (name, line) = (name.trim(), line.trim());
    (!name.is_empty() && !name.starts_with('#') && !line.is_empty()).then(|| Entry { name: name.into(), line: line.into() })
}

async fn load(ctx: &Ctx) -> Res<String> {
    notes::load(ctx, FILE).await.map(Option::unwrap_or_default).map_err(|why| format!("dial: {why}"))
}

/// Who is in the list.
pub async fn names(ctx: &Ctx) -> Vec<String> {
    load(ctx).await.unwrap_or_default().lines().filter_map(entry).map(|e| e.name).collect()
}

async fn save(ctx: &Ctx, all: String) -> Res<()> {
    notes::save(ctx, FILE, all).await.map_err(|why| format!("dial: {why}"))
}

/// The one of this name, or the only one that begins so.
fn find(all: Vec<Entry>, name: &str) -> Res<Entry> {
    let low = |s: &str| s.chars().map(path::low).collect::<String>();
    let wanted = low(name);
    let mut some: Vec<Entry> = all.into_iter().filter(|e| low(&e.name).starts_with(&wanted)).collect();
    if let Some(i) = some.iter().position(|e| low(&e.name) == wanted) {
        return Ok(some.swap_remove(i));
    }
    match some.len() {
        1 => Ok(some.remove(0)),
        0 => Err(format!("dial: {name} isn't in the list. dial shows it")),
        n => Err(format!("dial: {n} begin with {name}")),
    }
}

fn say(words: String) -> Input {
    Fixed::row(text::line(Ink::Normal, words))
}

pub async fn dial(ctx: &Ctx, words: Vec<String>, last: bool) -> Res<Input> {
    let list = load(ctx).await?;
    let all: Vec<Entry> = list.lines().filter_map(entry).collect();
    match words.first().map(String::as_str).filter(|_| words != ["list"]) {
        None if ctx.screen => {
            show(ctx, all);
            Ok(Fixed::of([]))
        }
        None => Ok(Fixed::of(all.into_iter().map(|e| crate::work::Thing::Row(text::line(Ink::Normal, format!("{}: {}", e.name, e.line)), None)))),
        Some("add") => add(ctx, list, &all, words[1..].to_vec()).await,
        Some("remove") if words.len() > 1 => {
            // Whole names only: it doesn't come back.
            let name = words[1..].join(" ");
            let kept: Vec<&str> = list.lines().filter(|l| entry(l).is_none_or(|e| !path::same(&e.name, &name))).collect();
            if kept.len() == list.lines().count() {
                return Err(format!("dial: {name} isn't in the list. dial shows it"));
            }
            save(ctx, kept.join("\n") + "\n").await?;
            Ok(say(format!("{name} is out of the list")))
        }
        Some("remove") => Err(format!("dial: remove which one? {}", how_to("dial"))),
        Some(_) => {
            let Entry { name, line } = find(all, &words.join(" "))?;
            let mut words = line.split_whitespace().map(String::from);
            let command = words.next().unwrap_or_default();
            let words: Vec<String> = words.collect();
            call::check(&command, words.clone()).map_err(|why| format!("dial: {name}: {why}"))?;
            let (flags, words) = call::taken(&command, words)?;
            if command == "ssh" { Ok(call::ssh(ctx, flags, words, None, last, Some(&name)).await?.unwrap_or_else(|| Fixed::of([]))) } else { call::telnet(ctx, flags, words, Some(&name)).await.map(|()| Fixed::of([])) }
        }
    }
}

fn show(ctx: &Ctx, all: Vec<Entry>) {
    if all.is_empty() {
        ctx.out(Out::Lines(vec![text::line(Ink::Normal, "Nobody is in the list yet.")]));
    } else {
        let targets = all.iter().map(|e| Target::Line(format!("dial {}", parse::quote(&e.name, false)))).collect();
        let items = all.into_iter().map(|e| Item { name: e.name, note: e.line, is_folder: false }).collect();
        ctx.out(Out::Items { items, targets });
    }
    ctx.out(Out::Buttons(vec![("Add".into(), "dial add".into()), ("Change the list".into(), format!("edit {FILE}"))]));
}

async fn add(ctx: &Ctx, list: String, all: &[Entry], words: Vec<String>) -> Res<Input> {
    let (name, line) = match &words[..] {
        [] if ctx.sure => return Err(format!("dial: add which one? {}", how_to("dial"))),
        [] => match ask(ctx).await? {
            Some(new) => new,
            None => return Ok(say("Nothing added".into())),
        },
        [name, line @ ..] => (name.trim().into(), line.join(" ")),
    };
    if name.is_empty() || name.starts_with('#') || name.contains([':', '\n']) || matches!(name.as_str(), "add" | "remove" | "list") {
        return Err(format!("dial: \"{name}\" can't be a name in the list"));
    }
    if all.iter().any(|e| path::same(&e.name, &name)) {
        return Err(format!("dial: {name} is in the list already"));
    }
    let mut parts = line.split_whitespace().map(String::from);
    call::check(&parts.next().unwrap_or_default(), parts.collect()).map_err(|why| format!("dial: {why}"))?;
    let mut list = if list.is_empty() { NEW.into() } else { list };
    if !list.ends_with('\n') {
        list.push('\n');
    }
    list += &format!("{name}: {line}\n");
    save(ctx, list).await?;
    Ok(say(format!("{name} is in the list: {line}")))
}

async fn ask(ctx: &Ctx) -> Res<Option<(String, String)>> {
    let typed = async |question: &str| {
        ctx.out(Out::Lines(vec![text::line(Ink::Normal, question)]));
        Some(String::from(ctx.ask_line().await.trim())).filter(|l| !l.is_empty())
    };
    let Some(name) = typed("Which name? (An empty line: none.)").await else { return Ok(None) };
    let kind = ctx.ask("What is it for? SSH: another computer's shell.".into(), KINDS).await;
    let Some(address) = typed(if KINDS[kind] == "SSH" { "user@address, and -p with a port before it if it isn't 22" } else { "Address and port, like bbs.example 6400" }).await else { return Ok(None) };
    let command = ["telnet ", "telnet -t petscii ", "telnet -t amiga ", "ssh "][kind];
    Ok(Some((name, format!("{command}{address}"))))
}
