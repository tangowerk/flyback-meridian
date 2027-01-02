//! `part copy`: a disk or a partition into a file, back, or to another one.
//!
//! The file is a plain image, as `dd` makes one and every PC writes back, packed with gzip if its name ends like that. Of FAT and exFAT only what is used is
//! read; the rest is zeros there. What was written is read again, and compared with the disk it came from, which is read again for that, too.
//!
//! A packed one says in its head how long the whole is, as an empty piece before all others: so nobody takes the first files of several for all of it.
//!
//! A disk that is written has no valid first block until all else is there and compared: if that is stopped there is an empty disk, and no half one.

use super::place::{Place, Source};
use crate::{
    board::Board,
    commands::{Done, May, answer, may_replace},
    errand::{Favour, favour, stem},
    path,
    safe::{self, Pen},
    text,
    work::{Ctx, Found, Res, pause},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use core::cell::Cell;
use flyback_home::Kind;
use flyback_platter::{Areas, BLOCK, MOST, Medium, Part, Shape, Sort, Table, table, volume::volume};
use flyback_zip::{gzip::{Gunzip, Gzip, Next}};

/// A run of zeros from so many bytes on is packed once, and that is used each time.
const RUN: u64 = 16 << 20;
/// Bytes of a file that are read at once.
const PIECE: usize = 128 << 10;
/// No file on a FAT disk is larger.
const LARGEST_FAT: u64 = u32::MAX as u64;
/// Files that one image may be in.
const MOST_FILES: u64 = 200;
/// The remark at the beginning of a packed one, and behind it the bytes of what is in it.
const REMARK: &str = "part of Flyback, bytes: ";
/// Several files that aren't packed have no head: the same words are in a file of their own beside them, behind all others for whoever joins them with a pattern.
const SIZE: &str = ".size";
/// More isn't in there.
const LONGEST_SIZE: u64 = 64;
pub const STOPPED: &str = "stopped";

/// Tells a person how far it is, and hears whether they still want it.
pub struct Tell<'a> {
    pub ctx: &'a Ctx,
    pub board: Option<&'a mut Board>,
    told: u64,
}

impl<'a> Tell<'a> {
    pub fn new(ctx: &'a Ctx, board: Option<&'a mut Board>) -> Self {
        // Escape ends it in good order. The program with the whole screen has the keys itself.
        if board.is_none() {
            ctx.port.borrow_mut().escape = Some(false);
        }
        Self { ctx, board, told: u64::MAX }
    }

    /// Only tells it: that is to go on to its end.
    pub fn step(&mut self, what: &str, at: u64, all: u64) {
        self.say(at, || format!("{what}  {} of {}", text::size(at), text::size(all)));
    }

    fn say(&mut self, at: u64, words: impl FnOnce() -> String) {
        let now = at >> 22;
        if self.told == now {
            return;
        }
        self.told = now;
        match &mut self.board {
            Some(board) => {
                board.note(&words());
                board.show();
            }
            None => self.ctx.status(words()),
        }
    }

    pub async fn far(&mut self, what: &str, at: u64, all: u64) -> Res<()> {
        self.say(at, || format!("{what}  {} of {}. Esc stops", text::size(at), text::size(all)));
        let stops = match &mut self.board {
            Some(board) => board.is_stopped(),
            None => self.ctx.port.borrow().escape == Some(true),
        };
        if stops {
            return Err(STOPPED.into());
        }
        pause().await;
        Ok(())
    }
}

impl Drop for Tell<'_> {
    fn drop(&mut self) {
        if self.board.is_none() {
            self.ctx.port.borrow_mut().escape = None;
        }
    }
}

/// `4G`, `650M`.
pub fn size(typed: &str) -> Option<u64> {
    let (digits, unit) = match typed.char_indices().last()? {
        (i, 'k' | 'K') => (&typed[..i], 1 << 10),
        (i, 'm' | 'M') => (&typed[..i], 1 << 20),
        (i, 'g' | 'G') => (&typed[..i], 1 << 30),
        _ => (typed, 1),
    };
    text::number(digits)?.checked_mul(unit)
}

/// What comes next.
enum Some_ {
    Data(Vec<u8>),
    /// So many bytes that are zeros, or that nobody has written to.
    Zeros(u64),
}

fn said(remark: &[u8]) -> Option<u64> {
    text::number(core::str::from_utf8(remark).ok()?.strip_prefix(REMARK)?)
}

