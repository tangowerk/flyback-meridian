//! Runs a line or a script. One thing at a time: only what is in front runs, so everything here stands still while a game does.

use crate::{
    commands,
    expand::{self, assign, letters, matches, one, words},
    parse, path,
    regex::{Desk, Regex},
    purse::{Args, EACH, Held, Kept, MOST_TEXT, Purse},
    streams::{self, Batch, Files, Fixed, Input, Lines, Step, Stream},
    table,
    syntax::{self, Command, Function, LARGEST, List, Pipeline, Redirect, Stage, bare},
    text, tools,
    work::{Ctx, Found, Out, Port, Res, Thing, pause, says},
};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet, VecDeque},
    format,
    rc::Rc,
    string::String,
    vec,
    vec::Vec,
};
use core::{
    cell::{Cell, RefCell},
    future::{Future, poll_fn},
    mem::take,
    pin::Pin,
    task::{Context, Poll},
};
use luneo_beam_home::{Fault, Ink, Kind, Line};

/// Lists, functions and scripts inside each other: each needs some of the stack (`stack` in the tests; the kernel has 4 MB).
const DEEPEST: usize = 100;
/// Steps that need no turn of their own, until there is one all the same.
const STEPS: u32 = 24;
/// So many letters are as much work as a step.
const LETTERS: usize = 1024;
/// Batches that wait in a pipe, and bytes or letters.
const WAITING: usize = 4;
const MOST_WAITING: usize = 64 << 10;
/// Letters of an error.
const LONGEST_ERROR: usize = 500;
/// Names that one function keeps for itself.
const MOST_LOCALS: usize = 1000;
const PROGRAMS: &str = "/programs";
/// `$PATH` until somebody changes it: own scripts, and the apps.
const PATH: &str = "/home/bin:/apps";
/// Folders of it that count.
const MOST_PLACES: usize = 20;
const NULL: &str = "/dev/null";

type Value = Rc<Kept<String>>;
/// Names and what they were.
type Before = Vec<(String, Option<Value>)>;
type Program = Rc<Kept<Rc<List>>>;

/// What a script remembers.
#[derive(Clone, Default)]
pub struct State {
    pub folder: String,
    /// Shared by all that run inside each other.
    pub purse: Purse,
    pub vars: BTreeMap<String, Value>,
    exported: BTreeSet<String>,
    readonly: BTreeSet<String>,
    functions: BTreeMap<String, Rc<Kept<Rc<Function>>>>,
    /// For the names, which every one of them has for itself.
    _names: Option<Rc<Held>>,
    /// `$0`
    pub name: String,
    pub args: Args,
    pub status: i32,
    pub settings: &'static [&'static str],
    /// `set -e`, `set -u`, `set -f`, `set -x`, `set -o pipefail`
    fails: bool,
    pub strict: bool,
    pub plain: bool,
    traced: bool,
    all_count: bool,
    /// Where `getopts` is: the word, and the letter in it.
    getopts: (usize, usize),
    /// An error that ends the script.
    pub fatal: bool,
    /// Of each function that runs: names and what they were before.
    locals: Vec<Before>,
    /// A script knows what it does: nobody is asked before something is replaced or removed.
    sure: bool,
    steps: u32,
    seed: u32,
    /// What is to be done at the end; `None`: only scripts and `( )` have one.
    traps: Option<Traps>,
}

#[derive(Clone, Default)]
struct Traps {
    exit: Option<Program>,
    /// When somebody stops it.
    stop: Option<Program>,
}

impl State {
    /// For the prompt: with what every line may count on.
    pub fn new() -> Self {
        let mut s = Self::default();
        // There is room for it at the start.
        let _ = s.set("PATH", PATH.into());
        s.exported.insert("PATH".into());
        s
    }

    /// The folders where names of scripts and apps are looked for.
    pub fn places(&self) -> Vec<String> {
        let all = self.vars.get("PATH").map_or("", |p| &p.it);
        // An empty one is the folder one is in, as elsewhere.
        all.split(':').filter(|_| !all.is_empty()).take(MOST_PLACES).map(|p| path::whole(&self.folder, p)).collect()
    }

    pub fn random(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        self.seed >> 16 & 0x7FFF
    }

    /// `$-`
    pub fn flags(&self) -> String {
        [('e', self.fails), ('u', self.strict), ('f', self.plain), ('x', self.traced)].iter().filter(|f| f.1).map(|f| f.0).collect()
    }

    /// So many letters were handled.
    pub fn worked(&mut self, letters: usize) {
        self.steps += (letters / LETTERS) as u32;
    }

    pub fn set(&mut self, name: &str, value: String) -> Res<()> {
        self.change(name, value).map(|_| ())
    }

    /// Gives what it was before.
    fn change(&mut self, name: &str, value: String) -> Res<Option<Value>> {
        if value.len() > MOST_TEXT {
            return Err(format!("{name}: too much text for a value"));
        }
        self.may_change(name)?;
        let held = self.purse.keep(name.len() + value.len() + EACH).map_err(|why| format!("{name}: {why}"))?;
        Ok(self.vars.insert(name.into(), Kept::new(value, held)))
    }

    pub fn may_change(&self, name: &str) -> Res<()> {
        if self.readonly.contains(name) { Err(format!("{name}: is readonly")) } else { Ok(()) }
    }

    /// The same once more, for what may change it.
    fn copy(&self) -> Res<Self> {
        let names = self.vars.keys().chain(self.functions.keys()).chain(&self.exported).chain(&self.readonly);
        let names = self.purse.take(names.map(|n| n.len() + EACH / 2).sum())?;
        // What the functions around it were before is theirs.
        Ok(Self { _names: Some(Rc::new(names)), traps: None, locals: vec![Vec::new(); self.locals.len().min(1)], ..self.clone() })
    }

    fn local(&mut self, name: &str) {
        let old = self.vars.get(name).cloned();
        if let Some(frame) = self.locals.last_mut().filter(|f| f.iter().all(|(n, _)| n != name)) {
            frame.push((name.into(), old));
        }
    }

    fn restore(&mut self, all: Before) {
        for (name, old) in all.into_iter().rev() {
            match old {
                Some(v) => self.vars.insert(name, v),
                None => self.vars.remove(&name),
            };
        }
    }
}

/// How it goes on after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Next,
    Break(u32),
    Continue(u32),
    Return,
    Exit,
}

/// Where the words of an error go.
#[derive(Clone)]
enum Errors {
    Screen,
    Null,
    File(String),
    Out,
    /// The screen, and back to where the line came from.
    Elsewhere,
}

type Pipe = Rc<RefCell<VecDeque<Batch>>>;

/// What `read` and commands without files take their lines from.
struct Reader {
    lines: Lines,
    ready: VecDeque<Thing>,
}

type Source = Rc<RefCell<Option<Reader>>>;

#[derive(Clone)]
pub struct Env {
    port: Rc<RefCell<Port>>,
    pub columns: usize,
    pub state: Rc<RefCell<State>>,
    /// `None`: the screen.
    sink: Option<Pipe>,
    input: Option<Source>,
    errors: Errors,
    /// The line came from there, wherever its errors go.
    elsewhere: bool,
    /// Its folder isn't the one of the prompt.
    apart: bool,
    /// Tells also when there is nothing to tell.
    talks: bool,
    /// Somebody looks at how it went, so `set -e` doesn't count.
    asked: bool,
    depth: usize,
}

type Going = Pin<Box<dyn Future<Output = Flow>>>;

/// A typed line, from beginning to end.
pub async fn line(ctx: Ctx, state: Rc<RefCell<State>>, line: String) -> Res<()> {
    let mut line = line;
    if let Some(end) = syntax::waits(&line) {
        ctx.out(Out::Lines(vec![text::line(Ink::Dim, format!("The text, line by line. {end} ends it."))]));
        while syntax::waits(&line).is_some() && line.len() < LARGEST {
            line = format!("{line}\n{}", ctx.ask_line().await);
        }
    }
    let list = syntax::parse(&line, true)?;
    let talks = matches!(&list[..], [c] if c.rest.is_empty() && c.first.stages.iter().all(|s| matches!(s.command, Command::Simple { .. })));
    {
        let mut s = state.borrow_mut();
        (s.folder, s.fatal, s.steps) = (ctx.folder.clone(), false, 0);
        s.seed ^= ctx.port.borrow().now as u32;
        s.locals.clear();
    }
    let env = Env { port: ctx.port, columns: ctx.columns, state, sink: None, input: None, errors: Errors::Screen, elsewhere: false, apart: false, talks, asked: false, depth: 0 };
    run(env, Rc::new(list)).await;
    Ok(())
}

/// Bytes that may wait for whoever asked from elsewhere.
const MOST_HEARD: usize = 32 << 10;
/// Lines of it on the screen.
const MOST_SHOWN: usize = 200;

