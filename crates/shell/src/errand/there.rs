//! Inside of the program: what a command finds around it as if it were in the kernel. The program itself (crates/commands) only has a `Wire`.

use super::{
    Favour, STORY, VERSION,
    pack::{Pack, Raw},
    talk::{self, Ask, Hear, Job, PIECE, Reply, Say, State, Step, Tell},
};
pub use crate::manual::Book;
use crate::{
    call::Did,
    commands::{self, Args, none},
    parse::Word,
    streams::{Batch, Input, Step as Stepping, Stream},
    text,
    work::{Ctx, Out, Port, Res, Thing},
};
use alloc::{boxed::Box, format, collections::VecDeque, string::{String, ToString}, sync::Arc, task::Wake, vec::Vec};
use core::{future::Future, mem::take, pin::{Pin, pin}, sync::atomic::{AtomicBool, Ordering::Relaxed}, task::{Context, Poll::{self, Pending, Ready}, Waker}};
use flyback_home::{
    Answer, BlockDeed, Choice, Disks, Door, Entry, Fault, Guest, Ipv4Addr, LineId, Link, Net, News, Open, Picture, Platter, Room, Setting, SocketAddrV4, Stage, Way, World, Zone,
};

/// To the shell and back.
pub trait Wire {
    /// `None`: nobody is there any more, and the program ends.
    fn exchange(&mut self, say: &[u8]) -> Option<Vec<u8>>;
    /// Of a clock that only grows.
    fn micros(&self) -> u64;
}

/// Whoever took so long for one step computes, and doesn't wait.
const BUSY_US: u64 = 60;
/// Meanwhile the keys are looked at so often.
const LOOK_US: u64 = 3_000;
/// Between two steps of somebody who waits: longer and longer, up to this.
const LONGEST_US: u32 = 8_000;
/// Steps without a pause: whoever makes one now and then for the others has nobody to wait for here.
const QUICK: u32 = 4;

/// The world as far as commands here need it.
struct Remote<'a> {
    wire: &'a mut dyn Wire,
    /// Asked and not answered yet, as bytes: whoever asks does it again and again.
    open: Option<(Vec<u8>, Ask, bool)>,
    reply: Option<Reply>,
    /// Something came of the last step.
    moved: bool,
    gone: bool,
    /// What the shell's clock was, and the program's own then.
    shell_us: u64,
    heard: u64,
    time: u64,
    zone: Zone,
    door: Door,
}

impl Remote<'_> {
    fn say(&mut self, say: &Say) -> Option<Hear> {
        let hear = self.wire.exchange(&say.packed()).and_then(|bytes| Hear::whole(&bytes));
        self.gone |= hear.is_none();
        let hear = hear?;
        (self.shell_us, self.heard, self.time) = (hear.now.max(self.clock()), self.wire.micros(), hear.time);
        Some(hear)
    }

    /// Microseconds as the shell counts them. They never go back.
    fn clock(&self) -> u64 {
        self.shell_us + (self.wire.micros() - self.heard)
    }

    /// The answer at once: it needs no more than a turn of the shell.
    fn at_once(&mut self, ask: Ask) -> Option<Reply> {
        self.say(&Say { tells: Vec::new(), state: None, ask: Some((ask, true)), step: Step::Works { us: 0 } })?.reply
    }

    /// The answer some time, while everything else goes on.
    fn some_time(&mut self, ask: Ask) -> Poll<Option<Reply>> {
        let bytes = ask.packed();
        if self.open.as_ref().is_some_and(|open| open.0 == bytes) {
            let Some(reply) = self.reply.take() else { return Pending };
            (self.open, self.moved) = (None, true);
            return Ready(Some(reply));
        }
        (self.open, self.reply) = (Some((bytes, ask, false)), None);
        Pending
    }

    fn done(&mut self, ask: Ask) -> Answer<()> {
        self.some_time(ask).map(|reply| if let Some(Reply::Done(done)) = reply { done } else { Err(lost()) })
    }
}