/// What the file beside several says. `Some(None)`: it is there, and isn't Flyback's.
async fn beside(ctx: &Ctx, name: &str) -> Res<Option<Option<u64>>> {
    let path = format!("{name}{SIZE}");
    let Some(f) = ctx.look(&path).await? else { return Ok(None) };
    if f.is_folder() || f.entry.size > LONGEST_SIZE {
        return Ok(Some(None));
    }
    let data = ctx.read(&f.path, 0, LONGEST_SIZE as usize).await?;
    Ok(Some(said(data.trim_ascii_end())))
}

enum From {
    Disk { source: Source, areas: Areas, at: u64 },
    Files { files: Vec<Found>, n: usize, at: u64, gunzip: Option<Gunzip>, more: Vec<u8>, over: bool },
}

impl From {
    fn files(files: Vec<Found>, packed: bool) -> Self {
        From::Files { files, n: 0, at: 0, gunzip: packed.then(Gunzip::strict), more: Vec::new(), over: false }
    }

    /// So many bytes it says that the whole has.
    fn said(&self) -> Option<u64> {
        let From::Files { gunzip: Some(gunzip), .. } = self else { return None };
        said(gunzip.remark())
    }

    /// `None`: that was all. Whole blocks, but for the end of a file.
    async fn next(&mut self, ctx: &Ctx) -> Res<Option<Some_>> {
        match self {
            From::Disk { source, areas, at } => {
                let end = areas.from + areas.len;
                let (is_used, n) = areas.next(*at, if *at < end { 1 << 16 } else { 0 });
                if n == 0 {
                    return Ok(None);
                }
                if !is_used {
                    *at += n;
                    return Ok(Some(Some_::Zeros(n * BLOCK as u64)));
                }
                let n = n.min(MOST as u64);
                let data = source.read(*at, n as u32).await?;
                *at += n;
                Ok(Some(Some_::Data(data)))
            }
            From::Files { files, n, at, gunzip, more, over } => {
                while more.len() < PIECE && !*over {
                    let Some(packed) = gunzip else {
                        match piece(ctx, files, n, at).await? {
                            Some(some) => more.extend(some),
                            None => *over = true,
                        }
                        continue;
                    };
                    match packed.step().map_err(|why| format!("{}: {why}", path::shown(&files[0].path)))? {
                        Next::Some(some) => more.extend_from_slice(some),
                        Next::Over => *over = true,
                        Next::More => match piece(ctx, files, n, at).await? {
                            Some(some) => packed.add(&some),
                            None => packed.end(),
                        },
                    }
                }
                let n = if *over { more.len() } else { more.len() / BLOCK * BLOCK }.min(MOST as usize * BLOCK);
                Ok((n > 0).then(|| Some_::Data(more.drain(..n).collect())))
            }
        }
    }
}

/// The next of several files that are one.
async fn piece(ctx: &Ctx, files: &[Found], n: &mut usize, at: &mut u64) -> Res<Option<Vec<u8>>> {
    while let Some(f) = files.get(*n) {
        let some = if *at < f.entry.size { ctx.read(&f.path, *at, PIECE).await? } else { Vec::new() };
        if !some.is_empty() {
            *at += some.len() as u64;
            return Ok(Some(some));
        }
        if *at < f.entry.size {
            return Err(format!("{} ends too early", path::shown(&f.path)));
        }
        (*n, *at) = (*n + 1, 0);
    }
    Ok(None)
}

/// Files that are written, each up to its size. None has its name before all are there and right.
struct Files<'a> {
    ctx: &'a Ctx,
    to: String,
    each: Option<u64>,
    pens: Vec<Pen>,
    /// The one that tells how long all of them are.
    size: Option<Pen>,
    /// Bytes in the last one, and in all.
    at: u64,
    all: u64,
}

