//! Runs a line or a script. One thing at a time: only what is in front runs, so everything here stands still while a game does.

use crate::{
    commands,
    expand::{self, assign, letters, matches, one, words},
    deed,
    guard::Guard,
    less, parse, path, program,
    regex::{Desk, Regex},
    purse::{Args, EACH, Held, Kept, MOST_TEXT, Purse},
    streams::{self, Batch, Files, Fixed, Input, Lines, Step, Stream},
    table,
    syntax::{self, After, Command, Function, LARGEST, List, Pipeline, Redirect, Stage, bare},
    text, tools, when,
    outlet::{Inner, Runs},
    work::{Ctx, Found, NULL, Out, Port, Res, Thing, pause, says},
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
use flyback_home::{Fault, Ink, Kind, Line};

/// Lists, functions and scripts inside each other: each needs some of the stack (`stack` in the tests; the kernel has 4 MB).
const DEEPEST: usize = 100;
/// How many of these the shell inside `awk` counts for.
const INSIDE: usize = 10;
pub const TOO_DEEP: &str = "too many things inside each other";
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
pub const PATH: &str = "/home/bin:/apps";
/// Folders of it that count.
const MOST_PLACES: usize = 20;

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
    /// Those of them that are short names, and what for.
    aliases: BTreeMap<String, Value>,
    /// `declare -i`: what they get is calculated.
    pub numbers: BTreeSet<String>,
    /// For the names, which every one of them has for itself.
    _names: Option<Rc<Held>>,
    /// `$0`
    pub name: String,
    pub args: Args,
    pub status: i32,
    /// How the last `$( )` ended since a command began. It only counts if there is no command around it.
    inner: Option<i32>,
    pub settings: &'static [&'static str],
    /// `$LINENO`
    pub line: u32,
    /// `$_`: the last word of the command before.
    pub last: String,
    /// Where `$SECONDS` counts from.
    pub begun: u64,
    /// `set -e`, `set -u`, `set -f`, `set -x`, `set -o pipefail`
    fails: bool,
    pub strict: bool,
    pub plain: bool,
    traced: bool,
    all_count: bool,
    /// `set -a`: whatever gets a value is exported.
    exports: bool,
    /// `set -E`: functions have the `trap` for errors, too.
    inherits: bool,
    /// Where `exec` led all that follows.
    turned: Option<Rc<Turned>>,
    /// Where `getopts` is: the word, and the letter in it.
    getopts: (usize, usize),
    /// An error that ends the script.
    pub fatal: bool,
    /// Of each function that runs: names and what they were before.
    locals: Vec<Before>,
    /// A script knows what it does: nobody is asked before something is replaced or removed.
    sure: bool,
    /// The file whose name and line go in front of an error: nobody has typed what went wrong at the start.
    tells: Option<String>,
    steps: u32,
    seed: u32,
    /// What is to be done at the end; `None`: only scripts and `( )` have one.
    traps: Option<Traps>,
}

#[derive(Clone, Default)]
struct Traps {
    exit: Option<Trap>,
    /// When somebody stops it.
    stop: Option<Trap>,
    /// When a command fails.
    error: Option<Trap>,
}

/// The commands, and how they were typed.
#[derive(Clone)]
struct Trap {
    text: Value,
    list: Program,
}

/// What 3 to 9 stand for.
#[derive(Clone)]
enum Open {
    /// Words go there: into a pipe, behind what is in a file, or on the screen.
    Words(Option<Pipe>, Option<String>),
    Errors(Errors),
    Lines(Option<Source>),
}

/// `exec > file` and the like.
struct Turned {
    others: Vec<(u8, Open)>,
    sink: Option<Pipe>,
    file: Option<String>,
    input: Option<Source>,
    errors: Errors,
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

    /// What the person has given a name: functions and short names.
    pub fn names(&self) -> Vec<String> {
        let home = self.vars.contains_key("HOME").then(|| deed::HOME.into());
        self.functions.keys().chain(self.aliases.keys()).cloned().chain(home).collect()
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
        if self.exports && self.exported.len() < MOST_LOCALS {
            self.exported.insert(name.into());
        }
        let held = self.purse.keep(name.len() + value.len() + EACH).map_err(|why| format!("{name}: {why}"))?;
        Ok(self.vars.insert(name.into(), Kept::new(value, held)))
    }

    /// Whether `set` with this word means the values of the script, not a setting.
    fn is_words(&self, word: &str) -> bool {
        self.traps.is_some() && !self.settings.iter().any(|s| path::same(s, word))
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

    /// The same for a prompt, while the line that has this one waits: outside of the functions that line is in.
    pub fn beside(&self) -> Res<Self> {
        let mut new = self.copy()?;
        for (name, old) in self.locals.iter().rev().flat_map(|frame| frame.iter().rev()) {
            match old {
                Some(value) => _ = new.vars.insert(name.clone(), value.clone()),
                None => _ = new.vars.remove(name),
            }
        }
        if !self.locals.is_empty() {
            (new.args, new.locals) = (Args::default(), Vec::new());
        }
        Ok(new)
    }

    /// `set -e`, or `set +e` if not `on`. `name`: that of `set -o name`.
    fn switch(&mut self, letter: char, name: &str, on: bool) -> Res<()> {
        *match (letter, name) {
            ('e', _) | ('o', "errexit") => &mut self.fails,
            ('u', _) | ('o', "nounset") => &mut self.strict,
            ('f', _) | ('o', "noglob") => &mut self.plain,
            ('x', _) | ('o', "xtrace") => &mut self.traced,
            ('a', _) | ('o', "allexport") => &mut self.exports,
            ('E', _) | ('o', "errtrace") => &mut self.inherits,
            ('o', "pipefail") => &mut self.all_count,
            ('o', "posix") => return Ok(()),
            ('o', _) => return Err(format!("set: -o {name} isn't known")),
            _ => return Err(format!("set: there is no -{letter}. {}", table::how_to("set"))),
        } = on;
        Ok(())
    }

    fn local(&mut self, name: &str) {
        let old = self.vars.get(name).cloned();
        if let Some(frame) = self.locals.last_mut().filter(|f| f.iter().all(|(n, _)| n != name)) {
            frame.push((name.into(), old));
        }
    }

    /// What a line of somebody else's leaves behind are values: where programs are looked for, how a line is taken apart, and what names mean stays as `was`.
    fn is_as(&mut self, was: &Self) {
        for name in deed::NOT_ITS_OWN.split_whitespace() {
            // `cd -` goes on.
            if name != "OLDPWD" {
                match was.vars.get(name) {
                    Some(v) => _ = self.vars.insert(name.into(), v.clone()),
                    None => _ = self.vars.remove(name),
                }
            }
        }
        (self.functions, self.aliases, self.exported, self.readonly, self.numbers) = (was.functions.clone(), was.aliases.clone(), was.exported.clone(), was.readonly.clone(), was.numbers.clone());
        (self.fails, self.strict, self.plain, self.traced, self.all_count) = (was.fails, was.strict, was.plain, was.traced, was.all_count);
        (self.exports, self.inherits, self.traps, self.getopts) = (was.exports, was.inherits, was.traps.clone(), was.getopts);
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
    /// Into this one, wherever the words go.
    Pipe(Pipe),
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
    /// `None`: the screen, or `file`.
    sink: Option<Pipe>,
    /// Where `exec` led the words: they go behind what is there.
    file: Option<String>,
    /// What of that it has seen.
    turned: Option<Rc<Turned>>,
    input: Option<Source>,
    errors: Errors,
    /// `3> file`
    others: Vec<(u8, Open)>,
    /// A file that is being written, and the pipe that goes there: nobody else may write it meanwhile.
    into: Option<(String, Pipe)>,
    /// The line came from there, wherever its errors go.
    elsewhere: bool,
    /// Its folder isn't the one of the prompt.
    apart: bool,
    /// Tells also when there is nothing to tell.
    talks: bool,
    /// Somebody looks at how it went, so `set -e` doesn't count.
    asked: bool,
    depth: usize,
    /// `Ctx::guard`
    guard: Option<Rc<Guard>>,
}

type Going = Pin<Box<dyn Future<Output = Flow>>>;

/// Also if the line is stopped.
struct Back {
    state: Rc<RefCell<State>>,
    was: State,
    guard: Rc<Guard>,
}

impl Drop for Back {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.is_as(&self.was);
            // A key may be in any value, and the next line may say it.
            if self.guard.heard.get() {
                (state.vars, state.args, state.last) = (self.was.vars.clone(), self.was.args.clone(), self.was.last.clone());
                state.status = state.status.min(1);
            }
        }
    }
}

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
        // At the prompt it only counts for its line.
        s.turned = None;
    }
    let _back = ctx.guard.clone().filter(|g| !g.is_sure()).map(|guard| Back { was: state.borrow().clone(), state: state.clone(), guard });
    let env = Env { port: ctx.port, columns: ctx.columns, state, sink: None, file: None, turned: None, input: None, errors: Errors::Screen, others: Vec::new(), into: None, elsewhere: false, apart: false, talks, asked: false, depth: 0, guard: ctx.guard };
    run(env, Rc::new(list)).await;
    Ok(())
}

/// The file that runs with the start, as `.` does it, so that names and values stay. Nobody is asked: nobody may be there.
pub async fn startup(ctx: Ctx, state: Rc<RefCell<State>>, file: String) -> Res<()> {
    {
        let mut s = state.borrow_mut();
        (s.folder, s.fatal, s.steps, s.sure) = (ctx.folder.clone(), false, 0, true);
    }
    let env = Env { port: ctx.port, columns: ctx.columns, state: state.clone(), sink: None, file: None, turned: None, input: None, errors: Errors::Screen, others: Vec::new(), into: None, elsewhere: false, apart: false, talks: false, asked: false, depth: 0, guard: ctx.guard };
    let list = load(&env, &file).await?.0;
    state.borrow_mut().tells = Some(path::name(&file).into());
    run(env, list.it.clone()).await;
    Ok(())
}