fn lost() -> Fault {
    Fault::Other("the shell didn't answer".into())
}

fn never<T>() -> Answer<T> {
    Ready(Err(Fault::Other("isn't possible from here".into())))
}

impl World for Remote<'_> {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        self.some_time(Ask::List(path.into())).map(|reply| if let Some(Reply::Entries(all)) = reply { all } else { Err(lost()) })
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        self.some_time(Ask::Entry(path.into())).map(|reply| if let Some(Reply::Entry(one)) = reply { one } else { Err(lost()) })
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        self.some_time(Ask::Read { path: path.into(), from, len: buffer.len().min(PIECE) }).map(|reply| {
            let Some(Reply::Bytes(data)) = reply else { return Err(lost()) };
            let data = data?.0;
            let n = data.len().min(buffer.len());
            buffer[..n].copy_from_slice(&data[..n]);
            Ok(n)
        })
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.done(Ask::Write { path: path.into(), from, data: Raw(data.into()) })
    }

    fn patch(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.done(Ask::Patch { path: path.into(), from, data: Raw(data.into()) })
    }

    fn make_folder(&mut self, path: &str) -> Answer<()> {
        self.done(Ask::MakeFolder(path.into()))
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        self.done(Ask::Remove(path.into()))
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        self.done(Ask::Rename(from.into(), to.into()))
    }

    fn replace(&mut self, from: &str, to: &str) -> Answer<()> {
        self.done(Ask::Replace(from.into(), to.into()))
    }

    fn settle(&mut self, path: &str) -> Answer<()> {
        self.done(Ask::Settle(path.into()))
    }

    fn doubt(&mut self, path: &str) -> Answer<()> {
        self.done(Ask::Doubt(path.into()))
    }

    fn fed(&mut self) -> Answer<Option<Vec<u8>>> {
        self.some_time(Ask::Input).map(|reply| match reply {
            Some(Reply::Input(some)) => some.map(|some| some.map(|data| data.0)).map_err(Fault::Other),
            _ => Err(lost()),
        })
    }

    fn steer(&mut self, message: &[u8]) -> Answer<Vec<u8>> {
        self.some_time(Ask::Steer(Raw(message.into()))).map(|reply| if let Some(Reply::Bytes(said)) = reply { said.map(|s| s.0) } else { Err(lost()) })
    }

    fn platters(&mut self) -> Vec<Platter> {
        if let Some(Reply::Platters(all)) = self.at_once(Ask::Platters) { all } else { Vec::new() }
    }

    fn platter(&mut self, number: u32, deed: &BlockDeed) -> Answer<Vec<u8>> {
        self.some_time(Ask::Platter(number, deed.clone())).map(|reply| if let Some(Reply::Bytes(said)) = reply { said.map(|s| s.0) } else { Err(lost()) })
    }

    /// Only its folder is known here, and nobody asks for more.
    fn guest(&self) -> Option<Guest> {
        None
    }

    fn guest_at(&mut self) -> Option<String> {
        if let Some(Reply::Guest(folder)) = self.at_once(Ask::Guest) { folder } else { None }
    }

    fn door(&mut self) -> &mut Door {
        &mut self.door
    }

    fn net(&mut self) -> &mut dyn Net {
        self
    }

    fn now(&self) -> u64 {
        self.time
    }

    fn zone(&self) -> Zone {
        self.zone
    }

    fn room(&mut self, path: &str) -> Answer<Room> {
        self.some_time(Ask::Room(path.into())).map(|reply| if let Some(Reply::Room(room)) = reply { room } else { Err(lost()) })
    }

    fn start(&mut self, _: &str) -> Answer<()> {
        never()
    }

    fn crash(&mut self) -> Option<String> {
        None
    }

    fn guest_picture(&self) -> Option<Arc<Picture>> {
        None
    }

    fn freeze(&mut self) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn go_on(&mut self) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn disks(&self) -> Option<Disks> {
        None
    }

    fn insert_disk(&mut self, _: usize, _: Option<usize>) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn options(&self) -> Vec<Choice> {
        Vec::new()
    }

    fn set_option(&mut self, _: &str, _: usize) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn reset(&mut self, _: bool) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn opened(&self) -> Vec<Open> {
        Vec::new()
    }

    fn bring(&mut self, _: u32) -> Answer<()> {
        never()
    }

    fn save(&mut self, _: u32, _: u8) -> Answer<()> {
        never()
    }

    fn close(&mut self, _: u32) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn end(&mut self) -> Result<(), Fault> {
        Err(Fault::NoGuest)
    }

    fn last_game(&self) -> Option<(String, String)> {
        None
    }

    fn intro(&mut self) {}

    fn receive(&mut self, _: bool) {}

    fn receiving(&self) -> Option<String> {
        None
    }

    fn setting(&self, _: &str) -> Option<Setting> {
        None
    }

    fn set(&mut self, _: &str, _: i32) -> Result<(), Fault> {
        Err(Fault::NotFound)
    }

    fn settings(&self) -> &'static [&'static str] {
        &[]
    }

    fn set_zone(&mut self, _: Zone) {}
}

