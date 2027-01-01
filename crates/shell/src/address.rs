//! `ip`: where this device is in the network, and another place for it. The main loop does it (`flyback_net::Addresses`); here it is only said.

use crate::{
    commands::{none, say, say_all},
    fit,
    parse::Word,
    streams::Input,
    table::how_to,
    text,
    work::{Ctx, Out, Res, pause},
};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use core::task::Poll;
use flyback_home::{BY_AIR, Fixed, Ink, Ipv4Addr, Link, Move, TRIAL_US, Wired, mask, prefix};

/// What `ip get` knows, in the order in which `ip` shows it.
pub const VALUES: &str = "address mask gateway names from left link mac name";

pub async fn ip(ctx: &Ctx, words: Vec<Word>, keeps: bool) -> Res<Input> {
    let words: Vec<String> = words.into_iter().map(|w| w.text).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let usage = || Err(format!("ip: {}", how_to("ip")));
    if keeps && words.first().is_none_or(|w| !matches!(*w, "set" | "dhcp")) {
        return usage();
    }
    match words[..] {
        // As others say it, too.
        [] | ["/all" | "a" | "addr" | "address" | "r" | "route" | "l" | "link"] | ["a" | "addr" | "address" | "r" | "route" | "l" | "link", "show" | "list"] => Ok(say_all(show(ctx).await)),
        ["get", what] => get(ctx, what).await,
        ["set", ref rest @ ..] => set(ctx, rest, keeps).await,
        ["dhcp"] => to(ctx, None, keeps).await,
        ["renew" | "/renew"] => renew(ctx).await,
        ["keep"] => keep(ctx).await,
        ["back"] => back(ctx).await,
        _ => usage(),
    }
}

struct Now {
    wired: Wired,
    link: Option<Link>,
    name: String,
    /// Microseconds since the start.
    at: u64,
    /// Somebody works here from another computer.
    afar: bool,
}

async fn now(ctx: &Ctx) -> Now {
    let at = ctx.port.borrow().now;
    ctx.now(move |w| Now { link: w.net().link(), at, wired: w.door().wired.clone(), name: w.door().name.clone(), afar: w.door().here.is_some() }).await
}

impl Now {
    /// Seconds until the one before comes back.
    fn left(&self) -> Option<u64> {
        self.wired.trial.as_ref().map(|t| t.until.saturating_sub(self.at).div_ceil(1_000_000))
    }

    fn value(&self, what: &str) -> Option<String> {
        let link = self.link.as_ref();
        match what {
            "address" => link.map(|l| format!("{}/{}", l.address, l.prefix)),
            "mask" => link.map(|l| mask(l.prefix).to_string()),
            "gateway" => link.and_then(|l| l.router).map(|r| r.to_string()),
            "names" => link.filter(|l| !l.names.is_empty()).map(|l| l.names.iter().map(Ipv4Addr::to_string).collect::<Vec<_>>().join(" ")),
            "from" => Some(match (&self.wired.fixed, self.wired.server) {
                (Some(_), _) => "fixed".into(),
                (None, Some(server)) => format!("dhcp {server}"),
                (None, None) => "dhcp".into(),
            }),
            "left" => self.left().map(|n| n.to_string()),
            "link" => self.wired.cable.map(|(mbit, _)| if mbit == BY_AIR { "wifi".into() } else { mbit.to_string() }),
            "mac" => Some(self.wired.mac.map(|b| format!("{b:02x}")).join(":")),
            "name" => Some(self.name.clone()),
            _ => None,
        }
    }
}

async fn show(ctx: &Ctx) -> Vec<String> {
    let now = now(ctx).await;
    let mut lines = Vec::new();
    for what in VALUES.split(' ') {
        let value = match what {
            "address" if now.link.is_none() => match now.wired.cable {
                None => "none: there is no cable".into(),
                Some(_) => "none yet: the network is asked".into(),
            },
            "from" => match (&now.wired.fixed, now.wired.server) {
                (Some(_), _) => "fixed".into(),
                (None, Some(server)) => format!("the network, DHCP of {server}"),
                (None, None) => "the network, DHCP".into(),
            },
            "left" => match now.left() {
                Some(n) => format!("on trial: {n} s, then {} is back. ip keep keeps it", before(&now.wired)),
                None => continue,
            },
            "link" => now.wired.cable.map_or("no cable".into(), |(mbit, both)| if mbit == BY_AIR { "Wi-Fi".into() } else { format!("Ethernet, {mbit} Mbit/s{}", if both { "" } else { ", half duplex" }) }),
            _ => match now.value(what) {
                Some(value) => value,
                None => continue,
            },
        };
        lines.extend(fit::hanging(ctx, format!("{:9}{value}", if what == "left" { "" } else { what }), 9));
    }
    lines
}