impl Files<'_> {
    fn name(&self, i: usize) -> String {
        if self.each.is_some() { format!("{}.{:03}", self.to, i + 1) } else { self.to.clone() }
    }

    async fn add(&mut self, mut data: &[u8]) -> Res<()> {
        self.all += data.len() as u64;
        while !data.is_empty() {
            if self.pens.is_empty() || self.each == Some(self.at) {
                if self.pens.len() as u64 == MOST_FILES {
                    return Err(format!("that would be more than {MOST_FILES} files: make them larger with -b"));
                }
                // Also where nothing is yet: half a file must not look like a whole one when the power goes.
                self.pens.push(Pen::on(self.ctx, &self.name(self.pens.len()), true, PIECE).await);
                self.at = 0;
            }
            let n = self.each.map_or(data.len(), |each| data.len().min((each - self.at) as usize));
            let Some(pen) = self.pens.last_mut() else { return Ok(()) };
            pen.add(&data[..n]).await?;
            self.at += n as u64;
            data = &data[n..];
        }
        Ok(())
    }

    async fn give_up(&mut self) {
        for pen in self.pens.iter_mut().chain(&mut self.size) {
            pen.give_up().await;
        }
    }

    /// As they are on that disk now, and not in somebody's memory.
    async fn closed(&mut self) -> Res<Vec<Found>> {
        let mut files = Vec::new();
        for pen in &mut self.pens {
            let path = String::from(pen.close().await?);
            self.ctx.settle(&path).await?;
            files.push(self.ctx.look(&path).await?.ok_or_else(|| format!("{} isn't there any more", path::shown(&path)))?);
        }
        if let Some(f) = files.first() {
            let path = f.path.clone();
            self.ctx.world(move |w| w.doubt(&path)).await.map_err(|why| format!("{}: {why}", path::shown(&self.to)))?;
        }
        Ok(files)
    }

    /// All get their names. `old`: files of several that are there from before. The first one goes before all others and comes last, so that nobody finds some of the
    /// old and some of the new ones together and takes them for a whole.
    async fn finish(&mut self, old: &[(u32, String)]) -> Res<()> {
        if let Some((_, first)) = old.iter().find(|o| o.0 == 1) {
            self.ctx.remove(first).await?;
        }
        for pen in self.size.iter_mut().chain(self.pens.iter_mut().skip(1)) {
            pen.finish().await?;
        }
        for (_, path) in old.iter().filter(|o| o.0 as usize > self.pens.len()) {
            self.ctx.remove(path).await?;
        }
        if let Some(pen) = self.pens.first_mut() {
            pen.finish().await?;
        }
        Ok(())
    }
}

/// The files of several that are one, with their numbers: `name.001` and so on, also if some are missing.
async fn pieces(ctx: &Ctx, name: &str) -> Res<Vec<(u32, String)>> {
    let folder = path::parent(name);
    let mut all: Vec<(u32, String)> = ctx.list(folder).await?.into_iter().filter(|e| e.kind != Kind::Folder).filter_map(|e| {
        let n = e.name.rsplit_once('.')?.1.parse().ok().filter(|n| *n > 0)?;
        path::same(stem(&e.name)?, path::name(name)).then(|| (n, path::join(folder, &e.name)))
    }).collect();
    all.sort();
    Ok(all)
}

/// Whether the file is what is on the disk now: both are read again, to their ends.
async fn compare(tell: &mut Tell<'_>, mut file: From, disk: &mut From, all: u64) -> Res<bool> {
    let ctx = tell.ctx.clone();
    let (mut have, mut used, mut at) = (Vec::new(), 0, 0);
    while let Some(some) = disk.next(&ctx).await? {
        let (data, mut left) = match some {
            Some_::Data(data) => {
                let n = data.len() as u64;
                (Some(data), n)
            }
            Some_::Zeros(n) => (None, n),
        };
        while left > 0 {
            if used == have.len() {
                let Some(Some_::Data(more)) = file.next(&ctx).await? else { return Ok(false) };
                (have, used) = (more, 0);
            }
            let n = left.min((have.len() - used) as u64) as usize;
            let some = &have[used..used + n];
            let is_same = data.as_ref().map_or_else(|| some.iter().all(|b| *b == 0), |d| d[d.len() - left as usize..][..n] == *some);
            if !is_same {
                return Ok(false);
            }
            (used, left, at) = (used + n, left - n as u64, at + n as u64);
            tell.far("Comparing", at, all).await?;
        }
    }
    Ok(used == have.len() && file.next(&ctx).await?.is_none())
}

/// What isn't in a copy, as a part of a sentence.
fn left_out(areas: &Areas) -> String {
    match areas.apart {
        _ if areas.used() == areas.len => String::new(),
        0 => ". What is free was left out, -a copies that, too".into(),
        apart => format!(". What is free was left out, and {} that no partition has: -a copies that, too", text::size(apart * BLOCK as u64)),
    }
}

