//! What goes on beside the panes: each has a port of its own, and what it asks of the `World` goes through the one of the shell when that is free.

use crate::{
    commands::{Done, ENDED, Fresh, put, remove_tree},
    pack, path,
    streams::Files,
    text, unzip,
    work::{Ctx, Found, Out, Port, Res, pause, says},
};
use alloc::{
    boxed::Box,
    collections::VecDeque,
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use core::{
    cell::{Cell, RefCell},
    mem::take,
    pin::Pin,
    task::{Context, Poll},
};
use luneo_beam_home::{Entry, Kind};

/// Entries that are looked at in one turn.
const AT_ONCE: usize = 800;
/// Folders that still have their turn, of one that is counted.
const MOST_FOLDERS: usize = 20_000;
/// How fast it goes is said anew so often.
const SPEED: u64 = 1_000_000;

pub struct Side<T> {
    pub ctx: Ctx,
    flow: Pin<Box<dyn Future<Output = T>>>,
    /// What the shell's port knows of its files that aren't whole yet: they go away with the commander, however that ends.
    unfinished: Vec<String>,
}

impl<T> Side<T> {
    pub fn new<F: Future<Output = T> + 'static>(main: &Ctx, make: impl FnOnce(Ctx) -> F) -> Self {
        let mut port = Port::default();
        port.now = main.port.borrow().now;
        let ctx = Ctx { port: Rc::new(RefCell::new(port)), folder: main.folder.clone(), columns: main.columns, screen: true, shown: true, ..Ctx::default() };
        Self { flow: Box::pin(make(ctx.clone())), ctx, unfinished: Vec::new() }
    }

    pub fn turn(&mut self, main: &Ctx, context: &mut Context) -> Poll<T> {
        self.ctx.port.borrow_mut().now = main.port.borrow().now;
        let done = self.flow.as_mut().poll(context);
        let (port, main) = (&mut *self.ctx.port.borrow_mut(), &mut *main.port.borrow_mut());
        if port.unfinished != self.unfinished {
            main.unfinished.retain(|p| !self.unfinished.contains(p));
            main.unfinished.extend(port.unfinished.iter().cloned());
            self.unfinished = port.unfinished.clone();
        }
        port.lend(main);
        done
    }
}

/// Files and bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub files: usize,
    pub bytes: u64,
}

/// Adds up what is in these, and says in between how far it is. A folder that can't be read counts as empty.
pub async fn count(ctx: &Ctx, starts: &[Found], sum: &Cell<Sum>) {
    let mut folders = Vec::new();
    let add = |path: String, is_folder: bool, size: u64, folders: &mut Vec<String>| {
        if !is_folder {
            let old = sum.get();
            sum.set(Sum { files: old.files + 1, bytes: old.bytes.saturating_add(size) });
        } else if folders.len() < MOST_FOLDERS {
            folders.push(path);
        }
    };
    for (i, f) in starts.iter().enumerate() {
        add(if f.is_folder() { f.path.clone() } else { String::new() }, f.is_folder(), f.entry.size, &mut folders);
        if i % AT_ONCE == AT_ONCE - 1 {
            pause().await;
        }
    }
    while let Some(folder) = folders.pop() {
        for (i, e) in ctx.list(&folder).await.unwrap_or_default().into_iter().enumerate() {
            let is_folder = e.kind == Kind::Folder;
            add(if is_folder { path::join(&folder, &e.name) } else { String::new() }, is_folder, e.size, &mut folders);
            if i % AT_ONCE == AT_ONCE - 1 {
                pause().await;
            }
        }
    }
}

/// An archive that somebody looks into, and what was marked there.
#[derive(Clone)]
pub struct Packed {
    pub file: Found,
    pub is_tar: bool,
    pub base: String,
    pub names: Vec<String>,
}

pub enum What {
    Copy,
    Move,
    Delete,
    Unpack(Packed),
    /// Into a new .zip.
    Pack,
}

impl What {
    pub fn name(&self) -> &'static str {
        match self {
            What::Copy => "Copy",
            What::Move => "Move",
            What::Delete => "Delete",
            What::Unpack(_) => "Unpack",
            What::Pack => "Pack",
        }
    }
}

