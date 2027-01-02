//! The shell's side of a command in Flyback's own program: fetches the file, looks whether it is ours, and does what it asks for.

use super::{
    FILE, Favour, STORY, TO_MODELS, TO_SEARCH, TO_TALK, VERSION,
    leave::{Deed, Leave, MOST_MADE, Made},
    pack::{Pack, Raw},
    talk::{Ask, BUTTON, BUTTONS, Did, Hear, Job, NAMES, PIECE, QUESTION, Reply, Say, State, Step, TELLS, Tell},
    ways::Ways,
};
use crate::{
    board::Board,
    call::{self, Call},
    commands, links,
    net::Wire,
    parse::Word,
    program::{self, Running},
    streams::{Batch, Input, Step as Stepping, Stream},
    text,
    work::{Ctx, Found, Out, Res, Thing, pause},
};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, sync::Arc, vec::Vec};
use core::{cell::RefCell, future::{Future, poll_fn}, mem::take, pin::Pin, task::Poll::{Pending, Ready}};
use flyback_package::App;
use flyback_home::{Answer, BlockDeed, Cells, Fault, Gift, Given, Ipv4Addr, Kind, LineId, Link, Look, News as Line, SocketAddrV4, Way, World, is_outside, process::{self, Begin, End, News, Want, errno}};

/// So long nothing is said if nothing happens: whatever the other side wants.
const LONGEST_US: u32 = 100_000;
/// Lines of news from the network at a time.
const SOME: usize = 64;
const MOST_LINES: usize = 6;
/// Cells of a screen.
const COLUMNS: usize = 200;
const ROWS: usize = 100;
/// `ed` has no larger text, and a line feed for each line.
const MOST_RESCUED: usize = 3 << 20;
const MOST_WORDS: usize = 1000;
/// Of what is piped to `ftp`: its commands.
const PIPED: usize = 64 << 10;
/// So long the card may take until its lists are read.
const DOOR_US: u64 = 8_000_000;

/// Runs a command that isn't in the kernel, as if it were.
pub(crate) async fn run(ctx: &Ctx, command: &'static str, flags: Vec<(char, String)>, words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    run_on(ctx, command, flags, words, input, None).await
}

/// `fresh`: a file that whoever calls this has just made, for it. Nobody has anything in there yet.
pub(crate) async fn run_on(ctx: &Ctx, command: &'static str, flags: Vec<(char, String)>, words: Vec<Word>, mut input: Option<Input>, fresh: Option<String>) -> Res<Input> {
    let name = if command == STORY { "run" } else { command };
    if let Some(guard) = ctx.guard.as_ref().filter(|_| command == "floppy") {
        guard.floppy(words.first().map_or("info", |w| &w.text)).map_err(|why| format!("{name}: {why}"))?;
    }
    let gift = flags.iter().rfind(|f| command == "get" && f.0 == 'g').map(|f| f.1.clone());
    let file = match (file(ctx, name).await, &gift) {
        (Ok(file), _) => file,
        (Err(why), None) => return Err(why),
        // Nobody is asked about what can't be done.
        (Err(why), Some(path)) => {
            if let Some(gift) = take_gift(ctx, path).await {
                gift.end(Given::No(without_name(&why)));
            }
            return Err(why);
        }
    };
    let handed = match gift {
        None => None,
        Some(path) => match Box::pin(handed(ctx, &path)).await? {
            Some(handed) => handed,
            None => return Ok(commands::none()),
        },
    };
    let (zone, now) = ctx.now(|w| (w.zone(), w.now())).await;
    let about = if command == "ask" { Some(crate::stan::about(ctx).await) } else { None };
    let job = Job {
        command: command.into(),
        flags,
        words: words.into_iter().map(|w| (w.text, w.quoted)).collect(),
        folder: ctx.folder.clone(),
        columns: ctx.columns,
        screen: ctx.shown,
        elsewhere: ctx.elsewhere,
        sure: ctx.sure,
        before: ctx.before,
        input: input.as_mut().map(|i| i.seek(0)),
        reads: ctx.port.borrow().reads.clone(),
        zone,
        about,
    };
    let begin = Begin { words: [command.into()].into(), values: Vec::new(), folder: "/".into(), person: [false; 3], size: (80, 25), now, seed: [0; 32] };
    let id = ctx.world(move |w| w.start_tool(&file, &begin)).await.map_err(|why| {
        if let Some(handed) = &handed {
            handed.gift.end(Given::No(why.to_string()));
        }
        format!("{name}: {why}")
    })?;
    let talks = command == "ask" && (job.words.is_empty() || job.about.as_ref().is_some_and(|a| a.talks));
    let mut errand = Errand {
        talks, held: Running(id, ctx.clone()), ctx: ctx.clone(), name, leave: Leave::new(command, &job), ways: Ways::new(command, &job), made: Rc::default(), looks: Looks::Else, cells: None, job: Some(job), state: State::default(), lines: Vec::new(), heads: Vec::new(), input: Rc::new(RefCell::new(input)), rest: Rc::default(), going: None, came: None, waits: false, said: Vec::new(), open: false, rescue: String::new(), over: false, asked: None, time: now, handed, disk: None, image: None, fresh,
    };
    match errand.step().await? {
        Step::Began(begun) => {
            if let (Err(why), Some(handed)) = (&begun, &errand.handed) {
                handed.gift.end(Given::No(without_name(why)));
            }
            begun?;
        }
        _ => return Err(errand.nonsense()),
    }
    Ok(Box::new(errand))
}

