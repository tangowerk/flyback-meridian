//! `gzip`, `tar` and `zip`. All of them read and write as it comes, so that they work through a pipe and need no memory for what is large.

use crate::{
    commands::{Done, May, may_replace, none, piece, say},
    parse::Word,
    path,
    safe::Pen,
    streams::{Batch, Chain, Files, Input, Step, Stream, Tap, Work},
    text,
    unzip::{Part, is_meant, way},
    walk::{Walk, Way},
    work::{Ctx, Found, Out, Res, pause, says},
};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use core::cell::RefCell;
use luneo_beam_files::{dos_time, is_name};
use luneo_beam_home::{Fault, Ink, Zone};
use luneo_beam_zip::{gzip::{self, Gunzip, Gzip, is_gzip}, tar::{self, Kind, Untar}, write::Zip};

/// Of a file, at once.
const PIECE: usize = 64 << 10;
/// Bytes that are packed in one turn of the main loop: some hundred microseconds.
const AT_ONCE: usize = 4096;
/// Steps of unpacking in one turn, each of about so many.
const STEPS: usize = 4;
/// So many bytes until it tells how far it is.
const TELL: u64 = 1 << 20;

/// Packs what comes.
struct Packed {
    input: Input,
    /// `None`: all was said.
    gzip: Option<Gzip>,
    data: Vec<u8>,
    at: usize,
}

impl Stream for Packed {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(gzip) = &mut self.gzip {
                if self.at == self.data.len() {
                    match self.input.next().await? {
                        Some(batch) => (self.data, self.at) = (batch.bytes(), 0),
                        None => return Ok(self.gzip.take().map(|g| Batch::Bytes(g.finish()))),
                    }
                    continue;
                }
                let to = self.data.len().min(self.at + AT_ONCE);
                let out = gzip.add(&self.data[self.at..to]);
                self.at = to;
                pause().await;
                if !out.is_empty() {
                    return Ok(Some(Batch::Bytes(out)));
                }
            }
            Ok(None)
        })
    }
}

/// Unpacks what comes.
struct Unpacked {
    input: Input,
    gunzip: Gunzip,
    /// Where it comes from, for errors; empty: the pipe.
    name: String,
}

impl Unpacked {
    fn on(input: Input, name: &str) -> Input {
        Box::new(Self { input, gunzip: Gunzip::new(), name: name.into() })
    }
}

pub(crate) fn wrong(name: &str, why: impl ToString) -> String {
    if name.is_empty() { why.to_string() } else { format!("{}: {}", path::shown(name), why.to_string()) }
}

impl Stream for Unpacked {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            loop {
                let (mut out, mut more, mut over) = (Vec::new(), false, false);
                for _ in 0..STEPS {
                    match self.gunzip.step().map_err(|why| wrong(&self.name, why))? {
                        gzip::Next::Some(some) => out.extend_from_slice(some),
                        gzip::Next::More => more = true,
                        gzip::Next::Over => over = true,
                    }
                    if more || over {
                        break;
                    }
                }
                pause().await;
                if !out.is_empty() {
                    return Ok(Some(Batch::Bytes(out)));
                }
                if over {
                    return Ok(None);
                }
                if more {
                    match self.input.next().await? {
                        Some(batch) => self.gunzip.add(&batch.bytes()),
                        None => self.gunzip.end(),
                    }
                }
            }
        })
    }
}

/// What was read to see what it is, and then the rest.
struct Begun(Option<Batch>, Option<Input>);

impl Stream for Begun {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            match (self.0.take(), &mut self.1) {
                (None, Some(rest)) => rest.next().await,
                (first, _) => Ok(first),
            }
        })
    }
}

/// The same, unpacked if it was packed with gzip.
pub(crate) async fn unpacked(mut input: Input, name: &str) -> Res<Input> {
    let mut first = Vec::new();
    while first.len() < 512 && let Some(batch) = input.next().await? {
        first.extend(batch.bytes());
    }
    let packed = is_gzip(&first);
    let input = Box::new(Begun(Some(Batch::Bytes(first)), Some(input)));
    Ok(if packed { Unpacked::on(input, name) } else { input })
}

