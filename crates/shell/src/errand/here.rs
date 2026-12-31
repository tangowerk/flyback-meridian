//! The shell's side of a command in Beam's own program: fetches the file, looks whether it is ours, and does what it asks for.

use super::{
    FILE, Favour, STORY, VERSION,
    pack::{Pack, Raw},
    talk::{Ask, Did, Hear, Job, PIECE, Reply, Say, State, Step, Tell},
};
use crate::{
    call::{self, Call},
    commands,
    net::Wire,
    parse::Word,
    path,
    program::{self, Running},
    streams::{Batch, Input, Step as Stepping, Stream},
    text,
    work::{Ctx, Found, Out, Res, Thing, pause},
};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, sync::Arc, vec::Vec};
use core::{cell::RefCell, future::{Future, poll_fn}, mem::take, pin::Pin, task::Poll::{Pending, Ready}};
use luneo_beam_app::App;
use luneo_beam_home::{Answer, Cells, Fault, LineId, Look, World, places, process::{self, Begin, End, News, Want, errno}};

/// So long nothing is said if nothing happens: whatever the other side wants.
const LONGEST_US: u32 = 100_000;
/// Lines of news from the network at a time.
const SOME: usize = 64;
const MOST_LINES: usize = 6;
/// Cells of a screen.
const COLUMNS: usize = 200;
const ROWS: usize = 100;
const MOST_WORDS: usize = 1000;

/// Runs a command that isn't in the kernel, as if it were.
pub(crate) async fn run(ctx: &Ctx, command: &'static str, flags: Vec<(char, String)>, words: Vec<Word>, mut input: Option<Input>) -> Res<Input> {
    let name = if command == STORY { "run" } else { command };
    let file = file(ctx, name).await?;
    let (zone, now) = ctx.now(|w| (w.zone(), w.now())).await;
    let job = Job {
        command: command.into(),
        flags,
        words: words.into_iter().map(|w| (w.text, w.quoted)).collect(),
        folder: ctx.folder.clone(),
        columns: ctx.columns,
        screen: ctx.screen,
        elsewhere: ctx.elsewhere,
        sure: ctx.sure,
        before: ctx.before,
        input: input.as_mut().map(|i| i.seek(0)),
        reads: ctx.port.borrow().reads.clone(),
        zone,
    };
    let begin = Begin { words: [command.into()].into(), values: Vec::new(), folder: "/".into(), person: [false; 3], size: (80, 25), now, seed: [0; 32] };
    let id = ctx.world(move |w| w.start_tool(&file, &begin)).await.map_err(|why| format!("{name}: {why}"))?;
    let state = State { reads: job.reads.clone(), ..State::default() };
    let mut errand = Errand {
        held: Running(id, ctx.clone()), ctx: ctx.clone(), name, command, job: Some(job), state, lines: Vec::new(), input: Rc::new(RefCell::new(input)), going: None, came: None, waits: false, said: Vec::new(), open: false, rescue: String::new(), over: false, time: now,
    };
    match errand.step().await? {
        Step::Began(begun) => begun?,
        _ => return Err(errand.nonsense()),
    }
    Ok(Box::new(errand))
}

/// A text adventure has the screen until it is over.
pub(crate) async fn story(ctx: &Ctx, found: &Found) -> Res<()> {
    call::needs_person(ctx, "run")?;
    run(ctx, STORY, Vec::new(), [Word { text: found.path.clone(), quoted: true }].into(), None).await.map(drop)
}

