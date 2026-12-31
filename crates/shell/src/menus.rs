//! Commands for what the menu can do, for whoever types: its pages by name, the mode of the picture, and the program in front.

use crate::{
    commands::{Args, none, say, say_all},
    path,
    streams::Input,
    work::{Ctx, Res},
};
use alloc::{format, string::String, vec::Vec};
use luneo_beam_home::bar::{Menus, Section, Sheet, Wish};

/// The menus, only if a program is in front of the shell or has the screen.
async fn of_program(ctx: &Ctx, command: &str) -> Res<Menus> {
    ctx.now(|w| w.guest().map(|_| w.menus())).await.ok_or_else(|| format!("{command}: nothing is running"))
}

/// One of these commands. In a box: a script in a script in a script has all of them on the stack.
pub async fn run(ctx: &Ctx, command: &str, args: Args) -> Res<Input> {
    args.at_most(!matches!(command, "rewind" | "pads") as usize)?;
    let word = args.name();
    match command {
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
