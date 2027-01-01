//! `bootdisk`: the system itself on a USB disk or stick, so that the Raspberry Pi starts from that without a card. Copies and compares, formats
//! nothing, and changes neither the card nor the bootloader. The files that make it one that can be started get their names last.

use crate::{
    commands::{Done, check, copy_file, none, say, say_all},
    home::{self, File},
    path,
    streams::Input,
    text,
    work::{Ctx, Res},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{Where, places};

/// What stays with the system wherever the home is, except of the keys and all that lets somebody in.
const FOLDERS: [&str; 3] = ["/apps", places::FIRMWARE, places::LICENSES];
/// Of `/system` itself.
const FILES: [&str; 3] = [places::SETTINGS[0], places::SETTINGS[1], places::MOVED];
/// Without the last one the bootloader doesn't take the disk for one to start from.
const LAST: [&str; 2] = ["config.txt", "start4.elf"];
const KERNELS: [&str; 2] = ["kernel8.img", "kernelb.img"];
pub const MOST_CONFIG: usize = 4096;

/// The kernel that config.txt names.
pub fn kernel(config: &str) -> Option<&str> {
    let name = config.lines().find_map(|l| l.strip_prefix("kernel="))?.trim();
    KERNELS.contains(&name).then_some(name)
}

/// The other kernel is one from before, and tryboot.txt belongs to it.
fn belongs(name: &str, kernel: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.rsplit_once('.'), Some((_, "elf" | "dat" | "dtb"))) || name == kernel || matches!(&name[..], "config.txt" | "update.pub")
}

/// What the bootloader does while both are in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    Card,
    Usb,
    /// It doesn't start from USB.
    Never,
    Unknown,
}

fn first(order: Option<u32>) -> First {
    // As the firmware has it if nothing is set, or if it doesn't tell.
    let Some(order) = order else { return First::Unknown };
    let mut digits = (0..8).map(|i| order >> (i * 4) & 15);
    match digits.find(|d| matches!(d, 1 | 4)) {
        Some(4) => First::Usb,
        Some(_) if digits.any(|d| d == 4) => First::Card,
        _ => First::Never,
    }
}

