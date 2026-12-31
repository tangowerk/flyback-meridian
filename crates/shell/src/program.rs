//! Tools: programs for this processor that people have brought (docs/tools.md). The kernel runs one with walls around it (crates/process); here is what it sees
//! of the world: its input and its words go where those of a command go, and each of its wishes for a file is looked at first.
//!
//! What it may do without being asked: everything about files and folders that stand as words on its command line, what comes through the pipe, a folder of its
//! own (`$HOME` for it), files in `/tmp` that it makes itself, and the names in the folder that one is in. Everything else a person has to allow once, as with
//! apps, for this one program. Beam's own files, other people's data beside it, and what runs by itself it never gets to write.
//!
//! As soon as it wants every key, or puts letters at places of its own, it gets the whole screen as a terminal (call.rs).

use crate::{
    call::{self, Call, Did},
    path,
    safe::Writer,
    script::Env,
    streams::{Batch, Input, Step, Stream, Tap, Work},
    text,
    work::{Ctx, Out, Res, says},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::{cell::Cell, future::poll_fn, mem::take, task::Poll::{Pending, Ready}};
use beam_app::reach;
use luneo_beam_home::{Entry as Node, Fault, Kind as NodeKind, Look, places, process::{self, Begin, End, Entry, Kind, Mode, News, Reply, Want, errno}};
use luneo_beam_tty::{Held, Key, Kind as Speech, Terminal};
use sha2::{Digest, Sha256};

/// Where each has a folder of its own.
const OWN: &str = "/home/tools";
const PIECE: usize = 32 << 10;
/// Programs that ran last, so that a loop doesn't read them from the card again and again.
const KEPT: usize = 4;
const MOST_KEPT: usize = 4 << 20;
/// Of what it said, for a screen that only begins now.
const MOST_SAID: usize = 4096;
/// Pictures of the screen, at most so often.
const FRAME: u64 = 16_666;
/// Whoever only asks whether there is something in the pipe leaves time for it to come.
const PIPE_US: u64 = 5_000;
const STOPPED: i32 = 130;

const MENU: &[&str] = &["End it", "Go on"];
const MAY: &[&str] = &["Always", "Not now", "Never"];

/// A program that was read, and what file that was.
pub struct Known {
    path: String,
    size: u64,
    time: u64,
    file: Arc<Vec<u8>>,
}

/// Runs it to its end: its exit code. `env`: where its words go.
pub async fn run(env: &Env, path: String, words: Vec<String>, values: Vec<String>, input: Option<Input>) -> Res<i32> {
    let ctx = env.ctx();
    let file = read(&ctx, &path).await?;
    let person = env.people(input.is_some());
    let name = path::name(&path).to_string();
    let own = path::join(OWN, &name.to_lowercase());
    let named = named(&ctx, &words[1..]);
    let begin = Begin { values: surround(&ctx, values, &own, person).await, words, folder: ctx.folder.clone(), person, size: size(&ctx), now: ctx.now(|w| w.now()).await, seed: [0; 32] };
    let start = file.clone();
    let id = ctx.world(move |w| w.start_tool(&start, &begin)).await.map_err(|f| format!("{name}: {f}"))?;
    let code = Rc::new(Cell::new(0));
    let tool = Tool {
        held: Running(id, ctx.clone()),
        env: env.clone(),
        name,
        own,
        named,
        made: Vec::new(),
        file,
        may: None,
        person,
        input,
        mode: Mode::default(),
        said: Vec::new(),
        escape: Escape::Text,
        errors: Vec::new(),
        screen: None,
        writers: Vec::new(),
        ctx,
    };
    let end = code.clone();
    let work = Work::on(move |tap| async move {
        end.set(tool.drive(tap).await?);
        Ok(())
    });
    env.deliver(Box::new(Talk(work, person[1])), "").await?;
    Ok(code.get())
}

/// Columns and rows of its terminal: as with other computers, but in a smaller one of somebody elsewhere all of it is seen, with the line below that has the
/// key to end it. What was written for 24 lines gets them, and that line has to go.
fn size(ctx: &Ctx) -> (u16, u16) {
    let Some((columns, rows)) = ctx.port.borrow().terminal else { return (80, 25) };
    let rows = if rows == 24 { 24 } else { rows.saturating_sub(1) };
    (columns.clamp(20, 80) as u16, rows.clamp(5, 25) as u16)
}

async fn read(ctx: &Ctx, path: &str) -> Res<Arc<Vec<u8>>> {
    let entry = ctx.find(path).await?.entry;
    if entry.size > process::MOST_FILE as u64 {
        return Err(format!("{}: is too large for a program", path::shown(path)));
    }
    {
        let port = ctx.port.borrow();
        if let Some(known) = port.programs.iter().find(|k| k.path == path && k.size == entry.size && k.time == entry.time && entry.time > 0) {
            return Ok(known.file.clone());
        }
    }
    let mut file = Vec::with_capacity(entry.size as usize);
    while (file.len() as u64) < entry.size {
        let some = ctx.read(path, file.len() as u64, PIECE.min(entry.size as usize - file.len())).await?;
        if some.is_empty() {
            break;
        }
        file.extend(some);
    }
    let file = Arc::new(file);
    let mut port = ctx.port.borrow_mut();
    port.programs.retain(|k| k.path != path);
    if file.len() <= MOST_KEPT {
        port.programs.push(Known { path: path.into(), size: entry.size, time: entry.time, file: file.clone() });
    }
    while port.programs.len() > KEPT || port.programs.iter().map(|k| k.file.len()).sum::<usize>() > MOST_KEPT {
        port.programs.remove(0);
    }
    Ok(file)
}

/// Whatever of its words could be a path: `a.txt`, `--out=a.txt`, `-oa.txt`.
fn named(ctx: &Ctx, words: &[String]) -> Vec<String> {
    let mut all = Vec::new();
    for word in words {
        let short = word.strip_prefix('-').filter(|w| !w.starts_with('-')).and_then(|w| w.char_indices().nth(1).map(|(i, _)| &w[i..]));
        for path in [Some(word.as_str()), word.split_once('=').map(|(_, path)| path), short].into_iter().flatten() {
            if !path.is_empty() && path.len() < 1000 {
                all.push(ctx.whole(path));
            }
        }
    }
    all
}

/// Its values: those of the shell, but with a home and a terminal of its own.
async fn surround(ctx: &Ctx, mut values: Vec<String>, own: &str, person: [bool; 3]) -> Vec<String> {
    let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
    let mut set = |name: &str, value: &str| {
        values.retain(|v| v.split_once('=').is_none_or(|(n, _)| n != name));
        values.push(format!("{name}={value}"));
    };
    set("HOME", own);
    set("TERM", if person[1] { Terminal::new(Speech::Xterm, 1, 1).name() } else { "dumb" });
    if now > 0 && !values.iter().any(|v| v.starts_with("TZ=")) {
        // In this notation east of Greenwich is less than zero.
        let (name, offset) = (zone.name(now), zone.offset(now));
        let name: String = name.chars().filter(char::is_ascii_alphabetic).collect();
        let (sign, offset) = (if offset > 0 { "-" } else { "" }, offset.unsigned_abs());
        values.push(format!("TZ={}{sign}{}:{:02}", if name.len() < 3 { "LOC" } else { &name }, offset / 3600, offset / 60 % 60));
    }
    values
}

/// It is ended when nobody needs it any more, also when the line is stopped.
struct Running(u32, Ctx);

impl Drop for Running {
    fn drop(&mut self) {
        self.1.port.borrow_mut().ended.push(self.0);
    }
}

/// Words of a program that somebody may be talking with.
struct Talk(Input, bool);

impl Stream for Talk {
    fn next(&mut self) -> Step<'_> {
        self.0.next()
    }

    fn is_talk(&self) -> bool {
        self.1
    }
}

