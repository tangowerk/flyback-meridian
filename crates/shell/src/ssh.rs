//! The command for whoever comes in from the network. Letting somebody in is done at the device, where a person sees who asks.

use crate::{
    fit,
    streams::{Fixed, Input},
    text,
    work::{Ctx, Out, Res, Thing, pause},
};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Door, Ink, Line};

/// So long anybody may ask.
const PAIRING_US: u64 = 120_000_000;
const MAKING_US: u64 = 10_000_000;
const LET_IN: &[&str] = &["Let in", "No"];

fn row(name: &str, value: impl Into<String>) -> Line {
    [text::span(Ink::Dim, format!("{name:<10}")), text::span(Ink::Normal, value)].into()
}

/// Prints are compared with others: all of one has to be there, also on a narrow screen.
fn whole(ctx: &Ctx, lines: Vec<Line>, indent: usize) -> Vec<Line> {
    let Some(room) = ctx.width() else { return lines };
    lines.into_iter().flat_map(|line| {
        let flat = text::flat(&line);
        if flat.chars().count() <= room { vec![line] } else { fit::hanging(ctx, flat, indent).into_iter().map(|l| text::line(Ink::Normal, l)).collect() }
    }).collect()
}

fn state(door: &Door) -> Vec<Line> {
    let state = match door {
        Door { ready: false, .. } => "the card isn't read yet",
        Door { known, .. } if known.is_empty() => "off: nobody is known yet. ssh pair lets somebody in",
        Door { off: true, .. } => "off. ssh on lets them in again",
        _ => "on",
    };
    let mut all = Vec::from([row("ssh", state)]);
    if let Some(address) = door.address.as_ref().filter(|_| door.is_open()) {
        all.push(row("at", address));
    }
    all.extend(door.host.as_ref().map(|print| row("device", print)));
    all.extend(door.here.as_ref().map(|name| row("here", name)));
    all.extend(door.records.as_ref().map(|name| row("recorded", format!("by {name}: pictures and sound"))));
    all.extend(door.known.iter().enumerate().map(|(i, k)| row(&format!("{}", i + 1), format!("{}  {}", k.name, k.print))));
    all
}

fn rows(lines: Vec<Line>) -> Input {
    Fixed::of(lines.into_iter().map(|l| Thing::Row(l, None)))
}

pub async fn ssh(ctx: &Ctx, words: &[&str]) -> Res<Input> {
    match words {
        [] | ["list"] => (),
        ["pair"] => return pair(ctx).await,
        ["on" | "off"] => {
            let off = words == ["off"];
            ctx.now(move |w| (w.door().off, w.door().changed) = (off, true)).await;
        }
        ["remove", who] => {
            let who = String::from(*who);
            let gone = ctx.now(move |w| {
                let door = w.door();
                let i = text::number(&who).map(|n| (n as usize).wrapping_sub(1)).or_else(|| door.known.iter().position(|k| k.name == who)).filter(|i| *i < door.known.len());
                door.changed |= i.is_some();
                i.map(|i| door.known.remove(i).name)
            });
            let name = gone.await.ok_or("ssh: nobody like this is known. ssh shows them")?;
            return Ok(Fixed::row(text::line(Ink::Normal, format!("{name} can't come in any more."))));
        }
        ["hosts"] => {
            let hosts = ctx.now(|w| w.door().hosts.iter().map(|h| (h.name.clone(), h.print.clone())).collect::<Vec<_>>()).await;
            if hosts.is_empty() {
                return Ok(Fixed::row(text::line(Ink::Normal, "No other computer is known yet.")));
            }
            return Ok(rows(whole(ctx, hosts.into_iter().map(|(name, print)| [text::span(Ink::Normal, format!("{name}  ")), text::span(Ink::Dim, print)].into()).collect(), 2)));
        }
        ["forget", name] => {
            let who = String::from(*name);
            let gone = ctx.now(move |w| {
                let door = w.door();
                let n = door.hosts.len();
                door.hosts.retain(|h| h.name != who);
                let gone = door.hosts.len() < n;
                door.hosts_changed |= gone;
                gone
            });
            return if gone.await { Ok(Fixed::row(text::line(Ink::Normal, format!("{name} is asked for its key again.")))) } else { Err(format!("ssh: {name} isn't known. ssh hosts shows them. Who may come in goes with ssh remove")) };
        }
        ["key"] => return key(ctx).await,
        _ => return Err(format!("ssh: {}: what about it? {}", words.join(" "), crate::table::how_to("ssh"))),
    }
    let lines = ctx.now(|w| state(w.door())).await;
    Ok(rows(whole(ctx, lines, 10)))
}

/// The line for `authorized_keys` of another computer. The first time the key is made.
async fn key(ctx: &Ctx) -> Res<Input> {
    let end = ctx.port.borrow().now + MAKING_US;
    loop {
        let login = ctx.now(|w| {
            let door = w.door();
            door.wants_login |= door.login.is_none();
            door.login.clone()
        });
        if let Some(line) = login.await {
            return Ok(Fixed::row(text::line(Ink::Normal, line)));
        }
        if ctx.port.borrow().now >= end {
            return Err("ssh: there is no key, the card isn't there or not read yet".into());
        }
        pause().await;
    }
}

async fn pair(ctx: &Ctx) -> Res<Input> {
    if !ctx.now(|w| w.door().ready).await {
        return Err("ssh: the card isn't there, or not read yet".into());
    }
    ctx.port.borrow_mut().pairing = true;
    ctx.now(|w| {
        w.door().shut();
        w.door().pairing = true;
    })
    .await;
    let end = ctx.port.borrow().now + PAIRING_US;
    let (mut said, mut told) = (String::new(), false);
    let who = loop {
        let (asks, address, host) = ctx.now(|w| (w.door().asks.clone(), w.door().address.clone(), w.door().host.clone())).await;
        if let Some(who) = asks {
            break Some(who);
        }
        let now = ctx.port.borrow().now;
        if now >= end {
            break None;
        }
        let words = match (address, host) {
            (Some(address), Some(print)) => {
                if !core::mem::replace(&mut told, true) {
                    ctx.out(Out::Lines([row("on the PC", format!("ssh {address}")), row("it shows", print)].into()));
                }
                format!("Waiting {} s, Escape ends it.", (end - now) / 1_000_000 + 1)
            }
            (None, _) => "No network yet.".into(),
            _ => "Making a key for this device.".into(),
        };
        if words != said {
            ctx.status(words.clone());
            said = words;
        }
        pause().await;
    };
    let Some(who) = who else {
        shut(ctx).await;
        return Err("Nobody asked to be let in.".into());
    };
    let yes = ctx.ask(format!("{} wants to come in. Its key is {}. Let it in?", who.name, who.print), LET_IN).await == 0;
    ctx.now(move |w| w.door().answer = Some(yes)).await;
    // The server takes it from there.
    while ctx.now(|w| w.door().answer.is_some()).await {
        pause().await;
    }
    shut(ctx).await;
    Ok(Fixed::row(text::line(Ink::Normal, if yes { format!("{} may come in from now on.", who.name) } else { "It stays outside.".into() })))
}

async fn shut(ctx: &Ctx) {
    ctx.now(|w| w.door().shut()).await;
    ctx.port.borrow_mut().pairing = false;
}