pub async fn bootdisk(ctx: &Ctx, word: Option<String>) -> Res<Input> {
    let Some(word) = word else {
        return Ok(say_all(["bootdisk /usb/NAME copies the system to a disk or stick with FAT32, so that Flyback starts from it when no card is in.".to_string(), "It asks before, and erases nothing. help bootdisk tells more.".into()]));
    };
    if ctx.sure {
        return Err("bootdisk: only a person can do that, not a script".into());
    }
    let order = ctx.now(|w| w.boot_order()).await;
    let first = first(order);
    if first == First::Never {
        return Err(format!("bootdisk: this Raspberry Pi doesn't start from USB: BOOT_ORDER in its bootloader is {:#x}, and has no 4", order.unwrap_or(0)));
    }
    let disk = home::disk(ctx, "bootdisk", &word).await?;
    let (name, root) = (disk.name.clone(), path::join("/usb", &disk.name));
    let n = name.clone();
    let beside = ctx.now(move |w| w.beside(&n)).await.0;
    if !disk.kind.starts_with("FAT") {
        let volumes = ctx.now(|w| w.volumes()).await;
        let how = match volumes.iter().find(|v| v.kind.starts_with("FAT") && beside.contains(&v.name)) {
            Some(small) => format!("the system goes beside it, bootdisk {}", path::shown(&path::join("/usb", &small.name))),
            None => "take a small stick with FAT32 for the system, and leave both plugged in. A disk that is FAT32 can be both, and so can one that format has made with the word system".into(),
        };
        return Err(format!("bootdisk: a Raspberry Pi can't start from {}, only from FAT32. {} stays as it is, also as Flyback's home: {how}", disk.kind, path::shown(&root)));
    }
    let at = ctx.now(|w| w.home()).await;
    let (is_home, note) = match &at {
        Where::Disk(n) if *n == name => (true, "Games and states are on it already.".to_string()),
        Where::Disk(n) if beside.contains(n) => (false, format!("Flyback's home is on the same disk, as /usb/{n}: nothing else has to be plugged in.")),
        Where::Disk(n) => (false, format!("Flyback's home stays the disk {n}: leave that plugged in, too.")),
        Where::Card => (false, format!("Games and states stay on the card. If they are to come along, choose Not now and use home set /usb/{name} first.")),
        Where::Looks(_) | Where::Missed(..) | Where::Gone(_) => return Err("bootdisk: Flyback's home isn't there: plug it in and restart first".into()),
    };

    // The system: files in the root of the card.
    let config = ctx.read("/config.txt", 0, MOST_CONFIG).await?;
    let config = String::from_utf8_lossy(&config).into_owned();
    let kernel = kernel(&config).ok_or("bootdisk: config.txt doesn't say which kernel is started")?;
    // An older kernel, which still has the last word here, wouldn't find its files on the disk.
    let moved = match ctx.look(places::MOVED).await? {
        Some(_) => ctx.read(places::MOVED, 0, MOST_CONFIG).await?,
        None => Vec::new(),
    };
    if !places::has_moved(&String::from_utf8_lossy(&moved)) {
        return Err("bootdisk: this version of Flyback is only on trial yet: once more after the next start".into());
    }
    let there = ctx.list(&root).await?;
    let mut files = Vec::new();
    for e in ctx.list("/").await?.into_iter().filter(|e| belongs(&e.name, kernel)) {
        let (from, to) = (path::join("/", &e.name), path::join(&root, &e.name));
        let old = there.iter().find(|o| o.name.eq_ignore_ascii_case(&e.name));
        if old.is_some_and(|o| o.size != e.size) {
            return Err(differ(&to));
        }
        files.push((File { from, to, there: old.is_some() }, e));
    }
    for needed in [LAST[0], LAST[1], "fixup4.dat", "bcm2711-rpi-4-b.dtb", kernel] {
        if !files.iter().any(|(_, e)| e.name.eq_ignore_ascii_case(needed)) {
            return Err(format!("bootdisk: {needed} isn't there, without which nothing starts"));
        }
    }
    let place = |name: &str| LAST.iter().position(|l| l.eq_ignore_ascii_case(name)).map_or(0, |i| i + 1);
    files.sort_by_key(|(_, e)| place(&e.name));
    let mut apps = home::plan(ctx, "bootdisk", &FOLDERS, &root).await?;
    apps.folders.insert(0, format!("{root}{}", places::SYSTEM));
    for from in FILES {
        let to = format!("{root}{from}");
        let Some(e) = ctx.look(from).await? else { continue };
        let old = ctx.look(&to).await?;
        if old.as_ref().is_some_and(|o| o.entry.size != e.entry.size) {
            return Err(differ(&to));
        }
        apps.bytes += e.entry.size;
        apps.new += if old.is_some() { 0 } else { e.entry.size };
        apps.files.push(File { from: from.into(), to, there: old.is_some() });
    }
    let new = apps.new + files.iter().filter(|(f, _)| !f.there).map(|(_, e)| e.size).sum::<u64>();
    let bytes = apps.bytes + files.iter().map(|(_, e)| e.size).sum::<u64>();
    let free = home::fits(ctx, "bootdisk", new, &root).await?;
    let what = format!("{}, {}", text::count(files.len() + apps.files.len(), "file"), text::size(bytes));
    let question = format!("Copy the system, {what}, to {} ({} free)? Nothing on it is erased. {note}{}", path::shown(&root), text::size(free), if first == First::Usb { " This Raspberry Pi looks at USB first: from then on it starts from this disk whenever it is plugged in, also with the card in." } else { "" });
    if ctx.ask(question, &["Not now", "Copy"]).await != 1 {
        return Ok(none());
    }

    let bluetooth = pairings(ctx, &root).await?;

    home::carry(ctx, "bootdisk", &apps).await?;
    let mut done = Done { check: true, ..Done::default() };
    for (f, _) in &files {
        if f.there {
            check(ctx, &f.from, &f.to, &f.to).await.map_err(|_| differ(&f.to))?;
        } else {
            copy_file(ctx, &f.from, &format!("{}.new", f.to), true, &mut done).await?;
        }
    }
    // The same home as now, and none from before.
    let note = format!("{root}{}", places::HOME);
    match &at {
        Where::Disk(_) if !is_home => copy_file(ctx, places::HOME, &note, true, &mut done).await?,
        _ if ctx.look(&note).await?.is_some() => ctx.remove(&note).await?,
        _ => {}
    }
    if let Bluetooth::Comes(text) = &bluetooth {
        take_along(ctx, &root, text).await?;
    }
    // Only what the disk still has after a while gets its name: from one that loses it nobody can start.
    ctx.status("reading it again from the disk".into());
    ctx.doubt(&root).await?;
    for f in apps.files.iter().chain(files.iter().map(|(f, _)| f)) {
        let new = if f.there || apps.files.iter().any(|a| core::ptr::eq(a, f)) { f.to.clone() } else { format!("{}.new", f.to) };
        check(ctx, &f.from, &new, &f.to).await.map_err(|_| format!("bootdisk: {}: this disk doesn't keep what is written to it. Use another one for the system.", path::shown(&f.to)))?;
    }
    for (_, e) in files.iter().filter(|(f, _)| !f.there) {
        ctx.settle(&root).await?;
        let (disk, name) = (name.clone(), e.name.clone());
        ctx.world(move |w| w.fit(&disk, &name)).await.map_err(|f| format!("bootdisk: {}: {f}", e.name))?;
    }
    ctx.settle(&root).await?;
    let how = match first {
        First::Usb => "The next start is from it, also with the card in. To start from the card again pull it out before.",
        First::Card => "To start from it: switch off, take the card out, switch on. With the card in it is the card again.",
        _ => "To start from it: switch off, take the card out, switch on. To start from the card again put it in and pull the disk out.",
    };
    let anew = if matches!(bluetooth, Bluetooth::Stays) { "SSH and Bluetooth have" } else { "SSH has" };
    Ok(say(format!("The system is on {}. {how} {anew} to be paired anew there.", path::shown(&root))))
}