/// A line from elsewhere: it changes nothing for the prompt, asks nobody, and its words go back as text. The screen shows them, too.
pub async fn elsewhere(ctx: Ctx, state: Rc<RefCell<State>>, line: String) -> Res<()> {
    let list = Rc::new(syntax::parse(&line, true)?);
    let state = Rc::new(RefCell::new(State { folder: ctx.folder.clone(), sure: true, fatal: false, steps: 0, status: 0, locals: Vec::new(), ..state.borrow().copy()? }));
    let env = Env { port: ctx.port.clone(), columns: ctx.columns, state: state.clone(), sink: None, input: None, errors: Errors::Elsewhere, elsewhere: true, apart: true, talks: false, asked: false, depth: 0 };
    let mut running = Running::new(env, |env| run(env, list));
    // Bytes may end within a line.
    let (mut begun, mut shown) = (String::new(), 0);
    let mut show = |text: &str, end: bool| {
        if shown > MOST_SHOWN {
            return;
        }
        begun += text;
        let all = core::mem::take(&mut begun);
        let mut lines: Vec<&str> = all.split('\n').collect();
        let rest = lines.pop().unwrap_or_default();
        // A file that isn't a text may have no line that ends.
        if end && !rest.is_empty() || rest.len() >= streams::LONGEST { lines.push(rest) } else { begun += rest }
        // All at once: each one alone would make the transcript count its lines anew.
        let mut some: Vec<Line> = Vec::new();
        for line in lines.into_iter().take(MOST_SHOWN + 1 - shown) {
            shown += 1;
            let line: String = line.chars().take(streams::LONGEST).collect();
            some.push(if shown <= MOST_SHOWN { text::clean(text::line(Ink::Normal, line)) } else { text::line(Ink::Dim, "and more") });
        }
        if !some.is_empty() {
            ctx.out(Out::Lines(some));
        }
    };
    // Bytes from the first on that weren't text: they go back as they are, the screen only tells how many.
    let mut other = 0u64;
    while let Some(batch) = running.next().await? {
        let bytes = match batch {
            Batch::Bytes(b) => {
                if other > 0 || streams::is_binary(&b) {
                    other += b.len() as u64;
                }
                b
            }
            Batch::Things(t) => t.iter().flat_map(|t| (t.text() + "\n").into_bytes()).collect(),
        };
        if other == 0 {
            show(&text::decode(&bytes), false);
        }
        poll_fn(|_| if ctx.port.borrow().heard.out.len() < MOST_HEARD { Poll::Ready(()) } else { Poll::Pending }).await;
        ctx.port.borrow_mut().heard.out.extend(bytes);
    }
    show("", true);
    if other > 0 {
        ctx.out(Out::Lines(vec![text::line(Ink::Dim, format!("{}, not text", text::size(other)))]));
    }
    ctx.code(state.borrow().status);
    Ok(())
}

impl Env {
    pub fn ctx(&self) -> Ctx {
        let s = self.state.borrow();
        Ctx { port: self.port.clone(), folder: s.folder.clone(), columns: self.columns, screen: false, before: false, elsewhere: self.elsewhere, sure: s.sure, moved: Rc::default() }
    }

    /// Changes in there stay in there.
    fn apart(&self) -> Res<Self> {
        let state = Rc::new(RefCell::new(self.state.borrow().copy()?));
        Ok(Self { state, apart: true, talks: false, ..self.clone() })
    }

    fn status(&self, status: i32) {
        self.state.borrow_mut().status = status;
    }

    fn with_input(&self, input: Option<Input>) -> Self {
        let mut env = self.clone();
        if let Some(input) = input {
            env.input = Some(Rc::new(RefCell::new(Some(Reader { lines: Lines::on(input), ready: VecDeque::new() }))));
        }
        env
    }

    /// Between two commands: lets the main loop have its turn, and waits while a game is in front.
    async fn step(&self) {
        let steps = {
            let mut s = self.state.borrow_mut();
            s.steps += 1;
            if s.steps >= STEPS { take(&mut s.steps) } else { 0 }
        };
        if steps > 0 {
            pause().await;
        }
        self.port.borrow_mut().leaving = false;
        poll_fn(|_| if self.port.borrow().asleep { Poll::Pending } else { Poll::Ready(()) }).await;
    }

    async fn report(&self, why: String) {
        self.status(self.port.borrow_mut().failure.take().unwrap_or(1));
        self.complain(why).await;
    }

    /// Among the errors, but none.
    async fn complain(&self, why: String) {
        let ctx = self.ctx();
        let line = text::line(Ink::Normal, text::short(why, LONGEST_ERROR));
        match (&self.errors, &self.sink) {
            (Errors::Null, _) => (),
            (Errors::File(path), _) => {
                let reads = take(&mut self.port.borrow_mut().reads);
                let _ = streams::store(&ctx, Fixed::row(line), path, true).await;
                self.port.borrow_mut().reads = reads;
            }
            (Errors::Out, Some(pipe)) => pump(pipe, Fixed::row(line)).await.unwrap_or(()),
            (Errors::Elsewhere, _) => {
                poll_fn(|_| if self.port.borrow().heard.errors.len() < MOST_HEARD { Poll::Ready(()) } else { Poll::Pending }).await;
                self.port.borrow_mut().heard.errors.extend((text::flat(&line) + "\n").bytes());
                ctx.out(Out::Lines(vec![line]));
            }
            _ => ctx.out(Out::Lines(vec![line])),
        }
    }

    /// The end of a pipe that isn't a file.
    async fn deliver(&self, input: Input, nothing: &str) -> Res<()> {
        match &self.sink {
            Some(pipe) => pump(pipe, input).await,
            None if matches!(self.errors, Errors::Elsewhere) => {
                let mut lines = Lines::on(input);
                while let Some(Batch::Things(things)) = lines.next().await? {
                    let lines: Vec<String> = things.iter().map(Thing::text).collect();
                    poll_fn(|_| if self.port.borrow().heard.errors.len() < MOST_HEARD { Poll::Ready(()) } else { Poll::Pending }).await;
                    lines.iter().for_each(|line| self.port.borrow_mut().heard.errors.extend(format!("{line}\n").bytes()));
                    // The screen gets the first ones, as of the rest.
                    let left = MOST_SHOWN.saturating_sub(self.port.borrow().complaints);
                    self.port.borrow_mut().complaints += lines.len();
                    if left > 0 {
                        self.ctx().out(Out::Lines(lines.into_iter().take(left).map(|line| text::clean(text::line(Ink::Normal, line))).collect()));
                    }
                }
                Ok(())
            }
            None => streams::show(&self.ctx(), input, if self.talks { nothing } else { "" }).await,
        }
    }
}

async fn pump(pipe: &Pipe, mut input: Input) -> Res<()> {
    while let Some(batch) = input.next().await? {
        let full = |p: &VecDeque<Batch>| p.len() >= WAITING || p.iter().map(Batch::len).sum::<usize>() >= MOST_WAITING;
        poll_fn(|_| if full(&pipe.borrow()) { Poll::Pending } else { Poll::Ready(()) }).await;
        pipe.borrow_mut().push_back(batch);
    }
    Ok(())
}

/// Commands whose words go on through a pipe: they run as far as somebody asks for more.
struct Running {
    going: Option<Going>,
    pipe: Pipe,
    end: Rc<Cell<Flow>>,
    /// It wanted to wait when it gave its last batch: whoever takes that and asks again at once must not make it go on in the same turn.
    waits: bool,
    /// Where it goes if nobody has asked for anything before it is dropped.
    late: Option<Late>,
}

type Late = Rc<RefCell<Vec<(Going, Pipe)>>>;

impl Drop for Running {
    fn drop(&mut self) {
        if let (Some(late), Some(going)) = (self.late.take(), self.going.take()) {
            late.borrow_mut().push((going, take(&mut self.pipe)));
        }
    }
}

/// `{ echo a > b; } | true`: nobody has read, but it was meant to be done. It ends where it says something that nobody hears.
async fn catch_up(late: &Late) {
    loop {
        let Some((mut going, pipe)) = late.borrow_mut().pop() else { return };
        poll_fn(|cx| if going.as_mut().poll(cx).is_ready() || !pipe.borrow().is_empty() { Poll::Ready(()) } else { Poll::Pending }).await;
    }
}

impl Running {
    /// `make` gets the environment whose words come out here.
    fn new(env: Env, make: impl FnOnce(Env) -> Going) -> Self {
        let pipe = Pipe::default();
        let env = Env { sink: Some(pipe.clone()), talks: false, ..env };
        Self { going: Some(make(env)), pipe, end: Rc::new(Cell::new(Flow::Next)), waits: false, late: None }
    }
}

impl Stream for Running {
    fn next(&mut self) -> Step<'_> {
        self.late = None;
        Box::pin(poll_fn(|cx: &mut Context| {
            if let Some(batch) = self.pipe.borrow_mut().pop_front() {
                return Poll::Ready(Ok(Some(batch)));
            }
            if core::mem::take(&mut self.waits) {
                return Poll::Pending;
            }
            if let Some(going) = &mut self.going
                && let Poll::Ready(flow) = going.as_mut().poll(cx)
            {
                self.end.set(flow);
                self.going = None;
            }
            self.waits = self.going.is_some() && !self.pipe.borrow().is_empty();
            match self.pipe.borrow_mut().pop_front() {
                Some(batch) => Poll::Ready(Ok(Some(batch))),
                None if self.going.is_none() => Poll::Ready(Ok(None)),
                None => Poll::Pending,
            }
        }))
    }
}

/// Whatever its words need, until it is over.
struct Holds(Input, #[expect(dead_code)] Held);

impl Stream for Holds {
    fn next(&mut self) -> Step<'_> {
        self.0.next()
    }

    fn seek(&mut self, at: u64) -> bool {
        self.0.seek(at)
    }

    fn address(&mut self, at: u64) -> bool {
        self.0.address(at)
    }

    fn is_open(&self) -> bool {
        self.0.is_open()
    }

    fn is_talk(&self) -> bool {
        self.0.is_talk()
    }
}

struct Shared(Source);

impl Stream for Shared {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let Some(mut reader) = self.0.borrow_mut().take() else { return Ok(None) };
            let batch = if reader.ready.is_empty() { reader.lines.next().await } else { Ok(Some(Batch::Things(take(&mut reader.ready).into()))) };
            *self.0.borrow_mut() = Some(reader);
            batch
        })
    }
}

async fn read_line(source: &Source) -> Res<Option<Thing>> {
    let Some(mut reader) = source.borrow_mut().take() else { return Ok(None) };
    let mut result = Ok(None);
    if reader.ready.is_empty() {
        match reader.lines.next().await {
            Ok(Some(Batch::Things(things))) => reader.ready.extend(things),
            Ok(_) => (),
            Err(why) => result = Err(why),
        }
    }
    if result.is_ok() {
        result = Ok(reader.ready.pop_front());
    }
    *source.borrow_mut() = Some(reader);
    result
}