impl State {
    /// That file has ended, or was stopped: from now on there is somebody again.
    pub fn started(&mut self) {
        (self.sure, self.tells, self.fails) = (false, None, false);
    }
}

/// Bytes that may wait for whoever asked from elsewhere.
const MOST_HEARD: usize = 32 << 10;
/// Lines of it on the screen.
const MOST_SHOWN: usize = 200;

/// A line from elsewhere: it changes nothing for the prompt, asks nobody, and its words go back as text. The screen shows them, too.
pub async fn elsewhere(ctx: Ctx, state: Rc<RefCell<State>>, line: String) -> Res<()> {
    let list = Rc::new(syntax::parse(&line, true)?);
    let state = Rc::new(RefCell::new(State { folder: ctx.folder.clone(), sure: true, fatal: false, steps: 0, status: 0, locals: Vec::new(), turned: None, ..state.borrow().copy()? }));
    let env = Env { port: ctx.port.clone(), columns: ctx.columns, state: state.clone(), sink: None, file: None, turned: None, input: None, errors: Errors::Elsewhere, others: Vec::new(), into: None, elsewhere: true, apart: true, talks: false, asked: false, depth: 0, guard: ctx.guard.clone() };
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

/// What a line said whose words went to nobody else.
pub struct Seen {
    pub said: String,
    /// Lines in all, also those that are cut off.
    pub rows: usize,
    pub cut: bool,
    /// It came to its end.
    pub is_whole: bool,
}

/// What a line says that only looks, for somebody who isn't here: it has nothing of the prompt, and ends after `most` bytes or at this time. Whatever the line is,
/// nothing changes by it.
pub async fn seen(ctx: &Ctx, line: &str, settings: &'static [&'static str], most: usize, until: u64) -> Res<Seen> {
    let list = Rc::new(syntax::parse(line, true)?);
    let state = Rc::new(RefCell::new(State { folder: ctx.folder.clone(), sure: true, settings, ..State::new() }));
    let guard = Rc::new(Guard::looks());
    let env = Env { port: ctx.port.clone(), columns: 80, state, sink: None, file: None, turned: None, input: None, errors: Errors::Out, others: Vec::new(), into: None, elsewhere: false, apart: true, talks: false, asked: false, depth: 0, guard: Some(guard.clone()) };
    let mut running = Running::new(env.with_input(Some(Fixed::of(core::iter::empty()))), |env| run(env, list));
    let (mut all, mut is_whole, mut rows) = (Vec::new(), false, 0);
    let behind = ctx.port.borrow().follow.len();
    loop {
        let mut next = running.next();
        let is_over = || { let port = ctx.port.borrow(); port.now >= until || port.escape == Some(true) };
        let some = poll_fn(|cx| if is_over() { Poll::Ready(None) } else { next.as_mut().poll(cx).map(Some) }).await;
        match some {
            None => break,
            Some(batch) => match batch? {
                None => {
                    is_whole = true;
                    break;
                }
                // What is too much is still counted.
                Some(batch) => {
                    let bytes = batch.bytes();
                    rows += bytes.iter().filter(|b| **b == b'\n').count();
                    let room = (most + 1).saturating_sub(all.len());
                    all.extend(bytes.into_iter().take(room));
                }
            },
        }
    }
    // `open` leaves a line to be run after this one.
    let leaves = {
        let follow = &mut ctx.port.borrow_mut().follow;
        let leaves = follow.len() > behind;
        follow.truncate(behind);
        leaves
    };
    if leaves || guard.broke.get() {
        return Err(crate::guard::LOOKS.into());
    }
    if streams::is_binary(&all) {
        return Ok(Seen { said: "(that isn't text)".into(), rows: 0, cut: false, is_whole });
    }
    let mut said = text::decode(&all);
    let cut = all.len() > most;
    if cut {
        said.truncate(said.floor_char_boundary(most));
        // No half names.
        said.truncate(said.rfind('\n').map_or(said.len(), |at| at + 1));
    }
    Ok(Seen { said, rows, cut, is_whole })
}

impl Env {
    pub fn now(&self) -> u64 {
        self.port.borrow().now
    }

