//! `volume 40`, `tick beep volume 40 pitch 800`: the settings by their names. A setting whose name begins with that of another one is a part of it
//! (`tick-volume` of `tick`): it is typed behind it, with a word less, and shown there. What one of them says without a word can be typed as it is.

use crate::{
    commands::{none, say, say_all, setting_name},
    fit,
    parse::Word,
    path,
    streams::{Fixed, Input},
    table,
    text,
    work::{Ctx, Res, Thing},
};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Ink, Layout, Setting, World};

type Names = &'static [&'static str];

/// What stands behind the name of the other one, if this setting is a part of that.
fn part_of<'a>(name: &'a str, whole: &str) -> Option<&'a str> {
    name.strip_prefix(whole)?.strip_prefix('-')
}

/// The parts of a setting: the word for each, and its whole name.
fn parts(all: Names, whole: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    all.iter().filter_map(move |n| Some((part_of(n, whole)?, *n)))
}

/// Whether it is a part of another one. Its own name is only for those who know it.
pub fn is_part(all: &[&str], name: &str) -> bool {
    all.iter().any(|whole| part_of(name, whole).is_some())
}

/// The one that `$name` and `name=` mean. Scripts call too many things `status` (`status=$?`): that one is theirs, and the line is only set by its command.
pub fn as_variable(all: &'static [&'static str], name: &str) -> Option<&'static str> {
    all.iter().copied().find(|s| *s == name && name != "status")
}

/// The words that may stand behind a setting, for Tab: after `before` others, of which this is the first.
pub fn words(world: &dyn World, name: &'static str, first: &str, before: usize) -> Vec<String> {
    let parts: Vec<_> = parts(world.settings(), name).filter(|p| world.setting(p.1).is_some()).map(|p| p.0).collect();
    let own = world.setting(name).map_or(&[][..], |s| s.words);
    let is_name = before == 0 || before % 2 == !parts.iter().any(|p| path::same(p, first)) as usize;
    own.iter().filter(|_| before == 0).chain(parts.iter().filter(|_| is_name)).map(|w| String::from(*w)).collect()
}

fn value(now: Setting) -> String {
    now.words.get((now.value - now.min) as usize).map_or_else(|| format!("{}", now.value), |w| (*w).into())
}

/// What else it could be: `off, quiet or loud`.
fn others(now: Setting) -> String {
    let words: Vec<_> = now.words.iter().enumerate().filter(|(i, _)| now.min + *i as i32 != now.value).map(|(_, w)| *w).collect();
    match (&words[..], now.words) {
        (_, []) => format!("{} to {}", now.min, now.max),
        (words, _) if now.has_numbers() => format!("{}{}up to {}", words.join(", "), if words.is_empty() { "" } else { ", " }, now.max),
        ([rest @ .., last], _) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        (words, _) => words.concat(),
    }
}

/// How it is, as one would type it. One that is a number and nothing else has a slider. In a list, which has to fit into `room` letters, what else it could
/// be may lose its end.
fn shown(world: &dyn World, name: &'static str, room: Option<usize>) -> Option<Thing> {
    let now = world.setting(name)?;
    let parts: Vec<_> = parts(world.settings(), name).filter_map(|(part, whole)| Some(format!(" {part} {}", value(world.setting(whole)?)))).collect();
    if now.words.is_empty() && parts.is_empty() {
        return Some(Thing::Setting(name.into(), now.value));
    }
    // The command of this name does something else with a word.
    let set = if table::find(name).is_some() { "set " } else { "" };
    let line = format!("{set}{name} {}{}", value(now), parts.concat());
    let more = format!("  # or {}", others(now));
    let more = match room.map(|room| room.saturating_sub(line.chars().count())) {
        // Less says nothing any more.
        Some(..12) => String::new(),
        Some(left) => fit::end(&more, left),
        None => more,
    };
    Some(Thing::Row(text::line(Ink::Normal, line + &more), None))
}

/// With the first letter of a button or the arrows and Enter: they are where they are on all of them.
async fn ask_keyboard(ctx: &Ctx) -> Res<Input> {
    ctx.port.borrow_mut().optional = true;
    let which = ctx.ask("Which keyboard do you have?".into(), &Layout::ALL.map(Layout::name)).await;
    ctx.port.borrow_mut().optional = false;
    ctx.now(move |w| w.set("keyboard", 1 + which as i32)).await.map_err(|f| format!("keyboard: {f}"))?;
    Ok(say(format!("The {} one. keyboard ask asks again.", Layout::of(which as u8).name())))
}

/// What somebody typed as a value of it.
fn meant(now: Setting, typed: &str) -> Option<i32> {
    let number = |t: &str| text::number(t).and_then(|n| i32::try_from(n).ok());
    let word = now.words.iter().position(|w| w.eq_ignore_ascii_case(typed)).map(|i| now.min + i as i32);
    let value = word.or_else(|| match (typed, now.min, now.max) {
        ("on", 0, 1) => Some(1),
        ("off", 0, 1) => Some(0),
        _ => typed.strip_prefix('-').map_or_else(|| number(typed), |t| number(t).map(|n| -n)),
    });
    value.filter(|v| (now.min..=now.max).contains(v))
}

fn wants(name: &str, now: Setting) -> String {
    match now.words {
        [] => format!("{name}: goes from {} to {}", now.min, now.max),
        [first, ..] if now.has_numbers() => format!("{name} is {first} or a number up to {}", now.max),
        words => format!("{name} is {}", words.join(" or ")),
    }
}