/// What the commands in `$( )` say.
pub async fn capture(env: &Env, list: Rc<List>) -> Res<String> {
    let inner = env.apart()?;
    let state = inner.state.clone();
    let mut held = state.borrow().purse.take(0)?;
    let mut running = Running::new(inner, |env| run(env, list));
    let mut bytes = Vec::new();
    while let Some(batch) = running.next().await? {
        let before = bytes.len();
        match batch {
            Batch::Bytes(b) => bytes.extend(b),
            Batch::Things(t) => t.iter().for_each(|t| bytes.extend((t.text() + "\n").bytes())),
        }
        if bytes.len() > MOST_TEXT {
            return Err("$(: that is too much text".into());
        }
        held.more(bytes.len() - before)?;
    }
    env.status(state.borrow().status);
    Ok(text::decode(&bytes).trim_end_matches('\n').into())
}

fn run(mut env: Env, list: Rc<List>) -> Going {
    Box::pin(async move {
        env.depth += 1;
        if env.depth > DEEPEST {
            env.report("too many things inside each other".into()).await;
            return Flow::Exit;
        }
        for chain in list.iter() {
            env.step().await;
            let looked_at = |last: bool| Env { asked: env.asked || !last, ..env.clone() };
            let mut flow = pipeline(&looked_at(chain.rest.is_empty()), &chain.first).await;
            for (i, (and, next)) in chain.rest.iter().enumerate() {
                if flow != Flow::Next {
                    break;
                }
                if (env.state.borrow().status == 0) == *and {
                    flow = pipeline(&looked_at(i + 1 == chain.rest.len()), next).await;
                }
            }
            if flow == Flow::Next && env.state.borrow().fatal {
                flow = Flow::Exit;
            }
            if flow != Flow::Next {
                return flow;
            }
        }
        Flow::Next
    })
}

async fn pipeline(env: &Env, p: &Pipeline) -> Flow {
    let reads = take(&mut env.port.borrow_mut().reads);
    let asked = env.asked || p.not;
    let env = &Env { asked, ..env.clone() };
    let flow = match stages(env, p).await {
        Ok(flow) => flow,
        Err(why) => {
            env.report(why).await;
            Flow::Next
        }
    };
    env.port.borrow_mut().reads = reads;
    let mut s = env.state.borrow_mut();
    if p.not {
        s.status = (s.status == 0) as i32;
    }
    if flow == Flow::Next && s.fails && !asked && s.status != 0 { Flow::Exit } else { flow }
}

async fn stages(env: &Env, p: &Pipeline) -> Res<Flow> {
    let mut input = None;
    let (last, before) = p.stages.split_last().ok_or("a command is missing")?;
    let (mut states, late) = (Vec::new(), Late::default());
    for stage in before {
        // How it went counts for nobody but `set -o pipefail`, and what it changes neither.
        let inner = Env { asked: true, ..env.apart()? };
        states.push(inner.state.clone());
        input = Some(open(&inner, stage.clone(), input, &late).await?);
    }
    let flow = close(env, last.clone(), input).await;
    if !late.borrow().is_empty() && flow == Ok(Flow::Next) {
        catch_up(&late).await;
    }
    if env.state.borrow().all_count && env.state.borrow().status == 0 && let Some(code) = states.iter().rev().map(|s| s.borrow().status).find(|s| *s != 0) {
        env.status(code);
    }
    flow
}

/// A stage in the middle, as a stream.
async fn open(env: &Env, stage: Rc<Stage>, input: Option<Input>, late: &Late) -> Res<Input> {
    if let Command::Simple { assigns, words: all } = &stage.command
        && assigns.is_empty()
        && stage.redirects.is_empty()
        && !env.state.borrow().all_count
        && !env.state.borrow().traced
        // Known before its words are worked out: `$( )` in them may only run once.
        && all.first().and_then(bare).is_some_and(|first| commands::is_known(first) && !env.state.borrow().functions.contains_key(first))
        // `find` that runs others isn't one of these.
        && !all.iter().filter_map(bare).any(|w| RUNS.contains(&w))
    {
        env.port.borrow_mut().code = None;
        let (mut words, held) = words(env, all, commands::finds_files).await?;
        let known = table::resolve(&mut words, false).ok_or("a command is missing")?;
        let input = input.or_else(|| shared(env, &words[0].text));
        let result = stream(env, words, input, false, false).await;
        Box::pin(told(env, known)).await;
        let input = match result {
            Ok(input) => input,
            Err(why) => {
                env.report(blamed(env, known, known.name, why)).await;
                return Ok(commands::none());
            }
        };
        return Ok(Box::new(Holds(Box::new(Told { env: env.clone(), known, input }), held)));
    }
    let input = input.map(|i| env.with_input(Some(i)).input).unwrap_or(env.input.clone());
    let env = Env { input, ..env.clone() };
    let mut running = Running::new(env, |env| {
        Box::pin(async move {
            match close(&env, stage, None).await {
                Ok(flow) => flow,
                Err(why) => {
                    env.report(why).await;
                    Flow::Next
                }
            }
        })
    });
    running.late = Some(late.clone());
    Ok(Box::new(running))
}

fn shared(env: &Env, command: &str) -> Option<Input> {
    let source = env.input.clone().filter(|_| table::find(command).is_some_and(|c| c.is_filter()))?;
    Some(Box::new(Shared(source)))
}

/// One of the shell's own commands, and what it changed.
async fn stream(env: &Env, words: Vec<parse::Word>, input: Option<Input>, last: bool, screen: bool) -> Res<Input> {
    let ctx = Ctx { screen, before: !last, ..env.ctx() };
    let result = commands::stage(&ctx, words, input, last).await;
    if let Some(folder) = ctx.moved.take() {
        let old = core::mem::replace(&mut env.state.borrow_mut().folder, folder.clone());
        env.state.borrow_mut().set("OLDPWD", old)?;
        if !env.apart {
            ctx.out(Out::Folder(folder));
        }
    }
    result
}

/// Where the last redirects of a stage lead.
#[derive(Default)]
struct Ways {
    input: Option<Input>,
    /// True: behind what is there.
    out: Option<(String, bool)>,
}

async fn ways(env: &mut Env, all: &[Redirect]) -> Res<Ways> {
    let mut ways = Ways::default();
    for r in all {
        match r {
            Redirect::In(word) => {
                let name = one(env, word).await?;
                let ctx = env.ctx();
                ways.input = Some(if name == NULL { Fixed::of([]) } else { Files::of(&ctx, vec![ctx.find(&ctx.whole(&name)).await?])? });
            }
            Redirect::Here(word) => {
                let text = one(env, word).await?;
                let held = env.state.borrow().purse.take(text.len())?;
                ways.input = Some(Box::new(Holds(tools::raw(text), held)));
            }
            Redirect::Out(word, append) => {
                // Two files get something: the last one all, the others are only made.
                let old = ways.out.replace((one(env, word).await?, *append));
                if let Some((old, append)) = old {
                    store(env, Fixed::of([]), &old, append).await?;
                }
            }
            Redirect::Error(word, append) => {
                let name = one(env, word).await?;
                env.errors = if name == NULL {
                    Errors::Null
                } else {
                    let whole = env.ctx().whole(&name);
                    if !append {
                        store(env, Fixed::of([]), &whole, false).await?;
                    }
                    Errors::File(whole)
                };
            }
            Redirect::Both(word, append) => {
                let old = ways.out.replace((one(env, word).await?, *append));
                if let Some((old, append)) = old {
                    store(env, Fixed::of([]), &old, append).await?;
                }
                env.errors = Errors::Out;
            }
            Redirect::NoErrors => env.errors = Errors::Null,
            Redirect::NoOut => ways.out = Some((NULL.into(), false)),
            Redirect::ErrorToOut => env.errors = Errors::Out,
            Redirect::OutToError => match env.errors.clone() {
                Errors::Screen | Errors::Elsewhere => env.sink = None,
                Errors::Null => ways.out = Some((NULL.into(), false)),
                Errors::File(name) => ways.out = Some((name, true)),
                Errors::Out => (),
            },
        }
    }
    Ok(ways)
}

async fn store(env: &Env, mut input: Input, file: &str, append: bool) -> Res<()> {
    if file == NULL {
        while input.next().await?.is_some() {}
        return Ok(());
    }
    streams::store(&env.ctx(), input, file, append).await
}

/// The last stage, up to its end. It runs here, so that `ls | while read x; do ... done` can count.
fn close<'a>(env: &'a Env, stage: Rc<Stage>, input: Option<Input>) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    Box::pin(async move {
        let mut env = env.clone();
        // What an error says goes where this stage has it.
        let mut out = None;
        let result = match ways(&mut env, &stage.redirects).await {
            Ok(ways) => {
                out = ways.out.clone().filter(|_| matches!(env.errors, Errors::Out));
                with_ways(&env, stage, input, ways).await
            }
            Err(why) => Err(why),
        };
        let Err(why) = result else { return result };
        if let Some((file, append)) = out {
            let said = Running::new(env.clone(), |env| {
                Box::pin(async move {
                    env.report(why).await;
                    Flow::Next
                })
            });
            store(&env, Box::new(said), &file, append).await?;
        } else {
            env.report(why).await;
        }
        Ok(Flow::Next)
    })
}

fn with_ways<'a>(env: &'a Env, stage: Rc<Stage>, input: Option<Input>, ways: Ways) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    Box::pin(async move {
        let input = ways.input.or(input);
        if let Command::Simple { .. } = &stage.command {
            return simple(env, &stage, input, ways.out).await;
        }
        let env = env.with_input(input);
        let Some((file, append)) = ways.out else { return Ok(compound(env, stage).await) };
        let running = Running::new(env.clone(), |env| compound(env, stage));
        let end = running.end.clone();
        store(&env, Box::new(running), &file, append).await?;
        Ok(end.get())
    })
}