/// What lies where a copy goes, for the question before.
pub async fn there(place: &Place) -> String {
    const MOST_TOLD: usize = 6;
    let one = place.part.as_ref().filter(|p| p.number > 0);
    let mut all = Vec::new();
    for p in place.table.parts.iter().filter(|p| one.is_none_or(|o| o.number == p.number)) {
        if all.len() == MOST_TOLD {
            all.push("more".into());
            break;
        }
        let v = volume(&place.source, p.from, p.len, false).await.unwrap_or_default();
        let kind = [v.kind, table::kind(p.kind), "something unknown"].into_iter().find(|k| !k.is_empty()).unwrap_or_default();
        all.push(format!("{kind}{}{} ({})", if v.label.is_empty() { "" } else { " " }, v.label, text::size(p.len * 512)));
    }
    match (all.is_empty(), place.table.sort) {
        (false, _) => format!("On it now: {}.", all.join(", ")),
        (true, Sort::Empty) => "What is on it isn't known here, or nothing.".into(),
        _ => "No partition is on it.".into(),
    }
}

/// A partition of which a change was cut off is only a note about that.
fn is_whole(place: &Place) -> Res<()> {
    match &place.part {
        Some(p) if p.number > 0 && p.kind == table::CUT => Err(format!("{}: a change was cut off there. part finish {} brings it to its end, then it can be copied", place.name, place.word())),
        _ => Ok(()),
    }
}

/// So large is one file on the disk with this path, at most, and what is free there. `None`: nobody knows.
async fn largest(ctx: &Ctx, to: &str) -> Option<(u64, Option<u64>)> {
    for d in ctx.now(|w| w.platters()).await {
        if let Some((_, from)) = d.volumes.iter().find(|v| holds(&v.0, d.number, to)) {
            let source = Source::disk(ctx, &d);
            let table = Table::of(&source).await.ok()?;
            // The card's own volume says 0: it is the first one.
            let part = table.parts.iter().find(|p| p.from == *from || *from == 0)?;
            let volume = volume(&source, part.from, part.len, false).await.ok()?;
            return Some((if matches!(volume.shape, Some(Shape::Fat(_))) { LARGEST_FAT } else { u64::MAX }, volume.free));
        }
    }
    None
}

/// Whether this file lies on this volume of this disk. Empty: where the folders in / are.
fn holds(volume: &str, number: u32, file: &str) -> bool {
    let first = |folder: &str| path::inside(file, folder).map(|rest| rest.split('/').next().unwrap_or_default().to_string());
    match first("/usb") {
        Some(name) => !volume.is_empty() && path::same(volume, &name),
        None if first("/card").is_some() => number == 0,
        None => volume.is_empty() && !safe::is_far(file) && first("/tmp").is_none(),
    }
}

/// Whether this file lies on the disk.
fn is_on(place: &Place, file: &str) -> bool {
    !place.is_image() && place.volumes.iter().any(|v| holds(&v.0, place.number(), file))
}

pub fn is_packed(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let whole = name.rsplit_once('.').filter(|(_, n)| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit())).map_or(name.as_str(), |p| p.0);
    whole.ends_with(".gz")
}

pub struct How {
    /// Also what nobody uses.
    pub all: bool,
    /// Bytes of each file.
    pub each: Option<u64>,
    pub sure: bool,
}

/// What a line says when it is done.
pub async fn copy(tell: &mut Tell<'_>, from: &str, to: &str, how: How) -> Res<String> {
    let ctx = tell.ctx.clone();
    if Place::is_disk(&ctx, to).await {
        if how.each.is_some() {
            return Err("-b is for files".into());
        }
        return onto(tell, from, to, how).await;
    }
    let place = match Place::find(&ctx, from).await {
        Ok(place) if !place.is_image() => place,
        Ok(_) => return Err(format!("{to}: there is no such disk. To copy a file to a file there is cp")),
        Err(why) => return Err(why),
    };
    into(tell, place, &ctx.whole(to), how).await
}

