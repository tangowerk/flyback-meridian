//! `cpio`: files into one, whose names come through the pipe, out of it again, and from one folder into another.
//!
//! What stands in an archive isn't believed: nothing leaves the folder it is to go to, and no question is asked, as names already come through the pipe.

use crate::{
    commands::piece,
    pack::{Names, Shape, add, at_once, pour, store, unpacked, wrong},
    parse::Word,
    path,
    safe::Pen,
    streams::{Batch, Files, Input, Tap, Work},
    table::Flags,
    text,
    unzip::{is_meant, way},
    work::{Ctx, Found, Out, Res, pause, says},
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use luneo_beam_files::is_name;
use luneo_beam_home::{Fault, Ink, Zone};
use luneo_beam_zip::{cpio::{Cpio, Format, Next, Uncpio, plain}, tar::{Kind, Member}};

/// Of one name. No disk takes a longer path.
const LONGEST: usize = 1024;
/// Names of files whose bytes only stand behind the last of them.
const MOST_TWINS: usize = 1000;
/// After so much it says how far it is.
const TELL: u64 = 4 << 20;

/// Longer ones stand in front of what they begin with.
pub const LONG: &[(&str, &str)] = &[
    ("--create", "-o"), ("--extract", "-i"), ("--list", "-t"), ("--pass-through", "-p"), ("--make-directories", "-d"), ("--unconditional", "-u"), ("--preserve-modification-time", "-m"), ("--verbose", "-v"), ("--quiet", "-q"),
    ("--null", "-0"), ("--no-absolute-filenames", "-m"), ("--format=", "-H"), ("--file=", "-F"), ("--directory=", "-D"),
];

pub async fn cpio(ctx: &Ctx, flags: Flags, words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let has = |c| flags.iter().any(|f| f.0 == c);
    let value = |c| flags.iter().rfind(|f| f.0 == c).map(|f| f.1.clone());
    let usage = || crate::table::how_to("cpio");
    let does: Vec<char> = "oitp".chars().filter(|c| has(*c)).collect();
    let does = match does[..] {
        [one] => one,
        // Only lists it, as others do.
        ['i', 't'] => 't',
        _ => return Err(format!("cpio: one of -o, -i, -t and -p. {}", usage())),
    };
    let format = match value('H').as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("newc") => Format::Newc,
        Some("odc") => Format::Odc,
        // It sees by itself what it is.
        Some(_) if matches!(does, 'i' | 't') => Format::Newc,
        Some("crc") => return Err("cpio: crc is only read here. -H newc writes the same without sums".into()),
        Some(other) => return Err(format!("cpio: there is no form {other} here, only newc and odc")),
    };
    let base = ctx.find(&ctx.whole(&value('D').unwrap_or_default())).await?;
    if !base.is_folder() {
        return Err(says(&base.path, &Fault::NotAFolder));
    }
    // The archive itself is named from where one is.
    let file = value('F').filter(|f| f != "-").map(|f| ctx.whole(&f));
    let there = Ctx { folder: base.path.clone(), ..ctx.clone() };
    let tells = has('v');
    let mut names = words.into_iter().map(|w| w.text);
    if matches!(does, 'i' | 't') {
        let (input, from) = match file {
            Some(file) => {
                let file = ctx.find(&file).await?;
                (Files::large(ctx, &file)?, Some(file.path))
            }
            None => (input.ok_or_else(|| format!("cpio: which archive? {}", usage()))?, None),
        };
        let names: Vec<String> = names.collect();
        let mut out = Taking {
            ctx: there, used: vec![false; names.len()], names, to: base.path, from, lists: does == 't', folders: has('d'), over: has('u'), tells, quiet: has('q') || ctx.sure, known: String::new(), rows: Vec::new(),
            files: 0, bytes: 0, told: 0, twins: Vec::new(),
        };
        let streams = out.lists || tells;
        let work = Work::on(async move |tap: Tap| {
            let result = out.take(input, &tap).await;
            out.end(result, &tap).await
        });
        return if streams { Ok(work) } else { at_once(work).await };
    }
    let input = input.ok_or_else(|| format!("cpio: the names of the files come through the pipe: find . | cpio -{does}. {}", usage()))?;
    let list = List { input, rest: Vec::new(), zeros: has('0'), ended: false };
    if does == 'o' {
        if names.next().is_some() {
            return Err(format!("cpio: too many words: -o gets its names through the pipe. {}", usage()));
        }
        let told = Names::default();
        let bytes = {
            let told = told.clone();
            Work::on(async move |tap| give(&there, list, format, &told, &tap).await)
        };
        return match file {
            Some(to) => {
                let ctx = Ctx { sure: ctx.sure || has('q'), ..ctx.clone() };
                store(&ctx, bytes, &to, told, tells, true).await
            }
            None => Ok(bytes),
        };
    }
    let (Some(to), None) = (names.next(), names.next()) else { return Err(format!("cpio: into which folder? {}", usage())) };
    let to = there.whole(&to);
    let mut out = Taking {
        ctx: there, used: Vec::new(), names: Vec::new(), to, from: None, lists: false, folders: has('d'), over: has('u'), tells, quiet: has('q') || ctx.sure, known: String::new(), rows: Vec::new(), files: 0, bytes: 0, told: 0,
        twins: Vec::new(),
    };
    let work = Work::on(async move |tap: Tap| {
        let result = out.pass(list, &tap).await;
        out.end(result, &tap).await
    });
    if tells { Ok(work) } else { at_once(work).await }
}