/// How a loop goes on after its body: `None`, or what whoever is around it gets.
fn turn(flow: Flow) -> Option<Flow> {
    match flow {
        Flow::Next | Flow::Continue(1) => None,
        Flow::Break(1) => Some(Flow::Next),
        Flow::Break(n) => Some(Flow::Break(n - 1)),
        Flow::Continue(n) => Some(Flow::Continue(n - 1)),
        flow => Some(flow),
    }
}

fn compound(env: Env, stage: Rc<Stage>) -> Going {
    Box::pin(async move {
        match inside(&env, &stage.command).await {
            Ok(flow) => flow,
            Err(why) => {
                env.report(why).await;
                Flow::Next
            }
        }
    })
}

async fn inside(env: &Env, command: &Command) -> Res<Flow> {
    let test = Env { asked: true, ..env.clone() };
    match command {
        Command::Simple { .. } => (),
        Command::Group(list) => return Ok(run(env.clone(), list.clone()).await),
        Command::Sub(list) => {
            let inner = env.apart()?;
            let state = inner.state.clone();
            run_to_end(inner, list.clone()).await;
            env.status(state.borrow().status);
        }
        Command::If { arms, or_else } => {
            for (when, then) in arms {
                let flow = run(test.clone(), when.clone()).await;
                if flow != Flow::Next {
                    return Ok(flow);
                }
                if env.state.borrow().status == 0 {
                    return Ok(run(env.clone(), then.clone()).await);
                }
            }
            env.status(0);
            if let Some(list) = or_else {
                return Ok(run(env.clone(), list.clone()).await);
            }
        }
        Command::For { name, words: all, body } => {
            let all = match all {
                Some(all) => {
                    let (all, _held) = words(env, all, |_| false).await?;
                    Args::new(&env.state.borrow().purse, all.into_iter().map(|w| w.text).collect())?
                }
                None => env.state.borrow().args.clone(),
            };
            env.status(0);
            for value in all.list() {
                assign(env, name, value.clone()).await?;
                if let Some(flow) = turn(run(env.clone(), body.clone()).await) {
                    return Ok(flow);
                }
            }
        }
        Command::While { until, test: when, body } => {
            let mut status = 0;
            loop {
                env.step().await;
                let flow = run(test.clone(), when.clone()).await;
                if flow != Flow::Next {
                    return Ok(flow);
                }
                if (env.state.borrow().status == 0) == *until {
                    break;
                }
                let flow = turn(run(env.clone(), body.clone()).await);
                status = env.state.borrow().status;
                if let Some(flow) = flow {
                    return Ok(flow);
                }
            }
            env.status(status);
        }
        Command::Case { word, arms } => {
            let text: Vec<char> = one(env, word).await?.chars().collect();
            env.status(0);
            for (patterns, list) in arms {
                for p in patterns {
                    if matches(&letters(env, p).await?, &text, false) {
                        return Ok(run(env.clone(), list.clone()).await);
                    }
                }
            }
        }
        Command::Math(word) => {
            let text = one(env, word).await?;
            env.status((expand::math(env, &text).await? == 0) as i32);
        }
        Command::Test(test) => {
            // Something that is wrong is neither yes nor no.
            env.port.borrow_mut().failure = Some(2);
            let yes = fits(env, test).await?;
            env.port.borrow_mut().failure = None;
            env.status(!yes as i32);
        }
        Command::Function(name, function) => {
            let mut s = env.state.borrow_mut();
            let held = s.purse.keep(function.size + name.len() + EACH)?;
            s.functions.insert(name.clone(), Kept::new(function.clone(), held));
            drop(s);
            env.status(0);
        }
    }
    Ok(Flow::Next)
}

/// `[[ ]]`
fn fits<'a>(env: &'a Env, test: &'a syntax::Test) -> Pin<Box<dyn Future<Output = Res<bool>> + 'a>> {
    Box::pin(async move {
        let all = match test {
            syntax::Test::Not(test) => return Ok(!fits(env, test).await?),
            syntax::Test::Both(both, a, b) => return Ok(if fits(env, a).await? == *both { fits(env, b).await? } else { !both }),
            syntax::Test::Words(all) => all,
        };
        if let [text, sign, pattern] = &all[..]
            && let Some(sign @ ("=" | "==" | "!=" | "=~")) = bare(sign)
        {
            let text: Vec<char> = one(env, text).await?.chars().collect();
            if sign == "=~" {
                let pattern = Regex::new(&one(env, pattern).await?, true, false)?;
                return Ok(pattern.find(&text, 0, &mut Desk::default()).await.is_some());
            }
            return Ok(matches(&letters(env, pattern).await?, &text, false) == (sign != "!="));
        }
        let mut words = Vec::new();
        for w in all {
            words.push(one(env, w).await?);
        }
        tools::test(&env.ctx(), &words.iter().map(String::as_str).collect::<Vec<_>>()).await
    })
}

/// `name = value`: Beam's way to change a setting or a value of a guest.
async fn value(env: &Env, all: &[syntax::Word]) -> Res<Option<Flow>> {
    let (name, start) = match all {
        [name, sign, ..] if bare(sign).is_some_and(|s| s.starts_with('=') && !s.starts_with("==")) => {
            let name = one(env, name).await?;
            if commands::is_known(&name) || env.state.borrow().functions.contains_key(&name) {
                return Ok(None);
            }
            (name, bare(sign).unwrap_or_default()[1..].into())
        }
        [word, ..] => match &word[..] {
            [syntax::Piece::Text { text, quoted: false }, rest @ ..] if text.split_once('=').is_some_and(|(n, _)| n.contains('/')) => {
                let (name, start) = text.split_once('=').unwrap_or_default();
                let mut start = String::from(start);
                for piece in rest {
                    match piece {
                        syntax::Piece::Text { text, .. } => start += text,
                        _ => return Err(format!("{name} = needs spaces around =")),
                    }
                }
                (name.into(), start)
            }
            _ => return Ok(None),
        },
        [] => return Ok(None),
    };
    let mut parts = Vec::new();
    if !start.is_empty() {
        parts.push(start);
    }
    let behind = if all.len() > 1 && bare(&all[1]).is_some_and(|s| s.starts_with('=')) { 2 } else { 1 };
    for word in &all[behind..] {
        parts.push(one(env, word).await?);
    }
    if name.is_empty() {
        return Err("= belongs behind one name".into());
    }
    if parts.is_empty() {
        return Err(format!("{name} = what?"));
    }
    commands::assign(&env.ctx(), &name, &parts.join(" ")).await?;
    env.status(0);
    Ok(Some(Flow::Next))
}

async fn simple(env: &Env, stage: &Stage, input: Option<Input>, out: Option<(String, bool)>) -> Res<Flow> {
    let Command::Simple { assigns, words: all } = &stage.command else { return Ok(Flow::Next) };
    if assigns.is_empty() && let Some(flow) = value(env, all).await? {
        return Ok(flow);
    }
    // `$( )` in it may say otherwise.
    env.status(if all.is_empty() { 0 } else { env.state.borrow().status });
    let (words, _held) = words(env, all, commands::finds_files).await?;
    let Some(first) = words.first().map(|w| w.text.clone()) else {
        for (name, word) in assigns {
            let value = one(env, word).await?;
            if env.state.borrow().traced {
                env.complain(format!("+ {name}={}", parse::quote(&value, false))).await;
            }
            assign(env, name, value).await?;
        }
        if let Some((file, append)) = out {
            store(env, Fixed::of([]), &file, append).await?;
        }
        return Ok(Flow::Next);
    };
    // Only for this command.
    let mut before = Vec::new();
    for (name, word) in assigns {
        let value = one(env, word).await?;
        let old = env.state.borrow_mut().change(name, value);
        match old {
            Ok(old) => before.push((name.clone(), old)),
            Err(why) => {
                env.state.borrow_mut().restore(before);
                return Err(why);
            }
        }
    }
    let result = command(env, &first, words, input, out).await;
    env.state.borrow_mut().restore(before);
    result
}

async fn command(env: &Env, first: &str, mut words: Vec<parse::Word>, input: Option<Input>, out: Option<(String, bool)>) -> Res<Flow> {
    if env.state.borrow().traced {
        env.complain(format!("+ {}", words.iter().map(|w| parse::quote(&w.text, false)).collect::<Vec<_>>().join(" "))).await;
    }
    let mut function = env.state.borrow().functions.get(first).cloned();
    let mut ends = false;
    while function.is_none() {
        table::resolve(&mut words, false);
        // These only stand in front of another one.
        if !matches!(&*words[0].text, "command" | "exec") || words.get(1).is_none_or(|w| w.text.starts_with('-')) {
            break;
        }
        ends |= words.remove(0).text == "exec";
    }
    let name = words[0].text.clone();
    let known = table::find(if name == "[" { "test" } else { &name }).filter(|_| function.is_none());
    let result = Box::pin(known_command(env, function.take(), words, input, out)).await;
    let Some(known) = known else { return result };
    // It went on with the rest, but not all is well.
    let faults = Box::pin(told(env, known)).await;
    let flow = result.map_err(|why| blamed(env, known, &name, why))?;
    if faults && env.state.borrow().status == 0 {
        env.status(known.trouble());
    }
    Ok(if ends && flow == Flow::Next { Flow::Exit } else { flow })
}

/// An error of a command begins with its name, and says by its code whether it was used wrongly.
fn blamed(env: &Env, known: &table::Command, name: &str, why: String) -> String {
    env.port.borrow_mut().failure.get_or_insert(if why.contains("Use: ") { 2 } else { known.trouble() });
    // Also by the one before it in the pipe.
    let is_named = why.split_once(':').is_some_and(|(first, _)| first == name || table::find(first).is_some());
    if is_named { why } else { format!("{name}: {why}") }
}