pub struct Job {
    pub what: What,
    pub begun: u64,
    /// The folder that all of it is in.
    pub origin: String,
    /// Until it begins.
    from: Vec<Found>,
    /// Into this folder, or to this path.
    pub to: String,
    pub is_folder: bool,
    /// What it is about, for people.
    pub title: String,
    side: Option<Side<Res<()>>>,
    pub paused: bool,
    pub sum: Rc<Cell<Sum>>,
    /// All of it was counted.
    pub counted: Rc<Cell<bool>>,
    /// When the speed was measured last, with how many bytes, and what it was.
    measured: (u64, u64),
    pub speed: u64,
}

/// How one went.
pub struct Ended {
    pub job: Job,
    pub words: String,
    /// It isn't as somebody wanted it.
    pub wrong: bool,
}

impl Job {
    pub fn new(what: What, title: String, from: Vec<Found>, to: String, is_folder: bool) -> Self {
        let origin = from.first().map_or("/", |f| path::parent(&f.path)).into();
        Self { what, begun: 0, origin, from, to, is_folder, title, side: None, paused: false, sum: Rc::default(), counted: Rc::default(), measured: (0, 0), speed: 0 }
    }

    /// What is done of the file that has its turn, and of all.
    pub fn progress(&self) -> crate::work::Progress {
        self.side.as_ref().map(|s| s.ctx.port.borrow().progress.clone()).unwrap_or_default()
    }

    /// Of a hundred.
    pub fn percent(&self) -> Option<u64> {
        let (all, done) = (self.sum.get(), self.progress());
        let share = |part: u64, all: u64| part.saturating_mul(100).checked_div(all).map(|p| p.min(100));
        if !self.counted.get() { None } else if matches!(self.what, What::Delete) { share(done.files as u64, all.files as u64) } else { share(done.bytes, all.bytes) }
    }

    /// Seconds that are left.
    pub fn left(&self) -> Option<u64> {
        let left = self.sum.get().bytes.checked_sub(self.progress().bytes).filter(|_| self.counted.get())?;
        left.checked_div(self.speed)
    }

    fn begin(&mut self, main: &Ctx) {
        let (from, to, is_folder, sum, counted) = (take(&mut self.from), self.to.clone(), self.is_folder, self.sum.clone(), self.counted.clone());
        let counts = async move |ctx: &Ctx, from: &[Found]| {
            count(ctx, from, &sum).await;
            counted.set(true);
            sum.get()
        };
        self.side = Some(match &self.what {
            What::Copy | What::Move => {
                let moves = matches!(self.what, What::Move);
                Side::new(main, async move |ctx: Ctx| {
                    let all = counts(&ctx, &from).await;
                    if !moves {
                        has_room(&ctx, &to, is_folder, all.bytes).await?;
                    }
                    let mut done = Done { fresh: Some(Fresh::default()), ..Done::default() };
                    let folder = is_folder.then(|| to.clone());
                    put(&ctx, moves, from, folder, to, &mut done).await?;
                    ctx.port.borrow_mut().progress.files = done.files;
                    Ok(())
                })
            }
            What::Delete => Side::new(main, async move |ctx: Ctx| {
                counts(&ctx, &from).await;
                for f in from {
                    if let Err(why) = remove_tree(&ctx, &f).await {
                        ctx.fault(why);
                    }
                }
                Ok(())
            }),
            What::Pack => Side::new(main, async move |ctx: Ctx| {
                counts(&ctx, &from).await;
                let base = from.first().map_or("/", |f| path::parent(&f.path)).into();
                pack::make(&ctx, pack::Make { files: from, base, to: Some(to), zip: true, packed: false, tells: false, sure: false }).await?;
                Ok(())
            }),
            What::Unpack(packed) => {
                let packed = packed.clone();
                Side::new(main, move |ctx: Ctx| async move { unpack(&ctx, packed, to).await })
            }
        });
    }