async fn into(tell: &mut Tell<'_>, place: Place, to: &str, how: How) -> Res<String> {
    let ctx = tell.ctx.clone();
    let wrong = |why: &str| format!("{}: {why}", path::shown(to));
    if is_on(&place, to) {
        return Err(wrong("that is on the disk that is to be copied. Another disk or the network has room for it"));
    }
    if ctx.look(to).await?.is_some_and(|f| f.is_folder()) {
        return Err(wrong("that is a folder: a file needs a name, like holiday.img.gz"));
    }
    is_whole(&place)?;
    let folder = path::parent(to);
    if folder != "/" && ctx.look(folder).await?.is_none_or(|f| !f.is_folder()) {
        return Err(format!("{}: there is no such folder", path::shown(folder)));
    }
    let areas = place.areas(how.all).await?;
    let (all, used, packed) = (areas.len * BLOCK as u64, areas.used() * BLOCK as u64, is_packed(to));
    // Packed it is smaller, but nobody knows by how much.
    let most = if packed { used + used / 100 + all / 1000 } else { all };
    if let Some((largest, free)) = largest(&ctx, to).await {
        if how.each.is_none() && most > largest {
            return Err(wrong(&format!("FAT takes files of up to 4G, and this one {} {}. -b 2G makes several files, or take a disk with exFAT", if packed { "may become" } else { "has" }, text::size(most))));
        }
        if how.each.is_some_and(|each| each > largest) {
            return Err(wrong("FAT takes files of less than 4G: -b 2G"));
        }
        if !packed && free.is_some_and(|free| free < all) {
            return Err(wrong(&format!("there is no room for {}. With .gz at the end of its name it gets smaller", text::size(all))));
        }
    }
    if !packed && how.each.is_some_and(|each| all.div_ceil(each) > MOST_FILES) {
        return Err(wrong(&format!("that would be more than {MOST_FILES} files: make them larger with -b")));
    }
    let has_size = how.each.is_some() && !packed;
    if has_size && beside(&ctx, to).await? == Some(None) {
        return Err(format!("{}{SIZE} is something else, and how long the copy is goes there: take another name", path::shown(to)));
    }
    // Asked once, and before anything is read.
    let old = if how.each.is_some() { pieces(&ctx, to).await? } else { Vec::new() };
    let keeps = match &old[..] {
        [] if how.each.is_some() => false,
        [] => matches!(may_replace(&ctx, to, false, &mut Done { all: how.sure, ..Done::default() }).await?, May::Keep),
        _ if how.sure => false,
        [(_, first), ..] => {
            let n = old.len();
            let words = format!("{}{} there already. Replace {}?", path::shown(first), if n > 1 { format!(" and {} more of it are", n - 1) } else { " is".into() }, if n > 1 { "them" } else { "it" });
            answer(&ctx, &mut None, words, &["Replace", "Keep"]).await? != 0
        }
    };
    if keeps {
        return Err("nothing was copied".into());
    }
    let left = left_out(&areas);
    let mut files = Files { ctx: &ctx, to: to.into(), each: how.each, pens: Vec::new(), size: None, at: 0, all: 0 };
    if has_size {
        files.size = Some(Pen::on(&ctx, &format!("{to}{SIZE}"), true, PIECE).await);
    }
    let done = write(tell, &place, areas, &mut files, &old, packed, how.all).await;
    if let Err(why) = done {
        files.give_up().await;
        return Err(why);
    }
    let n = files.pens.len();
    let names = if n > 1 { format!("{}.001 to .{n:03}", path::shown(to)) } else { path::shown(&files.name(0)) };
    Ok(format!("{} is in {names}: {} of {}, {} as a file, compared{left}", place.name, text::size(used), text::size(all), text::size(files.all)))
}