/// Says what a command couldn't do of all it was to do. True: there was something.
async fn told(env: &Env, known: &table::Command) -> bool {
    let faults = take(&mut env.port.borrow_mut().faults);
    let any = !faults.is_empty();
    for why in faults {
        let why = blamed(env, known, known.name, why);
        env.complain(why).await;
    }
    if any {
        env.port.borrow_mut().failure = None;
    }
    any
}

/// A command whose words go on through a pipe. An error on the way isn't its end for the next one: a file that is written from it stays as it was.
struct Told {
    env: Env,
    known: &'static table::Command,
    input: Input,
}

impl Stream for Told {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let batch = self.input.next().await;
            told(&self.env, self.known).await;
            batch.map_err(|why| blamed(&self.env, self.known, self.known.name, why))
        })
    }

    fn seek(&mut self, at: u64) -> bool {
        self.input.seek(at)
    }

    fn address(&mut self, at: u64) -> bool {
        self.input.address(at)
    }

    fn is_open(&self) -> bool {
        self.input.is_open()
    }

    fn is_talk(&self) -> bool {
        self.input.is_talk()
    }
}

async fn known_command(env: &Env, function: Option<Rc<Kept<Rc<Function>>>>, mut words: Vec<parse::Word>, input: Option<Input>, mut out: Option<(String, bool)>) -> Res<Flow> {
    let purse = env.state.borrow().purse.clone();
    let args = |words: &[parse::Word]| words[1..].iter().map(|w| w.text.clone()).collect::<Vec<_>>();
    if let Some(f) = function {
        let args = Args::new(&purse, args(&words))?;
        let going = |env: Env| call(env, f, args);
        return through(env.with_input(input), out, going).await;
    }
    let name = words[0].text.clone();
    let first = name.as_str();
    // Those of the shell itself: their options are taken out here.
    let mut flags = Vec::new();
    if let Some(row) = table::find(first).filter(|c| c.is_shell()) {
        let rest;
        (flags, rest) = row.take(words.split_off(1))?;
        words.extend(rest);
    }
    let flags = &flags[..];
    if first == "sh" {
        // Any text is a script then, whatever its name is.
        let read = |text: &str| sized(env, text, false).and_then(|(list, size)| Ok(Kept::new(Rc::new(list), purse.take(size)?)));
        words.remove(0);
        let text = flags.iter().rfind(|f| f.0 == 'c').map(|f| &f.1);
        let (name, body) = match (text, words.first()) {
            (Some(text), name) => (name.map_or("sh".into(), |w| w.text.clone()), Some(read(text)?)),
            (None, Some(name)) => (env.ctx().find(&env.ctx().whole(&name.text)).await?.path, None),
            (None, None) => {
                let mut input = input.or_else(|| env.input.clone().map(|s| Box::new(Shared(s)) as Input)).ok_or_else(|| format!("sh: which script? {}", table::how_to("sh")))?;
                let mut text = Vec::new();
                while let Some(batch) = input.next().await? {
                    text.extend(batch.bytes());
                    if text.len() > LARGEST {
                        return Err("sh: too large for a script".into());
                    }
                }
                let args = Args::new(&purse, Vec::new())?;
                let body = Some(read(&text::decode(&text))?);
                return through(env.clone(), out, |env| script(env, first.into(), body, args)).await;
            }
        };
        let args = Args::new(&purse, words.iter().skip(1).map(|w| w.text.clone()).collect())?;
        return through(env.with_input(input), out, |env| script(env, name, body, args)).await;
    }
    if matches!(first, "eval" | "." | "alias") {
        let list = if matches!(first, "eval" | "alias") {
            let mut text = args(&words);
            if first == "alias" {
                if text.is_empty() {
                    return Err(format!("alias: which one? {}", table::how_to("alias")));
                }
                for a in &mut text {
                    let (name, what) = a.split_once('=').filter(|(n, _)| syntax::is_name(n)).ok_or_else(|| format!("alias: {a} isn't like ll='ls -l'"))?;
                    // `alias ls='ls -a'` means the command, not itself.
                    let own = if what.split(' ').next() == Some(name) { "command " } else { "" };
                    *a = format!("{name}() {{ {own}{what} \"$@\"; }};");
                }
            }
            let (list, size) = sized(env, &text.join(" "), true)?;
            Kept::new(Rc::new(list), purse.take(size)?)
        } else {
            let name = &words.get(1).ok_or_else(|| format!(".: which file? {}", table::how_to(".")))?.text;
            let file = Box::pin(text_file(env, name)).await.ok_or_else(|| says(&env.ctx().whole(name), &Fault::NotFound))?;
            load(env, &file).await?
        };
        if list.it.is_empty() {
            env.status(0);
        }
        let ends = first == ".";
        let going = |env| -> Going {
            Box::pin(async move {
                let flow = run(env, list.it.clone()).await;
                if ends && flow == Flow::Return { Flow::Next } else { flow }
            })
        };
        return through(env.with_input(input), out, going).await;
    }
    if first == "time" && words.len() > 1 {
        let start = env.port.borrow().now;
        words.remove(0);
        let name = words[0].text.clone();
        let flow = Box::pin(command(env, &name, words, input, out)).await?;
        let time = env.port.borrow().now - start;
        env.complain(format!("{}.{:02} seconds", time / 1_000_000, time / 10_000 % 100)).await;
        return Ok(flow);
    }
    let runs = first == "xargs" || first == "find" && words.iter().any(|w| !w.quoted && RUNS.contains(&w.text.as_str()));
    if runs {
        let own = env.with_input(input);
        let words = Rc::new(words);
        let flags = flags.to_vec();
        return through(own, out, |env| Box::pin(for_each(env, words, flags))).await;
    }
    if let Some((said, status)) = Box::pin(tells(env, first, flags, &words, out.is_none() && env.sink.is_none())).await? {
        let said = Fixed::of(said.into_iter().map(|l| Thing::Row(text::line(Ink::Normal, l), None)));
        match out {
            Some((file, append)) => store(env, said, &file, append).await?,
            None => env.deliver(said, "").await?,
        }
        env.status(status);
        return Ok(Flow::Next);
    }
    if first == "cd" && let [_, word] = &mut words[..] && word.text == "-" && !word.quoted {
        let old = env.state.borrow().vars.get("OLDPWD").map(|v| v.it.clone()).ok_or("cd: there is no folder from before")?;
        let said = Fixed::row(text::line(Ink::Normal, old.clone()));
        match out.take() {
            Some((file, append)) => store(env, said, &file, append).await?,
            None => env.deliver(said, "").await?,
        }
        *word = parse::Word { text: old, quoted: true };
    }
    let (env, input) = if first == "read" { (&env.with_input(input), None) } else { (env, input) };
    if let Some(flow) = Box::pin(quick(env, first, flags, &words)).await? {
        if let Some((file, append)) = out {
            store(env, Fixed::of([]), &file, append).await?;
        }
        return Ok(flow);
    }
    let is_known = commands::is_known(first) || env.state.borrow().settings.iter().any(|s| path::same(s, first));
    if !is_known {
        match Box::pin(place(env, first, words.len() > 1)).await? {
            Some(Place::Script(file)) => {
                let args = Args::new(&purse, args(&words))?;
                let going = |env: Env| script(env, file, None, args);
                return through(env.with_input(input), out, going).await;
            }
            Some(Place::App(_)) if words.len() > 1 => {
                env.port.borrow_mut().failure = Some(2);
                return Err(format!("{first}: is an app and takes no words. Use: {first}"));
            }
            Some(Place::App(file)) => {
                // The command, whatever functions there are.
                let line = [("command", false), ("run", false), (&file, true)].map(|(text, quoted)| parse::Word { text: text.into(), quoted });
                return Box::pin(command(env, "command", line.into(), input, out)).await;
            }
            None => (),
        }
    }
    if first == "run"
        && let Some(name) = words.get(1)
        && let Some(file) = Box::pin(script_file(env, &name.text)).await?
    {
        let args = Args::new(&purse, args(&words[1..]))?;
        return through(env.with_input(input), out, |env| script(env, file, None, args)).await;
    }
    // Nobody here has this name: what another system calls it. One that is there in the folder is meant itself.
    if !is_known
        && (words.len() > 1 || env.ctx().look(&env.ctx().whole(first)).await.ok().flatten().is_none())
        && table::resolve(&mut words, true).is_some()
    {
        let name = words[0].text.clone();
        return Box::pin(command(env, &name, words, input, out)).await;
    }
    let nothing = match first {
        "grep" => "nothing found",
        "ls" => "empty",
        _ => "",
    };
    env.port.borrow_mut().code = None;
    let input = input.or_else(|| shared(env, first));
    let screen = out.is_none() && env.sink.is_none() && !env.state.borrow().sure;
    let known = table::find(first);
    let said = Box::pin(stream(env, words, input, true, screen)).await?;
    let mut faults = false;
    if let Some(known) = known {
        faults = Box::pin(told(env, known)).await;
    }
    match out {
        Some((file, append)) => store(env, said, &file, append).await?,
        None => env.deliver(said, nothing).await?,
    }
    let code = env.port.borrow_mut().code.take();
    // An answer that is there already (grep -q) counts more than a file that isn't.
    env.status(match (code, known) {
        (None, Some(known)) if faults => known.trouble(),
        (Some(1), Some(known)) if faults => known.trouble(),
        (code, _) => code.unwrap_or(0),
    });
    Ok(Flow::Next)
}

/// What can't be read as a script ends with 2, as elsewhere.
fn sized(env: &Env, text: &str, typed: bool) -> Res<(List, usize)> {
    syntax::sized(text, typed).inspect_err(|_| env.port.borrow_mut().failure = Some(2))
}