/// A file that comes in pieces.
struct Large {
    path: String,
    /// `None`: behind what was there.
    writer: Option<Writer>,
}

struct Tool {
    held: Running,
    ctx: Ctx,
    env: Env,
    name: String,
    own: String,
    named: Vec<String>,
    /// What it has made in `/tmp`.
    made: Vec<String>,
    file: Arc<Vec<u8>>,
    /// What a person has said about all other files.
    may: Option<bool>,
    person: [bool; 3],
    input: Option<Input>,
    mode: Mode,
    /// The last of what it said to a person.
    said: Vec<u8>,
    escape: Escape,
    /// The beginning of a line.
    errors: Vec<u8>,
    screen: Option<Screen>,
    writers: Vec<Large>,
}

impl Tool {
    async fn drive(mut self, tap: Tap) -> Res<i32> {
        let mut reply = None;
        let end = loop {
            let look = self.exchange(reply.take()).await;
            for news in look.news {
                match news {
                    News::Out(bytes) => self.says(bytes, &tap).await,
                    News::Errors(bytes) => self.complains(bytes).await,
                    News::Mode(mode) => self.set_mode(mode),
                }
            }
            if let Some(end) = look.end {
                break end;
            }
            if let Some(want) = look.want {
                reply = Some(match self.answer(want).await {
                    Some(reply) => reply,
                    None => break End { code: STOPPED, why: None },
                });
            } else if !self.tick(false).await {
                break End { code: STOPPED, why: None };
            }
        };
        self.leave(end, &tap).await
    }