/// The program, if it is there and Beam's own. What people hear if not says what to do.
async fn file(ctx: &Ctx, command: &str) -> Res<Arc<Vec<u8>>> {
    let missing = |why: &str| format!("{command}: {FILE}.app {why}. It comes with every update of Beam, and belongs into /apps");
    let path = ctx.world(|w| w.helper(FILE)).await.map_err(|why| missing(&why.to_string()))?.ok_or_else(|| missing("is missing"))?;
    let entry = ctx.find(&path).await?.entry;
    if let Some(file) = program::kept(ctx, &path, &entry, true) {
        return Ok(file);
    }
    let whole = program::whole(ctx, &path, &entry).await?;
    let sum = program::sum(&whole).await;
    let app = App::read(&whole).map_err(|why| missing(&format!("can't be used: {why}")))?;
    if !ctx.world(move |w| w.is_ours(FILE, &sum)).await.unwrap_or(false) {
        return Err(missing("isn't the one of this Beam"));
    }
    // All of the program lies where an app has its constants.
    let file = Arc::new(Vec::from(app.parts.constants));
    program::keep(ctx, &path, &entry, true, &file);
    Ok(file)
}

type Going = Pin<Box<dyn Future<Output = Reply>>>;

struct Errand {
    held: Running,
    ctx: Ctx,
    command: &'static str,
    /// What people hear it is.
    name: &'static str,
    /// Until it was fetched.
    job: Option<Job>,
    state: State,
    /// Into the network. They are closed with it.
    lines: Vec<Wire>,
    input: Rc<RefCell<Option<Input>>>,
    /// What it has asked and can wait for, and the answer.
    going: Option<Going>,
    came: Option<Reply>,
    /// It has said something that somebody has now, and hears nothing until that one wants more.
    waits: bool,
    /// Its last words, if it crashes.
    said: Vec<u8>,
    open: bool,
    rescue: String,
    over: bool,
    /// Since 1970, as of the last question.
    time: u64,
}

impl Drop for Errand {
    /// Whatever it had is free again, also if it was stopped.
    fn drop(&mut self) {
        let Ok(mut port) = self.ctx.port.try_borrow_mut() else { return };
        let port = &mut *port;
        if !self.rescue.is_empty() {
            port.clipboard = take(&mut self.rescue);
        }
        if self.state.call > 0 {
            port.call = None;
        }
        if self.state.awake {
            port.awake = false;
        }
        if self.state.reading {
            (port.reading, port.secret) = (false, false);
        }
    }
}

impl Errand {
    fn nonsense(&self) -> String {
        format!("{}: {FILE}.app says what it shouldn't", self.name)
    }

    /// Tells it something, and hears what there is by now.
    async fn exchange(&mut self, tell: Option<process::Reply>) -> Option<Look> {
        let (id, mut tell) = (self.held.0, tell);
        let (time, look) = self.ctx.now(move |w| {
            if let Some(tell) = tell.take() {
                w.tell_tool(id, tell);
            }
            (w.now(), w.look_at_tool(id))
        }).await;
        self.time = time;
        look
    }

    /// Until it has something for whoever is behind it, or has come to its end.
    async fn step(&mut self) -> Res<Step> {
        let mut tell = if take(&mut self.waits) { Some(process::Reply::Beam(self.hear(None).packed())) } else { None };
        loop {
            let Some(look) = self.exchange(tell.take()).await else { continue };
            for news in look.news {
                if let News::Out(bytes) | News::Errors(bytes) = news {
                    let room = MOST_WORDS.saturating_sub(self.said.len());
                    self.said.extend(bytes.into_iter().take(room));
                }
            }
            if let Some(end) = look.end {
                return Err(self.crashed(end));
            }
            tell = match look.want {
                None => continue,
                Some(Want::Beam(bytes)) => {
                    let Some(Say { tells, state, ask, step }) = Say::whole(&bytes) else { return Err(self.nonsense()) };
                    self.apply(tells, state)?;
                    let Step::Works { us } = step else {
                        self.waits = true;
                        return Ok(step);
                    };
                    let hear = match ask {
                        Some((ask, true)) => {
                            let reply = self.at_once(ask).await?;
                            self.brief(Some(reply))
                        }
                        Some((ask, false)) => {
                            self.going = Some(self.some_time(ask)?);
                            self.works(us).await
                        }
                        None => self.works(us).await,
                    };
                    let bytes = hear.packed();
                    Some(process::Reply::Beam(if bytes.len() <= process::MOST_BEAM { bytes } else { return Err(format!("{}: that is too much at once", self.name)) }))
                }
                // It has nothing else of the world.
                Some(_) => Some(process::Reply::No(errno::NOSYS)),
            };
        }
    }