    pub fn ctx(&self) -> Ctx {
        let s = self.state.borrow();
        Ctx { port: self.port.clone(), folder: s.folder.clone(), columns: self.columns, screen: false, shown: false, before: false, elsewhere: self.elsewhere, sure: s.sure, guard: self.guard.clone(), moved: Rc::default(), copies: None, inner: None }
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

    /// What a number stands for from now on.
    fn open(&mut self, n: u8, open: Option<Open>) {
        self.others.retain(|o| o.0 != n);
        self.others.extend(open.map(|o| (n, o)));
    }

    /// Goes where the last `exec` led.
    fn follow(&mut self) {
        let Some(new) = self.state.borrow().turned.clone() else { return };
        if self.turned.as_ref().is_none_or(|old| !Rc::ptr_eq(old, &new)) {
            (self.sink, self.file, self.input, self.errors) = (new.sink.clone(), new.file.clone(), new.input.clone(), new.errors.clone());
            self.others = new.others.clone();
            self.turned = Some(new);
        }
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
        let place = {
            let s = self.state.borrow();
            s.tells.as_ref().filter(|_| !why.is_empty()).map(|file| format!("{file}, line {}: ", s.line))
        };
        self.complain(place.unwrap_or_default() + &why).await;
    }

    /// Among the errors, but none.
    pub async fn complain(&self, why: String) {
        // `grep -s`: only the code says it.
        if why.is_empty() {
            return;
        }
        self.complain_all(vec![why]).await;
    }

    /// The same for several lines.
    pub async fn complain_all(&self, lines: Vec<String>) {
        let ctx = self.ctx();
        let lines: Vec<Line> = lines.into_iter().map(|line| text::clean(text::line(Ink::Normal, text::short(line, LONGEST_ERROR)))).collect();
        let rows = |lines: Vec<Line>| Fixed::of(lines.into_iter().map(|line| Thing::Row(line, None)));
        match (&self.errors, &self.sink) {
            (Errors::Null, _) => (),
            (Errors::File(path), _) => {
                let reads = take(&mut self.port.borrow_mut().reads);
                let done = streams::store(&ctx, rows(lines.clone()), path, true).await;
                self.port.borrow_mut().reads = reads;
                // Better there than nowhere.
                if done.is_err() {
                    ctx.out(Out::Lines(lines));
                }
            }
            (Errors::Pipe(pipe), _) | (Errors::Out, Some(pipe)) => pump(pipe, rows(lines)).await.unwrap_or(()),
            (Errors::Elsewhere, _) => {
                poll_fn(|_| if self.port.borrow().heard.errors.len() < MOST_HEARD { Poll::Ready(()) } else { Poll::Pending }).await;
                lines.iter().for_each(|line| self.port.borrow_mut().heard.errors.extend((text::flat(line) + "\n").bytes()));
                ctx.out(Out::Lines(lines));
            }
            _ => {
                let mut port = self.port.borrow_mut();
                (port.complained, port.complaint) = (true, lines.last().map(text::flat));
                drop(port);
                ctx.out(Out::Lines(lines));
            }
        }
    }

    /// Whether input, output and errors of a command here are those of whoever sits there. `fed`: something comes through a pipe.
    pub fn people(&self, fed: bool) -> [bool; 3] {
        let (input, out) = (!fed && self.input.is_none() && !self.elsewhere, self.sink.is_none() && self.file.is_none() && !self.elsewhere);
        [input, out, match self.errors {
            Errors::Screen => !self.elsewhere,
            Errors::Out => out,
            _ => false,
        }]
    }

    /// Whether somebody is there who can be asked.
    pub fn has_person(&self) -> bool {
        !self.elsewhere && !self.state.borrow().sure
    }

    /// The end of a pipe that isn't a file.
    pub async fn deliver(&self, input: Input, nothing: &str) -> Res<()> {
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
    env: Env,
    going: Option<Going>,
    pipe: Pipe,
    end: Rc<Cell<Flow>>,
    /// It wanted to wait when it gave its last batch: whoever takes that and asks again at once must not make it go on in the same turn.
    waits: bool,
    /// Where it goes if nobody has asked for anything before it is dropped.
    late: Option<Late>,
    /// It was too much for the stack, and only says so.
    ends: bool,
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
async fn catch_up(port: &RefCell<Port>, late: &Late) {
    loop {
        let Some((mut going, pipe)) = late.borrow_mut().pop() else { return };
        // The stack may be too short for one of them here: it ends, too.
        let out = || take(&mut port.borrow_mut().stack.is_out);
        poll_fn(|cx| if going.as_mut().poll(cx).is_ready() || !pipe.borrow().is_empty() || out() { Poll::Ready(()) } else { Poll::Pending }).await;
    }
}

impl Running {
    /// `make` gets the environment whose words come out here.
    fn new(env: Env, make: impl FnOnce(Env) -> Going) -> Self {
        Self::to(env, None, make)
    }

    /// `file`: what comes out is stored there.
    fn to(mut env: Env, file: Option<&str>, make: impl FnOnce(Env) -> Going) -> Self {
        let pipe = Pipe::default();
        env.into = file.map(|f| (env.ctx().whole(f), pipe.clone())).or(env.into);
        let env = Env { sink: Some(pipe.clone()), file: None, talks: false, ..env };
        Self { env: env.clone(), going: Some(make(env)), pipe, end: Rc::new(Cell::new(Flow::Next)), waits: false, late: None, ends: false }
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
            let port = self.env.port.clone();
            // What `( )` and the like have changed goes with them. Others leave it to whoever is around them.
            let is_short = self.env.apart && !self.ends && port.borrow().stack.is_short();
            if let Some(going) = self.going.as_mut().filter(|_| !is_short)
                && let Poll::Ready(flow) = going.as_mut().poll(cx)
            {
                self.end.set(flow);
                self.going = None;
            }
            if is_short || self.env.apart && !self.ends && core::mem::take(&mut port.borrow_mut().stack.is_out) {
                self.ends = true;
                let env = self.env.clone();
                self.going = Some(Box::pin(async move {
                    env.report(TOO_DEEP.into()).await;
                    Flow::Exit
                }));
                return Poll::Pending;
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

/// A reader that somebody has taken out: it goes back also if nobody waits for it any more.
struct Taken<'a>(&'a Source, Option<Reader>);

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        *self.0.borrow_mut() = self.1.take();
    }
}

async fn read_line(source: &Source) -> Res<Option<Thing>> {
    let mut taken = Taken(source, source.borrow_mut().take());
    let Some(reader) = &mut taken.1 else { return Ok(None) };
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
    // `$?` stays what it was for all that stands behind it: `a=$(false) b=$?`.
    env.state.borrow_mut().inner = Some(state.borrow().status);
    Ok(text::decode(&bytes).trim_end_matches('\n').into())
}

#[inline(never)]
fn run(mut env: Env, list: Rc<List>) -> Going {
    let port = env.port.clone();
    let mut begun = false;
    let mut going = Box::pin(async move {
        env.depth += 1;
        if env.depth > DEEPEST || env.port.borrow().stack.is_short() {
            env.report(TOO_DEEP.into()).await;
            return Flow::Exit;
        }
        for chain in list.iter() {
            env.step().await;
            // How all but the last one ends is looked at.
            let looked_at = |env: &Env, last: bool| Env { asked: env.asked || !last, ..env.clone() };
            env.follow();
            let mut flow = pipeline(&looked_at(&env, chain.rest.is_empty()), &chain.first).await;
            for (i, (and, next)) in chain.rest.iter().enumerate() {
                if flow != Flow::Next {
                    break;
                }
                if (env.state.borrow().status == 0) == *and {
                    env.follow();
                    flow = pipeline(&looked_at(&env, i + 1 == chain.rest.len()), next).await;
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
    });
    Box::pin(poll_fn(move |cx| {
        // What reads a pipe may be further down now than when this began.
        if core::mem::replace(&mut begun, true) && port.borrow().stack.is_short() {
            port.borrow_mut().stack.is_out = true;
            return Poll::Pending;
        }
        going.as_mut().poll(cx)
    }))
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
    if p.not {
        let mut s = env.state.borrow_mut();
        s.status = (s.status == 0) as i32;
    }
    if flow != Flow::Next || asked || env.state.borrow().status == 0 {
        return flow;
    }
    let is_one = p.stages.last().is_some_and(|s| matches!(s.command, Command::Simple { .. } | Command::Sub(_) | Command::Math(_) | Command::Test(_)));
    if is_one && let Some(flow) = failed(env).await {
        return flow;
    }
    if env.state.borrow().fails { Flow::Exit } else { flow }
}

/// `trap '...' ERR`. It isn't there while it runs, and what fails counts afterwards as it did.
async fn failed(env: &Env) -> Option<Flow> {
    let (trap, status) = {
        let mut s = env.state.borrow_mut();
        if !s.locals.is_empty() && !s.inherits {
            return None;
        }
        (s.traps.as_mut()?.error.take()?, s.status)
    };
    let flow = run(env.clone(), trap.list.it.clone()).await;
    let mut s = env.state.borrow_mut();
    if let Some(traps) = &mut s.traps {
        traps.error.get_or_insert(trap);
    }
    if flow != Flow::Next {
        return Some(flow);
    }
    s.status = status;
    None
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
        catch_up(&env.port, &late).await;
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
        looks(env, &mut words)?;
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

/// For `awk`, which has a shell inside: what changes in there stays there.
fn runs(env: &Env) -> Runs {
    let env = env.clone();
    Rc::new(move |line, input, mouth| {
        let env = env.clone();
        Box::pin(async move {
            let (list, size) = sized(&env, &line, false)?;
            let inner = Env { asked: true, depth: env.depth + INSIDE, ..env.apart()? }.with_input(Some(input));
            let state = inner.state.clone();
            let _held = state.borrow().purse.take(size)?;
            let mut running = Running::new(inner, |env| run(env, Rc::new(list)));
            while let Some(batch) = running.next().await? {
                mouth.bytes(&batch.bytes()).await;
            }
            let code = state.borrow().status;
            Ok(code)
        })
    })
}

/// Of whoever may only look: with all values in it the command has to do so, too, and nobody's script gets in between. Its name may be another one then.
fn looks(env: &Env, words: &mut Vec<parse::Word>) -> Res<()> {
    let Some(guard) = env.guard.as_ref().filter(|g| g.only_looks()) else { return Ok(()) };
    // A test wants to see what the guard does by itself.
    let is_bare = env.port.borrow().trial == Some(false);
    if is_bare || crate::deed::looks_now(words, env.state.borrow().settings) {
        return Ok(());
    }
    guard.broke.set(true);
    Err(crate::guard::LOOKS.into())
}

/// One of the shell's own commands, and what it changed.
async fn stream(env: &Env, words: Vec<parse::Word>, input: Option<Input>, last: bool, shown: bool) -> Res<Input> {
    let inner = (words[0].text == "awk").then(|| Inner { runs: runs(env), exported: exported(env, true) });
    let ctx = env.ctx();
    let ctx = Ctx { screen: shown && !ctx.sure, shown, before: !last, inner, ..ctx };
    let old = table::old(&words);
    // It doesn't work any more, and this is how it does.
    let is_now = |new: &str| ctx.misused(format!("{}: that is now {new}", new.split(' ').next().unwrap_or_default()));
    if let Some((new, file)) = old.and_then(|new| Some((new, table::first_file(&words)?)))
        && ctx.look(&ctx.whole(&file)).await.is_ok_and(|f| f.is_none())
    {
        // With the files behind it that one would only be missing, and the rest be taken in another way than it was meant.
        return is_now(new);
    }
    let result = commands::stage(&ctx, words, input, last).await.or_else(|why| match old {
        Some(new) => is_now(new),
        None => Err(why),
    });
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
    /// The lines are those that the environment has, not those of the pipe.
    own: bool,
}

/// Names that aren't files: 0, 1 and 2 as they are, and whoever sits there.
fn device(name: &str) -> Option<u8> {
    Some(match name.strip_prefix("/dev/")? {
        "stdin" | "fd/0" => 0,
        "stdout" | "fd/1" => 1,
        "stderr" | "fd/2" => 2,
        "tty" | "console" => 3,
        _ => return None,
    })
}

async fn ways(env: &mut Env, all: &[Redirect]) -> Res<Ways> {
    let mut ways = Ways::default();
    // `2>&1` from outside means what was there, not the file that this one writes.
    if matches!(env.errors, Errors::Out) && !all.is_empty() {
        errors_to_out(env, &ways);
    }
    for r in all {
        match r {
            Redirect::In(word) => {
                let name = one(env, word).await?;
                let ctx = env.ctx();
                match device(&name) {
                    Some(3) => {
                        env.input = None;
                        ways.input = Some(Box::new(Person(ctx)));
                    }
                    Some(_) => (),
                    None => ways.input = Some(Files::of(&ctx, vec![ctx.find(&ctx.whole(&name)).await?])?),
                }
            }
            Redirect::Here(word) => {
                let text = one(env, word).await?;
                let held = env.state.borrow().purse.take(text.len())?;
                ways.input = Some(Box::new(Holds(tools::raw(text), held)));
            }
            Redirect::Out(word, append) => {
                let name = one(env, word).await?;
                out_to(env, &mut ways, name, *append).await?;
            }
            Redirect::Error(word, append) => {
                let name = one(env, word).await?;
                match device(&name) {
                    Some(1) => errors_to_out(env, &ways),
                    Some(3) => env.errors = if env.elsewhere { Errors::Elsewhere } else { Errors::Screen },
                    Some(_) => (),
                    None if name == NULL => env.errors = Errors::Null,
                    None => {
                        let whole = env.ctx().whole(&name);
                        if !append {
                            store(env, Fixed::of([]), &whole, false).await?;
                        }
                        env.errors = Errors::File(whole);
                    }
                }
            }
            Redirect::Both(word, append) => {
                let name = one(env, word).await?;
                out_to(env, &mut ways, name, *append).await?;
                errors_to_out(env, &ways);
            }
            Redirect::NoErrors => env.errors = Errors::Null,
            Redirect::NoOut => ways.out = Some((NULL.into(), false)),
            Redirect::ErrorToOut => errors_to_out(env, &ways),
            Redirect::OutToError => out_to_errors(env, &mut ways),
            Redirect::Same => (),
            Redirect::On(n, what) => {
                let mut there = env.clone();
                let all = Box::pin(self::ways(&mut there, core::slice::from_ref(&**what))).await?;
                let open = if matches!(**what, Redirect::Out(..)) {
                    let file = all.out.map(|o| o.0);
                    if let Some(Redirect::Out(_, append)) = file.as_ref().map(|_| &**what) {
                        store(env, Fixed::of([]), file.as_deref().unwrap_or(NULL), *append).await?;
                    }
                    let file = file.map(|f| env.ctx().whole(&f));
                    Open::Words(there.sink.filter(|_| file.is_none()), file)
                } else {
                    Open::Lines(there.with_input(all.input).input)
                };
                env.open(*n, Some(open));
            }
            Redirect::Copy(n, from) => copied(env, &mut ways, *n, *from).await?,
            Redirect::Close(n) => env.open(*n, None),
        }
    }
    if ways.out.is_none() {
        ways.out = env.file.clone().map(|f| (f, true));
    }
    let ctx = env.ctx();
    let same = |a: &str, b: &str| path::same(&ctx.whole(a), b);
    if let Some((file, pipe)) = &env.into {
        if ways.out.as_ref().is_some_and(|o| o.1 && same(&o.0, file)) {
            (env.sink, env.file, ways.out) = (Some(pipe.clone()), None, None);
        }
        if matches!(&env.errors, Errors::File(f) if path::same(f, file)) {
            env.errors = Errors::Pipe(pipe.clone());
        }
    }
    if let (Errors::File(f), Some((file, _))) = (&env.errors, &ways.out) && same(file, f) {
        env.errors = Errors::Out;
    }
    Ok(ways)
}

/// `3>&1`, `>&3`, `<&3` and the like.
async fn copied(env: &mut Env, ways: &mut Ways, n: u8, from: u8) -> Res<()> {
    if let Some(input) = ways.input.take_if(|_| from == 0) {
        (*env, ways.own) = (env.with_input(Some(input)), true);
    }
    if let Some((file, append)) = ways.out.as_mut().filter(|o| from == 1 && !o.1) {
        // Both write behind what is there from now on.
        store(env, Fixed::of([]), file, false).await?;
        *append = true;
    }
    let words = || match &ways.out {
        Some((file, _)) => Open::Words(None, Some(env.ctx().whole(file))),
        None => Open::Words(env.sink.clone(), env.file.clone()),
    };
    let open = match (from, &env.errors) {
        (0, _) => Open::Lines(env.input.clone()),
        (1, _) | (2, Errors::Out) => words(),
        (2, errors) => Open::Errors(errors.clone()),
        _ => env.others.iter().find(|o| o.0 == from).map(|o| o.1.clone()).ok_or_else(|| format!("{from} isn't open. exec {from}> file opens it"))?,
    };
    match (n, open) {
        (0, Open::Lines(source)) => (env.input, ways.input, ways.own) = (source, None, true),
        (0, _) => return Err(format!("{from} is there to write, not to read")),
        (1 | 2, Open::Lines(_)) => return Err(format!("{from} is there to read, not to write")),
        (1, Open::Words(sink, file)) => (env.sink, env.file, ways.out) = (sink, None, file.map(|f| (f, true))),
        (1, Open::Errors(errors)) => {
            let errors = core::mem::replace(&mut env.errors, errors);
            out_to_errors(env, ways);
            env.errors = errors;
        }
        (2, Open::Errors(errors)) => env.errors = errors,
        (2, Open::Words(sink, file)) => {
            env.errors = match (sink, file) {
                (_, Some(file)) if file == NULL => Errors::Null,
                (_, Some(file)) => Errors::File(file),
                (Some(pipe), _) => Errors::Pipe(pipe),
                _ if env.elsewhere => Errors::Elsewhere,
                _ => Errors::Screen,
            }
        }
        (n, open) => env.open(n, Some(open)),
    }
    Ok(())
}

async fn out_to(env: &mut Env, ways: &mut Ways, name: String, append: bool) -> Res<()> {
    match device(&name) {
        Some(2) => out_to_errors(env, ways),
        Some(3) => (env.sink, env.file, ways.out) = (None, None, None),
        Some(_) => (),
        None => {
            // Two files get something: the last one all, the others are only made.
            if let Some((old, append)) = ways.out.replace((name, append)) {
                store(env, Fixed::of([]), &old, append).await?;
                if matches!(env.errors, Errors::Out) {
                    env.errors = Errors::File(old);
                }
            }
        }
    }
    Ok(())
}

fn out_to_errors(env: &mut Env, ways: &mut Ways) {
    match env.errors.clone() {
        Errors::Screen | Errors::Elsewhere => (env.sink, env.file, ways.out) = (None, None, None),
        Errors::Null => ways.out = Some((NULL.into(), false)),
        Errors::File(name) => ways.out = Some((name, true)),
        Errors::Pipe(pipe) => (env.sink, env.file, ways.out) = (Some(pipe), None, None),
        Errors::Out => (),
    }
}

/// `2>&1`: where the words go now, whatever comes behind it.
fn errors_to_out(env: &mut Env, ways: &Ways) {
    env.errors = match (&ways.out, &env.sink, &env.file) {
        (Some((file, _)), ..) if file == NULL => Errors::Null,
        (Some(_), ..) => Errors::Out,
        (None, Some(pipe), _) => Errors::Pipe(pipe.clone()),
        (None, None, Some(file)) if file == NULL => Errors::Null,
        (None, None, Some(file)) => Errors::File(file.clone()),
        // What comes back from elsewhere knows the difference between both.
        _ => Errors::Out,
    };
}

/// `< /dev/tty`: what somebody types, although something else comes through the pipe.
struct Person(Ctx);

impl Stream for Person {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let line = self.0.ask_line().await;
            Ok(Some(Batch::Things(vec![Thing::Row(text::line(Ink::Normal, line), None)])))
        })
    }
}

async fn store(env: &Env, input: Input, file: &str, append: bool) -> Res<()> {
    streams::store(&env.ctx(), input, file, append).await
}

/// The last stage, up to its end. It runs here, so that `ls | while read x; do ... done` can count.
fn close<'a>(env: &'a Env, stage: Rc<Stage>, input: Option<Input>) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    Box::pin(async move {
        let mut env = env.clone();
        env.state.borrow_mut().line = stage.line;
        let mut input = input;
        if input.is_some() && stage.redirects.iter().any(|r| matches!(r, Redirect::Copy(_, 0))) {
            env = env.with_input(input.take());
        }
        // What an error says goes where this stage has it.
        let mut out = None;
        let mut ends = false;
        let result = match ways(&mut env, &stage.redirects).await {
            Ok(ways) => {
                out = ways.out.clone().filter(|_| matches!(env.errors, Errors::Out));
                with_ways(&env, stage, input, ways).await
            }
            Err(why) => {
                // All that follows would go to the wrong place.
                ends = matches!(&stage.command, Command::Simple { words, .. } if matches!(&words[..], [w] if bare(w) == Some("exec")));
                Err(why)
            }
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
        Ok(if ends { Flow::Exit } else { Flow::Next })
    })
}

fn with_ways<'a>(env: &'a Env, stage: Rc<Stage>, input: Option<Input>, ways: Ways) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    Box::pin(async move {
        let input = ways.input.or(input.filter(|_| !ways.own));
        if let Command::Simple { .. } = &stage.command {
            return simple(env, &stage, input, ways.out).await;
        }
        // An `exec` in there leads elsewhere only as long as it is all led somewhere.
        let before = (input.is_some() || !stage.redirects.is_empty()).then(|| env.state.borrow().turned.clone());
        let env = env.with_input(input);
        let state = env.state.clone();
        let result = match ways.out {
            None => Ok(compound(env, stage).await),
            Some((file, append)) => {
                let running = Running::to(env.clone(), Some(&file), |env| compound(env, stage));
                let end = running.end.clone();
                store(&env, Box::new(running), &file, append).await.map(|()| end.get())
            }
        };
        if let Some(before) = before {
            state.borrow_mut().turned = before;
        }
        result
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

#[inline(never)]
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
            if let Some(list) = or_else {
                return Ok(run(env.clone(), list.clone()).await);
            }
            env.status(0);
        }
        Command::For { name, words: all, body } => {
            let all = match all {
                Some(all) => {
                    let (all, _held) = words(env, all, |_| false).await?;
                    Args::new(&env.state.borrow().purse, all.into_iter().map(|w| w.text).collect())?
                }
                None => env.state.borrow().args.clone(),
            };
            // The first turn still sees what was before.
            if all.list().is_empty() {
                env.status(0);
            }
            for value in all.list() {
                assign(env, name, value.clone()).await?;
                if let Some(flow) = turn(run(env.clone(), body.clone()).await) {
                    return Ok(flow);
                }
            }
        }
        Command::Count { parts: [start, when, step], body } => {
            let work = async |word: &syntax::Word| -> Res<bool> {
                let text = one(env, word).await?;
                // Nothing is a yes.
                Ok(text.trim().is_empty() || expand::math(env, &text).await? != 0)
            };
            work(start).await?;
            let mut any = false;
            loop {
                env.step().await;
                if !work(when).await? {
                    break;
                }
                any = true;
                if let Some(flow) = turn(run(env.clone(), body.clone()).await) {
                    return Ok(flow);
                }
                work(step).await?;
            }
            if !any {
                env.status(0);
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
            let (mut goes_on, mut any) = (false, false);
            for (patterns, list, after) in arms {
                for p in patterns {
                    goes_on = goes_on || matches(&letters(env, p).await?, &text, false);
                }
                if !goes_on {
                    continue;
                }
                // The last one that ran counts, and one without commands is well.
                any = !list.is_empty();
                let flow = run(env.clone(), list.clone()).await;
                if flow != Flow::Next {
                    return Ok(flow);
                }
                if *after == After::End {
                    break;
                }
                goes_on = *after == After::Through;
            }
            if !any {
                env.status(0);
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
            s.aliases.remove(name);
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
        is_true(env, &words.iter().map(String::as_str).collect::<Vec<_>>()).await
    })
}

/// Of the shell itself it has one question: whether there is such a value.
async fn is_true(env: &Env, words: &[&str]) -> Res<bool> {
    match words {
        ["-v", name] => Ok(expand::find(env, name).await.is_some()),
        _ => tools::test(&env.ctx(), words).await,
    }
}

/// `name = value`: Flyback's way to change a setting or a value of a guest.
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
    env.state.borrow_mut().inner = None;
    let (words, _held) = words(env, all, commands::finds_files).await?;
    let Some(first) = words.first().map(|w| w.text.clone()) else {
        for a in assigns {
            let (name, value) = (&a.name, expand::given(env, a).await?);
            if env.state.borrow().traced {
                env.complain(format!("+ {name}={}", parse::quote(&value, false))).await;
            }
            assign(env, name, value).await?;
        }
        if let Some((file, append)) = out {
            store(env, Fixed::of([]), &file, append).await?;
        }
        // Not before: the values may ask how the command before it went.
        let status = env.state.borrow_mut().inner.take().unwrap_or(0);
        env.status(status);
        return Ok(Flow::Next);
    };
    if words.len() == 1 && first == "exec" && !env.state.borrow().functions.contains_key("exec") {
        let file = out.as_ref().map(|o| o.0.clone());
        if let Some((file, append)) = out {
            store(env, Fixed::of([]), &file, append).await?;
        }
        if !stage.redirects.is_empty() {
            let env = env.with_input(input);
            let turned = Turned { sink: env.sink.filter(|_| file.is_none()), file, input: env.input, errors: env.errors, others: env.others };
            env.state.borrow_mut().turned = Some(Rc::new(turned));
        }
        env.status(0);
        return Ok(Flow::Next);
    }
    let last = words.last().map(|w| w.text.clone()).unwrap_or_default();
    let mut given = Vec::new();
    for a in assigns {
        given.push((a.name.clone(), expand::given(env, a).await?));
    }
    let result = only_here(env, given, boxed(env, &first, words, input, out)).await;
    env.state.borrow_mut().last = last;
    result
}

/// Runs a command that has these values, and nobody afterwards.
async fn only_here(env: &Env, given: Vec<(String, String)>, going: impl Future<Output = Res<Flow>>) -> Res<Flow> {
    let (mut before, mut exported, mut result) = (Vec::new(), Vec::new(), Ok(Flow::Next));
    for (name, value) in given {
        let mut s = env.state.borrow_mut();
        match s.change(&name, value) {
            Ok(old) => before.push((name.clone(), old)),
            Err(why) => {
                result = Err(why);
                break;
            }
        }
        if s.exported.insert(name.clone()) {
            exported.push(name);
        }
    }
    if result.is_ok() {
        result = going.await;
    }
    let mut s = env.state.borrow_mut();
    for name in &exported {
        s.exported.remove(name);
    }
    s.restore(before);
    result
}

/// It is made here, so that nobody who only waits for it has the room for that on the stack.
#[inline(never)]
fn boxed<'a>(env: &'a Env, first: &'a str, words: Vec<parse::Word>, input: Option<Input>, out: Option<(String, bool)>) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    Box::pin(command(env, first, words, input, out))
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
        if words.len() > 2 && words[0].text == "command" && words[1].text == "-p" {
            words.remove(1);
        }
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
    // What only a wrong word can be the reason for.
    const MISUSED: [&str; 3] = ["Use: ", " isn't a number", " isn't like "];
    env.port.borrow_mut().failure.get_or_insert(if MISUSED.iter().any(|m| why.contains(m)) { 2 } else { known.trouble() });
    // Also by the one before it in the pipe. An address like gopher://x begins with no command.
    let is_named = why.split_once(": ").is_some_and(|(first, _)| first == name || table::find(first).is_some());
    if is_named || why.is_empty() { why } else { format!("{name}: {why}") }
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
    looks(env, &mut words)?;
    // After a yes such a command keeps its own lists as it likes.
    let free = (out.is_none() && env.guard.as_ref().is_some_and(|g| g.is_sure()) && crate::deed::has_own(&words[0].text)).then(|| Env { guard: None, ..env.clone() });
    let env = free.as_ref().unwrap_or(env);
    env.guard.iter().for_each(|g| g.next());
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
    if words.len() == 1 && (matches!(first, "rmdir" | "realpath" | "readlink" | "type" | "which") || first == "unalias" && flags.is_empty()) {
        return Err(format!("{first}: which name? {}", table::how_to(first)));
    }
    if first == "sh" {
        // Any text is a script then, whatever its name is.
        let read = |text: &str| sized(env, text, false).and_then(|(list, size)| Ok(Kept::new(Rc::new(list), purse.take(size)?)));
        words.remove(0);
        let how: table::Flags = flags.iter().filter(|f| f.0 != 'c').cloned().collect();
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
                return through(env.clone(), out, |env| script(env, first.into(), body, args, how)).await;
            }
        };
        let args = Args::new(&purse, words.iter().skip(1).map(|w| w.text.clone()).collect())?;
        return through(env.with_input(input), out, |env| script(env, name, body, args, how)).await;
    }
    if matches!(first, "eval" | ".") {
        let mut before = None;
        let list = if first == "eval" {
            let mut text = args(&words);
            if text.first().is_some_and(|t| t == "--") {
                text.remove(0);
            }
            let (list, size) = sized(env, &text.join(" "), true)?;
            Kept::new(Rc::new(list), purse.take(size)?)
        } else {
            let name = &words.get(1).ok_or_else(|| format!(".: which file? {}", table::how_to(".")))?.text;
            let file = Box::pin(text_file(env, name)).await.ok_or_else(|| says(&env.ctx().whole(name), &Fault::NotFound))?;
            let list = load(env, &file).await?.0;
            before = env.state.borrow_mut().tells.as_mut().map(|t| core::mem::replace(t, path::name(&file).into()));
            list
        };
        if list.it.is_empty() {
            env.status(0);
        }
        let ends = first == ".";
        let going = |env: Env| -> Going {
            Box::pin(async move {
                let state = env.state.clone();
                let flow = run(env, list.it.clone()).await;
                if before.is_some() {
                    state.borrow_mut().tells = before;
                }
                if ends && flow == Flow::Return { Flow::Next } else { flow }
            })
        };
        return through(env.with_input(input), out, going).await;
    }
    if first == "time" && words.len() > 1 {
        let start = env.port.borrow().now;
        words.remove(0);
        let name = words[0].text.clone();
        let flow = boxed(env, &name, words, input, out).await?;
        let time = env.port.borrow().now - start;
        env.complain(format!("{}.{:02} seconds", time / 1_000_000, time / 10_000 % 100)).await;
        return Ok(flow);
    }
    if first == "watch" {
        if out.is_some() || env.sink.is_some() || env.file.is_some() || env.state.borrow().sure {
            return Err("watch: only somebody in front of a screen can use it".into());
        }
        Box::pin(watch(env, flags, &args(&words).join(" "))).await?;
        env.status(0);
        return Ok(Flow::Next);
    }
    if first == "env" {
        words.remove(0);
        let split = |w: &parse::Word| w.text.split_once('=').filter(|(n, _)| syntax::is_name(n)).map(|(n, v)| (n.into(), v.into()));
        let mut given: Vec<(String, String)> = Vec::new();
        while let Some(one) = words.first().and_then(split) {
            words.remove(0);
            given.push(one);
        }
        // Only for what it starts.
        let old = env.state.borrow().exported.clone();
        {
            let mut s = env.state.borrow_mut();
            for (option, name) in flags {
                match option {
                    'i' => s.exported.clear(),
                    _ => _ = s.exported.remove(name),
                }
            }
        }
        let going = async {
            if words.is_empty() {
                let bare = flags.iter().any(|f| f.0 == 'i');
                return say(env, exported(env, !bare), out).await;
            }
            // A command, a script or an app: functions and aliases are nobody else's.
            words.insert(0, parse::Word { text: "command".into(), quoted: false });
            boxed(env, "command", words, input, out).await
        };
        let result = only_here(env, given, Box::pin(going)).await;
        env.state.borrow_mut().exported = old;
        return result;
    }
    let runs = first == "xargs" || first == "find" && words.iter().any(|w| !w.quoted && RUNS.contains(&w.text.as_str()));
    if runs {
        let own = env.with_input(input);
        let words = Rc::new(words);
        let flags = flags.to_vec();
        return through(own, out, |env| Box::pin(for_each(env, words, flags))).await;
    }
    if let Some((said, status)) = Box::pin(tells(env, first, flags, &words, out.is_none() && env.sink.is_none())).await? {
        say(env, said, out).await?;
        env.status(status);
        return Ok(Flow::Next);
    }
    if first == "cd" && let [_, word] = &mut words[..] && word.text == "-" && !word.quoted {
        let old = env.state.borrow().vars.get("OLDPWD").map(|v| v.it.clone()).ok_or("cd: there is no folder from before")?;
        say(env, vec![old.clone()], out.take()).await?;
        *word = parse::Word { text: old, quoted: true };
    }
    // What only this `read` has it may take as a whole.
    let own = input.is_some();
    let (env, input) = if first == "read" { (&env.with_input(input), None) } else { (env, input) };
    if first == "read" {
        Box::pin(read(env, flags, &words[1..], own)).await?;
        return Ok(Flow::Next);
    }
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
                let going = |env: Env| script(env, file, None, args, Vec::new());
                return through(env.with_input(input), out, going).await;
            }
            Some(Place::Tool(file)) => return tool(env, file, words, input, out).await,
            Some(Place::App(file)) if words.len() > 1 && Box::pin(crate::links::takes_words(&env.ctx(), &file)).await => {
                let line = [("command", false), ("run", false), (&file, true)].map(|(text, quoted)| parse::Word { text: text.into(), quoted });
                // What begins with a stroke is no option of `run`.
                let rest = words.split_off(1).into_iter().map(|w| parse::Word { quoted: true, ..w });
                return boxed(env, "command", line.into_iter().chain(rest).collect(), input, out).await;
            }
            Some(Place::App(_)) if words.len() > 1 => {
                env.port.borrow_mut().failure = Some(2);
                return Err(format!("{first}: is an app and takes no words. Use: {first}"));
            }
            Some(Place::App(file)) => {
                // The command, whatever functions there are.
                let line = [("command", false), ("run", false), (&file, true)].map(|(text, quoted)| parse::Word { text: text.into(), quoted });
                return boxed(env, "command", line.into(), input, out).await;
            }
            None => (),
        }
    }
    if first == "run"
        && let Some(name) = words.get(1)
        && let Some(place) = Box::pin(script_file(env, &name.text)).await?
    {
        let file = match place {
            Place::Tool(file) => return tool(env, file, words.split_off(1), input, out).await,
            Place::Script(file) | Place::App(file) => file,
        };
        let args = Args::new(&purse, args(&words[1..]))?;
        return through(env.with_input(input), out, |env| script(env, file, None, args, Vec::new())).await;
    }
    // Nobody here has this name: what another system calls it. One that is there in the folder is meant itself.
    if !is_known
        && (words.len() > 1 || env.ctx().look(&env.ctx().whole(first)).await.ok().flatten().is_none())
        && table::resolve(&mut words, true).is_some()
    {
        let name = words[0].text.clone();
        return boxed(env, &name, words, input, out).await;
    }
    let nothing = match first {
        "grep" => "nothing found",
        "ls" => "empty",
        _ => "",
    };
    env.port.borrow_mut().code = None;
    let input = input.or_else(|| shared(env, first));
    let shown = out.is_none() && env.sink.is_none();
    let known = table::find(first);
    let said = Box::pin(stream(env, words, input, true, shown)).await?;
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

