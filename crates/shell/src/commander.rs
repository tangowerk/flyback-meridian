//! `mc`: files in two panes, as the Norton Commander had them, and as Guppy has them on a desktop. It is a program on the whole screen like a text
//! adventure: letters in cells, so it looks the same at the device and in a terminal elsewhere.
//!
//! What it does with files are the ways of `cp`, `mv` and `rm`: whenever the power goes or a disk is pulled out, the old file or the new one is
//! there, and what is Flyback's own is guarded by the `World`. All of that goes on beside the panes, see `jobs`.

mod dialog;
mod draw;
pub(crate) mod jobs;
mod pane;

use crate::{
    call::{self, Call, Did},
    commands::{is_script, others},
    expand,
    meant::Perhaps,
    page, parse, path,
    streams::{Files, Hex},
    text,
    work::{Ctx, Found, Out, Res, pause, says},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    rc::Rc,
    string::String,
    sync::Arc,
    vec,
    vec::Vec,
};
use core::{
    cell::Cell,
    future::poll_fn,
    mem::take,
    pin::pin,
    task::{Context, Poll},
};
use dialog::{Choice, Dialog, Said, Then};
use draw::{Hit, Plan, draw, job_words};
use jobs::{Job, Jobs, Packed, Side, Sum, What, count, is_archive, title};
use flyback_files::is_name;
use flyback_home::{Entry, Event, Kind, Zone};
use flyback_tty::{Held, Key, Mouse, MouseAct, MouseButton};
use pane::{Pane, Sort, Spot, UP};

/// Pictures of the screen, at most so often.
const FRAME: u64 = 1_000_000 / 30;
/// Two clicks within this are a double one.
const DOUBLE: u64 = 400_000;
/// A question that nobody waits for doesn't take keys that were meant for something else.
pub const SUDDEN: u64 = 700_000;
/// So often it is looked whether a disk has come or gone.
const WATCH: u64 = 2_000_000;
/// Folders whose sizes are remembered.
const MOST_SUMS: usize = 3000;
/// Names that are compared with a pattern in one turn.
const AT_ONCE: usize = 200;
/// The same where nothing is compared.
const TAKEN: usize = 800;
/// What came out of an archive only to be looked at.
const UNPACKED: &str = "/tmp/files";
const NEW_FOLDER: &str = "New folder";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Help,
    Rename,
    View,
    Edit,
    Copy,
    Move,
    Folder,
    Delete,
    Menu,
    Leave,
    Open,
    Up,
    /// The other pane has the bar.
    Other,
    Swap,
    /// The other pane goes to the same folder.
    Same,
    Reload,
    Hidden,
    Sort(Sort),
    SortBy,
    Mark,
    MarkAll,
    Unmark,
    Invert,
    /// Marks by a pattern, or takes marks away.
    Pattern(bool),
    GoTo,
    Places(usize),
    /// The entry of the list of places.
    Place(usize),
    Jobs,
    Count,
    Pack,
}

/// What stays of it when somebody leaves, until the next time.
#[derive(Clone, Debug)]
pub struct Kept {
    panes: [(String, Sort, bool, Option<String>); 2],
    active: usize,
    hidden: bool,
    /// A script was started from here and has said something: nobody has read it yet.
    waits: bool,
}

pub struct Commander {
    ctx: Ctx,
    panes: [Pane; 2],
    active: usize,
    hidden: bool,
    jobs: Jobs,
    /// Folders by their paths.
    sums: BTreeMap<String, Sum>,
    counting: Option<(String, Rc<Cell<Sum>>, Side<()>)>,
    /// Those that somebody asked for.
    wanted: Vec<String>,
    dialog: Option<Dialog>,
    places: Vec<String>,
    /// Disks and shares, as they were the last time.
    disks: Option<Vec<String>>,
    watching: Option<Side<Vec<String>>>,
    watched: u64,
    note: String,
    zone: Zone,
    plan: Plan,
    changed: bool,
    drawn: u64,
    /// The last key.
    used: u64,
    clicked: Option<(u64, usize, usize)>,
    /// The button of the mouse is held since it was on this row of this pane, and marks (or not) what it goes over.
    drag: Option<(usize, usize, bool)>,
    perhaps: Perhaps<Key>,
    /// A line for the shell, after which it comes back.
    line: Option<String>,
    ends: bool,
    /// It ends as soon as what a stopped job left is taken away.
    stops: bool,
}

/// `folders`: where the panes are to be, else as the last time.
pub async fn run(ctx: &Ctx, folders: Vec<String>) -> Res<()> {
    call::needs_person(ctx, "mc")?;
    let mut paths = Vec::new();
    for typed in &folders {
        paths.push(jobs::is_there(ctx, &ctx.whole(typed)).await?.path);
    }
    let kept = ctx.port.borrow_mut().files.take();
    if kept.as_ref().is_some_and(|k| k.waits) && ctx.ask("Back to the files?".into(), &["Back", "Stay here"]).await != 0 {
        ctx.port.borrow_mut().files = kept.map(|k| Kept { waits: false, ..k });
        return Ok(());
    }
    let mut c = Commander::new(ctx, kept, paths).await;
    ctx.port.borrow_mut().call = Some(Call::of_files());
    c.talk().await;
    (c.note, c.dialog) = (String::new(), None);
    c.show(false);
    ctx.port.borrow_mut().call = None;
    c.leave();
    Ok(())
}

fn size(ctx: &Ctx) -> Plan {
    let port = ctx.port.borrow();
    match port.terminal {
        Some((columns, rows)) => Plan { columns: columns.clamp(32, 132), rows: rows.clamp(12, 60) },
        // As many as the shell has: what is nearer to the edge than those isn't seen on a TV set.
        None => Plan { columns: port.screen.clamp(32, 80), rows: 25 },
    }
}

