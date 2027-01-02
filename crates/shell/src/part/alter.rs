//! What changes a partition. The shell asks a person twice before (`Favour::Takes`), and the disk is given back in the end, however that is.

use super::{copy::{Tell, size, there}, place::{Place, Source}};
use crate::{path, text, work::Res};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use flyback_platter::{
    Medium, Part, Sort, Table, amiga,
    change::{self, Form, New},
    resize,
    volume::volume,
};
use flyback_zip::crc;

pub enum Act {
    /// `form`, `None`: what fits there.
    Add { form: Option<Form>, name: String, size: Option<String>, from: Option<u64> },
    Format { form: Option<Form>, name: String },
    Remove,
    Name(String),
    /// `None`: as large as it can get.
    Resize(Option<String>),
    Finish,
}

/// `fat32`, as `format` has it, and those for images.
pub fn form(typed: &str) -> Res<Form> {
    match &*typed.to_ascii_lowercase() {
        "fat32" | "fat" => Ok(Form::Fat32),
        "exfat" => Ok(Form::Exfat),
        "fat16" => Ok(Form::Fat16),
        "ofs" => Ok(Form::Ofs),
        "ffs" => Ok(Form::Ffs),
        _ => Err("fat32 or exfat? In an image also fat16, ofs or ffs".into()),
    }
}

/// So many blocks from there on, in whole steps: 4 MB, in an image cylinders. `+2G` and `-2G` go from what there is.
fn blocks(table: &Table, typed: &str, from: u64, now: u64) -> Res<u64> {
    let (sign, rest) = match typed.as_bytes().first() {
        Some(b'+') => (1, &typed[1..]),
        Some(b'-') => (-1, &typed[1..]),
        _ => (0, typed),
    };
    let n = size(rest).ok_or_else(|| format!("{typed}: how large? Like 20G, 500M, +2G or -2G"))? / 512;
    let len = match sign {
        1 => now.checked_add(n),
        -1 => now.checked_sub(n),
        _ => Some(n),
    };
    if sign == 1 && len.is_some_and(|n| table.round(from, n) <= now) {
        return Err(format!("{typed}: it goes in steps of {}", text::size(table.step() * 512)));
    }
    len.map(|n| table.round(from, n)).filter(|n| *n > 0).ok_or_else(|| format!("{typed}: that is {}", if sign == -1 { "more than there is" } else { "too small" }))
}

/// A whole image that `part` doesn't make: these are `mkdisk`'s, or nobody's.
fn is_floppy(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".adf", ".d64", ".d71", ".d81", ".scp", ".st", ".iso", ".cue", ".zip"].iter().any(|e| name.ends_with(e))
}

/// A number by which a new volume is known. Nobody has to guess it, it only has to be another one.
async fn serial(place: &Place, label: &str) -> u32 {
    let now = place.source.ctx.now(|w| w.now()).await;
    let words = format!("{now} {} {} {} {label}", place.name, place.device, place.source.blocks());
    !crc(!0, words.as_bytes())
}

async fn new(place: &Place, form: Option<Form>, table: &Table, (from, len): (u64, u64), name: &str) -> Res<New> {
    let old = New { form: Form::Fat16, label: String::new(), serial: 0, now: 0 };
    let form = form.unwrap_or(match place.is_image() {
        true if place.is_amiga() => Form::Ofs,
        // What every DOS reads.
        true if old.fits(table, from, len).is_ok() => Form::Fat16,
        _ => Form::Fat32,
    });
    if !place.is_image() && !matches!(form, Form::Fat32 | Form::Exfat) {
        return Err("fat32 or exfat? The others are for images".into());
    }
    let (now, zone) = place.source.ctx.now(|w| (w.now(), w.zone())).await;
    Ok(New { form, label: form.label(name)?, serial: serial(place, name).await, now: zone.local(now) })
}