/// A program for this processor, with these words. No `async`: whoever calls it, commands in commands in commands, would need its room, too.
#[inline(never)]
fn tool<'a>(env: &'a Env, file: String, words: Vec<parse::Word>, input: Option<Input>, out: Option<(String, bool)>) -> Pin<Box<dyn Future<Output = Res<Flow>> + 'a>> {
    let words: Vec<String> = words.into_iter().map(|w| w.text).collect();
    let input = input.or_else(|| env.input.clone().map(|source| Box::new(Shared(source)) as Input));
    let going = |env: Env| -> Going {
        Box::pin(async move {
            let values = exported(&env, true);
            match program::run(&env, file, words, values, input).await {
                Ok(code) => env.status(code),
                Err(why) => {
                    env.port.borrow_mut().failure.get_or_insert(126);
                    env.report(why).await;
                }
            }
            Flow::Next
        })
    };
    Box::pin(through(env.clone(), out, going))
}

/// Lines of the shell itself.
async fn say(env: &Env, lines: Vec<String>, out: Option<(String, bool)>) -> Res<Flow> {
    let said = commands::say_all(lines);
    match out {
        Some((file, append)) => store(env, said, &file, append).await?,
        None => env.deliver(said, "").await?,
    }
    env.status(0);
    Ok(Flow::Next)
}