impl Commander {
    async fn new(ctx: &Ctx, kept: Option<Kept>, paths: Vec<String>) -> Self {
        let zone = ctx.now(|w| w.zone()).await;
        let mut kept = kept.unwrap_or(Kept { panes: [(); 2].map(|_| (ctx.folder.clone(), Sort::Name, false, None)), active: 0, hidden: false, waits: false });
        let here = kept.active;
        // Where the shell is now counts more than where the pane was.
        if paths.is_empty() && !path::same(&kept.panes[here].0, &ctx.folder) {
            kept.panes[here] = (ctx.folder.clone(), kept.panes[here].1, kept.panes[here].2, None);
        }
        for (i, path) in paths.into_iter().take(2).enumerate() {
            kept.panes[(here + i) % 2] = (path, Sort::Name, false, None);
        }
        let panes = kept.panes.map(|(folder, sort, reversed, name)| {
            let mut pane = Pane::new(ctx, Spot::on(folder.clone()), sort, reversed);
            if name.is_some() {
                pane.go(ctx, Spot::on(folder), name);
            }
            pane
        });
        Self {
            ctx: ctx.clone(),
            panes,
            active: here,
            hidden: kept.hidden,
            jobs: Jobs::default(),
            sums: BTreeMap::new(),
            counting: None,
            wanted: Vec::new(),
            dialog: None,
            places: Vec::new(),
            disks: None,
            watching: None,
            watched: 0,
            note: String::new(),
            zone,
            plan: size(ctx),
            changed: true,
            drawn: 0,
            used: 0,
            clicked: None,
            drag: None,
            perhaps: Perhaps::default(),
            line: None,
            ends: false,
            stops: false,
        }
    }

    fn now(&self) -> u64 {
        self.ctx.port.borrow().now
    }

    fn pane(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }

    fn here(&self) -> &Pane {
        &self.panes[self.active]
    }

    /// The shell goes where the pane is, and the next time all is as it was.
    fn leave(&mut self) {
        let of = |p: &Pane| (p.spot.folder.clone(), p.sort, p.reversed, p.spot.inside.as_ref().map(|a| a.file.entry.name.clone()).or(p.entry().map(|e| e.name.clone())));
        let kept = Kept { panes: [of(&self.panes[0]), of(&self.panes[1])], active: self.active, hidden: self.hidden, waits: self.line.is_some() };
        let mut port = self.ctx.port.borrow_mut();
        port.files = Some(kept);
        if let Some(line) = self.line.take() {
            port.follow = vec![line, "mc".into()];
        }
        *self.ctx.moved.borrow_mut() = Some(self.here().spot.folder.clone());
    }

    /// The size of a folder that is being counted.
    fn counting(&self) -> Option<(&str, Sum)> {
        self.counting.as_ref().map(|(path, sum, _)| (&**path, sum.get()))
    }

    fn show(&mut self, open: bool) {
        (self.changed, self.drawn) = (false, self.now());
        let cells = flyback_home::Cells { open, ..draw(self, self.plan) };
        self.ctx.out(Out::Cells(Arc::new(cells)));
    }

    async fn talk(&mut self) {
        loop {
            let plan = size(&self.ctx);
            if plan != self.plan {
                (self.plan, self.changed) = (plan, true);
                let rows = plan.files();
                self.panes.iter_mut().for_each(|p| p.follow(rows));
            }
            if let Some(key) = self.perhaps.due(None, self.now()) {
                (self.used, self.changed) = (self.now(), true);
                self.answer(key).await;
            }
            while !self.ends && self.is_ready() {
                let Some(did) = self.next() else { break };
                (self.used, self.changed) = (self.now(), true);
                match did {
                    None => self.back(),
                    Some(did) => self.did(did).await,
                }
            }
            if self.ctx.port.borrow().deserted && !self.stops {
                // What is at work goes on to its end, but nobody is there to answer.
                let waits = self.jobs.question.is_some() || self.jobs.all.front().is_some_and(|j| j.paused);
                if waits {
                    self.jobs.stop_all(&self.ctx);
                }
                self.stops = waits || !self.jobs.is_busy();
            }
            if self.ends || self.stops && !self.jobs.is_busy() {
                return;
            }
            poll_fn(|context| {
                self.turn(context);
                Poll::Ready(())
            })
            .await;
            if self.changed && self.now() >= self.drawn + FRAME {
                self.show(true);
            }
            pause().await;
        }
    }

    /// Whether a key can count: where the bar is has to be known first. Who doesn't want to wait for a slow disk goes back.
    fn is_ready(&mut self) -> bool {
        if self.dialog.is_some() || !self.here().is_busy() {
            return true;
        }
        let port = &mut *self.ctx.port.borrow_mut();
        if port.call.as_mut().is_some_and(Call::wants_out) {
            let pane = &mut self.panes[self.active];
            if pane.give_up() {
                (self.note, self.changed) = ("Stays here".into(), true);
            }
        }
        false
    }

    /// The outer `None`: nothing. The inner one: back, by a controller.
    fn next(&self) -> Option<Option<Did>> {
        let mut port = self.ctx.port.borrow_mut();
        let call = port.call.as_mut()?;
        if call.takes_menu() { Some(None) } else { call.next().map(Some) }
    }

    /// All that goes on by itself.
    fn turn(&mut self, context: &mut Context) {
        for p in &mut self.panes {
            if p.turn(&self.ctx, context, self.hidden, &self.sums) {
                p.follow(self.plan.files());
                self.changed = true;
            }
        }
        let was = self.jobs.all.len();
        self.jobs.turn(&self.ctx, context);
        self.changed |= was > 0;
        self.look_at_jobs();
        self.count(context);
        self.watch(context);
    }

    fn look_at_jobs(&mut self) {
        for ended in take(&mut self.jobs.ended) {
            let what = &ended.job.what;
            let changed: BTreeSet<&str> = [&*ended.job.origin, &*ended.job.to].into();
            self.sums.retain(|p, _| !changed.iter().any(|c| !c.is_empty() && (path::inside(c, p).is_some() || path::inside(p, c).is_some())));
            // Else a copy that was begun would count.
            self.counting = None;
            if ended.wrong || self.now() >= ended.job.begun + crate::LENGTHY {
                self.ctx.port.borrow_mut().event = Some(if ended.wrong { Event::Error } else { Event::Done });
            }
            if ended.wrong {
                self.dialog = Some(Dialog { since: Some(self.used), ..Dialog::new(what.name(), ended.words, &["Good"], Then::Nothing) });
            } else {
                self.note = ended.words;
            }
            self.reload();
        }
        if matches!(&self.dialog, Some(d) if d.then == Then::Jobs) {
            self.dialog = self.jobs_dialog();
        }
        if let Some((words, buttons)) = &self.jobs.question
            && self.dialog.as_ref().is_none_or(|d| d.then == Then::Jobs)
        {
            let buttons: Vec<&str> = buttons.iter().map(|b| &**b).collect();
            let mut d = Dialog::new(self.jobs.all.front().map_or("", |j| j.what.name()), words.clone(), &buttons, Then::Job);
            // Nothing is lost by the second one.
            d.at = buttons.iter().position(|b| *b == "Keep").unwrap_or(0);
            d.since = Some(self.now());
            (self.dialog, self.changed) = (Some(d), true);
        }
    }