    fn crashed(&mut self, end: End) -> String {
        self.ctx.port.borrow_mut().crashed = true;
        let said = text::decode(&self.said);
        let why = said.lines().last().filter(|l| !l.is_empty()).map(String::from).or(end.why).unwrap_or_else(|| "has ended".into());
        format!("{}: {why}", self.name)
    }

    /// Waits until something has happened that it wants to know, but no longer than this.
    async fn works(&mut self, us: u32) -> Hear {
        let port = self.ctx.port.clone();
        let until = port.borrow().now + u64::from(us.min(LONGEST_US));
        poll_fn(|cx| {
            if let Some(going) = &mut self.going
                && let Ready(reply) = going.as_mut().poll(cx)
            {
                (self.going, self.came) = (None, Some(reply));
            }
            let is_new = {
                let port = port.borrow();
                port.now >= until || port.line.is_some() || port.answer.is_some() || port.call.as_ref().is_some_and(Call::has_some)
            };
            if is_new || self.came.is_some() { Ready(()) } else { Pending }
        }).await;
        let reply = self.came.take();
        self.hear(reply)
    }

    /// For whoever is in the middle of something, and only wants this answer: what a person has done has to wait.
    fn brief(&self, reply: Option<Reply>) -> Hear {
        let port = self.ctx.port.borrow();
        Hear { now: port.now, time: self.time, asleep: port.asleep, screen: port.screen, terminal: port.terminal, reply, ..Hear::default() }
    }

    /// What there is to be known.
    fn hear(&mut self, reply: Option<Reply>) -> Hear {
        let mut hear = self.brief(reply);
        let port = &mut *self.ctx.port.borrow_mut();
        hear
            .did
            .extend(port.call.iter_mut().flat_map(|call| core::iter::from_fn(|| call.take())).map(|did| match did {
                Some(call::Did::Key(key, held)) => Did::Key(key, held),
                Some(call::Did::Mouse(mouse)) => Did::Mouse(mouse),
                None => Did::Menu,
            }));
        hear.answer = port.answer.take();
        hear.line = port.line.take();
        if hear.line.is_some() {
            (port.reading, self.state.reading, self.state.open) = (false, false, false);
        }
        hear
    }

    /// What the command has left at its port goes to ours.
    fn apply(&mut self, tells: Vec<Tell>, state: Option<State>) -> Res<()> {
        let ctx = &self.ctx;
        if let Some(new) = state {
            let port = &mut *ctx.port.borrow_mut();
            let old = core::mem::replace(&mut self.state, new);
            let new = &self.state;
            if new.reading != old.reading {
                port.reading = new.reading;
            }
            (port.secret, port.awake, port.failure) = (new.secret, new.awake, new.failure);
            if new.call != old.call {
                port.call = match new.call {
                    0 => None,
                    1 => Some(Call::own()),
                    _ => Some(Call::of_story()),
                };
            }
            if new.reads != old.reads {
                port.reads = new.reads.clone();
            }
            port.unfinished.retain(|p| !old.unfinished.contains(p));
            port.unfinished.extend(new.unfinished.iter().cloned());
            port.farewell = new.farewell.clone();
        }
        for tell in tells {
            let out = match tell {
                Tell::More(line) => Out::More(line),
                Tell::Lines(lines) => Out::Lines(lines),
                Tell::Status(words) => Out::Status(words),
                Tell::Question(text, buttons) => {
                    ctx.port.borrow_mut().answer = None;
                    Out::Question { text, buttons }
                }
                Tell::Cells(cells) if fits(&cells) => Out::Cells(Arc::new(cells)),
                Tell::Cells(_) => return Err(self.nonsense()),
                Tell::Fault(why) => {
                    ctx.fault(why);
                    continue;
                }
                Tell::Code(code) => {
                    ctx.code(code);
                    continue;
                }
                Tell::Rescue(text) => {
                    self.rescue = text;
                    continue;
                }
                Tell::Bells(bells) => {
                    ctx.port.borrow_mut().bells.extend(bells.into_iter().take(4));
                    continue;
                }
            };
            ctx.port.borrow_mut().out.push(out);
        }
        // Behind its own words.
        ctx.port.borrow_mut().open = self.state.open;
        Ok(())
    }

