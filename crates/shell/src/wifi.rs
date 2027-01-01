//! `wifi`: the network without a cable.

use crate::work::{Ctx, Res, pause};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Tune, Wave, Wifi, wifi::{Kept, is_password}};

/// The chip gets its firmware first.
const START_US: u64 = 15_000_000;
/// Until the radio has heard that it is off.
const OFF_US: u64 = 1_000_000;
const LOOK_US: u64 = 20_000_000;
/// It may be at another network that it knows, and there are two more tries then.
const JOIN_US: u64 = 40_000_000;
/// So many can be chosen from with a button.
const MOST: usize = 5;
const ADDRESS_US: u64 = 15_000_000;

async fn air<T: 'static>(ctx: &Ctx, f: impl Fn(&mut Wifi) -> T + 'static) -> T {
    ctx.now(move |w| f(&mut w.door().wifi)).await
}

async fn set(ctx: &Ctx, on: bool) -> Res<()> {
    ctx.now(move |w| w.set("wifi", on.into())).await.map_err(|f| format!("wifi: {f}"))
}

/// On. If it was already and didn't work it begins from the start: the files that it wants may be there by now.
async fn anew(ctx: &Ctx) -> Res<()> {
    if air(ctx, |w| !w.works && !is_starting(&w.state)).await {
        set(ctx, false).await?;
        let end = ctx.port.borrow().now + OFF_US;
        while air(ctx, |w| !w.state.is_empty()).await && ctx.port.borrow().now < end {
            pause().await;
        }
    }
    set(ctx, true).await
}

/// These two come before it works. Whatever else it says is why it doesn't.
fn is_starting(state: &str) -> bool {
    matches!(state, "" | "starts")
}

pub async fn wifi(ctx: &Ctx, words: &[&str]) -> Res<Vec<String>> {
    match words {
        [] => {}
        ["on"] => anew(ctx).await?,
        ["off"] => {
            set(ctx, false).await?;
            return Ok(Vec::from(["Wi-Fi is off".into()]));
        }
        ["scan"] => {
            let near = look(ctx).await?;
            if near.is_empty() {
                return Err("wifi: there is no network around".into());
            }
            return Ok(near.iter().map(|n| format!("{:7} {:13} {}", strength(n.strength), n.lock, n.name)).collect());
        }
        ["join"] => {
            let name = choose(ctx).await?;
            return join(ctx, name).await;
        }
        // A name with spaces does without quotes, too.
        ["join", name @ ..] => return join(ctx, name.join(" ")).await,
        ["remove" | "forget", name @ ..] if !name.is_empty() => {
            let name = name.join(" ");
            let wanted = name.clone();
            let was = air(ctx, move |w| {
                if w.inside.as_ref() == Some(&wanted) {
                    w.tune = Some(Tune::Leave);
                }
                w.forget(&wanted)
            });
            return if was.await { Ok(Vec::from([format!("{name} is forgotten")])) } else { Err(format!("wifi: remove which one? {name} isn't kept. wifi shows those that are")) };
        }
        _ => return Err(format!("wifi: {}: what about it? {}", words.join(" "), crate::table::how_to("wifi"))),
    }
    let (state, inside, kept) = air(ctx, |w| (w.state.clone(), w.inside.clone(), w.kept.iter().map(|k| k.name.clone()).collect::<Vec<_>>())).await;
    let mut said = Vec::from([match &inside {
        Some(name) => format!("Wi-Fi is on, in {name}"),
        None => format!("Wi-Fi {}", if !state.is_empty() { &state } else if words.is_empty() { "is off" } else { "starts" }),
    }]);
    if kept.is_empty() {
        said.push("No network is kept. wifi scan shows those around, wifi join NAME goes to one".into());
    } else {
        said.push(format!("Goes by itself to {}", kept.join(", ")));
    }
    Ok(said)
}

fn strength(dbm: i8) -> &'static str {
    match dbm {
        -60.. => "strong",
        -75.. => "good",
        _ => "weak",
    }
}

/// On, and ready for a wish.
async fn start(ctx: &Ctx) -> Res<()> {
    anew(ctx).await?;
    ctx.status("the radio starts".into());
    let end = ctx.port.borrow().now + START_US;
    loop {
        pause().await;
        let (works, state) = air(ctx, |w| (w.works, w.state.clone())).await;
        if works {
            return Ok(());
        }
        if !is_starting(&state) || ctx.port.borrow().now > end {
            return Err(format!("wifi: Wi-Fi {state}"));
        }
    }
}