/// Runs what has an environment of its own, into a file if there is one.
async fn through(env: Env, out: Option<(String, bool)>, make: impl FnOnce(Env) -> Going) -> Res<Flow> {
    let Some((file, append)) = out else { return Ok(make(env).await) };
    let running = Running::new(env.clone(), make);
    let end = running.end.clone();
    store(&env, Box::new(running), &file, append).await?;
    Ok(end.get())
}

fn call(env: Env, function: Rc<Kept<Rc<Function>>>, args: Args) -> Going {
    Box::pin(async move {
        let env = Env { depth: env.depth + 1, ..env };
        let mut set = Ok(());
        let old = {
            let mut s = env.state.borrow_mut();
            s.locals.push(Vec::new());
            for (i, name) in function.it.names.iter().enumerate() {
                s.local(name);
                set = set.and(s.set(name, args.list().get(i).cloned().unwrap_or_default()));
            }
            core::mem::replace(&mut s.args, args)
        };
        let flow = match set {
            Ok(()) => compound(env.clone(), function.it.body.clone()).await,
            Err(why) => {
                env.report(why).await;
                Flow::Next
            }
        };
        let mut s = env.state.borrow_mut();
        s.args = old;
        let locals = s.locals.pop().unwrap_or_default();
        s.restore(locals);
        // A loop outside isn't the function's.
        if flow == Flow::Exit { flow } else { Flow::Next }
    })
}

/// What a name stands for that is no command.
enum Place {
    Script(String),
    App(String),
}

/// What a word means as a command: with a stroke in it the file itself, else what is in the folders of `$PATH`. The folder one is in and that of
/// the programs come behind them. `takes`: there are words behind it.
async fn place(env: &Env, typed: &str, takes: bool) -> Res<Option<Place>> {
    let ctx = env.ctx();
    if typed.contains('/') {
        // With words behind it it can't be meant to be shown.
        if takes
            && let Some(found) = ctx.look(&ctx.whole(typed)).await.ok().flatten()
            && found.entry.kind == Kind::File
            && is_for_shell(&ctx, typed, &found, true).await?
        {
            return Ok(Some(Place::Script(found.path)));
        }
        return Ok(script_file(env, typed).await?.map(Place::Script));
    }
    // These are folders everywhere.
    let folders = if matches!(typed, "" | "." | "..") { Vec::new() } else { env.state.borrow().places() };
    for folder in folders {
        for name in [typed.into(), format!("{typed}.sh")] {
            // A folder that isn't there has nothing in it.
            let Some(found) = ctx.look(&path::join(&folder, &name)).await.ok().flatten() else { continue };
            match found.entry.kind {
                Kind::Game | Kind::State => return Ok(Some(Place::App(found.path))),
                Kind::File if is_for_shell(&ctx, typed, &found, true).await? => return Ok(Some(Place::Script(found.path))),
                _ => (),
            }
        }
    }
    Ok(script_file(env, typed).await?.map(Place::Script))
}

/// By its ending, or by its first line. `any`: also a text without an ending that doesn't say what it is.
async fn is_for_shell(ctx: &Ctx, typed: &str, found: &Found, any: bool) -> Res<bool> {
    let name = path::name(&found.path);
    if commands::is_script(name) {
        return Ok(true);
    }
    let start = ctx.read(&found.path, 0, 200).await?;
    if let Some(rest) = start.strip_prefix(b"#!") {
        let line = text::decode(rest.split(|b| matches!(b, b'\r' | b'\n')).next().unwrap_or_default());
        let mut words = line.split_whitespace().map(path::name).filter(|w| *w != "env");
        let by = words.next().unwrap_or("sh");
        if matches!(by, "sh" | "bash" | "dash" | "ash" | "ksh" | "zsh") {
            return Ok(true);
        }
        ctx.port.borrow_mut().failure = Some(126);
        return Err(format!("{typed}: is for {by}, which isn't here"));
    }
    Ok(any && !name.contains('.') && !start.is_empty() && !streams::is_binary(&start))
}

/// What `.` reads: any text, from the folders of `$PATH` or from here.
async fn text_file(env: &Env, typed: &str) -> Option<String> {
    let ctx = env.ctx();
    let mut folders = if typed.contains('/') { Vec::new() } else { env.state.borrow().places() };
    folders.push(ctx.folder.clone());
    if !typed.contains('/') {
        folders.push(PROGRAMS.into());
    }
    for folder in folders {
        for name in [typed.into(), format!("{typed}.sh")] {
            if let Some(found) = ctx.look(&path::whole(&folder, &name)).await.ok().flatten().filter(|f| f.entry.kind == Kind::File) {
                return Some(found.path);
            }
        }
    }
    None
}

/// The script that a word means: a file, also without its ending, here or below the programs.
async fn script_file(env: &Env, typed: &str) -> Res<Option<String>> {
    let ctx = env.ctx();
    let whole = ctx.whole(typed);
    let mut places = vec![whole.clone(), format!("{whole}.sh")];
    if !typed.contains('/') {
        places.push(format!("{PROGRAMS}/{typed}.sh"));
        places.push(format!("{PROGRAMS}/{typed}"));
    }
    for (i, place) in places.iter().enumerate() {
        if typed.starts_with('/') && i > 1 {
            break;
        }
        // A folder that isn't there has no script in it.
        if let Ok(Some(f)) = ctx.look(place).await {
            if f.entry.kind == Kind::File && is_for_shell(&ctx, typed, &f, false).await? {
                return Ok(Some(f.path));
            }
            // Its name says what it is: a folder, a game.
            if i == 0 {
                return Ok(None);
            }
        }
    }
    Ok(None)
}

async fn load(env: &Env, path: &str) -> Res<Program> {
    let ctx = env.ctx();
    let mut bytes = Vec::new();
    loop {
        let more = ctx.read(path, bytes.len() as u64, 8192).await?;
        if more.is_empty() {
            break;
        }
        bytes.extend(more);
        if bytes.len() > LARGEST {
            return Err(format!("{}: too large for a script", path::shown(path)));
        }
    }
    let named = |why| format!("{}, {why}", path::name(path));
    let (list, size) = syntax::sized(&text::decode(&bytes), false).map_err(named)?;
    let held = env.state.borrow().purse.take(size).map_err(named)?;
    Ok(Kept::new(Rc::new(list), held))
}

/// A script or `( )`, and what it wanted to be done at its end.
fn run_to_end(env: Env, list: Rc<List>) -> Going {
    Box::pin(async move {
        env.state.borrow_mut().traps = Some(Traps::default());
        env.port.borrow_mut().scripts.push(env.clone());
        run(env.clone(), list).await;
        env.port.borrow_mut().scripts.retain(|e| !Rc::ptr_eq(&e.state, &env.state));
        at_exit(&env).await;
        Flow::Next
    })
}

async fn at_exit(env: &Env) {
    let Some(list) = env.state.borrow_mut().traps.take().and_then(|t| t.exit) else { return };
    let status = {
        let mut s = env.state.borrow_mut();
        (s.fatal, s.fails) = (false, false);
        s.status
    };
    // How the script went stays, unless it says `exit` once more.
    if run(env.clone(), list.it.clone()).await != Flow::Exit {
        env.status(status);
    }
}

/// Somebody stopped it all: what the scripts wanted to be done then, the innermost first. `None`: nothing.
pub fn stopped(port: &Rc<RefCell<Port>>) -> Option<Pin<Box<dyn Future<Output = Res<()>>>>> {
    let mut all = take(&mut port.borrow_mut().scripts);
    all.retain(|e| e.state.borrow().traps.as_ref().is_some_and(|t| t.exit.is_some() || t.stop.is_some()));
    if all.is_empty() {
        return None;
    }
    Some(Box::pin(async move {
        while let Some(env) = all.pop() {
            // Whoever took its words isn't there any more.
            let env = Env { sink: None, input: Some(Rc::default()), errors: Errors::Screen, talks: false, depth: 0, ..env };
            let list = env.state.borrow().traps.as_ref().and_then(|t| t.stop.clone());
            {
                let mut s = env.state.borrow_mut();
                (s.status, s.fatal, s.fails) = (130, false, false);
            }
            if let Some(list) = list {
                run(env.clone(), list.it.clone()).await;
            }
            at_exit(&env).await;
        }
        Ok(())
    }))
}

/// Runs a file. It has values of its own, and only gets those that are exported.
/// `body`: it is known already, and `path` only its name.
fn script(env: Env, path: String, body: Option<Program>, args: Args) -> Going {
    Box::pin(async move {
        let body = match body {
            Some(body) => Ok(body),
            None => load(&env, &path).await,
        };
        let list = match body {
            Ok(list) => list,
            Err(why) => {
                env.report(why).await;
                return Flow::Next;
            }
        };
        let state = {
            let mut s = env.state.borrow_mut();
            let vars = s.exported.iter().filter_map(|n| Some((n.clone(), s.vars.get(n)?.clone()))).collect();
            let seed = s.random();
            State { purse: s.purse.clone(), folder: s.folder.clone(), vars, exported: s.exported.clone(), name: path, args, settings: s.settings, sure: true, seed, ..State::default() }
        };
        let state = Rc::new(RefCell::new(state));
        run_to_end(Env { state: state.clone(), apart: true, talks: false, asked: false, ..env.clone() }, list.it.clone()).await;
        env.status(state.borrow().status);
        Flow::Next
    })
}

/// Words of one command that `xargs` and `find -exec` make.
const MOST_AT_ONCE: usize = 5000;

/// What makes `find` run others.
const RUNS: &[&str] = &["-exec", "-ok", "-delete"];

/// `xargs` and `find -exec`: a command for all that comes, or once for each.
async fn for_each(env: Env, words: Rc<Vec<parse::Word>>, flags: table::Flags) -> Flow {
    match each(&env, &words, flags).await {
        Ok(flow) => flow,
        Err(why) => {
            env.report(why).await;
            Flow::Next
        }
    }
}

