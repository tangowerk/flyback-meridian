//! What changes a partition. The shell asks a person twice before (`Favour::Takes`), and the disk is given back in the end, however that is.

use super::{copy::{Tell, size}, place::{Place, Source}};
use crate::{errand::{Favour, favour}, text, work::Res};
use alloc::{format, string::String, vec::Vec};
use flyback_platter::{Medium, Part, Sort, change, resize, table::ALIGN, volume::volume};
use flyback_storage::format::{Kind, Plan, label};
use flyback_zip::crc;

pub enum Act {
    Add { kind: Kind, name: String, size: Option<String>, from: Option<u64> },
    Format { kind: Kind, name: String },
    Remove,
    Name(String),
    /// `None`: as large as it can get.
    Resize(Option<String>),
    Finish,
}

/// `fat32`, as `format` has it.
pub fn kind(typed: Option<&str>) -> Res<Kind> {
    match typed.map(str::to_ascii_lowercase).as_deref() {
        None | Some("fat32" | "fat") => Ok(Kind::Fat32),
        Some("exfat") => Ok(Kind::Exfat),
        _ => Err("fat32 or exfat?".into()),
    }
}

/// So many blocks, in whole steps of 4 MB. `+2G` and `-2G` go from what there is.
fn blocks(typed: &str, now: u64) -> Res<u64> {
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
    if sign == 1 && len.is_some_and(|n| n / ALIGN * ALIGN <= now) {
        return Err(format!("{typed}: it goes in steps of 4M"));
    }
    len.map(|n| n / ALIGN * ALIGN).filter(|n| *n > 0).ok_or_else(|| format!("{typed}: that is more than there is"))
}

/// A number by which a new volume is known. Nobody has to guess it, it only has to be another one.
async fn serial(place: &Place, label: &str) -> u32 {
    let now = place.source.ctx.now(|w| w.now()).await;
    let words = format!("{now} {} {} {label}", place.device, place.source.blocks());
    !crc(!0, words.as_bytes())
}

async fn plan(place: &Place, kind: Kind, name: &str) -> Res<Plan> {
    Ok(Plan { kind, system: false, label: label(kind, name)?, serial: serial(place, name).await })
}

/// Does it, and says what there is now.
pub async fn alter(tell: &mut Tell<'_>, disk: &str, act: Act) -> Res<String> {
    let ctx = tell.ctx.clone();
    let place = Place::find(&ctx, disk).await?;
    let wrong = |why: String| format!("{}: {why}", place.name);
    if !place.locked.is_empty() {
        return Err(wrong(place.locked.clone()));
    }
    let table = &place.table;
    if matches!(act, Act::Finish) {
        if !resize::is_cut(&place.source).await? {
            return Err(wrong("no change was cut off there".into()));
        }
    } else {
        // That of a disk without a table can have a name all the same.
        if !(matches!(act, Act::Name(_)) && table.sort != Sort::Empty && table.doubt.is_none()) {
            table.may_change().map_err(wrong)?;
        }
    }
    // The one that is meant: the only one needs no number.
    let part = match (&act, &place.part, &table.parts[..]) {
        (Act::Add { .. } | Act::Finish, None, _) => Part::default(),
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
    // All that can be known before is looked at before anybody is asked.
    let (what, job) = match act {
        Act::Add { kind, name, size, from } => {
            let plan = plan(&place, kind, &name).await.map_err(wrong)?;
            let gaps = table.gaps();
            let gap = match from {
                Some(from) => gaps.iter().find(|g| g.0 == from),
                None => gaps.iter().max_by_key(|g| g.1),
            };
            let (at, room) = *gap.ok_or_else(|| wrong("there is no free place on it".into()))?;
            let len = size.map_or(Ok(room), |s| blocks(&s, 0))?;
            if len > room {
                return Err(wrong(format!("the largest free place has {}", text::size(room * 512))));
            }
            if table.free().is_none() {
                return Err(wrong("its table has room for four partitions, and there are four".into()));
            }
            flyback_storage::format::fresh(at as u32, len as u32, &plan).map_err(wrong)?;
            (format!("A new partition of {} with {} goes where nothing is, and the others stay as they are.", text::size(len * 512), kind.name()), Job::Add((at, len), plan))
        }
        Act::Format { kind, name } => {
            let plan = plan(&place, kind, &name).await.map_err(wrong)?;
            flyback_storage::format::fresh(part.from as u32, part.len as u32, &plan).map_err(wrong)?;
            (format!("Partition {called} is made new with {}: all that is on it is gone then.", kind.name()), Job::Format(plan))
        }
        Act::Remove => (format!("Partition {called} goes away, with all that is on it."), Job::Remove),
        Act::Name(name) => {
            let v = volume(m, part.from, part.len, false).await?;
            let kind = match v.kind {
                "exFAT" => Kind::Exfat,
                k if k.starts_with("FAT") => Kind::Fat32,
                _ => return Err(wrong("it has no FAT and no exFAT: the name stays".into())),
            };
            let name = label(kind, &name)?;
            (format!("{called} is called {name} then. All that is on it stays."), Job::Name(name))
        }
        Act::Resize(typed) => {
            let most = table.reach(&part);
            let len = typed.map_or(Ok(most / ALIGN * ALIGN), |t| blocks(&t, part.len))?;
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
    favour(&ctx, Favour::Takes(place.number(), what)).await?;
    let done = go(tell, m, part.number, &part, &job).await;
    let back = m.give_back().await;
    done.map_err(wrong)?;
    back?;
    let said = match job {
        Job::Add(_, plan) => format!("{} is there, with {}", plan.label, plan.kind.name()),
        Job::Format(plan) => format!("{called} is {} now, with {}", plan.label, plan.kind.name()),
        Job::Remove => format!("{called} is gone"),
        Job::Name(name) => format!("{called} is {name} now"),
        Job::Resize(len) => format!("{called} has {} now, and all is in order", text::size(len * 512)),
        Job::Finish => format!("{} is whole again", place.name),
    };
    Ok(said)
}

enum Job {
    Add((u64, u64), Plan),
    Format(Plan),
    Remove,
    Name(String),
    Resize(u64),
    Finish,
}

async fn go(tell: &mut Tell<'_>, m: &Source, number: u32, part: &Part, job: &Job) -> Res<()> {
    let mut step = |at: u64, all: u64| tell.step("Writing", at * 512, all * 512);
    match job {
        Job::Add(place, plan) => change::add(m, *place, plan, &mut step).await.map(drop),
        Job::Format(plan) => change::format(m, number, plan, &mut step).await,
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
