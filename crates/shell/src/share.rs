//! `mount` and `umount`: storage of other computers in the network, as folders in /net.

use crate::{fit::{self, Column}, path, table::how_to, text, work::{Ctx, Out, Res}};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use flyback_home::{Fault, Ink, Mount, Mounted};

/// The folder with all of them.
pub const NET: &str = "/net";
/// Whether a new one comes back after each start.
const KEEPS: &[&str] = &["Not now", "Keep it"];

pub async fn all(ctx: &Ctx) -> Vec<Mounted> {
    ctx.now(|w| w.mounts()).await
}

/// `//server/share` as people write it, with a port behind the server if somebody has another one.
fn address(word: &str) -> Res<(String, Option<u16>, String)> {
    let plain = word.replace('\\', "/");
    let rest = plain.strip_prefix("smb:").or(plain.strip_prefix("cifs:")).unwrap_or(&plain);
    let bad = || format!("mount: {word}: where? {}", how_to("mount"));
    let (server, share) = rest.strip_prefix("//").and_then(|r| r.split_once('/')).ok_or_else(bad)?;
    let (server, port) = match server.split_once(':') {
        Some((server, port)) => (server, Some(port.parse().ok().filter(|p| *p > 0).ok_or_else(bad)?)),
        None => (server, None),
    };
    let share = share.trim_end_matches('/');
    if share.contains('/') {
        return Err(format!("mount: only a whole share: {}", rest.split('/').take(4).collect::<Vec<_>>().join("/")));
    }
    let is_name = |s: &str, most: usize| !s.is_empty() && s.len() <= most && !s.chars().any(|c| c.is_control() || c.is_whitespace() && most > 80 || "\"*:<>?|@".contains(c));
    if !is_name(server, 253) || !is_name(share, 80) {
        return Err(bad());
    }
    Ok((server.into(), port, share.into()))
}

/// What was said wrong, or in a word how it went.
pub async fn mount(ctx: &Ctx, user: Option<String>, keeps: bool, plain: Vec<String>) -> Res<Vec<String>> {
    if plain.len() > 2 {
        return Err(format!("mount: too many words. {}", how_to("mount")));
    }
    let Some(first) = plain.first() else {
        if keeps || user.is_some() {
            return Err(format!("mount: what? {}", how_to("mount")));
        }
        let all = all(ctx).await;
        if all.is_empty() {
            return Ok(Vec::from([format!("Nothing is mounted. {}", how_to("mount"))]));
        }
        let place = |m: &Mounted| path::shown(&path::join(NET, &m.name));
        let who = |m: &Mounted| m.user.as_ref().map_or("as a guest".to_string(), |u| format!("as {u}"));
        let full = all.iter().map(|m| format!("{}  {} {}{}: {}", place(m), m.from, who(m), if m.kept { ", kept" } else { "" }, m.state)).collect();
        // Where it is and how it goes; the address is known to whoever has typed it.
        return Ok(fit::table(ctx, full, &[Column::Name, Column::Extra(2), Column::Extra(3), Column::Extra(1), Column::Words], 18, |i| {
            let m = &all[i];
            vec![place(m), m.from.clone(), who(m), if m.kept { "kept".into() } else { String::new() }, m.state.clone()]
        }));
    };
    if keeps && plain.len() == 1 && user.is_none() && !first.contains("//") && !first.contains("\\\\") {
        let name = path::name(first.trim_end_matches('/')).to_string();
        return keep(ctx, name).await;
    }
    let (server, port, share) = address(first)?;
    let name = plain.get(1).unwrap_or(&share).clone();
    if name.is_empty() || name.len() > 60 || name.starts_with('.') || name.trim() != name || name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)) {
        return Err(format!("mount: {name}: a folder can't be called like this"));
    }
    if all(ctx).await.iter().any(|m| path::same(&m.name, &name)) {
        return Err(format!("mount: {} is there already: umount it, or give this one another name", path::join(NET, &name)));
    }
    let user = match user {
        None => None,
        Some(user) if user.is_empty() => return Err(format!("mount: -u: which user? {}", how_to("mount"))),
        Some(_) if ctx.sure || ctx.elsewhere => return Err("mount: the password can only be typed at the prompt".into()),
        Some(user) => {
            ctx.out(Out::Lines(Vec::from([text::line(Ink::Normal, format!("Password of {user} for {server}:"))])));
            let password = ctx.ask_secret().await;
            Some((user, password))
        }
    };
    ctx.status(format!("calling {server}"));
    let whole = format!("//{server}:{}/{share}", port.unwrap_or(445)).to_lowercase();
    let has_password = user.is_some();
    let mount = Mount { name: name.clone(), server: server.clone(), port, share, user };
    ctx.world(move |w| w.mount(&mount)).await.map_err(|f| format!("mount: {server}: {f}"))?;
    let there = format!("{} is there", path::shown(&path::join(NET, &name)));
    if keeps {
        let mut said = Vec::from([there]);
        said.extend(keep(ctx, name).await?);
        return Ok(said);
    }
    // Only a person who sees it, and once for each share.
    if !ctx.screen || ctx.elsewhere || ctx.sure || ctx.port.borrow().asked_to_keep.contains(&whole) {
        return Ok(Vec::from([there]));
    }
    // Also if another line is the answer.
    ctx.port.borrow_mut().asked_to_keep.push(whole);
    ctx.out(Out::Lines(Vec::from([text::line(Ink::Normal, there)])));
    if asks_to_keep(ctx, &name, has_password).await { keep(ctx, name).await } else { Ok(Vec::new()) }
}