async fn write(tell: &mut Tell<'_>, place: &Place, areas: Areas, files: &mut Files<'_>, old: &[(u32, String)], packed: bool, whole: bool) -> Res<()> {
    let ctx = tell.ctx.clone();
    let (start, len, all) = (areas.from, areas.len * BLOCK as u64, areas.used() * BLOCK as u64);
    let mut from = From::Disk { source: place.source.clone(), at: start, areas };
    if packed {
        files.add(&Gzip::with_remark(&format!("{REMARK}{len}")).finish()).await?;
    }
    let (mut gzip, mut done, mut zeros, mut run) = (None::<Gzip>, 0, 0, Vec::new());
    loop {
        let some = from.next(&ctx).await?;
        if let Some(Some_::Zeros(n)) = some {
            zeros += n;
            continue;
        }
        if packed && zeros >= RUN {
            // A piece of its own, as gzip allows. All of these are the same.
            if let Some(gzip) = gzip.take() {
                files.add(&gzip.finish()).await?;
            }
            if run.is_empty() {
                let mut one = Gzip::new("", 0);
                for _ in 0..RUN / PIECE as u64 {
                    run.extend(one.add(&vec![0; PIECE]));
                    pause().await;
                }
                run.extend(one.finish());
            }
            while zeros >= RUN {
                files.add(&run).await?;
                zeros -= RUN;
                tell.far("Copying", done, all).await?;
            }
        }
        while zeros > 0 {
            let n = zeros.min(PIECE as u64);
            let some = vec![0; n as usize];
            files.add(&if packed { gzip.get_or_insert_with(|| Gzip::new("", 0)).add(&some) } else { some }).await?;
            zeros -= n;
            tell.far("Copying", done, all).await?;
        }
        let Some(Some_::Data(data)) = some else { break };
        done += data.len() as u64;
        files.add(&if packed { gzip.get_or_insert_with(|| Gzip::new("", 0)).add(&data) } else { data }).await?;
        tell.far("Copying", done, all).await?;
    }
    if let Some(gzip) = gzip {
        files.add(&gzip.finish()).await?;
    }
    // Somebody may have written there meanwhile: then it is from two moments.
    let From::Disk { areas, .. } = from else { return Ok(()) };
    let meanwhile = || format!("{}: files were written there meanwhile, so the copy doesn't fit together. Nothing of it was kept. An open game saves every minute: end it first", place.name);
    if !place.areas(whole).await?.is_same(&areas) {
        return Err(meanwhile());
    }
    if let Some(pen) = &mut files.size {
        pen.add(format!("{REMARK}{len}\n").as_bytes()).await?;
    }
    let there = files.closed().await?;
    let mut from = From::Disk { source: place.source.clone(), at: start, areas };
    let is_right = compare(tell, From::files(there, packed), &mut from, len).await?;
    let From::Disk { areas, .. } = from else { return Ok(()) };
    if !place.areas(whole).await?.is_same(&areas) {
        return Err(meanwhile());
    }
    if !is_right {
        return Err(format!("{} isn't what is on {}: something wrote there meanwhile, or one of the two disks or a plug has a fault. Nothing of it was kept", path::shown(&files.to), place.name));
    }
    files.finish(old).await.map_err(|why| format!("{why}. Not all of it has its name: don't rely on this copy"))
}

/// What is to be written to a disk.
struct Load {
    /// For a question.
    name: String,
    bytes: u64,
    /// `None`: a whole disk. Else which kind of partition that is.
    kind: Option<u8>,
    /// What a person should know before.
    odd: String,
    from: What,
}

enum What {
    Disk(Box<Place>, bool),
    Files(Vec<Found>, bool),
}

impl What {
    async fn begin(&self) -> Res<From> {
        Ok(match self {
            What::Disk(place, all) => {
                let areas = place.areas(*all).await?;
                From::Disk { source: place.source.clone(), at: areas.from, areas }
            }
            What::Files(files, packed) => From::files(files.clone(), *packed),
        })
    }
}

/// `name.001` and what follows it, or only that one. Not one is missing in the middle, as far as their names and sizes tell.
async fn parts(ctx: &Ctx, typed: &str) -> Res<Vec<Found>> {
    let typed_whole = ctx.whole(typed);
    let found = ctx.look(&typed_whole).await?;
    if found.as_ref().is_some_and(|f| f.is_folder()) {
        return Err(format!("{typed}: that is a folder, and no image of a disk"));
    }
    let name = match &found {
        Some(f) => match stem(&f.path) {
            Some(name) => String::from(name),
            None if ctx.look(&format!("{typed_whole}.001")).await?.is_some() => return Err(format!("{typed} and {typed}.001 are both there, two copies: name the one that you mean, with .001 or after the other one has gone elsewhere")),
            None => return Ok(Vec::from_iter(found)),
        },
        None => typed_whole.clone(),
    };
    let none = || format!("{typed}: there is no such disk, and no file. part alone shows what there is");
    if found.is_none() && ctx.look(path::parent(&name)).await?.is_none_or(|f| !f.is_folder()) {
        return Err(none());
    }
    let all = pieces(ctx, &name).await?;
    if all.is_empty() {
        return Err(none());
    }
    if let Some(n) = (1..).zip(&all).find(|(n, p)| *n != p.0).map(|p| p.0) {
        return Err(format!("{}.{n:03} is missing, and nothing is right without it", path::shown(&name)));
    }
    let mut files = Vec::new();
    for (_, path) in &all {
        files.push(ctx.look(path).await?.ok_or_else(none)?);
    }
    let size = files[0].entry.size;
    if let Some(f) = files.iter().rev().skip(1).find(|f| f.entry.size != size).or(files.last().filter(|f| f.entry.size > size)) {
        return Err(format!("{} isn't as large as the others: they don't belong together, or one isn't whole", path::shown(&f.path)));
    }
    Ok(files)
}