/// While names still come through the pipe it would be taken for a fault of whoever sends them, so this says who it was.
fn fault(ctx: &Ctx, why: String) {
    let is_named = why.starts_with("cpio: ");
    ctx.fault(if is_named { why } else { format!("cpio: {why}") });
    ctx.code(1);
}

/// Names as they come, each on its line.
struct List {
    input: Input,
    rest: Vec<u8>,
    /// A zero byte ends one, too. `find` here has one name on a line, also with -print0.
    zeros: bool,
    ended: bool,
}

impl List {
    async fn next(&mut self, ctx: &Ctx) -> Res<Option<String>> {
        loop {
            let end = self.rest.iter().position(|b| *b == b'\n' || self.zeros && *b == 0);
            let name: Vec<u8> = match end {
                Some(i) => self.rest.drain(..=i).take(i).collect(),
                None if self.ended && self.rest.is_empty() => return Ok(None),
                None if self.ended => core::mem::take(&mut self.rest),
                None => {
                    if self.rest.len() > LONGEST {
                        return Err("cpio: these are no names of files, each on a line of its own".into());
                    }
                    match self.input.next().await? {
                        Some(batch) => self.rest.extend(batch.bytes()),
                        None => self.ended = true,
                    }
                    continue;
                }
            };
            let name = text::decode(&name);
            let name = name.trim_end_matches('\r');
            if name.len() > LONGEST {
                fault(ctx, "cpio: a name is too long: left out".into());
            } else if !name.is_empty() {
                return Ok(Some(name.into()));
            }
        }
    }

    /// The next one that is there, and what it is called in the archive.
    async fn found(&mut self, ctx: &Ctx) -> Res<Option<(Found, String)>> {
        while let Some(name) = self.next(ctx).await? {
            let shown = plain(&name);
            let shown = match shown.trim_start_matches('/') {
                "" => ".",
                name => name,
            };
            if shown.split('/').any(|p| p == "..") {
                fault(ctx, format!("{name}: leads out of its folder: left out. -D names another one"));
                continue;
            }
            match ctx.find(&ctx.whole(&name)).await {
                Ok(found) => return Ok(Some((found, shown.trim_end_matches('/').into()))),
                Err(why) => fault(ctx, why),
            }
        }
        Ok(None)
    }
}

struct Packs(Option<Cpio>);

impl Shape for Packs {
    fn head(&mut self, name: &str, f: &Found) -> Res<Vec<u8>> {
        let size = if f.is_folder() { 0 } else { f.entry.size };
        self.0.as_mut().and_then(|c| c.begin(name, f.is_folder(), size, f.entry.time)).ok_or_else(|| format!("{name}: is too large for this form of cpio"))
    }