    fn reload(&mut self) {
        self.panes.iter_mut().filter(|p| p.spot.inside.is_none()).for_each(|p| p.reload(&self.ctx, None));
    }

    /// Sizes of folders, one after the other: first those in sight.
    fn count(&mut self, context: &mut Context) {
        if let Some((path, sum, side)) = &mut self.counting {
            let before = sum.get();
            if side.turn(&self.ctx, context).is_ready() {
                if self.sums.len() >= MOST_SUMS {
                    self.sums.clear();
                }
                self.sums.insert(take(path), sum.get());
                self.counting = None;
                self.changed = true;
                if self.wanted.is_empty() {
                    self.panes.iter_mut().filter(|p| p.sort == Sort::Size && !p.is_busy()).for_each(|p| p.arrange(false));
                }
            } else if sum.get() != before {
                self.changed = true;
            }
            return;
        }
        // Whoever copies wants that to be quick.
        if self.panes.iter().any(Pane::is_busy) || self.jobs.is_busy() {
            return;
        }
        let Some(path) = self.wanted.pop().or_else(|| self.uncounted()) else { return };
        let sum: Rc<Cell<Sum>> = Rc::default();
        let (mine, start) = (sum.clone(), Found::new(path.clone(), flyback_home::Entry { name: String::new(), kind: Kind::Folder, size: 0, time: 0 }));
        self.counting = Some((path, sum, Side::new(&self.ctx, async move |ctx: Ctx| count(&ctx, &[start], &mine).await)));
    }

    fn uncounted(&mut self) -> Option<String> {
        let files = self.plan.files();
        for side in [self.active, 1 - self.active] {
            let p = &mut self.panes[side];
            // What is far away is only counted if somebody wants it, and what isn't really on a disk never.
            if p.spot.inside.is_some() || path::inside(&p.spot.folder, "/net").is_some() || path::same(&p.spot.folder, "/open") {
                continue;
            }
            let to_do = |p: &Pane, i: usize| {
                let e = p.entry_at(i).filter(|e| e.kind == Kind::Folder)?;
                let path = p.path_of(e);
                let is_real = p.spot.folder != "/" || flyback_home::places::USERS.iter().any(|u| path::same(u, &path));
                (is_real && !self.sums.contains_key(&path)).then_some(path)
            };
            if let Some(path) = (p.top..p.top + files).find_map(|i| to_do(p, i)) {
                return Some(path);
            }
            let end = p.view.len().min(p.counted + 50);
            let found = (p.counted..end).find_map(|i| Some((i, to_do(p, i)?)));
            p.counted = found.as_ref().map_or(end, |(i, _)| *i);
            if let Some((_, path)) = found {
                return Some(path);
            }
            if end < p.view.len() {
                return None;
            }
        }
        None
    }

    /// Disks come and go.
    fn watch(&mut self, context: &mut Context) {
        if let Some(side) = &mut self.watching {
            let Poll::Ready(disks) = side.turn(&self.ctx, context) else { return };
            (self.watching, self.watched) = (None, self.now());
            let is_new = self.disks.as_ref().is_some_and(|d| *d != disks);
            self.disks = Some(disks);
            if is_new {
                for p in self.panes.iter_mut().filter(|p| p.spot.inside.is_none() && ["/usb", "/net", "/"].iter().any(|f| path::inside(&p.spot.folder, f).is_some_and(|r| *f != "/" || r.is_empty()))) {
                    p.reload(&self.ctx, None);
                }
            }
        } else if self.disks.is_none() || self.now() >= self.watched + WATCH {
            self.watching = Some(Side::new(&self.ctx, async move |ctx: Ctx| others(&ctx).await));
        }
    }

    /// Waits for something, and what goes on beside it goes on.
    async fn beside<T>(&mut self, what: impl Future<Output = T>) -> T {
        let mut what = pin!(what);
        poll_fn(|context| {
            self.jobs.turn(&self.ctx, context);
            what.as_mut().poll(context)
        })
        .await
    }

    async fn did(&mut self, did: Did) {
        match did {
            Did::Mouse(mouse) => self.mouse(mouse).await,
            Did::Key(key, held) => {
                let now = self.now();
                if let Some(key) = self.perhaps.due(Some(key), now) {
                    self.answer(key).await;
                }
                // What is typed into a line may repeat.
                let answers = self.dialog.as_ref().is_some_and(|d| key == Key::Enter || d.field.is_none() && matches!(key, Key::Char(_)));
                if self.dialog.is_none() {
                    self.key(key, held).await;
                } else if !answers || self.perhaps.counts(key, held.how, now) {
                    self.answer(key).await;
                }
            }
        }
    }

    /// Of a controller: out of the box, out of the folder, and at the top out of the program.
    fn back(&mut self) {
        if self.dialog.is_some() {
            return self.refuse();
        }
        self.note.clear();
        if !self.here().filter.is_empty() {
            return self.filter(String::new());
        }
        if !self.up() {
            self.end();
        }
    }

    /// False: there is nothing above.
    fn up(&mut self) -> bool {
        let Some((spot, name)) = self.here().spot.above() else { return false };
        self.go(spot, Some(name));
        true
    }

    fn go(&mut self, spot: Spot, name: Option<String>) {
        let ctx = self.ctx.clone();
        self.pane().trouble = None;
        self.pane().go(&ctx, spot, name);
    }