/// Does it, and says what there is now.
pub async fn alter(tell: &mut Tell<'_>, disk: &str, act: Act) -> Res<String> {
    let ctx = tell.ctx.clone();
    let place = Place::find(&ctx, disk).await?;
    let wrong = |why: String| format!("{}: {why}", place.name);
    if !place.locked.is_empty() {
        return Err(wrong(place.locked.clone()));
    }
    let (table, is_image) = (&place.table, place.is_image());
    if is_image && is_floppy(&place.name) {
        return Err(wrong("only hard disks are changed here. mkdisk -n makes an empty adf or d64".into()));
    }
    if table.sort == Sort::Rigid && !is_image {
        return Err(wrong("that is an Amiga's disk: only images of those are changed here".into()));
    }
    // Nothing is there that counts: a new table comes first.
    let whole = is_image && place.part.as_ref().is_none_or(|p| p.number == 0) && match &act {
        Act::Add { .. } => table.sort == Sort::Empty,
        Act::Format { .. } => table.sort == Sort::None || table.parts.is_empty(),
        _ => false,
    };
    if matches!(act, Act::Finish) {
        if !resize::is_cut(&place.source).await? {
            return Err(wrong("no change was cut off there".into()));
        }
    } else {
        // That of a disk without a table can have a name all the same.
        if !whole && !(matches!(act, Act::Name(_)) && table.sort != Sort::Empty && table.doubt.is_none()) {
            table.may_change().map_err(wrong)?;
        }
    }
    // The one that is meant: the only one needs no number.
    let part = match (&act, &place.part, &table.parts[..]) {
        (Act::Add { .. } | Act::Finish, None, _) => Part::default(),
        _ if whole => Part::default(),
        (Act::Add { .. } | Act::Finish, Some(_), _) => return Err(wrong("that is a partition, and a whole disk is meant here".into())),
        (_, Some(p), _) | (Act::Name(_) | Act::Resize(_), None, [p]) => p.clone(),
        (_, _, []) => return Err(wrong("there is no partition on it".into())),
        (_, _, all) => return Err(format!("{0}: which partition? {0}:{1} is the first one", place.name, all[0].number)),
    };
    if part.number > 4 && !matches!(act, Act::Name(_)) {
        return Err(wrong("one of the logical partitions: these can only be read here".into()));
    }
    let called = if part.number == 0 { place.word().into() } else { format!("{}:{}", place.word(), part.number) };
    let m = &place.source;
    let made = matches!(act, Act::Format { .. });
    // All that can be known before is looked at before anybody is asked.
    let (what, job) = match act {
        Act::Add { form, name, size, from } => {
            let amiga = form.map_or(place.is_amiga(), Form::is_amiga);
            let blank = if whole { Some(Table::blank(m, amiga, serial(&place, &name).await).map_err(wrong)?) } else { None };
            let table = blank.as_ref().unwrap_or(table);
            let gaps = table.gaps();
            let gap = match from {
                Some(from) => gaps.iter().find(|g| g.0 == from),
                None => gaps.iter().max_by_key(|g| g.1),
            };
            let (at, room) = *gap.ok_or_else(|| wrong("there is no free place on it".into()))?;
            let len = size.map_or(Ok(room), |s| blocks(table, &s, at, 0))?;
            if len > room {
                return Err(wrong(format!("the largest free place has {}", text::size(room * 512))));
            }
            if table.sort == Sort::Mbr && table.free().is_none() {
                return Err(wrong("its table has room for four partitions, and there are four".into()));
            }
            let new = new(&place, form, table, (at, len), &name).await.map_err(wrong)?;
            table.may_have(new.form).and_then(|()| new.fits(table, at, len)).map_err(wrong)?;
            let others = if whole { "Whatever else is on it is gone then." } else { "The others stay as they are." };
            (format!("A new partition of {} with {} goes where nothing is. {others}", text::size(len * 512), new.form.name()), Job::Add(blank.map(Box::new), (at, len), new))
        }
        Act::Format { form, name } if whole => {
            let blank = Table::blank(m, false, serial(&place, &name).await)?;
            if form.map_or(place.is_amiga(), Form::is_amiga) {
                // Without a table: so Flyback's Amiga starts from it, and every other emulator.
                let len = amiga::whole(m.blocks());
                let new = new(&place, form.or(Some(Form::Ofs)), &blank, (0, len), &name).await.map_err(wrong)?;
                amiga::fits(len).map_err(wrong)?;
                (format!("All of it is made new with {}: whatever is on it is gone then.", new.form.name()), Job::Whole(new))
            } else {
                let place_of = *blank.gaps().first().ok_or_else(|| wrong("it is too small".into()))?;
                let new = new(&place, form, &blank, place_of, &name).await.map_err(wrong)?;
                new.fits(&blank, place_of.0, place_of.1).map_err(wrong)?;
                (format!("All of it is made new, as one partition with {}: whatever is on it is gone then.", new.form.name()), Job::Add(Some(Box::new(blank)), place_of, new))
            }
        }
        Act::Format { form, name } => {
            let new = new(&place, form, table, (part.from, part.len), &name).await.map_err(wrong)?;
            table.may_have(new.form).and_then(|()| new.fits(table, part.from, part.len)).map_err(wrong)?;
            (format!("Partition {called} is made new with {}: all that is on it is gone then.", new.form.name()), Job::Format(new))
        }
        Act::Remove => {
            let more = if moved(table, part.number).is_empty() { "" } else { " An Amiga counts them one after the other: those behind it get other numbers." };
            (format!("Partition {called} goes away, with all that is on it.{more}"), Job::Remove)
        }
        Act::Name(name) => {
            let v = volume(m, part.from, part.len, false).await?;
            let form = match v.kind {
                "exFAT" => Form::Exfat,
                k if k.starts_with("FAT") => Form::Fat32,
                k if k.starts_with("Amiga ") && is_image => Form::Ofs,
                _ => return Err(wrong("its file system isn't known here: the name stays".into())),
            };
            let name = form.label(&name)?;
            (format!("{called} is called {name} then. All that is on it stays."), Job::Name(name))
        }
        Act::Resize(typed) => {
            let most = table.reach(&part);
            let len = typed.map_or(Ok(table.round(part.from, most)), |t| blocks(table, &t, part.from, part.len))?;
            if len > most {
                return Err(wrong(format!("behind it there is only room for {} in all", text::size(most * 512))));
            }
            let v = volume(m, part.from, part.len, true).await?;
            let Some(shape) = &v.shape else { return Err(wrong(format!("{}: only FAT32 and exFAT can be changed", if v.kind.is_empty() { "nothing known" } else { v.kind }))) };
            if len == part.len && shape.blocks() == len {
                return Err(wrong(format!("it has {} already", text::size(len * 512))));
            }
            let used = v.bytes.saturating_sub(v.free.unwrap_or(0));
            if len * 512 < used {
                return Err(wrong(format!("{} of it are in use", text::size(used))));
            }
            (format!("{called} goes from {} to {}, and all that is on it stays. A copy of what matters is wise all the same.", text::size(part.len * 512), text::size(len * 512)), Job::Resize(len))
        }
        Act::Finish => ("The change that was cut off is brought to its end.".into(), Job::Finish),
    };
    // What goes away is named, also what Flyback has no folder for.
    let what = match &job {
        Job::Format(_) | Job::Remove => format!("{what} {}", there(&Place { part: Some(part.clone()), ..Place::find(&ctx, disk).await? }).await),
        _ => what,
    };
    let was = there(&place).await;
    m.ask(what).await?;
    // While the question stood there somebody may have changed it, or plugged in another one. By its number: a disk that is taken has no folders.
    let now = Place::find(&ctx, if is_image { disk } else { &place.name }).await;
    let is_same = match &now {
        Ok(now) => place.is_still(now) && there(now).await == was,
        Err(_) => false,
    };
    if !is_same {
        m.give_back().await?;
        return Err(wrong("it isn't as it was when the question was asked. Nothing was changed".into()));
    }
    let done = go(tell, m, part.number, &part, &job).await;
    let back = m.give_back().await;
    done.map_err(wrong)?;
    back?;
    let said = match job {
        Job::Add(Some(_), _, new) if made => format!("{} is {} now, with {}", path::name(&called), new.label, new.form.name()),
        Job::Whole(new) => format!("{} is {} now, with {}", path::name(&called), new.label, new.form.name()),
        Job::Add(_, _, new) => format!("{} is there, with {}", new.label, new.form.name()),
        Job::Format(new) => format!("{called} is {} now, with {}", new.label, new.form.name()),
        Job::Remove => match moved(table, part.number) {
            moved if moved.is_empty() => format!("{called} is gone"),
            moved => format!("{called} is gone. The numbers behind it moved: {moved}"),
        },
        Job::Name(name) => format!("{called} is {name} now"),
        Job::Resize(len) => format!("{called} has {} now, and all is in order", text::size(len * 512)),
        Job::Finish => format!("{} is whole again", place.name),
    };
    Ok(said)
}

