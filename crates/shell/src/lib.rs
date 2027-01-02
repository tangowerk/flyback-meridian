//! The shell of Flyback: a line to type on, commands, and answers that stay alive. It knows files, guests and settings
//! only as a `World`, and leaves the drawing to whoever takes its `Transcript`. Nothing here waits: `turn` does a small piece.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(test)]
extern crate std;

mod actions;
mod address;
mod art;
mod ask;
mod answers;
mod aside;
mod awk;
mod bar;
mod bc;
mod bluetooth;
mod board;
mod bootdisk;
mod bytes;
mod cable;
mod calc;
mod call;
mod commander;
mod commands;
mod complete;
mod cpio;
mod deed;
mod dial;
mod diff;
mod disks;
/// Stan at the screen and the keys.
mod steer;
pub mod png;
/// Words out of a picture.
pub mod sight;
/// From words to what happens at the keys.
pub mod hands;
mod home;
mod ed;
mod edit;
pub mod errand;
mod expand;
mod fetch;
mod get;
mod filters;
mod fit;
mod floppy;
mod format;
mod ftp;
mod gemini;
mod gopher;
mod grep;
mod guard;
mod hdimage;
mod help;
mod history;
mod info;
mod irc;
/// Apps have the same.
use flyback_app::typing as keys;
mod less;
mod links;
mod joshua;
mod manual;
mod marks;
mod meant;
mod menus;
mod more;
mod net;
mod news;
mod notes;
mod pack;
mod page;
mod parse;
mod part;
mod outlet;
mod patch;
mod path;
mod phone;
mod program;
mod purse;
mod query;
mod rare;
mod regex;
mod sed;
mod settings;
mod texts;
mod safe;
mod scp;
mod script;
mod share;
mod sheet;
mod slow;
mod ssh;
mod stan;
mod status;
mod story;
mod streams;
mod sums;
mod syntax;
mod table;
mod tasks;
mod text;
mod tools;
mod tube;
mod unzip;
mod vi;
mod walk;
mod when;
mod wifi;
mod work;

use alloc::{
    boxed::Box,
    collections::{BTreeSet, VecDeque},
    format,
    rc::Rc,
    string::String,
    vec,
    vec::Vec,
};
use actions::Act;
use answers::{Answers, Card, Means};
use complete::{Names, Spot};
use core::{
    cell::RefCell,
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use edit::Editor;
use guard::Guard;
use keys::Held;
use flyback_home::{Coming, Entry, Event, Guest, Ink, Kind, Limit, Part, Place, Point, Tick, Transcript, World};
use tube::{Pace, Pressed};
use flyback_tty::How;
use meant::{Meant, Perhaps};
use walk::MOST_FILES;
use work::{Ctx, Port, Res, Target, pause};

pub use aside::{MOST as MOST_ASIDE, Seat, Standing, next as next_seat};
pub use keys::{Button, Key, Keyboard, Layout};
pub use flyback_tty::{MouseAct, MouseButton};
pub use marks::MOST as MOST_PASTED;
pub use text::size;
pub use stan::{Trial, place as place_of};
pub use work::Heard;

type Flow<T> = Pin<Box<dyn Future<Output = T>>>;

struct Job {
    /// The number of its block.
    id: u32,
    flow: Flow<Res<()>>,
    /// Somebody chose their way here: the focus goes on into the answer.
    lead: bool,
    elsewhere: bool,
    /// Whoever typed the line, or pressed something since, did it in a terminal elsewhere.
    far: bool,
    /// The file that runs with the start.
    startup: bool,
    guard: Option<Rc<Guard>>,
    /// What it is called as long as it is open, see `aside`.
    number: Option<u32>,
}

/// A line that waits for the one before it.
struct Waiting {
    line: String,
    /// The thing that was chosen for it.
    origin: Option<(u32, Place)>,
    lead: bool,
    /// It came from elsewhere, see `exec`.
    elsewhere: bool,
    /// It was typed in a terminal elsewhere.
    far: bool,
    /// The path of the file that runs with the start.
    startup: bool,
    /// Stan has it run, and nobody was asked: what it does is looked at on the way.
    guard: Option<Rc<Guard>>,
}

/// What can only be done once the `World` is there.
enum Want {
    /// No more pictures from the network.
    Deaf,
    /// Nobody may ask to be let in any more.
    Shut,
    /// Games may start again.
    LetGo,
    Go,
    Set(String, i32),
}

/// The lines from before on the card.
enum Past {
    Unread,
    Reading(Flow<Option<Vec<String>>>),
    /// Known, and new ones are written.
    Known,
    Writing(Flow<Res<()>>),
    /// It didn't work: nobody tries again.
    Lost,
}

const MOST_WAITING: usize = 8;
const ASK_KEYBOARD: &str = "keyboard ask";
/// The line that starts the file at this path.
pub fn line_to_run(path: &str) -> String {
    alloc::format!("run {}", parse::quote(path, false))
}

/// How a line went that somebody ended, as elsewhere with Ctrl+C.
const STOPPED: i32 = 130;
/// A long press, in microseconds.
const LONG: u64 = 500_000;
/// Lines for a step of the wheel.
pub const NOTCH: u32 = 3;
/// From one bell of a story to the next.
const BELL_US: u64 = 200_000;
/// A command that was at work for so long, in microseconds, tells that it is over: somebody may have gone to the kitchen meanwhile.
const LENGTHY: u64 = 10_000_000;
/// Lines for a key.
const PAGE: usize = 10;

/// Start and folder of a listing for the line, and what it said.
struct Listing {
    /// Not of a folder but of these.
    names: Option<Names>,
    folder: String,
    /// With what `run` finds from any folder.
    apps: bool,
    entries: Vec<Entry>,
    /// Scripts and apps that a line may begin with, from the folders of `$PATH`.
    programs: Option<Vec<String>>,
}

pub struct Shell {
    answers: Answers,
    editor: Editor,
    keyboard: Keyboard,
    folder: String,
    columns: usize,
    /// Lines of text on the screen, for a text that is edited: below the bar, and on all of it.
    rows: (usize, usize),
    /// The left button is held, and the last click: when, where, and how often there.
    grab: Option<marks::Grab>,
    clicked: Option<(u64, Point, u8)>,
    port: Rc<RefCell<Port>>,
    /// Values and functions.
    state: Rc<RefCell<script::State>>,
    job: Option<Job>,
    /// Takes away what a stopped command left.
    tidy: Option<Flow<()>>,
    past: Past,
    /// Lines that the card doesn't have yet.
    unwritten: String,
    /// Came from a terminal while a command reads lines, and wasn't read yet.
    pasted: VecDeque<char>,
    waiting: VecDeque<Waiting>,
    wants: Vec<Want>,
    /// Something to be heard.
    event: Option<Event>,
    /// What was typed when a letter of it ticked last, and where the cursor was.
    ticked: (String, usize),
    listing: Option<Listing>,
    looking: Option<Flow<Listing>>,
    /// Tab waits for the listing; true: backwards.
    tab: Option<bool>,
    /// Lines that Tab goes through, and the one that is shown.
    cycle: Option<(Vec<(String, usize)>, usize)>,
    /// The line with the hint in it.
    accept: String,
    /// Lines a pad goes through, and the one that is shown.
    offers: Option<(Vec<String>, usize)>,
    settings: &'static [&'static str],
    guest: Option<Guest>,
    /// A command may have ended a guest that isn't in front.
    look_again: bool,
    last_game: Option<(String, String)>,
    /// Nobody did anything yet.
    fresh: bool,
    greeted: bool,
    /// The last thing anybody did was to go back.
    went_back: bool,
    /// Somebody works here from elsewhere: it goes on while a game is in front.
    apart: bool,
    /// What is pressed right now comes from a terminal elsewhere.
    far: bool,
    /// Since when a pad holds OK on a thing: a short press chooses it, a long one opens the menu for it.
    held: Option<u64>,
    /// The key that is being handled repeats.
    again: bool,
    meant: Meant<Key>,
    /// And so it was pressed.
    how: How,
    perhaps: Perhaps<Key>,
    /// An app was in front a moment ago, and the question about its file isn't there yet: letters and Enter are still meant for the app.
    hushed: bool,
    /// The question that was there when the last key came.
    asked: Option<Place>,
    bar: bar::State,
    status: status::State,
    asides: aside::Asides,
    /// Commands of Stan's that come into the line one after the other, the first word of the one that is there, and whether the line that runs was one.
    offered: VecDeque<String>,
    offering: Option<String>,
    ran_offered: bool,
    /// Somebody can be asked about errors.
    has_stan: bool,
    /// What is typed can't be seen.
    was_secret: bool,
    /// A line runs that is going to ask for a key. Whoever was quicker than the question hasn't typed it for everybody to see.
    before_secret: bool,
}

