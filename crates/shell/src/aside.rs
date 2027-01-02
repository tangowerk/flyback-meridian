//! Programs of the shell that have the screen for themselves (a text adventure, `edit`, `mc`, `irc` ...) are switched like games: with Super+Tab one goes from
//! one to the next, and with Super+Escape to the prompt and back. The one that somebody leaves stands still and stays open.
//!
//! Such a program is a command like any other, with a `Port` of its own from then on: nobody looks at what it asks until it is in front again. The prompt gets a
//! new one. Only what says of itself that it goes on (`Port::awake`) does, and a story for some seconds: it keeps where it is when nobody types.

use crate::{
    Flow, Job, Past, Shell, Want,
    answers::Laid,
    path, script, text,
    work::{Ctx, Out, Port, Res},
};
use alloc::{boxed::Box, format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::{cell::RefCell, task::{Context, Poll}};
use flyback_home::{Ink, World, places};

/// So many may stand still: each has its memory, and nobody keeps more of them in mind.
pub const MOST: usize = 4;
/// The number of the first one. Games count from 1, and programs from files from 1000.
const FIRST: u32 = 501;
/// Longer than a story waits until it keeps where it is.
const SETTLES_US: u64 = 6_000_000;
/// What somebody wants to leave gets so long to come to a point where that is possible.
const PATIENCE_US: u64 = 2_000_000;
/// Letters of a name.
const LONGEST: usize = 24;
/// What one that goes on in the background has said and nobody has seen: so many pieces of it.
const MOST_SAID: usize = 100;

/// Where somebody is, and where Super+Tab and Super+Escape lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    Game(u32),
    /// Of the shell, by its number.
    Program(u32),
    Prompt,
}

/// The next of all that is open: the games, the programs, the prompt, and round again, each in the order in which they were opened.
pub fn next(games: &[u32], programs: &[u32], at: Seat) -> Seat {
    let after = |all: &[u32], n: u32| all.iter().copied().filter(|a| *a > n).min();
    let game = |n| after(games, n).map(Seat::Game);
    let program = |n| after(programs, n).map(Seat::Program);
    match at {
        Seat::Game(n) => game(n).or(program(0)).unwrap_or(Seat::Prompt),
        Seat::Program(n) => program(n).unwrap_or(Seat::Prompt),
        Seat::Prompt => game(0).or(program(0)).unwrap_or(Seat::Prompt),
    }
}

/// One of them, for commands and menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub number: u32,
    /// `zork1`, `edit notes.txt`
    pub title: String,
    /// The file whose text isn't on the card yet.
    pub unsaved: Option<String>,
    /// It goes on although nobody sees it.
    pub goes_on: bool,
}

impl Standing {
    pub fn state(&self) -> &'static str {
        if self.goes_on { "running" } else { "frozen" }
    }
}

/// What commands know of them, and want of the shell. All ports share it.
#[derive(Default)]
pub struct Rack {
    /// The one left last is the last.
    pub all: Vec<Standing>,
    pub bring: Option<u32>,
    pub ends: Vec<u32>,
}

impl Rack {
    /// What `go` calls it: its name, or its number if two have the same.
    pub fn name(&self, one: &Standing) -> String {
        if self.all.iter().filter(|o| path::same(&o.title, &one.title)).count() > 1 { one.number.to_string() } else { one.title.clone() }
    }

    /// The one that is meant by this. `whole`: its beginning isn't enough.
    pub fn find(&self, typed: &str, whole: bool) -> Option<&Standing> {
        let is_it = |o: &&Standing| typed.parse() == Ok(o.number) || path::same(&o.title, typed);
        if whole {
            return self.all.iter().rev().find(is_it);
        }
        // `notes.txt` for `edit notes.txt`, too.
        let begins = |o: &&Standing| path::behind(&o.title, typed).is_some() || o.title.split_once(' ').is_some_and(|(_, file)| path::behind(file, typed).is_some());
        let mut all = self.all.iter().filter(begins);
        all.next().filter(|_| all.next().is_none())
    }
}