    /// Tells it something, and hears what there is by now.
    async fn exchange(&self, reply: Option<Reply>) -> Look {
        let (id, mut reply) = (self.held.0, reply);
        let look = self.ctx.now(move |w| {
            if let Some(reply) = reply.take() {
                w.tell_tool(id, reply);
            }
            w.look_at_tool(id)
        });
        look.await.unwrap_or_default()
    }

    async fn leave(mut self, end: End, tap: &Tap) -> Res<i32> {
        for large in take(&mut self.writers) {
            if let Some(mut writer) = large.writer {
                writer.give_up().await;
            }
        }
        if let Some(screen) = self.screen.take() {
            // What it says at the very end, when the screen isn't its any more, is meant to stay.
            let last = screen.last.clone();
            screen.close(&self.ctx);
            if !last.is_empty() {
                let mut text = Vec::new();
                last.iter().for_each(|b| _ = self.escape.is_text(*b).then(|| text.push(*b)));
                tap.give(Batch::Bytes(text)).await;
            }
        }
        self.flush_errors().await;
        if let Some(why) = end.why {
            self.env.complain(format!("{}: {why}", self.name)).await;
        }
        Ok(end.code)
    }

    async fn says(&mut self, bytes: Vec<u8>, tap: &Tap) {
        if !self.person[1] {
            return tap.give(Batch::Bytes(bytes)).await;
        }
        if let Some(screen) = &mut self.screen {
            return screen.feed(&bytes, self.mode);
        }
        self.said.extend(&bytes);
        let old = self.said.len().saturating_sub(MOST_SAID);
        self.said.drain(..old);
        let mut text = Vec::with_capacity(bytes.len());
        for b in bytes {
            if self.escape.is_text(b) {
                text.push(b);
            } else if self.escape == Escape::Moves && self.person[0] {
                self.escape = Escape::Text;
                self.open();
                return;
            }
        }
        if !text.is_empty() {
            tap.give(Batch::Bytes(text)).await;
        }
    }

    async fn complains(&mut self, bytes: Vec<u8>) {
        if self.person[2] && let Some(screen) = &mut self.screen {
            return screen.feed(&bytes, self.mode);
        }
        self.errors.extend(bytes);
        let Some(end) = self.errors.iter().rposition(|b| *b == b'\n') else {
            return if self.errors.len() > MOST_SAID { self.flush_errors().await };
        };
        let rest = self.errors.split_off(end + 1);
        let lines = core::mem::replace(&mut self.errors, rest);
        self.tell_errors(&lines[..end]).await;
    }

    async fn flush_errors(&mut self) {
        let rest = take(&mut self.errors);
        if !rest.is_empty() {
            self.tell_errors(&rest).await;
        }
    }