    fn filter(&mut self, word: String) {
        let first = !word.is_empty();
        self.pane().filter = word;
        self.pane().arrange(first);
    }

    async fn key(&mut self, key: Key, held: Held) {
        let rows = self.plan.files();
        self.note.clear();
        self.pane().trouble = None;
        let bare = self.here().filter.is_empty();
        let act = match key {
            Key::F(n) if held.alt => match n {
                1 | 2 => Act::Places(n as usize - 1),
                _ => return,
            },
            Key::F(n @ 1..=10) => [Act::Help, Act::Rename, Act::View, Act::Edit, Act::Copy, Act::Move, Act::Folder, Act::Delete, Act::Menu, Act::Leave][n as usize - 1],
            Key::Char(c) if held.ctrl => match c.to_ascii_lowercase() {
                'u' => Act::Swap,
                'r' => Act::Reload,
                'h' => Act::Hidden,
                'j' => Act::Jobs,
                'a' => Act::MarkAll,
                's' => Act::SortBy,
                'c' => Act::Leave,
                _ => return,
            },
            Key::Char(_) if held.alt => return,
            Key::Char(' ') if bare => Act::Mark,
            Key::Char('+') if bare => Act::Pattern(true),
            Key::Char('-') if bare => Act::Pattern(false),
            Key::Char('*') if bare => Act::Invert,
            Key::Char('=') if bare => Act::Same,
            Key::Char('/' | '~') if bare => {
                self.act(Act::GoTo).await;
                if let (Some(Dialog { field: Some(field), .. }), Key::Char(c)) = (&mut self.dialog, key) {
                    *field = dialog::Field { text: vec![c], cursor: 1, fresh: false };
                }
                return;
            }
            Key::Char(c) => {
                let word = format!("{}{c}", self.here().filter);
                return self.filter(word);
            }
            Key::Backspace if !bare => {
                let mut word = self.here().filter.clone();
                word.pop();
                return self.filter(word);
            }
            Key::Backspace => Act::Up,
            Key::Escape if !bare => return self.filter(String::new()),
            Key::Escape => Act::Leave,
            Key::Enter => Act::Open,
            Key::Tab => Act::Other,
            Key::Insert => Act::Mark,
            Key::Delete => Act::Delete,
            Key::Up => return self.pane().step(-1, rows),
            Key::Down => return self.pane().step(1, rows),
            Key::PageUp | Key::Left => return self.pane().step(-(rows as isize - 1), rows),
            Key::PageDown | Key::Right => return self.pane().step(rows as isize - 1, rows),
            Key::Home => return self.pane().step(isize::MIN / 2, rows),
            Key::End => return self.pane().step(isize::MAX / 2, rows),
            _ => return,
        };
        self.act(act).await;
    }

    /// Only files of the card or a disk can be changed.
    fn is_fixed(&mut self) -> bool {
        let is = self.here().spot.inside.is_some();
        if is {
            self.note = "Nothing can be changed in an archive. F5 copies out of it".into();
        }
        is
    }

    fn say(&mut self, title: &str, words: impl Into<String>) {
        self.dialog = Some(Dialog::new(title, words, &["Good"], Then::Nothing));
    }

    async fn act(&mut self, act: Act) {
        let rows = self.plan.files();
        match act {
            Act::Help => self.say("Help", HELP),
            Act::Menu => self.menu(),
            Act::Leave => self.end(),
            Act::Up => _ = self.up(),
            Act::Other => self.active = 1 - self.active,
            Act::Swap => self.panes.swap(0, 1),
            Act::Same => {
                let spot = self.here().spot.clone();
                self.panes[1 - self.active].go(&self.ctx, spot, None);
            }
            Act::Reload => {
                self.sums.clear();
                self.counting = None;
                self.reload();
            }
            Act::Hidden => {
                self.hidden = !self.hidden;
                self.panes.iter_mut().for_each(|p| p.arrange(false));
                self.note = if self.hidden { "Hidden ones are shown, too" } else { "Hidden ones aren't shown" }.into();
            }
            Act::SortBy => {
                let p = self.here();
                let list = Sort::ALL.iter().map(|(sort, name)| Choice { name: format!("by {name}"), note: if p.sort != *sort { "" } else if p.reversed { "▲" } else { "▼" }.into(), act: Act::Sort(*sort) });
                self.dialog = Some(Dialog::list("Order", list.collect()));
            }
            Act::Sort(sort) => {
                let p = self.pane();
                (p.sort, p.reversed) = (sort, p.sort == sort && !p.reversed);
                p.arrange(false);
            }
            Act::Mark => {
                let p = self.pane();
                p.mark(p.cursor, None);
                p.step(1, rows);
            }
            Act::MarkAll => self.mark(Some(true), None).await,
            Act::Invert => self.mark(None, None).await,
            Act::Unmark => self.pane().unmark(),
            Act::Pattern(on) => {
                let words = if on { "Which ones? * stands for anything" } else { "Which ones not? * stands for anything" };
                let ending = self.here().entry().and_then(|e| Some(e.name.rsplit_once('.')?.1.into())).map_or("*".into(), |e: String| format!("*.{e}"));
                self.dialog = Some(Dialog::typed(if on { "Mark" } else { "Unmark" }, words, &ending, if on { "Mark" } else { "Unmark" }, Then::Mark(on)));
            }
            Act::GoTo => {
                let folder = self.here().spot.shown();
                self.dialog = Some(Dialog::typed("Go to", "Which folder?", &folder, "Go", Then::GoTo));
            }
            Act::Places(side) => self.list_places(side).await,
            Act::Place(n) => {
                if let Some(path) = self.places.get(n).cloned() {
                    self.go(Spot::on(path), None);
                }
            }
            Act::Jobs => {
                self.dialog = self.jobs_dialog();
                if self.dialog.is_none() {
                    self.note = "Nothing is copied or moved".into();
                }
            }
            Act::Count => {
                let p = self.here();
                let folders: Vec<String> = p.chosen().filter(|e| e.kind == Kind::Folder).map(|e| p.path_of(e)).collect();
                if folders.is_empty() || p.spot.inside.is_some() {
                    self.note = "Which folder?".into();
                } else {
                    folders.iter().for_each(|f| _ = self.sums.remove(f));
                    self.wanted.extend(folders);
                }
            }
            Act::Open => self.open().await,
            Act::View => self.view().await,
            Act::Edit => {
                if self.is_fixed() {
                    return;
                }
                let p = self.here();
                match p.entry() {
                    Some(e) if e.kind != Kind::Folder => {
                        let path = p.path_of(e);
                        let ctx = self.ctx.clone();
                        self.lend(async move { page::edit(&ctx, &path, false).await }).await;
                        self.reload();
                    }
                    _ => self.note = "Which file?".into(),
                }
            }
            Act::Copy | Act::Move | Act::Pack => self.ask_where(act),
            Act::Rename => {
                if self.is_fixed() {
                    return;
                }
                let Some(name) = self.here().entry().map(|e| e.name.clone()) else { return };
                self.dialog = Some(Dialog::typed("Rename", format!("{name}: the new name?"), &name, "Rename", Then::Rename));
            }
            Act::Folder => {
                if !self.is_fixed() {
                    self.dialog = Some(Dialog::typed("New folder", "Its name?", &self.free_name(NEW_FOLDER), "Make", Then::Folder));
                }
            }
            Act::Delete => {
                if self.is_fixed() {
                    return;
                }
                let chosen: Vec<&Entry> = self.here().chosen().collect();
                let words = match &chosen[..] {
                    [] => return self.note = "Nothing is marked".into(),
                    [e] if e.kind == Kind::Folder => format!("Delete the folder {}?", e.name),
                    [e] => format!("Delete {}?", e.name),
                    all => match all.iter().filter(|e| e.kind == Kind::Folder).count() {
                        0 => format!("Delete these {} files?", all.len()),
                        n => format!("Delete these {}, {} among them?", all.len(), text::count(n, "folder")),
                    },
                };
                self.dialog = Some(Dialog::new("Delete", words, &["Delete", "Keep"], Then::Delete));
            }
        }
    }

