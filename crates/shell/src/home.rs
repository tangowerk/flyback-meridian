//! `home`: games, states and the like move to a USB disk. Copies, compares, and only then tells the system; the card keeps everything.

use crate::{
    commands::{Done, check, copy_file, none, say, say_all},
    history,
    path,
    streams::Input,
    text,
    work::{Ctx, Out, Res},
};
use alloc::{format, string::String, vec, vec::Vec};
use luneo_beam_home::{Ink, Kind, Volume, Where};

/// What moves, the states last: they change most, and a copy that was broken off is gone on with.
const FOLDERS: [&str; 7] = ["/games", "/roms", "/music", "/pictures", "/home", "/programs", "/saves"];
/// On a disk that is or was a home.
pub const MARK: &str = "beam-home.txt";
/// Numbers of the hard disks that were copied, see `World::copied`.
const MOVED: &str = "saves/moved.txt";
/// More is a damaged card.
const DEEP: usize = 40;

fn said(at: &Where) -> Vec<String> {
    let lines: &[String] = &match at {
        Where::Card => [String::from("Games and states are on the card."), "home /usb/NAME copies them to a disk and uses that from then on. It asks before.".into()],
        Where::Looks(name) => [format!("Beam is still looking for its home, the disk {name}."), "Without it this start uses the card.".into()],
        Where::Missed(name, false) => [format!("Beam's home is the disk {name}, but it wasn't there at the start."), "This time it is the card, and what you save stays there. Plug the disk in and restart.".into()],
        Where::Missed(name, true) => [format!("Beam's home is /usb/{name}, but it came too late."), "This time it is the card, and what you save stays there. It counts again after a restart.".into()],
        Where::Disk(name) => [format!("Beam's home is /usb/{name}: its games, roms, saves, music, pictures, home and programs."), "Those of the card are in /card, as they were. home card goes back to them.".into()],
        Where::Gone(name) => [format!("Beam's home, the disk {name}, was pulled out."), "Nothing can be saved until it is back. The card's own folders are in /card.".into()],
    };
    lines.to_vec()
}

pub async fn home(ctx: &Ctx, word: Option<String>) -> Res<Input> {
    let at = ctx.now(|w| w.home()).await;
    let Some(word) = word else {
        let mut lines = said(&at);
        if ctx.now(|w| w.is_from_usb()).await {
            lines.push("Beam was started from a USB disk: that is what \"the card\" means here. A card that is in isn't touched.".into());
        }
        return Ok(say_all(lines));
    };
    if ctx.sure {
        return Err("home: only a person can do that, not a script".into());
    }
    if word.eq_ignore_ascii_case("card") {
        return back(ctx, at).await;
    }
    let name = disk(ctx, "home", &word).await?.name;
    match &at {
        Where::Disk(n) if *n == name => return Ok(say_all(said(&at))),
        Where::Looks(_) | Where::Gone(_) => return Err(format!("home: {}", said(&at).join(" "))),
        _ => {}
    }
    hold(ctx).await?;
    let root = path::join("/usb", &name);
    let marked = ctx.look(&path::join(&root, MARK)).await?.is_some();
    if marked {
        let question = format!("/usb/{name} was Beam's home before. It is taken as it is: nothing is copied, and what was saved elsewhere since then stays there. Beam restarts.");
        if ctx.ask(question, &["Not now", "Take it"]).await != 1 {
            return Ok(none());
        }
    } else if !copy(ctx, &root, matches!(at, Where::Card | Where::Missed(..))).await? {
        return Ok(none());
    }
    let n = name.clone();
    ctx.world(move |w| w.set_home(Some(&n))).await.map_err(|f| format!("home: {f}"))?;
    Ok(say(format!("Beam restarts, and its home is /usb/{name}.")))
}

/// One that can be written to. `who` asks for it.
pub async fn disk(ctx: &Ctx, who: &str, word: &str) -> Res<Volume> {
    let name = path::name(word.trim_end_matches('/'));
    let volumes = ctx.now(|w| w.volumes()).await;
    let Some(disk) = volumes.into_iter().find(|v| !v.name.is_empty() && v.name.eq_ignore_ascii_case(name)) else {
        return Err(format!("{who}: there is no disk {name}. usb shows what is plugged in"));
    };
    if !disk.why.is_empty() {
        return Err(format!("{who}: /usb/{} can only be read: {}", disk.name, disk.why));
    }
    Ok(disk)
}

/// Nobody may play meanwhile: what is saved then would only be in one of both places.
async fn hold(ctx: &Ctx) -> Res<()> {
    ctx.port.borrow_mut().holding = true;
    ctx.world(|w| w.hold(true)).await.map_err(|f| format!("home: {f}"))
}

async fn back(ctx: &Ctx, at: Where) -> Res<Input> {
    let name = match &at {
        Where::Card => return Ok(say_all(said(&at))),
        Where::Looks(n) | Where::Missed(n, _) | Where::Disk(n) | Where::Gone(n) => n.clone(),
    };
    // Without the disk whatever is open can't be saved anyway.
    if !matches!(at, Where::Gone(_) | Where::Looks(_)) {
        hold(ctx).await?;
    }
    let question = format!("Back to the games and states on the card, as they are there? Those on {name} stay on it and aren't copied; home /usb/{name} takes them again. Beam restarts.");
    if ctx.ask(question, &["Not now", "Go back"]).await != 1 {
        return Ok(none());
    }
    ctx.world(|w| w.set_home(None)).await.map_err(|f| format!("home: {f}"))?;
    Ok(say("Beam restarts, and its home is the card."))
}

pub struct File {
    pub from: String,
    pub to: String,
    /// There is one with this size already: only to be compared.
    pub there: bool,
}