    fn end(&mut self, _: &str, size: u64) -> Res<Vec<u8>> {
        Ok(self.0.as_mut().map(|c| c.end(size)).unwrap_or_default())
    }
}

async fn give(ctx: &Ctx, mut list: List, format: Format, told: &Names, tap: &Tap) -> Res<()> {
    let mut packs = Packs(Some(Cpio::new(format)));
    while let Some((f, name)) = list.found(ctx).await? {
        if f.is_folder() {
            told.borrow_mut().push(format!("{name}/"));
            tap.give(Batch::Bytes(packs.head(&name, &f)?)).await;
        } else if format == Format::Newc && f.entry.size > u32::MAX.into() {
            fault(ctx, format!("{name}: is larger than 4 GB: left out. -H odc has room for 8"));
        } else if f.entry.size >> 33 != 0 {
            fault(ctx, format!("{name}: is larger than 8 GB: left out. tar has room for it"));
        } else {
            add(ctx, &mut packs, &f, &name, told, tap).await?;
        }
        pause().await;
    }
    tap.give(Batch::Bytes(packs.0.take().map(Cpio::finish).unwrap_or_default())).await;
    Ok(())
}

/// Where a file is to go, and whether there is one.
type Place = (String, bool);

/// Puts files into a folder, out of an archive or from elsewhere.
struct Taking {
    ctx: Ctx,
    /// Only these, and which of them there were.
    names: Vec<String>,
    used: Vec<bool>,
    to: String,
    from: Option<String>,
    lists: bool,
    /// Makes folders that are missing.
    folders: bool,
    /// Also over what is newer.
    over: bool,
    tells: bool,
    quiet: bool,
    /// This folder is there.
    known: String,
    rows: Vec<String>,
    files: usize,
    bytes: u64,
    told: u64,
    /// Files that are to get the bytes of another one, that comes later.
    twins: Vec<((u64, u64), Member)>,
}

impl Taking {
    async fn say(&mut self, tap: &Tap) {
        if !self.rows.is_empty() {
            tap.rows(core::mem::take(&mut self.rows)).await;
        }
    }

    async fn end(&mut self, result: Res<()>, tap: &Tap) -> Res<()> {
        if self.files > 0 {
            let settled = self.ctx.settle(&self.to).await;
            if result.is_err() {
                self.ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{} done, then:", text::count(self.files, "file")))]));
            } else {
                settled?;
            }
        }
        if result.is_ok() && !(self.lists || self.tells || self.quiet) {
            self.rows.push(format!("{}, {}", text::count(self.files, "file"), text::size(self.bytes)));
        }
        self.say(tap).await;
        result
    }

    fn progress(&mut self, n: usize) {
        self.bytes += n as u64;
        self.ctx.port.borrow_mut().progress.bytes = self.bytes;
        if self.bytes >= self.told + TELL {
            self.told = self.bytes;
            self.ctx.status(format!("{}  {}", text::count(self.files, "file"), text::size(self.bytes)));
        }
    }

    async fn pen(&self, name: &str, (to, over): &Place) -> Pen {
        {
            let progress = &mut self.ctx.port.borrow_mut().progress;
            (progress.name, progress.files, progress.size) = (path::name(name).into(), self.files, 0);
        }
        Pen::on(&self.ctx, to, *over, piece(to)).await
    }

    /// The folder in which something is to lie.
    async fn lies(&mut self, folder: &str) -> Res<bool> {
        if self.folders {
            way(&self.ctx, folder, &mut self.known).await?;
        } else if folder != self.known {
            if !self.ctx.look(folder).await?.is_some_and(|f| f.is_folder()) {
                return Ok(false);
            }
            self.known = folder.into();
        }
        Ok(true)
    }