/// All that comes, into the file. Tells how far it is, and gives how much it was.
pub(crate) async fn pour(ctx: &Ctx, mut input: Input, pen: &mut Pen, name: &str, mut each: impl AsyncFnMut()) -> Res<u64> {
    let (mut bytes, mut told) = (0, TELL);
    while let Some(batch) = input.next().await? {
        let data = batch.bytes();
        bytes += data.len() as u64;
        pen.add(&data).await?;
        each().await;
        if bytes >= told {
            told = bytes + TELL;
            ctx.status(format!("{name}  {}", text::size(bytes)));
        }
    }
    pen.finish().await?;
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Does {
    Pack,
    Unpack,
    /// Only looks whether it is whole.
    Test,
}

pub struct How {
    pub does: Does,
    /// Into the pipe, not into a file beside it.
    pub out: bool,
    /// The file stays.
    pub keep: bool,
    /// Replaces whatever is there.
    pub sure: bool,
}

fn through(ctx: &Ctx, file: &Found, how: &How) -> Res<Input> {
    let input = Files::large(ctx, file)?;
    Ok(if how.does == Does::Pack {
        Box::new(Packed { input, gzip: Some(Gzip::new(&file.entry.name, file.entry.time)), data: Vec::new(), at: 0 })
    } else {
        Unpacked::on(input, &file.path)
    })
}

async fn drain(mut input: Input) -> Res<()> {
    while input.next().await?.is_some() {}
    Ok(())
}

/// `gzip`, `gunzip` and `zcat`. No files: what comes through the pipe.
pub async fn gzip(ctx: &Ctx, files: Vec<Found>, input: Option<Input>, how: How) -> Res<Input> {
    if let Some(input) = input {
        return match how.does {
            Does::Pack => Ok(Box::new(Packed { input, gzip: Some(Gzip::new("", 0)), data: Vec::new(), at: 0 })),
            Does::Unpack => Ok(Unpacked::on(input, "")),
            Does::Test => drain(Unpacked::on(input, "")).await.map(|()| none()),
        };
    }
    if how.out && how.does != Does::Test {
        let mut all = Vec::new();
        for f in &files {
            all.push(through(ctx, f, &how)?);
        }
        return Ok(Chain::on(all));
    }
    let mut done = Done { all: how.sure || ctx.sure, ..Done::default() };
    let (mut before, mut said) = (0, String::new());
    for f in &files {
        match beside(ctx, f, &how, files.len() > 1, &mut done).await {
            Ok(Some(to)) => (before, said) = (before + f.entry.size, to),
            Ok(None) => (),
            Err(why) if files.len() == 1 => return Err(why),
            Err(why) => ctx.fault(why),
        }
    }
    if ctx.sure || done.files == 0 {
        return Ok(none());
    }
    let what = if done.files == 1 { said } else { text::count(done.files, "file") };
    Ok(say(format!("{what}, {} instead of {}", text::size(done.bytes), text::size(before))))
}

/// The name of the new file, or `None` if there is none.
async fn beside(ctx: &Ctx, file: &Found, how: &How, several: bool, done: &mut Done) -> Res<Option<String>> {
    if how.does == Does::Test {
        return drain(through(ctx, file, how)?).await.map(|()| None);
    }
    if file.is_folder() {
        return Err(says(&file.path, &Fault::IsAFolder));
    }
    let ending = [(".gz", ""), (".tgz", ".tar")].into_iter().find(|e| path::fits(&format!("?*{}", e.0), &file.entry.name));
    let to = match (how.does, ending) {
        (Does::Pack, None) => format!("{}.gz", file.path),
        (Does::Pack, Some(_)) => return Err(wrong(&file.path, "is packed already")),
        (_, Some((old, new))) => format!("{}{new}", &file.path[..file.path.len() - old.len()]),
        (_, None) => return Err(wrong(&file.path, "its name doesn't end in .gz")),
    };
    let (to, over) = match may_replace(ctx, &to, several, done).await? {
        May::Keep => return Ok(None),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    let input = through(ctx, file, how)?;
    let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
    let result = pour(ctx, input, &mut pen, path::name(&to), async || ()).await;
    if result.is_err() {
        pen.give_up().await;
    }
    done.bytes += result?;
    done.files += 1;
    // The new one has to be there to stay before the old one goes.
    ctx.settle(&to).await?;
    if !how.keep {
        ctx.remove(&file.path).await?;
    }
    Ok(Some(path::name(&to).into()))
}

/// What a new .tar or .zip is made of.
pub struct Make {
    pub files: Vec<Found>,
    /// Names in it begin here.
    pub base: String,
    /// `None`: into the pipe.
    pub to: Option<String>,
    pub zip: bool,
    /// Packed with gzip around it.
    pub packed: bool,
    /// Says each name.
    pub tells: bool,
    pub sure: bool,
}

/// How files get into it.
pub(crate) trait Shape {
    fn head(&mut self, name: &str, f: &Found) -> Res<Vec<u8>>;
    /// What is behind a file of this size.
    fn end(&mut self, name: &str, size: u64) -> Res<Vec<u8>>;

    /// It packs each file by itself. All others have said in front how long a file is.
    fn zip(&mut self) -> Option<&mut Zip> {
        None
    }
}

enum Format {
    Tar,
    Zip(Zone, Box<Zip>),
}

impl Shape for Format {
    fn head(&mut self, name: &str, f: &Found) -> Res<Vec<u8>> {
        let e = &f.entry;
        match self {
            Format::Tar => Ok(tar::head(name, f.is_folder(), if f.is_folder() { 0 } else { e.size }, e.time)),
            Format::Zip(zone, zip) => zip.begin(name, f.is_folder(), dos_time(zone.local(e.time))).map_err(|why| too_large(name, why)),
        }
    }

    fn end(&mut self, name: &str, size: u64) -> Res<Vec<u8>> {
        match self {
            Format::Tar => Ok(vec![0; tar::pad(size)]),
            Format::Zip(_, zip) => zip.end().map_err(|why| too_large(name, why)),
        }
    }

    fn zip(&mut self) -> Option<&mut Zip> {
        if let Format::Zip(_, zip) = self { Some(zip) } else { None }
    }
}

fn too_large(name: &str, why: luneo_beam_zip::Fault) -> String {
    match why {
        luneo_beam_zip::Fault::TooMany => format!("more than {} files are too many for a .zip here, but not for tar", luneo_beam_zip::MOST),
        luneo_beam_zip::Fault::Zip64 => format!("{name}: a .zip has room for 4 GB, tar for more"),
        why => format!("{name}: {why}"),
    }
}

/// One file. If it can't be read at all it is left out.
pub(crate) async fn add(ctx: &Ctx, shape: &mut impl Shape, f: &Found, name: &str, names: &RefCell<Vec<String>>, tap: &Tap) -> Res<()> {
    let size = f.entry.size;
    let mut data = match ctx.read(&f.path, 0, PIECE).await {
        Ok(data) => data,
        Err(why) => {
            ctx.fault(why);
            return Ok(());
        }
    };
    let (mut out, mut at) = (shape.head(name, f)?, 0);
    names.borrow_mut().push(name.into());
    loop {
        data.truncate(usize::try_from(size - at).unwrap_or(usize::MAX));
        if data.is_empty() {
            break;
        }
        at += data.len() as u64;
        match shape.zip() {
            None => out.append(&mut data),
            Some(zip) => {
                for some in data.chunks(AT_ONCE) {
                    out.extend(zip.add(some));
                    pause().await;
                }
            }
        }
        tap.give(Batch::Bytes(core::mem::take(&mut out))).await;
        data = ctx.read(&f.path, at, PIECE).await.unwrap_or_else(|why| {
            ctx.fault(why);
            Vec::new()
        });
    }
    if at < size {
        ctx.fault(wrong(&f.path, "is shorter than it was when this began"));
        while at < size && shape.zip().is_none() {
            let n = (size - at).min(PIECE as u64);
            // What is in front of an empty one comes first.
            out.resize(out.len() + n as usize, 0);
            tap.give(Batch::Bytes(core::mem::take(&mut out))).await;
            pause().await;
            at += n;
        }
    }
    out.extend(shape.end(name, size)?);
    tap.give(Batch::Bytes(out)).await;
    Ok(())
}

/// Files, and folders with all in them, one behind the other. Whoever takes the bytes finds the names in `names`.
async fn collect(ctx: &Ctx, make: &Make, mut format: Format, names: &RefCell<Vec<String>>, tap: &Tap) -> Res<()> {
    let mut walk = Walk::<(String, String)>::new();
    for first in &make.files {
        let mut next = Some((first.clone(), path::inside(&first.path, &make.base).unwrap_or(&first.path).trim_start_matches('/').to_string()));
        loop {
            let (f, name) = match next.take() {
                Some(first) => first,
                None => match walk.next() {
                    Some(Way::To((folder, name), e)) => (Found::new(path::join(folder, &e.name), e.clone()), if name.is_empty() { e.name } else { path::join(name, &e.name) }),
                    Some(Way::Out(_)) => continue,
                    None => break,
                },
            };
            // Itself, also while it is written beside an old one.
            if make.to.as_ref().is_some_and(|to| path::same(to, &f.path)) || ctx.port.borrow().unfinished.iter().any(|p| path::same(p, &f.path)) {
                continue;
            }
            if f.is_folder() {
                match ctx.list(&f.path).await {
                    Ok(inside) => {
                        if !name.is_empty() {
                            names.borrow_mut().push(name.clone() + "/");
                            tap.give(Batch::Bytes(format.head(&name, &f)?)).await;
                        }
                        walk.enter((f.path, name), inside)?;
                    }
                    Err(why) => ctx.fault(why),
                }
                continue;
            }
            add(ctx, &mut format, &f, &name, names, tap).await?;
        }
    }
    tap.give(Batch::Bytes(match format {
        Format::Tar => tar::END.to_vec(),
        Format::Zip(_, zip) => zip.finish().map_err(|why| too_large("", why))?,
    }))
    .await;
    Ok(())
}

/// Nobody may be there to take the words, but the work is to be done.
pub async fn at_once(mut work: Input) -> Res<Input> {
    let mut last = None;
    while let Some(batch) = work.next().await? {
        last = Some(batch);
    }
    Ok(Box::new(Begun(last, None)))
}

pub async fn make(ctx: &Ctx, make: Make) -> Res<Input> {
    let zone = ctx.now(|w| w.zone()).await;
    let format = if make.zip { Format::Zip(zone, Box::new(Zip::new())) } else { Format::Tar };
    let (names, own, tells, sure, packed, to) = (Names::default(), ctx.clone(), make.tells, make.sure, make.packed, make.to.clone());
    let bytes = {
        let names = names.clone();
        Work::on(async move |tap| collect(&own, &make, format, &names, &tap).await)
    };
    let bytes: Input = if packed { Box::new(Packed { input: bytes, gzip: Some(Gzip::new("", 0)), data: Vec::new(), at: 0 }) } else { bytes };
    let Some(to) = to else { return Ok(bytes) };
    store(ctx, bytes, &to, names, tells, sure).await
}

/// What was packed since somebody has looked.
pub(crate) type Names = Rc<RefCell<Vec<String>>>;

/// Into a file.
pub(crate) async fn store(ctx: &Ctx, bytes: Input, to: &str, names: Names, tells: bool, sure: bool) -> Res<Input> {
    let (to, over) = match may_replace(ctx, to, false, &mut Done { all: sure || ctx.sure, ..Done::default() }).await? {
        May::Keep => return Ok(none()),
        May::Make => (to.into(), false),
        May::Replace(old) => (old.path, true),
    };
    let own = ctx.clone();
    let work = Work::on(async move |tap: Tap| {
        let (ctx, name) = (&own, path::name(&to));
        let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
        let mut n = 0;
        let each = async || {
            let some = names.take();
            n += some.iter().filter(|name| !name.ends_with('/')).count();
            if tells && !some.is_empty() {
                tap.rows(some).await;
            }
        };
        let result = pour(ctx, bytes, &mut pen, name, each).await;
        if result.is_err() {
            pen.give_up().await;
        }
        let size = result?;
        ctx.settle(&to).await?;
        if !ctx.sure && !tells {
            tap.rows(vec![format!("{name}, {}, {}", text::count(n, "file"), text::size(size))]).await;
        }
        Ok(())
    });
    if tells { Ok(work) } else { at_once(work).await }
}

/// What is to come out of a .tar.
pub struct Take {
    /// Only these: whole names, the last part of one, a folder, or a pattern.
    pub names: Vec<String>,
    /// Into this folder.
    pub to: String,
    /// The .tar, if it isn't the pipe.
    pub from: Option<String>,
    /// Only says what is in it.
    pub lists: bool,
    /// The bytes go into the pipe.
    pub out: bool,
    /// What is there already stays.
    pub keep: bool,
    pub tells: bool,
    pub sure: bool,
    pub part: Option<Part>,
    /// Only what is in it, for somebody who looks around there.
    pub looks: Option<Rc<RefCell<Vec<tar::Member>>>>,
}

/// Of what is only looked at.
const MOST_MEMBERS: usize = 20_000;

/// What happens with the bytes of a file.
enum Goes {
    Nowhere,
    Out,
    To(Box<Pen>),
}

pub async fn take(ctx: &Ctx, input: Input, take: Take) -> Res<Input> {
    let (own, streams) = (ctx.clone(), take.lists || take.out || take.tells);
    let work = Work::on(async move |tap: Tap| {
        let mut untaring = Untaring { ctx: &own, used: vec![false; take.names.len()], take: &take, tap: &tap, rows: Vec::new(), made: String::new(), goes: Goes::Nowhere, done: Done::default() };
        untaring.done.all = take.sure || own.sure;
        let result = untaring.run(input).await;
        if result.is_err() {
            if let Goes::To(pen) = &mut untaring.goes {
                pen.give_up().await;
            }
            untaring.say().await;
            if untaring.done.files > 0 {
                own.out(Out::Lines(vec![text::line(Ink::Normal, format!("{} done, then:", text::count(untaring.done.files, "file")))]));
            }
        }
        untaring.say().await;
        result
    });
    if streams { Ok(work) } else { at_once(work).await }
}

/// Others that a .tar is often packed with.
fn foreign(first: &[u8]) -> Option<&'static str> {
    let known: [(&[u8], &str); 4] = [
        (b"BZh", "it is packed with bzip2, and only gzip is known here"),
        (b"\xFD7zXZ", "it is packed with xz, and only gzip is known here"),
        (b"\x28\xB5\x2F\xFD", "it is packed with zstd, and only gzip is known here"),
        (b"PK\x03\x04", "it is a .zip: unzip takes files out of it"),
    ];
    known.iter().find(|k| first.starts_with(k.0)).map(|k| k.1)
}

struct Untaring<'a> {
    ctx: &'a Ctx,
    take: &'a Take,
    tap: &'a Tap,
    /// Which names were in it.
    used: Vec<bool>,
    /// What is still to be said.
    rows: Vec<String>,
    /// This folder is known to be there.
    made: String,
    goes: Goes,
    done: Done,
}

