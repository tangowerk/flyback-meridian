//! `unzip`: files out of a .zip. Both are read and written in pieces, so that they may be larger than the memory.

use crate::{
    commands::{Done, May, may_replace, none, piece, say, say_all},
    fit, path,
    safe::Pen,
    streams::Input,
    text,
    work::{Ctx, Found, Out, Res, pause, says},
};
use alloc::{collections::BTreeSet, format, string::String, vec::Vec};
use flyback_home::{Fault, Ink};
use flyback_zip::{self as zip, Entry, Look, Stream};

/// Of the .zip, at once.
const PIECE: usize = 64 << 10;
/// Steps in one turn of the main loop: some hundred microseconds.
const AT_ONCE: usize = 4;
/// So many bytes until it tells how far it is.
const TELL: u64 = 1 << 20;

pub struct Wanted {
    /// Only these, all if there are none: whole names, the last part of one, a folder, or a pattern.
    pub names: Vec<String>,
    /// Else where the person is.
    pub to: String,
    /// Replaces whatever is there.
    pub sure: bool,
    pub part: Option<Part>,
}

/// What somebody has marked in an archive: these files and folders, by their exact names, without the folder that they are in.
pub struct Part {
    pub base: String,
    pub names: BTreeSet<String>,
}

impl Part {
    /// Where this one goes, if it is one of them.
    pub fn takes<'a>(&self, name: &'a str) -> Option<&'a str> {
        let is_one = self.names.contains(name) || name.match_indices('/').any(|(i, _)| self.names.contains(&name[..i]));
        name.strip_prefix(&*self.base).filter(|_| is_one)
    }
}

/// All files in it.
pub async fn look(ctx: &Ctx, file: &Found) -> Res<Vec<Entry>> {
    let mut look = Look::new(file.entry.size);
    loop {
        let (at, rest) = look.rest();
        let len = rest.len().min(PIECE);
        if len > 0 {
            let data = ctx.read(&file.path, at, len).await?;
            if data.is_empty() {
                return Err(wrong(&file.path, zip::Fault::Damaged));
            }
            look.rest().1[..data.len()].copy_from_slice(&data);
            look.add(data.len());
            continue;
        }
        if let Some(all) = look.poll().map_err(|why| wrong(&file.path, why))? {
            return Ok(all);
        }
        pause().await;
    }
}

fn wrong(path: &str, why: zip::Fault) -> String {
    format!("{}: {why}", path::shown(path))
}

pub fn is_meant(name: &str, by: &str) -> bool {
    let by = by.trim_matches('/');
    path::fits(by, name) || path::fits(by, path::name(name)) || name.split_at_checked(by.len()).is_some_and(|(folder, rest)| rest.starts_with('/') && path::same(folder, by))
}

/// Those that are wanted. Each name has to mean one at least.
fn chosen(all: Vec<Entry>, names: &[String]) -> Res<Vec<Entry>> {
    if let Some(name) = names.iter().find(|n| !all.iter().any(|e| is_meant(&e.name, n))) {
        return Err(format!("unzip: {name} isn't in it. -l lists what is"));
    }
    Ok(all.into_iter().filter(|e| names.is_empty() || names.iter().any(|n| is_meant(&e.name, n))).collect())
}

fn sum(all: &[Entry]) -> u64 {
    all.iter().map(|e| e.size as u64).sum()
}

pub async fn list(ctx: &Ctx, file: &Found, names: Vec<String>) -> Res<Input> {
    let all = chosen(look(ctx, file).await?, &names)?;
    let most = ctx.width().map_or(usize::MAX, |room| room.saturating_sub(8).max(8));
    let mut lines: Vec<String> = all.iter().map(|e| format!("{:>6}  {}", text::size(e.size as u64), fit::middle(&e.name, most))).collect();
    lines.push(format!("{:>6}  {}", text::size(sum(&all)), text::count(all.len(), "file")));
    Ok(say_all(lines))
}