    /// A name that nothing has here, for whoever can't type one.
    fn free_name(&self, name: &str) -> String {
        let is_free = |new: &str| !self.here().all.iter().any(|e| path::same(&e.name, new));
        (1..100).map(|n| if n == 1 { name.into() } else { format!("{name} {n}") }).find(|n: &String| is_free(n)).unwrap_or_else(|| name.into())
    }

    fn ask_where(&mut self, act: Act) {
        if act != Act::Copy && self.is_fixed() {
            return;
        }
        let chosen: Vec<&Entry> = self.here().chosen().collect();
        if chosen.is_empty() {
            self.note = "Nothing is marked".into();
            return;
        }
        let other = &self.panes[1 - self.active].spot;
        if other.inside.is_some() {
            self.note = "Nothing can be copied into an archive. F9 packs a new one".into();
            return;
        }
        let what = title(chosen.len(), chosen[0]);
        let folder = path::shown(&other.folder);
        let folder = if folder.ends_with('/') { folder } else { folder + "/" };
        self.dialog = Some(match act {
            Act::Copy => Dialog::typed("Copy", format!("Copy {what} to:"), &folder, "Copy", Then::Copy),
            Act::Move => Dialog::typed("Move", format!("Move {what} to:"), &folder, "Move", Then::Move),
            _ => {
                let name = match &chosen[..] {
                    [one] => one.name.rsplit_once('.').filter(|(stem, _)| one.kind != Kind::Folder && !stem.is_empty()).map_or(&*one.name, |(stem, _)| stem).into(),
                    _ => String::from(path::name(&self.here().spot.folder)),
                };
                let name = if name.is_empty() { "files".into() } else { name };
                Dialog::typed("Pack", format!("Pack {what} into:"), &format!("{folder}{name}.zip"), "Pack", Then::Pack)
            }
        });
    }

    fn end(&mut self) {
        if self.jobs.is_busy() {
            let words = format!("{} isn't finished. What is copied stays.", self.jobs.all.front().map_or("Something".into(), |j| format!("{} {}", j.what.name(), j.title)));
            self.dialog = Some(Dialog::new("End", words, &["Stay", "Stop it and end"], Then::Leave));
        } else {
            self.ends = true;
        }
    }

    fn menu(&mut self) {
        let is_folder = self.here().entry().is_some_and(|e| e.kind == Kind::Folder);
        let side = self.active;
        let all: [(&str, &str, Act); 23] = [
            ("Copy...", "F5", Act::Copy),
            ("Move...", "F6", Act::Move),
            ("Delete...", "F8", Act::Delete),
            ("Mark", "Space", Act::Mark),
            ("Mark all", "Ctrl+A", Act::MarkAll),
            ("Take the marks away", "", Act::Unmark),
            ("Mark by a pattern...", "+", Act::Pattern(true)),
            ("Rename...", "F2", Act::Rename),
            ("New folder...", "F7", Act::Folder),
            ("Pack as .zip...", "", Act::Pack),
            ("View", "F3", Act::View),
            ("Edit", "F4", Act::Edit),
            ("Places...", if side == 0 { "Alt+F1" } else { "Alt+F2" }, Act::Places(side)),
            ("Go to a folder...", "/", Act::GoTo),
            ("Other side to this folder", "=", Act::Same),
            ("Change the sides", "Ctrl+U", Act::Swap),
            ("Order...", "Ctrl+S", Act::SortBy),
            ("What goes on...", "Ctrl+J", Act::Jobs),
            ("Count this folder", "", Act::Count),
            (if self.hidden { "Leave out hidden ones" } else { "Show hidden ones" }, "Ctrl+H", Act::Hidden),
            ("Read again", "Ctrl+R", Act::Reload),
            ("Help", "F1", Act::Help),
            ("End", "F10", Act::Leave),
        ];
        let list = all.into_iter().filter(|(.., act)| match act {
            Act::Edit => !is_folder,
            Act::Count => is_folder,
            _ => true,
        });
        self.dialog = Some(Dialog::list("Files", list.map(|(name, note, act)| Choice { name: name.into(), note: note.into(), act }).collect()));
    }