    fn line(&self, line: u32) -> Res<LineId> {
        self.lines.iter().map(Wire::id).find(|l| l.0 == line).ok_or_else(|| self.nonsense())
    }

    async fn at_once(&mut self, ask: Ask) -> Res<Reply> {
        let ctx = self.ctx.clone();
        Ok(match ask {
            Ask::Job(version) => {
                let job = self.job.take().ok_or_else(|| self.nonsense())?;
                if version != VERSION {
                    return Err(format!("{}: {FILE}.app is of another Beam: update again", self.name));
                }
                Reply::Job(job)
            }
            Ask::Guest => Reply::Guest(ctx.now(|w| w.guest_at()).await),
            Ask::Link => Reply::Link(ctx.now(|w| w.net().link()).await),
            Ask::Open(_) if self.lines.len() >= MOST_LINES => Reply::Line(Err(Fault::Other("too many lines".into()))),
            Ask::Open(way) => Reply::Line(match Wire::open(&ctx, way).await {
                Ok(line) => {
                    let id = line.id().0;
                    self.lines.push(line);
                    Ok(id)
                }
                Err(why) => Err(Fault::Other(why)),
            }),
            Ask::Stage(line) => {
                let line = self.line(line)?;
                Reply::Stage(ctx.now(move |w| w.net().stage(line)).await)
            }
            Ask::Turn { line, out, most } => {
                let line = self.line(line)?;
                let (sent, news, stage) = ctx.now(move |w| w.net().turn(line, &out.0, most.min(SOME))).await;
                Reply::Turn(sent, news, stage)
            }
            Ask::SendTo { line, to, data } => {
                let line = self.line(line)?;
                Reply::Sent(ctx.now(move |w| w.net().send_to(line, to, &data.0, None)).await)
            }
            Ask::Finish(line) => {
                let line = self.line(line)?;
                ctx.now(move |w| w.net().finish(line)).await;
                Reply::Done(Ok(()))
            }
            Ask::Close(line) => {
                let line = self.line(line)?;
                self.lines.retain(|l| l.id() != line);
                Reply::Done(Ok(()))
            }
            Ask::Favour(what) => Reply::Favour(Box::pin(favour(&ctx, what)).await),
            other => self.some_time(other)?.await,
        })
    }