/// What an app hands over, and what a person has said to it.
struct Handed {
    gift: Gift,
    starts: bool,
    placed: Option<String>,
}

/// So long nothing counts that is pressed: it was meant for the app.
const SUDDEN_US: u64 = 700_000;

/// The app didn't call the command.
fn without_name(why: &str) -> String {
    why.strip_prefix("get: ").unwrap_or(why).into()
}

fn too_late(gift: &Gift) -> String {
    format!("{} doesn't wait for an answer any more: {} stays there", gift.title, flyback_classic::text::clean(crate::path::name(&gift.path)))
}

async fn take_gift(ctx: &Ctx, path: &str) -> Option<Gift> {
    let whole = ctx.whole(path);
    ctx.now(move |w| w.door().gift.take_if(|g| crate::path::same(&g.path, &whole))).await
}

/// Asks whether Flyback keeps what an app hands over. `None`: no. `Some(None)`: no app has done that, but somebody has typed it.
async fn handed(ctx: &Ctx, path: &str) -> Res<Option<Option<Handed>>> {
    let Some(gift) = take_gift(ctx, path).await else { return Ok(Some(None)) };
    let name: String = flyback_classic::text::clean(crate::path::name(&gift.path)).chars().take(80).collect();
    let from = if gift.from.is_empty() { String::new() } else { format!(", it says from \"{}\"", gift.from) };
    let words = format!("{} has loaded {name}{from}. Shall Flyback put it where files like it are?", gift.title);
    let at = if ctx.sure { Some(2) } else { ctx.ask_while(words, &["Yes, and start it", "Yes", "No"], SUDDEN_US, || gift.is_awaited()).await };
    let Some(at) = at else { return Err(too_late(&gift)) };
    if at > 1 {
        gift.end(Given::No("the person said no".into()));
        return Ok(None);
    }
    Ok(Some(Some(Handed { gift, starts: at == 0, placed: None })))
}

/// A text adventure has the screen until it is over.
pub(crate) async fn story(ctx: &Ctx, found: &Found) -> Res<()> {
    call::needs_person(ctx, "run")?;
    let name = crate::path::name(&found.path);
    ctx.port.borrow_mut().title = Some(name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_lowercase());
    let ended = run(ctx, STORY, Vec::new(), [Word { text: found.path.clone(), quoted: true }].into(), None).await.map(drop);
    // Whoever has started it may go on.
    ctx.port.borrow_mut().title = None;
    ended
}

/// The program, if it is there and Flyback's own. What people hear if not says what to do.
async fn file(ctx: &Ctx, command: &str) -> Res<Arc<Vec<u8>>> {
    let missing = |why: &str| format!("{command}: {FILE}.app {why}: update Flyback again, or copy the one of this Flyback into /apps");
    let path = ctx.world(|w| w.helper(FILE)).await.map_err(|why| missing(&why.to_string()))?.ok_or_else(|| missing("is missing"))?;
    let entry = ctx.find(&path).await?.entry;
    if let Some(file) = program::kept(ctx, &path, &entry, true) {
        return Ok(file);
    }
    let whole = program::whole(ctx, &path, &entry).await?;
    let sum = program::sum(&whole).await;
    let app = App::read(&whole).map_err(|why| missing(&format!("can't be used ({why})")))?;
    if !ctx.world(move |w| w.is_ours(FILE, &sum)).await.unwrap_or(false) {
        return Err(missing("isn't the one of this Flyback"));
    }
    // All of the program lies where an app has its constants.
    let file = Arc::new(Vec::from(app.parts.constants));
    program::keep(ctx, &path, &entry, true, &file);
    Ok(file)
}

type Going = Pin<Box<dyn Future<Output = Reply>>>;

/// What the answer to its last question tells of what a person wants.
#[derive(Default)]
enum Looks {
    #[default]
    Else,
    /// Notes of its own.
    Notes,
    Pipe,
    Entry(String),
}

