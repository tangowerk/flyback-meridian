//! How commands work: each is a future that is polled once a turn. What it wants of the `World` it leaves at the `Port`, one thing at a
//! time, and what it has to say goes there, too. A question to the `World` is asked until it is answered, even if the command was
//! stopped in between.

use crate::{guard::{Copies, Guard, Guarded}, path, text};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    future::{Future, poll_fn},
    pin::Pin,
    task::{Context, Poll::{self, Pending, Ready}},
};
use flyback_home::{Answer, Cells, Entry, Event, Fault, Item, Kind, Line, World};

/// What is told to a person when something fails.
pub type Res<T> = Result<T, String>;

type Ask = Box<dyn FnMut(&mut dyn World) -> bool>;

/// What a thing in an answer stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Path(String, Kind),
    /// A line to run.
    Line(String),
}

pub enum Out {
    /// Goes on with the last line.
    More(Line),
    Lines(Vec<Line>),
    Items { items: Vec<Item>, targets: Vec<Target> },
    Slider(String),
    /// The answer comes to `Port::answer`.
    Question { text: String, buttons: Vec<String> },
    /// Names and the lines they run.
    Buttons(Vec<(String, String)>),
    /// Instead of the last one.
    Status(String),
    Folder(String),
    /// Another computer's screen, instead of its last one.
    Cells(alloc::sync::Arc<Cells>),
    Clear,
    /// The text that was open is left.
    Left,
    /// A game was started.
    Started { id: Option<u32>, title: String, path: Option<String> },
}

/// The words of a line that came from elsewhere, as they go back there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub out: Vec<u8>,
    pub errors: Vec<u8>,
    /// How it went, once it is over.
    pub done: Option<i32>,
}

/// So many of them are kept until they are said.
const MOST_FAULTS: usize = 100;

/// How far a command that copies or removes has come, for whoever shows more of it than a line.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// The file that has its turn, and how much of it is done.
    pub name: String,
    pub at: u64,
    pub size: u64,
    /// Of all of them.
    pub files: usize,
    pub bytes: u64,
}

/// How much of the stack a turn uses. What runs inside each other in pipes, functions and scripts is only known when it is there: each may be
/// little, and all of it together too much.
pub struct Stack {
    /// Where the turn began.
    top: usize,
    pub most: usize,
    /// Something had to wait because there is no more: whoever can end it does.
    pub is_out: bool,
}

/// The kernel has 4 MB. What runs without asking (a command, an error on its way) needs the rest.
const MOST_STACK: usize = 3 << 20;

impl Default for Stack {
    fn default() -> Self {
        Self { top: usize::MAX, most: MOST_STACK, is_out: false }
    }
}

impl Stack {
    #[inline(never)]
    fn here() -> usize {
        let mark = 0u8;
        core::hint::black_box(&raw const mark).addr()
    }

    pub fn begin(&mut self) {
        (self.top, self.is_out) = (Self::here(), false);
    }

    /// Nothing more may begin.
    pub fn is_short(&self) -> bool {
        self.top != usize::MAX && self.top.saturating_sub(Self::here()) > self.most
    }
}

