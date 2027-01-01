//! Tools: programs for this processor that people have brought (docs/tools.md). The kernel runs one with walls around it (crates/process); here is what it sees
//! of the world: its input and its words go where those of a command go, and each of its wishes for a file is looked at first.
//!
//! What it may do without being asked: everything about files and folders that stand as words on its command line, what comes through the pipe, a folder of its
//! own (`$HOME` for it), files in `/tmp` that it makes itself, and the names in the folder that one is in. Everything else a person has to allow once, as with
//! apps, for this one program. Flyback's own files, other people's data beside it, and what runs by itself it never gets to write.
//!
//! As soon as it wants every key, or puts letters at places of its own, it gets the whole screen as a terminal (call.rs).

use crate::{
    call::{self, Call, Did},
    commander::SUDDEN,
    net::{self, Wire},
    path,
    safe::Writer,
    script::Env,
    streams::{Batch, Input, Step, Stream, Tap, Work},
    text,
    work::{Ctx, Out, Res, says},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::{cell::Cell, future::{Future, poll_fn}, mem::take, pin::pin, task::Poll::{Pending, Ready}};
use flyback_app::reach;
use flyback_home::{Entry as Node, Fault, Kind as NodeKind, Look, News as Talked, SocketAddrV4, Stage, Use, Way, is_outside, places, process::{self, Begin, End, Entry, Kind, Mode, News, Reply, Want, errno}};
use flyback_systems::System;
use flyback_tty::{Held, Key, Kind as Speech, Terminal};
use sha2::{Digest, Sha256};

/// Where each has a folder of its own.
const OWN: &str = "/home/tools";
const PIECE: usize = 32 << 10;
/// Programs that ran last, so that a loop doesn't read them from the card again and again.
const KEPT: usize = 4;
const MOST_KEPT: usize = 4 << 20;
/// Of what it said, for a screen that only begins now.
const MOST_SAID: usize = 4096;
/// Bytes for its screen, and lines with what went wrong, in one turn: a line feed there or a line takes a Pi 7 us.
const DRAWN: usize = 1 << 8;
const COMPLAINTS: usize = 250;
/// Pictures of the screen, at most so often.
const FRAME: u64 = 16_666;
/// Whoever only asks whether there is something in the pipe leaves time for it to come.
const PIPE_US: u64 = 5_000;
const STOPPED: i32 = 130;
/// Calls at a time, how long one may ring, and what may wait to be read.
const MOST_LINES: usize = 6;
const CALL_US: u64 = 20 * net::SECOND;
const MOST_CAME: usize = 1 << 20;

const MENU: &[&str] = &["End it", "Go on"];
/// The first one is the one that Enter alone says, as in the question for apps: whoever is typing when it comes hasn't allowed anything.
const MAY: &[&str] = &["Not now", "Always", "Never"];
/// Letters of a name in a question, which the program has chosen: the question has to stay in sight.
const MOST_SHOWN: usize = 60;

/// A program that was read, and what file that was.
pub struct Known {
    path: String,
    size: u64,
    time: u64,
    /// Looked at and found to be Flyback's own: only that may be `errand`'s.
    ours: bool,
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
    let words_of = words[1..].to_vec();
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
        lines: Vec::new(),
        called: 0,
        nets: words_of,
        online: None,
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
    if let Some(file) = kept(ctx, path, &entry, false) {
        return Ok(file);
    }
    let file = Arc::new(whole(ctx, path, &entry).await?);
    keep(ctx, path, &entry, false, &file);
    Ok(file)
}

pub(crate) fn kept(ctx: &Ctx, path: &str, entry: &Node, ours: bool) -> Option<Arc<Vec<u8>>> {
    let port = ctx.port.borrow();
    let is_it = |k: &&Known| k.path == path && k.ours == ours && k.size == entry.size && k.time == entry.time && entry.time > 0;
    port.programs.iter().find(is_it).map(|k| k.file.clone())
}

pub(crate) async fn whole(ctx: &Ctx, path: &str, entry: &Node) -> Res<Vec<u8>> {
    if entry.size > process::MOST_FILE as u64 {
        return Err(format!("{}: is too large for a program", path::shown(path)));
    }
    let mut file = Vec::with_capacity(entry.size as usize);
    while (file.len() as u64) < entry.size {
        let some = ctx.read(path, file.len() as u64, PIECE.min(entry.size as usize - file.len())).await?;
        if some.is_empty() {
            break;
        }
        file.extend(some);
    }
    Ok(file)
}

pub(crate) fn keep(ctx: &Ctx, path: &str, entry: &Node, ours: bool, file: &Arc<Vec<u8>>) {
    let programs = &mut ctx.port.borrow_mut().programs;
    programs.retain(|k| k.path != path);
    if file.len() <= MOST_KEPT {
        programs.push(Known { path: path.into(), size: entry.size, time: entry.time, ours, file: file.clone() });
    }
    while programs.len() > KEPT || programs.iter().map(|k| k.file.len()).sum::<usize>() > MOST_KEPT {
        programs.remove(0);
    }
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
pub(crate) struct Running(pub(crate) u32, pub(crate) Ctx);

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

/// To another computer.
struct Line {
    id: u32,
    wire: Wire,
    /// Came while it was sending.
    came: Vec<u8>,
    ends: bool,
}

impl Line {
    /// Sends what it can of `out`: how much. Whatever comes is in `came` then.
    async fn turn(&mut self, out: Vec<u8>) -> usize {
        let (sent, news, stage) = self.wire.turn(out).await;
        let is_idle = news.is_empty();
        for news in news {
            if let Talked::Bytes(bytes, _) = news {
                self.came.extend(bytes);
            }
        }
        self.ends |= is_idle && matches!(stage, Stage::Ended(_) | Stage::Failed(_)) || self.came.len() > MOST_CAME;
        sent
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
    lines: Vec<Line>,
    /// Its words: computers that a person has named.
    nets: Vec<String>,
    /// What a person has said about the internet.
    online: Option<bool>,
    /// How many there were.
    called: u32,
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
        for line in take(&mut self.lines) {
            line.wire.finish().await;
        }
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
            self.ctx.port.borrow_mut().crashed = true;
            self.env.complain(format!("{}: {why}", self.name)).await;
        }
        Ok(end.code)
    }

    async fn says(&mut self, bytes: Vec<u8>, tap: &Tap) {
        if !self.person[1] {
            return tap.give(Batch::Bytes(bytes)).await;
        }
        if self.screen.is_some() {
            return self.shows(&bytes).await;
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

    /// On its screen: a few letters may move all of it, so that others have their turn in between.
    async fn shows(&mut self, bytes: &[u8]) {
        for (i, piece) in bytes.chunks(DRAWN).enumerate() {
            if i > 0 {
                crate::work::pause().await;
            }
            if let Some(screen) = &mut self.screen {
                screen.feed(piece, self.mode);
            }
        }
    }

    async fn complains(&mut self, bytes: Vec<u8>) {
        if self.person[2] && self.screen.is_some() {
            return self.shows(&bytes).await;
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
        let mut lines = bytes.split(|b| *b == b'\n').peekable();
        while lines.peek().is_some() {
            let some = lines.by_ref().take(COMPLAINTS).map(|line| {
                let text: Vec<u8> = line.iter().copied().filter(|b| escape.is_text(*b) && *b != b'\r').collect();
                text::decode(&text)
            });
            self.env.complain_all(some.collect()).await;
            if lines.peek().is_some() {
                crate::work::pause().await;
            }
        }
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
            Want::Input { us, keys: true, lines } if lines.is_empty() => return self.hear(us).await,
            Want::Input { us, keys, lines } => return self.hear_all(us, keys, &lines).await,
            Want::Call { host, port, secure } => return self.call(host, port, secure).await,
            Want::Send { line, data } => return self.send(line, data).await,
            // Only for Flyback's own (errand/here.rs), whoever knows how to ask.
            Want::Flyback(_) => Reply::No(errno::NOSYS),
            Want::HangUp(line) => {
                if let Some(i) = self.lines.iter().position(|l| l.id == line) {
                    self.lines.remove(i).wire.finish().await;
                }
                Reply::Done
            }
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

    /// The same for the keys or the pipe (`keys`) and lines: from whichever there is something first.
    async fn hear_all(&mut self, us: Option<u64>, keys: bool, ids: &[u32]) -> Option<Reply> {
        if let Some(line) = ids.iter().copied().find(|id| !self.lines.iter().any(|l| l.id == *id)) {
            return Some(Reply::Came { line, data: Vec::new(), end: true });
        }
        let until = us.map_or(u64::MAX, |us| self.now().saturating_add(us));
        // Out of here, so that both can wait at the same time.
        let mut lines = take(&mut self.lines);
        let ctx = self.ctx.clone();
        // A turn that has begun is never dropped: what it brings would be lost.
        let (in_turn, is_over) = (Cell::new(false), Cell::new(false));
        let reply = {
            let mut there = pin!(async {
                loop {
                    for line in lines.iter_mut().filter(|l| ids.contains(&l.id)) {
                        if line.came.is_empty() && !line.ends {
                            in_turn.set(true);
                            line.turn(Vec::new()).await;
                            in_turn.set(false);
                            if is_over.get() {
                                // Kept in the line for the next question.
                                return Reply::Done;
                            }
                        }
                        if !line.came.is_empty() || line.ends {
                            let data = take(&mut line.came);
                            return Reply::Came { line: line.id, end: line.ends && data.is_empty(), data };
                        }
                    }
                    if ctx.port.borrow().now >= until {
                        return Reply::Input { data: Vec::new(), end: false };
                    }
                    crate::work::pause().await;
                }
            });
            let mut here = pin!(async {
                if keys {
                    // Until the lines say that it is over: they are asked once in any case.
                    return self.hear(None).await;
                }
                while self.tick(false).await {
                    crate::work::pause().await;
                }
                None
            });
            let mut first = None;
            poll_fn(|cx| {
                if first.is_none()
                    && let Ready(reply) = here.as_mut().poll(cx)
                {
                    first = Some(reply);
                    is_over.set(true);
                }
                if is_over.get() && !in_turn.get() {
                    return Ready(first.take().flatten());
                }
                if ctx.port.borrow().in_menu {
                    // Whatever comes meanwhile doesn't take the question away.
                    return Pending;
                }
                match there.as_mut().poll(cx) {
                    Ready(_) if is_over.get() => Ready(first.take().flatten()),
                    Ready(reply) => Ready(Some(reply)),
                    Pending => Pending,
                }
            })
            .await
        };
        self.lines = lines;
        if keys {
            // Whoever was typing a line for it goes on when it asks again.
            let mut port = self.ctx.port.borrow_mut();
            (port.reading, port.over) = (false, None);
        }
        reply
    }

    /// `None`: somebody ended it meanwhile.
    async fn beside<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        let mut work = pin!(work);
        loop {
            if let Ready(done) = poll_fn(|cx| Ready(work.as_mut().poll(cx))).await {
                return Some(done);
            }
            if !self.tick(false).await {
                return None;
            }
            crate::work::pause().await;
        }
    }

    async fn call(&mut self, host: String, port: u16, secure: bool) -> Option<Reply> {
        if self.lines.len() >= MOST_LINES {
            return Some(Reply::No(errno::MFILE));
        }
        let place = brief(&format!("{host}:{port}"));
        // Mail is not a thing for programs from somewhere.
        if matches!(port, 25 | 465 | 587) {
            self.tell(format!("{place}: no program may send mail")).await;
            return Some(Reply::No(errno::ACCES));
        }
        if self.online.is_none() {
            let short = format!("may not call {place}: allow set {} internet yes", self.name);
            let long = format!("{} wants to call {place}. May it use the internet, now and later?", self.name);
            self.online = self.ask(Use::Internet, short, long).await;
        }
        if self.online != Some(true) {
            return Some(Reply::No(errno::ACCES));
        }
        // Only a person leads it to a computer at home.
        let is_named = self.nets.iter().any(|w| w.eq_ignore_ascii_case(&host) || w.eq_ignore_ascii_case(&place) || w.split_once("://").is_some_and(|(_, w)| w.split('/').next().is_some_and(|w| w.eq_ignore_ascii_case(&host) || w.eq_ignore_ascii_case(&place))));
        let ctx = self.ctx.clone();
        let work = async move {
            let address = net::find(&ctx, &host).await.map_err(|why| (errno::NOENT, why))?;
            if !is_named && !ctx.now(move |w| is_outside(address, w.net().link().as_ref())).await {
                return Err((errno::ACCES, format!("{host} is at home: name it on the command line")));
            }
            let to = SocketAddrV4::new(address, port);
            let wire = Wire::open(&ctx, if secure { Way::Tls { to, host } } else { Way::Tcp(to) }).await.map_err(|why| (errno::IO, why))?;
            let until = ctx.port.borrow().now + CALL_US;
            match wire.opens(until).await {
                Ok(true) => Ok(wire),
                Ok(false) => Err((errno::TIMEDOUT, "no answer".into())),
                Err(why) => Err((errno::CONNREFUSED, why.to_string())),
            }
        };
        Some(match self.beside(work).await? {
            Ok(wire) => {
                self.called += 1;
                self.lines.push(Line { id: self.called, wire, came: Vec::new(), ends: false });
                Reply::Line(self.called)
            }
            Err((errno, why)) => {
                self.tell(format!("{place}: {why}")).await;
                Reply::No(errno)
            }
        })
    }

    async fn send(&mut self, id: u32, data: Vec<u8>) -> Option<Reply> {
        let Some(i) = self.lines.iter().position(|l| l.id == id) else { return Some(Reply::No(errno::BADF)) };
        let mut line = self.lines.remove(i);
        let work = async move {
            let mut out = &data[..];
            while !out.is_empty() && !line.ends {
                let sent = line.turn(out[..out.len().min(net::PIECE)].to_vec()).await;
                out = &out[sent..];
                if sent == 0 {
                    crate::work::pause().await;
                }
            }
            let is_sent = out.is_empty();
            (line, is_sent)
        };
        let (line, is_sent) = self.beside(work).await?;
        self.lines.push(line);
        Some(if is_sent { Reply::Done } else { Reply::No(errno::PIPE) })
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
                self.leaves_room(&path, data.len()).await?;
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
                self.leaves_room(&path, 0).await?;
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
            _ => Err(errno::INVAL),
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

    /// The last of the card is Flyback's own.
    async fn leaves_room(&self, path: &str, len: usize) -> Result<(), i32> {
        let p = String::from(path);
        match self.ctx.world(move |w| w.leaves_room(&p, len)).await {
            Ok(()) => Ok(()),
            Err(fault) => Err(self.failed(path, fault).await),
        }
    }

    async fn more(&mut self, path: String, from: u64, behind: bool, data: Vec<u8>, last: bool) -> Result<Reply, i32> {
        self.judge(&path, true).await?;
        if !data.is_empty() && let Err(why) = self.leaves_room(&path, data.len()).await {
            // Nothing of it stays.
            if let Some(i) = self.writers.iter().position(|w| w.path == path)
                && let Some(mut writer) = self.writers.remove(i).writer
            {
                writer.give_up().await;
            }
            return Err(why);
        }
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

    /// The same path with the names that people see: a FAT card has short ones beside them, `AUTOEX~1.SH`.
    async fn real(&self, path: &str) -> Result<String, i32> {
        let mut real = String::new();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            let whole = format!("{real}/{name}");
            let there = if name.contains('~') { self.entry(&whole).await? } else { None };
            real = there.map_or(whole, |there| format!("{real}/{}", there.name));
        }
        Ok(real)
    }

    /// Whether it may do that; asks a person if nobody has said it yet.
    async fn judge(&mut self, path: &str, write: bool) -> Result<(), i32> {
        let within = |folder: &str| path::inside(path, folder).is_some();
        let real = self.real(path).await?;
        let either = |is: fn(&str) -> bool| is(path) || is(&real);
        if either(|path| seen_from(path).any(|path| places::is_secret(&path))) || write && either(is_shut) {
            if write {
                self.tell(format!("{}: no program may write there", brief(&path::shown(path)))).await;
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
        if either(is_apart) {
            return Err(errno::ACCES);
        }
        if self.may.is_none() {
            let does = if write { "write to" } else { "read" };
            let shown = brief(&path::shown(path));
            let short = format!("may not {does} {shown}: name the file on its command line, or: allow set {} yes", self.name);
            let long = format!("{} wants to {does} {shown}, which you haven't given it. May it use all your files, now and later?", self.name);
            self.may = self.ask(Use::Files, short, long).await;
        }
        if self.may == Some(true) { Ok(()) } else { Err(errno::ACCES) }
    }

    /// `short`: what is said if nobody can be asked.
    async fn ask(&mut self, what: Use, short: String, long: String) -> Option<bool> {
        let sum = sum(&self.file).await;
        let name = self.name.to_lowercase();
        let n = name.clone();
        // What was said once is on the card, and that may still be read.
        let until = self.now() + 8_000_000;
        let port = self.ctx.port.clone();
        let said = self.ctx.world(move |w| {
            let door = w.door();
            if door.ready || port.borrow().now > until { Ready(door.passes.of_tool(&n, &sum, what)) } else { Pending }
        });
        if let Some(may) = said.await {
            return Some(may);
        }
        if !self.env.has_person() {
            self.tell(short).await;
            return Some(false);
        }
        if let Some(screen) = &mut self.screen {
            screen.draw(&self.ctx, false);
        }
        let may = match self.ctx.ask_later(long, MAY, SUDDEN).await {
            1 => true,
            2 => false,
            // It isn't asked again until it ends.
            _ => return Some(false),
        };
        self.ctx.now(move |w| w.door().passes.say_of_tool(&name, sum, what, Some(may))).await;
        Some(may)
    }
}

/// A long name without its middle, and nothing in it that isn't a letter.
fn brief(name: &str) -> String {
    let all: Vec<char> = name.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
    let part = |letters: &[char]| letters.iter().collect::<String>();
    if all.len() <= MOST_SHOWN { part(&all) } else { format!("{} ... {}", part(&all[..MOST_SHOWN / 2]), part(&all[all.len() - MOST_SHOWN / 2..])) }
}

/// In pieces: a large one would take the time of the sound.
pub(crate) async fn sum(file: &[u8]) -> [u8; 32] {
    let mut sum = Sha256::new();
    for piece in file.chunks(2 * PIECE) {
        sum.update(piece);
        crate::work::pause().await;
    }
    sum.finalize().into()
}

/// `allow NAME`: what a program may do, said before it asks; `None`: all. False: there is no program of this name.
pub async fn allow(ctx: &Ctx, name: &str, what: Option<Use>, may: Option<bool>) -> Res<bool> {
    for path in [ctx.whole(name), path::join(places::BIN, name), path::join(places::OLD_BIN, name), path::join("/apps", name)] {
        if !matches!(ctx.find(&path).await, Ok(found) if found.entry.kind == NodeKind::File) || !is_tool(&ctx.read(&path, 0, 4).await?) {
            continue;
        }
        let sum = sum(&read(ctx, &path).await?).await;
        let name = path::name(&path).to_string();
        let uses: Vec<Use> = Use::ALL.into_iter().filter(|u| what.is_none_or(|w| w == *u)).collect();
        ctx.now(move |w| uses.iter().for_each(|u| w.door().passes.say_of_tool(&name, sum, *u, may))).await;
        return Ok(true);
    }
    Ok(false)
}

/// The path, and the same from the root of its disk on: each may be somebody's system. `/card` is there while the home is another disk.
pub(crate) fn seen_from(path: &str) -> impl Iterator<Item = String> {
    let path = places::plain(path);
    let mut names = path.splitn(4, '/').skip(1);
    let rest = match names.next().map(str::to_ascii_lowercase).as_deref() {
        Some("usb" | "net") => names.nth(1),
        Some("card") => path.get("/card/".len()..),
        _ => None,
    };
    let rest = rest.map(|rest| format!("/{rest}"));
    [Some(path), rest].into_iter().flatten()
}

/// Where nobody's program writes, whatever a person says: what is Flyback's, what runs by itself, and the data of games and apps.
fn is_shut(path: &str) -> bool {
    seen_from(path).any(|path| {
        let root = path.trim_matches('/');
        // A folder in the root is as good as what is in it.
        let is_first = || places::is_vital(root) || places::is_inner(root) || places::is_firmware(root) || places::USERS.iter().any(|u| path::same(u, &path)) || !reach::is_open(&format!("{path}/x"), true);
        let is_kept = if root.contains('/') { !reach::is_open(&path, true) } else { is_first() };
        places::is_ours(&path) || is_kept || is_state(root) || path::inside(&path, "/dev").is_some()
    })
}

/// `/c64/states/1`, `/open/NAME/states/1`: these are in `/saves`.
pub(crate) fn is_state(path: &str) -> bool {
    let mut names = path.split('/');
    let is_game = names.next().is_some_and(|first| if first.eq_ignore_ascii_case("open") { names.next().is_some() } else { System::of_folder(first).is_some() });
    is_game && names.next().is_some_and(|name| name.eq_ignore_ascii_case("states"))
}

/// What it only gets if it is named, also if it may use all files: what games and apps keep, and other computers.
fn is_apart(path: &str) -> bool {
    path::inside(path, "/net").is_some() || seen_from(path).any(|path| places::is_ours(&path) || !reach::is_open(&path, false))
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
        // Whoever asks and asks and never reads what comes hears no more.
        let answers = self.terminal.answers();
        if self.keys.len() < MOST_SAID {
            self.keys.extend(answers);
        }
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
            ctx.port.borrow_mut().in_menu = true;
            let said = ctx.ask(format!("{}:", self.title), MENU).await;
            ctx.port.borrow_mut().in_menu = false;
            if said == 0 {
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
    fn names_in_a_question() {
        let long = "0123456789".repeat(10);
        for (name, shown) in [("~/a b.txt", "~/a b.txt"), ("a\nMay it?\x1b[2J", "a?May it??[2J"), (&long, "012345678901234567890123456789 ... 012345678901234567890123456789")] {
            assert_eq!(brief(name), shown);
        }
    }

    /// Whoever asks the terminal where it is and never hears it.
    #[test]
    fn answers_of_the_terminal_have_an_end() {
        let mut screen = Screen::new(&Ctx::default(), "t");
        for _ in 0..100 {
            screen.feed(&b"\x1b[6n".repeat(1000), Mode::default());
        }
        assert!(screen.keys.starts_with(b"\x1b[1;1R") && screen.keys.len() < 20_000, "{}", screen.keys.len());
    }

    #[test]
    fn nobody_writes_there() {
        for path in [
            "/card/apps/x.app", "/card/home/bin/x", "/Card/home/autoexec.sh", "/card/saves/a", "/overlays", "/Programs", "/ssh", "/usb/A/programs", "/KERNEL.NEW", "/beam-home.txt", "/recovery.bin", "/autoboot.txt",
            "/pieeprom.upd", "/PIEEPROM.SIG", "/vl805.bin", "/armstub8.bin", "/usb/A/recovery.bin", "/c64/states/1", "/C64/States/1", "/open/Some game/states/2",
        ] {
            assert!(is_shut(path), "{path}");
        }
        for path in ["/card/music/x", "/recovery.txt", "/c64/x", "/home/states/x"] {
            assert!(!is_shut(path), "{path}");
        }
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