/// A setting that is there: another one has no value with this picture, or the one before it makes that it has.
async fn get(ctx: &Ctx, said: &str, name: &'static str) -> Res<Setting> {
    let (now, outputs) = ctx.now(move |w| (w.setting(name), w.outputs())).await;
    now.ok_or_else(|| match outputs {
        (true, false) => format!("{said}: only for a display over HDMI, and this picture is for a CRT"),
        _ => format!("{said}: can't be set now"),
    })
}

pub async fn setting(ctx: &Ctx, name: &'static str, words: &[Word]) -> Res<Input> {
    if name == "keyboard" && matches!(words, [one] if one.text == "ask") {
        return ask_keyboard(ctx).await;
    }
    let now = get(ctx, name, name).await?;
    let mut words: Vec<&str> = words.iter().map(|w| w.text.as_str()).skip_while(|w| *w == "=").collect();
    let parts: Vec<_> = ctx.now(move |w| parts(w.settings(), name).collect()).await;
    let part = |word: &str| parts.iter().find(|p| path::same(p.0, word)).copied();
    if words.is_empty() {
        return Ok(Fixed::of(ctx.now(move |w| shown(w, name, None)).await));
    }
    if let [one] = words[..]
        && let Some((said, whole)) = part(one)
    {
        return Ok(say(value(get(ctx, &format!("{name} {said}"), whole).await?)));
    }
    let mut new = Vec::new();
    if part(words[0]).is_none() {
        let typed = words.remove(0);
        let Some(value) = meant(now, typed) else { return ctx.misused(wants(name, now)) };
        new.push((name, value));
    }
    // Everything is looked at before anything is set, but for what is only there with the new value.
    let mut late = Vec::new();
    for pair in words.chunks(2) {
        let Some((said, whole)) = part(pair[0]) else {
            return ctx.misused(match &parts[..] {
                [] => format!("{name}: one value is enough"),
                all => format!("{name}: {}: there are {}", pair[0], all.iter().map(|p| p.0).collect::<Vec<_>>().join(" ")),
            });
        };
        let Some(typed) = pair.get(1) else { return ctx.misused(format!("{name}: {said} what?")) };
        match ctx.now(move |w| w.setting(whole)).await {
            Some(now) => match meant(now, typed) {
                Some(value) => new.push((whole, value)),
                None => return ctx.misused(wants(&format!("{name} {said}"), now)),
            },
            None => late.push((format!("{name} {said}"), whole, *typed)),
        }
    }
    ctx.now(move |w| new.iter().try_for_each(|(name, value)| w.set(name, *value))).await.map_err(|f| format!("{name}: {f}"))?;
    for (said, whole, typed) in late {
        let now = get(ctx, &said, whole).await?;
        let Some(value) = meant(now, typed) else { return ctx.misused(wants(&said, now)) };
        ctx.now(move |w| w.set(whole, value)).await.map_err(|f| format!("{said}: {f}"))?;
    }
    Ok(none())
}

/// `set`: all of them, one of them, or (`-p`) what is another way than Flyback came with, as lines for a script.
pub async fn set(ctx: &Ctx, words: &[Word]) -> Res<Input> {
    let room = ctx.width();
    let all = move |w: &dyn World| w.settings().iter().filter(|s| !is_part(w.settings(), s)).filter_map(|s| shown(w, s, room)).collect::<Vec<_>>();
    let Some((first, rest)) = words.split_first() else { return Ok(Fixed::of(ctx.now(move |w| all(w)).await)) };
    if first.text == "-p" && !first.quoted {
        if !rest.is_empty() {
            return Err(format!("set: too many words. {}", table::how_to("set")));
        }
        return Ok(say_all(ctx.now(|w| w.changed()).await));
    }
    let typed = first.text.clone();
    match ctx.now(move |w| setting_name(w.settings(), &typed)).await {
        Some(name) => setting(ctx, name, rest).await,
        None => ctx.misused(format!("set: {}: no such setting. set shows them all", first.text)),
    }
}

/// A new value for a setting.
pub async fn change(ctx: &Ctx, name: &'static str, value: &str) -> Res<()> {
    let words: Vec<_> = value.split_whitespace().map(|w| Word { text: w.into(), quoted: true }).collect();
    setting(ctx, name, &words).await.map(|_| ())
}

/// For `help`: how it is typed, and what that does.
pub fn how(world: &dyn World, typed: &str) -> Option<[String; 2]> {
    let name = setting_name(world.settings(), typed)?;
    let now = world.setting(name)?;
    let range = |s: Setting| match s.words {
        [] => format!("{} to {}", s.min, s.max),
        words if s.has_numbers() => format!("{}, or up to {}", words.join(", "), s.max),
        words => words.join(", "),
    };
    let parts: Vec<_> = parts(world.settings(), name).filter_map(|(part, whole)| Some((part, world.setting(whole)?))).collect();
    let usage = parts.iter().fold(format!("{name} [{}]", range(now)), |all, (part, s)| format!("{all} [{part} {}]", range(*s)));
    let best = now.words.first().map_or_else(|| format!("{}", now.max), |w| (*w).into());
    Some([usage, match &parts[..] {
        [] if now.words.is_empty() => format!("a setting. {name} alone shows a slider; {name} {best} and {name} = {best} are the same"),
        [] => format!("a setting. {name} alone says what it is; {name} {best} and {name} = {best} are the same"),
        [(part, _), ..] => format!("a setting. {name} alone says what it is, {name} {part} only that. One value or several, in any order"),
    }])
}