    async fn tell_errors(&self, bytes: &[u8]) {
        let mut escape = Escape::Text;
        let text: Vec<u8> = bytes.iter().copied().filter(|b| escape.is_text(*b) && *b != b'\r').collect();
        self.env.complain_all(text::decode(&text).split('\n').map(String::from).collect()).await;
    }

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if mode.raw && self.person[0] && self.person[1] {
            self.open();
        }
        if let Some(screen) = &mut self.screen {
            screen.last.clear();
        }
    }

    /// From now on it has the screen for itself.
    fn open(&mut self) {
        if self.screen.is_none() && self.ctx.port.borrow().call.is_none() {
            let mut screen = Screen::new(&self.ctx, &self.name);
            screen.feed(&self.said, self.mode);
            self.screen = Some(screen);
        }
    }

    /// In every turn while it computes or waits. False: somebody has ended it. `reads`: it wants what is typed.
    async fn tick(&mut self, reads: bool) -> bool {
        match &mut self.screen {
            Some(screen) => screen.turn(&self.ctx, self.mode, reads).await,
            None => true,
        }
    }

    /// `None`: it is to end.
    async fn answer(&mut self, want: Want) -> Option<Reply> {
        Some(match want {
            Want::Input { us } => return self.hear(us).await,
            Want::Wait { us } => {
                let until = self.now().saturating_add(us);
                while self.now() < until {
                    if !self.tick(false).await {
                        return None;
                    }
                    crate::work::pause().await;
                }
                Reply::Done
            }
            want => self.files(want).await.unwrap_or_else(Reply::No),
        })
    }

    fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    async fn hear(&mut self, us: Option<u64>) -> Option<Reply> {
        let until = us.map_or(u64::MAX, |us| self.now().saturating_add(us));
        // A question may stand there, without the end of its line.
        self.flush_errors().await;
        let least = self.now() + PIPE_US;
        if let Some(input) = &mut self.input {
            let until = until.max(least);
            let port = self.ctx.port.clone();
            loop {
                let mut next = input.next();
                let some = poll_fn(|cx| match next.as_mut().poll(cx) {
                    Ready(some) => Ready(Some(some)),
                    Pending if port.borrow().now >= until => Ready(None),
                    Pending => Pending,
                })
                .await;
                drop(next);
                return Some(match some {
                    None => Reply::Input { data: Vec::new(), end: false },
                    Some(Ok(Some(batch))) => {
                        let data = batch.bytes();
                        if data.is_empty() {
                            continue;
                        }
                        Reply::Input { data, end: false }
                    }
                    Some(Ok(None)) => Reply::Input { data: Vec::new(), end: true },
                    Some(Err(why)) => {
                        self.env.complain(why).await;
                        Reply::Input { data: Vec::new(), end: true }
                    }
                });
            }
        }
        if !self.person[0] {
            return Some(Reply::Input { data: Vec::new(), end: true });
        }
        if self.screen.is_none() {
            let line = self.ctx.typed(until).await;
            return Some(match line {
                Some(Some(line)) => Reply::Input { data: (line + "\n").into(), end: false },
                Some(None) => Reply::Input { data: Vec::new(), end: true },
                None => Reply::Input { data: Vec::new(), end: false },
            });
        }
        loop {
            if !self.tick(true).await {
                return None;
            }
            let screen = self.screen.as_mut()?;
            if !screen.keys.is_empty() || take(&mut screen.ends) {
                let data = take(&mut screen.keys);
                return Some(Reply::Input { end: data.is_empty(), data });
            }
            if self.now() >= until {
                return Some(Reply::Input { data: Vec::new(), end: false });
            }
            crate::work::pause().await;
        }
    }

    async fn files(&mut self, want: Want) -> Result<Reply, i32> {
        match want {
            Want::Look { path, write } => self.look(path, write).await,
            Want::List(path) => {
                let is_here = path::same(&path, &self.ctx.folder);
                if !is_here {
                    self.judge(&path, false).await?;
                }
                let p = path.clone();
                let all = self.ctx.world(move |w| w.list(&p)).await.map_err(number)?;
                Ok(Reply::Entries(all.iter().filter(|e| !e.name.is_empty()).map(entry).collect()))
            }
            Want::Read { path, from, len } => {
                self.judge(&path, false).await?;
                let mut all: Vec<u8> = Vec::with_capacity(len);
                while all.len() < len {
                    let (p, at, mut buffer) = (path.clone(), from + all.len() as u64, vec![0; PIECE.min(len - all.len())]);
                    let some = self.ctx.world(move |w| w.read(&p, at, &mut buffer).map_ok(|n| {
                        let mut some = take(&mut buffer);
                        some.truncate(n);
                        some
                    }));
                    let some = some.await.map_err(number)?;
                    if some.is_empty() {
                        break;
                    }
                    all.extend(some);
                }
                Ok(Reply::Bytes(all))
            }
            Want::Save { path, data } => {
                self.judge(&path, true).await?;
                self.make_way(&path).await?;
                let there = self.entry(&path).await?.is_some();
                let mut writer = Writer::on(&self.ctx, &path, there).await;
                let mut done = Ok(());
                for piece in data.chunks(PIECE) {
                    done = writer.write(piece.into()).await;
                    if done.is_err() {
                        break;
                    }
                }
                if done.is_ok() {
                    done = writer.finish().await;
                }
                if let Err(fault) = done {
                    writer.give_up().await;
                    return Err(self.failed(&path, fault).await);
                }
                Ok(Reply::Done)
            }
            Want::More { path, from, behind, data, last } => self.more(path, from, behind, data, last).await,
            Want::MakeFolder(path) => {
                self.judge(&path, true).await?;
                if self.entry(&path).await?.is_some() {
                    return Err(errno::EXIST);
                }
                self.make_way(&path).await?;
                self.ctx.make_folder(&path).await.map_err(number)?;
                self.note(&path);
                Ok(Reply::Done)
            }
            Want::Remove { path, folder } => {
                self.judge(&path, true).await?;
                let there = self.entry(&path).await?.ok_or(errno::NOENT)?;
                match (there.kind == NodeKind::Folder, folder) {
                    (true, false) => return Err(errno::ISDIR),
                    (false, true) => return Err(errno::NOTDIR),
                    _ => (),
                }
                let p = path.clone();
                self.ctx.world(move |w| w.remove(&p)).await.map_err(number)?;
                Ok(Reply::Done)
            }
            Want::Rename { from, to } => {
                self.judge(&from, true).await?;
                self.judge(&to, true).await?;
                self.make_way(&to).await?;
                let (what, there) = (self.entry(&from).await?.ok_or(errno::NOENT)?, self.entry(&to).await?);
                let folder = |e: &Node| e.kind == NodeKind::Folder;
                if there.as_ref().is_some_and(|t| folder(t) != folder(&what)) {
                    return Err(if folder(&what) { errno::NOTDIR } else { errno::ISDIR });
                }
                let over = there.is_some_and(|t| !folder(&t)) && !path::same(&from, &to);
                self.note(&to);
                self.ctx.world(move |w| if over { w.replace(&from, &to) } else { w.rename(&from, &to) }).await.map_err(number)?;
                Ok(Reply::Done)
            }
            Want::Input { .. } | Want::Wait { .. } => Err(errno::INVAL),
        }
    }

    async fn look(&mut self, path: String, write: bool) -> Result<Reply, i32> {
        if path == "/" {
            return Ok(Reply::Entry(Entry { name: "/".into(), kind: Kind::Folder, size: 0, time: 0 }));
        }
        let there = self.entry(&path).await?;
        // Nobody is asked about what isn't there, and the folders on the way to what it may see are no secret.
        let leads = |to: &str| path::inside(to, &path).is_some();
        if (there.is_some() || write) && (write || !(leads(&self.ctx.folder) || leads(&self.own) || self.named.iter().any(|n| leads(n)))) {
            self.judge(&path, write).await?;
        }
        match there {
            Some(there) => Ok(Reply::Entry(entry(&there))),
            None if write => {
                let folder = path::parent(&path);
                let is_there = folder == "/" || path::same(folder, &self.own) || self.entry(folder).await?.is_some_and(|f| f.kind == NodeKind::Folder);
                if !is_there {
                    return Err(errno::NOENT);
                }
                self.note(&path);
                Ok(Reply::Done)
            }
            None => Err(errno::NOENT),
        }
    }

    /// What is there.
    async fn entry(&self, path: &str) -> Result<Option<Node>, i32> {
        let p = String::from(path);
        match self.ctx.world(move |w| w.entry(&p)).await {
            Ok(entry) => Ok(Some(entry)),
            // Below a file there is nothing.
            Err(Fault::NotFound | Fault::NotAFolder | Fault::BadName) => Ok(None),
            Err(fault) => Err(number(fault)),
        }
    }

    /// Its own folder comes when it first puts something there.
    async fn make_way(&self, path: &str) -> Result<(), i32> {
        if path::inside(path, &self.own).is_none() || self.entry(&self.own).await?.is_some() {
            return Ok(());
        }
        for folder in [OWN, &self.own] {
            match self.ctx.make_folder(folder).await {
                Ok(()) | Err(Fault::Exists) => (),
                Err(fault) => return Err(number(fault)),
            }
        }
        Ok(())
    }

    fn note(&mut self, path: &str) {
        if path::inside(path, places::TMP).is_some() && !path::same(path, places::TMP) && self.made.len() < 1000 && !self.made.iter().any(|m| m == path) {
            self.made.push(path.into());
        }
    }

    async fn more(&mut self, path: String, from: u64, behind: bool, data: Vec<u8>, last: bool) -> Result<Reply, i32> {
        self.judge(&path, true).await?;
        self.make_way(&path).await?;
        let i = match self.writers.iter().position(|w| w.path == path) {
            Some(i) => i,
            None => {
                let there = self.entry(&path).await?.is_some();
                let writer = if behind { None } else { Some(Writer::on(&self.ctx, &path, there).await) };
                self.writers.push(Large { path: path.clone(), writer });
                self.writers.len() - 1
            }
        };
        let (mut done, mut at) = (Ok(()), from);
        for piece in data.chunks(PIECE) {
            done = match &mut self.writers[i].writer {
                Some(writer) => writer.write(piece.into()).await,
                None => {
                    let (p, piece) = (path.clone(), Vec::from(piece));
                    self.ctx.world(move |w| w.write(&p, at, &piece)).await
                }
            };
            at += piece.len() as u64;
            if done.is_err() {
                break;
            }
        }
        if (done.is_err() || last)
            && let Some(mut writer) = self.writers.remove(i).writer
        {
            if done.is_ok() {
                done = writer.finish().await;
            }
            if done.is_err() {
                writer.give_up().await;
            }
        }
        match done {
            Ok(()) => Ok(Reply::Done),
            Err(fault) => Err(self.failed(&path, fault).await),
        }
    }

    /// A program often says nothing about it, or only a word: here is more to be known.
    async fn failed(&self, path: &str, fault: Fault) -> i32 {
        self.tell(says(path, &fault)).await;
        number(fault)
    }

    async fn tell(&self, why: String) {
        if self.screen.is_none() {
            self.env.complain(format!("{}: {why}", self.name)).await;
        }
    }

    /// Whether it may do that; asks a person if nobody has said it yet.
    async fn judge(&mut self, path: &str, write: bool) -> Result<(), i32> {
        let within = |folder: &str| path::inside(path, folder).is_some();
        if places::is_secret(path) || write && is_shut(path) {
            if write {
                self.tell(format!("{}: no program may write there", path::shown(path))).await;
            }
            return Err(errno::ACCES);
        }
        if within(&self.own) || self.named.iter().any(|n| within(n)) || self.made.iter().any(|m| within(m)) || path::same(path, "/dev/null") {
            return Ok(());
        }
        // The first look at something new there makes it its own.
        if within(places::TMP) && write && self.entry(path).await?.is_none() {
            return Ok(());
        }
        if is_apart(path) {
            return Err(errno::ACCES);
        }
        if self.may.is_none() {
            self.may = self.ask(path, write).await;
        }
        if self.may == Some(true) { Ok(()) } else { Err(errno::ACCES) }
    }

    async fn ask(&mut self, path: &str, write: bool) -> Option<bool> {
        let sum = sum(&self.file).await;
        let name = self.name.to_lowercase();
        let n = name.clone();
        // What was said once is on the card, and that may still be read.
        let until = self.now() + 8_000_000;
        let port = self.ctx.port.clone();
        let said = self.ctx.world(move |w| {
            let door = w.door();
            if door.ready || port.borrow().now > until { Ready(door.passes.of_tool(&n, &sum)) } else { Pending }
        });
        if let Some(may) = said.await {
            return Some(may);
        }
        let does = if write { "write to" } else { "read" };
        let shown = path::shown(path);
        if !self.env.has_person() {
            self.tell(format!("may not {does} {shown}: name the file on its command line, or: allow {} yes", self.name)).await;
            return Some(false);
        }
        if let Some(screen) = &mut self.screen {
            screen.draw(&self.ctx, false);
        }
        let words = format!("{} wants to {does} {shown}, which you haven't given it. May it use all your files, now and later?", self.name);
        let may = match self.ctx.ask(words, MAY).await {
            0 => true,
            2 => false,
            // It isn't asked again until it ends.
            _ => return Some(false),
        };
        self.ctx.now(move |w| w.door().passes.say_of_tool(&name, sum, Some(may))).await;
        Some(may)
    }
}