    async fn list_places(&mut self, side: usize) {
        self.active = side;
        let ctx = self.ctx.clone();
        let disks = self.beside(async move { others(&ctx).await }).await;
        let mut all = vec![("Card".into(), "/".into())];
        all.extend(disks.into_iter().map(|p| (String::from(path::name(&p)), p)));
        all.extend(["/games", "/home", "/music", "/pictures", "/saves"].map(|p| (String::from(path::name(p)), String::from(p))));
        let list = all.iter().enumerate().map(|(i, (name, path))| Choice { name: name.clone(), note: path.clone(), act: Act::Place(i) }).collect();
        self.places = all.into_iter().map(|p| p.1).collect();
        self.dialog = Some(Dialog::list("Places", list));
    }

    /// `how`: marks, takes away, or turns round.
    async fn mark(&mut self, how: Option<bool>, pattern: Option<&str>) {
        let pattern: Option<Vec<(char, bool)>> = pattern.map(|p| p.chars().map(|c| (c, false)).collect());
        let rows = self.here().view.len();
        for at in (0..rows).step_by(AT_ONCE) {
            // Folders only if somebody means them: a pattern is about files.
            self.pane().mark_all(at..at + AT_ONCE, how, |e| pattern.as_ref().is_none_or(|p| e.kind != Kind::Folder && expand::matches(p, &e.name.chars().collect::<Vec<_>>(), true)));
            self.beside(pause()).await;
        }
        self.pane().sum_up();
    }

    fn jobs_dialog(&self) -> Option<Dialog> {
        let job = self.jobs.all.front()?;
        let mut words = job_words(job, self.plan.columns.min(60) - 8);
        for job in self.jobs.all.iter().skip(1).take(5) {
            words.push(format!("then: {} {}", job.what.name(), crate::fit::middle(&job.title, 24)));
        }
        let at = self.dialog.as_ref().filter(|d| d.then == Then::Jobs).map_or(0, |d| d.at);
        let mut dialog = Dialog::new("What goes on", "", &["Go on beside", if job.paused { "Continue" } else { "Pause" }, "Stop"], Then::Jobs);
        (dialog.words, dialog.at) = (words, at);
        Some(dialog)
    }

    fn refuse(&mut self) {
        let Some(d) = self.dialog.take() else { return };
        if d.then == Then::Job {
            // The last one always is the one that changes the least: keep it, or stop.
            let last = d.buttons.iter().position(|b| b == "Keep" || b == "Stop").unwrap_or(0);
            self.jobs.answer(last);
        }
    }

    async fn answer(&mut self, key: Key) {
        let now = self.now();
        let Some(d) = &mut self.dialog else { return };
        if d.since.is_some_and(|since| now < since + SUDDEN) {
            return;
        }
        match d.key(key) {
            Said::Nothing => (),
            Said::No => self.refuse(),
            Said::Yes(at) => self.said(at).await,
        }
    }

    async fn said(&mut self, at: usize) {
        let Some(d) = self.dialog.take() else { return };
        let typed = d.field.as_ref().map(|f| f.text()).unwrap_or_default();
        let typed = typed.trim();
        if d.field.is_some() && (at > 0 || typed.is_empty()) {
            return;
        }
        match d.then {
            Then::Nothing => (),
            Then::Do => {
                if let Some(c) = d.list.get(at) {
                    // Boxed: a list may lead to the next one.
                    alloc::boxed::Box::pin(self.act(c.act)).await;
                }
            }
            Then::Job => self.jobs.answer(at),
            Then::Jobs => match at {
                0 => (),
                1 => {
                    if let Some(job) = self.jobs.all.front_mut() {
                        job.paused = !job.paused;
                    }
                }
                _ => self.jobs.stop(&self.ctx, 0),
            },
            Then::Leave => {
                if at == 1 {
                    self.jobs.stop_all(&self.ctx);
                    self.stops = true;
                }
            }
            Then::Mark(on) => self.mark(Some(on), Some(typed)).await,
            Then::GoTo => {
                let to = path::whole(&self.here().spot.folder, typed);
                self.go(Spot::on(to), None);
            }
            Then::Copy | Then::Move | Then::Pack => self.send(d.then, typed).await,
            Then::Rename => self.rename(typed).await,
            Then::Folder => {
                let folder = self.here().spot.folder.clone();
                if !is_name(typed) {
                    return self.say("New folder", format!("{typed}: no folder can have this name"));
                }
                let (ctx, to) = (self.ctx.clone(), path::join(&folder, typed));
                let made = self.beside(async { ctx.make_folder(&to).await.map_err(|f| says(&to, &f)) }).await;
                match made {
                    Ok(()) => {
                        self.reload();
                        self.panes[self.active].reload(&ctx, Some(typed.into()));
                    }
                    Err(why) => self.say("New folder", why),
                }
            }
            Then::Delete if at == 0 => self.delete().await,
            Then::DeleteAll if at == 0 => self.remove().await,
            Then::Delete | Then::DeleteAll => (),
        }
    }

    async fn rename(&mut self, name: &str) {
        let p = self.here();
        let Some(e) = p.entry() else { return };
        let (from, to) = (p.path_of(e), path::join(&p.spot.folder, name));
        if from == to {
            return;
        }
        if !is_name(name) {
            return self.say("Rename", format!("{name}: nothing can have this name"));
        }
        let ctx = self.ctx.clone();
        let done = self
            .beside(async {
                // Another way to write the same name is no other file.
                if !path::same(&from, &to) && ctx.look(&to).await?.is_some() {
                    return Err(format!("{name} is there already"));
                }
                ctx.rename(&from, &to).await
            })
            .await;
        match done {
            Ok(()) => {
                self.reload();
                self.panes[self.active].reload(&ctx, Some(name.into()));
            }
            Err(why) => self.say("Rename", why),
        }
    }