    fn measure(&mut self, now: u64) {
        let bytes = self.progress().bytes;
        let (then, before) = self.measured;
        if then == 0 {
            self.measured = (now, bytes);
        } else if now >= then + SPEED {
            let new = bytes.saturating_sub(before).saturating_mul(1_000_000) / (now - then);
            // Not every piece takes the same time.
            self.speed = if self.speed == 0 { new } else { (self.speed * 2 + new) / 3 };
            self.measured = (now, bytes);
        }
    }

    /// What it wants to know: the words and the buttons.
    fn question(&self) -> Option<(String, Vec<String>)> {
        let out = take(&mut self.side.as_ref()?.ctx.port.borrow_mut().out);
        out.into_iter().rev().find_map(|o| if let Out::Question { text, buttons } = o { Some((text, buttons)) } else { None })
    }

    fn ended(self, result: Res<()>) -> Ended {
        let (faults, files) = self.side.as_ref().map_or((Vec::new(), 0), |s| {
            let port = &mut *s.ctx.port.borrow_mut();
            (take(&mut port.faults), port.progress.files)
        });
        let done = match self.what {
            What::Copy => "copied",
            What::Move => "moved",
            What::Delete => "deleted",
            What::Unpack(_) => "unpacked",
            What::Pack => "packed",
        };
        let how = |n: usize| if n == 0 { format!("Nothing {done}") } else { format!("{} {done}", text::count(n, if matches!(self.what, What::Delete) { "name" } else { "file" })) };
        let (words, wrong) = match (result, faults.first()) {
            (Err(why), _) if why == ENDED => (format!("Stopped. {}", how(files)), false),
            (Err(why), _) => (why, true),
            (Ok(()), Some(first)) if faults.len() == 1 => (first.clone(), true),
            (Ok(()), Some(first)) => (format!("{first}. And {} more like this", faults.len() - 1), true),
            (Ok(()), None) => (if matches!(self.what, What::Pack) { format!("{} is packed", path::name(&self.to)) } else { how(files) }, false),
        };
        Ended { job: self, words, wrong }
    }
}

/// Somebody is asked before the disk is full. What is replaced makes room, so it may fit in the end.
async fn has_room(ctx: &Ctx, to: &str, is_folder: bool, bytes: u64) -> Res<()> {
    let folder = String::from(if is_folder { to } else { path::parent(to) });
    // Not everybody can say it.
    let Ok(room) = ctx.world(move |w| w.room(&folder)).await else { return Ok(()) };
    if room.free < bytes && !room.about {
        let words = format!("{} are to be copied, and there is room for {}.", text::size(bytes), text::size(room.free));
        if ctx.ask(words, &["Stop", "Copy anyway"]).await == 0 {
            return Err(ENDED.into());
        }
    }
    Ok(())
}

pub async fn unpack(ctx: &Ctx, packed: Packed, to: String) -> Res<()> {
    let part = unzip::Part { base: packed.base, names: packed.names.into_iter().collect() };
    if packed.is_tar {
        let input = Files::large(ctx, &packed.file)?;
        let take = pack::Take { names: Vec::new(), to, from: Some(packed.file.path), lists: false, out: false, keep: false, tells: false, sure: false, part: Some(part), looks: None };
        pack::take(ctx, input, take).await?;
    } else {
        unzip::unzip(ctx, &packed.file, unzip::Wanted { names: Vec::new(), to, sure: false, part: Some(part) }).await?;
    }
    ctx.port.borrow_mut().progress.files += 1;
    Ok(())
}

#[derive(Default)]
pub struct Jobs {
    /// The first one is at work.
    pub all: VecDeque<Job>,
    pub ended: Vec<Ended>,
    pub question: Option<(String, Vec<String>)>,
    /// Takes away what a job left that was stopped.
    tidy: Option<Side<()>>,
}