/// In pieces: a large one would take the time of the sound.
async fn sum(file: &[u8]) -> [u8; 32] {
    let mut sum = Sha256::new();
    for piece in file.chunks(2 * PIECE) {
        sum.update(piece);
        crate::work::pause().await;
    }
    sum.finalize().into()
}

/// `allow NAME`: what a program may do with all files, said before it asks. False: there is no program of this name.
pub async fn allow(ctx: &Ctx, name: &str, may: Option<bool>) -> Res<bool> {
    for path in [ctx.whole(name), path::join(places::BIN, name), path::join(places::OLD_BIN, name), path::join("/apps", name)] {
        if !matches!(ctx.find(&path).await, Ok(found) if found.entry.kind == NodeKind::File) || !is_tool(&ctx.read(&path, 0, 4).await?) {
            continue;
        }
        let sum = sum(&read(ctx, &path).await?).await;
        let name = path::name(&path).to_string();
        ctx.now(move |w| w.door().passes.say_of_tool(&name, sum, may)).await;
        return Ok(true);
    }
    Ok(false)
}

/// The path, and the same from the root of its disk on: each may be somebody's system.
fn seen_from(path: &str) -> [String; 2] {
    let path = places::plain(path);
    let within = |all| path::inside(&path, all).and_then(|rest| rest.split_once('/')).map(|(_, rest)| format!("/{rest}"));
    let rest = within("/usb").or_else(|| within("/net")).unwrap_or_default();
    [path, rest]
}