pub(crate) struct Aside {
    number: u32,
    title: String,
    unsaved: Option<String>,
    job: Job,
    port: Rc<RefCell<Port>>,
    laid: Laid,
    /// The answer that was being typed for it.
    typed: String,
    /// Until then it goes on.
    settles: u64,
}

#[derive(Default)]
pub(crate) struct Asides {
    all: Vec<Aside>,
    last: u32,
    /// Where somebody wants to go, and since when.
    wish: Option<(Seat, u64)>,
    /// The next one that has its turn in the background.
    turn: usize,
    told: bool,
    news: Option<String>,
}

impl Port {
    /// For the prompt while this one waits.
    fn beside(&mut self) -> Self {
        let mut new = Self::default();
        new.rack.clone_from(&self.rack);
        self.pass_on(&mut new);
        new
    }

    /// What isn't the command's but the shell's.
    fn pass_on(&mut self, to: &mut Self) {
        use core::mem::take;
        to.stack.most = self.stack.most;
        (to.now, to.asleep, to.terminal, to.dressed, to.screen) = (self.now, self.asleep, self.terminal, self.dressed, self.screen);
        (to.heard, to.complaints) = (take(&mut self.heard), self.complaints);
        (to.receiving, to.asked_to_keep, to.clipboard, to.programs) = (self.receiving.take(), take(&mut self.asked_to_keep), take(&mut self.clipboard), take(&mut self.programs));
        to.files = self.files.take().or(to.files.take());
        to.shows_key |= self.shows_key;
        to.forgets |= take(&mut self.forgets);
        to.hides = self.hides.take().or(to.hides);
    }
}

impl Shell {
    /// Whether what is in front has the screen for itself and can be left: not if somebody elsewhere works in it.
    pub(crate) fn can_stand(&self) -> bool {
        let Some(job) = &self.job else { return false };
        let port = self.port.borrow();
        (port.page.is_some() || port.pager.is_some() || port.stage.is_some() || port.call.is_some()) && !job.elsewhere && !(job.far && port.terminal.is_some()) && !port.receiver
    }

    /// Where one is in the shell, whether it is in front or behind a game.
    pub fn seat(&mut self) -> Seat {
        if !self.can_stand() {
            return Seat::Prompt;
        }
        let Some(job) = &mut self.job else { return Seat::Prompt };
        Seat::Program(*job.number.get_or_insert_with(|| {
            self.asides.last = (self.asides.last + 1).max(FIRST);
            self.asides.last
        }))
    }

    /// The numbers of all open programs, also of the one in front.
    pub fn programs(&mut self) -> Vec<u32> {
        let front = if let Seat::Program(n) = self.seat() { Some(n) } else { None };
        self.asides.all.iter().map(|a| a.number).chain(front).collect()
    }

    /// Those that stand still, for a menu, the one left last at the end.
    pub fn standing(&self) -> Vec<(String, Standing)> {
        let port = self.port.borrow();
        let rack = port.rack.borrow();
        rack.all.iter().map(|o| (rack.name(o), o.clone())).collect()
    }

    /// The file of an open text that isn't on the card yet.
    pub fn unsaved(&self) -> Option<String> {
        self.port.borrow().page.as_ref().and_then(|p| p.unsaved()).or_else(|| self.asides.all.iter().find_map(|a| a.unsaved.clone()))
    }

    /// Whether the file that runs with the start is open as a text, in front or aside: saving that would write over what comes there meanwhile.
    pub fn edits_start(&self) -> bool {
        // By the same name on a disk that is the home, too.
        let is_it = |p: &Port| p.page.as_ref().is_some_and(|p| p.path.to_lowercase().ends_with(places::AUTOEXEC));
        is_it(&self.port.borrow()) || self.asides.all.iter().any(|a| is_it(&a.port.borrow()))
    }

    /// Goes to one of its programs, or to the prompt, in one of the next turns. What is in front stands still.
    pub fn go_to(&mut self, to: Seat) {
        let at = self.seat();
        let is_there = match to {
            Seat::Game(_) => return,
            Seat::Program(n) => self.asides.all.iter().any(|a| a.number == n),
            Seat::Prompt => at != Seat::Prompt,
        };
        if at == to || !is_there {
            self.asides.wish = None;
            return;
        }
        if to == Seat::Prompt && self.is_full() {
            self.asides.news = Some(format!("{MOST} programs stand still: end one first"));
            return;
        }
        self.asides.wish = Some((to, self.port.borrow().now));
    }