impl Jobs {
    pub fn turn(&mut self, main: &Ctx, context: &mut Context) {
        if let Some(tidy) = &mut self.tidy {
            if tidy.turn(main, context).is_ready() {
                self.tidy = None;
            }
            return;
        }
        let Some(job) = self.all.front_mut().filter(|j| !j.paused) else { return };
        if job.side.is_none() {
            job.begun = main.port.borrow().now;
            job.begin(main);
        }
        job.measure(main.port.borrow().now);
        let Some(side) = &mut job.side else { return };
        match side.turn(main, context) {
            Poll::Ready(result) => {
                self.question = None;
                self.ended.extend(self.all.pop_front().map(|job| job.ended(result)));
            }
            Poll::Pending if self.question.is_none() => self.question = job.question(),
            Poll::Pending => (),
        }
    }

    pub fn answer(&mut self, choice: usize) {
        self.question = None;
        if let Some(side) = self.all.front().and_then(|j| j.side.as_ref()) {
            side.ctx.port.borrow_mut().answer = Some(choice);
        }
    }

    /// Ends one of them. What is copied stays; of the file that has its turn nothing does.
    pub fn stop(&mut self, main: &Ctx, at: usize) {
        let Some(job) = self.all.remove(at) else { return };
        if at == 0 {
            self.question = None;
        }
        let left: Vec<String> = job.side.as_ref().map(|s| s.ctx.port.borrow().unfinished.clone()).unwrap_or_default();
        if !left.is_empty() {
            main.port.borrow_mut().unfinished.retain(|p| !left.contains(p));
            self.tidy = Some(Side::new(main, async move |ctx: Ctx| {
                ctx.port.borrow_mut().unfinished = left.clone();
                for path in left {
                    // What was copied before it is to stay.
                    let _ = ctx.settle(&path).await;
                    // Nobody has it any more, or nobody can take it away.
                    let _ = ctx.remove(&path).await;
                }
                ctx.port.borrow_mut().unfinished.clear();
            }));
        }
        self.ended.push(job.ended(Err(ENDED.into())));
    }

    pub fn stop_all(&mut self, main: &Ctx) {
        while !self.all.is_empty() {
            self.stop(main, 0);
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.all.is_empty() || self.tidy.is_some()
    }
}

/// A folder in an archive, as if it were one of the card.
pub async fn look_into(ctx: &Ctx, file: &Found, is_tar: bool) -> Res<Vec<Member>> {
    if !is_tar {
        let all = unzip::look(ctx, file).await?;
        return Ok(all.into_iter().map(|e| Member { size: e.size as u64, name: e.name, is_folder: false, time: 0 }).collect());
    }
    let all: Rc<RefCell<Vec<luneo_beam_zip::tar::Member>>> = Rc::default();
    let input = Files::large(ctx, file)?;
    let take_ = pack::Take { names: Vec::new(), to: String::new(), from: Some(file.path.clone()), lists: true, out: false, keep: false, tells: false, sure: true, part: None, looks: Some(all.clone()) };
    let mut input = pack::take(ctx, input, take_).await?;
    while input.next().await?.is_some() {}
    let all = all.take();
    Ok(all.into_iter().map(|m| Member { is_folder: m.kind == luneo_beam_zip::tar::Kind::Folder, name: m.name, size: m.size, time: m.time }).collect())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Member {
    /// With its folders.
    pub name: String,
    pub size: u64,
    pub time: u64,
    pub is_folder: bool,
}

/// Whether it is an archive that can be looked into, and if so, whether a .tar.
pub fn is_archive(name: &str) -> Option<bool> {
    let name = name.to_ascii_lowercase();
    if name.ends_with(".zip") { Some(false) } else { [".tar", ".tgz", ".tar.gz"].iter().any(|e| name.ends_with(e)).then_some(true) }
}

/// The title of a job: the only name, or how many there are.
pub fn title(all: usize, first: &Entry) -> String {
    if all == 1 { first.name.to_string() } else { format!("{all} names") }
}

/// Whether this path can be gone to.
pub async fn is_there(ctx: &Ctx, path: &str) -> Res<Found> {
    let found = ctx.find(path).await?;
    if found.is_folder() || is_archive(path).is_some() { Ok(found) } else { Err(says(path, &luneo_beam_home::Fault::NotAFolder)) }
}