/// Where nobody's program writes, whatever a person says: what is Beam's, what runs by itself, and the data of games and apps.
fn is_shut(path: &str) -> bool {
    seen_from(path).iter().any(|path| {
        let root = path.trim_matches('/');
        let is_kept = if root.contains('/') { !reach::is_open(path, true) } else { places::is_vital(root) || places::USERS.iter().any(|u| path::same(u, path)) };
        places::is_ours(path) || is_kept || path::inside(path, "/dev").is_some()
    })
}

/// What it only gets if it is named, also if it may use all files: what games and apps keep, and other computers.
fn is_apart(path: &str) -> bool {
    path::inside(path, "/net").is_some() || seen_from(path).iter().any(|path| places::is_ours(path) || !reach::is_open(path, false))
}

fn entry(node: &Node) -> Entry {
    Entry { name: node.name.clone(), kind: if node.kind == NodeKind::Folder { Kind::Folder } else { Kind::File }, size: node.size, time: node.time }
}

fn number(fault: Fault) -> i32 {
    match fault {
        Fault::NotFound | Fault::NoGuest => errno::NOENT,
        Fault::NotAFolder => errno::NOTDIR,
        Fault::IsAFolder => errno::ISDIR,
        Fault::Exists => errno::EXIST,
        Fault::NotEmpty => errno::NOTEMPTY,
        Fault::ReadOnly => errno::ROFS,
        Fault::Full => errno::NOSPC,
        Fault::BadName => errno::INVAL,
        _ => errno::IO,
    }
}