#[derive(Default)]
pub struct Port {
    pub stack: Stack,
    /// Microseconds that only grow.
    pub now: u64,
    /// A game is in front.
    pub asleep: bool,
    /// The command goes on even then: a line that somebody talks on would be cut.
    pub awake: bool,
    /// Letters in a line and lines of the terminal that shows the shell, too, if somebody has come in from elsewhere.
    pub terminal: Option<(usize, usize)>,
    /// It has the menu bar, the status line and pictures in it.
    pub dressed: bool,
    /// Letters in a line of the device's own screen.
    pub screen: usize,
    /// The command that started one still comes to its end.
    pub leaving: bool,
    /// A program with the whole screen has opened a link, and goes on once the app isn't in front any more.
    pub away: bool,
    /// The last line goes on with the next words.
    pub open: bool,
    /// How the last command went, if it isn't 0.
    pub code: Option<i32>,
    /// How a command ends that fails now, if that isn't 1.
    pub failure: Option<i32>,
    /// What didn't work of a command that goes on with the rest: a file that isn't there, of several. Somebody says it soon.
    pub faults: Vec<String>,
    /// `read` waits for a line from a person.
    pub reading: bool,
    /// Nobody may see what is typed there.
    pub secret: bool,
    /// So many letters are enough, without Enter.
    pub enough: Option<usize>,
    /// Nobody wants to know the lines from before any more.
    pub forgets: bool,
    /// The line that runs had a secret in it: no history has one like this.
    pub hides: Option<fn(&str) -> bool>,
    /// Escape is for the command, `true`: somebody has pressed it.
    pub escape: Option<bool>,
    /// Short names and functions of the person, for whoever looks at a line before it runs.
    pub own: Vec<String>,
    /// The folders of their `$PATH`.
    pub places: Vec<String>,
    /// Scripts and folders of theirs that lines of his have moved away: nothing of his gets such a name, or it would run instead.
    pub vacant: Rc<RefCell<Vec<String>>>,
    /// Lines that Stan has thought of: at their questions the button that loses nothing is chosen.
    pub his: Vec<String>,
    /// The one of them that runs next, and that no person has said yes to.
    pub unasked: bool,
    /// A person has said yes to it: what they were told of.
    pub sure: Option<Rc<Guard>>,
    /// The line that ran last has read a key or a password: nobody else hears what it said.
    pub had_key: bool,
    /// The line that runs has read one, whoever lets it run.
    pub reads_key: bool,
    /// What such a line has said may be on the screen, until somebody empties it.
    pub shows_key: bool,
    /// For tests: the next line only looks, and whether somebody judges it first.
    pub trial: Option<bool>,
    /// Commands that Stan has for the line.
    pub offers: Vec<String>,
    /// The first of them may run with Enter as it stands there, and somebody has pressed that.
    pub may_run: bool,
    pub runs: bool,
    /// What he has still to do, one step after the other.
    pub task: Option<crate::stan::Task>,
    /// The line before this one that wasn't for him, what it said, and where that was.
    pub last: Option<(String, String, String)>,
    pub last_failed: bool,
    /// Since somebody has said something to him he has read what others wrote.
    pub foreign: bool,
    /// What is in files of this device: that stays at home.
    pub private: bool,
    /// He has seen what was on the screen: in whose program that stood nobody knows.
    pub saw: bool,
    /// For what he does just now somebody has given him the keys.
    pub steers: alloc::rc::Weak<crate::steer::Grant>,
    /// The same while the command ends with which that is over.
    pub steered: Option<Rc<crate::steer::Grant>>,
    /// What he may fetch from the web next.
    pub web: Option<crate::stan::Web>,
    /// What came for a line from elsewhere.
    pub piped: crate::stan::Piped,
    pub line: Option<String>,
    ask: Option<(Ask, Option<Watch>)>,
    pub out: Vec<Out>,
    pub answer: Option<usize>,
    /// Until then nobody can have read the question.
    pub deaf: u64,
    /// Files that the line reads, so that it doesn't write into them.
    pub reads: Vec<String>,
    /// Files that the line writes at this moment.
    pub writes: Vec<alloc::rc::Weak<crate::safe::End>>,
    /// Files that are only written in part: they go away if the command ends now.
    pub unfinished: Vec<String>,
    /// What was said last about pictures from the network, `None`: they are off.
    pub receiving: Option<String>,
    /// `receive` is at work: with it ends what it switched on.
    pub receiver: bool,
    /// `ssh pair` is at work: with it ends that anybody may ask.
    pub pairing: bool,
    /// The menu of a program is open (F9).
    pub in_menu: bool,
    /// A question is open that nobody has to answer: a line from elsewhere ends it.
    pub optional: bool,
    /// Shares for which somebody was asked since the start whether they are to be kept.
    pub asked_to_keep: Vec<String>,
    /// `home` copies: with it ends that no game may start.
    pub holding: bool,
    /// What the line from elsewhere said, until it is fetched.
    pub heard: Heard,
    /// Errors of it that the screen has.
    pub complaints: usize,
    /// Scripts that run, the innermost last: they may want something to be done when they are stopped.
    pub scripts: Vec<crate::script::Env>,
    /// Something went wrong, and the screen says so.
    pub complained: bool,
    /// The last of it, for the log of a test.
    pub complaint: Option<String>,
    /// A program of the job did what it may not, and was ended.
    pub crashed: bool,
    /// Since when the command has been at work without anybody doing anything, 0: not at all.
    pub since: u64,
    /// What a command still has to say if it is stopped now.
    pub farewell: Vec<String>,
    /// Disks that a command had for itself, to be given back.
    pub disks: Vec<u32>,
    /// Lines into the network that are to be closed.
    pub hung: crate::net::Hung,
    /// What was copied or cut out last, in a text, with the mouse or by `clip`.
    pub clipboard: String,
    /// The text that `edit` has open.
    pub page: Option<crate::page::Page>,
    /// The text that is only looked at, on the whole screen.
    pub pager: Option<crate::less::Pager>,
    /// Bells of a story that nobody has heard yet, `true`: a high one, and when the next one may be heard.
    pub bells: alloc::collections::VecDeque<bool>,
    pub bell_at: u64,
    /// Somebody talks to the computer in the cellar.
    pub stage: Option<crate::joshua::Stage>,
    /// The terminal of another computer, or of a program, that has the screen.
    pub call: Option<crate::call::Call>,
    /// Programs that ran last.
    pub programs: Vec<crate::program::Known>,
    /// Those that nobody needs any more, for the shell to end.
    pub ended: Vec<u32>,
    /// Whoever reads a line may be told with Ctrl+D that there won't be more; true: that was so.
    pub over: Option<bool>,
    pub progress: Progress,
    /// To be heard, though the command goes on.
    pub event: Option<Event>,
    /// Whoever began the command from elsewhere is gone.
    pub deserted: bool,
    /// Lines to run when the command has ended, before all others.
    pub follow: Vec<String>,
    /// Where the commander was when somebody left it.
    pub files: Option<crate::commander::Kept>,
    /// A call that is heard while it is made.
    pub phone: Option<crate::phone::Phone>,
    /// Who works here sits elsewhere, and hears nothing.
    pub far: bool,
    /// A command in a program of its own wants the shell to do this for it (`errand`), and how it went.
    pub favour: Option<crate::errand::Favour>,
    pub favoured: Option<Res<String>>,
    /// What the program in front is called, if its line doesn't say it.
    pub title: Option<String>,
    /// Programs that stand still, and what commands want of them.
    pub rack: Rc<RefCell<crate::aside::Rack>>,
    /// What the clipboard gets if such a command is stopped now.
    pub rescue: Option<(usize, String)>,
}