/// What scripts get, as `name=value`. `all`: also what everybody has.
fn exported(env: &Env, all: bool) -> Vec<String> {
    let s = env.state.borrow();
    let mut lines: BTreeMap<&str, &str> = BTreeMap::new();
    if all {
        lines.extend(expand::FIXED.iter().copied().filter(|f| f.0 != "PPID"));
        lines.insert("PWD", &s.folder);
    }
    lines.extend(s.exported.iter().filter_map(|n| Some((n.as_str(), s.vars.get(n)?.it.as_str()))));
    lines.into_iter().map(|(name, value)| format!("{name}={value}")).collect()
}

/// What can't be read as a script ends with 2, as elsewhere.
fn sized(env: &Env, text: &str, typed: bool) -> Res<(List, usize)> {
    syntax::sized(text, typed).inspect_err(|_| env.port.borrow_mut().failure = Some(2))
}

/// Runs a line again and again, and shows what it says on the whole screen.
async fn watch(env: &Env, flags: &[(char, String)], line: &str) -> Res<()> {
    let every = flags.iter().rfind(|f| f.0 == 'n').map_or("2", |f| &f.1);
    let us = every.parse::<f64>().ok().filter(|n| (0.0..=86_400.0).contains(n)).ok_or_else(|| format!("watch: {every} isn't a number of seconds"))?.max(0.1) * 1e6;
    if line.is_empty() {
        return Err(format!("watch: which command? {}", table::how_to("watch")));
    }
    let list = Rc::new(syntax::parse(line, true)?);
    // What goes wrong is among the rest.
    let inner = Env { errors: Errors::Out, ..env.clone() };
    let ctx = env.ctx();
    let is_over = || less::with(&ctx, |p| p.is_over());
    less::open(&ctx, less::Pager::new(line.into(), less::How::default()));
    let mut before = None;
    loop {
        let start = env.port.borrow().now;
        let said = {
            let mut going = core::pin::pin!(capture(&inner, list.clone()));
            poll_fn(|c| if is_over() { Poll::Ready(None) } else { going.as_mut().poll(c).map(Some) }).await
        };
        let Some(said) = said else { break };
        let said = said.unwrap_or_else(|why| why);
        if flags.iter().any(|f| f.0 == 'g') && before.as_ref().is_some_and(|b| *b != said) {
            break;
        }
        let (now, zone) = ctx.now(|w| (w.now(), w.zone())).await;
        let time = if now == 0 { String::new() } else { when::date("%T  ", now, zone)? };
        less::with(&ctx, |p| p.show(format!("{time}every {every}s: {line}"), &said));
        before = Some(said);
        poll_fn(|_| if is_over() || env.port.borrow().now >= start + us as u64 { Poll::Ready(()) } else { Poll::Pending }).await;
    }
    less::close(&ctx);
    Ok(())
}