impl Shell {
    /// `folder`: the whole path of the folder to begin in.
    pub fn new(layout: Layout, folder: &str) -> Self {
        let mut shell = Self {
            answers: Answers::default(),
            editor: Editor::default(),
            keyboard: Keyboard::new(layout),
            folder: path::whole("/", folder),
            columns: 40,
            rows: (18, 19),
            grab: None,
            clicked: None,
            port: Rc::default(),
            state: Rc::new(RefCell::new(script::State::new())),
            job: None,
            tidy: None,
            past: Past::Unread,
            unwritten: String::new(),
            pasted: VecDeque::new(),
            waiting: VecDeque::new(),
            wants: Vec::new(),
            event: None,
            ticked: Default::default(),
            listing: None,
            looking: None,
            tab: None,
            cycle: None,
            accept: String::new(),
            offers: None,
            settings: &[],
            guest: None,
            look_again: false,
            last_game: None,
            fresh: true,
            greeted: false,
            went_back: false,
            apart: false,
            far: false,
            held: None,
            again: false,
            meant: Meant::default(),
            how: How::Anew,
            perhaps: Perhaps::default(),
            hushed: false,
            asked: None,
            bar: bar::State::default(),
            status: status::State::default(),
            asides: aside::Asides::default(),
            offered: VecDeque::new(),
            offering: None,
            ran_offered: false,
            has_stan: false,
            was_secret: false,
            before_secret: false,
        };
        shell.sync();
        shell
    }

    pub fn transcript(&self) -> &Transcript {
        &self.answers.transcript
    }

    pub fn layout(&self) -> Layout {
        self.keyboard.layout
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.keyboard.layout = layout;
    }

    /// The whole path of the folder one is in.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// A command is at work, or waits for an answer. A text that is only open doesn't count, nor waiting for a picture.
    pub fn is_busy(&self) -> bool {
        let port = self.port.borrow();
        let waits = port.receiver || port.page.as_ref().is_some_and(page::Page::is_idle) || port.pager.as_ref().is_some_and(less::Pager::is_idle) || port.stage.as_ref().is_some_and(joshua::Stage::is_idle);
        self.job.is_some() && !waits || self.tidy.is_some() || !self.waiting.is_empty()
    }

    /// How many bytes of the stack scripts may use, for whoever has more or less than the kernel.
    pub fn set_stack(&mut self, most: usize) {
        self.port.borrow_mut().stack.most = most;
    }

    /// Lines of text on the screen: below the bar, and on all of it.
    pub fn set_rows(&mut self, below: usize, whole: usize) {
        self.rows = (below, whole);
    }

    /// Microseconds that only grow: before keys and `turn`. Repeats what is held.
    pub fn time(&mut self, now: u64) {
        self.port.borrow_mut().now = now;
        self.look_at_question();
        if let Some(key) = self.perhaps.due(None, now) {
            self.answer_from_afar(key);
        }
        if self.held.is_some_and(|since| now >= since + LONG) {
            self.held = None;
            self.context(self.transcript().focus);
            self.bar_first();
        }
        match self.keyboard.time(now) {
            Some(Held::Usage(usage)) => {
                self.keyboard.raw = self.is_calling() && !self.is_bar_open();
                self.again = true;
                for key in self.keyboard.press(usage) {
                    self.press(key);
                }
                self.again = false;
            }
            Some(Held::Button(button)) => self.push(button),
            None => (),
        }
    }

    /// A key of a USB keyboard by its usage (page 7; modifiers from 0xE0 on).
    pub fn key(&mut self, usage: u8, down: bool) {
        self.keyboard.raw = self.is_calling() && !self.is_bar_open();
        for key in self.keyboard.change(usage, down) {
            self.press(key);
        }
    }

    /// A button of a remote or a pad.
    pub fn button(&mut self, button: Button, down: bool) {
        self.look_at_question();
        if !down {
            if button == Button::Ok && self.held.take().is_some() {
                self.push(button);
            }
            return self.keyboard.let_go(Held::Button(button));
        }
        if self.hushed && button == Button::Ok {
            return;
        }
        // Whatever else is pressed meanwhile, it was no long press.
        self.held = None;
        if button == Button::Ok && !self.is_bar_open() && !self.waits_for_page() && !self.transcript().starting && !self.is_writing() && self.transcript().focus.is_some_and(|p| !self.actions(p).is_empty()) {
            self.held = Some(self.port.borrow().now);
            return;
        }
        if !matches!(button, Button::Ok | Button::Back | Button::More) {
            self.keyboard.hold(Held::Button(button));
        }
        self.push(button);
    }

    /// A key of a terminal, with what is held besides it.
    pub fn press_key(&mut self, key: Key, shift: bool, ctrl: bool, alt: bool) {
        let held = self.keyboard.pretend(shift, ctrl, alt);
        self.far = true;
        if key == Key::F(2) && (!self.is_calling() || self.transcript().framed().is_some()) && !self.is_bar_open() {
            self.toggle_bar(true);
        } else {
            self.beside_page(|shell| shell.press(key));
        }
        self.far = false;
        self.keyboard.put_back(held);
    }

    /// Whether somebody works here who doesn't need the screen: then commands also run while a game has it.
    pub fn set_apart(&mut self, apart: bool) {
        self.apart = apart;
    }

    /// Letters in a line and lines of the terminal of somebody elsewhere who sees the same. Without one nobody is left whom a line from
    /// there could ask: that ends as with Ctrl+C.
    pub fn set_terminal(&mut self, size: Option<(usize, usize)>) {
        {
            let port = &mut *self.port.borrow_mut();
            port.terminal = size;
            port.deserted &= size.is_none();
        }
        if size.is_some() || !self.job.as_ref().is_some_and(|j| j.far) {
            return;
        }
        // Who is let in is for somebody at the device to say.
        let is_theirs = !self.port.borrow().pairing;
        if self.is_asking() && !self.is_writing() && is_theirs {
            // Lines of others wait for just this.
            let others = core::mem::take(&mut self.waiting).into_iter().filter(|w| !w.far).collect();
            self.stop();
            self.waiting = others;
        } else {
            let mut port = self.port.borrow_mut();
            port.deserted = true;
            if let Some(pager) = &mut port.pager {
                pager.leave();
            }
            if let Some(stage) = &mut port.stage {
                stage.leave();
            }
        }
    }

    /// Whether that terminal has the menu bar, the status line and pictures, as the device's own screen does.
    pub fn set_dressed(&mut self, dressed: bool) {
        self.port.borrow_mut().dressed = dressed;
    }

    /// A command waits for an answer that only a person can give, and has to.
    pub fn is_asking(&self) -> bool {
        (self.answers.is_question() || self.is_reading()) && !self.port.borrow().optional
    }

    /// The line of `exec` hasn't begun yet.
    pub fn is_exec_waiting(&self) -> bool {
        self.waiting.iter().any(|w| w.elsewhere)
    }

    /// Letters in a line of the device's own screen; the `columns` of `turn` are fewer if a terminal is smaller.
    pub fn set_screen(&mut self, columns: usize) {
        self.port.borrow_mut().screen = columns;
    }

    /// Runs a line for somebody elsewhere, after those that wait. `hear` tells what it says; one at a time. False: not now.
    pub fn exec(&mut self, line: &str) -> bool {
        let elsewhere = |w: &Waiting| w.elsewhere;
        if self.transcript().starting || self.is_taken() || self.waiting.len() >= MOST_WAITING || self.job.as_ref().is_some_and(|j| j.elsewhere) || self.waiting.iter().any(elsewhere) {
            return false;
        }
        {
            let mut port = self.port.borrow_mut();
            (port.heard, port.complaints, port.piped) = (Heard::default(), 0, stan::Piped::default());
        }
        self.anew();
        if self.port.borrow().optional {
            self.stop();
        }
        self.waiting.push_back(Waiting { line: line.trim().into(), origin: None, lead: false, elsewhere: true, far: false, startup: false, guard: None });
        true
    }

    /// What the line of `exec` said since the last call.
    pub fn hear(&mut self) -> Heard {
        core::mem::take(&mut self.port.borrow_mut().heard)
    }

    /// Nobody waits for the line of `exec` any more.
    pub fn hang_up(&mut self) {
        self.waiting.retain(|w| !w.elsewhere);
        if self.job.as_ref().is_some_and(|j| j.elsewhere) {
            self.stop();
        }
        self.port.borrow_mut().heard = Heard::default();
    }

    /// Nothing is held any more: somebody else gets the keys now.
    pub fn release(&mut self) {
        (self.held, self.grab) = (None, None);
        self.keyboard.release();
    }

    /// Before the first `turn`: the start is told first with `report`, until `begin`. Nothing may be typed before that.
    pub fn wait(&mut self) {
        self.answers.starting(true);
    }

    /// So many columns has the name of what is reported.
    pub const REPORTED: usize = 9;

    /// Something that was looked at in the start, and whether it is as it should be. More lines of it are below the first one, and without a name it
    /// belongs to what came before.
    pub fn report(&mut self, name: &str, value: &str, good: bool) {
        let ink = if good { Ink::Normal } else { Ink::Bright };
        let value = if good { value.into() } else { format!("{value} !") };
        for (i, line) in value.lines().enumerate() {
            self.answers.report(vec![text::span(Ink::Dim, format!("{:<1$}", if i == 0 { name } else { "" }, Self::REPORTED)), text::span(ink, line)]);
        }
    }

    pub fn begin(&mut self) {
        self.answers.starting(false);
    }

    /// Runs a file before any other line, whose names and values stay.
    pub fn startup(&mut self, file: &str) {
        self.waiting.push_front(Waiting { line: file.into(), origin: None, lead: false, elsewhere: false, far: false, startup: true, guard: None });
    }