/// What comes back if nobody keeps the new one.
fn before(wired: &Wired) -> String {
    match wired.trial.as_ref().and_then(|t| t.back.as_ref()) {
        Some(f) => f.address.to_string(),
        None => "the one from the network".into(),
    }
}

/// One of them alone, for scripts. Without a value it says nothing, and its end is a 1.
async fn get(ctx: &Ctx, what: &str) -> Res<Input> {
    if !VALUES.split(' ').any(|v| v == what) {
        return Err(format!("ip: get what? One of {VALUES}. {}", how_to("ip")));
    }
    let value = now(ctx).await.value(what);
    if value.is_none() {
        ctx.code(1);
    }
    Ok(value.map_or_else(none, say))
}

fn address(word: &str) -> Res<Ipv4Addr> {
    word.parse().map_err(|_| format!("ip: {word} isn't an address like 192.168.1.50"))
}

/// `192.168.1.50/24 192.168.1.1 9.9.9.9`, or with the mask as a word of its own.
fn read(words: &[&str], now: &Now) -> Res<Fixed> {
    let (first, mut rest) = words.split_first().ok_or("ip: which address?")?;
    let bits = |word: &str| prefix(word).ok_or_else(|| format!("ip: {word} isn't a mask like 24 or 255.255.255.0"));
    let (own, prefix) = match (first.split_once('/'), rest) {
        (Some((own, p)), _) => (own, bits(p)?),
        (None, [m, more @ ..]) if m.starts_with("255.") => {
            rest = more;
            (*first, bits(m)?)
        }
        // As it is in this network.
        (None, _) => (*first, now.link.as_ref().map_or(24, |l| l.prefix)),
    };
    let own = address(own)?;
    let (router, names) = match rest {
        [] => {
            // In the same network these are the same.
            let old = now.link.as_ref().filter(|l| u32::from(l.address) & u32::from(mask(prefix)) == u32::from(own) & u32::from(mask(prefix)));
            (old.and_then(|l| l.router), old.map(|l| l.names.clone()).unwrap_or_default())
        }
        ["none", names @ ..] => (None, names.iter().map(|n| address(n)).collect::<Res<Vec<_>>>()?),
        [router, names @ ..] => {
            let router = address(router)?;
            // At home it is the router that knows names.
            (Some(router), if names.is_empty() { vec![router] } else { names.iter().map(|n| address(n)).collect::<Res<Vec<_>>>()? })
        }
    };
    let mut fixed = Fixed { address: own, prefix, router, names };
    fixed.names.truncate(if rest.is_empty() { flyback_home::MOST_NAMES } else { usize::MAX });
    fixed.check().map_err(|why| format!("ip: {why}"))?;
    Ok(fixed)
}

async fn set(ctx: &Ctx, words: &[&str], keeps: bool) -> Res<Input> {
    let now = now(ctx).await;
    if !words.is_empty() {
        return to(ctx, Some(read(words, &now)?), keeps).await;
    }
    if ctx.sure {
        return Err(format!("ip: which address? {}", how_to("ip")));
    }
    // One after the other, each with what it is now.
    let mut all = Vec::new();
    let none = || "none".into();
    for (what, old) in [("Address", now.value("address").unwrap_or_default()), ("Gateway", now.value("gateway").unwrap_or_else(none)), ("Servers for names", now.value("names").unwrap_or_else(none))] {
        ctx.out(Out::Lines(vec![text::line(Ink::Normal, if old.is_empty() { format!("{what}, as 192.168.1.50/24:") } else { format!("{what}, Enter for {old}:") })]));
        let said = ctx.ask_line().await;
        let said = said.trim();
        all.extend(if said.is_empty() { &old } else { said }.split_whitespace().map(String::from));
        if all.is_empty() {
            return Err("ip: nothing has changed".into());
        }
    }
    if all.len() > 2 && all.last().is_some_and(|w| w == "none") {
        all.pop();
    }
    let words: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut fixed = read(&words, &now)?;
    if words.len() == 2 {
        // Nobody who knows names was said, too.
        fixed.names.clear();
    }
    to(ctx, Some(fixed), keeps).await
}