    /// No other program can be left.
    pub(crate) fn is_full(&self) -> bool {
        self.asides.all.len() >= MOST
    }

    /// Whether somebody is on the way: no line begins before that.
    pub(crate) fn is_going(&self) -> bool {
        self.asides.wish.is_some()
    }

    /// Why it didn't work to go somewhere.
    pub fn take_news(&mut self) -> Option<String> {
        self.asides.news.take()
    }

    /// Once a turn, when the question of the command in front may just have been answered and before it asks another one.
    pub(crate) fn change_seats(&mut self) {
        if self.job.is_none() {
            let bring = self.port.borrow().rack.borrow_mut().bring.take();
            if let Some(n) = bring {
                self.go_to(Seat::Program(n));
            }
        }
        let Some((to, since)) = self.asides.wish else { return };
        let stands = self.can_stand();
        let is_ready = {
            let port = self.port.borrow();
            // A question has to be asked until it is answered, and a text that is being written is on the card in a moment.
            port.is_quiet() && !port.page.as_ref().is_some_and(|p| p.is_saving()) && self.tidy.is_none() && !matches!(self.past, Past::Reading(_) | Past::Writing(_)) && (stands || self.job.is_none())
        };
        if !is_ready {
            if self.port.borrow().now > since + PATIENCE_US {
                (self.asides.wish, self.asides.news) = (None, Some("The shell is still at work".into()));
                // Those of a menu, which would come as a surprise later.
                self.waiting.retain(|w| w.elsewhere || w.startup);
            }
            return;
        }
        self.asides.wish = None;
        (self.grab, self.clicked, self.held, self.looking, self.offers) = (None, None, None, None, None);
        self.close_bar();
        self.anew();
        self.answers.mark(None);
        if stands {
            self.lay_aside();
        }
        if let Seat::Program(n) = to
            && let Some(i) = self.asides.all.iter().position(|a| a.number == n)
        {
            self.take_up(i);
        }
        self.show_rack();
        self.sync();
    }

    fn lay_aside(&mut self) {
        let Seat::Program(number) = self.seat() else { return };
        let Some(mut job) = self.job.take() else { return };
        self.answers.hurry();
        let title = self.title_of(job.id);
        let laid = self.answers.lay_aside(job.id, number, &title);
        let (settles, unsaved, reads, new) = {
            let port = &mut *self.port.borrow_mut();
            let settles = if port.call.as_ref().is_some_and(|c| c.is_story) { port.now + SETTLES_US } else { 0 };
            (port.since, port.asleep) = (0, true);
            (settles, port.page.as_ref().and_then(|p| p.unsaved()), port.reading, port.beside())
        };
        let port = core::mem::replace(&mut self.port, Rc::new(RefCell::new(new)));
        // From now on both have values of their own, as what runs in ( ).
        let state = self.state.borrow().beside();
        if let Ok(mut state) = state {
            if job.startup {
                state.started();
            }
            self.state = Rc::new(RefCell::new(state));
        }
        job.startup = false;
        let typed = if reads { self.editor.text() } else { String::new() };
        if reads {
            self.editor.show("");
        }
        if !core::mem::replace(&mut self.asides.told, true) {
            self.tell(&format!("{title} stands still. Super+Esc goes back to it, Super+Tab goes through all that is open, and ps lists it."));
        }
        self.asides.all.push(Aside { number, title, unsaved, job, port, laid, typed, settles });
        self.leave();
    }

    fn take_up(&mut self, i: usize) {
        let Aside { number, mut job, port, laid, typed, .. } = self.asides.all.remove(i);
        let id = self.answers.take_up(laid, number);
        self.port.borrow_mut().pass_on(&mut port.borrow_mut());
        {
            let port = &mut *port.borrow_mut();
            (port.far, port.deserted, port.since) = (false, false, 0);
        }
        self.port = port;
        (job.id, job.far) = (id, false);
        self.job = Some(job);
        if !typed.is_empty() {
            self.editor.show(&typed);
        }
    }