impl Port {
    /// Asks the `World` once.
    pub fn turn(port: &RefCell<Self>, world: &mut dyn World) {
        let Some(mut ask) = port.borrow_mut().ask.take() else { return };
        let is_done = match &ask.1 {
            None => ask.0(world),
            Some((guard, copies)) => {
                let mut guarded = Guarded::new(world, guard, copies.as_ref());
                let is_done = ask.0(&mut guarded);
                guarded.end();
                is_done
            }
        };
        if !is_done {
            port.borrow_mut().ask = Some(ask);
        }
    }

    pub fn reads_file(&mut self, path: &str) {
        self.reads_key = self.reads_key || crate::deed::is_private(path);
    }

    /// Nothing waits for an answer.
    pub fn is_quiet(&self) -> bool {
        self.ask.is_none()
    }

    /// Something that goes on beside a command has a port of its own: what it asks goes on from here when nobody else asks.
    pub fn lend(&mut self, main: &mut Self) {
        if main.ask.is_none() {
            main.ask = self.ask.take();
        }
    }
}

#[derive(Clone, Default)]
pub struct Ctx {
    pub port: Rc<RefCell<Port>>,
    pub folder: String,
    pub columns: usize,
    /// What the command says goes to the screen, and there is somebody in front of it: not into a file, a pipe or a variable.
    pub screen: bool,
    /// The same, but nobody has to be there: a script, or the file that runs with the start. Colours may be there, questions may not.
    pub shown: bool,
    /// The line came over SSH, by itself: who sent it sees only its words.
    pub elsewhere: bool,
    /// Nobody is asked before something is replaced or removed.
    pub sure: bool,
    /// Others follow in the pipe: how this one ends counts for nobody.
    pub before: bool,
    /// The folder it went to.
    pub moved: Rc<RefCell<Option<String>>>,
    /// Somebody else has thought of it, and no person has said yes: what it may do.
    pub guard: Option<Rc<Guard>>,
    /// For that one: this only copies a file.
    pub copies: Option<Copies>,
    /// For commands that run others.
    pub inner: Option<crate::outlet::Inner>,
}

