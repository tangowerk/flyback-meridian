//! `bluetooth`: controllers, keyboards and mice without a cable.

use crate::{fit::{self, Column}, work::{Ctx, Res, pause}};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Air, Seek};

const SECONDS: u8 = 60;
/// After the first one was found: others may call, too.
const MORE_US: u64 = 2_000_000;
/// The chip needs its patch first.
const START_US: u64 = 15_000_000;
const PAIR_US: u64 = 30_000_000;
/// Somebody has to type a code. The radio gives up earlier.
const TYPE_US: u64 = 60_000_000;
/// So many can be chosen from: the nearest.
const MOST: usize = 4;

async fn air<T: 'static>(ctx: &Ctx, f: impl Fn(&mut Air) -> T + 'static) -> T {
    ctx.now(move |w| f(&mut w.door().air)).await
}

async fn set(ctx: &Ctx, on: bool) -> Res<()> {
    ctx.now(move |w| w.set("bluetooth", on.into())).await.map_err(|f| format!("bluetooth: {f}"))
}

pub async fn bluetooth(ctx: &Ctx, words: &[&str]) -> Res<Vec<String>> {
    match words {
        [] | ["list"] => {}
        ["on"] => set(ctx, true).await?,
        ["off"] => {
            set(ctx, false).await?;
            return Ok(Vec::from(["Bluetooth is off".into()]));
        }
        ["pair"] => return pair(ctx).await.map(|name| Vec::from([format!("{name} is paired. It comes back by itself when it is switched on.")])),
        ["remove", number] => {
            let count = air(ctx, |a| a.paired.len()).await;
            let place = number.parse::<usize>().ok().filter(|n| (1..=count).contains(n)).ok_or("bluetooth: remove which one? bluetooth shows their numbers")? - 1;
            let name = air(ctx, move |a| {
                a.seek = Some(Seek::Forget(place));
                a.paired[place].name.clone()
            });
            return Ok(Vec::from([format!("{} is forgotten", name.await)]));
        }
        _ => return Err(format!("bluetooth: {}: what about it? {}", words.join(" "), crate::table::how_to("bluetooth"))),
    }
    let (state, paired) = air(ctx, |a| (a.state.clone(), a.paired.iter().map(|p| (p.name.clone(), p.here, p.battery.clone())).collect::<Vec<_>>())).await;
    let mut said = Vec::from([format!("Bluetooth {}", if !state.is_empty() { &state } else if !words.contains(&"on") { "is off" } else { "starts" })]);
    let full = paired.iter().enumerate().map(|(i, (name, here, battery))| {
        let battery = battery.as_ref().map_or(String::new(), |b| format!(", battery {b}"));
        format!("{}  {name}{}{battery}", i + 1, if *here { ", here" } else { "" })
    });
    said.extend(fit::table(ctx, full.collect(), &[Column::Right, Column::Name, Column::Left, Column::Extra(1)], 16, |i| {
        let (name, here, battery) = paired[i].clone();
        vec![format!("{}", i + 1), name, if here { "here".into() } else { String::new() }, battery.unwrap_or_default()]
    }));
    if paired.is_empty() {
        said.push("Nothing is paired. bluetooth pair does it".into());
    }
    Ok(said)
}

/// Looks for one, asks, and pairs it: the name it goes by.
async fn pair(ctx: &Ctx) -> Res<String> {
    if ctx.sure {
        return Err("bluetooth: pairing needs somebody in front of it, who says which one".into());
    }
    set(ctx, true).await?;
    air(ctx, |a| (a.near, a.why, a.seek) = (Vec::new(), None, Some(Seek::Look(SECONDS)))).await;
    ctx.status("Hold the pairing button of the controller, keyboard or mouse until its light blinks".into());
    let begun = ctx.port.borrow().now;
    let mut found = None;
    let mut near = loop {
        pause().await;
        let now = ctx.port.borrow().now;
        let (works, state, near) = air(ctx, |a| (a.works, a.state.clone(), a.near.iter().cloned().enumerate().collect::<Vec<_>>())).await;
        if !works && now > begun + START_US {
            return Err(format!("bluetooth: {state}"));
        }
        if !near.is_empty() && now > *found.get_or_insert(now) + MORE_US {
            break near;
        }
        if now > begun + u64::from(SECONDS) * 1_000_000 {
            return Err("bluetooth: nothing called. What was paired with another device needs its pairing button held, or that device switched off".into());
        }
    };
    near.sort_by_key(|(_, n)| -i16::from(n.strength));
    near.truncate(MOST);
    let names: Vec<String> = near.iter().map(|(_, n)| if n.name.is_empty() { format!("a {} without a name", n.kind) } else { n.name.clone() }).collect();
    let buttons: Vec<&str> = names.iter().map(String::as_str).chain(["None"]).collect();
    let chosen = ctx.ask("Which one is yours?".into(), &buttons).await;
    let Some((place, _)) = near.get(chosen) else {
        air(ctx, |a| a.seek = Some(Seek::Look(0))).await;
        return Err("bluetooth: nothing is paired".into());
    };
    let place = *place;
    air(ctx, move |a| (a.seek, a.why, a.code, a.done) = (Some(Seek::Pair(place)), None, None, false)).await;
    let name = &names[chosen];
    ctx.status(format!("pairing {name}"));
    let (mut begun, mut shown) = (ctx.port.borrow().now, None);
    loop {
        pause().await;
        let (why, done, code) = air(ctx, |a| (a.why.take(), core::mem::take(&mut a.done), a.code)).await;
        if done {
            return Ok(name.clone());
        }
        if code != shown {
            shown = code;
            begun = ctx.port.borrow().now + if code.is_some() { TYPE_US - PAIR_US } else { 0 };
            ctx.status(code.map_or_else(|| format!("pairing {name}"), |c| format!("Type {c:06} on {name}, then Enter")));
        }
        if let Some(why) = why.or_else(|| (ctx.port.borrow().now > begun + PAIR_US).then(|| "it doesn't answer".into())) {
            return Err(format!("bluetooth: {name}: {why}"));
        }
    }
}