pub async fn unzip(ctx: &Ctx, file: &Found, wanted: Wanted) -> Res<Input> {
    let mut all = chosen(look(ctx, file).await?, &wanted.names)?;
    let goes = |e: &Entry| wanted.part.as_ref().map_or(Some(e.name.clone()), |p| p.takes(&e.name).map(String::from));
    all.retain(|e| goes(e).is_some());
    // The folder may still have to be made: then what it will lie in.
    let mut there = wanted.to.clone();
    while ctx.look(&there).await?.is_none() {
        there = path::parent(&there).into();
    }
    let p = there.clone();
    let free = ctx.world(move |w| w.room(&p)).await.map_err(|f| says(&there, &f))?.free;
    if free < sum(&all) {
        return Err(format!("{}: needs {}, there is room for {}", path::shown(&wanted.to), text::size(sum(&all)), text::size(free)));
    }
    let mut done = Done { all: wanted.sure || ctx.sure, ..Done::default() };
    let mut folder = String::new();
    for e in &all {
        let to = path::join(&wanted.to, &goes(e).unwrap_or_default());
        if let Err(why) = one(ctx, file, e, to, &mut folder, all.len() > 1, &mut done).await {
            if done.files > 0 {
                ctx.out(Out::Lines([text::line(Ink::Normal, format!("{} done, then:", text::count(done.files, "file")))].into()));
            }
            return Err(why);
        }
    }
    // Whoever reads that it is done may pull the stick out.
    if done.files > 0 {
        ctx.settle(&wanted.to).await?;
    }
    Ok(if ctx.sure { none() } else { say(format!("{}, {}", text::count(done.files, "file"), text::size(done.bytes))) })
}

/// Makes the folder, and all on the way to it. `made`: this one is known to be there.
pub async fn way(ctx: &Ctx, folder: &str, made: &mut String) -> Res<()> {
    if folder == made {
        return Ok(());
    }
    for (i, _) in folder.match_indices('/').skip(1).chain([(folder.len(), "")]) {
        let part = &folder[..i];
        match ctx.look(part).await? {
            Some(f) if f.is_folder() => (),
            Some(_) => return Err(says(part, &Fault::NotAFolder)),
            None => ctx.make_folder(part).await.map_err(|f| says(part, &f))?,
        }
    }
    *made = folder.into();
    Ok(())
}

async fn one(ctx: &Ctx, file: &Found, e: &Entry, to: String, made: &mut String, several: bool, done: &mut Done) -> Res<()> {
    if path::same(&to, &file.path) {
        return Err(format!("{}: is the .zip itself", path::shown(&to)));
    }
    way(ctx, path::parent(&to), made).await?;
    let (to, over) = match may_replace(ctx, &to, several, done).await? {
        May::Keep => return Ok(()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    {
        let progress = &mut ctx.port.borrow_mut().progress;
        (progress.name, progress.files, progress.size) = (path::name(&e.name).into(), done.files, 0);
    }
    let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
    let mut result = pour(ctx, file, e, &mut pen, &mut done.bytes, &mut done.told).await;
    if result.is_ok() {
        result = pen.finish().await;
    }
    match result {
        Ok(()) => done.files += 1,
        Err(_) => pen.give_up().await,
    }
    result
}

/// All that is in this one, unpacked. `bytes` counts it, and `told` is how much a person has heard of.
pub async fn pour(ctx: &Ctx, file: &Found, e: &Entry, pen: &mut Pen, bytes: &mut u64, told: &mut u64) -> Res<()> {
    let why = |why| format!("{}: {}: {why}", path::shown(&file.path), e.name);
    let mut stream = Stream::new(e).map_err(why)?;
    // What is there of the .zip, from `at` on.
    let (mut data, mut at) = (Vec::new(), 0);
    let mut steps = 0;
    loop {
        let wants = stream.wants();
        if wants.start < at || wants.end > at + data.len() as u64 {
            // The rest of the last piece is the beginning of the next one.
            let from = wants.start.checked_sub(at).map_or(data.len(), |n| data.len().min(n as usize));
            data.drain(..from);
            at = wants.start;
            let more = ctx.read(&file.path, at + data.len() as u64, PIECE).await?;
            if more.is_empty() {
                return Err(why(zip::Fault::Damaged));
            }
            data.extend(more);
            continue;
        }
        let Some(more) = stream.step(&data, at).map_err(why)? else { return Ok(()) };
        pen.add(more).await?;
        *bytes += more.len() as u64;
        ctx.port.borrow_mut().progress.bytes = *bytes;
        if *bytes >= *told + TELL {
            *told = *bytes;
            ctx.status(format!("{}  {}", path::name(&e.name), text::size(*bytes)));
        }
        steps += 1;
        if steps % AT_ONCE == 0 {
            pause().await;
        }
    }
}