impl Net for Remote<'_> {
    fn link(&self) -> Option<Link> {
        None
    }

    fn link_now(&mut self) -> Option<Link> {
        if let Some(Reply::Link(link)) = self.at_once(Ask::Link) { link } else { None }
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        if let Some(Reply::Line(line)) = self.at_once(Ask::Open(way)) { line.map(LineId) } else { Err(lost()) }
    }

    fn stage(&mut self, line: LineId) -> Stage {
        if let Some(Reply::Stage(stage)) = self.at_once(Ask::Stage(line.0)) { stage } else { Stage::Failed(lost()) }
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        self.turn(line, data, 0).0
    }

    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], _: Option<u8>) -> Option<u64> {
        if let Some(Reply::Sent(at)) = self.at_once(Ask::SendTo { line: line.0, to, data: Raw(data.into()) }) { at } else { None }
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        self.turn(line, &[], 1).1.pop()
    }

    fn turn(&mut self, line: LineId, out: &[u8], most: usize) -> (usize, Vec<News>, Stage) {
        match self.at_once(Ask::Turn { line: line.0, out: Raw(out[..out.len().min(PIECE)].into()), most }) {
            Some(Reply::Turn(sent, news, stage)) => {
                self.moved |= sent > 0 || !news.is_empty();
                (sent, news, stage)
            }
            _ => (0, Vec::new(), Stage::Failed(lost())),
        }
    }

    fn finish(&mut self, line: LineId) {
        self.at_once(Ask::Finish(line.0));
    }

    fn close(&mut self, line: LineId) {
        self.at_once(Ask::Close(line.0));
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn answer(&mut self, _: LineId, _: flyback_home::Reply) {}

    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
}

/// What comes through the pipe. The shell is asked beside everything else, as for a file.
struct Fed {
    ctx: Ctx,
    /// It is a file, and stands at its beginning.
    whole: bool,
}

impl Stream for Fed {
    fn next(&mut self) -> Stepping<'_> {
        Box::pin(async {
            self.whole = false;
            let some = self.ctx.world(|w| w.fed()).await.map_err(|why| why.to_string())?;
            Ok(some.map(Batch::Bytes))
        })
    }

    fn seek(&mut self, to: u64) -> bool {
        to == 0 && self.whole
    }
}

type Going = Pin<Box<dyn Future<Output = Res<Input>>>>;

