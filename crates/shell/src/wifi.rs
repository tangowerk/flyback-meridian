//! `wifi`: the network without a cable.

use crate::{fit::{self, Column}, work::{Ctx, Res, pause}};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Tune, Wave, Wifi, wifi::{Kept, is_password}};

/// The chip gets its firmware first.
const START_US: u64 = 15_000_000;
const LOOK_US: u64 = 20_000_000;
/// It may be at another network that it knows, and there are two more tries then.
const JOIN_US: u64 = 40_000_000;
/// So many can be chosen from with a button.
const MOST: usize = 5;
const ADDRESS_US: u64 = 15_000_000;

async fn air<T: 'static>(ctx: &Ctx, f: impl Fn(&mut Wifi) -> T + 'static) -> T {
    ctx.now(move |w| f(&mut w.door().wifi)).await
}

/// The network goes over a cable.
async fn is_wired(ctx: &Ctx) -> bool {
    ctx.now(|w| w.door().wired.cable.is_some_and(|(mbit, _)| mbit != flyback_home::BY_AIR)).await
}

/// On: one that didn't work tries it once more, as the files that it wants may be there by now. It does so when nothing says any more why not.
async fn set(ctx: &Ctx, on: bool) -> Res<()> {
    let done = ctx.now(move |w| {
        let wifi = &mut w.door().wifi;
        if on && !wifi.works && !is_starting(&wifi.state) {
            wifi.state.clear();
        }
        w.set("wifi", on.into())
    });
    done.await.map_err(|f| format!("wifi: {f}"))
}

/// These two come before it works. Whatever else it says is why it doesn't.
fn is_starting(state: &str) -> bool {
    matches!(state, "" | "starts")
}

pub async fn wifi(ctx: &Ctx, words: &[&str]) -> Res<Vec<String>> {
    match words {
        [] | ["list"] => {}
        ["on"] => set(ctx, true).await?,
        ["off"] => {
            set(ctx, false).await?;
            return Ok(Vec::from(["Wi-Fi is off".into()]));
        }
        ["scan"] => {
            let near = look(ctx).await?;
            if near.is_empty() {
                return Err("wifi: there is no network around".into());
            }
            let full = near.iter().map(|n| format!("{:7} {:13} {}", strength(n.strength), n.lock, n.name)).collect();
            return Ok(fit::table(ctx, full, &[Column::Left, Column::Left, Column::Name], 16, |i| vec![strength(near[i].strength).into(), near[i].lock.into(), near[i].name.clone()]));
        }
        ["join"] => {
            let name = choose(ctx).await?;
            return join(ctx, name).await;
        }
        // A name with spaces does without quotes, too.
        ["join", name @ ..] => return join(ctx, name.join(" ")).await,
        ["remove", name @ ..] if !name.is_empty() => {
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
    let (works, state, inside, kept) = air(ctx, |w| (w.works, w.state.clone(), w.inside.clone(), w.kept.iter().map(|k| k.name.clone()).collect::<Vec<_>>())).await;
    let mut said = Vec::from([match &inside {
        None if works && is_wired(ctx).await => "Wi-Fi is on and rests as long as the cable is plugged in: so Bluetooth has the antenna for itself".into(),
        Some(name) => format!("Wi-Fi is on, in {name}"),
        None => format!("Wi-Fi {}", if !state.is_empty() { &state } else if !words.contains(&"on") { "is off" } else { "starts" }),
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
    set(ctx, true).await?;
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
            let how = if is_kept && !to.password.is_empty() { ". It was the password that is kept: after wifi remove it asks for a new one" } else { "" };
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
    if is_wired(ctx).await {
        return Ok(Vec::from([format!("{name} lets us in. Flyback goes there by itself when the cable is pulled out, until then Wi-Fi rests")]));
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
    let Some(one) = near.iter().find(|n| n.name == name) else {
        // Elsewhere the password comes behind the name, and then it would stand in the history.
        ctx.port.borrow_mut().hides = Some(|line| line.starts_with("wifi join"));
        return Err(match near.iter().find(|n| name.strip_prefix(&*n.name).is_some_and(|rest| rest.starts_with(' '))) {
            Some(n) => format!("wifi: wifi join {} is enough, it asks for the password. This line isn't kept in the history", n.name),
            None => format!("wifi: {name} isn't here. wifi scan shows the networks around"),
        });
    };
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