/// What is paired by radio.
enum Bluetooth {
    /// Nothing, or the disk keeps what it has itself.
    None,
    Stays,
    /// The file for the disk. It has keys in it: nobody gets to see it.
    Comes(String),
}

/// Whether the pairings come along: asked only if there are any.
async fn pairings(ctx: &Ctx, root: &str) -> Res<Bluetooth> {
    let lines = ctx.now(|w| w.door().air.paired.iter().map(|p| format!("{}\n", p.line)).collect::<Vec<_>>()).await;
    if lines.is_empty() {
        return Ok(Bluetooth::None);
    }
    let has_some = ctx.look(&format!("{root}{}", places::PAIRED)).await?.is_some();
    // How many, and not which: many a keyboard has the name of its owner.
    let question = format!(
        "By Bluetooth {} paired here. Do the pairings come along{}? They are keys: whoever gets the disk could read what a paired keyboard types.",
        if lines.len() == 1 { "1 device is".into() } else { format!("{} devices are", lines.len()) },
        if has_some { ", in place of those on the disk" } else { "" },
    );
    Ok(match ctx.ask(question, &["Leave them here", "Take them along"]).await {
        1 => Bluetooth::Comes(lines.concat()),
        _ if has_some => Bluetooth::None,
        _ => Bluetooth::Stays,
    })
}

async fn take_along(ctx: &Ctx, root: &str, text: &str) -> Res<()> {
    let to = format!("{root}{}", places::PAIRED);
    let new = format!("{to}.new");
    if ctx.look(&new).await?.is_some() {
        ctx.remove(&new).await?;
    }
    ctx.write(&new, 0, text.into()).await?;
    ctx.settle(root).await?;
    let mut there = Vec::new();
    loop {
        let more = ctx.read(&new, there.len() as u64, MOST_CONFIG).await?;
        if more.is_empty() {
            break;
        }
        there.extend(more);
        if there.len() > text.len() {
            break;
        }
    }
    if there != text.as_bytes() {
        return Err(format!("bootdisk: {}: the copy isn't the same", path::shown(&to)));
    }
    ctx.replace(&new, &to).await
}

fn differ(to: &str) -> String {
    format!("bootdisk: {} is there already and is another one than here. Nothing is overwritten: take another stick, or erase this one with format", path::shown(to))
}