/// What is to be copied, with the folders that it needs.
#[derive(Default)]
pub struct Plan {
    folders: Vec<String>,
    pub files: Vec<File>,
    pub bytes: u64,
    /// Of those that aren't there yet.
    pub new: u64,
    /// The home itself moves: hard disks are to be known again there.
    moves: bool,
}

/// These folders of the system, for the disk at `root`.
pub async fn plan(ctx: &Ctx, who: &str, tops: &[&str], root: &str) -> Res<Plan> {
    ctx.status("Looking at what there is".into());
    let Plan { mut folders, mut files, mut bytes, mut new, moves } = Plan::default();
    for &top in tops {
        if ctx.look(top).await?.is_none_or(|f| !f.is_folder()) {
            continue;
        }
        let mut todo = vec![(String::from(top), 1)];
        while let Some((folder, depth)) = todo.pop() {
            let target = format!("{root}{folder}");
            let old = match ctx.look(&target).await? {
                Some(t) if !t.is_folder() => return Err(format!("{who}: {} is a file: rename it first", path::shown(&target))),
                Some(_) => ctx.list(&target).await?,
                None => Vec::new(),
            };
            for e in ctx.list(&folder).await? {
                let from = path::join(&folder, &e.name);
                if e.kind == Kind::Folder {
                    if depth > DEEP {
                        return Err(format!("{who}: {}: too many folders in each other", path::shown(&from)));
                    }
                    todo.push((from, depth + 1));
                    continue;
                }
                let to = path::join(&target, &e.name);
                let there = old.iter().find(|o| o.name.eq_ignore_ascii_case(&e.name));
                // Every line that is typed makes it longer, also the one that has brought us here: a copy of before is always another one.
                let there = there.filter(|o| o.kind == Kind::Folder || !from.eq_ignore_ascii_case(history::FILE));
                if there.is_some_and(|o| o.kind == Kind::Folder || o.size != e.size) {
                    return Err(differ(who, &to));
                }
                bytes += e.size;
                new += if there.is_some() { 0 } else { e.size };
                files.push(File { from, to, there: there.is_some() });
            }
            folders.push(target);
        }
    }
    folders.sort_by_key(|f| f.matches('/').count());
    Ok(Plan { folders, files, bytes, new, moves })
}

/// How much is free on the disk, if that is enough.
pub async fn fits(ctx: &Ctx, who: &str, new: u64, root: &str) -> Res<u64> {
    let r = String::from(root);
    let room = ctx.world(move |w| w.room(&r)).await.map_err(|f| format!("{who}: {f}"))?;
    // Something for tables, and for a state or two.
    if room.free < new + new / 50 + (32 << 20) {
        return Err(format!("{who}: {} are to be copied, but {} has only {} free", text::size(new), path::shown(root), text::size(room.free)));
    }
    Ok(room.free)
}

/// False: the person doesn't want it.
async fn copy(ctx: &Ctx, root: &str, of_card: bool) -> Res<bool> {
    let plan = Plan { moves: true, ..plan(ctx, "home", &FOLDERS, root).await? };
    let free = fits(ctx, "home", plan.new, root).await?;
    let Plan { files, bytes, .. } = &plan;
    let what = format!("{}, {}", text::count(files.len(), "file"), text::size(*bytes));
    let from = if of_card { "the card" } else { "the home that is there now" };
    let question = format!("{what}: copy them from {from} to {} ({} free) and compare every one? Nothing is deleted. No game can be played meanwhile. Then Beam restarts with its home there.", path::shown(root), text::size(free));
    if ctx.ask(question, &["Not now", "Copy"]).await != 1 {
        return Ok(false);
    }
    let moved = carry(ctx, "home", &plan).await?;
    if !moved.is_empty() {
        let saves = path::join(root, "saves");
        if ctx.look(&saves).await?.is_none() {
            ctx.make_folder(&saves).await.map_err(|e| crate::work::says(&saves, &e))?;
        }
        ctx.write(&path::join(root, MOVED), 0, moved.into_bytes()).await?;
    }
    ctx.settle(root).await?;
    // Something may have been changed from elsewhere, but no game was played.
    hold(ctx).await?;
    ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{what} are on {} and the same.", path::shown(root)))]));
    Ok(true)
}

/// Copies and compares. What `World::copied` says of them.
pub async fn carry(ctx: &Ctx, who: &str, Plan { folders, files, bytes, moves, .. }: &Plan) -> Res<String> {
    let what = format!("{}, {}", text::count(files.len(), "file"), text::size(*bytes));
    for f in folders {
        if ctx.look(f).await?.is_none() {
            ctx.make_folder(f).await.map_err(|e| crate::work::says(f, &e))?;
        }
    }
    let mut done = Done { check: true, ..Done::default() };
    let mut moved = String::new();
    for (i, f) in files.iter().enumerate() {
        ctx.status(format!("{} of {what}", i + 1));
        if f.there {
            check(ctx, &f.from, &f.to, &f.to).await.map_err(|_| differ(who, &f.to))?;
        } else {
            // Under another name until it is whole: what a power cut leaves isn't taken for the file.
            copy_file(ctx, &f.from, &f.to, true, &mut done).await?;
        }
        if !moves {
            continue;
        }
        let (a, b) = (f.from.clone(), f.to.clone());
        if let Some(line) = ctx.world(move |w| w.copied(&a, &b)).await.map_err(|e| crate::work::says(&f.to, &e))? {
            moved += &line;
        }
    }
    Ok(moved)
}

fn differ(who: &str, to: &str) -> String {
    format!("{who}: {} is there already and is another one than here. Rename or delete it, nothing is overwritten", path::shown(to))
}