async fn asks_to_keep(ctx: &Ctx, name: &str, has_password: bool) -> bool {
    let mut question = format!("Shall {name} come back after each start?");
    if has_password {
        let place = if ctx.now(|w| w.is_from_usb()).await { "disk" } else { "card" };
        question += &format!(" What opens the server is stored on the {place} then: whoever has the {place} can use it.");
    }
    ctx.port.borrow_mut().optional = true;
    let answer = ctx.ask(question, KEEPS).await;
    ctx.port.borrow_mut().optional = false;
    answer == 1
}

async fn keep(ctx: &Ctx, name: String) -> Res<Vec<String>> {
    let n = name.clone();
    ctx.now(move |w| w.keep_mount(&n, true)).await.map_err(|f| says(&name, &f))?;
    let has_password = all(ctx).await.iter().any(|m| path::same(&m.name, &name) && m.user.is_some());
    let mut said = Vec::from([format!("{name} comes back after each start, until umount {name}")]);
    if has_password {
        let place = if ctx.now(|w| w.is_from_usb()).await { "disk" } else { "card" };
        said.push(format!("What opens it is on the {place} now. Whoever takes the {place} out can use it: better a user who may do nothing else there"));
    }
    Ok(said)
}

fn says(name: &str, why: &Fault) -> String {
    match why {
        Fault::NotFound => format!("{name}: isn't mounted"),
        why => format!("{name}: {why}"),
    }
}

pub async fn umount(ctx: &Ctx, name: Option<String>) -> Res<String> {
    let all = all(ctx).await;
    let name = match (name, &all[..]) {
        (Some(name), _) => path::name(name.trim_end_matches('/')).into(),
        (None, []) => return Err("umount: nothing is mounted".into()),
        (None, [one]) => one.name.clone(),
        (None, several) => return Err(format!("umount: which one? {}", several.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", "))),
    };
    let known = all.iter().find(|m| path::same(&m.name, &name)).map(|m| m.name.clone());
    let Some(name) = known else {
        // Many mean a stick with that.
        let is_stick = ctx.now(|w| w.volumes()).await.iter().any(|v| path::same(&v.name, &name));
        return Err(if is_stick { format!("{name} is a stick: eject {name}") } else { says(&name, &Fault::NotFound) });
    };
    let n = name.clone();
    let done = ctx.world(move |w| w.unmount(&n)).await;
    if path::inside(&ctx.folder, &path::join(NET, &name)).is_some() {
        *ctx.moved.borrow_mut() = Some("/".into());
    }
    done.map_err(|f| format!("{name} is gone, but not all of it may be stored: {f}"))?;
    Ok(format!("{name} is gone"))
}
