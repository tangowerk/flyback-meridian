//! `part copy`: a disk or a partition into a file, back, or to another one.
//!
//! The file is a plain image, as `dd` makes one and every PC writes back, packed with gzip if its name ends like that. Of FAT and exFAT only what is used is
//! read; the rest is zeros there. What was written is read again and compared.
//!
//! A disk that is written has no valid first block until all else is there and compared: if that is stopped there is an empty disk, and no half one.

use super::place::{Place, Source};
use crate::{
    board::Board,
    commands::{Done, May, may_replace},
    errand::{Favour, favour},
    path,
    safe::{self, Pen},
    text,
    work::{Ctx, Found, Res, pause},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use flyback_platter::{Areas, BLOCK, MOST, Medium, Part, Shape, Table, table, volume::volume};
use flyback_zip::{crc, gzip::{Gunzip, Gzip, Next}};

/// A run of zeros from so many bytes on is packed once, and that is used each time.
const RUN: u64 = 16 << 20;
/// Bytes of a file that are read at once.
const PIECE: usize = 128 << 10;
/// No file on a FAT disk is larger.
const LARGEST_FAT: u64 = u32::MAX as u64;
/// Files that one image may be in.
const MOST_FILES: u64 = 999;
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

enum From {
    Disk { source: Source, areas: Areas, at: u64 },
    Files { files: Vec<Found>, n: usize, at: u64, gunzip: Option<Gunzip>, more: Vec<u8>, over: bool },
}

impl From {
    fn files(files: Vec<Found>, packed: bool) -> Self {
        From::Files { files, n: 0, at: 0, gunzip: packed.then(Gunzip::new), more: Vec::new(), over: false }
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

/// Files that are written, each up to its size. None has its name before all are there.
struct Files<'a> {
    ctx: &'a Ctx,
    to: String,
    each: Option<u64>,
    pens: Vec<(String, Pen)>,
    /// Bytes in the last one, and in all.
    at: u64,
    all: u64,
    sum: u32,
    sure: bool,
}

impl Files<'_> {
    async fn add(&mut self, mut data: &[u8]) -> Res<()> {
        self.sum = crc(self.sum, data);
        self.all += data.len() as u64;
        while !data.is_empty() {
            if self.pens.is_empty() || self.each == Some(self.at) {
                let name = if self.each.is_some() { format!("{}.{:03}", self.to, self.pens.len() + 1) } else { self.to.clone() };
                if self.pens.len() as u64 == MOST_FILES {
                    return Err(format!("that would be more than {MOST_FILES} files: make them larger with -b"));
                }
                let over = match may_replace(self.ctx, &name, false, &mut Done { all: self.sure, ..Done::default() }).await? {
                    May::Keep => return Err("nothing was copied".into()),
                    May::Make => false,
                    May::Replace(_) => true,
                };
                self.pens.push((name.clone(), Pen::on(self.ctx, &name, over, PIECE).await));
                self.at = 0;
            }
            let n = self.each.map_or(data.len(), |each| data.len().min((each - self.at) as usize));
            let Some((_, pen)) = self.pens.last_mut() else { return Ok(()) };
            pen.add(&data[..n]).await?;
            self.at += n as u64;
            data = &data[n..];
        }
        Ok(())
    }

    async fn give_up(&mut self) {
        for (_, pen) in &mut self.pens {
            pen.give_up().await;
        }
    }

    /// All get their names, and are read again.
    async fn finish(&mut self, tell: &mut Tell<'_>) -> Res<()> {
        for (_, pen) in &mut self.pens {
            pen.finish().await?;
        }
        let mut files = Vec::new();
        for (name, _) in &self.pens {
            files.push(self.ctx.look(name).await?.ok_or_else(|| format!("{} isn't there any more", path::shown(name)))?);
        }
        let (mut n, mut at, mut sum, mut all) = (0, 0, !0, 0);
        while let Some(some) = piece(self.ctx, &files, &mut n, &mut at).await? {
            sum = crc(sum, &some);
            all += some.len() as u64;
            tell.far("Comparing", all, self.all).await?;
        }
        if (sum, all) != (self.sum, self.all) {
            return Err(format!("{} isn't what was written: that disk or its plug has a fault. Don't rely on this copy", path::shown(&self.to)));
        }
        Ok(())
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
    let mut files = Files { ctx: &ctx, to: to.into(), each: how.each, pens: Vec::new(), at: 0, all: 0, sum: !0, sure: how.sure };
    let done = write(tell, &place, areas, &mut files, packed, how.all).await;
    if let Err(why) = done {
        files.give_up().await;
        return Err(why);
    }
    let n = files.pens.len();
    let names = if n > 1 { format!("{}.001 to .{n:03}", path::shown(to)) } else { path::shown(files.pens.first().map_or(to, |p| &p.0)) };
    Ok(format!("{} is in {names}: {} of {}, {} as a file, compared", place.name, text::size(used), text::size(all), text::size(files.all)))
}

async fn write(tell: &mut Tell<'_>, place: &Place, areas: Areas, files: &mut Files<'_>, packed: bool, whole: bool) -> Res<()> {
    let ctx = tell.ctx.clone();
    let (start, all) = (areas.from, areas.used() * BLOCK as u64);
    let mut from = From::Disk { source: place.source.clone(), at: start, areas };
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
    if !place.areas(whole).await?.is_same(&areas) {
        return Err(format!("{}: files were written there meanwhile, so the copy doesn't fit together. Nothing of it was kept: try again while nothing uses it", place.name));
    }
    files.finish(tell).await
}

/// What is to be written to a disk.
struct Load {
    /// For a question.
    name: String,
    bytes: u64,
    /// `None`: a whole disk. Else which kind of partition that is.
    kind: Option<u8>,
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

/// `name.001` and what follows it, or only that one.
async fn parts(ctx: &Ctx, typed: &str) -> Res<Vec<Found>> {
    let whole = ctx.whole(typed);
    let first = match ctx.look(&whole).await? {
        Some(f) => f,
        None => ctx.look(&format!("{whole}.001")).await?.ok_or_else(|| format!("{typed}: there is no such disk, and no file. part alone shows what there is"))?,
    };
    if first.is_folder() {
        return Err(format!("{typed}: that is a folder, and no image of a disk"));
    }
    let mut all = Vec::from([first]);
    if let Some(stem) = all[0].path.clone().strip_suffix(".001") {
        while let Some(f) = ctx.look(&format!("{stem}.{:03}", all.len() + 1)).await? {
            all.push(f);
        }
    }
    Ok(all)
}

impl Load {
    async fn of(tell: &mut Tell<'_>, typed: &str, all: bool) -> Res<Self> {
        let ctx = tell.ctx.clone();
        if Place::is_disk(&ctx, typed).await {
            let place = Place::find(&ctx, typed).await?;
            let (bytes, kind) = place.part.as_ref().filter(|p| p.number > 0).map_or((place.bytes, None), |p| (p.len * 512, Some(p.kind)));
            return Ok(Self { name: place.name.clone(), bytes, kind, from: What::Disk(Box::new(place), all) });
        }
        let files = parts(&ctx, typed).await?;
        let packed = is_packed(&files[0].path);
        // Once to its end, before anything is lost for it: its sums are right, and how large it is.
        let (mut from, mut bytes, mut first) = (From::files(files.clone(), packed), 0, Vec::new());
        let size: u64 = files.iter().map(|f| f.entry.size).sum();
        while let Some(Some_::Data(some)) = from.next(&ctx).await? {
            if first.is_empty() {
                first = some[..some.len().min(BLOCK)].to_vec();
                first.resize(BLOCK, 0);
            }
            bytes += some.len() as u64;
            if let From::Files { files, n, at, .. } = &from {
                let read = files[..*n].iter().map(|f| f.entry.size).sum::<u64>() + at;
                tell.far("Reading the file", read, size).await?;
            }
            if !packed {
                bytes = size;
                break;
            }
        }
        let first: flyback_platter::Block = first.try_into().map_err(|_| format!("{typed}: it is empty"))?;
        Ok(Self { name: path::shown(&files[0].path), bytes, kind: table::looks(&first, bytes / BLOCK as u64), from: What::Files(files, packed) })
    }
}

async fn onto(tell: &mut Tell<'_>, from: &str, to: &str, how: How) -> Res<String> {
    let ctx = tell.ctx.clone();
    let target = Place::find(&ctx, to).await?;
    if !target.locked.is_empty() {
        return Err(format!("{}: {}", target.name, target.locked));
    }
    let load = Load::of(tell, from, how.all).await?;
    let wrong = |why: String| format!("{}: {why}", target.name);
    // Its number, not its name: a disk with one partition has a folder, too.
    let part = target.part.clone().filter(|p| p.number > 0);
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
    match (&part, load.kind) {
        (Some(_), None) => return Err(wrong(format!("{} is a whole disk, and goes to a whole one: {}", load.name, target.word()))),
        (Some(_), _) => target.table.may_change().map_err(wrong)?,
        _ => (),
    }
    let (from, len) = part.as_ref().map_or((0, target.source.blocks()), |p| (p.from, p.len));
    if load.bytes > len * BLOCK as u64 {
        return Err(wrong(format!("{} has {}, and there is only room for {}", load.name, text::size(load.bytes), text::size(len * BLOCK as u64))));
    }
    let words = format!("All that is on {} is gone then, and {} takes its place.", if part.is_some() { format!("partition {}", target.name) } else { "it".into() }, load.name);
    favour(&ctx, Favour::Takes(target.number(), words)).await?;
    let done = fill(tell, &target, &load, from, part.as_ref()).await;
    let back = target.source.give_back().await;
    done.map_err(|why| format!("{why}. What is there now is no whole copy: {} shows as empty until it is copied again", target.name))?;
    back?;
    Ok(format!("{} is on {}: {}, compared", load.name, target.name, text::size(load.bytes)))
}

async fn fill(tell: &mut Tell<'_>, target: &Place, load: &Load, start: u64, part: Option<&Part>) -> Res<()> {
    let (ctx, m) = (tell.ctx.clone(), &target.source);
    // Whoever looks at it from now on sees nothing.
    m.write(start, vec![0; BLOCK]).await?;
    m.store().await?;
    let mut first = Vec::new();
    let mut sum = !0;
    for compares in [false, true] {
        let (mut from, mut at, mut again) = (load.from.begin().await?, 0, !0);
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
            let (mut block, mut n) = (start + at / BLOCK as u64, data.len());
            at += n as u64;
            if block == start {
                first = data.drain(..BLOCK).collect();
                (block, n) = (block + 1, n - BLOCK);
            }
            if n > 0 {
                if compares {
                    data = m.read(block, (n / BLOCK) as u32).await?;
                    again = crc(again, &data);
                } else {
                    sum = crc(sum, &data);
                    m.write(block, data).await?;
                }
            }
            tell.far(if compares { "Comparing" } else { "Writing" }, at, load.bytes).await?;
        }
        if compares && again != sum {
            return Err("It isn't what was written: that disk or its plug has a fault".into());
        }
        m.store().await?;
    }
    if let (Some(part), Some(kind)) = (part, load.kind.filter(|k| *k != 0)) && part.kind != kind {
        let t = Table::of(m).await?;
        m.write(0, t.with(part.number, Some(&Part { kind, ..part.clone() }))?.to_vec()).await?;
        m.store().await?;
    }
    m.write(start, first.clone()).await?;
    m.store().await?;
    if m.read(start, 1).await? != first { Err("It isn't what was written".into()) } else { Ok(()) }
}