/// Runs what has an environment of its own, into a file if there is one.
async fn through(env: Env, out: Option<(String, bool)>, make: impl FnOnce(Env) -> Going) -> Res<Flow> {
    let Some((file, append)) = out else { return Ok(make(env).await) };
    // An `exec` in there leads elsewhere only as long as it runs.
    let before = env.state.borrow().turned.clone();
    let running = Running::to(env.clone(), Some(&file), make);
    let end = running.end.clone();
    let result = store(&env, Box::new(running), &file, append).await;
    env.state.borrow_mut().turned = before;
    result.map(|()| end.get())
}

#[inline(never)]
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
    /// A program for this processor.
    Tool(String),
    App(String),
}

/// What a word means as a command: with a stroke in it the file itself, else what is in the folders of `$PATH`. The folder one is in and that of
/// the programs come behind them. `takes`: there are words behind it.
async fn place(env: &Env, typed: &str, takes: bool) -> Res<Option<Place>> {
    let ctx = env.ctx();
    if typed.contains('/') {
        // With words behind it it can't be meant to be shown.
        if takes && Box::pin(crate::links::takes_words(&ctx, typed)).await {
            return Ok(Some(Place::App(typed.into())));
        }
        if takes
            && let Some(found) = ctx.look(&ctx.whole(typed)).await.ok().flatten()
            && found.entry.kind == Kind::File
            && let Some(place) = is_for_shell(&ctx, typed, &found, true).await?
        {
            return Ok(Some(place));
        }
        return script_file(env, typed).await;
    }
    // These are folders everywhere.
    let folders = if matches!(typed, "" | "." | "..") { Vec::new() } else { env.state.borrow().places() };
    for folder in folders {
        for name in [typed.into(), format!("{typed}.sh")] {
            // A folder that isn't there has nothing in it.
            let Some(found) = ctx.look(&path::join(&folder, &name)).await.ok().flatten() else { continue };
            match found.entry.kind {
                Kind::Game | Kind::State => return Ok(Some(Place::App(found.path))),
                Kind::File => {
                    if let Some(place) = is_for_shell(&ctx, typed, &found, true).await? {
                        return Ok(Some(place));
                    }
                }
                _ => (),
            }
        }
    }
    script_file(env, typed).await
}

/// By its ending, or by its first line. `any`: also a text without an ending that doesn't say what it is.
async fn is_for_shell(ctx: &Ctx, typed: &str, found: &Found, any: bool) -> Res<Option<Place>> {
    let name = path::name(&found.path);
    let script = || Some(Place::Script(found.path.clone()));
    if commands::is_script(name) {
        return Ok(script());
    }
    let start = ctx.read(&found.path, 0, 200).await?;
    if program::is_tool(&start) {
        return Ok(Some(Place::Tool(found.path.clone())));
    }
    if let Some(rest) = start.strip_prefix(b"#!") {
        let line = text::decode(rest.split(|b| matches!(b, b'\r' | b'\n')).next().unwrap_or_default());
        let mut words = line.split_whitespace().map(path::name).filter(|w| *w != "env");
        let by = words.next().unwrap_or("sh");
        if matches!(by, "sh" | "bash" | "dash" | "ash" | "ksh" | "zsh") {
            return Ok(script());
        }
        ctx.port.borrow_mut().failure = Some(126);
        return Err(format!("{typed}: is for {by}, which isn't here"));
    }
    Ok(script().filter(|_| any && !name.contains('.') && !start.is_empty() && !streams::is_binary(&start)))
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

/// The script or tool that a word means: a file, also without its ending, here or below the programs.
async fn script_file(env: &Env, typed: &str) -> Res<Option<Place>> {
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
            if f.entry.kind == Kind::File && let Some(place) = is_for_shell(&ctx, typed, &f, false).await? {
                return Ok(Some(place));
            }
            // Its name says what it is: a folder, a game.
            if i == 0 {
                return Ok(None);
            }
        }
    }
    Ok(None)
}

/// With the options of its first line: `#!/bin/sh -e`.
async fn load(env: &Env, path: &str) -> Res<(Program, String)> {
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
    let text = text::decode(&bytes);
    let (list, size) = sized(env, &text, false).map_err(named)?;
    let held = env.state.borrow().purse.take(size).map_err(named)?;
    let first = text.strip_prefix("#!").and_then(|t| t.lines().next()).unwrap_or_default();
    let own = first.split_whitespace().skip(1).filter_map(|w| w.strip_prefix('-')).flat_map(str::chars).filter(|c| "eufxaE".contains(*c));
    Ok((Kept::new(Rc::new(list), held), own.collect()))
}