async fn each(env: &Env, words: &[parse::Word], flags: table::Flags) -> Res<Flow> {
    let quoted = |text: String| parse::Word { text, quoted: true };
    let (mut most, mut put, mut told, mut always, mut lines) = (MOST_AT_ONCE, None::<String>, false, true, false);
    let (all, mut command) = if words[0].text == "xargs" {
        let rest = &words[1..];
        for (option, value) in flags {
            match option {
                'n' | 'L' => {
                    lines |= option == 'L';
                    most = value.parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("xargs: -{option} how many?"))?;
                }
                'I' => (put, lines) = (Some(value), true),
                't' => told = true,
                'r' => always = false,
                // -0: a name is a line here, or came as one from find.
                _ => lines = true,
            }
        }
        let input: Input = match &env.input {
            Some(source) => Box::new(Shared(source.clone())),
            None => return Err(format!("xargs: takes words out of a pipe. {}", table::how_to("xargs"))),
        };
        (crate::more::Words::on(&env.ctx(), input, lines), if rest.is_empty() { vec![quoted("echo".into())] } else { rest.to_vec() })
    } else {
        let at = words.iter().position(|w| !w.quoted && RUNS.contains(&w.text.as_str())).unwrap_or(words.len());
        let (find, behind) = words.split_at(at);
        // It gets what a -print at this place would show: with -o that isn't all.
        let mut find = find.to_vec();
        if find.iter().any(|w| !w.quoted && w.text.starts_with("-print")) {
            return Err("find: -print and a command together don't go. -exec echo {} \\; shows them".into());
        }
        find.push(parse::Word { text: "-print".into(), quoted: false });
        let mut command = behind[1..].to_vec();
        if behind[0].text == "-delete" {
            command = vec![quoted("rm".into()), quoted("{}".into()), quoted(";".into())];
            command[1].quoted = false;
        }
        let end = command.pop().map(|w| w.text);
        match end.as_deref() {
            Some(";") => most = 1,
            Some("+") => (),
            _ => return Err("find: -exec command {} \\; or + at its end".into()),
        }
        always = false;
        if end.as_deref() == Some("+") && command.last().is_some_and(|w| w.text == "{}") {
            command.pop();
        } else {
            put = Some("{}".into());
            most = 1;
        }
        if command.is_empty() {
            return Err("find: -exec which command?".into());
        }
        (crate::more::Words::on(&env.ctx(), stream(env, find, None, true, false).await?, true), command)
    };
    if put.is_some() {
        most = 1;
    }
    // Reading is for the words, not for what it runs.
    let env = Env { input: Some(Source::default()), asked: true, talks: false, ..env.clone() };
    let (mut all, mut n, mut status) = (all, 0, 0);
    command.iter_mut().for_each(|w| w.quoted |= !w.text.starts_with('-'));
    loop {
        let (mut some, mut len) = (Vec::new(), 0);
        while some.len() < most && len < MOST_TEXT / 4 {
            let Some(word) = all.next().await? else { break };
            len += word.len();
            some.push(word);
        }
        if some.is_empty() && (n > 0 || !always || put.is_some()) {
            break;
        }
        n += 1;
        let ends = some.is_empty();
        let line: Vec<parse::Word> = match &put {
            Some(put) => command.iter().map(|w| parse::Word { text: w.text.replace(put.as_str(), &some[0]), quoted: w.quoted }).collect(),
            None => command.iter().cloned().chain(some.into_iter().map(quoted)).collect(),
        };
        if line.iter().map(|w| w.text.len()).sum::<usize>() > MOST_TEXT {
            return Err(format!("{}: too much text for one command", words[0].text));
        }
        if told {
            env.complain(line.iter().map(|w| parse::quote(&w.text, false)).collect::<Vec<_>>().join(" ")).await;
        }
        env.step().await;
        let first = line[0].text.clone();
        env.status(0);
        let flow = match Box::pin(self::command(&env, &first, line, None, None)).await {
            Ok(flow) => flow,
            Err(why) => {
                env.report(why).await;
                Flow::Next
            }
        };
        let code = env.state.borrow().status;
        if code == 127 || flow == Flow::Exit {
            return Ok(if code == 127 { Flow::Next } else { flow });
        }
        if code != 0 {
            status = if words[0].text == "xargs" { 123 } else { 0 };
        }
        if ends {
            break;
        }
    }
    env.status(status);
    Ok(Flow::Next)
}

/// What a name stands for: how it is told, and where it is.
async fn meaning(env: &Env, name: &str) -> Res<Option<(&'static str, String)>> {
    let same = || String::from(name);
    if env.state.borrow().functions.contains_key(name) {
        return Ok(Some(("a function", same())));
    }
    if syntax::is_reserved(name) {
        return Ok(Some(("a word of the shell", same())));
    }
    if matches!(name, ":" | "[") || table::find(name).is_some() {
        return Ok(Some(("built in", same())));
    }
    if env.state.borrow().settings.iter().any(|s| path::same(s, name)) {
        return Ok(Some(("a setting", same())));
    }
    Ok(match Box::pin(place(env, name, true)).await? {
        Some(Place::Script(path)) => Some(("a script", path)),
        Some(Place::App(path)) => Some(("an app", path)),
        None => table::other(name).map(|(means, _)| ("known here", means.into())),
    })
}

/// Commands of the shell that say something, and how that went. `None`: it is none of them.
async fn tells(env: &Env, first: &str, flags: &[(char, String)], words: &[parse::Word], screen: bool) -> Res<Option<(Vec<String>, i32)>> {
    let args: Vec<&str> = words[1..].iter().map(|w| w.text.as_str()).collect();
    let list = |what: &str, names: &BTreeSet<String>| {
        let s = env.state.borrow();
        names.iter().map(|n| s.vars.get(n).map_or_else(|| format!("{what} {n}"), |v| format!("{what} {n}={}", parse::quote(&v.it, false)))).collect::<Vec<_>>()
    };
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let short = match first {
        "export" if args.is_empty() => return Ok(Some((list("export", &env.state.borrow().exported), 0))),
        "readonly" if args.is_empty() => return Ok(Some((list("readonly", &env.state.borrow().readonly), 0))),
        "mktemp" => return Ok(Some((vec![temporary(env, has('d'), &args).await?], 0))),
        "realpath" | "readlink" => return Ok(Some((args.iter().map(|n| env.ctx().whole(n)).collect(), 0))),
        "command" if args.is_empty() => return Err(format!("command: which one? {}", table::how_to("command"))),
        "command" => !has('V'),
        // For a person in words, for a script what it can use.
        "which" => !screen,
        "type" => false,
        _ => return Ok(None),
    };
    let (mut said, mut status) = (Vec::new(), 0);
    for name in &args {
        match meaning(env, name).await? {
            Some((_, whole)) if short => said.push(whole),
            Some((what, whole)) if whole == *name => said.push(format!("{name} is {what}")),
            Some((what, whole)) => said.push(format!("{name} is {what}: {whole}")),
            None => {
                status = if short { 1 } else { 127 };
                if !short {
                    env.complain(format!("{name}: not found")).await;
                }
            }
        }
    }
    Ok(Some((said, status)))
}

/// `mktemp`: a new file, or a folder with `-d`.
async fn temporary(env: &Env, folder: bool, args: &[&str]) -> Res<String> {
    let ctx = env.ctx();
    let place = env.state.borrow().vars.get("TMPDIR").map_or("/tmp".into(), |v| v.it.clone());
    let pattern = match args {
        [] => path::join(&ctx.whole(&place), "tmp.XXXXXX"),
        [pattern] if pattern.ends_with("XXX") => ctx.whole(pattern),
        _ => return Err(format!("mktemp: a name that ends in XXX. {}", table::how_to("mktemp"))),
    };
    if args.is_empty() && ctx.look(path::parent(&pattern)).await?.is_none() {
        ctx.make_folder(path::parent(&pattern)).await.map_err(|f| says(path::parent(&pattern), &f))?;
    }
    let start = pattern.trim_end_matches('X');
    // With three X there are 32768 names: nobody has all of them.
    for _ in 0..100 {
        env.step().await;
        let mut name = String::from(start);
        for _ in start.len()..pattern.len() {
            let n = env.state.borrow_mut().random();
            // All small: the card doesn't know the difference.
            name.push(char::from_digit(n >> 4 & 31, 32).unwrap_or('x'));
        }
        if ctx.look(&name).await?.is_none() {
            if folder { ctx.make_folder(&name).await.map_err(|f| says(&name, &f))? } else { ctx.write(&name, 0, Vec::new()).await? }
            return Ok(name);
        }
    }
    Err(format!("mktemp: {} is taken, whatever stands for the X", path::shown(&pattern)))
}