/// What scripts expect everywhere: it takes all and has nothing, or has zeros without end.
pub const NULL: &str = "/dev/null";
pub const ZERO: &str = "/dev/zero";

/// Lets the main loop have a turn.
pub async fn pause() {
    let mut waited = false;
    poll_fn(|cx| {
        if core::mem::replace(&mut waited, true) {
            return Ready(());
        }
        // Whoever only runs when there is something to do (`errand`) goes on at once.
        cx.waker().wake_by_ref();
        Pending
    }).await
}

/// The same for whoever has nothing to do until somebody does something.
pub async fn idle() {
    let mut waited = false;
    poll_fn(|_| if core::mem::replace(&mut waited, true) { Ready(()) } else { Pending }).await
}

pub fn says(path: &str, fault: &Fault) -> String {
    format!("{}: {fault}", path::shown(path))
}

/// A file or a folder and where it is.
#[derive(Clone, Debug)]
pub struct Found {
    pub path: String,
    pub entry: Entry,
    /// Instead of its size or age.
    pub note: Option<String>,
}

impl Found {
    pub fn new(path: String, entry: Entry) -> Self {
        Self { path, entry, note: None }
    }

    pub fn is_folder(&self) -> bool {
        self.entry.kind == Kind::Folder
    }
}

type Watch = (Rc<Guard>, Option<Copies>);

/// A question until it is answered. There are hundreds of them, so this is no `async fn`: each would be a program of its own.
pub struct Asked<'a, T> {
    port: &'a RefCell<Port>,
    ask: Option<(Ask, Option<Watch>)>,
    slot: Rc<Cell<Option<T>>>,
}

impl<T> Future for Asked<'_, T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context) -> Poll<T> {
        if let Some(value) = self.slot.take() {
            return Ready(value);
        }
        put(self.port, &mut self.ask);
        Pending
    }
}

/// Somebody else's question may still be open.
#[inline(never)]
fn put(port: &RefCell<Port>, ask: &mut Option<(Ask, Option<Watch>)>) {
    let mut port = port.borrow_mut();
    if port.ask.is_none() && ask.is_some() {
        port.ask = ask.take();
    }
}

impl Ctx {
    /// For an error that says how it is typed: the code is 2 then, as everywhere where a command was used wrongly.
    pub fn misused<T>(&self, why: String) -> Res<T> {
        self.port.borrow_mut().failure = Some(2);
        Err(why)
    }