struct Errand {
    held: Running,
    ctx: Ctx,
    /// What people hear it is.
    name: &'static str,
    /// Until it was fetched.
    job: Option<Job>,
    leave: Leave,
    ways: Ways,
    made: Rc<RefCell<Made>>,
    looks: Looks,
    /// Its question, and the buttons of that, if somebody wants to know what a person says.
    asked: Option<(String, Vec<String>)>,
    /// What is on its screen.
    cells: Option<Arc<Cells>>,
    state: State,
    /// Into the network. They are closed with it.
    lines: Vec<Wire>,
    /// What the shell itself still has to say there first.
    heads: Vec<(LineId, Vec<u8>)>,
    input: Rc<RefCell<Option<Input>>>,
    /// Of what came through the pipe at once and was too much.
    rest: Rc<RefCell<Option<Vec<u8>>>>,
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
    /// `ask` alone: what somebody types there is for him.
    talks: bool,
    /// Since 1970, as of the last question.
    time: u64,
    /// For `get -g`.
    handed: Option<Handed>,
    /// The disk that it may write.
    disk: Option<u32>,
    /// The image that it may write.
    image: Option<String>,
    /// See `run_on`.
    fresh: Option<String>,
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
        if self.state.escape {
            port.escape = None;
        }
        port.disks.extend(self.disk.take());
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
        let mut tell = if take(&mut self.waits) { Some(process::Reply::Flyback(self.hear(None).packed())) } else { None };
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
                Some(Want::Flyback(bytes)) => {
                    let Some(Say { tells, state, ask, step }) = Say::whole(&bytes) else { return Err(self.nonsense()) };
                    self.apply(tells, state)?;
                    // Somebody was away for too long, in the middle of its questions.
                    if let Some(h) = self.handed.as_ref().filter(|h| h.placed.is_none() && !h.gift.is_awaited()) {
                        return Err(too_late(&h.gift));
                    }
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
                    Some(process::Reply::Flyback(if bytes.len() <= process::MOST_FLYBACK { bytes } else { return Err(format!("{}: that is too much at once", self.name)) }))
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
                port.now >= until || port.line.is_some() || port.answer.is_some() || port.escape == Some(true) || port.call.as_ref().is_some_and(Call::has_some)
            };
            if is_new || self.came.is_some() { Ready(()) } else { Pending }
        }).await;
        let reply = self.came.take();
        self.learns(reply.as_ref());
        self.hear(reply)
    }

    fn learns(&mut self, reply: Option<&Reply>) {
        let Some(reply) = reply else { return };
        self.made.borrow_mut().tell(&mut self.ctx.port.borrow_mut());
        match (take(&mut self.looks), reply) {
            (Looks::Notes, Reply::Bytes(Ok(data))) if !data.0.is_empty() => self.ways.has_read(),
            (Looks::Pipe, Reply::Input(Ok(None))) => self.leave.piped(&self.ctx.folder, None),
            (Looks::Pipe, Reply::Input(Ok(Some(data)))) => {
                self.leave.piped(&self.ctx.folder, Some(&data.0));
                if self.name == "ftp" {
                    self.ways.said(&text::decode(&data.0[..data.0.len().min(PIPED)]));
                }
            }
            (Looks::Entry(path), Reply::Entry(Ok(entry))) => self.leave.is_there(&path, entry),
            _ => (),
        }
    }

    /// For whoever is in the middle of something, and only wants this answer: what a person has done has to wait.
    fn brief(&self, reply: Option<Reply>) -> Hear {
        let port = self.ctx.port.borrow();
        Hear { now: port.now, time: self.time, asleep: port.asleep, screen: port.screen, terminal: port.terminal, dressed: port.dressed, reply, ..Hear::default() }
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
        if let (Some(guard), Some(at)) = (&self.ctx.guard, hear.answer)
            && let Some((question, buttons)) = self.asked.take()
        {
            guard.answered(&question, buttons.get(at).map_or("", |b| b));
        }
        hear.line = port.line.take();
        hear.escape = port.escape == Some(true);
        port.escape = port.escape.map(|_| false);
        for did in &hear.did {
            if let Did::Key(key, held) = did {
                self.ways.typed(*key, *held);
            }
        }
        if let Some(line) = &hear.line {
            // A password is no name of anything.
            if !self.state.secret {
                crate::stan::hears(port, line, self.talks);
                self.leave.typed(&self.ctx.folder, line);
                self.ways.said(line);
            }
            (port.reading, self.state.reading, self.state.open) = (false, false, false);
        }
        hear
    }

    /// What the command has left at its port goes to ours.
    fn apply(&mut self, tells: Vec<Tell>, state: Option<State>) -> Res<()> {
        let is_short = |all: &[String], most: usize| all.len() <= most && all.iter().all(|s| s.len() <= QUESTION);
        let asks = |tell: &Tell| matches!(tell, Tell::Question(text, buttons) if text.len() <= QUESTION && buttons.len() <= BUTTONS && buttons.iter().all(|b| b.chars().count() <= BUTTON));
        let questions = tells.iter().filter(|t| matches!(t, Tell::Question(..))).count();
        let may = tells.len() <= TELLS && questions <= 1 && tells.iter().filter(|t| asks(t)).count() == questions && tells.iter().all(|t| self.leave.tell(t));
        if !may || state.as_ref().is_some_and(|s| !is_short(&s.unfinished, MOST_MADE) || !is_short(&s.farewell, NAMES) || !self.leave.state(s)) {
            return Err(self.nonsense());
        }
        let ctx = &self.ctx;
        if let Some(new) = state {
            let port = &mut *ctx.port.borrow_mut();
            let old = core::mem::replace(&mut self.state, new);
            let new = &self.state;
            if new.reading != old.reading {
                port.reading = new.reading;
            }
            if new.escape != old.escape {
                port.escape = new.escape.then_some(false);
            }
            (port.secret, port.awake, port.failure) = (new.secret, new.awake, new.failure);
            if new.call != old.call {
                port.call = match new.call {
                    0 => None,
                    1 => Some(Call::own()),
                    _ => Some(Call::of_story()),
                };
            }
            if new.has_read {
                port.reads.clear();
            }
            let made = &mut *self.made.borrow_mut();
            made.wanted.clone_from(&new.unfinished);
            made.tell(port);
            port.farewell = new.farewell.clone();
        }
        for tell in tells {
            let out = match tell {
                Tell::More(line) => Out::More(line),
                Tell::Lines(lines) => Out::Lines(lines),
                Tell::Status(words) => Out::Status(words),
                Tell::Question(text, buttons) => {
                    ctx.port.borrow_mut().answer = None;
                    self.asked = ctx.guard.is_some().then(|| (text.clone(), buttons.clone()));
                    Out::Question { text, buttons }
                }
                Tell::Cells(cells) if fits(&cells) => {
                    let cells = Arc::new(cells);
                    self.cells = Some(cells.clone());
                    Out::Cells(cells)
                }
                Tell::Cells(_) => return Err(self.nonsense()),
                Tell::Fault(why) => {
                    ctx.fault(why);
                    continue;
                }
                Tell::Code(code) => {
                    ctx.code(code);
                    continue;
                }
                Tell::Rescue(from, text) => {
                    if !self.rescue.is_char_boundary(from) || from + text.len() > MOST_RESCUED {
                        return Err(self.nonsense());
                    }
                    self.rescue.truncate(from);
                    self.rescue.push_str(&text);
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
                    return Err(format!("{}: {FILE}.app is of another Flyback: update Flyback again, or copy the one of this Flyback into /apps", self.name));
                }
                Reply::Job(job.into())
            }
            Ask::Guest => Reply::Guest(ctx.now(|w| w.guest_at()).await),
            Ask::Link => Reply::Link(ctx.now(|w| w.net().link()).await),
            Ask::Open(_) if self.lines.len() >= MOST_LINES => Reply::Line(Err(Fault::Other("too many lines".into()))),
            Ask::Open(way) if !self.leave.way(&way) => return Err(self.nonsense()),
            Ask::Open(Way::Tcp(to @ (TO_TALK | TO_MODELS | TO_SEARCH))) => Reply::Line(self.calls_stan(to).await.map_err(Fault::Other)),
            Ask::Open(way) if self.name == "ask" && !self.may_read(&way).await => Reply::Line(Err(Fault::Other(crate::stan::HOME.into()))),
            Ask::Open(way) if !self.may_call(&way).await => Reply::Line(Err(Fault::Other(format!("{} into the network at home. If you want to go there, type it", self.leader())))),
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
                let mut head = self.heads.iter().position(|h| h.0 == line).map_or(Vec::new(), |at| self.heads.swap_remove(at).1);
                let first = head.len();
                let all = if first == 0 { out.0 } else { [&head[..], &out.0].concat() };
                let ((gone, news, stage), link) = ctx.now(move |w| (w.net().turn(line, &all, most.min(SOME)), w.net().link())).await;
                let sent = gone.saturating_sub(first);
                if gone < first {
                    head.drain(..gone);
                    self.heads.push((line, head));
                }
                for news in &news {
                    if let Line::Packet { from, data, .. } = news {
                        self.ways.heard(*from, data, link.as_ref());
                    }
                }
                Reply::Turn(sent, news, stage)
            }
            Ask::SendTo { line, to, data } => {
                let line = self.line(line)?;
                if !Ways::may_send(to, self.link().await.as_ref()) {
                    return Err(self.nonsense());
                }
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
                self.heads.retain(|h| h.0 != line);
                Reply::Done(Ok(()))
            }
            Ask::Favour(what) if !self.leave.favour(&what) => return Err(self.nonsense()),
            Ask::Favour(Favour::Telnet { address, port, name, login }) => granted(Box::pin(self.telnet(&address, port, &name, &login)).await),
            Ask::Favour(Favour::Placed(path)) => {
                self.handed.iter_mut().for_each(|h| h.placed = Some(path.clone()));
                granted(Ok(()))
            }
            Ask::Favour(Favour::Open(address)) => granted(Box::pin(self.link_out(&address)).await),
            // That was asked together with the rest.
            Ask::Favour(Favour::Launch(_)) if self.handed.as_ref().is_some_and(|h| !h.starts) => granted(Ok(())),
            Ask::Favour(Favour::Launch(path)) if let Some(Handed { gift, placed: Some(placed), .. }) = &self.handed => {
                let (gift, path, placed) = (gift, path.clone(), placed.clone());
                let started = Box::pin(start(&ctx, &path)).await;
                gift.end(Given::Kept { path: placed, started: started.is_ok() });
                if started.is_ok() {
                    pause().await;
                }
                granted(started)
            }
            Ask::Favour(Favour::Launch(path)) if self.name == "get" => {
                let words = format!("Start {} now?", crate::path::name(&path));
                let yes = self.asks("Loaded", &words, &["Start", "Not now"]).await == Some(0);
                granted(if yes { Box::pin(favour(&ctx, Favour::Launch(path))).await } else { Ok(()) })
            }
            Ask::Favour(Favour::Takes(number, what)) => granted(Box::pin(self.takes(number, &what)).await),
            Ask::Favour(Favour::Alters(path, what)) => granted(Box::pin(self.alters(path, &what)).await),
            Ask::Platters if self.leave.has_disks() => Reply::Platters(ctx.now(|w| w.platters()).await),
            // What they say goes back to it.
            Ask::Favour(Favour::See(line)) => Reply::Favour(Box::pin(crate::stan::see(&ctx, &line)).await),
            Ask::Favour(Favour::Offer(plan)) => {
                let goes = Box::pin(crate::stan::offers(&ctx, plan, self.talks)).await;
                Reply::Favour(goes.map(|goes| if goes { super::GOES.into() } else { String::new() }))
            }
            Ask::Favour(Favour::Weigh(line)) => Reply::Favour(Ok(Box::pin(crate::stan::knows(&ctx, &line)).await)),
            Ask::Favour(Favour::Search(words)) => granted(Box::pin(crate::stan::searches(&ctx, &words)).await),
            Ask::Favour(Favour::Page(address)) => granted(Box::pin(crate::stan::reads(&ctx, &address)).await),
            Ask::Favour(Favour::Check(line)) => granted(Box::pin(crate::stan::check(&ctx, &line)).await),
            Ask::Favour(what) => granted(Box::pin(favour(&ctx, what)).await),
            other => {
                // Ours has one of these at a time. Two at once would find what the other one is changing.
                if let Some(first) = self.going.take() {
                    first.await;
                }
                let reply = self.some_time(other)?.await;
                self.learns(Some(&reply));
                reply
            }
        })
    }

    async fn link(&self) -> Option<Link> {
        self.ctx.now(|w| w.net().link_now()).await
    }

    /// To the computer that finds the words for Stan. The program hears neither the address nor the key.
    /// A page that the shell knows of, and never one at home.
    async fn may_read(&self, way: &Way) -> bool {
        let (to, name) = match way {
            Way::Tls { to, host } => (to, Some(host)),
            Way::Tcp(to) => (to, None),
            _ => return true,
        };
        let link = self.link().await;
        let port = self.ctx.port.borrow();
        let Some(crate::stan::Web::Page(host)) = &port.web else { return Ways::may_send(*to, link.as_ref()) };
        is_outside(*to.ip(), link.as_ref()) && name.map_or_else(|| host.parse() == Ok(*to.ip()) || self.ways.is_known_as(*to.ip(), host), |name| name == host)
    }

    async fn calls_stan(&mut self, what: SocketAddrV4) -> Res<u32> {
        let (to, head) = crate::stan::call(&self.ctx, what).await?;
        let line = Wire::open(&self.ctx, Way::Tcp(to)).await?;
        let id = line.id();
        self.heads.push((id, head));
        self.lines.push(line);
        Ok(id.0)
    }

    async fn may_call(&mut self, way: &Way) -> bool {
        let (Way::Tcp(to) | Way::Tls { to, .. } | Way::Private { to, .. } | Way::Trust { to, .. }) = way else { return true };
        let (to, link) = (*to, self.link().await);
        let is_kept = self.leave.has_notes() && !is_outside(*to.ip(), link.as_ref());
        // What is typed while somebody out there talks may be meant for them: that counts for now, but isn't kept.
        let mut allows = is_kept && !self.ways.is_out() && self.ways.is_typed(*to.ip());
        let mut may = self.ways.may_call(to, link.as_ref()) || is_kept && self.was_allowed(to).await;
        if !may && self.leave.may_ask() {
            may = self.asks("At home", &format!("{} to {to}, into the network at home. Go there?", self.leader()), &["No", "Go there"]).await == Some(1);
            allows = may && is_kept;
        }
        if may {
            self.ways.calls(to, link.as_ref());
        }
        if allows {
            let command = self.name;
            self.ctx.now(move |w| w.door().visits.allow(command, to)).await;
        }
        may
    }

    /// Who it is that wants to go home.
    fn leader(&self) -> String {
        if self.ways.is_out() { "A server out there leads".into() } else { format!("The notes of {} lead", self.name) }
    }

    /// Whether a person has let it go there before.
    async fn was_allowed(&self, to: SocketAddrV4) -> bool {
        let (command, port) = (self.name, self.ctx.port.clone());
        // That is on the card, and may still be read.
        let until = port.borrow().now + DOOR_US;
        self.ctx.world(move |w| {
            let door = w.door();
            if door.ready || port.borrow().now > until { Ready(door.visits.has(command, to)) } else { Pending }
        }).await
    }

    /// A question that is the shell's own: whatever the program says, it can't answer this.
    async fn asks(&mut self, title: &str, words: &str, choices: &[&str]) -> Option<usize> {
        let ctx = self.ctx.clone();
        if !ctx.screen || ctx.sure {
            return None;
        }
        let Some(cells) = self.cells.clone() else { return Some(ctx.ask(words.into(), choices).await) };
        // Over what is there, and then all is as before.
        let call = ctx.port.borrow_mut().call.take();
        let answer = Board::over(&ctx, &cells).choose(title, words, choices).await;
        ctx.port.borrow_mut().call = call;
        ctx.out(Out::Cells(cells));
        answer
    }

    /// Nobody changes a disk before a person has read which one, and has typed its name. All of that is the shell's own: the program only says what it means to do.
    /// Asks whether an image may be changed.
    async fn alters(&mut self, path: String, what: &str) -> Res<()> {
        let ctx = self.ctx.clone();
        // Nobody is asked about what won't be done.
        if let Some(guard) = &ctx.guard {
            guard.patches(&path).map_err(|why| why.to_string())?;
        }
        if crate::path::inside(&path, "/net").is_some() {
            return Err("an image on a share is only read here: cp brings it to the card".into());
        }
        is_free(&ctx, &path).map_err(|why| why.to_string())?;
        let Some(file) = ctx.look(&path).await?.filter(|f| !f.is_folder()) else { return Err("it isn't there any more".into()) };
        let is_fresh = self.fresh.as_ref().is_some_and(|f| crate::path::same(f, &path));
        if !is_fresh && !self.is_blank(&path, file.entry.size).await? {
            if !ctx.screen || ctx.sure {
                return Err(format!("{}: something is on it, and only a person can change that, not a script", self.name));
            }
            let words = format!("{}, {}. {}", crate::path::name(&path), text::size(file.entry.size), flyback_classic::text::clean(what));
            if self.asks("Change an image", &words, &["Not now", "Go on"]).await != Some(1) {
                return Err("Nothing was changed.".into());
            }
        }
        let p = path.clone();
        ctx.world(move |w| w.patch(&p, 0, &[])).await.map_err(|why| why.to_string())?;
        self.image = Some(path);
        Ok(())
    }

    /// Whether there are only zeros in it, from its beginning to its end. A person is rather asked than kept waiting for a large one.
    async fn is_blank(&self, path: &str, size: u64) -> Res<bool> {
        const PIECE: usize = 128 << 10;
        const SOON: u64 = 256 << 20;
        let ctx = &self.ctx;
        if size > SOON && ctx.screen && !ctx.sure {
            return Ok(false);
        }
        let mut at = 0;
        while at < size {
            let some = ctx.read(path, at, PIECE.min((size - at) as usize)).await?;
            if some.is_empty() || some.iter().any(|b| *b != 0) {
                return Ok(false);
            }
            at += some.len() as u64;
            if at.is_multiple_of(8 << 20) {
                ctx.status(format!("Looking whether it is empty  {} of {}", text::size(at), text::size(size)));
            }
            if ctx.port.borrow().escape == Some(true) {
                return Err("stopped".into());
            }
            pause().await;
        }
        Ok(true)
    }

    async fn takes(&mut self, number: u32, what: &str) -> Res<()> {
        let ctx = self.ctx.clone();
        if let Some(guard) = &ctx.guard {
            guard.disks().map_err(|why| why.to_string())?;
        }
        if !ctx.screen || ctx.sure {
            return Err(format!("{}: only a person can do that, not a script", self.name));
        }
        let Some(disk) = ctx.now(|w| w.platters()).await.into_iter().find(|d| d.number == number) else { return Err("it isn't there any more".into()) };
        if !disk.locked.is_empty() {
            return Err(disk.locked);
        }
        let names: Vec<&str> = disk.volumes.iter().map(|v| v.0.as_str()).collect();
        let typed = crate::disks::called(&names, &disk.name);
        let on_it = if names.is_empty() { String::new() } else { format!(", with {}", names.join(" and ")) };
        // Two of the same maker may have the same name.
        let which = format!("Disk {number}, {}, {}", disk.name, text::size(disk.blocks * 512));
        let words = format!("{which}{on_it}. {}", flyback_classic::text::clean(what));
        const NOT: &str = "Nothing was changed.";
        if self.asks("Change a disk", &words, &["Not now", "Go on"]).await != Some(1) {
            return Err(NOT.into());
        }
        let question = format!("To do it type its name: {typed}");
        let said = match self.cells.clone() {
            None => {
                ctx.out(Out::Lines(alloc::vec![text::line(flyback_home::Ink::Bright, format!("{which}. {question}"))]));
                let before = ctx.port.borrow().escape;
                let said = ctx.ask_or_leave().await;
                // It hears Escape itself again.
                ctx.port.borrow_mut().escape = before.map(|_| false);
                let Some(said) = said else { return Err(NOT.into()) };
                said
            }
            Some(cells) => {
                let call = ctx.port.borrow_mut().call.take();
                let said = Board::over(&ctx, &cells).ask(&question, "", false).await;
                ctx.port.borrow_mut().call = call;
                ctx.out(Out::Cells(cells));
                said.unwrap_or_default()
            }
        };
        if !said.trim().eq_ignore_ascii_case(typed) {
            return Err(format!("That isn't its name. {NOT}"));
        }
        // Somebody else may have got it while the questions stood there. Who begins in this moment has it alone.
        let begun = ctx.now(move |w| match w.platters().into_iter().find(|d| d.number == number) {
            None => Err("it isn't there any more".into()),
            Some(d) if !d.locked.is_empty() => Err(d.locked),
            Some(_) => match w.platter(number, &BlockDeed::Take) {
                Ready(Err(why)) => Err(why.to_string()),
                begun => Ok(begun.is_ready()),
            },
        }).await?;
        // From now on it has to be given back, also if this is stopped.
        self.disk = Some(number);
        if begun {
            return Ok(());
        }
        ctx.world(move |w| w.platter(number, &BlockDeed::Take)).await.map(drop).map_err(|why| why.to_string())
    }

    async fn link_out(&mut self, address: &str) -> Res<()> {
        let ctx = self.ctx.clone();
        let found = links::Found::new(&ctx, address).await?;
        let (words, answers) = found.question();
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let Some(answer) = self.asks("A link", &words, &answers).await else { return Ok(()) };
        found.open(&ctx, answer).await?;
        {
            let port = &mut *ctx.port.borrow_mut();
            (port.leaving, port.away) = (false, true);
        }
        pause().await;
        ctx.port.borrow_mut().away = false;
        Ok(())
    }

    async fn telnet(&mut self, address: &str, port: u16, name: &str, login: &str) -> Res<()> {
        let ip: Ipv4Addr = address.parse().map_err(|_| self.nonsense())?;
        let short = |text: &str| -> String { flyback_classic::text::clean(text).chars().take(60).collect() };
        // As people know it, if that is where it leads.
        let is_it = name == address || self.ways.is_known_as(ip, name);
        let place = if is_it { short(name) } else { format!("{} ({address})", short(name)) };
        let place = if port == 23 { place } else { format!("{place}:{port}") };
        let mut words = format!("Call {place} with telnet? ");
        let link = self.link().await;
        if !self.ways.may_call(SocketAddrV4::new(ip, port), link.as_ref()) {
            words += "It is in the network at home. ";
        }
        words += &if login.is_empty() { "It is left with F9.".into() } else { format!("Log in there as {}. It is left with F9.", short(login)) };
        if self.asks("Another computer", &words, &["Call", "No"]).await != Some(0) {
            return Ok(());
        }
        call::telnet(&self.ctx, Vec::new(), [address.to_string(), port.to_string()].map(|text| Word { text, quoted: true }).into(), Some(name)).await
    }

    /// Files and the pipe, beside everything else.
    fn some_time(&mut self, ask: Ask) -> Res<Going> {
        let (ctx, leave, made) = (&self.ctx.clone(), &self.leave, self.made.clone());
        let may = |path: &str, deed| leave.file(path, deed, &made.borrow());
        self.looks = match &ask {
            Ask::Input => Looks::Pipe,
            Ask::Entry(path) => Looks::Entry(path.clone()),
            Ask::Read { path, .. } if self.leave.is_own(path) => Looks::Notes,
            _ => Looks::Else,
        };
        Ok(match ask {
            Ask::List(path) => asks(ctx, may(&path, Deed::Read), Reply::Entries, move |w| w.list(&path)),
            Ask::Entry(path) => asks(ctx, may(&path, Deed::Look), Reply::Entry, move |w| w.entry(&path)),
            Ask::Read { path, from, len } => {
                let mut buffer = alloc::vec![0; len.min(PIECE)];
                ctx.port.borrow_mut().reads_file(&path);
                asks(ctx, may(&path, Deed::Read), Reply::Bytes, move |w| w.read(&path, from, &mut buffer).map_ok(|n| {
                    let mut data = take(&mut buffer);
                    data.truncate(n);
                    Raw(data)
                }))
            }
            Ask::Write { path, from, data } => {
                // `part` only writes what is on a disk.
                let disk = ctx.guard.as_ref().filter(|_| leave.has_disks()).map_or(Ok(()), |guard| guard.disks());
                let may = disk.and_then(|()| may(&path, Deed::Write)).and_then(|()| is_free(ctx, &path));
                done(may, write(ctx.clone(), made.clone(), path, from, data.0))
            }
            Ask::MakeFolder(path) => asks(ctx, may(&path, Deed::Folder), Reply::Done, move |w| w.make_folder(&path)),
            Ask::Remove(path) => done(may(&path, Deed::Remove), away(ctx.clone(), made.clone(), path, None)),
            Ask::Rename(from, to) => {
                let may = leave.renames(&from, &to, &made.borrow()).and_then(|()| is_free(ctx, &to));
                done(may, away(ctx.clone(), made.clone(), from, Some((to, false))))
            }
            Ask::Replace(from, to) => {
                let may = leave.replaces(&from, &to, &made.borrow()).and_then(|()| is_free(ctx, &to));
                done(may, away(ctx.clone(), made.clone(), from, Some((to, true))))
            }
            Ask::Settle(path) => asks(ctx, may(&path, Deed::Look), Reply::Done, move |w| w.settle(&path)),
            Ask::Room(path) => asks(ctx, may(&path, Deed::Look), Reply::Room, move |w| w.room(&path)),
            Ask::Doubt(path) => {
                let may = may(&path, Deed::Look).and_then(|()| if self.leave.has_disks() { Ok(()) } else { Err(Fault::ReadOnly) });
                asks(ctx, may, Reply::Done, move |w| w.doubt(&path))
            }
            Ask::Input => {
                let (input, rest) = (self.input.clone(), self.rest.clone());
                Box::pin(async move {
                    if let Some(some) = rest.borrow_mut().take() {
                        return Reply::Input(Ok(Some(piece(some, &rest))));
                    }
                    let Some(mut from) = input.take() else { return Reply::Input(Ok(None)) };
                    let some = loop {
                        match from.next().await {
                            Ok(Some(batch)) => {
                                let bytes = batch.bytes();
                                if !bytes.is_empty() {
                                    break Ok(Some(piece(bytes, &rest)));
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
            Ask::Platter(number, deed) if leave.has_disks() && (matches!(deed, BlockDeed::Read { .. }) || self.disk == Some(number)) => {
                if deed == BlockDeed::GiveBack {
                    self.disk = None;
                }
                asks(ctx, Ok(()), Reply::Bytes, move |w| w.platter(number, &deed).map_ok(Raw))
            }
            Ask::Patch { path, from, data } if self.image.as_deref() == Some(&*path) => {
                // Nothing: it is done with it. `World::patch` has another use for that.
                if data.0.is_empty() {
                    self.image = None;
                    return Ok(done(Ok(()), async { Ok(()) }));
                }
                asks(ctx, Ok(()), Reply::Done, move |w| w.patch(&path, from, &data.0))
            }
            Ask::Steer(message) if leave.steers() => {
                let (ctx, acts) = (ctx.clone(), self.name == "press");
                Box::pin(async move { Reply::Bytes(crate::steer::passes(&ctx, acts, message.0).await.map(Raw).map_err(Fault::Other)) })
            }
            _ => return Err(self.nonsense()),
        })
    }
}

fn piece(mut bytes: Vec<u8>, rest: &RefCell<Option<Vec<u8>>>) -> Raw {
    if bytes.len() > PIECE {
        rest.replace(Some(bytes.split_off(PIECE)));
    }
    Raw(bytes)
}

fn asks<T: 'static>(ctx: &Ctx, may: Result<(), Fault>, reply: fn(Result<T, Fault>) -> Reply, what: impl FnMut(&mut dyn World) -> Answer<T> + 'static) -> Going {
    let ctx = ctx.clone();
    Box::pin(async move {
        reply(match may {
            Err(why) => Err(why),
            Ok(()) => ctx.world(what).await,
        })
    })
}

fn done(may: Result<(), Fault>, what: impl Future<Output = Result<(), Fault>> + 'static) -> Going {
    Box::pin(async move {
        Reply::Done(match may {
            Err(why) => Err(why),
            Ok(()) => what.await,
        })
    })
}

async fn is_there(ctx: &Ctx, path: &str) -> Result<Option<Kind>, Fault> {
    size(ctx, path).await.map(|e| e.map(|e| e.0))
}

/// `None`: there is nothing of this name.
async fn size(ctx: &Ctx, path: &str) -> Result<Option<(Kind, u64)>, Fault> {
    let path = String::from(path);
    match ctx.world(move |w| w.entry(&path)).await {
        Ok(entry) => Ok(Some((entry.kind, entry.size))),
        Err(Fault::NotFound) => Ok(None),
        Err(why) => Err(why),
    }
}

async fn write(ctx: Ctx, made: Rc<RefCell<Made>>, path: String, from: u64, data: Vec<u8>) -> Result<(), Fault> {
    let mut is_new = false;
    // Large files come in many pieces.
    if from == 0 || !made.borrow().ends_at(&path, from) {
        let there = size(&ctx, &path).await?;
        if from != 0 && there.is_none_or(|t| t.1 != from) {
            return Err(Fault::Other("that isn't where it ends".into()));
        }
        is_new = there.is_none();
        if there.is_none_or(|t| t.0 != Kind::Folder) {
            // Before the first byte: it may be stopped in the middle of it.
            made.borrow_mut().begins(&path, is_new);
            made.borrow_mut().tell(&mut ctx.port.borrow_mut());
        }
    }
    let (to, len) = (path.clone(), data.len() as u64);
    // It may ask for something else before this is done: then nobody knows.
    made.borrow_mut().ends_nowhere();
    let done = ctx.world(move |w| w.write(&to, from, &data)).await;
    if done.is_ok() {
        made.borrow_mut().wrote(&path, from.saturating_add(len));
    } else if is_new && !matches!(is_there(&ctx, &path).await, Ok(Some(_))) {
        made.borrow_mut().is_gone(&path);
    }
    done
}

/// A file goes, or gets another name. `to`: and whether it takes the place of another one.
async fn away(ctx: Ctx, made: Rc<RefCell<Made>>, path: String, to: Option<(String, bool)>) -> Result<(), Fault> {
    for path in [Some(&path), to.as_ref().filter(|to| to.1).map(|to| &to.0)].into_iter().flatten() {
        if is_there(&ctx, path).await? == Some(Kind::Folder) {
            return Err(Fault::IsAFolder);
        }
    }
    let from = path.clone();
    let done = ctx.world(move |w| match &to {
        None => w.remove(&from),
        Some((to, false)) => w.rename(&from, to),
        Some((to, true)) => w.replace(&from, to),
    }).await;
    if done.is_ok() {
        made.borrow_mut().is_gone(&path);
    }
    done
}

/// Whether nothing else of the same line leads its words there.
fn is_free(ctx: &Ctx, path: &str) -> Result<(), Fault> {
    if crate::safe::is_written(ctx, path) { Err(Fault::Other("is being written by the same line".into())) } else { Ok(()) }
}

fn fits(cells: &Cells) -> bool {
    cells.columns <= COLUMNS && cells.rows <= ROWS && cells.cells.len() == cells.columns * cells.rows && cells.status.len() <= 2
        && cells.photo.as_ref().is_none_or(|p| p.fits(cells.columns, cells.rows))
}

fn granted(done: Res<()>) -> Reply {
    Reply::Favour(done.map(|()| String::new()))
}

/// What the shell does itself, while the command waits.
async fn favour(ctx: &Ctx, what: Favour) -> Res<()> {
    match what {
        Favour::Edit(path) => crate::page::edit(ctx, &path, false).await,
        Favour::Launch(path) => {
            let shown = start(ctx, &path).await;
            // From here on this only goes on once the picture isn't in front any more.
            pause().await;
            shown
        }
        // `Errand::at_once`.
        Favour::Telnet { .. } | Favour::Placed(_) | Favour::Open(_) | Favour::See(_) | Favour::Check(_) | Favour::Search(_) | Favour::Page(_) | Favour::Weigh(_) | Favour::Offer(_) | Favour::Takes(..) | Favour::Alters(..) => Ok(()),
    }
}

async fn start(ctx: &Ctx, path: &str) -> Res<()> {
    let found = ctx.find(path).await?;
    let shown = commands::launch(ctx, found, None).await;
    ctx.port.borrow_mut().leaving = false;
    shown.map(|_| ())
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
                    if let Some(Handed { gift, placed, .. }) = self.handed.take() {
                        gift.end(match (placed, &done) {
                            (Some(path), _) => Given::Kept { path, started: false },
                            (None, Err(why)) => Given::No(without_name(why)),
                            (None, Ok(())) => Given::No("the person said no".into()),
                        });
                    }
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