impl Load {
    async fn of(tell: &mut Tell<'_>, typed: &str, all: bool) -> Res<Self> {
        let ctx = tell.ctx.clone();
        if Place::is_disk(&ctx, typed).await {
            let place = Place::find(&ctx, typed).await?;
            is_whole(&place)?;
            let Some(p) = place.part.clone().filter(|p| p.number > 0) else {
                return Ok(Self { name: place.name.clone(), bytes: place.bytes, kind: None, odd: String::new(), from: What::Disk(Box::new(place), all) });
            };
            // A GPT doesn't say it like an MBR.
            let kind = if p.kind != 0 { p.kind } else { table::looks(&flyback_platter::block(&place.source, p.from).await?, p.len).unwrap_or(0) };
            return Ok(Self { name: place.name.clone(), bytes: p.len * 512, kind: Some(kind), odd: String::new(), from: What::Disk(Box::new(place), all) });
        }
        let files = parts(&ctx, typed).await?;
        let (packed, name) = (is_packed(&files[0].path), path::shown(&files[0].path));
        // Once to its end, before anything is lost for it: its sums are right, and how large it is.
        let (mut from, mut bytes, mut first) = (From::files(files.clone(), packed), 0, Vec::new());
        let size: u64 = files.iter().map(|f| f.entry.size).sum();
        while let Some(Some_::Data(some)) = from.next(&ctx).await? {
            bytes += some.len() as u64;
            if first.is_empty() {
                first = some;
            }
            if let From::Files { files, n, at, .. } = &from {
                let read = files[..*n].iter().map(|f| f.entry.size).sum::<u64>() + at;
                tell.far("Reading the file", read, size).await?;
            }
            if !packed {
                bytes = size;
                break;
            }
        }
        first.resize(first.len().next_multiple_of(BLOCK), 0);
        let mut odd = String::new();
        let missing = |all: u64| format!("there should be {} in it, and there are only {}", text::size(all), text::size(bytes));
        let several = if packed { None } else { stem(&files[0].path) };
        let told = match several {
            Some(name) => beside(&ctx, name).await?.flatten(),
            None => from.said(),
        };
        match told {
            Some(all) if all == bytes => (),
            Some(all) if all < bytes => return Err(format!("{name}: there is more in it than the {} that it should have: one of its files is another one's", text::size(all))),
            Some(all) => return Err(format!("{name}: {}. A part of it is missing", missing(all))),
            None => {
                // What it begins with tells how far it should go.
                let all = table::least(&first).saturating_mul(BLOCK as u64);
                if all > bytes && (files.len() > 1 || several.is_some()) {
                    return Err(format!("{name}: {}. A part of it is missing", missing(all)));
                } else if all > bytes {
                    odd = format!(" Something may be missing: by its own table {}.", missing(all));
                } else if several.is_some() {
                    odd = " It is in several files. Nothing tells how long all of it is: the end may be missing.".into();
                }
            }
        }
        let head: flyback_platter::Block = first.first_chunk().copied().ok_or_else(|| format!("{typed}: it is empty"))?;
        let name = if files.len() > 1 { format!("{name} to .{:03}", files.len()) } else { name };
        Ok(Self { name, bytes, kind: table::looks(&head, bytes / BLOCK as u64), odd, from: What::Files(files, packed) })
    }
}