    /// Folders that aren't empty are asked for once more, with what is in them.
    async fn delete(&mut self) {
        let p = self.here();
        let folders: Vec<Found> = p.chosen().filter(|e| e.kind == Kind::Folder).map(|e| Found::new(p.path_of(e), e.clone())).collect();
        if folders.is_empty() {
            return self.remove().await;
        }
        let ctx = self.ctx.clone();
        let sum = Cell::new(Sum::default());
        let end = self.now() + 2_000_000;
        let whole = {
            let mut counts = pin!(count(&ctx, &folders, &sum));
            let now = ctx.port.clone();
            self.beside(poll_fn(move |context| match counts.as_mut().poll(context) {
                Poll::Ready(()) => Poll::Ready(true),
                // Nobody has to know it that exactly.
                Poll::Pending if now.borrow().now > end => Poll::Ready(false),
                Poll::Pending => Poll::Pending,
            }))
            .await
        };
        let sum = sum.get();
        if whole && sum.files == 0 {
            return self.remove().await;
        }
        let more = if whole { "" } else { "more than " };
        let (what, have) = match &folders[..] {
            [one] => (format!("The folder {}", one.entry.name), "has"),
            all => (format!("These {} folders", all.len()), "have"),
        };
        let words = format!("{what} {have} {more}{} in {}, {}. All of it goes away for good.", text::count(sum.files, "file"), if folders.len() == 1 { "it" } else { "them" }, text::size(sum.bytes));
        let mut d = Dialog::new("Delete", words, &["Delete all of it", "Keep"], Then::DeleteAll);
        d.at = 1;
        self.dialog = Some(d);
    }

    async fn remove(&mut self) {
        let from = self.gather().await;
        self.begin(What::Delete, from, String::new(), true);
    }

    /// All that is chosen, some of it in each turn.
    async fn gather(&mut self) -> Vec<Found> {
        let mut from = Vec::new();
        for start in (0..self.here().all.len()).step_by(TAKEN) {
            if start > 0 {
                self.beside(pause()).await;
            }
            self.here().chosen_in(start..start + TAKEN, &mut from);
        }
        from
    }

    fn begin(&mut self, what: What, from: Vec<Found>, to: String, is_folder: bool) {
        let Some(first) = from.first() else { return };
        let job = Job::new(what, title(from.len(), &first.entry), from, to, is_folder);
        self.pane().unmark();
        self.jobs.all.push_back(job);
    }

    /// Copies, moves or packs what is chosen: into a folder, or one of them to a new name.
    async fn send(&mut self, then: Then, typed: &str) {
        let (from, spot) = (self.gather().await, self.here().spot.clone());
        let to = path::whole(&spot.folder, typed);
        let ctx = self.ctx.clone();
        let name = if then == Then::Copy { "Copy" } else if then == Then::Move { "Move" } else { "Pack" };
        let there = match self.beside(ctx.look(&to)).await {
            Ok(there) => there,
            Err(why) => return self.say(name, why),
        };
        let is_folder = there.as_ref().is_some_and(Found::is_folder);
        if then == Then::Pack {
            if is_folder {
                return self.say(name, format!("{}: is a folder", path::shown(&to)));
            }
            return self.begin(What::Pack, from, to, false);
        }
        if !is_folder && (from.len() > 1 || typed.ends_with('/') || spot.inside.is_some()) {
            return self.say(name, format!("{}: there is no such folder. F7 makes one", path::shown(&to)));
        }
        let to = there.map_or(to, |t| t.path);
        let what = match (&spot.inside, then) {
            (Some(a), _) => What::Unpack(Packed { file: a.file.clone(), is_tar: a.is_tar, base: a.base.clone(), names: from.iter().map(|f| format!("{}{}", a.base, f.entry.name)).collect() }),
            (None, Then::Move) => What::Move,
            _ => What::Copy,
        };
        self.begin(what, from, to, is_folder);
    }

    /// Something else has the screen until it ends: a text, a story, a game.
    async fn lend(&mut self, what: impl Future<Output = Res<()>>) {
        let call = self.ctx.port.borrow_mut().call.take();
        let done = self.beside(what).await;
        self.ctx.port.borrow_mut().call = call;
        self.changed = true;
        if let Err(why) = done {
            self.say("That didn't work", why);
        }
    }

    async fn open(&mut self) {
        let p = self.here();
        let Some(e) = p.entry() else {
            _ = self.up();
            return;
        };
        if e.kind == Kind::Folder {
            let spot = p.spot.below(&e.name);
            return self.go(spot, None);
        }
        let Some(found) = self.taken_out().await else { return };
        let name = &found.entry.name;
        let is_game = matches!(found.entry.kind, Kind::Game | Kind::State);
        if crate::story::is_one(&found) && is_game {
            let ctx = self.ctx.clone();
            self.lend(async move { crate::errand::here::story(&ctx, &found).await }).await;
        } else if is_game || flyback_systems::has_ending(name, "app") {
            let (ctx, path) = (self.ctx.clone(), found.path.clone());
            // While it is in front nothing here runs, and then it goes on from this line.
            let done = self.beside(async move { ctx.world(move |w| w.start(&path)).await.map_err(|f| says(&found.path, &f)) }).await;
            self.changed = true;
            match done {
                Ok(()) => self.reload(),
                Err(why) => self.say("That didn't work", why),
            }
        } else if is_script(name) {
            if self.jobs.is_busy() {
                self.note = "Something is still copied: a script has to wait for that".into();
                return;
            }
            // It may say and ask anything: it gets the shell for it.
            (self.line, self.ends) = (Some(format!("sh {}", parse::quote(&found.path, false))), true);
        } else if is_archive(name).is_some() && self.here().spot.inside.is_none() {
            self.go(Spot::on(found.path), None);
        } else {
            self.read(found).await;
        }
    }

    /// F3: what is in it, whatever else it is.
    async fn view(&mut self) {
        let p = self.here();
        let Some(e) = p.entry() else { return };
        if e.kind == Kind::Folder {
            return alloc::boxed::Box::pin(self.act(Act::Count)).await;
        }
        if is_archive(&e.name).is_some() && p.spot.inside.is_none() {
            let to = p.path_of(e);
            return self.go(Spot::on(to), None);
        }
        if let Some(found) = self.taken_out().await {
            self.read(found).await;
        }
    }