/// Where a program is in one of the codes for a terminal. In the shell there are only words: they are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Escape {
    Text,
    Begun,
    /// `ESC [`, and whether it is one of the private ones.
    Inside,
    /// `ESC ]`, up to a bell.
    Title,
    /// One letter more.
    One,
    /// It is over, and wants more than a line can do.
    Moves,
}

impl Escape {
    fn is_text(&mut self, b: u8) -> bool {
        use Escape::*;
        *self = match (*self, b) {
            (Text | Moves, 0x1B) => Begun,
            (Text | Moves, 0x07 | 0x00 | 0x0E | 0x0F) => Text,
            (Text | Moves, _) => {
                *self = Text;
                return true;
            }
            (Begun, b'[') => Inside,
            (Begun, b']') => Title,
            (Begun, b'(' | b')' | b'#') => One,
            (Begun, b'7' | b'8' | b'M' | b'c') => Moves,
            (Begun | One, _) => Text,
            // Up, down, to a place, erase the screen, scroll.
            (Inside, b'A'..=b'H' | b'J' | b'L' | b'M' | b'S' | b'T' | b'd' | b'f' | b'r' | b's' | b'u') => Moves,
            // `?1049h`: another screen.
            (Inside, b'h') => Moves,
            (Inside, 0x40..=0x7E) => Text,
            (Inside, _) => Inside,
            (Title, 0x07) => Text,
            (Title, 0x1B) => Begun,
            (Title, _) => Title,
        };
        false
    }
}

/// The terminal that a program has.
struct Screen {
    title: String,
    terminal: Terminal,
    changed: bool,
    drawn: u64,
    /// For the program.
    keys: Vec<u8>,
    /// Ctrl+D.
    ends: bool,
    /// What is typed of a line.
    line: VecDeque<char>,
    /// What it said since it last changed its mode.
    last: Vec<u8>,
}

impl Screen {
    fn new(ctx: &Ctx, title: &str) -> Self {
        ctx.port.borrow_mut().call = Some(Call::plain());
        let (columns, rows) = size(ctx);
        let terminal = Terminal::new(Speech::Xterm, columns.into(), rows.into());
        Self { title: title.into(), terminal, changed: true, drawn: 0, keys: Vec::new(), ends: false, line: VecDeque::new(), last: Vec::new() }
    }

    fn feed(&mut self, bytes: &[u8], mode: Mode) {
        if mode.returns {
            let mut all = Vec::with_capacity(bytes.len() + 16);
            for b in bytes {
                if *b == b'\n' {
                    all.push(b'\r');
                }
                all.push(*b);
            }
            self.terminal.feed(&all);
        } else {
            self.terminal.feed(bytes);
        }
        self.keys.extend(self.terminal.answers());
        if !mode.raw && self.last.len() < MOST_SAID {
            self.last.extend(bytes);
        }
        self.changed = true;
    }

    fn draw(&mut self, ctx: &Ctx, open: bool) {
        (self.changed, self.drawn) = (false, ctx.port.borrow().now);
        let is_tight = ctx.port.borrow().terminal.is_some_and(|(_, rows)| rows <= self.terminal.screen().rows());
        let words = if is_tight { String::new() } else { format!("{}  F9: end it", self.title) };
        ctx.out(Out::Cells(Arc::new(call::cells(&self.terminal, words, open))));
    }