impl Untaring<'_> {
    async fn say(&mut self) {
        if !self.rows.is_empty() {
            self.tap.rows(core::mem::take(&mut self.rows)).await;
        }
    }

    async fn run(&mut self, mut input: Input) -> Res<()> {
        let from = self.take.from.as_deref().unwrap_or_default();
        let mut first = Vec::new();
        while first.len() < 512 && let Some(batch) = input.next().await? {
            first.extend(batch.bytes());
        }
        if let Some(why) = foreign(&first) {
            return Err(wrong(from, why));
        }
        let packed = is_gzip(&first);
        input = Box::new(Begun(Some(Batch::Bytes(first)), Some(input)));
        if packed {
            input = Unpacked::on(input, from);
        }
        let zone = self.ctx.now(|w| w.zone()).await;
        let mut untar = Untar::new();
        loop {
            match untar.step().map_err(|why| wrong(from, why))? {
                tar::Next::More => {
                    self.say().await;
                    match input.next().await? {
                        Some(batch) => untar.add(&batch.bytes()),
                        None => untar.end(),
                    }
                }
                tar::Next::Member(m) => self.begin(m, zone).await?,
                tar::Next::Data(data) => {
                    match &mut self.goes {
                        Goes::Nowhere => (),
                        Goes::Out => self.tap.give(Batch::Bytes(data.to_vec())).await,
                        Goes::To(pen) => {
                            pen.add(data).await?;
                            self.done.bytes += data.len() as u64;
                            self.ctx.port.borrow_mut().progress.bytes = self.done.bytes;
                        }
                    }
                    if self.done.bytes >= self.done.told + TELL {
                        self.done.told = self.done.bytes;
                        self.ctx.status(format!("{}  {}", text::count(self.done.files, "file"), text::size(self.done.bytes)));
                    }
                }
                tar::Next::End => {
                    if let Goes::To(pen) = &mut self.goes {
                        pen.finish().await?;
                        self.done.files += 1;
                    }
                    self.goes = Goes::Nowhere;
                }
                tar::Next::Over => break,
            }
        }
        let mut missing: Vec<String> = self.take.names.iter().zip(&self.used).filter(|(_, used)| !**used).map(|(name, _)| format!("{name} isn't in it. -t lists what is")).collect();
        if missing.len() == self.used.len() && let Some(why) = missing.pop() {
            return Err(why);
        }
        missing.into_iter().for_each(|why| self.ctx.fault(why));
        if self.done.files > 0 {
            self.ctx.settle(&self.take.to).await?;
        }
        if !(self.take.lists || self.take.out || self.take.tells || self.ctx.sure) {
            self.rows.push(format!("{}, {}", text::count(self.done.files, "file"), text::size(self.done.bytes)));
        }
        Ok(())
    }

    /// Decides what happens with this one. What can't be here is said and left out, whatever else is in it.
    async fn begin(&mut self, m: tar::Member, zone: Zone) -> Res<()> {
        let (ctx, take) = (self.ctx, self.take);
        let path = m.path();
        if let Some(all) = &take.looks {
            if let Some(name) = path.filter(|p| !p.is_empty() && matches!(m.kind, Kind::File | Kind::Folder)) {
                if all.borrow().len() == MOST_MEMBERS {
                    return Err(format!("more than {MOST_MEMBERS} files are in it"));
                }
                all.borrow_mut().push(tar::Member { name, ..m });
            }
            return Ok(());
        }
        let name = path.as_deref().unwrap_or(&m.name);
        let goes = match &take.part {
            Some(part) => match part.takes(name) {
                Some(goes) => goes,
                None => return Ok(()),
            },
            None => name,
        };
        let mut wanted = take.names.is_empty();
        for (_, used) in take.names.iter().zip(&mut self.used).filter(|(n, _)| is_meant(name, n)) {
            (*used, wanted) = (true, true);
        }
        if !wanted {
            return Ok(());
        }
        let shown = if m.kind == Kind::Folder { format!("{name}/") } else { name.into() };
        if take.lists {
            let time = zone.local(m.time);
            let size = match m.kind {
                Kind::File => text::size(m.size),
                Kind::Folder => "folder".into(),
                Kind::Link => "link".into(),
                Kind::Other => "device".into(),
            };
            self.rows.push(if take.tells { format!("{size:>6}  {} {}  {shown}", text::date(time), text::clock(time)) } else { shown });
            return Ok(());
        }
        let why = match (m.kind, &path) {
            (_, None) => "leads out of its folder",
            (Kind::Link, _) => "is a link, which there isn't here",
            (Kind::Other, _) => "is no file",
            (_, Some(path)) if !path.is_empty() && !path.split('/').all(is_name) => "no file here can have this name",
            _ => "",
        };
        if !why.is_empty() {
            ctx.fault(format!("{name}: {why}: left out"));
            return Ok(());
        }
        if name.is_empty() || take.out {
            if m.kind == Kind::File && take.out {
                self.goes = Goes::Out;
            }
            return Ok(());
        }
        let to = path::join(&take.to, goes);
        if m.kind == Kind::Folder {
            way(ctx, &to, &mut self.made).await?;
        } else {
            if take.from.as_ref().is_some_and(|from| path::same(from, &to)) {
                ctx.fault(format!("{name}: is the .tar itself: left out"));
                return Ok(());
            }
            way(ctx, path::parent(&to), &mut self.made).await?;
            if take.keep && ctx.look(&to).await?.is_some() {
                return Ok(());
            }
            let (to, over) = match may_replace(ctx, &to, true, &mut self.done).await {
                Ok(May::Keep) => return Ok(()),
                Ok(May::Make) => (to, false),
                Ok(May::Replace(old)) => (old.path, true),
                Err(why) => {
                    ctx.fault(why);
                    return Ok(());
                }
            };
            {
                let progress = &mut ctx.port.borrow_mut().progress;
                (progress.name, progress.files, progress.size) = (path::name(name).into(), self.done.files, 0);
            }
            self.goes = Goes::To(Box::new(Pen::on(ctx, &to, over, piece(&to)).await));
        }
        if take.tells {
            self.rows.push(shown);
        }
        Ok(())
    }
}

/// `tar czf a.tgz games` is `tar -c -z -f a.tgz games`: the letters of the first word alone, each value as a word of its own.
pub fn dashed(words: &mut Vec<Word>) {
    let Some(first) = words.first().filter(|w| !w.quoted && !w.text.starts_with('-') && w.text.contains(['c', 'x', 't']) && w.text.chars().all(|c| "cxtzvkUpamOfC".contains(c))) else { return };
    let letters = first.text.clone();
    let mut rest = words.split_off(1).into_iter();
    words.clear();
    for c in letters.chars() {
        words.push(Word { text: format!("-{c}"), quoted: false });
        if matches!(c, 'f' | 'C') {
            words.extend(rest.next());
        }
    }
    words.extend(rest);
}