fn begin(ctx: Ctx, job: Job, books: &'static [Book]) -> Going {
    let command = crate::table::find(&job.command).map(|c| c.name);
    let words: Vec<Word> = job.words.into_iter().map(|(text, quoted)| Word { text, quoted }).collect();
    let about = job.about;
    let (flags, input) = (crate::table::Flags::from(job.flags), job.input.map(|whole| Box::new(Fed { ctx: ctx.clone(), whole }) as Input));
    Box::pin(async move {
        let ctx = &ctx;
        match command.unwrap_or(&job.command) {
            "ed" => crate::ed::ed(ctx, flags, words.into_iter().next().map(|w| w.text), input, commands::is_seen(ctx)).await,
            "patch" => crate::patch::patch(ctx, flags, words, input).await,
            "cpio" => crate::cpio::cpio(ctx, flags, words, input).await,
            "art" => crate::art::art(ctx, flags, words, input).await,
            "get" => crate::get::get(ctx, flags, words).await,
            "finger" => crate::query::finger(ctx, &flags, words),
            "whois" => crate::query::whois(ctx, &flags, words),
            "screen" => crate::steer::screen(ctx, &flags, words).await,
            "press" => crate::steer::press(ctx, &flags, words).await,
            "part" => crate::part::part(ctx, flags, words).await,
            "irc" => crate::irc::irc(ctx, flags, words).await,
            "news" => crate::news::news(ctx, flags, words).await,
            "gopher" | "gemini" => crate::gopher::gopher(ctx, command.unwrap_or_default(), flags, words).await,
            command @ ("curl" | "wget") => crate::fetch::by_ftp(ctx, if command == "wget" { "wget" } else { "curl" }, flags, words).await,
            "ftp" => crate::ftp::ftp(ctx, flags, words, input).await,
            "man" => {
                let typed: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
                crate::manual::man(ctx, books, flags.iter().rfind(|f| f.0 == 'k').map(|f| f.1.as_str()), &typed)
            }
            "ask" => crate::ask::ask(ctx, flags, words, about, books).await,
            "bc" => match input {
                Some(input) => Ok(crate::bc::bc(input, flags.iter().any(|f| f.0 == 'l'))),
                None => crate::bc::talk(ctx, flags.iter().any(|f| f.0 == 'l')).await.map(|()| none()),
            },
            "diff" => commands::diff(ctx, Args { command: "diff", flags, words }, input).await,
            "hdimage" => commands::hard_disk(ctx, Args { command: "hdimage", flags, words }).await,
            "floppy" => Ok(crate::floppy::floppy(ctx, flags, words)),
            STORY => {
                let path = words.first().map(|w| w.text.clone()).unwrap_or_default();
                crate::story::play(ctx, &ctx.find(&path).await?).await.map(|()| none())
            }
            other => Err(format!("{other}: isn't in this file")),
        }
    })
}

/// Does what the shell wants. The program's code at its end is for nobody. `books`: the chapters of the manual, for `man` and `ask`.
pub fn run(wire: &mut dyn Wire, books: &'static [Book]) {
    let mut world = Remote { wire, open: None, reply: None, moved: false, gone: false, shell_us: 0, heard: 0, time: 0, zone: Zone::Utc, door: Door::default() };
    let first = Say { tells: Vec::new(), state: None, ask: Some((Ask::Job(VERSION), true)), step: Step::Works { us: 0 } };
    let Some(Hear { reply: Some(Reply::Job(job)), .. }) = world.say(&first) else { return };
    let job = *job;
    world.zone = job.zone;
    let ctx = Ctx { folder: job.folder.clone(), columns: job.columns, screen: job.screen && !job.sure, shown: job.screen, elsewhere: job.elsewhere, sure: job.sure, before: job.before, ..Ctx::default() };
    ctx.port.borrow_mut().reads = job.reads.clone();
    let mut desk = Desk { state: State::default(), reads: !job.reads.is_empty(), more: VecDeque::new(), ctx: ctx.clone(), world, idle: 0, looked: 0 };
    let Some(begun) = desk.drive(begin(ctx, job, books)) else { return };
    let mut said = match begun {
        Ok(said) => said,
        Err(why) => return desk.over(Step::Began(Err(why))),
    };
    desk.over(Step::Began(Ok(())));
    loop {
        let Some(batch) = desk.drive(said.next()) else { return };
        let open = said.is_open();
        match batch {
            Ok(Some(Batch::Bytes(data))) => {
                for piece in data.chunks(PIECE) {
                    desk.over(Step::Bytes { data: Raw(piece.into()), open });
                }
            }
            Ok(Some(Batch::Things(things))) => {
                let row = |thing| match thing {
                    Thing::Row(line, _) => line,
                    other => text::line(flyback_home::Ink::Normal, other.text()),
                };
                desk.over(Step::Lines { rows: things.into_iter().map(row).collect(), open });
            }
            Ok(None) => return desk.over(Step::Ends(Ok(()))),
            Err(why) => return desk.over(Step::Ends(Err(why))),
        }
    }
}