    /// `zork1`, `edit notes.txt`, `less long.txt`
    fn title_of(&self, id: u32) -> String {
        let port = self.port.borrow();
        let title = match (&port.title, &port.page) {
            (_, Some(page)) => format!("{} {}", if page.is_vi() { "vi" } else { "edit" }, path::name(&page.path)),
            (Some(title), None) => title.clone(),
            // The line, without where its files are.
            _ => {
                let line = self.answers.typed(id).unwrap_or("program");
                let words: Vec<&str> = line.split_whitespace().map(|w| Some(path::name(w)).filter(|n| !n.is_empty()).unwrap_or(w)).collect();
                words.join(" ").replace(['"', '\''], "")
            }
        };
        if title.chars().count() > LONGEST { title.chars().take(LONGEST - 1).chain(['…']).collect() } else { title }
    }

    fn show_rack(&mut self) {
        let all = self.asides.all.iter().map(|a| Standing { number: a.number, title: a.title.clone(), unsaved: a.unsaved.clone(), goes_on: a.port.borrow().awake }).collect();
        self.port.borrow().rack.borrow_mut().all = all;
    }

    /// Lets one ask that goes on: before the command in front, which might ask in every turn.
    pub(crate) fn lend_to_asides(&mut self) {
        let main = &mut *self.port.borrow_mut();
        let n = self.asides.all.len();
        for i in 0..n {
            self.asides.all[(self.asides.turn + i) % n].port.borrow_mut().lend(main);
        }
    }

    /// Those that go on, one a turn, and what was ended.
    pub(crate) fn tend_asides(&mut self, world: &mut dyn World, context: &mut Context) {
        let ends = core::mem::take(&mut self.port.borrow().rack.borrow_mut().ends);
        for n in ends {
            if let Some(i) = self.asides.all.iter().position(|a| a.number == n) {
                self.end_aside(i, None, world);
            }
        }
        if self.asides.all.is_empty() {
            return;
        }
        let now = self.port.borrow().now;
        self.asides.turn = (self.asides.turn + 1) % self.asides.all.len();
        let i = self.asides.turn;
        let a = &mut self.asides.all[i];
        if !a.port.borrow().awake && now >= a.settles {
            return;
        }
        {
            let mut port = a.port.borrow_mut();
            port.now = now;
            port.stack.begin();
        }
        let mut done = a.job.flow.as_mut().poll(context);
        let event = {
            let port = &mut *a.port.borrow_mut();
            if core::mem::take(&mut port.stack.is_out) && done.is_pending() {
                done = Poll::Ready(Err(script::TOO_DEEP.into()));
            }
            // Only the last picture is seen when somebody comes back.
            let last = port.out.iter().rposition(|o| matches!(o, Out::Cells(_)));
            let mut at = 0;
            port.out.retain(|o| {
                at += 1;
                !matches!(o, Out::Cells(_)) || Some(at - 1) == last
            });
            let many = port.out.len().saturating_sub(MOST_SAID);
            port.out.drain(..many);
            port.event.take()
        };
        self.event = self.event.take().or(event);
        drop_lines(&self.asides.all[i].port, world);
        if let Poll::Ready(result) = done {
            self.end_aside(i, Some(result), world);
        }
    }

    /// `None`: somebody has ended it, otherwise it has come to its end by itself.
    fn end_aside(&mut self, i: usize, result: Option<Res<()>>, world: &mut dyn World) {
        let Aside { number, job, port, .. } = self.asides.all.remove(i);
        // First the command: what it has open goes to its port.
        drop::<Flow<Res<()>>>(job.flow);
        let guard = job.guard;
        drop_lines(&port, world);
        let (unfinished, wants, rescued) = {
            let port = &mut *port.borrow_mut();
            let (unfinished, wants) = clean(port);
            self.port.borrow_mut().shows_key |= port.reads_key;
            (unfinished, wants, core::mem::take(&mut port.clipboard))
        };
        self.wants.extend(wants);
        self.remove_unfinished(unfinished, guard);
        if !rescued.is_empty() {
            self.port.borrow_mut().clipboard = rescued;
        }
        self.answers.program_ended(number, result.and_then(Result::err).map(|why| text::line(Ink::Normal, why)));
        self.show_rack();
    }