    /// Whether that isn't over yet.
    pub fn is_in_startup(&self) -> bool {
        self.waiting.iter().any(|w| w.startup) || self.job.as_ref().is_some_and(|j| j.startup)
    }

    /// Says something that nobody has asked for.
    pub fn tell(&mut self, words: &str) {
        self.answers.say(text::line(Ink::Normal, words));
    }

    /// Asks which keyboard it is, as the line `keyboard ask` would, but not as one of the lines from before. Whoever does something else instead isn't held up.
    pub fn ask_keyboard(&mut self) {
        self.waiting.push_back(Waiting { line: ASK_KEYBOARD.into(), origin: None, lead: false, elsewhere: false, far: false, startup: false, guard: None });
    }

    /// Letters from elsewhere. A line end runs the line.
    pub fn text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(if c == '\n' { Key::Enter } else { Key::Char(c) });
        }
    }

    /// Runs a line that was chosen elsewhere at the device; what was being typed stays, and a program that has the screen stands still. False: something open has the keys.
    pub fn run(&mut self, line: &str) -> bool {
        if self.transcript().starting || self.waiting.len() >= MOST_WAITING {
            return false;
        }
        // A line to another computer might be cut meanwhile: only the person can want that, with the keys for it.
        let is_call = self.port.borrow().call.as_ref().is_some_and(|c| !c.own && !c.is_plain);
        if self.can_stand() && !self.is_full() && !is_call {
            // What is open stands still for it.
            self.go_to(Seat::Prompt);
            self.waiting.push_back(Waiting { line: line.trim().into(), origin: None, lead: true, elsewhere: false, far: false, startup: false, guard: None });
            return true;
        }
        if self.is_writing() || self.is_reading() {
            return false;
        }
        self.touched();
        let typed = self.editor.text();
        self.submit(line.into(), None, true);
        self.editor.show(&typed);
        self.sync();
        true
    }

    /// An app hands this file over (`Door::gift`): somebody is asked, and `get` puts it where it belongs. False: whoever works here has to be done first.
    pub fn take_gift(&mut self, path: &str) -> bool {
        self.hushed = (self.job.is_none() && self.waiting.is_empty() || self.can_stand()) && self.run(&format!("command get -g {}", parse::quote(path, false)));
        self.hushed
    }

    /// Words and buttons of the question that waits for an answer, for tests.
    pub fn question(&self) -> Option<String> {
        let at = self.answers.question()?;
        let words = self.transcript().blocks[at.block].parts.iter().filter_map(|p| match p {
            Part::Text(lines) => Some(lines.iter().map(text::flat).collect::<Vec<_>>().join(" ")),
            Part::Buttons(names) => Some(names.iter().map(|n| format!("<{n}>")).collect::<Vec<_>>().join(" ")),
            _ => None,
        });
        Some(words.collect::<Vec<_>>().join(" "))
    }

    /// Whether a line is at work here, or waits for its turn.
    pub fn is_at_work(&self) -> bool {
        self.job.is_some() || !self.waiting.is_empty()
    }

    /// Chooses the thing and does what it is there for.
    pub fn click(&mut self, place: Place) {
        self.touched();
        if self.is_writing() {
            return self.click_beside(Some(place));
        }
        if self.answers.choose(place) {
            // A slider is moved by `drag`.
            if !matches!(self.answers.means(place), Some(Means::Setting(_))) {
                self.ok(place);
            }
            self.sync();
        }
    }

    /// Whether a click does something with it.
    pub fn does(&self, place: Place) -> bool {
        if self.transcript().starting || self.bar_covers() || !self.answers.is_there(place) {
            return false;
        }
        if self.is_writing() {
            return self.answers.question().is_some_and(|q| (q.block, q.part) == (place.block, place.part));
        }
        match self.answers.means(place) {
            None | Some(Means::Nothing) => false,
            Some(Means::Guest(card)) => card.live || card.open.is_some() || card.path.is_some(),
            Some(_) => true,
        }
    }

    /// The thing's name into the line, where the cursor is.
    pub fn take_name(&mut self, place: Place) {
        self.touched();
        if self.transcript().starting || self.is_writing() || self.answers.is_question() || self.port.borrow().secret {
            return;
        }
        if let Some(name) = self.name_of(place) {
            self.insert_name(&name);
        }
        self.sync();
    }

    /// How a thing is called in a line.
    fn name_of(&self, place: Place) -> Option<String> {
        let title = self.answers.part(place).and_then(|p| if let Part::Guest { title, .. } = p { Some(title.as_str()) } else { None });
        self.answers.means(place).and_then(|m| actions::name(m, place.choice, title, &self.folder))
    }

    fn insert_name(&mut self, name: &str) {
        // Not to the end: more names may follow.
        self.answers.set_focus(None);
        let before = self.editor.cursor.checked_sub(1).and_then(|i| self.editor.text().chars().nth(i));
        let space = before.is_some_and(|c| !c.is_whitespace()).then_some(' ');
        space.into_iter().chain(name.chars()).for_each(|c| self.editor.insert(c));
    }

    fn actions(&self, place: Place) -> Vec<(&'static str, Act)> {
        self.answers.means(place).map_or(Vec::new(), |m| actions::of(m, place.choice, self.guest.as_ref(), &self.folder))
    }

    /// The mouse on the screen of another computer, at this row and column of it. False: it isn't that one's. If the program there doesn't
    /// want to know of it, the right button asks what to do with the call.
    pub fn mouse_there(&mut self, place: Place, at: (usize, usize), act: MouseAct) -> bool {
        if !self.is_calling() || self.answers.is_question() || self.answers.transcript.focus != Some(place) {
            return false;
        }
        // The way there doesn't mean that somebody is in a hurry.
        if !matches!(act, MouseAct::Move(_)) {
            self.touched();
        }
        let held = self.held_keys();
        if let Some(call) = &mut self.port.borrow_mut().call {
            if act == MouseAct::Down(MouseButton::Right) && !call.wants_mouse && !call.own {
                call.menu();
            }
            call.mouse(Some(at), act, held);
        }
        true
    }

    fn held_keys(&self) -> flyback_tty::Held {
        let k = &self.keyboard;
        flyback_tty::Held { shift: k.is_shift(), ctrl: k.is_ctrl(), alt: k.is_alt(), how: self.how }
    }

    /// Into a text that is edited, at this place of what is in sight.
    pub fn click_text(&mut self, place: Place, row: usize, column: usize) {
        if !self.is_writing() || self.answers.is_question() || self.answers.transcript.focus != Some(place) {
            return self.click(place);
        }
        self.touched();
        let now = self.port.borrow().now;
        if let Some(page) = &mut self.port.borrow_mut().page {
            page.click(row, column, self.keyboard.is_shift(), now);
        }
    }

    /// The mouse moved there with its button still held, after a click into the text.
    pub fn drag_text(&mut self, place: Place, row: usize, column: usize) {
        if !self.is_writing() || self.answers.is_question() || self.answers.transcript.focus != Some(place) {
            return;
        }
        if let Some(page) = &mut self.port.borrow_mut().page {
            page.drag(row, column);
        }
    }

    /// Into the line, in front of this character.
    pub fn click_line(&mut self, cursor: usize) {
        self.touched();
        if self.is_writing() {
            return self.click_beside(None);
        }
        self.leave();
        self.editor.cursor = cursor.min(self.editor.text().chars().count());
        self.sync();
    }

    /// Moves a slider to a value.
    pub fn drag(&mut self, place: Place, value: i32) {
        self.touched();
        if self.is_writing() {
            return self.click_beside(None);
        }
        if self.answers.choose(place) {
            self.slide(place, value);
            self.sync();
        }
    }

    /// Lines back (more than 0) or on.
    pub fn wheel(&mut self, lines: i32) {
        self.touched();
        if self.is_writing() {
            let held = self.held_keys();
            let mut port = self.port.borrow_mut();
            if let Some(pager) = &mut port.pager {
                pager.wheel(lines);
            } else if let Some(page) = &mut port.page {
                page.wheel(lines);
            } else if let Some(call) = port.call.as_mut().filter(|_| !self.answers.is_question()) {
                for _ in 0..lines.unsigned_abs().div_ceil(NOTCH).min(10) {
                    call.mouse(None, MouseAct::Wheel { up: lines > 0 }, held);
                }
            }
            return;
        }
        // The screen would keep the focus in sight.
        if !self.answers.is_question() {
            self.answers.set_focus(None);
        }
        self.answers.scroll(lines as isize, self.columns);
    }

    /// How far the screen really was moved back, if it couldn't go as far as the transcript says.
    pub fn scrolled(&mut self, back: usize) {
        if back < self.answers.transcript.back {
            self.answers.set_back(back);
        }
    }

    /// The device's own screen is a terminal with a slow line: after each `turn` this says how far it shows the transcript, `None`: all of it.
    /// `speed`: letters in a second, 0: at once, as it also is while nobody sees it. Only the screen waits, nothing else.
    pub fn slowly(&mut self, speed: u32) -> Option<Limit> {
        let (now, pace) = {
            let port = self.port.borrow();
            let pace = match () {
                // Who sits elsewhere has read it already, and the computer in the cellar writes by itself.
                _ if speed == 0 || port.far || port.stage.is_some() => Pace::AtOnce,
                _ if port.call.as_ref().is_some_and(|c| c.is_paced) => Pace::Own,
                _ => Pace::Letters(speed),
            };
            (port.now, pace)
        };
        self.answers.program_slowly(self.columns, pace, now);
        let speed = if self.transcript().starting || self.is_writing() { 0 } else { speed };
        self.answers.slowly(self.columns, speed, now)
    }

    /// After `slowly`: the program that fills the screen, as far as it is there. `None`: all of it.
    pub fn coming(&self) -> Option<Coming<'_>> {
        let place = self.transcript().focus?;
        self.answers.tube.coming().map(|(part, number)| Coming { place, part, number })
    }

    /// What such a terminal ticks for, one at a time: a letter that came, or one that was typed.
    pub fn take_tick(&mut self) -> Option<Tick> {
        let bell = {
            let port = &mut *self.port.borrow_mut();
            port.bells.truncate(4);
            let bell = if port.now >= port.bell_at { port.bells.pop_front() } else { None };
            port.bell_at = if bell.is_some() { port.now + BELL_US } else { port.bell_at };
            bell
        };
        bell.map(Tick::Bell).or_else(|| self.take_letter())
    }

    fn take_letter(&mut self) -> Option<Tick> {
        let came = self.answers.slow.take_tick().or_else(|| self.answers.tube.take_tick()).or_else(|| self.port.borrow_mut().stage.as_mut()?.tick.take());
        let t = &self.answers.transcript;
        if (&self.ticked.0, self.ticked.1) == (&t.typing, t.cursor) {
            return came;
        }
        self.ticked = (t.typing.clone(), t.cursor);
        Some(Tick::Key)
    }

    /// Once per turn of the main loop.
    pub fn turn(&mut self, world: &mut dyn World, columns: usize) {
        self.columns = columns.max(1);
        self.tend_bar(world);
        self.tend_status(world);
        if self.transcript().starting {
            return;
        }
        self.greet(world);
        self.watch(world);
        for want in core::mem::take(&mut self.wants) {
            let failed = match &want {
                Want::Deaf => {
                    world.receive(false);
                    None
                }
                Want::Shut => {
                    world.door().shut();
                    None
                }
                Want::LetGo => {
                    let _ = world.hold(false);
                    None
                }
                Want::Go => world.go_on().err().map(|f| format!("{f}")),
                Want::Set(name, value) => world.set(name, *value).err().map(|f| format!("{name}: {f}")),
            };
            if let Some(why) = failed {
                self.answers.say(text::line(Ink::Normal, why));
            }
        }
        self.watch_receiver(world);
        Port::turn(&self.port, world);
        self.change_seats();
        self.lend_to_asides();
        let has_keys = self.lends_keys(world);
        let context = &mut Context::from_waker(Waker::noop());
        // Only what is in front runs, and who has the keys of that.
        let still = {
            let mut port = self.port.borrow_mut();
            port.asleep = !self.apart && !has_keys && world.guest().is_some_and(|g| !g.frozen);
            port.asleep && !port.leaving && !port.awake
        };
        // Waiting for a person isn't work, nor is a program that somebody looks at.
        if still || self.job.is_none() || self.is_writing() || self.is_reading() || self.answers.is_question() {
            self.port.borrow_mut().since = 0;
        } else {
            let mut port = self.port.borrow_mut();
            port.since = if port.since == 0 { port.now } else { port.since };
        }
        self.port.borrow_mut().stack.begin();
        if let Some(job) = self.job.as_mut().filter(|_| !still) {
            let mut done = job.flow.as_mut().poll(context);
            if core::mem::take(&mut self.port.borrow_mut().stack.is_out) && done.is_pending() {
                done = Poll::Ready(Err(script::TOO_DEEP.into()));
            }
            self.publish(world);
            if let Poll::Ready(result) = done {
                self.has_stan = world.door().stan.is_here();
                self.finish(result);
            }
        }
        let own = self.port.borrow_mut().event.take().filter(|_| self.job.as_ref().is_some_and(|j| !j.far && !j.elsewhere));
        if let Some(event) = self.event.take().or(own) {
            world.sound(event, false);
        }
        if let Some(flow) = &mut self.tidy
            && flow.as_mut().poll(context).is_ready()
        {
            self.tidy = None;
        }
        self.tend_asides(world, context);
        let is_next = self.job.is_none() && self.tidy.is_none() && !self.is_going() && self.port.borrow().rack.borrow().bring.is_none();
        if is_next && let Some(next) = self.waiting.pop_front() {
            self.start(next);
        }
        if core::mem::replace(&mut self.was_secret, self.port.borrow().secret) && !self.was_secret {
            // What is left of it was pasted behind it, and is nobody's business either.
            self.editor.show("");
            self.sync();
        }
        if self.before_secret && (self.port.borrow().secret || self.job.is_none() && self.waiting.is_empty()) {
            self.before_secret = false;
            if !self.port.borrow().secret {
                // It was never asked for.
                self.pasted.clear();
            }
        }
        self.tell_pasted();
        aside::drop_lines(&self.port, world);
        self.keep(context);
        self.look(context);
        self.answers.refresh(world);
        self.answers.bound(self.job.as_ref().map(|j| j.id));
        if core::mem::take(&mut self.answers.shifted) && self.bar_covers() {
            // What it is about may be another thing by now.
            self.close_bar();
        }
    }

    /// Fetches the lines from before, and writes new ones when nothing else is to be done.
    fn keep(&mut self, context: &mut Context) {
        if core::mem::take(&mut self.port.borrow_mut().forgets) {
            self.editor.forget();
            self.unwritten.clear();
        }
        // While it runs it isn't written yet.
        let hides = self.port.borrow_mut().hides.take();
        if let Some(is_it) = hides
            && let Some(line) = self.editor.hide(is_it)
        {
            self.unwritten = self.unwritten.lines().filter(|l| *l != line).flat_map(|l| [l, "\n"]).collect();
        }
        let ctx = || Ctx { port: self.port.clone(), ..Ctx::default() };
        match &mut self.past {
            Past::Unread => self.past = Past::Reading(Box::pin(history::load(ctx()))),
            Past::Reading(flow) => {
                let Poll::Ready(lines) = flow.as_mut().poll(context) else { return };
                self.past = if lines.is_some() { Past::Known } else { Past::Lost };
                self.editor.recall(lines.unwrap_or_default());
                self.sync();
            }
            Past::Known if !self.unwritten.is_empty() && self.job.is_none() && self.tidy.is_none() && self.waiting.is_empty() => {
                let mut all: Vec<&str> = self.editor.history().filter(|l| !l.contains('\n')).collect();
                all.reverse();
                let (new, all) = (core::mem::take(&mut self.unwritten), all.join("\n") + "\n");
                self.past = Past::Writing(Box::pin(history::add(ctx(), new, all)));
            }
            Past::Writing(flow) => {
                let Poll::Ready(done) = flow.as_mut().poll(context) else { return };
                self.past = if done.is_ok() { Past::Known } else { Past::Lost };
            }
            Past::Known => (),
            Past::Lost => self.unwritten.clear(),
        }
    }

    fn greet(&mut self, world: &mut dyn World) {
        if !core::mem::replace(&mut self.greeted, true) {
            self.settings = world.settings();
            self.state.borrow_mut().settings = self.settings;
            let words = vec![text::span(Ink::Bright, "Flyback. "), text::span(Ink::Dim, "help tells what it can do.")];
            self.answers.say(words);
        }
        // The card may take a moment to be read.
        if self.fresh && self.last_game.is_none() && self.guest.is_none() {
            self.last_game = world.last_game();
        }
    }

    /// Says so when a key has switched the pictures from the network on or off, and how they get on.
    fn watch_receiver(&mut self, world: &mut dyn World) {
        let now = world.receiving();
        let mut port = self.port.borrow_mut();
        if port.receiver || now == port.receiving {
            return;
        }
        let words = now.as_ref().map_or("No pictures from the network any more.".into(), |words| format!("{words} Super+F10 ends it."));
        port.receiving = now;
        self.answers.say(text::line(Ink::Normal, words));
    }

    /// Sees when a guest is frozen, goes on or ends.
    fn watch(&mut self, world: &mut dyn World) {
        // In between nobody is there, and yet nothing has ended.
        if world.is_changing() {
            return;
        }
        let now = world.guest();
        let state = |g: &Option<Guest>| g.as_ref().map(|g| (g.frozen, g.id, g.title.clone()));
        if state(&now) == state(&self.guest) {
            // One behind it may have ended.
            if core::mem::take(&mut self.look_again) {
                self.answers.opened(&world.opened());
            }
            return;
        }
        // A command that starts one tells itself.
        if self.port.borrow().leaving && now.as_ref().is_some_and(|g| !g.frozen) {
            return;
        }
        match &now {
            Some(g) => {
                let asked = self.answers.is_question() || self.is_writing();
                let place = self.answers.guest(g);
                if g.frozen && !asked {
                    self.answers.set_focus(place);
                }
                self.last_game = world.last_game().or(self.last_game.take());
            }
            None => {
                let before = self.guest.as_ref().map(|g| g.id);
                if world.opened().iter().any(|o| Some(o.id) == before) {
                    self.answers.guest_left();
                } else {
                    self.answers.guest_ended(world.crash());
                }
            }
        }
        self.answers.opened(&world.opened());
        self.guest = now;
        self.offers = None;
    }

    /// Puts what a command said into its block.
    fn publish(&mut self, world: &mut dyn World) {
        let Some(id) = self.job.as_ref().map(|j| j.id) else { return };
        let all = core::mem::take(&mut self.port.borrow_mut().out);
        for out in all {
            match out {
                work::Out::Folder(folder) => {
                    self.folder = folder;
                    self.sync();
                }
                out => self.answers.publish(id, out, world),
            }
        }
        let mut port = self.port.borrow_mut();
        // Whoever works in a terminal has all of it; the screen then shows the part with the cursor.
        let theirs = port.terminal;
        if let Some(pager) = &mut port.pager {
            let (columns, rows) = theirs.unwrap_or((self.columns, self.rows.1));
            if let Some(sight) = pager.look(columns, rows) {
                self.answers.page(id, sight);
            }
        }
        if let Some(stage) = &mut port.stage {
            let (columns, rows) = theirs.unwrap_or((self.columns, self.rows.1));
            if let Some(sight) = stage.look(columns, rows) {
                self.answers.page(id, sight);
            }
        }
        if let Some(page) = &mut port.page
            && let (columns, rows) = theirs.filter(|_| page.is_whole()).unwrap_or((self.columns, if page.is_whole() { self.rows.1 } else { self.rows.0 }))
            && let Some(sight) = page.look(columns, rows)
        {
            self.answers.page(id, sight);
        }
    }

    fn finish(&mut self, result: Res<()>) {
        let Some(job) = self.job.take() else { return };
        if job.startup {
            self.state.borrow_mut().started();
        }
        if job.elsewhere {
            let mut port = self.port.borrow_mut();
            let code = port.code.unwrap_or(0);
            if let Err(why) = &result {
                port.heard.errors.extend(format!("{why}\n").bytes());
            }
            port.heard.done = Some(if result.is_err() { 2 } else { code });
        }
        if !job.elsewhere && !job.startup {
            self.status.code = self.state.borrow().status;
        }
        // Whoever works elsewhere doesn't hear it, and others would wonder.
        if !job.far && !job.elsewhere && !job.startup {
            let port = self.port.borrow();
            let is_lengthy = port.since > 0 && port.now >= port.since + LENGTHY;
            // A busy tone says enough.
            let is_told = port.phone.as_ref().is_some_and(phone::Phone::rings_on);
            self.event = if is_told { None } else if port.crashed { Some(Event::Crash) } else if result.is_err() || port.complained { Some(Event::Error) } else { is_lengthy.then_some(Event::Done) };
        }
        let result = result.and(if job.guard.as_ref().is_some_and(|g| g.shut.get()) { Err(guard::DOOR.into()) } else { Ok(()) });
        let went_wrong = result.is_err() || self.port.borrow().complained;
        if let Err(why) = result {
            self.port.borrow_mut().complaint = Some(why.clone());
            self.answers.add_line(job.id, text::line(Ink::Normal, why));
        }
        let is_his = self.answers.typed(job.id).is_some_and(stan::is_his);
        if went_wrong && self.has_stan && !is_his && !job.elsewhere && !job.startup {
            self.answers.add_line(job.id, text::line(Ink::Dim, stan::HINT));
        }
        if !job.elsewhere && !job.startup {
            self.offers_next(!went_wrong);
        }
        self.answers.finish(job.id, job.lead, self.editor.is_empty());
        self.port.borrow_mut().steered = None;
        let (follow, unasked) = {
            let mut port = self.port.borrow_mut();
            let sure = port.sure.take();
            let guard = if core::mem::take(&mut port.unasked) { Some(Rc::new(Guard::works(&port))) } else { sure };
            port.had_key = port.reads_key || job.guard.as_ref().is_some_and(|g| g.heard.get());
            port.shows_key |= port.had_key;
            (core::mem::take(&mut port.follow), guard)
        };
        for (i, line) in follow.into_iter().enumerate().rev() {
            // What a line leaves behind to be done is no freer than it was.
            let guard = job.guard.clone().or_else(|| unasked.clone().filter(|_| i == 0));
            self.waiting.push_front(Waiting { line, origin: None, lead: false, elsewhere: false, far: job.far, startup: false, guard });
        }
        self.clean_up(job.guard);
        self.look_again = true;
        self.listing = None;
        self.sync();
    }

    fn clean_up(&mut self, guard: Option<Rc<Guard>>) {
        let (unfinished, wants) = aside::clean(&mut self.port.borrow_mut());
        self.wants.extend(wants);
        self.remove_unfinished(unfinished, guard);
    }

    /// Whether Stan may have the screen's keys now. As soon as a person has pressed one that is over, and with it what he was doing.
    fn lends_keys(&mut self, world: &mut dyn World) -> bool {
        let steer = &mut world.door().steer;
        let Some(grant) = self.port.borrow().steers.upgrade() else {
            (steer.on, steer.touched) = (false, false);
            return false;
        };
        if core::mem::take(&mut steer.touched) {
            steer.on = false;
            self.port.borrow_mut().farewell.push("You have the keys again. That ends what he was at.".into());
            self.stop();
            return false;
        }
        // A question that nobody sees would wait for ever.
        if steer.menu && self.answers.is_question() {
            world.wish(flyback_home::Wish::Away);
        }
        let steer = &mut world.door().steer;
        let port = self.port.borrow();
        let is_left = grant.is_left(port.now);
        // What a person is asked for, a person answers.
        steer.on = is_left && !self.answers.is_question() && !port.reading && !port.secret;
        // Without them he still says how it went, but waits for nobody.
        !grant.is_over.get() || !port.reading
    }

    /// Ends the command that is at work.
    fn stop(&mut self) {
        if self.is_writing() {
            return self.go_on_writing();
        }
        if self.waiting.iter().any(|w| w.elsewhere) || self.job.as_ref().is_some_and(|j| j.elsewhere) {
            self.port.borrow_mut().heard.done = Some(STOPPED);
        }
        self.waiting.clear();
        self.pasted.clear();
        self.offered.clear();
        {
            let mut port = self.port.borrow_mut();
            port.offers.clear();
            port.task = None;
        }
        if let Some(job) = self.job.take() {
            if job.startup {
                self.state.borrow_mut().started();
            }
            let farewell = core::mem::take(&mut self.port.borrow_mut().farewell);
            farewell.into_iter().for_each(|words| self.answers.add_line(job.id, text::line(Ink::Normal, words)));
            self.answers.add_line(job.id, text::line(Ink::Dim, "stopped"));
            self.status.code = STOPPED;
            let last = script::stopped(&self.port);
            self.clean_up(job.guard.clone());
            match last {
                // Stopped once more, that ends, too.
                Some(flow) => self.job = Some(Job { id: job.id, flow, lead: false, elsewhere: false, far: job.far, startup: false, guard: job.guard, number: None }),
                None => self.answers.finish(job.id, false, false),
            }
            self.answers.set_focus(None);
            self.listing = None;
        }
    }

    fn submit(&mut self, line: String, origin: Option<Place>, lead: bool) {
        if self.port.borrow().reading {
            return self.told(line);
        }
        if self.port.borrow().secret {
            // Behind a password came more than its line end, and nobody has looked yet. What stands before it, if that is nothing, doesn't count.
            if let Some(told) = self.port.borrow_mut().line.as_mut().filter(|l| l.trim().is_empty()) {
                *told = line;
            }
            return self.editor.show("");
        }
        let line = String::from(line.trim());
        if line.is_empty() || self.waiting.len() >= MOST_WAITING {
            return;
        }
        if self.editor.history().next() != Some(&*line) {
            // The file has one in each line: those with breaks are only known until the device is switched off.
            if !line.contains('\n') {
                self.unwritten += &format!("{line}\n");
            }
        }
        self.editor.remember(&line);
        self.editor.show("");
        self.before_secret |= stan::asks_key(&line);
        self.ran_offered = self.offering.take().is_some_and(|word| line.split(' ').next() == Some(&*word));
        if !self.ran_offered {
            self.offered.clear();
        }
        // Whoever types another line doesn't want to answer.
        if self.answers.is_question() {
            self.stop();
        }
        let origin = origin.and_then(|p| Some((self.answers.id(p.block)?, p)));
        self.waiting.push_back(Waiting { line, origin, lead, elsewhere: false, far: self.far, startup: false, guard: None });
        self.leave();
        self.sync();
    }

    /// Somebody typed the line that `read` waits for.
    fn told(&mut self, line: String) {
        let open = core::mem::take(&mut self.port.borrow_mut().open);
        if let Some(job) = self.job.as_ref().filter(|_| !self.port.borrow().secret) {
            let words = text::line(Ink::Bright, line.clone());
            // Behind the question, as on every terminal.
            self.answers.add_words(job.id, words, open);
        }
        {
            let mut port = self.port.borrow_mut();
            // The next one is for somebody else, unless it asks again.
            (port.line, port.reading) = (Some(line), false);
        }
        self.editor.show("");
        self.leave();
        self.sync();
    }

    fn start(&mut self, next: Waiting) {
        let typed = if next.startup { format!(". {}", next.line) } else { next.line.clone() };
        if stan::is_his(&next.line) {
            let last = stan::last(self.transcript());
            let (own, places) = { let s = self.state.borrow(); (s.names(), s.places()) };
            let mut port = self.port.borrow_mut();
            (port.last, port.last_failed, port.own, port.places) = (last, self.status.code != 0, own, places);
        }
        self.answers.is_careful = self.port.borrow().his.contains(&next.line);
        let next = Waiting { line: stan::as_typed(&next.line).filter(|_| !next.startup).unwrap_or(next.line), ..next };
        let is_turn = stan::is_turn(&self.port.borrow(), &next.line);
        let id = if is_turn { self.answers.goes_on() } else { self.answers.begin(&path::shown(&self.folder), &typed, next.origin) };
        if next.far || next.elsewhere {
            // Whoever sees the screen of the device beside their own has read it already.
            self.answers.slow.hurry(id);
        }
        let guard = next.guard.clone();
        let ctx = Ctx { port: self.port.clone(), folder: self.folder.clone(), columns: self.columns, guard: guard.clone(), ..Ctx::default() };
        {
            let mut port = self.port.borrow_mut();
            (port.far, port.reads_key) = (next.far, false);
        }
        let state = self.state.clone();
        let flow: Flow<Res<()>> = match next {
            Waiting { startup: true, line, .. } => Box::pin(script::startup(ctx, state, line)),
            Waiting { elsewhere: true, line, .. } => Box::pin(script::elsewhere(ctx, state, line)),
            Waiting { line, .. } => match self.port.borrow_mut().trial.take() {
                None => Box::pin(script::line(ctx, state, line)),
                Some(is_judged) => Box::pin(async move { stan::tries(&ctx, &line, is_judged).await }),
            },
        };
        self.job = Some(Job { id, flow, lead: next.lead, elsewhere: next.elsewhere, far: next.far, startup: next.startup, guard, number: None });
    }

    /// Before everything that somebody does.
    fn touched(&mut self) {
        self.anew();
        self.answers.hurry();
        if let Some(job) = &mut self.job {
            job.far = self.far;
            self.port.borrow_mut().far = self.far;
        }
    }

    fn anew(&mut self) {
        (self.fresh, self.went_back, self.tab, self.cycle) = (false, false, None, None);
    }

    /// Back to the line.
    fn leave(&mut self) {
        self.answers.set_focus(None);
        self.answers.set_back(0);
    }

    /// A text or a terminal is open and has the keys, or a question about it.
    pub fn is_writing(&self) -> bool {
        self.is_paging() || self.port.borrow().page.is_some() || self.is_calling()
    }

    /// Nothing else begins before somebody has closed what is open.
    pub fn is_taken(&self) -> bool {
        self.is_writing() || self.port.borrow().away
    }

    /// The same as `is_writing` for one that is only looked at.
    fn is_paging(&self) -> bool {
        let port = self.port.borrow();
        port.pager.is_some() || port.stage.is_some()
    }

    /// The same for the terminal of another computer. It wants a line now and then, too: then the line has them.
    pub fn is_calling(&self) -> bool {
        let port = self.port.borrow();
        port.call.is_some() && !port.reading
    }

    /// A command wants a line or a password: what is typed is meant for it.
    pub fn is_reading(&self) -> bool {
        self.port.borrow().reading
    }

    fn is_before_secret(&self) -> bool {
        self.before_secret && !self.is_reading() && !self.answers.is_question()
    }

    fn write(&mut self, key: Key) {
        let held = self.held_keys();
        let now = self.port.borrow().now;
        self.answers.tube.pressed(match key {
            Key::Char(_) | Key::Backspace { .. } | Key::Delete { .. } | Key::Tab { .. } => Pressed::Types,
            Key::Enter => Pressed::Enter,
            _ => Pressed::Moves,
        }, now);
        if self.answers.is_question() {
            // Nothing else goes away or on until it is answered.
            match key {
                Key::Enter => match self.answers.transcript.focus {
                    Some(place) => self.ok(place),
                    None => self.answers.focus_question(),
                },
                Key::Escape | Key::Ctrl('c') => self.go_on_writing(),
                Key::Left { .. } | Key::Tab { back: true } => self.answers.sideways(false),
                Key::Right { .. } | Key::Tab { back: false } => self.answers.sideways(true),
                Key::Char(c) => {
                    if let Some(place) = self.answers.button_for(c) {
                        self.ok(place);
                    }
                }
                _ => (),
            }
        } else {
            let mut port = self.port.borrow_mut();
            let port = &mut *port;
            if let Some(stage) = &mut port.stage {
                stage.key(key);
            } else if let Some(pager) = &mut port.pager {
                pager.key(key);
            } else if let Some(page) = &mut port.page {
                page.key(key, self.keyboard.is_shift(), self.keyboard.is_ctrl(), &mut port.clipboard);
            } else if let Some(call) = &mut port.call {
                call.key(key, held);
            }
        }
    }

    fn go_on_writing(&mut self) {
        if let Some(place) = self.answers.question() {
            // It is always the last one.
            self.ok(Place { choice: self.answers.part(place).map_or(0, Part::choices).saturating_sub(1), ..place });
        }
    }

    /// Something else was chosen: the text is left first. Of the question only its buttons count.
    fn click_beside(&mut self, place: Option<Place>) {
        match (self.answers.question(), place) {
            (Some(q), Some(p)) if (q.block, q.part) == (p.block, p.part) && self.answers.choose(p) => self.ok(p),
            (Some(_), _) => (),
            (None, place) if self.is_paging() => {
                if let Some(stage) = self.port.borrow_mut().stage.as_mut().filter(|_| place.is_none() || place != self.answers.transcript.focus) {
                    stage.leave();
                }
                if let Some(pager) = self.port.borrow_mut().pager.as_mut().filter(|_| place.is_none() || place != self.answers.transcript.focus) {
                    pager.leave();
                }
            }
            (None, place) => {
                if let Some(page) = self.port.borrow_mut().page.as_mut().filter(|_| place.is_none() || place != self.answers.transcript.focus) {
                    page.leave();
                }
            }
        }
    }

    /// What was pressed before a question came isn't meant for it.
    fn look_at_question(&mut self) {
        let asked = self.answers.question();
        self.hushed &= asked.is_none() && self.is_at_work();
        if core::mem::replace(&mut self.asked, asked) != asked {
            self.perhaps.forget();
            if asked.is_some() {
                self.held = None;
            }
        }
    }

    /// Whether this key chooses a button of a question. In the bar nothing repeats once an entry is chosen: closing it lets go of everything.
    fn answers_with(&self, key: Key) -> bool {
        let Some(q) = self.answers.question().filter(|_| !self.is_bar_open() && !self.waits_for_page()) else { return false };
        let on_line = !self.is_writing();
        match key {
            Key::Enter => match self.answers.transcript.focus {
                Some(at) => (at.block, at.part) == (q.block, q.part),
                None => !on_line || self.editor.is_empty() && !self.is_reading(),
            },
            Key::Char(c) => (!on_line || self.editor.is_empty()) && self.answers.button_for(c).is_some(),
            _ => false,
        }
    }

    /// It wasn't held after all.
    fn answer_from_afar(&mut self, key: Key) {
        let far = core::mem::replace(&mut self.far, true);
        self.beside_page(|shell| {
            if shell.answers_with(key) {
                shell.does_press(key);
            }
        });
        self.far = far;
    }

    fn press(&mut self, key: Key) {
        if self.is_before_secret() && let Key::Char(c) = if key == Key::Enter { Key::Char('\n') } else { key } {
            return self.paste_text(c.encode_utf8(&mut [0; 4]));
        }
        let now = self.port.borrow().now;
        self.look_at_question();
        if let Some(key) = self.perhaps.due(Some(key), now) {
            self.answer_from_afar(key);
        }
        let how = self.meant.press(key, self.again, self.far, now);
        if self.hushed && !self.far && matches!(key, Key::Enter | Key::Char(_)) {
            return;
        }
        let is_deaf = now < self.port.borrow().deaf;
        if self.answers_with(key) && (!self.perhaps.counts(key, how, now) || is_deaf) {
            if is_deaf {
                self.perhaps.forget();
            }
            return;
        }
        self.how = how;
        self.does_press(key);
        self.how = How::Anew;
    }

    fn does_press(&mut self, key: Key) {
        if self.is_bar_open() {
            return self.bar_key(key);
        }
        if self.keep_for_page(key) || key != Key::Ctrl('c') && phone::skip(&mut self.port.borrow_mut()) {
            return;
        }
        // Any key ends the report of the start; only letters are meant for the line.
        if self.transcript().starting && !matches!(key, Key::Char(c) if c != ' ') {
            return;
        }
        let cycle = self.cycle.take();
        self.touched();
        if key == Key::F(2) && (!self.is_calling() || self.transcript().framed().is_some()) {
            return self.toggle_bar(false);
        }
        if let Key::Ctrl(c @ ('c' | 'v')) = key
            && self.keyboard.is_shift()
            && !self.is_calling()
        {
            return if c == 'c' { self.copy() } else { self.paste() };
        }
        if self.unmark() && key == Key::Escape {
            return;
        }
        if self.is_writing() {
            return self.write(key);
        }
        match key {
            // Nothing is on them here, also if somebody elsewhere has them.
            Key::F(_) | Key::Insert | Key::Alt(_) => (),
            Key::Tab { back } if self.answers.transcript.focus.is_some() => self.answers.next_part(back),
            Key::Tab { .. } if self.editor.is_empty() => self.answers.enter(),
            Key::Tab { back } => {
                self.cycle = cycle;
                self.complete(back);
            }
            Key::Enter => self.enter(false),
            Key::Escape if self.answers.transcript.focus.is_some() && !self.answers.is_question() => self.leave(),
            Key::Escape => self.back(),
            Key::Ctrl('d') if self.editor.is_empty() && self.port.borrow().over.is_some() => self.port.borrow_mut().over = Some(true),
            Key::Ctrl('d') if self.editor.is_empty() && self.port.borrow().escape.is_some() => self.port.borrow_mut().escape = Some(true),
            Key::Ctrl('c') if self.job.is_some() => self.stop(),
            Key::Ctrl('c') => {
                self.leave();
                self.editor.show("");
            }
            Key::Ctrl('l') => {
                self.port.borrow_mut().shows_key = false;
                self.answers.clear(self.job.as_ref().map(|j| j.id));
            }
            Key::PageUp => self.page(true),
            Key::PageDown => self.page(false),
            Key::Up { shift: true } if self.answers.transcript.focus.is_none() => self.answers.enter(),
            Key::Up { .. } if self.answers.transcript.focus.is_none() => self.editor.older(),
            Key::Down { .. } if self.answers.transcript.focus.is_none() => self.editor.newer(),
            Key::Up { .. } => self.answers.up(self.columns),
            Key::Down { .. } => self.answers.down(self.columns),
            Key::Left { .. } | Key::Right { .. } if self.answers.transcript.focus.is_some() => self.sideways(matches!(key, Key::Right { .. })),
            Key::Home | Key::End if self.answers.transcript.focus.is_some() => self.answers.far(key == Key::End),
            Key::Char(c) if self.editor.is_empty() && self.answers.button_for(c).is_some() => {
                if let Some(place) = self.answers.button_for(c) {
                    self.ok(place);
                }
            }
            key => {
                self.leave();
                self.edit(key);
                let port = self.port.borrow();
                let is_enough = port.reading && port.enough.is_some_and(|n| self.editor.text().chars().count() >= n);
                drop(port);
                if is_enough {
                    return self.told(self.editor.text());
                }
            }
        }
        self.sync();
    }

    fn edit(&mut self, key: Key) {
        let e = &mut self.editor;
        match key {
            Key::Char(c) => e.insert(c),
            Key::Right { .. } | Key::End | Key::Ctrl('e') if e.at_end() && !self.accept.is_empty() => e.show(&self.accept),
            Key::Left { word } => e.left(word),
            Key::Right { word } => e.right(word),
            Key::Home | Key::Ctrl('a') => e.home(),
            Key::End | Key::Ctrl('e') => e.end(),
            Key::Backspace { word } => e.delete(|e| e.left(word)),
            Key::Delete { word } => e.delete(|e| e.right(word)),
            Key::Ctrl('w') => e.delete(|e| e.left(true)),
            Key::Ctrl('u') => e.delete(Editor::home),
            Key::Ctrl('k') => e.delete(Editor::end),
            _ => (),
        }
    }

    fn push(&mut self, button: Button) {
        let has_files = self.port.borrow().call.as_ref().is_some_and(|c| c.is_files);
        if matches!(button, Button::Mark | Button::More) && (!has_files || self.is_bar_open() || self.waits_for_page()) {
            return;
        }
        if self.is_bar_open() || self.waits_for_page() {
            return self.press(match button {
                Button::Up => Key::Up { shift: false },
                Button::Down => Key::Down { shift: false },
                Button::Left => Key::Left { word: false },
                Button::Right => Key::Right { word: false },
                Button::PageUp => Key::PageUp,
                Button::PageDown => Key::PageDown,
                Button::Ok => Key::Enter,
                Button::Back => Key::Escape,
                Button::Mark | Button::More => return,
            });
        }
        if self.transcript().starting {
            return;
        }
        if self.is_writing() {
            self.touched();
            return self.write_button(button);
        }
        if self.unmark() && button == Button::Back {
            return;
        }
        let offers = self.offers.take();
        let on_line = self.answers.transcript.focus.is_none();
        let empty = self.editor.is_empty() || offers.is_some();
        if button == Button::Back {
            self.cycle = None;
            self.tab = None;
            self.fresh = false;
            self.back();
            return self.sync();
        }
        self.touched();
        match button {
            Button::Up if on_line => self.answers.enter(),
            Button::Up => self.answers.up(self.columns),
            Button::Down if on_line => (),
            Button::Down => self.answers.down(self.columns),
            Button::Left | Button::Right if !on_line => self.sideways(button == Button::Right),
            Button::Left | Button::Right if empty => self.offer(offers, button == Button::Right),
            Button::Left => self.editor.left(false),
            Button::Right => self.edit(Key::Right { word: false }),
            Button::PageUp => self.page(true),
            Button::PageDown => self.page(false),
            Button::Mark | Button::More => (),
            Button::Ok | Button::Back => self.enter(true),
        }
        self.sync();
    }

    fn write_button(&mut self, button: Button) {
        if phone::skip(&mut self.port.borrow_mut()) {
            return;
        }
        let has_files = !self.answers.is_question() && self.port.borrow().call.as_ref().is_some_and(|c| c.is_files);
        let key = match button {
            // The shoulders: a pad has left and right for a page.
            Button::PageUp | Button::PageDown if has_files => Key::Tab { back: false },
            Button::Mark => Key::Insert,
            Button::More => Key::F(9),
            Button::Up => Key::Up { shift: false },
            Button::Down => Key::Down { shift: false },
            Button::Left => Key::Left { word: false },
            Button::Right => Key::Right { word: false },
            Button::PageUp => Key::PageUp,
            Button::PageDown => Key::PageDown,
            Button::Back if !self.answers.is_question() && self.port.borrow().page.as_ref().is_some_and(page::Page::is_vi) => {
                // Escape is no way out there.
                if let Some(page) = &mut self.port.borrow_mut().page {
                    page.leave();
                }
                return;
            }
            Button::Back if !self.answers.is_question() && self.is_calling() => {
                if let Some(call) = &mut self.port.borrow_mut().call {
                    call.menu();
                }
                return;
            }
            Button::Back => Key::Escape,
            Button::Ok if self.answers.is_question() || self.is_calling() => Key::Enter,
            Button::Ok if self.is_paging() => Key::Char(' '),
            // No new line by a remote.
            Button::Ok => return,
        };
        self.write(key);
    }

    /// `pad`: without letters an empty line has to do something, too.
    fn enter(&mut self, pad: bool) {
        match self.answers.transcript.focus {
            Some(place) => self.ok(place),
            None if !self.editor.is_empty() || self.port.borrow().reading => self.submit(self.editor.text(), None, pad),
            None if self.answers.is_question() => self.answers.focus_question(),
            None if pad => self.submit("ls".into(), None, true),
            None => self.answers.set_back(0),
        }
    }

    /// For a pad on an empty line: lines that are worth to be run.
    fn offer(&mut self, offers: Option<(Vec<String>, usize)>, on: bool) {
        let (all, at) = match offers {
            Some((all, at)) => {
                let n = all.len();
                (all, if on { at + 1 } else { at + n - 1 } % n)
            }
            None => {
                let mut all: Vec<String> = Vec::new();
                let frozen = self.guest.as_ref().is_some_and(|g| g.frozen);
                let last = self.last_game.as_ref().filter(|_| !frozen).and_then(|(_, p)| commands::line_for(&self.folder, &Target::Path(p.clone(), Kind::Game)));
                let home = commands::line_for(&self.folder, &Target::Path(path::HOME.into(), Kind::Folder));
                let fixed = [frozen.then(|| "go".into()), last, Some("ls".into()), Some("ls /".into()), home];
                let recent = self.editor.history().take(5).map(String::from);
                let settings = self.settings.iter().take(3).map(|s| String::from(*s));
                for line in fixed.into_iter().flatten().chain(settings).chain(["dial".into(), "receive".into(), "set".into(), "help".into()]).chain(recent) {
                    if !all.contains(&line) {
                        all.push(line);
                    }
                }
                let at = if on { 0 } else { all.len() - 1 };
                (all, at)
            }
        };
        self.editor.show(&all[at]);
        self.offers = Some((all, at));
    }

    fn page(&mut self, up: bool) {
        if self.answers.transcript.focus.is_some() {
            for _ in 0..4 {
                // Not down to the line at once.
                if up { self.answers.up(self.columns) } else { self.answers.down(self.columns) }
            }
        } else {
            self.answers.scroll(if up { PAGE as isize } else { -(PAGE as isize) }, self.columns);
        }
    }

    fn sideways(&mut self, right: bool) {
        let Some(place) = self.answers.transcript.focus else { return };
        match self.answers.part(place) {
            Some(&Part::Slider { value, min, max, .. }) => {
                let step = ((max.saturating_sub(min)) / 20).max(1);
                self.slide(place, if right { value.saturating_add(step) } else { value.saturating_sub(step) });
            }
            _ => self.answers.sideways(right),
        }
    }

    fn slide(&mut self, place: Place, value: i32) {
        if let Some((name, value)) = self.answers.slide(place, value) {
            // Only where it ends counts.
            self.wants.retain(|w| !matches!(w, Want::Set(n, _) if *n == name));
            self.wants.push(Want::Set(name, value));
        }
    }

    /// Does what the thing is there for.
    fn ok(&mut self, place: Place) {
        let target = match self.answers.means(place) {
            Some(Means::Targets(all)) => all.get(place.choice).cloned(),
            Some(Means::Answer) => {
                if self.port.borrow().now < self.port.borrow().deaf {
                    return;
                }
                self.answers.answered(place);
                self.port.borrow_mut().answer = Some(place.choice);
                return;
            }
            Some(Means::Setting(_)) => return self.leave(),
            Some(Means::Guest(Card { live: true, .. })) => {
                self.wants.push(Want::Go);
                return;
            }
            Some(Means::Guest(Card { open: Some(name), .. })) => Some(Target::Line(format!("go {}", parse::quote(name, false)))),
            Some(Means::Guest(Card { path: Some(path), .. })) => Some(Target::Path(path.clone(), Kind::Game)),
            Some(&Means::Program(n)) => return self.go_to(Seat::Program(n)),
            _ => None,
        };
        match target {
            Some(Target::Path(path, Kind::Value)) => {
                self.leave();
                self.editor.show(&format!("{} = ", parse::quote(&path::typed(&self.folder, &path), false)));
            }
            Some(target) => {
                if let Some(line) = commands::line_for(&self.folder, &target) {
                    self.submit_from(line, place);
                }
            }
            None => (),
        }
    }

    /// Runs a line for a thing. What is on the line stays there.
    fn submit_from(&mut self, line: String, place: Place) {
        let typed = (self.editor.text(), self.editor.cursor);
        self.submit(line, Some(place), true);
        self.editor.set(&typed.0, typed.1);
    }

    /// Out of a question, to the thing one came from, to the line, and there the line away.
    fn back(&mut self) {
        if self.port.borrow().receiver {
            return self.stop();
        }
        {
            let mut port = self.port.borrow_mut();
            if port.escape.is_some() && (!port.reading || self.editor.is_empty()) && !self.answers.is_question() {
                port.escape = Some(true);
                return;
            }
        }
        // One of Stan's steps: with it ends the task.
        if self.port.borrow().task.is_some() && self.job.is_some() {
            return self.stop();
        }
        let again = core::mem::replace(&mut self.went_back, true);
        match self.answers.transcript.focus {
            Some(place) if matches!(self.answers.means(place), Some(Means::Answer)) => self.stop(),
            Some(place) => match self.answers.origin(place.block) {
                Some(origin) => self.answers.set_focus(Some(origin)),
                None => self.leave(),
            },
            None if !self.editor.is_empty() => self.editor.show(""),
            None if self.answers.transcript.back > 0 => self.answers.set_back(0),
            None if self.answers.is_question() => self.stop(),
            None if !again => {
                let last = self.answers.transcript.blocks.len().wrapping_sub(1);
                if let Some(origin) = self.answers.origin(last) {
                    self.answers.set_focus(Some(origin));
                }
            }
            None => (),
        }
    }

    fn spot(&self) -> Option<Spot> {
        let before: String = self.editor.text().chars().take(self.editor.cursor).collect();
        complete::spot(&before)
    }

    fn entries(&self, spot: &Spot) -> Option<&[Entry]> {
        let folder = spot.folder(&self.folder);
        self.listing.as_ref().filter(|l| l.folder == folder && l.apps == spot.wants_apps() && l.names == spot.names(self.settings) && (l.programs.is_some() || !spot.is_command())).map(|l| &l.entries[..])
    }

    fn lists_root(&self) -> bool {
        self.listing.as_ref().is_some_and(|l| l.folder.trim_matches('/').is_empty())
    }

    fn complete(&mut self, back: bool) {
        if let Some((lines, at)) = &mut self.cycle {
            let n = lines.len();
            *at = if back { *at + n - 1 } else { *at + 1 } % n;
            let (line, cursor) = lines[*at].clone();
            return self.editor.set(&line, cursor);
        }
        let Some(spot) = self.spot() else { return };
        let Some(entries) = self.entries(&spot) else {
            self.tab = Some(back);
            return;
        };
        let mut lines = spot.lines(&self.editor.text(), self.editor.cursor, &self.words(&spot), entries, self.lists_root());
        if lines.is_empty() {
            return;
        }
        let at = if back { lines.len() - 1 } else { 0 };
        let (line, cursor) = lines[at].clone();
        self.editor.set(&line, cursor);
        match lines.len() {
            // Nothing else to go through: the next Tab begins anew, in the folder.
            1 => (),
            // What they have in common is only a step on the way.
            n if n > 2 && !back && !line.ends_with([' ', '/']) => {
                lines.remove(0);
                self.cycle = Some((lines, n - 2));
            }
            _ => self.cycle = Some((lines, at)),
        }
    }

    /// Names of settings, and of what a line may begin with, if this is its first word.
    fn words(&self, spot: &complete::Spot) -> Vec<&str> {
        let programs = self.listing.as_ref().filter(|_| spot.is_command()).and_then(|l| l.programs.as_deref()).unwrap_or_default();
        let settings = self.settings;
        settings.iter().copied().filter(|s| !settings::is_part(settings, s)).map(|s| -> &str { s }).chain(programs.iter().map(String::as_str)).collect()
    }

    /// Fetches the names that Tab and the hint need.
    fn look(&mut self, context: &mut Context) {
        if let Some(flow) = &mut self.looking {
            if let Poll::Ready(listing) = flow.as_mut().poll(context) {
                self.looking = None;
                self.listing = Some(listing);
                if let Some(back) = self.tab.take() {
                    // Without names there is nothing more to wait for either.
                    self.complete(back);
                    self.tab = None;
                }
                self.sync();
            }
            return;
        }
        if self.job.is_some() || !self.waiting.is_empty() || self.editor.is_empty() || self.answers.transcript.focus.is_some() {
            return;
        }
        let Some(spot) = self.spot().filter(|s| self.tab.is_some() || !s.is_empty()) else { return };
        if self.entries(&spot).is_none() {
            let folder = spot.folder(&self.folder);
            let ctx = Ctx { port: self.port.clone(), ..Ctx::default() };
            let (apps, names) = (spot.wants_apps(), spot.names(self.settings));
            let places = spot.is_command().then(|| self.state.borrow().places());
            self.looking = Some(Box::pin(async move {
                if let Some(names) = names {
                    let entries = commands::named(&ctx, &names).await;
                    return Listing { names: Some(names), folder, apps, entries, programs: None };
                }
                let mut entries = ctx.list(&folder).await.unwrap_or_default();
                for other in commands::OFFERED.iter().filter(|o| apps && !path::same(o, &folder)) {
                    let there: BTreeSet<String> = entries.iter().map(|e| e.name.to_lowercase()).collect();
                    pause().await;
                    let more = ctx.list(other).await.unwrap_or_default();
                    let more = more.into_iter().filter(|m| m.kind == Kind::Game && !there.contains(&m.name.to_lowercase()));
                    entries.extend(more.take(MOST_FILES.saturating_sub(there.len())));
                }
                let has_places = places.is_some();
                let mut programs = Vec::new();
                for place in places.unwrap_or_default() {
                    pause().await;
                    for e in ctx.list(&place).await.unwrap_or_default() {
                        match e.kind {
                            Kind::Game => programs.push(e.name),
                            Kind::File if commands::is_script(&e.name) => programs.push(e.name[..e.name.len() - 3].into()),
                            _ => (),
                        }
                    }
                }
                programs.truncate(MOST_FILES);
                Listing { names: None, folder, apps, entries, programs: has_places.then_some(programs) }
            }));
        }
    }

    fn hint(&self) -> Option<(String, String)> {
        let line = self.editor.text();
        if line.is_empty() || !self.editor.at_end() || self.cycle.is_some() || self.offers.is_some() || self.port.borrow().secret {
            return None;
        }
        let older = self.editor.history().find_map(|h| path::behind(h, &line).filter(|rest| !rest.is_empty()).map(|rest| (rest.into(), h.into())));
        older.or_else(|| {
            let spot = self.spot().filter(|s| !s.is_empty())?;
            spot.hint(&line, &self.words(&spot), self.entries(&spot).unwrap_or(&[]), self.lists_root())
        })
    }

    /// Tells the transcript about the line.
    fn sync(&mut self) {
        let (hint, accept) = self.hint().unwrap_or_default();
        self.accept = accept;
        let (secret, typed) = (self.port.borrow().secret, self.editor.text());
        let typed = if secret { typed.chars().map(|_| '*').collect() } else { typed };
        self.answers.line(path::shown(&self.folder), typed, self.editor.cursor, hint);
        self.look_at_status();
    }
}