/// One option of `$@`, or of the words behind the name. False: there are no more.
fn getopts(env: &Env, args: &[&str]) -> Res<bool> {
    let [known, name, own @ ..] = args else { return Err(format!("getopts: which ones? {}", table::how_to("getopts"))) };
    if !syntax::is_name(name) {
        return Err(format!("getopts: {name} can't be a name"));
    }
    let mut s = env.state.borrow_mut();
    let given: Vec<String> = if own.is_empty() { s.args.list().to_vec() } else { own.iter().map(|o| String::from(*o)).collect() };
    let mut at = s.vars.get("OPTIND").and_then(|v| v.it.parse().ok()).unwrap_or(1usize).max(1);
    let mut letter = if s.getopts.0 == at { s.getopts.1 } else { 0 };
    let (silent, known) = known.strip_prefix(':').map_or((false, *known), |k| (true, k));
    let word: Vec<char> = given.get(at - 1).map_or(Vec::new(), |w| w.chars().collect());
    if letter == 0 && (word.first() != Some(&'-') || word.len() < 2 || word == ['-', '-']) {
        at += (word == ['-', '-']) as usize;
        s.set(name, "?".into())?;
        s.set("OPTIND", format!("{at}"))?;
        s.getopts = (at, 0);
        return Ok(false);
    }
    letter = letter.max(1);
    let option = word.get(letter).copied().unwrap_or('?');
    letter += 1;
    let mut known = known.chars().skip_while(|k| *k != option || *k == ':');
    let (mut found, mut value, mut error) = (option, None, None);
    match (known.next(), known.next()) {
        (Some(_), Some(':')) => {
            let rest: String = word[letter.min(word.len())..].iter().collect();
            letter = word.len();
            value = if rest.is_empty() {
                at += 1;
                given.get(at - 1).cloned()
            } else {
                Some(rest)
            };
            if value.is_none() {
                at -= 1;
                (found, value) = if silent { (':', Some(option.into())) } else { ('?', None) };
                error = Some(format!("-{option} what?"));
            }
        }
        (Some(_), _) => (),
        _ => {
            (found, value) = ('?', silent.then(|| option.into()));
            error = Some(format!("there is no -{option}"));
        }
    }
    if letter >= word.len() {
        (at, letter) = (at + 1, 0);
    }
    s.set(name, found.into())?;
    match value {
        Some(value) => s.set("OPTARG", value)?,
        None => drop(s.vars.remove("OPTARG")),
    }
    s.set("OPTIND", format!("{at}"))?;
    s.getopts = (at, letter);
    match error.filter(|_| !silent) {
        // The option counts all the same.
        Some(why) => {
            drop(s);
            env.port.borrow_mut().failure = Some(0);
            Err(why)
        }
        None => Ok(true),
    }
}

/// Commands that change how it goes on, or only say yes or no. `None`: it is none of them.
async fn quick(env: &Env, first: &str, flags: &[(char, String)], words: &[parse::Word]) -> Res<Option<Flow>> {
    let args: Vec<&str> = words[1..].iter().map(|w| w.text.as_str()).collect();
    let number = |default: i64| match args.first() {
        None => Ok(default),
        Some(n) => crate::calc::value(n).ok_or_else(|| format!("{first}: {n} isn't a number")),
    };
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let mut status = 0;
    let mut flow = Flow::Next;
    match first {
        ":" | "true" | "wait" => (),
        "false" => status = 1,
        "test" | "[" => {
            let args = match (first, args.split_last()) {
                ("[", Some((&"]", rest))) => rest,
                ("[", _) => return Err("[: ] is missing".into()),
                _ => &args[..],
            };
            status = !tools::test(&env.ctx(), args).await? as i32;
        }
        "break" => flow = Flow::Break(number(1)?.max(1) as u32),
        "continue" => flow = Flow::Continue(number(1)?.max(1) as u32),
        "return" | "exit" => {
            status = number(env.state.borrow().status.into())? as i32 & 0xFF;
            flow = if first == "return" { Flow::Return } else { Flow::Exit };
        }
        "shift" => {
            let n = number(1)?.max(0) as usize;
            if n > env.state.borrow().args.list().len() { status = 1 } else { env.state.borrow_mut().args.shift(n) }
        }
        "exec" => return Err("exec: which command? { a; b; } > file: a file for several".into()),
        "time" => return Err("time: of which command? date says what time it is".into()),
        "getopts" => status = !getopts(env, &args)? as i32,
        "local" | "export" | "readonly" => {
            for a in &args {
                let (name, new) = a.split_once('=').map_or((*a, None), |(n, v)| (n, Some(v)));
                if !syntax::is_name(name) {
                    return Err(format!("{first}: {name} can't be a name"));
                }
                let mut s = env.state.borrow_mut();
                if first == "local" {
                    if s.locals.is_empty() {
                        return Err("local: only inside a function".into());
                    }
                    if s.locals.last().is_some_and(|l| l.len() == MOST_LOCALS) {
                        return Err(format!("local: more than {MOST_LOCALS} names"));
                    }
                    s.local(name);
                    s.set(name, new.unwrap_or_default().into())?;
                } else {
                    if s.exported.len().max(s.readonly.len()) == MOST_LOCALS {
                        return Err(format!("{first}: more than {MOST_LOCALS} names"));
                    }
                    if let Some(new) = new {
                        s.set(name, new.into())?;
                    }
                    if first == "export" { &mut s.exported } else { &mut s.readonly }.insert(name.into());
                }
            }
        }
        // Scripts from elsewhere say it, and there is nothing to do. Who types it is told why.
        "chmod" | "chown" | "chgrp" | "umask" | "sync" if env.state.borrow().sure => (),
        "rmdir" => {
            let ctx = env.ctx();
            for a in &args {
                let remove = async {
                    let f = ctx.find(&ctx.whole(a)).await?;
                    if !f.is_folder() {
                        return Err(says(&f.path, &Fault::NotAFolder));
                    }
                    if !ctx.list(&f.path).await?.is_empty() {
                        return Err(format!("{}: isn't empty. rm -r removes it and all in it", path::shown(&f.path)));
                    }
                    ctx.remove(&f.path).await
                };
                remove.await.unwrap_or_else(|why| ctx.fault(why));
            }
        }
        "unset" | "unalias" => {
            let mut s = env.state.borrow_mut();
            let only = if first == "unalias" || has('f') { "-f" } else if has('v') { "-v" } else { "" };
            for a in &args {
                s.may_change(a)?;
                if (only == "-f" || s.vars.remove(*a).is_none()) && only != "-v" {
                    s.functions.remove(*a);
                }
            }
        }
        "set" if args.first().is_some_and(|a| a.starts_with(['-', '+'])) => {
            let mut s = env.state.borrow_mut();
            let mut i = 0;
            while let Some(a) = args.get(i) {
                let on = a.starts_with('-');
                i += 1;
                if *a == "--" || !a.starts_with(['-', '+']) {
                    let from = if *a == "--" { i } else { i - 1 };
                    s.args = Args::new(&s.purse, args[from..].iter().map(|a| String::from(*a)).collect())?;
                    break;
                }
                for c in a.chars().skip(1) {
                    let name = if c == 'o' {
                        i += 1;
                        *args.get(i - 1).ok_or("set: -o what? errexit, nounset, noglob, xtrace or pipefail")?
                    } else {
                        ""
                    };
                    match (c, name) {
                        ('e', _) | (_, "errexit") => s.fails = on,
                        ('u', _) | (_, "nounset") => s.strict = on,
                        ('f', _) | (_, "noglob") => s.plain = on,
                        ('x', _) | (_, "xtrace") => s.traced = on,
                        (_, "pipefail") => s.all_count = on,
                        ('o', _) => return Err(format!("set: -o {name} isn't known")),
                        _ => return Err(format!("set: there is no -{c}. {}", table::how_to("set"))),
                    }
                }
            }
        }
        "trap" => {
            let (what, when) = args.split_first().filter(|(_, w)| !w.is_empty()).ok_or_else(|| format!("trap: what and when? {}", table::how_to("trap")))?;
            // Nothing can be left out here: whoever stops it always does.
            let list = if matches!(*what, "-" | "") {
                None
            } else {
                let (list, size) = syntax::sized(what, true)?;
                Some(Kept::new(Rc::new(list), env.state.borrow().purse.take(size)?))
            };
            let mut s = env.state.borrow_mut();
            let traps = s.traps.as_mut().ok_or("trap: only in a script or in ( )")?;
            for when in when {
                match when.strip_prefix("SIG").unwrap_or(when) {
                    "EXIT" | "0" => traps.exit.clone_from(&list),
                    "INT" | "2" => traps.stop.clone_from(&list),
                    // Never sent here.
                    "HUP" | "1" | "QUIT" | "3" | "TERM" | "15" | "PIPE" | "13" | "USR1" | "USR2" | "ALRM" => (),
                    _ => return Err(format!("trap: {when} isn't known, only EXIT and INT")),
                }
            }
        }
        "sleep" => {
            let time = args.first().and_then(|a| expand::seconds(a)).ok_or_else(|| format!("sleep: how many seconds? {}", table::how_to("sleep")))?;
            let end = env.port.borrow().now.saturating_add(time);
            poll_fn(|_| if env.port.borrow().now >= end { Poll::Ready(()) } else { Poll::Pending }).await;
        }
        "read" => {
            let raw = has('r');
            if let Some((_, words)) = flags.iter().find(|f| f.0 == 'p') {
                env.ctx().out(Out::Lines(vec![text::line(Ink::Normal, words)]));
            }
            if let Some(a) = args.iter().find(|a| !syntax::is_name(a)) {
                return Err(format!("read: {a} can't be a name"));
            }
            let mut names = args;
            if names.is_empty() {
                names.push("REPLY");
            }
            let mut line: Vec<(char, bool)> = Vec::new();
            loop {
                let next = match &env.input {
                    Some(source) => read_line(source).await?.map(|t| t.text()),
                    None => Some(env.ctx().ask_line().await),
                };
                let Some(next) = next else {
                    status = line.is_empty() as i32;
                    break;
                };
                let mut goes_on = false;
                let mut rest = next.chars();
                while let Some(c) = rest.next() {
                    if c != '\\' || raw {
                        line.push((c, false));
                    } else if let Some(c) = rest.next() {
                        line.push((c, true));
                    } else {
                        goes_on = true;
                    }
                }
                if !goes_on || line.len() > MOST_TEXT {
                    break;
                }
            }
            let at = env.state.borrow().vars.get("IFS").map_or(" \t\n".into(), |v| v.it.clone());
            let parts = expand::parts(&line, &at, names.len());
            for (name, part) in names.into_iter().zip(parts) {
                assign(env, name, part).await?;
            }
        }
        _ => return Ok(None),
    }
    env.status(status);
    Ok(Some(flow))
}
