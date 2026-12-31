//! Commands for what the menu can do, for whoever types: its pages by name, the mode of the picture, and the program in front.

use crate::{
    commands::{Args, none, say, say_all},
    path,
    streams::Input,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::bar::{Menus, Section, Sheet, Wish};
use luneo_beam_home::{FOR_PC, Geometry, PLACE, SHAPE};

/// The menus, only if a program is in front of the shell or has the screen.
async fn of_program(ctx: &Ctx, command: &str) -> Res<Menus> {
    ctx.now(|w| w.guest().map(|_| w.menus())).await.ok_or_else(|| format!("{command}: nothing is running"))
}

/// One of these commands. In a box: a script in a script in a script has all of them on the stack.
pub async fn run(ctx: &Ctx, command: &str, args: Args) -> Res<Input> {
    args.at_most(match command {
        "rewind" | "pads" => 0,
        // A mode, and each value with its name.
        "geometry" | "shape" => 1 + 2 * SHAPE.len(),
        _ => 1,
    })?;
    let word = args.name();
    match command {
        "geometry" | "shape" => geometry(ctx, command == "shape", args.texts()).await,
        "menu" => menu(ctx, word).await,
        "mode" => mode(ctx, word).await,
        "overlay" => {
            let is_on = ctx.now(|w| w.overlay()).await;
            if switch(command, word, is_on)? == is_on { Ok(none()) } else { wish(ctx, Wish::Overlay).await }
        }
        "port" => port(ctx, word).await,
        "pads" => {
            has_screen(ctx, command).await?;
            wish(ctx, Wish::Page(Sheet::Pads)).await
        }
        _ => through_time(ctx, command, word).await,
    }
}

/// What `on`, `off` or no word at all makes of it.
fn switch(command: &str, word: Option<String>, is_on: bool) -> Res<bool> {
    match word.as_deref() {
        None => Ok(!is_on),
        Some("on") => Ok(true),
        Some("off") => Ok(false),
        Some(_) => Err(format!("{command}: on or off")),
    }
}

async fn wish(ctx: &Ctx, wish: Wish) -> Res<Input> {
    ctx.now(move |w| w.wish(wish.clone())).await;
    Ok(none())
}

/// Nobody could see it otherwise.
async fn has_screen(ctx: &Ctx, command: &str) -> Res<()> {
    match ctx.now(|w| w.guest()).await.filter(|g| !g.frozen) {
        Some(guest) => Err(format!("{command}: {} has the screen. freeze stops it for a while", guest.title)),
        None => Ok(()),
    }
}

/// `menu`: all pages, or one of them on the screen.
async fn menu(ctx: &Ctx, page: Option<String>) -> Res<Input> {
    let Some(page) = page else {
        return Ok(say_all(Sheet::ALL.iter().map(|(_, word, title, _)| format!("{word:<12}{title}"))));
    };
    let sheet = Sheet::of_word(&page).ok_or_else(|| format!("menu: there is no page {page}. menu shows them all"))?;
    has_screen(ctx, "menu").await?;
    if sheet.section() == Section::Program {
        let m = of_program(ctx, "menu").await?;
        let has = match sheet {
            Sheet::Disks => m.disks,
            Sheet::Options => m.options,
            Sheet::Buttons => m.buttons,
            _ => m.states,
        };
        if !has {
            return Err(format!("menu: what is running has no page {page}"));
        }
    }
    let (crt, hdmi) = ctx.now(|w| w.outputs()).await;
    match sheet {
        Sheet::Effects if !hdmi => Err("menu: effects are only for a display over HDMI, and this picture is for a CRT".into()),
        Sheet::Position | Sheet::Shape if !crt => Err(format!("menu: {page} is only for a CRT, and this picture goes over HDMI")),
        Sheet::Shape if !ctx.now(|w| w.shows_pc()).await => Err(format!("menu: {page}: {FOR_PC}")),
        _ => wish(ctx, Wish::Page(sheet)).await,
    }
}

/// `mode`: those that there are, or one on trial, as from the page.
async fn mode(ctx: &Ctx, name: Option<String>) -> Res<Input> {
    let (all, now) = ctx.now(|w| w.modes()).await;
    let Some(name) = name else {
        if all.is_empty() {
            return Err("mode: can't be set now".into());
        }
        return Ok(say_all(all.iter().enumerate().map(|(i, (name, rate))| format!("{name:<14}{}.{:02} Hz{}", rate / 100, rate % 100, if now == Some(i) { "  now" } else { "" })).collect::<Vec<_>>()));
    };
    let at = all.iter().position(|m| path::same(m.0, &name)).ok_or_else(|| format!("mode: there is no {name} here. mode shows them all"))?;
    if now == Some(at) {
        return Ok(say(format!("{} is on already", all[at].0)));
    }
    has_screen(ctx, "mode").await?;
    wish(ctx, Wish::Try(all[at].0)).await?;
    Ok(say(format!("{} is on trial: the screen asks whether it stays", all[at].0)))
}

/// `geometry`, for every picture, and `shape`, for that of a PC: what holds in a mode, one value of it, or new ones.
async fn geometry(ctx: &Ctx, is_shape: bool, mut words: Vec<&str>) -> Res<Input> {
    let (command, names): (_, &'static [&str]) = if is_shape { ("shape", &SHAPE) } else { ("geometry", &PLACE) };
    let place = |word: &str| names.iter().position(|n| n.eq_ignore_ascii_case(word));
    let mode = if words.first().is_some_and(|w| place(w).is_none()) {
        let typed = words.remove(0);
        let all = ctx.now(|w| w.modes()).await.0;
        let known = all.iter().find(|m| path::same(m.0, typed)).map(|m| m.0);
        Some(known.ok_or_else(|| format!("{command}: {typed} is no mode here, and none of {}. mode shows the modes", names.join(" ")))?)
    } else {
        None
    };
    let Some(Geometry { mode: name, is_on, values: old }) = ctx.now(move |w| w.geometry(mode, is_shape)).await else {
        return Err(format!("{command}: it is only for a CRT, and this picture goes over HDMI"));
    };
    if old.is_empty() {
        return Err(format!("{command}: {name} has none, its pixels stay as they are"));
    }
    // Sizes are tenths of a percent.
    let is_size = |i: usize| !is_shape && i > 1;
    let said = |i: usize, v: i16| match v {
        _ if is_size(i) => format!("{}{}.{}%", if v < 0 { '-' } else { '+' }, v.unsigned_abs() / 10, v.unsigned_abs() % 10),
        _ if is_shape && i < 4 => format!("{v}"),
        0 => "0".into(),
        _ => format!("{v:+}"),
    };
    match words[..] {
        [] => return Ok(say_all([name.into()].into_iter().chain(names.iter().zip(&old).enumerate().map(|(i, (n, v))| format!("{n:<12}{}", said(i, *v)))).collect::<Vec<String>>())),
        [one] => return Ok(say(place(one).map_or(String::new(), |i| said(i, old[i]).trim_end_matches('%').into()))),
        _ => (),
    }
    let mut new = old.clone();
    for pair in words.chunks(2) {
        let i = place(pair[0]).ok_or_else(|| format!("{command}: {}: there are {}", pair[0], names.join(" ")))?;
        let value = pair.get(1).ok_or_else(|| format!("{command}: {} what?", names[i]))?;
        new[i] = number(value, is_size(i)).ok_or_else(|| format!("{command}: {} {value}: takes a number like {}", names[i], if is_size(i) { "-1.2" } else { "4" }))?;
    }
    let stretches = |new: &[i16]| !is_shape && is_on && new[2..] != old[2..];
    if stretches(&new) {
        has_screen(ctx, command).await?;
    }
    let wanted = new.clone();
    let is = ctx.now(move |w| w.set_geometry(mode, is_shape, &wanted)).await.map_err(|f| format!("{command}: {f}"))?;
    let size = || format!("{} {}, {} {}", names[2], said(2, is[2]), names[3], said(3, is[3]));
    Ok(match (stretches(&is), stretches(&new)) {
        (true, _) => say(format!("{} is on trial: the screen asks whether it stays", size())),
        // The hardware has steps.
        (false, true) => say(format!("{} is as near as it gets, and on already", size())),
        _ => none(),
    })
}

/// `4`, `+4`, `-4`; in `tenths` also `-1.2` and `1.2%`.
fn number(typed: &str, tenths: bool) -> Option<i16> {
    let text = if tenths { typed.strip_suffix('%').unwrap_or(typed) } else { typed };
    let (minus, text) = text.strip_prefix('-').map_or((false, text.strip_prefix('+').unwrap_or(text)), |t| (true, t));
    let (whole, part) = text.split_once('.').filter(|_| tenths).unwrap_or((text, "0"));
    let digits = |t: &str, most: usize| Some(t).filter(|t| (1..=most).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit()))?.parse::<i16>().ok();
    let n = if tenths { digits(whole, 3)? * 10 + digits(part, 1)? } else { digits(whole, 3)? };
    Some(if minus { -n } else { n })
}

/// `port`: where the first player's joystick is.
async fn port(ctx: &Ctx, wanted: Option<String>) -> Res<Input> {
    let menus = of_program(ctx, "port").await?;
    let now = menus.port.ok_or("port: what is running has none to choose")?;
    match wanted.as_deref() {
        None if menus.players => Ok(say(format!("The first controller is player {now}"))),
        None => Ok(say(format!("The first joystick is in port {now}"))),
        Some("1" | "2") => {
            if wanted != Some(format!("{now}")) {
                wish(ctx, Wish::SwapPorts).await?;
            }
            Ok(none())
        }
        Some(_) => Err("port: 1 or 2".into()),
    }
}

/// `fast` and `rewind`. The program goes on with it, as from the menu.
async fn through_time(ctx: &Ctx, command: &str, wanted: Option<String>) -> Res<Input> {
    let is_fast = of_program(ctx, command).await?.hurry.ok_or_else(|| format!("{command}: what is running can't do that"))?;
    if command == "rewind" {
        return wish(ctx, Wish::Rewind).await;
    }
    if switch(command, wanted, is_fast)? == is_fast { Ok(none()) } else { wish(ctx, Wish::Hurry).await }
}