/// Waits until the main loop has done it.
async fn wish(ctx: &Ctx, wish: Move) {
    let mut wish = Some(wish);
    ctx.world(move |w| {
        let wired = &mut w.door().wired;
        if wish.is_some() {
            if wired.wish.is_none() {
                wired.wish = wish.take();
            }
            return Poll::Pending;
        }
        if wired.wish.is_none() { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
}

/// Until the card has it.
async fn stored(ctx: &Ctx) -> Res<()> {
    ctx.world(|w| if w.door().is_stored() { Poll::Ready(()) } else { Poll::Pending }).await;
    match ctx.now(|w| w.door().wired.failed.take()).await {
        Some(why) => Err(format!("ip: it holds until the next start, the card doesn't take it: {why}")),
        None => Ok(()),
    }
}

/// Says it before it happens: whoever is at SSH hears nothing any more afterwards. In a pipe or a file it comes at the end.
fn early(ctx: &Ctx, lines: &mut Vec<String>) {
    if crate::commands::is_seen(ctx) {
        ctx.out(Out::Lines(lines.drain(..).map(|l| text::line(Ink::Normal, l)).collect()));
    }
}

async fn to(ctx: &Ctx, to: Option<Fixed>, keeps: bool) -> Res<Input> {
    let old = now(ctx).await;
    if old.wired.wish.is_some() {
        return Err("ip: the last change isn't done yet".into());
    }
    if keeps && old.afar {
        return Err("ip: without a trial a mistake would lock you out, as you came by SSH. Do it without -k, come back at the new address, and say ip keep there".into());
    }
    let shown = to.as_ref().map_or("the address from the network".into(), |f| format!("{}/{}", f.address, f.prefix));
    let seconds = TRIAL_US / 1_000_000;
    let mut lines = Vec::new();
    if to == old.wired.fixed && old.wired.trial.is_none() {
        if keeps && old.wired.kept.fixed != to {
            wish(ctx, Move::To(to, true)).await;
            stored(ctx).await?;
        }
        return Ok(say(format!("It is {shown} already")));
    }
    let returns = old.wired.trial.as_ref().is_some_and(|t| t.back == to);
    if !keeps && !returns {
        lines.push(format!("On trial for {seconds} s: {shown}"));
        lines.push(format!("ip keep keeps it. Without that {} comes back by itself, and also with a restart", if old.wired.trial.is_some() { before(&old.wired) } else { old.wired.fixed.as_ref().map_or("the one from the network".into(), |f| f.address.to_string()) }));
        if old.afar {
            lines.push(match &to {
                Some(f) => format!("Your connection ends now. Come back within that time: ssh to {}, and say ip keep there", f.address),
                None => format!("Your connection ends if the address is another one then. Come back within that time (your router knows {}), and say ip keep there", old.name),
            });
        }
        early(ctx, &mut lines);
        pause().await;
    }
    wish(ctx, Move::To(to, keeps)).await;
    if keeps {
        stored(ctx).await?;
        return Ok(say(format!("From now on it is {shown}")));
    }
    if returns {
        lines.push(format!("Back to {shown}"));
    }
    Ok(say_all(lines))
}

async fn keep(ctx: &Ctx) -> Res<Input> {
    let old = now(ctx).await;
    // In the same line as `ip set` nobody has seen yet whether it works.
    if old.wired.wish.is_some() {
        return Err("ip: the new address isn't there yet. Look first whether it works".into());
    }
    if old.wired.trial.is_none() {
        return Err("ip: nothing is on trial".into());
    }
    wish(ctx, Move::Keep).await;
    stored(ctx).await?;
    Ok(say(format!("Kept: {}", old.wired.fixed.map_or("the address from the network".into(), |f| format!("{}/{}", f.address, f.prefix)))))
}

async fn back(ctx: &Ctx) -> Res<Input> {
    let old = now(ctx).await;
    if old.wired.trial.is_none() {
        return Err("ip: nothing is on trial. ip dhcp takes the address from the network again".into());
    }
    let mut lines = vec![format!("Back to {}", before(&old.wired))];
    early(ctx, &mut lines);
    wish(ctx, Move::Back).await;
    Ok(say_all(lines))
}

async fn renew(ctx: &Ctx) -> Res<Input> {
    let old = now(ctx).await;
    if old.wired.fixed.is_some() {
        return Err("ip: the address is fixed. ip dhcp takes one from the network".into());
    }
    if old.wired.cable.is_none() {
        return Err("ip: there is no cable".into());
    }
    wish(ctx, Move::Renew).await;
    ctx.status("asking the network".into());
    // One second for it, and what the module gives the network.
    let end = old.at + 18_000_000;
    while ctx.port.borrow().now < end {
        // Until it has answered nobody is known who gave the address.
        if let Some(link) = ctx.now(|w| w.door().wired.server.and_then(|_| w.net().link())).await {
            return Ok(say(format!("{}/{}", link.address, link.prefix)));
        }
        pause().await;
    }
    Err("ip: the network doesn't answer. It is asked again and again".into())
}

/// `hostname NAME`, or `None`: the one in config.txt.
pub async fn rename(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    if let Some(name) = &name && !flyback_home::is_name(name) {
        return Err(format!("hostname: {name} can't be a name: up to 32 letters, digits and hyphens, and no hyphen at an end"));
    }
    wish(ctx, Move::Name(name)).await;
    stored(ctx).await.map_err(|why| why.replacen("ip: ", "hostname: ", 1))?;
    Ok(say(ctx.now(|w| w.door().name.clone()).await))
}