/// Whose numbers are others once this one is gone. Only an RDB has none of its own: it is a chain, and they are counted.
fn moved(table: &Table, gone: u32) -> String {
    let mut behind: Vec<&Part> = table.parts.iter().filter(|p| table.sort == Sort::Rigid && p.number > gone).collect();
    behind.sort_by_key(|p| p.number);
    let all: Vec<String> = behind.into_iter().map(|p| format!("{} ({}) is {} now", p.number, p.name, p.number - 1)).collect();
    all.join(", ")
}

enum Job {
    /// A new table before it, if there is none.
    Add(Option<Box<Table>>, (u64, u64), New),
    Whole(New),
    Format(New),
    Remove,
    Name(String),
    Resize(u64),
    Finish,
}

async fn go(tell: &mut Tell<'_>, m: &Source, number: u32, part: &Part, job: &Job) -> Res<()> {
    let mut step = |at: u64, all: u64| tell.step("Writing", at * 512, all * 512);
    match job {
        Job::Add(table, place, new) => {
            if let Some(table) = table {
                table.store(m).await?;
            }
            change::add(m, *place, new, &mut step).await.map(drop)
        }
        Job::Whole(new) => change::whole(m, new, &mut step).await,
        Job::Format(new) => change::format(m, number, new, &mut step).await,
        Job::Remove => change::remove(m, number).await,
        Job::Name(name) => change::name(m, part, name).await.map(drop),
        Job::Resize(len) => {
            resize::resize(m, number, *len, &mut step).await?;
            looks_right(m, number).await
        }
        Job::Finish => {
            let numbers: Vec<u32> = flyback_platter::Table::of(m).await?.parts.iter().filter(|p| p.kind == flyback_platter::table::CUT).map(|p| p.number).collect();
            resize::finish(m, &mut step).await?;
            for number in numbers {
                looks_right(m, number).await?;
            }
            Ok(())
        }
    }
}

/// Once more with other eyes: every folder, every chain.
async fn looks_right(m: &Source, number: u32) -> Res<()> {
    let table = flyback_platter::Table::of(m).await?;
    let part = table.find(number).ok_or("the partition isn't there any more")?;
    let v = volume(m, part.from, part.len, false).await?;
    let report = match &v.shape {
        Some(shape) => flyback_platter::check::check(m, part.from, shape, |_| ()).await?,
        None => return Err(format!("it can't be read any more: {}", v.why)),
    };
    if report.is_good() { Ok(()) } else { Err(format!("it was changed, and there are faults now: {}", report.faults.first().map_or("something is lost", |f| f))) }
}
