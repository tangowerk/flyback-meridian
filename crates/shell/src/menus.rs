//! Commands for what the menu can do, for whoever types: its pages by name, the mode of the picture, and the program in front.

use crate::{
    commands::{Args, may_lose, none, say, say_all},
    fit,
    path,
    streams::Input,
    table,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use flyback_home::bar::{Menus, Section, Sheet, Wish};
use flyback_home::{CLOCKS, Choice, FOR_PC, Geometry, OUTPUTS, PLACE, Pad, SHAPE};
use flyback_systems::buttons::BUTTONS;

/// The menus, only if a program is in front of the shell or has the screen.
async fn of_program(ctx: &Ctx, command: &str) -> Res<Menus> {
    ctx.now(|w| w.guest().map(|_| w.menus())).await.ok_or_else(|| format!("{command}: nothing is running"))
}

/// One of these commands. In a box: a script in a script in a script has all of them on the stack.
pub async fn run(ctx: &Ctx, command: &str, args: Args) -> Res<Input> {
    args.at_most(match command {
        "rewind" | "pads" => 0,
        // A value may have several words, and a button has one each.
        "option" | "button" => usize::MAX,
        "mode" => 2,
        // A mode, and each value with its name.
        "geometry" | "shape" => 1 + 2 * SHAPE.len(),
        _ => 1,
    })?;
    match command {
        "option" => return option(ctx, args.has('a'), &args.texts()).await,
        "button" => return button(ctx, args.has('a'), &args.texts()).await,
        "mode" => return mode(ctx, &args.texts()).await,
        _ => (),
    }
    let word = args.name();
    match command {
        "geometry" | "shape" => geometry(ctx, command == "shape", args.texts()).await,
        "menu" => menu(ctx, word).await,
        "output" | "cpu" => board(ctx, command == "cpu", word).await,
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
        Some(_) => Err(format!("{command}: on or off. {}", table::how_to(command))),
    }
}

pub async fn wish(ctx: &Ctx, wish: Wish) -> Res<Input> {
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
    let sheet = Sheet::of_word(&page).map_or_else(|| ctx.misused(format!("menu: there is no page {page}. menu shows them all")), Ok)?;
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

/// `mode`: those that there are, or one on trial, as from the page; `mode start`: the one that comes with the power.
async fn mode(ctx: &Ctx, words: &[&str]) -> Res<Input> {
    const NONE: &str = "none";
    let ((all, now), start) = ctx.now(|w| (w.modes(), w.start_mode())).await;
    let name = match words {
        [] => None,
        ["start"] => return Ok(say(start.unwrap_or(NONE))),
        ["start", name] => {
            let name = Some(name.to_lowercase()).filter(|n| n != NONE);
            let is = ctx.now(move |w| w.set_start_mode(name.as_deref())).await;
            return is.map_or_else(|_| ctx.misused(format!("mode: start: there is no {} to start with", words[1])), |()| Ok(none()));
        }
        [name] => Some(name),
        _ => return Err(format!("mode: too many words. {}", table::how_to("mode"))),
    };
    let Some(name) = name else {
        if all.is_empty() {
            return Err("mode: can't be set now".into());
        }
        return Ok(say_all(all.iter().enumerate().map(|(i, (name, rate))| format!("{name:<14}{}.{:02} Hz{}{}", rate / 100, rate % 100, if now == Some(i) { "  now" } else { "" }, if start == Some(*name) { "  start" } else { "" })).collect::<Vec<_>>()));
    };
    let at = all.iter().position(|m| path::same(m.0, name)).map_or_else(|| ctx.misused(format!("mode: there is no {name} here. mode shows them all")), Ok)?;
    if now == Some(at) {
        return Ok(say(format!("{} is on already", all[at].0)));
    }
    has_screen(ctx, "mode").await?;
    wish(ctx, Wish::Try(all[at].0)).await?;
    Ok(say(format!("{} is on trial: the screen asks whether it stays", all[at].0)))
}

/// How it was: what of it `geometry` or `shape` would change now, as a line that brings it back. `None`: it changes nothing that anybody has set.
pub(crate) async fn before(ctx: &Ctx, is_shape: bool, words: &[&str]) -> Option<String> {
    let (command, names): (_, &'static [&str]) = if is_shape { ("shape", &SHAPE) } else { ("geometry", &PLACE) };
    let is_part = |w: &str| names.iter().any(|n| n.eq_ignore_ascii_case(w));
    let (typed, pairs) = match words {
        [mode, rest @ ..] if !is_part(mode) => (Some(String::from(*mode)), rest),
        _ => (None, words),
    };
    let mode = match typed {
        Some(typed) => Some(ctx.now(|w| w.modes()).await.0.iter().find(|m| path::same(m.0, &typed)).map(|m| m.0)?),
        None => None,
    };
    let old = ctx.now(move |w| w.geometry(mode, is_shape)).await?;
    // Sizes are tenths of a percent.
    let said = |i: usize, v: i16| if is_shape || i < 2 { format!("{v}") } else { format!("{}{}.{}", if v < 0 { "-" } else { "" }, v.unsigned_abs() / 10, v.unsigned_abs() % 10) };
    let set: Vec<String> = pairs.as_chunks::<2>().0.iter().filter_map(|p| names.iter().position(|n| n.eq_ignore_ascii_case(p[0]))).filter_map(|i| Some((i, *old.values.get(i)?))).filter(|(_, v)| *v != 0)
        .map(|(i, v)| format!(" {} {}", names[i], said(i, v))).collect();
    (!set.is_empty()).then(|| format!("Until now it is {command} {}{}: that line brings it back.", old.mode, set.concat()))
}

/// What somebody who doesn't see the picture has to know of these numbers, and the next step from there.
pub(crate) async fn advice(ctx: &Ctx, typed: &str) -> Option<String> {
    let mode = if typed.is_empty() { None } else { Some(ctx.now(|w| w.modes()).await.0.iter().find(|m| path::same(m.0, typed)).map(|m| m.0)?) };
    let Geometry { mode: name, values, .. } = ctx.now(move |w| w.geometry(mode, false)).await?;
    let [.., width, height] = values[..] else { return None };
    let said = |v: i16| format!("{}{}.{}", if v < 0 { "-" } else { "" }, v.unsigned_abs() / 10, v.unsigned_abs() % 10);
    let set: Vec<String> = values.iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, v)| format!("{} {}", PLACE[i], if i < 2 { format!("{v}") } else { said(*v) })).collect();
    let whose = if set.is_empty() { "Nobody has changed anything here.".into() } else { format!("The person has chosen {} for {name}, and 0 would throw that away: never propose 0, unless they want the standard back.", set.join(", ")) };
    // Two percent can be seen, and nothing is cut off at once.
    let step = |v: i16| said(v.saturating_add(20));
    Some(format!("{whose} A higher number makes the picture larger and the black around it less. A small step: geometry width {} height {}", step(width), step(height)))
}

/// `geometry`, for every picture, and `shape`, for that of a PC: what holds in a mode, one value of it, or new ones.
async fn geometry(ctx: &Ctx, is_shape: bool, mut words: Vec<&str>) -> Res<Input> {
    let (command, names): (_, &'static [&str]) = if is_shape { ("shape", &SHAPE) } else { ("geometry", &PLACE) };
    let place = |word: &str| names.iter().position(|n| n.eq_ignore_ascii_case(word));
    let mode = if words.first().is_some_and(|w| place(w).is_none()) {
        let typed = words.remove(0);
        let all = ctx.now(|w| w.modes()).await.0;
        let known = all.iter().find(|m| path::same(m.0, typed)).map(|m| m.0);
        Some(known.map_or_else(|| ctx.misused(format!("{command}: {typed} is no mode here, and none of {}. mode shows the modes", names.join(" "))), Ok)?)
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
        _ if is_size(i) => format!("{}{}.{}", if v < 0 { '-' } else { '+' }, v.unsigned_abs() / 10, v.unsigned_abs() % 10),
        // Black has no other side.
        1.. if !is_shape || i > 3 => format!("+{v}"),
        _ => format!("{v}"),
    };
    let row = |i: usize, v: &[i16], width: usize| format!("{:width$}{}{}", names[i], said(i, v[i]), if is_size(i) { "%" } else { "" });
    match words[..] {
        [] => {
            let mut all = Vec::from([String::from(name)]);
            for i in 0..names.len() {
                all.push(row(i, &old, 12));
            }
            return Ok(say_all(all));
        }
        [one] => return Ok(say(place(one).map_or(String::new(), |i| said(i, old[i])))),
        _ => (),
    }
    let mut new = old.clone();
    for pair in words.chunks(2) {
        let i = place(pair[0]).map_or_else(|| ctx.misused(format!("{command}: {}: there are {}", pair[0], names.join(" "))), Ok)?;
        let value = pair.get(1).map_or_else(|| ctx.misused(format!("{command}: {} what?", names[i])), Ok)?;
        new[i] = number(value, is_size(i)).map_or_else(|| ctx.misused(format!("{command}: {} {value}: takes a number like {}", names[i], if is_size(i) { "-1.2" } else { "4" })), Ok)?;
    }
    let stretches = |new: &[i16]| !is_shape && is_on && new[2..] != old[2..];
    let wants = stretches(&new);
    if wants {
        has_screen(ctx, command).await?;
    }
    let is = ctx.now(move |w| w.set_geometry(mode, is_shape, &new)).await.map_err(|f| format!("{command}: {f}"))?;
    if !wants {
        return Ok(none());
    }
    // The hardware has steps.
    let what = if stretches(&is) { "is on trial: the screen asks whether it stays" } else { "is as near as it gets, and on already" };
    Ok(say(format!("{}, {} {what}", row(2, &is, 6), row(3, &is, 7))))
}

/// `4`, `+4`, `-4`; in `tenths` also `-1.2` and `1.2%`.
fn number(typed: &str, tenths: bool) -> Option<i16> {
    let text = if tenths { typed.strip_suffix('%').unwrap_or(typed) } else { typed };
    let (sign, text) = text.strip_prefix('-').map_or((1, text.strip_prefix('+').unwrap_or(text)), |t| (-1, t));
    // Digits after the point, once it was there.
    let (mut n, mut count, mut after) = (0i16, 0, None);
    for b in text.bytes() {
        match (b, &mut after) {
            (b'0'..=b'9', after) if count < 4 => {
                n = n * 10 + (b - b'0') as i16;
                count += 1;
                *after = after.map(|a| a + 1);
            }
            (b'.', None) if tenths && count > 0 => after = Some(0),
            _ => return None,
        }
    }
    match after {
        None if tenths && (1..4).contains(&count) => Some(sign * n * 10),
        None if !tenths && count > 0 => Some(sign * n),
        Some(1) => Some(sign * n),
        _ => None,
    }
}

/// `port`: where the first player's joystick is.
async fn port(ctx: &Ctx, wanted: Option<String>) -> Res<Input> {
    let menus = of_program(ctx, "port").await?;
    let now = menus.port.ok_or("port: what is running has none to choose")?;
    match wanted.as_deref() {
        None => Ok(say(format!("port {now}  # {}", if menus.players { "which player the first controller is" } else { "where the first joystick is" }))),
        Some("1" | "2") => {
            if wanted != Some(format!("{now}")) {
                wish(ctx, Wish::SwapPorts).await?;
            }
            Ok(none())
        }
        Some(_) => ctx.misused("port: 1 or 2".into()),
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

/// `option`: what can be set for the program in front, or (`all`) for all games of its system.
async fn option(ctx: &Ctx, all: bool, words: &[&str]) -> Res<Input> {
    const MACHINE: &str = "machine";
    let guest = ctx.now(|w| w.guest()).await.ok_or("option: nothing is running")?;
    let options = ctx.now(move |w| if all { w.for_all() } else { w.options() }).await;
    let (machines, machine) = if all { (Vec::new(), None) } else { ctx.now(|w| w.machines()).await };
    if options.is_empty() {
        return Ok(say(format!("{} has nothing to set{}", guest.title, if all { " for all games" } else { "" })));
    }
    let set = if all { "option -a" } else { "option" };
    let line = |o: &Choice| {
        let others: Vec<_> = o.values.iter().enumerate().filter(|(i, _)| *i != o.now).map(|(_, v)| *v).collect();
        format!("{set} {} {}  # or {}{}", o.name, o.values[o.now], others.join(", "), o.means.filter(|_| o.now == 0).map_or(String::new(), |m| format!("; that is {m} now")))
    };
    let whole = |i: usize| format!("{set} {MACHINE} {}  # {}{}", i + 1, machines[i], if machine == Some(i) { ", now" } else { "" });
    let Some((name, value)) = words.split_first() else {
        // What it could be is why somebody looks.
        return Ok(say_all(options.iter().map(line).chain((0..machines.len()).map(whole)).flat_map(|l| fit::hanging(ctx, l, 2)).collect::<Vec<_>>()));
    };
    // Some have two words.
    let value = value.join(" ");
    if !machines.is_empty() && name.eq_ignore_ascii_case(MACHINE) {
        if value.is_empty() {
            return Ok(say_all((0..machines.len()).map(whole).flat_map(|l| fit::hanging(ctx, l, 2)).collect::<Vec<_>>()));
        }
        let at = value.parse::<usize>().ok().filter(|n| (1..=machines.len()).contains(n)).map_or_else(|| ctx.misused(format!("option: {MACHINE} is a number from 1 to {}", machines.len())), Ok)?;
        ctx.now(move |w| w.set_machine(at - 1)).await;
        return Ok(say(format!("{} from the next reset on", machines[at - 1])));
    }
    let option = options.iter().find(|o| o.name.eq_ignore_ascii_case(name)).map_or_else(|| ctx.misused(format!("option: there is no {name}. {set} shows them all")), Ok)?;
    if value.is_empty() {
        return Ok(say(line(option)));
    }
    let at = option.values.iter().position(|v| v.eq_ignore_ascii_case(&value)).map_or_else(|| ctx.misused(format!("option: {} is {}", option.name, option.values.join(" or "))), Ok)?;
    let name = option.name;
    let when = if option.at_once { "from now on" } else { "from the next reset on" };
    ctx.now(move |w| if all { w.set_for_all(name, at) } else { w.set_option(name, at) }).await.map_err(|f| format!("option: {f}"))?;
    Ok(say(format!("{name} {} {when}{}", option.said(at), if all { " in all games of this system" } else { "" })))
}

/// `button`: what those of the controllers do in the program in front, or (`all`) in all games of its system: `button a fire auto 3 b key-2c`.
async fn button(ctx: &Ctx, all: bool, words: &[&str]) -> Res<Input> {
    const AUTO: &str = "auto";
    ctx.now(|w| w.guest()).await.ok_or("button: nothing is running")?;
    let Pad { lines, does } = ctx.now(move |w| w.pad(all)).await.ok_or("button: what is running has none to change")?;
    let now = |name: &str| lines.lines().filter_map(|l| l.strip_prefix("button-")?.split_once(' ')).find(|l| l.0 == name).map_or(String::new(), |l| l.1.replace("auto-", "auto "));
    let set = if all { "button -a" } else { "button" };
    let there = || format!("{} nothing, or a key like key-2c", does.join(" "));
    match *words {
        [] => {
            let rows = BUTTONS.iter().map(|b| format!("{set} {} {}", b.0, now(b.0)));
            return Ok(say_all(rows.chain([format!("# {}", there())]).flat_map(|l| fit::hanging(ctx, l, 2)).collect::<Vec<_>>()));
        }
        ["reset"] => {
            ctx.now(move |w| w.set_pad(all, "")).await.map_err(|f| format!("button: {f}"))?;
            return Ok(none());
        }
        _ => (),
    }
    let mut new: Vec<String> = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        // How often in a second it is pressed by itself: a part of the one before.
        if let Some(line) = new.last_mut().filter(|l| *word == AUTO && !l.contains(AUTO)) {
            let Some(n) = words.next().filter(|n| n.parse::<u8>().is_ok()) else { return ctx.misused(format!("button: {AUTO} how many pictures from one press to the next? 2 to 60, or 0")) };
            if *n != "0" {
                *line += &format!(" {AUTO}-{n}");
            }
            continue;
        }
        let Some(name) = BUTTONS.iter().map(|b| b.0).find(|n| n.eq_ignore_ascii_case(word)) else {
            return ctx.misused(format!("button: {word}: there are {}", BUTTONS.map(|b| b.0).join(" ")));
        };
        match words.next() {
            Some(what) => new.push(format!("button-{name} {}", what.to_lowercase())),
            None if new.is_empty() => return Ok(say(now(name))),
            None => return ctx.misused(format!("button: {name} what? There are {}", there())),
        }
    }
    for line in new {
        let what = line.clone();
        if ctx.now(move |w| w.set_pad(all, &line)).await.is_err() {
            return ctx.misused(format!("button: {}: there are {}", what.split_once(' ').map_or("", |w| w.1), there()));
        }
    }
    Ok(none())
}

/// `output` and `cpu`: what the device starts with. It does so at once.
async fn board(ctx: &Ctx, is_clock: bool, word: Option<String>) -> Res<Input> {
    let (command, all): (_, &'static [&'static str]) = if is_clock { ("cpu", &CLOCKS) } else { ("output", &OUTPUTS) };
    let now = ctx.now(move |w| if is_clock { w.board().clock } else { w.board().output }).await.ok_or_else(|| format!("{command}: there is nothing to choose here"))?;
    let Some(word) = word else {
        let others: Vec<_> = all.iter().filter(|w| **w != now).copied().collect();
        return Ok(say(format!("{command} {now}  # or {}{}", others.join(", "), if is_clock { "; in MHz" } else { "" })));
    };
    let Some(new) = all.iter().copied().find(|w| w.eq_ignore_ascii_case(&word)) else { return ctx.misused(format!("{command} is {}", all.join(" or "))) };
    if new == now {
        return Ok(none());
    }
    if ctx.sure && !ctx.elsewhere {
        return Err(format!("{command}: not in a script: the device restarts for it, and it might never end"));
    }
    if !may_lose(ctx, command, &["Not now", "Restart anyway"]).await? || !ctx.sure && ctx.ask("The device restarts for it.".into(), &["Not now", "Restart"]).await != 1 {
        return Ok(none());
    }
    wish(ctx, if is_clock { Wish::Clock(new) } else { Wish::Output(new) }).await
}