/// It only let others have a turn, and has more to do.
#[derive(Default)]
struct Again(AtomicBool);

impl Wake for Again {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Relaxed);
    }
}

struct Desk<'a> {
    ctx: Ctx,
    world: Remote<'a>,
    /// What the shell knows of the port.
    state: State,
    /// The line reads files.
    reads: bool,
    /// Said, and too much for one message.
    more: VecDeque<Tell>,
    /// Steps since something has happened.
    idle: u32,
    /// When the shell was heard last.
    looked: u64,
}

impl Desk<'_> {
    /// `None`: the shell is gone.
    fn drive<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        let mut work = pin!(work);
        let again = Arc::new(Again::default());
        let waker = Waker::from(again.clone());
        let context = &mut Context::from_waker(&waker);
        loop {
            let begun = self.world.wire.micros();
            self.ctx.port.borrow_mut().now = self.world.clock();
            Port::turn(&self.ctx.port, &mut self.world);
            let done = work.as_mut().poll(context);
            // What it asks now goes along at once.
            if done.is_pending() {
                Port::turn(&self.ctx.port, &mut self.world);
            }
            let hung = self.ctx.port.borrow().hung.take();
            for line in hung {
                Net::close(&mut self.world, line);
            }
            if self.world.gone {
                return None;
            }
            if let Ready(done) = done {
                return Some(done);
            }
            let favour = self.ctx.port.borrow_mut().favour.take();
            if let Some(favour) = favour {
                self.grant(favour)?;
                continue;
            }
            let (tells, state) = self.news();
            let ask = self.world.open.as_mut().and_then(|open| (!core::mem::replace(&mut open.2, true)).then(|| (open.1.clone(), false)));
            let now = self.world.wire.micros();
            let says = !tells.is_empty() || state.is_some() || ask.is_some();
            let paused = again.0.swap(false, Relaxed);
            let works = take(&mut self.world.moved) || paused || now - begun > BUSY_US;
            self.idle = if says || works { 0 } else { self.idle.saturating_add(1) };
            if !says && works && now < self.looked + LOOK_US {
                continue;
            }
            let us = match self.world.open {
                _ if works || !self.more.is_empty() || self.ctx.port.borrow().rescue.is_some() => 0,
                Some(_) => LONGEST_US,
                None => (self.idle.saturating_sub(QUICK).saturating_mul(500)).min(LONGEST_US),
            };
            let hear = self.world.say(&Say { tells, state, ask, step: Step::Works { us } })?;
            self.looked = self.world.wire.micros();
            self.hears(hear);
        }
    }

    /// The person is with somebody else until it is done.
    fn grant(&mut self, favour: Favour) -> Option<()> {
        let (tells, state) = self.last_news()?;
        let hear = self.world.say(&Say { tells, state, ask: Some((Ask::Favour(favour), true)), step: Step::Works { us: 0 } })?;
        let done = if let Some(Reply::Favour(done)) = &hear.reply { done.clone() } else { Err(lost().to_string()) };
        self.hears(Hear { reply: None, ..hear });
        self.ctx.port.borrow_mut().favoured = Some(done);
        Some(())
    }

    /// The shell takes it when somebody wants it.
    fn over(&mut self, step: Step) {
        let Some((tells, state)) = self.last_news() else { return };
        if let Some(hear) = self.world.say(&Say { tells, state, ask: None, step }) {
            self.looked = self.world.wire.micros();
            self.hears(hear);
        }
        self.idle = 0;
    }

    /// All that is left for one message. What is more than that is said here.
    fn last_news(&mut self) -> Option<(Vec<Tell>, Option<State>)> {
        loop {
            let (tells, state) = self.news();
            if self.more.is_empty() {
                return Some((tells, state));
            }
            let hear = self.world.say(&Say { tells, state, ask: None, step: Step::Works { us: 0 } })?;
            self.hears(hear);
        }
    }

    /// What the command has left at the port since.
    fn news(&mut self) -> (Vec<Tell>, Option<State>) {
        let port = &mut *self.ctx.port.borrow_mut();
        let tells = &mut self.more;
        for out in port.out.drain(..) {
            tells.push_back(match out {
                Out::More(line) => Tell::More(line),
                Out::Lines(lines) => Tell::Lines(lines),
                Out::Status(words) => Tell::Status(words),
                // A name of a server's may be in there.
                Out::Question { text, buttons } => Tell::Question(text.chars().take(talk::QUESTION / 4).collect(), buttons),
                Out::Cells(cells) => Tell::Cells(Arc::unwrap_or_clone(cells)),
                _ => continue,
            });
        }
        tells.extend(port.faults.drain(..).map(Tell::Fault));
        tells.extend(port.code.take().map(Tell::Code));
        if let Some((from, mut text)) = port.rescue.take() {
            if text.len() > talk::RESCUED {
                let rest = text.split_off(text.floor_char_boundary(talk::RESCUED));
                port.rescue = Some((from + text.len(), rest));
            }
            tells.push_back(Tell::Rescue(from, text));
        }
        if !port.bells.is_empty() {
            tells.push_back(Tell::Bells(port.bells.drain(..).collect()));
        }
        let mut n = tells.len().min(talk::TELLS);
        if let Some((second, _)) = tells.iter().enumerate().filter(|t| matches!(t.1, Tell::Question(..))).nth(1) {
            n = n.min(second);
        }
        let tells: Vec<Tell> = tells.drain(..n).collect();
        if !self.more.is_empty() {
            // How it stands is said behind its words.
            return (tells, None);
        }
        let state = State {
            reading: port.reading,
            secret: port.secret,
            awake: port.awake,
            open: port.open,
            escape: port.escape.is_some(),
            call: port.call.as_ref().map_or(0, |call| 1 + call.is_story as u8),
            failure: port.failure,
            has_read: self.reads && port.reads.is_empty(),
            unfinished: port.unfinished.clone(),
            farewell: port.farewell.clone(),
        };
        let is_new = state != self.state;
        if is_new {
            self.state = state.clone();
        }
        (tells, is_new.then_some(state))
    }

    fn hears(&mut self, hear: Hear) {
        if !hear.did.is_empty() || hear.line.is_some() || hear.answer.is_some() || hear.escape || hear.reply.is_some() {
            self.idle = 0;
        }
        if hear.line.is_some() {
            // So it is at the shell's port since.
            (self.state.reading, self.state.open) = (false, false);
        }
        if hear.reply.is_some() {
            self.world.reply = hear.reply;
        }
        let port = &mut *self.ctx.port.borrow_mut();
        (port.now, port.asleep, port.screen, port.terminal, port.dressed) = (self.world.shell_us, hear.asleep, hear.screen, hear.terminal, hear.dressed);
        if hear.line.is_some() {
            // What was typed ended the line.
            port.open = false;
        }
        port.line = hear.line.or(port.line.take());
        port.answer = hear.answer.or(port.answer);
        port.escape = port.escape.map(|was| was || hear.escape);
        if let Some(call) = &mut port.call {
            for did in hear.did {
                match did {
                    talk::Did::Key(key, held) => call.did(Did::Key(key, held)),
                    talk::Did::Mouse(mouse) => call.did(Did::Mouse(mouse)),
                    talk::Did::Menu => call.menu(),
                }
            }
        }
    }
}