    pub fn world<T: 'static>(&self, mut f: impl FnMut(&mut dyn World) -> Poll<T> + 'static) -> Asked<'_, T> {
        let slot = Rc::new(Cell::new(None));
        let put = slot.clone();
        let ask: Ask = Box::new(move |w| match f(w) {
            Ready(value) => {
                put.set(Some(value));
                true
            }
            Pending => false,
        });
        Asked { port: &self.port, ask: Some((ask, self.guard.clone().map(|guard| (guard, self.copies.clone())))), slot }
    }

    /// For what is answered at once.
    pub fn now<T: 'static>(&self, mut f: impl FnMut(&mut dyn World) -> T + 'static) -> Asked<'_, T> {
        self.world(move |w| Ready(f(w)))
    }

    async fn with<T: 'static>(&self, path: &str, f: fn(&mut dyn World, &str) -> Answer<T>) -> Result<T, Fault> {
        let path = String::from(path);
        self.world(move |w| f(w, &path)).await
    }

    pub async fn list(&self, path: &str) -> Res<Vec<Entry>> {
        self.with(path, |w, p| w.list(p)).await.map_err(|f| says(path, &f))
    }

    /// `None`: there is nothing of this name.
    pub async fn look(&self, path: &str) -> Res<Option<Found>> {
        if path == "/" {
            let entry = Entry { name: "/".into(), kind: Kind::Folder, size: 0, time: 0 };
            return Ok(Some(Found::new(path.into(), entry)));
        }
        if let NULL | ZERO = path {
            let entry = Entry { name: path::name(path).into(), kind: Kind::File, size: 0, time: 0 };
            return Ok(Some(Found::new(path.into(), entry)));
        }
        match self.with(path, |w, p| w.entry(p)).await {
            Ok(entry) => Ok(Some(Found::new(path::join(path::parent(path), &entry.name), entry))),
            Err(Fault::NotFound) => Ok(None),
            Err(f) => Err(says(path, &f)),
        }
    }

    pub async fn find(&self, path: &str) -> Res<Found> {
        self.look(path).await?.ok_or_else(|| says(path, &Fault::NotFound))
    }

    pub async fn read(&self, path: &str, from: u64, len: usize) -> Res<Vec<u8>> {
        match path {
            NULL => return Ok(Vec::new()),
            ZERO => {
                pause().await;
                return Ok(vec![0; len]);
            }
            _ => (),
        }
        if self.copies.is_none() {
            self.port.borrow_mut().reads_file(path);
        }
        let (p, mut buffer) = (String::from(path), vec![0; len]);
        let read = self.world(move |w| {
            w.read(&p, from, &mut buffer).map_ok(|n| {
                let mut data = core::mem::take(&mut buffer);
                data.truncate(n);
                data
            })
        });
        read.await.map_err(|f| says(path, &f))
    }

    pub async fn write(&self, path: &str, from: u64, data: Vec<u8>) -> Res<()> {
        let p = String::from(path);
        self.world(move |w| w.write(&p, from, &data)).await.map_err(|f| says(path, &f))
    }

    pub async fn make_folder(&self, path: &str) -> Result<(), Fault> {
        self.with(path, |w, p| w.make_folder(p)).await
    }

    /// Waits until everything at this path is stored for good.
    pub async fn settle(&self, path: &str) -> Res<()> {
        self.with(path, |w, p| w.settle(p)).await.map_err(|f| says(path, &f))
    }

    /// For all of the card.
    pub async fn sync(&self) -> Res<()> {
        self.world(|w| w.sync()).await.map_err(|f| says("/", &f))
    }

    pub async fn doubt(&self, path: &str) -> Res<()> {
        self.with(path, |w, p| w.doubt(p)).await.map_err(|f| says(path, &f))
    }

    pub async fn remove(&self, path: &str) -> Res<()> {
        self.with(path, |w, p| w.remove(p)).await.map_err(|f| says(path, &f))
    }

    /// Says that what is at `from` is at `to` now, whole, before it is removed.
    pub fn gives(&self, from: &str, to: &str) -> Res<()> {
        self.guard.as_ref().map_or(Ok(()), |guard| guard.gives(from, to)).map_err(|f| says(from, &f))
    }

    pub async fn rename(&self, from: &str, to: &str) -> Res<()> {
        let (a, b) = (String::from(from), String::from(to));
        self.world(move |w| w.rename(&a, &b)).await.map_err(|f| says(from, &f))
    }

    /// Like `rename`, but a file that is there makes way.
    pub async fn replace(&self, from: &str, to: &str) -> Res<()> {
        let (a, b) = (String::from(from), String::from(to));
        self.world(move |w| w.replace(&a, &b)).await.map_err(|f| says(from, &f))
    }

    pub fn whole(&self, typed: &str) -> String {
        path::whole(&self.folder, typed)
    }

    /// Letters in a line, if what is said is for a person in front of a screen. `None`: a pipe, a file, a value or somebody elsewhere gets all there is.
    pub fn width(&self) -> Option<usize> {
        (self.shown && !self.elsewhere).then_some(self.columns).filter(|n| *n > 0)
    }

    pub fn out(&self, mut out: Out) {
        let mut port = self.port.borrow_mut();
        if let Out::Lines(lines) = &mut out
            && core::mem::take(&mut port.open)
            && !lines.is_empty()
        {
            port.out.push(Out::More(lines.remove(0)));
        }
        port.out.push(out);
    }

    pub fn status(&self, words: String) {
        self.out(Out::Status(words));
    }

    /// A line that somebody types.
    pub async fn ask_line(&self) -> String {
        self.ask_until(u64::MAX).await.unwrap_or_default()
    }

    /// `None`: nobody typed one until then.
    pub async fn ask_until(&self, end: u64) -> Option<String> {
        self.port.borrow_mut().reading = true;
        let line = poll_fn(|_| {
            let mut port = self.port.borrow_mut();
            let late = port.now >= end;
            port.line.take().map(Some).or(late.then_some(None)).map_or(Pending, Ready)
        })
        .await;
        self.port.borrow_mut().reading = false;
        line
    }

    /// A line for a program: `None`: not until then, `Some(None)`: Ctrl+D.
    pub async fn typed(&self, end: u64) -> Option<Option<String>> {
        {
            let mut port = self.port.borrow_mut();
            (port.reading, port.over) = (true, Some(false));
        }
        let line = poll_fn(|_| {
            let mut port = self.port.borrow_mut();
            if port.over == Some(true) {
                return Ready(Some(None));
            }
            let late = port.now >= end;
            port.line.take().map(|line| Some(Some(line))).or(late.then_some(None)).map_or(Pending, Ready)
        })
        .await;
        let mut port = self.port.borrow_mut();
        (port.reading, port.over) = (false, None);
        line
    }

    /// A line of somebody who may leave instead, with Escape or Ctrl+D: then there is none.
    pub async fn ask_or_leave(&self) -> Option<String> {
        {
            let mut port = self.port.borrow_mut();
            (port.reading, port.escape) = (true, Some(false));
        }
        let line = poll_fn(|_| {
            let mut port = self.port.borrow_mut();
            if port.escape == Some(true) { Ready(None) } else { port.line.take().map_or(Pending, |line| Ready(Some(line))) }
        })
        .await;
        let mut port = self.port.borrow_mut();
        (port.reading, port.escape) = (false, None);
        line
    }

    pub async fn ask_secret(&self) -> String {
        self.port.borrow_mut().secret = true;
        let line = self.ask_line().await;
        self.port.borrow_mut().secret = false;
        line
    }

    /// Something didn't work, but the command goes on.
    pub fn fault(&self, why: String) {
        let faults = &mut self.port.borrow_mut().faults;
        if faults.len() < MOST_FAULTS {
            faults.push(why);
        } else if faults.len() == MOST_FAULTS {
            faults.push("and more like these".into());
        }
    }

    pub fn code(&self, code: i32) {
        if !self.before {
            self.port.borrow_mut().code = Some(code);
        }
    }

    /// Waits for a person. Going back or another line ends the command instead.
    pub async fn ask(&self, text: String, buttons: &[&str]) -> usize {
        self.ask_later(text, buttons, 0).await
    }

    /// The same, but deaf for the first `us`: somebody else has chosen the moment, and the person may be typing.
    pub async fn ask_later(&self, text: String, buttons: &[&str], us: u64) -> usize {
        self.ask_while(text, buttons, us, || true).await.unwrap_or(0)
    }

    /// The same, as long as somebody wants to know. `None`: not any more.
    pub async fn ask_while(&self, text: String, buttons: &[&str], us: u64, is_wanted: impl Fn() -> bool) -> Option<usize> {
        {
            let mut port = self.port.borrow_mut();
            port.answer = None;
            port.deaf = port.now.saturating_add(us);
        }
        let asked = self.guard.is_some().then(|| text.clone());
        self.out(Out::Question { text, buttons: buttons.iter().map(|b| String::from(*b)).collect() });
        let answer = poll_fn(|_| match self.port.borrow_mut().answer.take() {
            _ if !is_wanted() => Ready(None),
            None => Pending,
            answer => Ready(answer),
        }).await;
        if let (Some(guard), Some(asked), Some(button)) = (&self.guard, asked, answer.and_then(|i| buttons.get(i))) {
            guard.answered(&asked, button);
        }
        answer
    }
}

/// What a line of text still knows. It never shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Address(u64),
    /// Of a file, in `ls -l`: what it says is rounded, and for people.
    File { size: u64, time: u64 },
}

/// One of the things that go through a pipe.
#[derive(Clone, Debug)]
pub enum Thing {
    Row(Line, Option<Tag>),
    Entry(Found),
    Setting(String, i32),
}

impl Thing {
    /// Bytes it needs, by and large.
    pub fn len(&self) -> usize {
        100 + match self {
            Thing::Row(line, _) => text::bytes(line),
            Thing::Entry(f) => f.path.len() + f.entry.name.len() + size_of_val(f),
            Thing::Setting(name, _) => name.len(),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Thing::Row(line, _) => text::flat(line),
            Thing::Entry(f) => f.entry.name.clone(),
            Thing::Setting(name, value) => format!("{name} {value}"),
        }
    }
}