    async fn read(&mut self, found: Found) {
        let ctx = self.ctx.clone();
        let columns = self.plan.columns;
        self.lend(async move {
            let name = found.entry.name.clone();
            let head = ctx.read(&found.path, 0, 1024).await?;
            let bytes = Files::large(&ctx, &found)?;
            let input = if crate::streams::is_binary(&head) { Hex::on(bytes, columns, false) } else { Files::of(&ctx, vec![found])? };
            crate::less::less(&ctx, name, input, crate::less::How::default()).await
        })
        .await;
        self.ctx.port.borrow_mut().reads.clear();
    }

    /// The file that has the bar. One in an archive has to come out of it first.
    async fn taken_out(&mut self) -> Option<Found> {
        let p = self.here();
        let e = p.entry()?.clone();
        let Some(a) = p.spot.inside.clone() else { return Some(Found::new(p.path_of(&e), e)) };
        self.note = format!("{} is unpacked...", e.name);
        self.show(true);
        let (ctx, name) = (self.ctx.clone(), format!("{}{}", a.base, e.name));
        let done = self
            .beside(async {
                let to = path::join(UNPACKED, &e.name);
                if ctx.look(&to).await?.is_some() {
                    ctx.remove(&to).await?;
                }
                crate::unzip::way(&ctx, UNPACKED, &mut String::new()).await?;
                jobs::unpack(&ctx, Packed { file: a.file.clone(), is_tar: a.is_tar, base: a.base.clone(), names: vec![name] }, UNPACKED.into()).await?;
                ctx.find(&to).await
            })
            .await;
        self.note.clear();
        // It said how far it was, and nobody wants to read that.
        self.ctx.port.borrow_mut().out.retain(|o| !matches!(o, Out::Status(_)));
        self.changed = true;
        done.map_err(|why| self.say("That didn't work", why)).ok()
    }

    async fn mouse(&mut self, mouse: Mouse) {
        let hit = self.plan.hit(mouse.row, mouse.column, self.active, self.dialog.as_ref());
        let now = self.now();
        let rows = self.plan.files();
        if self.dialog.is_some() {
            return self.point(mouse, hit).await;
        }
        match (mouse.act, hit) {
            (MouseAct::Wheel { up }, _) => self.pane().step(if up { -3 } else { 3 }, rows),
            (MouseAct::Down(button), Hit::Row(side, row)) => {
                self.note.clear();
                (self.active, self.panes[side].trouble) = (side, None);
                let row = self.panes[side].top + row;
                let p = &mut self.panes[side];
                if row >= p.view.len() {
                    if button == MouseButton::Right {
                        self.menu();
                    }
                    return;
                }
                p.cursor = row;
                match button {
                    MouseButton::Left => {
                        let twice = self.clicked.take().is_some_and(|(then, s, r)| (s, r) == (side, row) && now < then + DOUBLE);
                        if twice {
                            return self.open().await;
                        }
                        self.clicked = Some((now, side, row));
                        // With Ctrl one after the other, else from here on, if the mouse moves.
                        if mouse.held.ctrl {
                            self.panes[side].mark(row, None);
                        } else {
                            let is_marked = p.view.get(row).is_some_and(|v| *v != UP && p.marks.get(*v as usize) == Some(&true));
                            self.drag = Some((side, row, !is_marked));
                        }
                    }
                    MouseButton::Middle => self.panes[side].mark(row, None),
                    MouseButton::Right => self.menu(),
                }
            }
            (MouseAct::Move(Some(MouseButton::Left)), Hit::Row(side, row)) => {
                if let Some((from, last, on)) = self.drag.filter(|d| d.0 == side) {
                    let p = &mut self.panes[side];
                    let row = (p.top + row).min(p.view.len().saturating_sub(1));
                    if row != last || self.clicked.is_none() {
                        (last.min(row)..=last.max(row)).for_each(|r| p.mark(r, Some(on)));
                        p.cursor = row;
                        (self.drag, self.clicked) = (Some((from, row, on)), None);
                    }
                }
            }
            (MouseAct::Up(_), _) => self.drag = None,
            (MouseAct::Down(MouseButton::Left), Hit::Title(side)) => self.act(Act::Places(side)).await,
            (MouseAct::Down(MouseButton::Left), Hit::Sort(side, sort)) => {
                self.active = side;
                self.act(Act::Sort(sort)).await;
            }
            (MouseAct::Down(MouseButton::Left), Hit::Key(act)) => {
                self.note.clear();
                self.act(act).await;
            }
            (MouseAct::Down(MouseButton::Left), Hit::Below) => {
                // Without a job the line names the other side.
                let act = if !self.jobs.all.is_empty() { Act::Jobs } else if self.plan.is_wide() { return } else { Act::Other };
                self.act(act).await;
            }
            (MouseAct::Down(MouseButton::Right), _) => self.menu(),
            _ => (),
        }
    }

    /// The mouse, while there is a box.
    async fn point(&mut self, mouse: Mouse, hit: Hit) {
        let Some(d) = &mut self.dialog else { return };
        match (mouse.act, hit) {
            (MouseAct::Wheel { up }, _) if !d.list.is_empty() => d.at = d.at.saturating_add_signed(if up { -1 } else { 1 }).min(d.list.len() - 1),
            (MouseAct::Move(_), Hit::Choice(at) | Hit::Button(at)) => d.at = at,
            (MouseAct::Down(MouseButton::Left), Hit::Choice(at) | Hit::Button(at)) => self.said(at).await,
            // Beside a list is the same as back; a question wants an answer.
            (MouseAct::Down(_), Hit::Dialog(false)) if !d.list.is_empty() => self.refuse(),
            (MouseAct::Down(MouseButton::Right), _) => self.refuse(),
            _ => (),
        }
    }
}

const HELP: &str = "Enter opens a folder, an archive, a game, a text; Backspace goes up. Tab: the other side.
Letters find names, Escape ends that. / or ~ goes to a folder.
Space or Insert marks, + and - by a pattern, * turns all round.
F5 copies, F6 moves to the other side. Ctrl+J shows how far that is.
Alt+F1, Alt+F2: disks and shares for the left and the right.
Ctrl+U changes the sides, = opens the same folder there.
Ctrl+S order, Ctrl+H hidden ones, Ctrl+R reads again.
Controller: A opens, B goes up, X marks, Y is the menu, L and R change the side.";