async fn look(ctx: &Ctx) -> Res<Vec<Wave>> {
    start(ctx).await?;
    air(ctx, |w| (w.near, w.looked, w.tune) = (Vec::new(), false, Some(Tune::Look))).await;
    ctx.status("looking around".into());
    let end = ctx.port.borrow().now + LOOK_US;
    loop {
        pause().await;
        if let Some(near) = air(ctx, |w| w.looked.then(|| w.near.clone())).await {
            return Ok(near);
        }
        if ctx.port.borrow().now > end {
            return Err("wifi: the radio doesn't answer. wifi off and wifi on start it anew".into());
        }
    }
}

/// One of the strongest that we can get into, by the person in front of it.
async fn choose(ctx: &Ctx) -> Res<String> {
    if ctx.sure {
        return Err("wifi: join which one? wifi scan shows those around".into());
    }
    let names: Vec<String> = look(ctx).await?.into_iter().filter(|n| n.is_ours).map(|n| n.name).take(MOST).collect();
    if names.is_empty() {
        return Err("wifi: there is no network around that Flyback can get into".into());
    }
    let buttons: Vec<&str> = names.iter().map(String::as_str).chain(["None"]).collect();
    let chosen = ctx.ask("Which network? wifi scan shows all, wifi join NAME goes to any of them".into(), &buttons).await;
    names.get(chosen).cloned().ok_or("wifi: no network is joined".into())
}

async fn join(ctx: &Ctx, name: String) -> Res<Vec<String>> {
    let wanted = name.clone();
    let kept = air(ctx, move |w| w.kept.iter().find(|k| k.name == wanted).cloned()).await;
    let is_kept = kept.is_some();
    let to = match kept {
        Some(kept) => {
            start(ctx).await?;
            kept
        }
        None => Kept { password: password(ctx, &name).await?, name: name.clone() },
    };
    let wish = to.clone();
    air(ctx, move |w| (w.why, w.done, w.tune) = (None, false, Some(Tune::Join(wish.clone())))).await;
    ctx.status(format!("joining {name}"));
    let end = ctx.port.borrow().now + JOIN_US;
    loop {
        pause().await;
        let (is_in, why) = air(ctx, |w| (w.inside.clone().filter(|_| w.done), w.why.clone())).await;
        if is_in.as_ref() == Some(&name) {
            break;
        }
        if let Some((_, why)) = why.filter(|(of, _)| *of == name) {
            let how = if is_kept && !to.password.is_empty() { format!(". It was the password that is kept: wifi remove {name} forgets it, and wifi join asks for the new one") } else { String::new() };
            return Err(format!("wifi: {name}: {why}{how}"));
        }
        if ctx.port.borrow().now > end {
            return Err(format!("wifi: {name}: it doesn't answer"));
        }
    }
    // Only now: a wrong password isn't worth keeping.
    air(ctx, move |w| {
        if w.kept.first() != Some(&to) {
            w.keep(&to.name, &to.password);
        }
    })
    .await;
    if ctx.now(|w| w.door().wired.cable.is_some_and(|(mbit, _)| mbit != flyback_home::BY_AIR)).await {
        return Ok(Vec::from([format!("In {name}. The cable goes first as long as it is plugged in")]));
    }
    ctx.status("waiting for an address".into());
    let end = ctx.port.borrow().now + ADDRESS_US;
    while ctx.port.borrow().now < end {
        pause().await;
        if let Some(address) = ctx.now(|w| w.door().address.clone().filter(|_| w.door().wired.cable.is_some())).await {
            return Ok(Vec::from([format!("In {name}, with the address {address}")]));
        }
    }
    Ok(Vec::from([format!("In {name}, but nobody there gives an address. ip set takes a fixed one")]))
}

/// What opens it: nothing for an open one.
async fn password(ctx: &Ctx, name: &str) -> Res<String> {
    let near = look(ctx).await?;
    let one = near.iter().find(|n| n.name == name).ok_or_else(|| format!("wifi: {name} isn't here. wifi scan shows the networks around"))?;
    if !one.is_ours {
        return Err(format!("wifi: {name}: {}, which Flyback can't do. WPA2 and open ones work", one.lock));
    }
    if !one.needs_password {
        return Ok(String::new());
    }
    if !ctx.screen || ctx.sure {
        return Err("wifi: it wants a password, and nobody is there who could type it".into());
    }
    ctx.status(format!("The password of {name}, which isn't shown, then Enter"));
    let password = ctx.ask_secret().await;
    if is_password(&password) { Ok(password) } else { Err("wifi: a password has 8 to 63 letters, digits and signs".into()) }
}