    /// What was typed and done. False: it is to end.
    async fn turn(&mut self, ctx: &Ctx, mode: Mode, reads: bool) -> bool {
        loop {
            let did = match &mut ctx.port.borrow_mut().call {
                Some(call) => call.next(),
                None => return false,
            };
            match did {
                None => break,
                Some(Did::Mouse(mouse)) => self.keys.extend(self.terminal.mouse(mouse)),
                Some(Did::Key(Key::Char('c'), held)) if held.ctrl && mode.stops => return false,
                Some(Did::Key(key, held)) if mode.raw => {
                    let bytes = self.terminal.key(key, held);
                    if mode.echo {
                        self.terminal.feed(&bytes);
                        self.changed = true;
                    }
                    self.keys.extend(bytes);
                }
                Some(Did::Key(key, held)) => {
                    self.edit(key, held, mode.echo);
                    // The rest is for the next question.
                    if reads && (!self.keys.is_empty() || self.ends) {
                        break;
                    }
                }
            }
        }
        let asked = ctx.port.borrow_mut().call.as_mut().is_some_and(Call::takes_menu);
        if asked {
            self.draw(ctx, false);
            if ctx.ask(format!("{}:", self.title), MENU).await == 0 {
                return false;
            }
            self.changed = true;
        }
        let wants = self.terminal.wants_mouse();
        if let Some(call) = &mut ctx.port.borrow_mut().call {
            call.wants_mouse = wants;
        }
        let now = ctx.port.borrow().now;
        if self.changed && now >= self.drawn + FRAME {
            self.draw(ctx, true);
        }
        true
    }

    /// A line, as every terminal lets one type it.
    fn edit(&mut self, key: Key, held: Held, echo: bool) {
        let mut show = |bytes: &[u8]| if echo { self.terminal.feed(bytes) };
        match key {
            Key::Char('d') if held.ctrl => {
                self.ends = self.line.is_empty();
                self.keys.extend(self.line.drain(..).collect::<String>().bytes());
            }
            Key::Char('u') if held.ctrl => {
                self.line.drain(..).for_each(|_| show(b"\x08 \x08"));
            }
            Key::Char(c) if !held.ctrl && !held.alt => {
                self.line.push_back(c);
                show(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Key::Backspace if self.line.pop_back().is_some() => show(b"\x08 \x08"),
            Key::Enter => {
                show(b"\r\n");
                self.keys.extend(self.line.drain(..).chain(['\n']).collect::<String>().bytes());
            }
            _ => (),
        }
        self.changed = true;
    }

    fn close(mut self, ctx: &Ctx) {
        self.draw(ctx, false);
        ctx.port.borrow_mut().call = None;
    }
}

/// Whether a file that begins like this is one.
pub fn is_tool(bytes: &[u8]) -> bool {
    process::is_program(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_left_out() {
        let strip = |s: &str| {
            let mut e = Escape::Text;
            let mut moves = false;
            let text: Vec<u8> = s.bytes().filter(|b| {
                let is = e.is_text(*b);
                moves |= e == Escape::Moves;
                is
            }).collect();
            (String::from_utf8(text).unwrap(), moves)
        };
        for (from, to, moves) in [("a\x1b[1;31mred\x1b[0m\n", "ared\n", false), ("\x1b]0;title\x07x", "x", false), ("\x1b[2Jx", "x", true), ("\x1b[?1049h", "", true), ("\x1b(Bb", "b", false), ("50%\x1b[K\r", "50%\r", false)] {
            assert_eq!(strip(from), (to.into(), moves), "{from:?}");
        }
    }

    #[test]
    fn nobody_writes_there() {
        for path in ["/system/x", "/config.txt", "/KERNEL8.IMG", "/home", "/home/bin", "/home/bin/x", "/home/autoexec.sh", "/saves/a", "/apps/x.app", "/home/apps/weather/x", "/games", "/ssh/x", "/usb/A/home/bin/x", "/usb/A/config.txt", "/net/nas/system/x"] {
            assert!(is_shut(path), "{path}");
        }
        for path in ["/home/x", "/home/tools/rogue/x", "/tmp/a", "/games/c64/a.d64", "/usb/STICK/a", "/net/nas/a", "/notes.txt", "/music/x"] {
            assert!(!is_shut(path), "{path}");
        }
    }

    #[test]
    fn words_that_may_be_files() {
        let ctx = Ctx { folder: "/home".into(), ..Ctx::default() };
        let words = ["a", "-ob.txt", "--out=/x/c", "-", "../games/d"].map(String::from);
        let all = named(&ctx, &words);
        for path in ["/home/a", "/home/b.txt", "/x/c", "/games/d"] {
            assert!(all.iter().any(|n| n == path), "{path}: {all:?}");
        }
    }
}