    /// Files and the pipe, beside everything else.
    fn some_time(&mut self, ask: Ask) -> Res<Going> {
        // Commands that speak with strangers have no business in Beam's own folder.
        let is_near = matches!(self.command, "ed" | "patch" | "ftp");
        let no = |path: &str| match () {
            _ if path::whole("/", path) != path => Some(Fault::NotFound),
            _ if !is_near && places::is_ours(path) => Some(Fault::ReadOnly),
            _ => None,
        };
        Ok(match ask {
            Ask::List(path) => self.asks(no(&path), Reply::Entries, move |w| w.list(&path)),
            Ask::Entry(path) => self.asks(no(&path), Reply::Entry, move |w| w.entry(&path)),
            Ask::Read { path, from, len } => {
                let mut buffer = alloc::vec![0; len.min(PIECE)];
                self.asks(no(&path), Reply::Bytes, move |w| w.read(&path, from, &mut buffer).map_ok(|n| {
                    let mut data = take(&mut buffer);
                    data.truncate(n);
                    Raw(data)
                }))
            }
            Ask::Write { path, from, data } => {
                let no = no(&path).or_else(|| self.is_written(&path));
                self.asks(no, Reply::Done, move |w| w.write(&path, from, &data.0))
            }
            Ask::MakeFolder(path) => self.asks(no(&path), Reply::Done, move |w| w.make_folder(&path)),
            Ask::Remove(path) => self.asks(no(&path), Reply::Done, move |w| w.remove(&path)),
            Ask::Rename(from, to) => self.asks(no(&from).or(no(&to)), Reply::Done, move |w| w.rename(&from, &to)),
            Ask::Replace(from, to) => {
                let no = no(&from).or(no(&to)).or_else(|| self.is_written(&to));
                self.asks(no, Reply::Done, move |w| w.replace(&from, &to))
            }
            Ask::Settle(path) => self.asks(no(&path), Reply::Done, move |w| w.settle(&path)),
            Ask::Input => {
                let input = self.input.clone();
                Box::pin(async move {
                    let Some(mut from) = input.take() else { return Reply::Input(Ok(None)) };
                    let some = loop {
                        match from.next().await {
                            Ok(Some(batch)) => {
                                let bytes = batch.bytes();
                                if !bytes.is_empty() {
                                    break Ok(Some(Raw(bytes)));
                                }
                            }
                            Ok(None) => break Ok(None),
                            Err(why) => break Err(why),
                        }
                    };
                    if matches!(some, Ok(Some(_))) {
                        input.replace(Some(from));
                    }
                    Reply::Input(some)
                })
            }
            _ => return Err(self.nonsense()),
        })
    }

    fn asks<T: 'static>(&self, no: Option<Fault>, reply: fn(Result<T, Fault>) -> Reply, what: impl FnMut(&mut dyn World) -> Answer<T> + 'static) -> Going {
        let ctx = self.ctx.clone();
        Box::pin(async move {
            reply(match no {
                Some(why) => Err(why),
                None => ctx.world(what).await,
            })
        })
    }

    /// The same line leads its words there.
    fn is_written(&self, path: &str) -> Option<Fault> {
        crate::safe::is_written(&self.ctx, path).then(|| Fault::Other("is being written by the same line".into()))
    }
}

fn fits(cells: &Cells) -> bool {
    cells.columns <= COLUMNS && cells.rows <= ROWS && cells.cells.len() == cells.columns * cells.rows && cells.status.len() <= 2
}

/// What the shell does itself, while the command waits.
async fn favour(ctx: &Ctx, what: Favour) -> Res<()> {
    match what {
        Favour::Edit(path) => crate::page::edit(ctx, &path, false).await,
        Favour::Launch(path) => {
            let found = ctx.find(&path).await?;
            let shown = commands::launch(ctx, found).await;
            ctx.port.borrow_mut().leaving = false;
            // From here on this only goes on once the picture isn't in front any more.
            pause().await;
            shown.map(|_| ())
        }
        Favour::Telnet { address, port, name } => call::telnet(ctx, Vec::new(), [address, port.to_string()].map(|text| Word { text, quoted: true }).into(), Some(&name)).await,
    }
}

impl Stream for Errand {
    fn next(&mut self) -> Stepping<'_> {
        Box::pin(async {
            // Some ask again.
            if self.over {
                return Ok(None);
            }
            let (batch, open) = match self.step().await? {
                Step::Lines { rows, open } => (Batch::Things(rows.into_iter().map(|row| Thing::Row(row, None)).collect()), open),
                Step::Bytes { data, open } => (Batch::Bytes(data.0), open),
                Step::Ends(done) => {
                    self.rescue.clear();
                    self.over = true;
                    return done.map(|()| None);
                }
                _ => return Err(self.nonsense()),
            };
            self.open = open;
            Ok(Some(batch))
        })
    }

    fn is_open(&self) -> bool {
        self.open
    }
}