async fn onto(tell: &mut Tell<'_>, from: &str, to: &str, how: How) -> Res<String> {
    let ctx = tell.ctx.clone();
    let target = Place::find(&ctx, to).await?;
    if !target.locked.is_empty() {
        return Err(format!("{}: {}", target.name, target.locked));
    }
    let wrong = |why: String| format!("{}: {why}", target.name);
    // Its number, not its name: a disk with one partition has a folder, too.
    let part = target.part.clone().filter(|p| p.number > 0);
    if let Some(p) = &part {
        // Whether its entry can be changed at all: not that of a logical one.
        target.table.with(p.number, Some(p)).map_err(wrong)?;
    }
    let mut load = Load::of(tell, from, how.all).await?;
    match &load.from {
        What::Disk(place, _) if place.source.is(&target.source) => {
            let of = |p: &Place| p.part.as_ref().filter(|p| p.number > 0).map(|p| p.number);
            if of(place).is_none() || part.is_none() || of(place) == part.as_ref().map(|p| p.number) {
                return Err(wrong("that would be a copy to itself".into()));
            }
        }
        What::Files(files, _) if files.iter().any(|f| is_on(&target, &f.path)) => return Err(wrong("the file is on that disk".into())),
        _ => (),
    }
    if part.is_some() && load.kind.is_none() {
        return Err(wrong(format!("{} is a whole disk, and goes to a whole one: {}", load.name, target.word())));
    }
    let room = part.as_ref().map_or(target.source.blocks(), |p| p.len) * BLOCK as u64;
    if load.bytes > room {
        return Err(wrong(format!("{} has {}, and there is only room for {}", load.name, text::size(load.bytes), text::size(room))));
    }
    let was = there(&target).await;
    let words = format!("All that is on {} is gone then, and {}, {}, takes its place. {}{}", if part.is_some() { format!("partition {}", target.name) } else { "it".into() }, load.name, text::size(load.bytes), was, load.odd);
    favour(&ctx, Favour::Takes(target.number(), words)).await?;
    // Nothing of it is as it was from the first block on.
    let begun = Cell::new(false);
    let done = async {
        // While the questions stood there somebody may have changed one of them.
        const CHANGED: &str = "it isn't as it was when the question was asked";
        let now = Place::find(&ctx, &target.name).await?;
        if !target.is_still(&now) || there(&now).await != was {
            return Err(wrong(CHANGED.into()));
        }
        if let What::Disk(place, _) = &mut load.from {
            let new = Place::find(&ctx, &place.name).await?;
            if !place.is_still(&new) {
                return Err(format!("{}: {CHANGED}", place.name));
            }
            **place = new;
        }
        fill(tell, &now, &load, part.as_ref(), &begun).await
    }.await;
    let back = target.source.give_back().await;
    let left = done.map_err(|why| {
        if begun.get() { format!("{why}. What is there now is no whole copy: {} shows as empty until it is copied again", target.name) } else { format!("{why}. Nothing was changed") }
    })?;
    back?;
    Ok(format!("{} is on {}: {}, compared{left}", load.name, target.name, text::size(load.bytes)))
}

/// Gives what was left out.
async fn fill(tell: &mut Tell<'_>, target: &Place, load: &Load, part: Option<&Part>, begun: &Cell<bool>) -> Res<String> {
    const FAULT: &str = "it isn't what was written: one of the two, or its plug, has a fault";
    let (ctx, m, start) = (tell.ctx.clone(), &target.source, part.map_or(0, |p| p.from));
    tell.far("Writing", 0, load.bytes).await?;
    let begin = load.from.begin().await?;
    let left = if let From::Disk { areas, .. } = &begin { left_out(areas) } else { String::new() };
    begun.set(true);
    // Whoever looks at it from now on sees nothing.
    m.write(start, vec![0; BLOCK]).await?;
    m.store().await?;
    let (mut first, mut from) = (Vec::new(), begin);
    for compares in [false, true] {
        let mut at = 0;
        while let Some(some) = from.next(&ctx).await? {
            let mut data = match some {
                Some_::Zeros(n) => {
                    at += n;
                    continue;
                }
                Some_::Data(data) => data,
            };
            // A file may end in the middle of a block.
            data.resize(data.len().next_multiple_of(BLOCK), 0);
            let mut block = start + at / BLOCK as u64;
            at += data.len() as u64;
            if block == start {
                let head: Vec<u8> = data.drain(..BLOCK).collect();
                if compares && head != first {
                    return Err(FAULT.into());
                }
                (first, block) = (head, block + 1);
            }
            if !data.is_empty() && !compares {
                m.write(block, data).await?;
            } else if !data.is_empty() && m.read(block, (data.len() / BLOCK) as u32).await? != data {
                return Err(FAULT.into());
            }
            tell.far(if compares { "Comparing" } else { "Writing" }, at, load.bytes).await?;
        }
        m.store().await?;
        if let (What::Disk(place, all), From::Disk { areas, .. }) = (&load.from, &from)
            && !place.areas(*all).await?.is_same(areas)
        {
            return Err(format!("{}: files were written there meanwhile, so the copy doesn't fit together", place.name));
        }
        if !compares {
            // Read again, too: so what is there is what is where it came from.
            from = load.from.begin().await?;
        }
    }
    if let (Some(part), Some(kind)) = (part, load.kind.filter(|k| *k != 0)) && part.kind != kind {
        let t = Table::of(m).await?;
        m.write(0, t.with(part.number, Some(&Part { kind, ..part.clone() }))?.to_vec()).await?;
        m.store().await?;
    }
    m.write(start, first.clone()).await?;
    m.store().await?;
    if m.read(start, 1).await? != first { Err(FAULT.into()) } else { Ok(left) }
}