/// A script or `( )`, and what it wanted to be done at its end.
#[inline(never)]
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
    if run(env.clone(), list.list.it.clone()).await != Flow::Exit {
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
                (s.status, s.fatal, s.fails, s.turned) = (130, false, false, None);
            }
            if let Some(list) = list {
                run(env.clone(), list.list.it.clone()).await;
            }
            at_exit(&env).await;
        }
        Ok(())
    }))
}

/// Runs a file. It has values of its own, and only gets those that are exported.
/// `body`: it is known already, and `path` only its name. `how`: `-e` and the like.
#[inline(never)]
fn script(env: Env, path: String, body: Option<Program>, args: Args, mut how: table::Flags) -> Going {
    Box::pin(async move {
        let body = match body {
            Some(body) => Ok(body),
            None => load(&env, &path).await.map(|(body, own)| {
                how.extend(own.chars().map(|c| (c, String::new())));
                body
            }),
        };
        let list = match body {
            Ok(list) => list,
            Err(why) => {
                env.report(why).await;
                return Flow::Next;
            }
        };
        let only_reads = how.iter().any(|f| f.0 == 'n');
        let begun = env.port.borrow().now;
        let mut state = {
            let mut s = env.state.borrow_mut();
            let vars = s.exported.iter().filter_map(|n| Some((n.clone(), s.vars.get(n)?.clone()))).collect();
            let seed = s.random();
            let tells = s.tells.as_ref().map(|_| path::name(&path).into());
            State { tells, purse: s.purse.clone(), folder: s.folder.clone(), vars, exported: s.exported.clone(), name: path, args, settings: s.settings, sure: true, seed, begun, ..State::default() }
        };
        let _ = state.set("IFS", " \t\n".into());
        let wrong = how.iter().filter(|f| f.0 != 'n').find_map(|(c, name)| state.switch(*c, name, true).err());
        if let Some(why) = wrong {
            env.port.borrow_mut().failure = Some(2);
            env.report(why).await;
            return Flow::Next;
        }
        if only_reads {
            env.status(0);
            return Flow::Next;
        }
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
    // `find` may have several: each is done if the one before it was content.
    let mut commands = Vec::new();
    let all = if words[0].text == "xargs" {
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
            None => return env.ctx().misused(format!("xargs: takes words out of a pipe. {}", table::how_to("xargs"))),
        };
        commands.push(if rest.is_empty() { vec![quoted("echo".into())] } else { rest.to_vec() });
        crate::more::Words::on(&env.ctx(), input, lines)
    } else {
        let is_print = |w: &parse::Word| !w.quoted && w.text == "-print";
        let at = words.iter().position(|w| !w.quoted && RUNS.contains(&w.text.as_str())).unwrap_or(words.len());
        // -print says each of them before the command behind it runs.
        let at = at - words[at - 1..at].iter().filter(|w| is_print(w)).count();
        let (find, behind) = words.split_at(at);
        // It gets what a -print at this place would show: with -o that isn't all.
        let mut find = find.to_vec();
        if find.iter().any(|w| !w.quoted && w.text.starts_with("-print")) {
            return Err("find: -print belongs right before or behind -exec".into());
        }
        find.push(parse::Word { text: "-print".into(), quoted: false });
        always = false;
        put = Some("{}".into());
        let mut rest = behind;
        while let Some((first, behind)) = rest.split_first() {
            let mut command = match first.text.as_str() {
                "-print" => vec![quoted("printf".into()), quoted("%s\\n".into()), quoted("{}".into())],
                "-delete" => vec![quoted("rm".into()), quoted("{}".into())],
                "-exec" | "-ok" => {
                    let end = behind.iter().position(|w| w.text == ";" || w.text == "+").ok_or("find: -exec command {} \\; or + at its end")?;
                    rest = &behind[end + 1..];
                    if behind[end].text == "+" && rest.is_empty() && commands.is_empty() && behind[..end].last().is_some_and(|w| w.text == "{}") {
                        put = None;
                    }
                    commands.push(behind[..end - put.is_none() as usize].to_vec());
                    if commands.last().is_none_or(Vec::is_empty) {
                        return Err("find: -exec which command?".into());
                    }
                    continue;
                }
                other => return Err(format!("find: {other} belongs before -exec")),
            };
            command[1].quoted = first.text == "-print";
            commands.push(command);
            rest = behind;
        }
        crate::more::Words::on(&env.ctx(), stream(env, find, None, true, false).await?, true)
    };
    if put.is_some() {
        most = 1;
    }
    // Reading is for the words, not for what it runs.
    let env = Env { input: Some(Source::default()), asked: true, talks: false, ..env.clone() };
    let (mut all, mut n, mut status) = (all, 0, 0);
    commands.iter_mut().flatten().for_each(|w| w.quoted |= !w.text.starts_with('-'));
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
        for command in &commands {
            let line: Vec<parse::Word> = match &put {
                Some(put) => command.iter().map(|w| parse::Word { text: w.text.replace(put.as_str(), &some[0]), quoted: w.quoted }).collect(),
                None => command.iter().cloned().chain(some.iter().cloned().map(quoted)).collect(),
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
                break;
            }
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
    if let Some(text) = env.state.borrow().aliases.get(name) {
        return Ok(Some(("an alias", text.it.clone())));
    }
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
        Some(Place::Tool(path)) => Some(("a program", path)),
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
    if first == "alias" {
        return alias(env, &args).map(Some);
    }
    let short = match first {
        "umask" if args.is_empty() => return Ok(Some((vec!["0022".into()], 0))),
        "printenv" if args.is_empty() => return Ok(Some((exported(env, true), 0))),
        "printenv" => {
            let mut said = Vec::new();
            for name in &args {
                let known = env.state.borrow().exported.contains(*name) || *name == "PWD" || expand::FIXED.iter().any(|f| f.0 == *name);
                said.extend(if known { expand::find(env, name).await } else { None });
            }
            let status = (said.len() < args.len()) as i32;
            return Ok(Some((said, status)));
        }
        "trap" if args.is_empty() => {
            let s = env.state.borrow();
            let all = s.traps.iter().flat_map(|t| [("EXIT", &t.exit), ("INT", &t.stop), ("ERR", &t.error)]);
            return Ok(Some((all.filter_map(|(when, t)| Some(format!("trap -- {} {when}", parse::quote(&t.as_ref()?.text.it, false)))).collect(), 0)));
        }
        "declare" if has('f') || has('F') => {
            let s = env.state.borrow();
            let there = |n: &&str| s.functions.contains_key(*n) && !s.aliases.contains_key(*n);
            let names: Vec<&str> = if args.is_empty() { s.functions.keys().map(String::as_str).filter(there).collect() } else { args.iter().copied().filter(there).collect() };
            return Ok(Some((names.iter().map(|n| String::from(*n)).collect(), (names.len() < args.len()) as i32)));
        }
        "declare" if args.is_empty() || has('p') => {
            let s = env.state.borrow();
            let only = |n: &&String| args.is_empty() || args.contains(&n.as_str());
            let all: Vec<String> = s.vars.iter().filter(|v| only(&v.0)).map(|(n, v)| {
                let how: String = [('i', &s.numbers), ('r', &s.readonly), ('x', &s.exported)].iter().filter(|h| h.1.contains(n)).map(|h| h.0).collect();
                format!("declare -{} {n}={}", if how.is_empty() { "-" } else { &how }, parse::quote(&v.it, false))
            }).collect();
            let status = (all.len() < args.len()) as i32;
            return Ok(Some((all, status)));
        }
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

/// One more name in one of these lists.
fn declared(first: &str, all: &mut BTreeSet<String>, name: &str) -> Res<()> {
    if all.len() >= MOST_LOCALS {
        return Err(format!("{first}: more than {MOST_LOCALS} names"));
    }
    all.insert(name.into());
    Ok(())
}

/// `alias ll='ls -l'`; without `=` it says what they stand for.
fn alias(env: &Env, args: &[&str]) -> Res<(Vec<String>, i32)> {
    let shown = |name: &str, text: &str| format!("alias {name}={}", parse::quote(text, false));
    let (mut said, mut status) = (Vec::new(), 0);
    let mut s = env.state.borrow_mut();
    if args.is_empty() {
        return Ok((s.aliases.iter().map(|(name, text)| shown(name, &text.it)).collect(), 0));
    }
    for a in args {
        let Some((name, what)) = a.split_once('=') else {
            match s.aliases.get(*a) {
                Some(text) => said.push(shown(a, &text.it)),
                None => {
                    env.port.borrow_mut().faults.push(format!("{a}: isn't a short name. alias {a}='ls -l' makes one"));
                    status = 1;
                }
            }
            continue;
        };
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || "/$`\"'\\|&;<>(){}*?[]#=".contains(c)) {
            return Err(format!("{name:?} can't be a name"));
        }
        // `alias ls='ls -a'` means the command, not itself.
        let own = if what.split(' ').next() == Some(name) { "command " } else { "" };
        let (list, size) = syntax::sized(&format!("{{ {own}{what} \"$@\"; }}"), true)?;
        let body = match &list[..] {
            [chain] if chain.rest.is_empty() => chain.first.stages[0].clone(),
            _ => return Err(format!("{name}: {what} isn't whole")),
        };
        let held = s.purse.keep(size + 2 * (name.len() + EACH) + what.len())?;
        s.functions.insert(name.into(), Kept::new(Rc::new(Function { names: Vec::new(), body, size }), held));
        let held = s.purse.keep(0)?;
        s.aliases.insert(name.into(), Kept::new(what.into(), held));
    }
    Ok((said, status))
}

/// `read`: a line for one or more names. `own`: what it reads is only for it.
async fn read(env: &Env, flags: &[(char, String)], words: &[parse::Word], own: bool) -> Res<()> {
    let value = |c: char| flags.iter().rfind(|f| f.0 == c).map(|f| f.1.as_str());
    let raw = value('r').is_some();
    let most = value('n').map(|n| n.parse::<usize>().map_err(|_| format!("-n {n}: how many letters?"))).transpose()?;
    let end = match value('t') {
        None => u64::MAX,
        Some(t) => env.port.borrow().now.saturating_add(expand::seconds(t).ok_or_else(|| format!("-t {t}: how many seconds?"))?),
    };
    // `-d ''` is for names out of `find -print0`: here each is a line. A text that is only for it is taken as a whole.
    let until = value('d').map(|d| d.chars().next()).filter(|d| d.is_some() || own).map(|d| d.unwrap_or('\0'));
    if let Some(words) = value('p').filter(|_| env.input.is_none()) {
        env.ctx().out(Out::Lines(vec![text::line(Ink::Normal, words)]));
    }
    let mut names: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    if let Some(a) = names.iter().find(|a| !syntax::is_name(a)) {
        return Err(format!("{a} can't be a name"));
    }
    if names.is_empty() {
        names.push("REPLY");
    }
    let (mut line, mut status): (Vec<(char, bool)>, i32) = (Vec::new(), 0);
    loop {
        let next = match &env.input {
            Some(source) => in_time(env, end, read_line(source)).await.transpose()?.map(|t| t.map(|t| t.text())),
            None => {
                {
                    let mut port = env.port.borrow_mut();
                    (port.secret, port.enough) = (value('s').is_some(), most);
                }
                let line = env.ctx().ask_until(end).await;
                let mut port = env.port.borrow_mut();
                (port.secret, port.enough) = (false, None);
                line.map(Some)
            }
        };
        let Some(next) = next else {
            // Too late, as if a signal had come.
            status = 142;
            break;
        };
        let Some(mut next) = next else {
            status = (line.is_empty() || until.is_some()) as i32;
            break;
        };
        let mut ends = until.is_none();
        if let (Some(until), Some(source)) = (until, &env.input) {
            next.push('\n');
            if let Some((this, rest)) = next.clone().split_once(until) {
                (next, ends) = (this.into(), true);
                let rest = rest.strip_suffix('\n').unwrap_or(rest);
                put_back(source, rest.into());
            }
        }
        let left = most.map_or(usize::MAX, |m| m.saturating_sub(line.len()));
        if let Some(source) = &env.input && let Some((at, _)) = next.char_indices().nth(left).or((most == Some(next.chars().count())).then_some((next.len(), ' '))) {
            put_back(source, next.split_off(at));
            ends = true;
        }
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
        if ends && !goes_on || line.len() > MOST_TEXT {
            break;
        }
    }
    let at = env.state.borrow().vars.get("IFS").map_or(" \t\n".into(), |v| v.it.clone());
    let parts = expand::parts(&line, &at, names.len());
    for (name, part) in names.into_iter().zip(parts) {
        assign(env, name, part).await?;
    }
    env.status(status);
    Ok(())
}

/// `None`: it took too long.
async fn in_time<T>(env: &Env, end: u64, going: impl Future<Output = T>) -> Option<T> {
    let mut going = core::pin::pin!(going);
    poll_fn(|cx| match going.as_mut().poll(cx) {
        Poll::Ready(value) => Poll::Ready(Some(value)),
        Poll::Pending if env.port.borrow().now >= end => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    })
    .await
}

/// The rest of a line, for the next one who reads.
fn put_back(source: &Source, rest: String) {
    if let Some(reader) = source.borrow_mut().as_mut() {
        reader.ready.push_front(Thing::Row(text::line(Ink::Normal, rest), None));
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
            status = !is_true(env, args).await? as i32;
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
        "time" => return env.ctx().misused("time: of which command? date says what time it is".into()),
        "getopts" => status = !getopts(env, &args)? as i32,
        "local" | "export" | "readonly" | "declare" => {
            if has('a') || has('A') {
                return Err(format!("{first}: there are no arrays here. set -- a b c has several values"));
            }
            for word in &args {
                let (name, new) = word.split_once('=').map_or((*word, None), |(n, v)| (n, Some(v)));
                let bare = name.strip_suffix('+').filter(|_| new.is_some()).unwrap_or(name);
                if !syntax::is_name(bare) {
                    return Err(format!("{first}: {name} can't be a name"));
                }
                let adds = bare.len() < name.len();
                let mut new = new.map(String::from);
                if has('i') {
                    declared(first, &mut env.state.borrow_mut().numbers, bare)?;
                }
                if let Some(value) = new.take() {
                    let value = if adds { expand::more(env, bare, value).await? } else { value };
                    let counts = env.state.borrow().numbers.contains(bare);
                    new = Some(if counts { format!("{}", expand::math(env, &value).await?) } else { value });
                }
                let mut s = env.state.borrow_mut();
                if first == "local" || first == "declare" && !s.locals.is_empty() && !has('g') {
                    if s.locals.is_empty() {
                        return Err("local: only inside a function".into());
                    }
                    if s.locals.last().is_some_and(|l| l.len() == MOST_LOCALS) {
                        return Err(format!("{first}: more than {MOST_LOCALS} names"));
                    }
                    s.local(bare);
                    new.get_or_insert_default();
                }
                if let Some(new) = new {
                    s.set(bare, new)?;
                }
                if first == "export" && has('n') {
                    s.exported.remove(bare);
                } else if first == "export" || has('x') {
                    declared(first, &mut s.exported, bare)?;
                }
                if first == "readonly" || has('r') {
                    declared(first, &mut s.readonly, bare)?;
                }
            }
        }
        "let" => {
            if args.is_empty() {
                return Err(format!("let: which one? {}", table::how_to("let")));
            }
            for text in &args {
                status = (expand::math(env, text).await? == 0) as i32;
            }
        }
        "printf" if args.first() == Some(&"-v") => {
            let name = args.get(1).filter(|n| syntax::is_name(n)).ok_or("printf: -v which name?")?;
            assign(env, name, tools::joined(tools::printf(&args[2..])?)).await?;
        }
        // Nothing is remembered: it only asks whether they are there.
        "hash" => {
            for name in &args {
                if meaning(env, name).await?.is_none() {
                    env.ctx().fault(format!("{name}: not found"));
                }
            }
        }
        // Scripts from elsewhere say it, and there is nothing to do. Who types it is told why.
        "chmod" | "chown" | "chgrp" | "umask" | "ulimit" if env.state.borrow().sure => (),
        "rmdir" => {
            let ctx = env.ctx();
            for a in &args {
                let remove = async {
                    if a.is_empty() {
                        return Err(commands::NO_NAME.into());
                    }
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
        "unalias" => {
            let mut s = env.state.borrow_mut();
            let all: Vec<String> = if has('a') { s.aliases.keys().cloned().collect() } else { args.iter().map(|a| String::from(*a)).collect() };
            for name in all {
                if s.aliases.remove(&name).is_none() {
                    env.port.borrow_mut().faults.push(format!("{name}: isn't a short name"));
                    continue;
                }
                s.functions.remove(&name);
            }
        }
        "unset" => {
            let mut s = env.state.borrow_mut();
            for a in &args {
                s.may_change(a)?;
                if (has('f') || s.vars.remove(*a).is_none()) && !has('v') {
                    s.functions.remove(*a);
                    s.aliases.remove(*a);
                }
                if !has('f') {
                    s.numbers.remove(*a);
                }
            }
        }
        // `set $x` in a script means $1 and the rest, unless it is one of the settings.
        "set" if args.first().is_some_and(|a| a.starts_with(['-', '+']) && *a != "-p" || env.state.borrow().is_words(a)) => {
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
                    s.switch(c, name, on)?;
                }
            }
        }
        "trap" => {
            let (what, when) = args.split_first().filter(|(_, w)| !w.is_empty()).ok_or_else(|| format!("trap: what and when? {}", table::how_to("trap")))?;
            // Nothing can be left out here: whoever stops it always does.
            let trap = if matches!(*what, "-" | "") {
                None
            } else {
                let (list, size) = syntax::sized(what, true)?;
                let purse = env.state.borrow().purse.clone();
                Some(Trap { text: Kept::new(String::from(*what), purse.keep(what.len())?), list: Kept::new(Rc::new(list), purse.take(size)?) })
            };
            let mut s = env.state.borrow_mut();
            let traps = s.traps.as_mut().ok_or("trap: only in a script or in ( )")?;
            for when in when {
                match when.strip_prefix("SIG").unwrap_or(when) {
                    "EXIT" | "0" => traps.exit.clone_from(&trap),
                    "INT" | "2" => traps.stop.clone_from(&trap),
                    "ERR" => traps.error.clone_from(&trap),
                    // Never sent here.
                    "HUP" | "1" | "QUIT" | "3" | "TERM" | "15" | "PIPE" | "13" | "USR1" | "USR2" | "ALRM" => (),
                    _ => return Err(format!("trap: {when} isn't known, only EXIT, INT and ERR")),
                }
            }
        }
        "sleep" => {
            let time = args.first().and_then(|a| expand::seconds(a)).ok_or_else(|| format!("sleep: how many seconds? {}", table::how_to("sleep")))?;
            let end = env.port.borrow().now.saturating_add(time);
            poll_fn(|_| if env.port.borrow().now >= end { Poll::Ready(()) } else { Poll::Pending }).await;
        }
        _ => return Ok(None),
    }
    env.status(status);
    Ok(Some(flow))
}