    /// Where this file may go. `None`: nowhere, that was said, or it is a folder and there now.
    async fn place(&mut self, name: &str, below: Option<&str>, is_folder: bool, time: u64) -> Res<Option<Place>> {
        let ctx = self.ctx.clone();
        let Some(below) = below else {
            fault(&ctx, format!("{name}: leads out of its folder: left out"));
            return Ok(None);
        };
        if below.is_empty() {
            if is_folder {
                let to = self.to.clone();
                if !self.lies(&to).await? {
                    return Err(says(&to, &Fault::NotFound));
                }
            }
            return Ok(None);
        }
        if !below.split('/').all(is_name) {
            fault(&ctx, format!("{name}: no file here can have this name: left out"));
            return Ok(None);
        }
        let to = path::join(&self.to, below);
        let missing = || fault(&ctx, format!("{name}: its folder isn't there: left out. -d makes it"));
        // It may be that a folder can't be made because a file has its name. All others go on.
        match self.lies(path::parent(&to)).await {
            Ok(true) => (),
            Ok(false) => {
                missing();
                return Ok(None);
            }
            Err(why) => {
                fault(&ctx, why);
                return Ok(None);
            }
        }
        let old = ctx.look(&to).await?;
        if is_folder {
            match old {
                Some(f) if !f.is_folder() => fault(&ctx, says(&to, &Fault::NotAFolder)),
                Some(_) => (),
                None => ctx.make_folder(&to).await.map_err(|f| says(&to, &f))?,
            }
            return Ok(None);
        }
        let Some(old) = old else { return Ok(Some((to, false))) };
        if old.is_folder() {
            fault(&ctx, says(&old.path, &Fault::IsAFolder));
        } else if self.from.as_ref().is_some_and(|from| path::same(from, &old.path)) {
            fault(&ctx, format!("{name}: is the archive itself: left out"));
        } else if !self.over && old.entry.time >= time {
            ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("{name}: the one that is there is as new, or newer: it stays. -u replaces it"))]));
        } else {
            return Ok(Some((old.path, true)));
        }
        Ok(None)
    }

    async fn take(&mut self, mut input: Input, tap: &Tap) -> Res<()> {
        let from = self.from.clone().unwrap_or_default();
        input = unpacked(input, &from).await?;
        let zone = self.ctx.now(|w| w.zone()).await;
        let mut archive = Uncpio::new();
        let mut goes: Option<(Box<Pen>, String)> = None;
        // The same file under other names.
        let mut also: Vec<(String, Place)> = Vec::new();
        let result = async {
            loop {
                match archive.step().map_err(|why| wrong(&from, why))? {
                    Next::More => {
                        self.say(tap).await;
                        match input.next().await? {
                            Some(batch) => archive.add(&batch.bytes()),
                            None => archive.end(),
                        }
                    }
                    Next::Member { member, twin } => {
                        let is_wanted = self.wants(&member.name);
                        if self.lists {
                            if is_wanted {
                                self.list(&member, zone);
                            }
                            continue;
                        }
                        let mut all = Vec::new();
                        if let Some(twin) = twin {
                            if member.size == 0 {
                                if is_wanted {
                                    if self.twins.len() == MOST_TWINS {
                                        return Err(wrong(&from, format!("more than {MOST_TWINS} files in it only have the bytes of another one")));
                                    }
                                    self.twins.push((twin, member));
                                }
                                continue;
                            }
                            all.extend(self.twins.extract_if(.., |t| t.0 == twin).map(|t| t.1));
                        }
                        if is_wanted {
                            all.push(member);
                        }
                        for m in all {
                            if let Some(place) = self.begin(&m).await? {
                                also.push((m.name, place));
                            }
                        }
                        if !also.is_empty() {
                            let (name, place) = also.remove(0);
                            goes = Some((Box::new(self.pen(&name, &place).await), place.0));
                        }
                    }
                    Next::Data(data) => {
                        if let Some((pen, _)) = &mut goes {
                            pen.add(data).await?;
                            let n = data.len();
                            self.progress(n);
                        }
                    }
                    Next::End => {
                        if let Some((pen, _)) = &mut goes {
                            pen.finish().await?;
                            self.files += 1;
                        }
                        if let Some((_, whole)) = goes.take() {
                            for (name, place) in core::mem::take(&mut also) {
                                self.copy(&whole, &name, &place).await?;
                            }
                        }
                    }
                    Next::Over => return Ok(()),
                }
            }
        }
        .await;
        if result.is_err() && let Some((pen, _)) = &mut goes {
            pen.give_up().await;
        }
        result?;
        // They are empty, all of them.
        for (_, m) in core::mem::take(&mut self.twins) {
            if let Some(place) = self.begin(&m).await? {
                self.pen(&m.name, &place).await.finish().await?;
                self.files += 1;
            }
        }
        let mut missing: Vec<String> = self.names.iter().zip(&self.used).filter(|(_, used)| !**used).map(|(name, _)| format!("{name} isn't in it. -t lists what is")).collect();
        if missing.len() == self.used.len() && let Some(why) = missing.pop() {
            return Err(why);
        }
        missing.into_iter().for_each(|why| fault(&self.ctx, why));
        Ok(())
    }

    fn wants(&mut self, name: &str) -> bool {
        let mut wanted = self.names.is_empty();
        for (_, used) in self.names.iter().zip(&mut self.used).filter(|(n, _)| path::fits(n, name) || is_meant(name, n)) {
            (*used, wanted) = (true, true);
        }
        wanted
    }

    fn list(&mut self, m: &Member, zone: Zone) {
        let time = zone.local(m.time);
        let name = m.path().filter(|p| !p.is_empty()).unwrap_or_else(|| m.name.chars().map(|c| if c.is_control() { '?' } else { c }).collect());
        let (size, name) = match m.kind {
            Kind::File => (text::size(m.size), name),
            Kind::Folder => ("folder".into(), name + "/"),
            Kind::Link => ("link".into(), name),
            Kind::Other => ("device".into(), name),
        };
        self.rows.push(if self.tells { format!("{size:>6}  {} {}  {name}", text::date(time), text::clock(time)) } else { name });
    }

    async fn begin(&mut self, m: &Member) -> Res<Option<Place>> {
        let path = m.path();
        let name: String = path.clone().filter(|p| !p.is_empty()).unwrap_or_else(|| m.name.chars().filter(|c| !c.is_control()).collect());
        let why = match m.kind {
            Kind::Link => "is a link, which there isn't here",
            Kind::Other => "is no file",
            _ => "",
        };
        if !why.is_empty() {
            fault(&self.ctx, format!("{name}: {why}: left out"));
            return Ok(None);
        }
        let place = self.place(&name, path.as_deref(), m.kind == Kind::Folder, m.time).await?;
        if self.tells && place.is_some() {
            self.rows.push(name);
        }
        Ok(place)
    }

    async fn copy(&mut self, from: &str, name: &str, place: &Place) -> Res<()> {
        let input = Files::large(&self.ctx, &self.ctx.find(from).await?)?;
        let mut pen = self.pen(name, place).await;
        let ctx = self.ctx.clone();
        let result = pour(&ctx, input, &mut pen, path::name(name), async || ()).await;
        if result.is_err() {
            pen.give_up().await;
        }
        self.bytes += result?;
        self.files += 1;
        Ok(())
    }

    async fn pass(&mut self, mut list: List, tap: &Tap) -> Res<()> {
        let ctx = self.ctx.clone();
        let to = self.to.clone();
        if !self.lies(&to).await? {
            return Err(format!("{}. -d makes it", says(&to, &Fault::NotFound)));
        }
        while let Some((f, name)) = list.found(&ctx).await? {
            if path::inside(&f.path, &to).is_some() {
                // Else it would find its own files again and again.
                if f.path != to {
                    fault(&ctx, format!("{name}: is in the folder where all goes: left out"));
                }
                continue;
            }
            let below = Member { name: name.clone(), kind: Kind::File, size: 0, time: 0 }.path();
            if let Some(place) = self.place(&name, below.as_deref(), f.is_folder(), f.entry.time).await? {
                match self.copy(&f.path, &name, &place).await {
                    Ok(()) if self.tells => self.rows.push(name),
                    Ok(()) => (),
                    Err(why) => fault(&ctx, why),
                }
            }
            self.say(tap).await;
            pause().await;
        }
        Ok(())
    }
}