    /// Files that are only there in part.
    pub(crate) fn remove_unfinished(&mut self, files: Vec<String>, guard: Option<alloc::rc::Rc<crate::guard::Guard>>) {
        if files.is_empty() {
            return;
        }
        // Somebody else's may have such a path by now.
        let ctx = Ctx { port: self.port.clone(), guard, ..Ctx::default() };
        let before = self.tidy.take();
        self.tidy = Some(Box::pin(async move {
            if let Some(before) = before {
                before.await;
            }
            // Nobody is there any more to hear that it failed.
            for path in files {
                let _ = ctx.remove(&path).await;
            }
        }));
    }
}

/// Closes what a command has left behind.
pub(crate) fn drop_lines(port: &RefCell<Port>, world: &mut dyn World) {
    let (hung, ended, disks) = {
        let mut port = port.borrow_mut();
        (port.hung.take(), core::mem::take(&mut port.ended), core::mem::take(&mut port.disks))
    };
    disks.into_iter().for_each(|disk| _ = world.platter(disk, &flyback_home::BlockDeed::GiveBack));
    hung.into_iter().for_each(|line| world.net().close(line));
    ended.into_iter().for_each(|tool| world.end_tool(tool));
}

/// Nothing of a command stays at its port. Returns the files that are only there in part, and what has to be switched off.
pub(crate) fn clean(port: &mut Port) -> (Vec<String>, Vec<Want>) {
    let mut wants = Vec::new();
    port.out.clear();
    port.reads.clear();
    port.faults.clear();
    port.failure = None;
    (port.complained, port.crashed, port.since) = (false, false, 0);
    port.answer = None;
    port.deserted = false;
    port.optional = false;
    (port.code, port.line) = (None, None);
    (port.reading, port.leaving, port.away, port.open) = (false, false, false, false);
    port.stage = None;
    port.title = None;
    port.bells.clear();
    (port.page, port.pager, port.call, port.secret, port.enough, port.over) = (None, None, None, false, None, None);
    port.phone = port.phone.take().filter(crate::phone::Phone::rings_on);
    port.scripts.clear();
    port.farewell.clear();
    if core::mem::take(&mut port.pairing) {
        wants.push(Want::Shut);
    }
    if core::mem::take(&mut port.holding) {
        wants.push(Want::LetGo);
    }
    if core::mem::take(&mut port.receiver) {
        port.receiving = None;
        wants.push(Want::Deaf);
    }
    (core::mem::take(&mut port.unfinished), wants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_and_round() {
        use Seat::*;
        let (games, programs) = ([3, 1], [502, 501]);
        let mut at = Prompt;
        let way: Vec<Seat> = (0..6).map(|_| { at = next(&games, &programs, at); at }).collect();
        assert_eq!(way, [Game(1), Game(3), Program(501), Program(502), Prompt, Game(1)]);
        assert_eq!([next(&[], &[], Prompt), next(&[2], &[], Prompt), next(&[2], &[], Game(2)), next(&[], &[501], Prompt)], [Prompt, Game(2), Prompt, Program(501)]);
        // One that has ended meanwhile.
        assert_eq!(next(&[1, 5], &[], Game(3)), Game(5));
    }

    #[test]
    fn names() {
        let one = |number, title: &str| Standing { number, title: title.into(), unsaved: None, goes_on: false };
        let rack = Rack { all: [one(501, "zork1"), one(502, "edit notes.txt"), one(503, "mc"), one(504, "mc")].into(), ..Rack::default() };
        let find = |typed, whole| rack.find(typed, whole).map(|o| o.number);
        assert_eq!([find("ZORK1", true), find("502", true), find("zo", true), find("mc", true)], [Some(501), Some(502), None, Some(504)]);
        assert_eq!([find("zo", false), find("notes", false), find("edit n", false), find("mc", false), find("x", false)], [Some(501), Some(502), Some(502), None, None]);
        assert_eq!([rack.name(&rack.all[0]), rack.name(&rack.all[2])], ["zork1", "503"]);
    }
}
