//! What the shell sees of this device: the card's files, the running game as a folder, settings.
//!
//! `Flyback` stays, `Turn` borrows for one turn of the main loop what the answers need, and is the `World`.

use crate::{audio::{self, Audio}, card::{Shelf, User, apps::{self as files_of_apps, FOLDER as APP_FILES}}, date, display, grow, heap, nas::{self, At, NET}, osd::Off, play::Play, println, rest, sd, seat, spent::{self, Meter, Part}, sticks::{self, USB}, time, tools::{self, Tools}, zipped};
use alloc::{borrow::Cow, boxed::Box, format, rc::Rc, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::{cell::RefCell, task::{Poll, ready}};
use flyback_package::{self as app, choice::Step};
use embedded_sdmmc::{Block, BlockIdx};
use flyback_bluetooth::Desk;
use flyback_files::Device as _;
use flyback_emu::{System, answer::Answer as Answered, ask::Look};
use flyback_games::{buttons::Layer, member, members};
use flyback_home::{CLOCKS, OUTPUTS, process::{Begin, Reply}, Answer, BlockDeed, Board, Choice, Device, Disks, Door, Entry, Fault, Format, Geometry, Growth, Guest, Kind, Make, Divide, Event, Media, Menus, Mount, Mounted, Net, Open, Pad, places, Picture, Platter, Playing, Room, Setting, Task, Voice, Volume, Where, Wish, World, Zone, bar::App};
use flyback_menu::{Age, BAUD_STANDARD, KNOB_NAMES, Knob, Menu, Settings, Tone};
use flyback_saver::Saver;
use flyback_net::Lines;
use flyback_proto::Mode;
use flyback_saves::{BLOCK, HEAD, Head, Slot, head};
use flyback_signal::output::{Chosen, Output};
use flyback_storage::{format, home::{self, Home, Mark, Moved}};

/// Reading in the machine: more takes too long for one turn.
const MOST: usize = 16 << 10;
/// After this long the rest is left for the next turn.
const PIECE_US: u64 = 1000;

/// What stays from one turn to the next.
pub struct Flyback {
    states: States,
    pub receiving: bool,
    /// Why the processor is slower than it could be, if it is.
    pub strain: Option<&'static str>,
    /// A text that is open in the shell and isn't on the card yet.
    pub unsaved: Option<String>,
    /// The question that the shell shows, in kernels for tests.
    pub question: Option<String>,
    /// Somebody wants to see the start screen, or a screen saver.
    pub intro: Option<Saver>,
    /// How that goes, or would go.
    pub reception: String,
    /// The game or state that is being started.
    starting: Option<Starting>,
    /// Who writes the first file for `/apps`, while that folder is made.
    makes_apps: Option<User>,
    /// Those who are just looking into a .zip.
    looks: Vec<zipped::Look>,
    /// What was chosen in the bar and is no line, for the next turn.
    pub wishes: Vec<Wish>,
    /// The system has to restart.
    pub restart: bool,
    pub off: Off,
    /// Which disk is just made the home, its mark, and how far that is.
    homing: Option<(String, Mark, u8)>,
    pub door: Door,
    pub make: Make,
    /// How often `Shelf` had looked for apps when those in `door` were noted.
    pub apps_read: u32,
    /// Of the picture, since the last turn.
    pub mode: Option<Mode>,
    /// It is that of a PC.
    pub shows_pc: bool,
    /// Connections of the shell to others.
    pub lines: Lines,
    pub tools: Tools,
    /// What is wanted of the radio, and what it has found.
    pub radio: Rc<RefCell<Desk>>,
    /// A kernel for tests, or QEMU: text is there at once until somebody sets a speed, as no test has time to wait for it.
    pub tested: bool,
}

impl Flyback {
    /// The speed of the shell's screen that holds now, 0: all at once.
    pub fn baud(&self, settings: &Settings) -> u32 {
        if self.tested { 0 } else { settings.baud.unwrap_or(BAUD_STANDARD) }
    }
}

impl Default for Flyback {
    fn default() -> Self {
        let taken = &[flyback_proto::PORT, flyback_remote::PORT, date::PORT];
        Self { states: States::default(), receiving: false, strain: None, unsaved: None, question: None, intro: None, reception: String::new(), starting: None, makes_apps: None, looks: Vec::new(), wishes: Vec::new(), restart: false, off: Off::Idle, homing: None, door: Door::default(), make: Make::default(), apps_read: u32::MAX, mode: None, shows_pc: false, lines: Lines::new(time::micros, taken).with(crate::usb::serial()), tools: Tools::default(), radio: Rc::default(), tested: cfg!(feature = "test-keys") || display::port().is_none() }
    }
}

impl Flyback {
    pub fn receive(&mut self, on: bool) {
        if self.receiving != on {
            println!("receive: {}", if on { &self.reception } else { "off" });
            self.receiving = on;
        }
    }
}

/// The states of the running game, or of the last one.
#[derive(Default)]
struct States {
    /// Sum of the game, and `Shelf::states_number`.
    of: Option<(u64, u32)>,
    /// The next one of `Slot::all`, and how much of its beginning is there.
    next: usize,
    got: usize,
    data: Vec<u8>,
    found: Vec<State>,
}

#[derive(Clone)]
struct State {
    slot: Slot,
    head: Head,
}

pub struct Turn<'a> {
    pub flyback: &'a mut Flyback,
    pub shelf: &'a mut Shelf,
    pub play: &'a mut Play,
    pub menu: &'a mut Menu,
    pub output: Option<Chosen>,
    pub clock: Option<flyback_menu::Clock>,
    pub audio: &'a mut Audio,
    /// Who asks.
    pub user: User,
}

fn plan(how: &Format, serial: u32) -> format::Plan {
    let kind = if how.divide == Divide::Fat32 { format::Kind::Fat32 } else { format::Kind::Exfat };
    format::Plan { kind, system: how.divide == Divide::System, label: how.label.clone(), serial }
}

fn volume(i: flyback_storage::Info) -> Volume {
    Volume { name: i.name, device: i.device, kind: i.kind, bytes: i.bytes, why: i.why }
}

/// The path that a file has on its own volume.
fn there(path: &str) -> String {
    nas::outside(path).map_or_else(|| path.to_string(), |(_, rest)| format!("/{rest}"))
}

/// Of which game something is.
#[derive(Clone, Copy)]
struct Whose {
    /// It is open.
    id: Option<u32>,
    system: System,
    game: u64,
}

enum Place<'a> {
    /// Or on a stick, or in the network.
    Card,
    /// The folder with all sticks.
    Usb,
    /// The one with all that is in the network.
    Net,
    /// The folder with all that are open.
    Open,
    /// None of them has this name.
    Nowhere,
    /// In a guest's own folder.
    Guest(Whose, &'a str),
    States(Whose),
    State(Whose, &'a str),
    /// All apps that need no file, and one of them.
    Apps,
    App(System),
}

/// The name of a folder for a game: what a file couldn't be called is left out.
fn folder_name(title: &str) -> String {
    let name: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.trim_matches('.').is_empty() { "game".to_string() } else { name }
}

/// The folder with all open games.
const OPEN: &str = "open";
/// The apps that start without a file, as if they were files.
const APPS: &str = "apps";

/// `of`: the system in whose folder it is.
fn with_kind(mut entry: Entry, of: Option<System>) -> Entry {
    if entry.kind == Kind::File && System::is_known_in(of, &entry.name) {
        entry.kind = Kind::Game;
    }
    entry
}

fn apps(shelf: &Shelf) -> impl Iterator<Item = Entry> {
    System::every().filter(|s| s.about().alone && shelf.has_app(*s)).map(app)
}

fn app(system: System) -> Entry {
    Entry { kind: Kind::Game, ..folder(system.folder()) }
}

fn folder(name: &str) -> Entry {
    Entry { name: name.to_string(), kind: Kind::Folder, size: 0, time: 0 }
}

/// What starts the app in this file, or why nothing does.
fn app_of_file(path: &str) -> Result<String, String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some(inside) = flyback_emu::app_of(path).filter(|n| !n.contains('/')) else {
        return Err(format!("the file of an app has to be in /{APPS}"));
    };
    let folder = inside.rsplit_once('.').map_or(inside, |(folder, _)| folder);
    match System::of_folder(folder) {
        Some(s) if s.about().alone => Ok(format!("/{APPS}/{folder}")),
        Some(_) => Err("this one starts with a file of its own".to_string()),
        None if app::HELPERS.iter().any(|h| h.eq_ignore_ascii_case(folder)) => Err(format!("{name} is no app: Flyback itself needs it")),
        None => Err(format!("this Flyback doesn't know the app {name}")),
    }
}

/// The app that a path in `/apps` is the file of.
fn app_file(path: &str) -> Option<&str> {
    let name = flyback_emu::app_of(path).filter(|n| !n.contains('/'))?;
    Step::of(name).filter(|(_, step)| *step == Step::Now).map(|(app, _)| app)
}

/// Folders first, then by name, like the card's.
fn insert(list: &mut Vec<Entry>, entry: Entry) {
    let key = |e: &Entry| (e.kind != Kind::Folder, e.name.to_lowercase());
    list.retain(|e| !e.name.eq_ignore_ascii_case(&entry.name));
    let at = list.iter().position(|e| key(e) > key(&entry)).unwrap_or(list.len());
    list.insert(at, entry);
}

/// Of a state on the card.
fn path(system: System, slot: Slot, game: u64) -> String {
    format!("/saves/{}/{}", system.name(), slot.file_name(game))
}

impl State {
    /// The first part of its name, by which it is found: the rest changes with the time.
    fn key(&self, newest: u32) -> String {
        match self.slot {
            Slot::Own(n) => n.to_string(),
            Slot::Auto(_) if self.head.number == newest => "last".to_string(),
            Slot::Auto(_) => "before".to_string(),
        }
    }

    fn path(&self, system: System) -> String {
        path(system, self.slot, self.head.game)
    }
}

impl States {
    /// The newest of those for going on.
    fn newest(&self) -> u32 {
        self.found.iter().filter(|s| matches!(s.slot, Slot::Auto(_))).map(|s| s.head.number).max().unwrap_or(0)
    }

    fn entry(&self, state: &State, zone: Zone) -> Entry {
        let age = Age { now: date::now(), then: state.head.time, zone };
        let name = format!("{}, {age}", state.key(self.newest()));
        Entry { name, kind: Kind::State, size: (state.head.blocks() * BLOCK) as u64, time: state.head.time }
    }

    fn find(&self, name: &str) -> Result<&State, Fault> {
        let key = name.split(',').next().unwrap_or("").trim();
        self.found.iter().find(|s| s.key(self.newest()).eq_ignore_ascii_case(key)).ok_or(Fault::NotFound)
    }
}

/// A start that somebody waits for: asked for in every turn.
struct Starting {
    user: User,
    /// The path, or which open game.
    what: String,
    asked: u64,
}

/// So long nobody has to ask for it until it is given up: longer than any turn.
const LEFT_US: u64 = 1_000_000;
/// For whoever asks for the same again: making room for a journal may be one turn of seconds, and nobody could ask meanwhile.
const LATE_US: u64 = 10_000_000;

impl Turn<'_> {
    /// What became of the start this user has begun with `what`. While somebody else's isn't over nobody gets another one.
    fn started(&mut self, what: &str) -> Option<Answer<()>> {
        let now = time::micros();
        // Nobody waits for it any more.
        let same = |s: &Starting| s.user == self.user && s.what == what;
        self.flyback.starting.take_if(|s| now > s.asked + if same(s) { LATE_US } else { LEFT_US });
        let starting = self.flyback.starting.as_mut()?;
        let mine = starting.user == self.user;
        if mine && starting.what != what {
            return None;
        }
        if mine {
            starting.asked = now;
        }
        let Some(result) = self.play.result() else {
            return Some(if mine { Poll::Pending } else { Poll::Ready(Err(Fault::Other("something else is just being started".to_string()))) });
        };
        if !mine {
            return None;
        }
        self.flyback.starting = None;
        Some(Poll::Ready(result.map_err(Fault::Other)))
    }

    /// All that is in this .zip.
    #[inline(never)]
    fn in_zip(&mut self, file: &str) -> Answer<Vec<flyback_zip::Entry>> {
        let user = self.user;
        // One look for each of them: whoever asks for something else has given up the last one.
        self.flyback.looks.retain(|l| l.is_wanted() && (l.user != user || l.is_at(user, file)));
        if self.flyback.looks.iter().all(|l| l.user != user) {
            self.flyback.looks.push(zipped::Look::new(user, file));
        }
        let Some(look) = self.flyback.looks.iter_mut().find(|l| l.user == user) else { return Poll::Pending };
        let all = ready!(look.poll(self.shelf));
        self.flyback.looks.retain(|l| l.user != user);
        Poll::Ready(all)
    }

    /// Whether this user is just looking into the .zip that is meant by this path.
    fn looks_into(&self, path: &str) -> bool {
        let file = flyback_emu::in_zip(path).map_or(path, |(file, _)| file);
        self.flyback.looks.iter().any(|l| l.is_wanted() && l.is_at(self.user, file))
    }

    fn place<'p>(&mut self, path: &'p str) -> Place<'p> {
        let path = path.trim_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        if let Some((name, _)) = sticks::split(path) {
            return if name.is_empty() { Place::Usb } else { Place::Card };
        }
        if let Some((name, _)) = nas::split(path) {
            return if name.is_empty() { Place::Net } else { Place::Card };
        }
        if first.eq_ignore_ascii_case(APPS) {
            // All others are files on the card.
            return if rest.is_empty() { Place::Apps } else { System::alone(rest).map_or(Place::Card, Place::App) };
        }
        let (whose, rest) = if first.eq_ignore_ascii_case(OPEN) {
            if rest.is_empty() {
                return Place::Open;
            }
            let (name, rest) = rest.split_once('/').unwrap_or((rest, ""));
            match self.names().into_iter().find(|(_, n)| n.to_lowercase() == name.to_lowercase()) {
                Some((whose, _)) => (whose, rest),
                None => return Place::Nowhere,
            }
        } else {
            match self.systems().into_iter().find(|w| first.eq_ignore_ascii_case(w.system.folder())) {
                Some(whose) => (whose, rest),
                None => return Place::Card,
            }
        };
        let (first, name) = rest.split_once('/').unwrap_or((rest, ""));
        match first.eq_ignore_ascii_case("states") {
            true if name.is_empty() => Place::States(whose),
            true => Place::State(whose, name),
            false => Place::Guest(whose, rest),
        }
    }

    /// The open games with the names of their folders; two of the same name are counted.
    fn names(&self) -> Vec<(Whose, String)> {
        let mut all: Vec<(Whose, String)> = self.play.opened().map(|o| (Whose { id: Some(o.id), system: o.system, game: o.game }, folder_name(o.title))).collect();
        // The one opened first keeps its name, whichever is in front.
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|i| all[*i].0.id);
        let mut given: Vec<String> = Vec::new();
        for i in order {
            let name = all[i].1.clone();
            let mut n = 1;
            while given.iter().any(|g| g.to_lowercase() == all[i].1.to_lowercase()) {
                n += 1;
                all[i].1 = format!("{name} {n}");
            }
            given.push(all[i].1.clone());
        }
        all
    }

    /// Right after the start: whether a path may mean the folder of a system although nobody knows yet of which game.
    fn is_early(&self, path: &str) -> bool {
        let first = path.trim_matches('/').split('/').next().unwrap_or("");
        System::ALL.iter().any(|s| first.eq_ignore_ascii_case(s.folder())) && self.play.looks_for_last()
    }

    /// Whose folder a system has: its game that was used last. Without one there are still the states of the last game.
    fn systems(&self) -> Vec<Whose> {
        let mut all: Vec<Whose> = Vec::new();
        let last = self.play.last().and_then(|l| Some(Whose { id: None, system: System::of_path(&l.path)?, game: l.game }));
        for whose in self.play.opened().map(|o| Whose { id: Some(o.id), system: o.system, game: o.game }).chain(last) {
            if all.iter().all(|w| w.system != whose.system) {
                all.push(whose);
            }
        }
        all
    }

    /// Something in the machine; `T` is what `Look` says of it. `what` says all that makes this question another one.
    /// Without a machine there is nothing but the states.
    fn inside<T: Answered + 'static>(&mut self, whose: Whose, what: &str, look: Look) -> Answer<T> {
        match whose.id {
            Some(id) => self.play.inside(self.user, id, what, look),
            None => Poll::Ready(Err(Fault::NoGuest)),
        }
    }

    /// The same for something that changes the machine.
    fn alter<T: Answered + 'static>(&mut self, whose: Whose, what: &str, look: Look) -> Answer<T> {
        whose.id.into_iter().for_each(|id| self.play.alter(id));
        self.inside(whose, what, look)
    }

    /// The folders of the home in its root.
    fn list_home(&mut self) -> Answer<Vec<Entry>> {
        let Home::Here(_, _, name) = self.shelf.home() else { return Poll::Ready(Ok(Vec::new())) };
        let root = format!("/{USB}/{name}");
        self.shelf.list(self.user, &root).map_ok(|l| l.into_iter().map(|f| f.entry).filter(|e| home::moves(&e.name)).collect())
    }

    /// Where the file of an app is that counts, for a path in `/apps`; any other path as it is. New files go to the card, whatever is there.
    fn there<'p>(&mut self, path: &'p str) -> Answer<Cow<'p, str>> {
        let Some(app) = app_file(path) else { return Poll::Ready(Ok(Cow::Borrowed(path))) };
        Poll::Ready(Ok(ready!(self.shelf.app(app))?.map_or(Cow::Borrowed(path), |f| Cow::Owned(f.path))))
    }

    /// The folder with the apps: those that start without a file of theirs, and of all files of an app the one that counts.
    fn list_apps(&mut self) -> Answer<Vec<Entry>> {
        let files = ready!(self.shelf.apps())?;
        // The folder comes with the first file.
        let mut list: Vec<Entry> = ready!(self.shelf.list(self.user, APP_FILES)).unwrap_or_default().into_iter().map(|f| f.entry).collect();
        list.retain(|e| Step::of(&e.name).is_none() && !files_of_apps::LEFT_OUT.ends_with(&e.name));
        files.into_iter().for_each(|e| insert(&mut list, e));
        apps(self.shelf).for_each(|a| insert(&mut list, a));
        Poll::Ready(Ok(list))
    }

    /// The server for SSH waits until its files are where they belong.
    fn system(&self, path: &str) -> Answer<()> {
        if self.user == User::Remote && places::is_ours(path) { self.shelf.system() } else { Poll::Ready(Ok(())) }
    }

    /// Something that changes the card at `path`.
    fn change(&mut self, path: &str, ask: impl FnMut(&mut At, &str) -> flyback_files::Answer<(), sticks::Trouble>) -> Answer<()> {
        // The volume itself.
        if nas::outside(path).is_some_and(|(_, rest)| rest.is_empty()) {
            return Poll::Ready(Err(Fault::ReadOnly));
        }
        if self.user != User::Remote && places::is_ours(path) {
            return Poll::Ready(Err(Fault::ReadOnly));
        }
        ready!(self.system(path))?;
        let done = self.shelf.at(self.user, path, ask);
        if done.is_ready() {
            // Also after a fault: something may have changed before it.
            self.shelf.changed(path);
        }
        done
    }

    /// Reads the beginning of each state, if that hasn't been done yet.
    fn states(&mut self, Whose { system, game, .. }: Whose) -> Answer<()> {
        let (of, start) = ((game, self.shelf.states_number()), time::micros());
        let s = &mut self.flyback.states;
        if s.of != Some(of) {
            *s = States { of: Some(of), data: vec![0; HEAD * BLOCK], ..States::default() };
        }
        while let Some(slot) = Slot::all().nth(s.next) {
            if time::micros() > start + PIECE_US {
                return Poll::Pending;
            }
            let path = path(system, slot, game);
            let n = match ready!(self.shelf.at(self.user, &path, |t, p| t.read(p, s.got as u64, &mut s.data[s.got..]))) {
                Ok(n) => n,
                Err(Fault::NotFound | Fault::NotAFolder | Fault::IsAFolder) => 0,
                Err(why) => return Poll::Ready(Err(why)),
            };
            s.got += n;
            if n > 0 && s.got < s.data.len() {
                continue;
            }
            // Room for one that was never written has no head.
            if s.got == s.data.len()
                && let Some(head) = head(&s.data).filter(|h| h.game == game)
            {
                s.found.push(State { slot, head });
            }
            (s.next, s.got) = (s.next + 1, 0);
        }
        s.data = Vec::new();
        // The last one before the one before it.
        let newest = s.newest();
        s.found.sort_by_key(|f| match f.slot {
            Slot::Auto(_) => (f.head.number != newest) as u8,
            Slot::Own(n) => 1 + n,
        });
        Poll::Ready(Ok(()))
    }

    fn state(&mut self, whose: Whose, name: &str) -> Answer<State> {
        self.states(whose).map(|done| done.and_then(|()| self.flyback.states.find(name).cloned()))
    }
}

fn why_not(e: flyback_grow::Error<crate::sd::Error>) -> Fault {
    match e {
        flyback_grow::Error::Stays(why) => Fault::Other(format!("{why}")),
        flyback_grow::Error::Disk(e) => {
            println!("grow: {e}");
            Fault::NoCard
        }
    }
}

impl Turn<'_> {
    /// The mode of this name for a CRT, or the one that is on, and whether it is that one. A system's own is the same with two fields.
    fn mode_of(&self, name: Option<&str>) -> Option<(flyback_proto::Mode, bool)> {
        let on = self.flyback.mode.filter(|m| m.is_scart());
        if let Some(on) = on.filter(|m| name.is_none() || self.menu.settings.name(*m) == name) {
            return Some((on, true));
        }
        self.menu.list_modes(true).into_iter().find(|m| Some(m.0) == name).map(|m| (m.1, false))
    }
}

impl Turn<'_> {
    /// A disk of which nothing is in use, and that isn't Flyback's own.
    fn may_change(&self, number: u32) -> Result<flyback_storage::Media, Fault> {
        let media = self.shelf.sticks.media().into_iter().find(|m| m.number == number).ok_or(Fault::NotFound)?;
        let why = if media.protected {
            "it is write protected"
        } else if media.volumes.iter().any(|v| self.shelf.home().is_on(&v.name)) {
            "it is Flyback's home. home set card goes back to the card first"
        } else if self.shelf.sticks.mounts_of(number).iter().any(|m| self.play.uses(*m, self.shelf)) {
            "a game or an app from it is open: stop that first"
        } else {
            return Ok(media);
        };
        Err(Fault::Other(why.into()))
    }
}

impl World for Turn<'_> {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        if self.is_early(path) {
            return Poll::Pending;
        }
        Poll::Ready(match self.place(path) {
            Place::Card => {
                let at_home = self.shelf.home().is_disk();
                if at_home && path.trim_matches('/').eq_ignore_ascii_case(home::CARD) {
                    let list = ready!(self.shelf.list(self.user, "/"));
                    return Poll::Ready(list.map(|l| l.into_iter().map(|f| f.entry).filter(|e| home::moves(&e.name) || home::is_apps(&e.name)).collect()));
                }
                let list = if self.looks_into(path) { Err(Fault::NotAFolder) } else { ready!(self.shelf.list(self.user, path)) };
                if matches!(list, Err(Fault::NotFound | Fault::NotAFolder))
                    && let Some((file, folder)) = flyback_emu::in_zip(path).or_else(|| flyback_emu::is_zip(path).then_some((path, "")))
                {
                    let all = ready!(self.in_zip(file))?;
                    return Poll::Ready(members(&all, file, folder).map(|list| list.into_iter().map(zipped::entry).collect()).ok_or(Fault::NotFound));
                }
                // What is there of the home's folders, instead of the card's.
                let moved = match self.shelf.home().mount().filter(|_| path.trim_matches('/').is_empty()) {
                    Some(_) => ready!(self.list_home()).unwrap_or_default(),
                    None => Vec::new(),
                };
                list.map(|list| {
                    let of = System::of_place(path);
                    let mut list: Vec<Entry> = list.into_iter().map(|f| with_kind(f.entry, of)).collect();
                    if path.split('/').find(|f| !f.is_empty()).is_some_and(|f| f.eq_ignore_ascii_case("saves")) {
                        // Flyback makes them with short names only, which are in capitals on a card.
                        list.iter_mut().filter(|e| !e.name.contains(char::is_lowercase)).for_each(|e| e.name.make_ascii_lowercase());
                    }
                    if at_home && path.trim_matches('/').is_empty() {
                        list.retain(|e| !home::moves(&e.name));
                        moved.into_iter().for_each(|e| insert(&mut list, e));
                        insert(&mut list, folder(home::CARD));
                    }
                    if path.trim_matches('/').is_empty() {
                        self.systems().iter().for_each(|w| insert(&mut list, folder(w.system.folder())));
                        if self.play.opened().next().is_some() {
                            insert(&mut list, folder(OPEN));
                        }
                        insert(&mut list, folder(APPS));
                        if !self.shelf.sticks.mounts.borrow().is_empty() {
                            insert(&mut list, folder(USB));
                        }
                        if !self.shelf.nets.is_empty() {
                            insert(&mut list, folder(NET));
                        }
                    }
                    list
                })
            }
            Place::Open => {
                let mut list = Vec::new();
                for (_, name) in self.names() {
                    insert(&mut list, folder(&name));
                }
                Ok(list)
            }
            Place::Usb => {
                let mut list = Vec::new();
                self.shelf.sticks.mounts.borrow().iter().for_each(|m| insert(&mut list, folder(&m.name)));
                Ok(list)
            }
            Place::Net => {
                let mut list = Vec::new();
                self.shelf.nets.names().for_each(|name| insert(&mut list, folder(name)));
                Ok(list)
            }
            Place::Nowhere => Err(Fault::NotFound),
            Place::Apps => ready!(self.list_apps()),
            Place::App(_) => Err(Fault::NotAFolder),
            Place::Guest(whose, "") => {
                // One that made room has only its states here.
                let whole = self.play.opened().any(|o| Some(o.id) == whose.id && o.whole);
                let mut list = if whole { ready!(self.inside(whose, "list ", Look::List("")))? } else { Vec::new() };
                insert(&mut list, folder("states"));
                Ok(list)
            }
            Place::Guest(whose, path) => ready!(self.inside(whose, &format!("list {path}"), Look::List(path))),
            Place::States(whose) => ready!(self.states(whose)).map(|()| {
                let (states, zone) = (&self.flyback.states, self.zone());
                states.found.iter().map(|s| states.entry(s, zone)).collect()
            }),
            Place::State(whose, name) => ready!(self.state(whose, name)).and(Err(Fault::NotAFolder)),
        })
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        if self.is_early(path) {
            return Poll::Pending;
        }
        Poll::Ready(match self.place(path) {
            Place::Usb => Ok(folder(USB)),
            Place::Net => Ok(folder(NET)),
            Place::Card if let Some((name, "")) = nas::split(path) => self.shelf.nets.name(name).map(folder).ok_or(Fault::NotFound),
            Place::Card if sticks::split(path).is_some_and(|(_, rest)| rest.is_empty()) => {
                let name = sticks::split(path).map_or("", |(name, _)| name);
                self.shelf.sticks.find(name).map(|i| folder(&self.shelf.sticks.mounts.borrow()[i].name)).ok_or(Fault::NotFound)
            }
            Place::Card if self.shelf.home().is_disk() && path.trim_matches('/').eq_ignore_ascii_case(home::CARD) => Ok(folder(home::CARD)),
            Place::Card => {
                let found = if flyback_emu::in_zip(path).is_some() && self.looks_into(path) { Err(Fault::NotFound) } else {
                    let there = ready!(self.there(path))?;
                    ready!(self.shelf.find(self.user, &there))
                };
                // The .zip itself isn't there either, or it would have been found.
                if matches!(found, Err(Fault::NotFound | Fault::NotAFolder))
                    && let Some((file, name)) = flyback_emu::in_zip(path)
                {
                    let all = ready!(self.in_zip(file))?;
                    return Poll::Ready(member(&all, file, name).map(zipped::entry).ok_or(Fault::NotFound));
                }
                found.map(|f| with_kind(f.entry, System::of_place(path)))
            }
            Place::Open => Ok(folder(OPEN)),
            Place::Apps => Ok(folder(APPS)),
            Place::App(system) => Ok(app(system)),
            Place::Nowhere => Err(Fault::NotFound),
            Place::Guest(whose, "") => {
                let own = path.trim_matches('/').contains('/');
                let name = self.names().into_iter().find(|(w, _)| own && w.id == whose.id).map(|(_, name)| name);
                Ok(folder(name.as_deref().unwrap_or(whose.system.folder())))
            }
            Place::Guest(whose, path) => ready!(self.inside(whose, &format!("entry {path}"), Look::Entry(path))),
            Place::States(_) => Ok(folder("states")),
            Place::State(whose, name) => ready!(self.state(whose, name)).map(|s| self.flyback.states.entry(&s, self.zone())),
        })
    }

    fn remarks(&mut self, path: &str) -> Answer<Vec<String>> {
        if !matches!(self.place(path), Place::Apps) {
            return Poll::Ready(Ok(Vec::new()));
        }
        ready!(self.shelf.apps())?;
        Poll::Ready(Ok(self.shelf.remarks().into_iter().chain(self.shelf.missing()).collect()))
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        ready!(self.system(path))?;
        match self.place(path) {
            Place::Card if self.user != User::Remote && places::is_secret(path) => Poll::Ready(Err(Fault::Other("nobody gets to read this key".to_string()))),
            Place::Card => {
                let there = ready!(self.there(path))?;
                self.shelf.at(self.user, &there, |t, p| t.read(p, from, buffer))
            }
            Place::Nowhere => Poll::Ready(Err(Fault::NotFound)),
            Place::App(_) => Poll::Ready(Ok(0)),
            Place::Guest(_, "") | Place::States(_) | Place::Open | Place::Apps | Place::Usb | Place::Net => Poll::Ready(Err(Fault::IsAFolder)),
            Place::Guest(whose, path) => {
                let n = buffer.len().min(MOST);
                let data: Vec<u8> = ready!(self.inside(whose, &format!("read {from} {n} {path}"), Look::Read { path, from, len: n }))?;
                let n = data.len().min(n);
                buffer[..n].copy_from_slice(&data[..n]);
                Poll::Ready(Ok(n))
            }
            Place::State(whose, name) => {
                let state = ready!(self.state(whose, name))?;
                // Behind it is room for a larger one.
                let left = (state.head.blocks() * BLOCK) as u64;
                let n = (buffer.len() as u64).min(left.saturating_sub(from)) as usize;
                let path = state.path(whose.system);
                self.shelf.at(self.user, &path, |t, p| t.read(p, from, &mut buffer[..n]))
            }
        }
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        match self.place(path) {
            Place::Card => {
                // Making the folder takes many turns, and the write that didn't find it would throw away in each what is known of the card.
                if self.flyback.makes_apps == Some(self.user) {
                    let made = ready!(self.change(APPS, |t, p| t.make_folder(p)));
                    self.flyback.makes_apps = None;
                    if let Err(why) = made && !matches!(why, Fault::Exists) {
                        return Poll::Ready(Err(why));
                    }
                    return Poll::Pending;
                }
                let done = ready!(self.change(path, |t, p| t.write(p, from, data)));
                // It is always in the list, so nobody would think of making it.
                if matches!(done, Err(Fault::NotFound)) && flyback_emu::app_of(path).is_some_and(|name| !name.contains('/')) {
                    self.flyback.makes_apps = Some(self.user);
                    return Poll::Pending;
                }
                Poll::Ready(done)
            }
            Place::Nowhere => Poll::Ready(Err(Fault::NotFound)),
            Place::Guest(_, "") | Place::States(_) | Place::Open | Place::Apps | Place::Usb | Place::Net => Poll::Ready(Err(Fault::IsAFolder)),
            Place::Guest(whose, path) => {
                let what = format!("write {from} {} {:x} {path}", data.len(), flyback_emu::sum(data));
                self.alter(whose, &what, Look::Write { path, from, data })
            },
            Place::State(..) | Place::App(_) => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn make_folder(&mut self, path: &str) -> Answer<()> {
        match self.place(path) {
            Place::Card => self.change(path, |t, p| t.make_folder(p)),
            Place::Guest(_, "") | Place::States(_) | Place::Open | Place::Apps | Place::Usb | Place::Net => Poll::Ready(Err(Fault::Exists)),
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn patch(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        let there = &*ready!(self.there(path))?;
        if !matches!(self.place(there), Place::Card) {
            return Poll::Ready(Err(Fault::ReadOnly));
        }
        // Under any other name, too; once is enough.
        let found = if data.is_empty() { Some(ready!(self.shelf.find(self.user, there))?) } else { None };
        let whose = found.map(|f| self.shelf.whose(&f, there));
        if self.play.has_open(there, whose) {
            return Poll::Ready(Err(Fault::Other("a game has it open: end that first".into())));
        }
        self.change(there, |t, p| t.patch(p, from, data))
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        match self.place(path) {
            Place::Card => {
                let there = ready!(self.there(path))?;
                self.change(&there, |t, p| t.remove(p))
            }
            Place::Nowhere => Poll::Ready(Err(Fault::NotFound)),
            Place::Guest(_, "") | Place::States(_) | Place::Open | Place::Apps | Place::Usb | Place::Net | Place::App(_) => Poll::Ready(Err(Fault::ReadOnly)),
            Place::Guest(whose, path) => self.alter(whose, &format!("remove {path}"), Look::Remove(path)),
            Place::State(whose, name) => {
                let state = ready!(self.state(whose, name))?;
                let path = state.path(whose.system);
                ready!(self.change(&path, |t, p| t.remove(p)))?;
                if let Slot::Own(n) = state.slot
                    && self.play.sum() == Some(state.head.game)
                {
                    self.play.not_saved(n);
                }
                Poll::Ready(Ok(()))
            }
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        let from = &*ready!(self.there(from))?;
        match (self.place(from), self.place(to)) {
            (Place::Card, Place::Card) if self.user != User::Remote && places::is_ours(to) => Poll::Ready(Err(Fault::ReadOnly)),
            (Place::Card, Place::Card) if self.shelf.volume(from) != self.shelf.volume(to) => Poll::Ready(Err(Fault::Other("only a copy can go there".to_string()))),
            (Place::Card, Place::Card) => {
                let target = there(&ready!(self.shelf.resolve(to))?);
                ready!(self.change(from, |t, p| t.rename(p, &target)))?;
                self.shelf.changed(to);
                Poll::Ready(Ok(()))
            }
            (Place::Guest(a, from), Place::Guest(b, to)) if a.id == b.id => {
                self.alter(a, &format!("rename {from}/{to}"), Look::Rename { from, to })
            },
            (Place::State(..) | Place::States(_), Place::State(..) | Place::States(_)) => Poll::Ready(Err(Fault::ReadOnly)),
            _ => Poll::Ready(Err(Fault::Other("only a copy can go there".to_string()))),
        }
    }

    fn replace(&mut self, from: &str, to: &str) -> Answer<()> {
        let from = &*ready!(self.there(from))?;
        match (self.place(from), self.place(to)) {
            (Place::Card, Place::Card) if self.user != User::Remote && places::is_ours(to) => Poll::Ready(Err(Fault::ReadOnly)),
            (Place::Card, Place::Card) if self.shelf.volume(from) != self.shelf.volume(to) => Poll::Ready(Err(Fault::Other("only a copy can go there".to_string()))),
            (Place::Card, Place::Card) => {
                let target = there(&ready!(self.shelf.resolve(to))?);
                ready!(self.change(from, |t, p| t.replace(p, &target)))?;
                self.shelf.changed(to);
                Poll::Ready(Ok(()))
            }
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn room(&mut self, path: &str) -> Answer<Room> {
        match self.place(path) {
            Place::Guest(whose, path) if whose.id.is_some() => self.inside(whose, &format!("room {path}"), Look::Room(path)).map_ok(|(free, all)| Room { free, all, about: false }),
            Place::Usb | Place::Net => Poll::Ready(Err(Fault::IsAFolder)),
            Place::Card if self.shelf.volume(path) != 0 => self.shelf.at(self.user, path, |t, _| t.room()),
            _ => self.shelf.free(self.user),
        }
    }

    fn queue(&mut self, path: &str) -> Option<u32> {
        // Folders in the root and those with apps are put together from several places, and a look into a .zip there is only one for each user.
        let folder = path.trim_start_matches('/').split_once('/')?.0;
        if !matches!(self.place(path), Place::Card) || folder.eq_ignore_ascii_case(APPS) || flyback_emu::in_zip(path).is_some() {
            return None;
        }
        Some(self.shelf.volume(path)).filter(|v| *v != u32::MAX)
    }

    fn settle(&mut self, path: &str) -> Answer<()> {
        self.shelf.settled(self.user, path)
    }

    fn sync(&mut self) -> Answer<()> {
        if self.shelf.is_writing() || !self.flyback.door.is_stored() || !self.shelf.is_tidy() {
            return Poll::Pending;
        }
        self.settle("/")
    }

    fn make(&self) -> Make {
        self.flyback.make.clone()
    }

    fn doubt(&mut self, path: &str) -> Answer<()> {
        ready!(self.settle(path))?;
        let Some((name, _)) = sticks::split(path) else { return Poll::Ready(Ok(())) };
        self.shelf.sticks.doubt(name, time::micros()).map_err(|why| Fault::Other(format!("{why}")))
    }

    fn volumes(&self) -> Vec<Volume> {
        self.shelf.sticks.infos().into_iter().map(volume).collect()
    }

    fn devices(&self) -> (Vec<Device>, u32) {
        let all = self.shelf.sticks.plugged().into_iter().map(|p| Device { name: p.name, speed: p.speed, milliamperes: p.milliamperes });
        (all.collect(), flyback_storage::MILLIAMPERES)
    }

    fn eject(&mut self, name: &str) -> Answer<Vec<String>> {
        if self.shelf.home().is_on(name) && self.play.has_any() {
            return Poll::Ready(Err(Fault::Other("Flyback's home is there: end the games and apps that are open first".into())));
        }
        self.shelf.sticks.eject(name, time::micros()).map_err(Fault::Other)
    }

    fn media(&self) -> Vec<Media> {
        self.shelf.sticks.media().into_iter().map(|m| Media { number: m.number, name: m.name, bytes: m.bytes, protected: m.protected, volumes: m.volumes.into_iter().map(volume).collect() }).collect()
    }

    fn platters(&mut self) -> Vec<Platter> {
        let sticks = &self.shelf.sticks;
        let home = self.shelf.home();
        // The folders in / are there where the home is.
        let volumes = |number: u32| {
            let mut all = sticks.places(number);
            let of_home = all.iter().find(|v| home.is_on(&v.0)).map(|v| (String::new(), v.1));
            all.extend(of_home);
            all
        };
        let card = (!seat::is_usb() && sd::Card::size() > 0).then(|| Platter { number: 0, name: "SD card".into(), blocks: sd::Card::size(), volumes: if home.is_disk() { Vec::new() } else { vec![(String::new(), 0)] }, locked: "Flyback was started from it".into() });
        let disks = sticks.all_media().into_iter().map(|m| Platter {
            number: m.number, blocks: m.bytes / 512, volumes: volumes(m.number), name: m.name,
            locked: if m.kept { "Flyback was started from it".into() } else if sticks.is_changed(m.number) { flyback_storage::CHANGED.into() } else { self.may_change(m.number).err().map(|f| f.to_string()).unwrap_or_default() },
        });
        card.into_iter().chain(disks).collect()
    }

    fn platter(&mut self, number: u32, deed: &BlockDeed) -> Answer<Vec<u8>> {
        let fault = |why: flyback_storage::Error| Fault::Other(why.to_string());
        if number == 0 {
            let BlockDeed::Read { at, count } = *deed else { return Poll::Ready(Err(Fault::ReadOnly)) };
            // Nobody else has the card while a state is written.
            if seat::is_usb() || at.checked_add(count as u64).is_none_or(|end| end > sd::Card::size().min(u32::MAX as u64)) {
                return Poll::Ready(Err(Fault::NotFound));
            } else if self.shelf.is_writing() {
                return Poll::Pending;
            }
            let why = |e: sd::Error| Fault::Other(e.to_string());
            let card = sd::Card::started().map_err(why)?;
            let mut blocks = alloc::vec![Block::new(); card.reads().min(count as usize)];
            return match card.fetch(&mut blocks, BlockIdx(at as u32)) {
                Ok(false) => Poll::Pending,
                done => Poll::Ready(done.map(|_| blocks.iter().flat_map(|b| b.contents).collect()).map_err(why)),
            };
        }
        let sticks = &self.shelf.sticks;
        let Some(disk) = sticks.disk(number) else { return Poll::Ready(Err(Fault::NotFound)) };
        match deed {
            BlockDeed::Read { at, count } => {
                let some = disk.several(*at, (*count).min(128)).map_err(fault)?;
                return some.map_or(Poll::Pending, |some| Poll::Ready(Ok(some)));
            }
            BlockDeed::Take => {
                if !sticks.is_taken(number) {
                    self.may_change(number)?;
                    ready!(sticks.take_whole(number, time::micros())).map_err(Fault::Other)?;
                }
            }
            BlockDeed::GiveBack => sticks.give_back(number),
            _ if !sticks.is_taken(number) => return Poll::Ready(Err(Fault::ReadOnly)),
            BlockDeed::Write { at, data } => {
                if !disk.has_room().map_err(fault)? {
                    return Poll::Pending;
                }
                disk.write_many(*at, (data.len() / 512) as u32, &data[..].into(), 0).map_err(fault)?;
            }
            BlockDeed::Store => {
                disk.barrier();
                if !disk.is_stored().map_err(fault)? || !disk.forget() {
                    return Poll::Pending;
                }
            }
        }
        Poll::Ready(Ok(Vec::new()))
    }

    fn may_format(&self, number: u32, how: &Format) -> Result<String, Fault> {
        let media = self.may_change(number)?;
        let plan = plan(how, 0);
        let label = format::label(plan.kind, &plan.label).map_err(|why| Fault::Other(why.into()))?;
        format::fits(&plan, media.bytes / 512).map_err(Fault::Other)?;
        Ok(label)
    }

    fn format(&mut self, number: u32, how: &Format) -> Answer<String> {
        // Once it has begun nothing can be open there.
        if self.shelf.sticks.formatted().is_none() {
            self.may_format(number, how)?;
        }
        let now = time::micros();
        let plan = plan(how, (date::now() as u32).rotate_left(12) ^ now as u32);
        self.shelf.sticks.format(number, &plan, now).map_err(Fault::Other)
    }

    fn formatted(&self) -> Option<(u64, u64)> {
        self.shelf.sticks.formatted()
    }

    fn mounts(&self) -> Vec<Mounted> {
        self.shelf.nets.list()
    }

    fn mount(&mut self, mount: &Mount) -> Answer<()> {
        self.shelf.nets.mount(mount)
    }

    fn keep_mount(&mut self, name: &str, keep: bool) -> Result<(), Fault> {
        self.shelf.nets.keep(name, keep, &mut self.flyback.door)
    }

    fn unmount(&mut self, name: &str) -> Answer<()> {
        // Once: it stays forgotten, whatever the server says to it.
        let _ = self.shelf.nets.keep(name, false, &mut self.flyback.door);
        self.shelf.nets.unmount(name)
    }

    fn leaves_room(&mut self, path: &str, len: usize) -> Answer<()> {
        self.shelf.leaves_room(self.user, path, len)
    }

    fn home(&self) -> Where {
        let name = |m: &Mark| m.name.clone();
        match self.shelf.home() {
            Home::Unknown | Home::Card => Where::Card,
            Home::Wanted(m) => Where::Looks(name(m)),
            Home::Missed(m, back) => Where::Missed(name(m), *back),
            Home::Here(_, _, name) => Where::Disk(name.clone()),
            Home::Gone(m) => Where::Gone(name(m)),
        }
    }

    fn hold(&mut self, on: bool) -> Answer<()> {
        self.play.held = false;
        if !on {
            return Poll::Ready(Ok(()));
        }
        if self.play.has_any() {
            return Poll::Ready(Err(Fault::Other("games or apps are open: end them first".into())));
        }
        if !self.play.is_done() || self.shelf.is_writing() || !self.shelf.home().is_known() {
            return Poll::Pending;
        }
        self.play.held = true;
        Poll::Ready(Ok(()))
    }

    fn copied(&mut self, from: &str, to: &str) -> Answer<Option<String>> {
        // Only a hard disk is known by its place.
        let Some(system) = System::of_path(from).filter(|s| !s.is_for_files()) else { return Poll::Ready(Ok(None)) };
        if !system.endings().iter().any(|e| !e.whole && flyback_emu::has_ending(from, e.name)) {
            return Poll::Ready(Ok(None));
        }
        let old = ready!(self.shelf.find(self.user, from))?;
        let new = ready!(self.shelf.find(self.user, to))?;
        Poll::Ready(Ok(Some(Moved::line(self.shelf.whose(&new, to), self.shelf.whose(&old, from), from))))
    }

    fn set_home(&mut self, disk: Option<&str>) -> Answer<()> {
        const NEW: &str = "/system/home.txt.new";
        ready!(self.shelf.system())?;
        let (user, was) = (self.user, self.flyback.homing.take());
        let (mark, mut step) = match was {
            Some((name, mark, step)) if disk == Some(&name) => (mark, step),
            _ => {
                let Some(name) = disk else {
                    // The disk keeps its mark: it can be taken again as it is.
                    let done = ready!(self.shelf.at(user, places::HOME, |t, p| t.remove(p)));
                    self.shelf.changed(places::HOME);
                    match done {
                        Ok(()) | Err(Fault::NotFound) => {}
                        Err(why) => return Poll::Ready(Err(why)),
                    }
                    println!("home: the card, with the next start");
                    self.flyback.restart = true;
                    return Poll::Ready(Ok(()));
                };
                if self.shelf.sticks.find(name).is_none_or(|i| self.shelf.sticks.mounts.borrow()[i].locked.is_some()) {
                    return Poll::Ready(Err(Fault::Other(format!("nothing can be written to /{USB}/{name}"))));
                }
                let mut data = [0; home::LONGEST];
                let there = match ready!(self.shelf.at(user, &format!("/{USB}/{name}{}", home::FILE), |t, p| t.read(p, 0, &mut data))) {
                    Ok(n) => Mark::read(&data[..n]),
                    Err(Fault::NotFound) => None,
                    Err(why) => return Poll::Ready(Err(why)),
                };
                let mut id = [0; 16];
                if there.is_none() && !crate::rng::fill(&mut id) {
                    return Poll::Pending;
                }
                let id = there.map_or(home::Id(u128::from_le_bytes(id) | 1), |m| m.id);
                (Mark { id, name: name.to_string() }, 0)
            }
        };
        let name = mark.name.clone();
        let on_disk = format!("/{USB}/{name}{}", home::FILE);
        let text = mark.text();
        // First the disk knows that it is one, then the card which one. In between nothing has changed.
        while step < 4 {
            let done = match step {
                0 => self.shelf.at(user, &on_disk, |t, p| t.write(p, 0, text.as_bytes())),
                1 => self.shelf.settled(user, &on_disk),
                2 => self.shelf.at(user, NEW, |t, p| t.write(p, 0, text.as_bytes())),
                _ => self.shelf.at(user, NEW, |t, p| t.replace(p, places::HOME)),
            };
            match done {
                Poll::Pending => {
                    self.flyback.homing = Some((name, mark, step));
                    return Poll::Pending;
                }
                Poll::Ready(done) => done?,
            }
            step += 1;
        }
        self.shelf.changed(places::HOME);
        println!("home: /{USB}/{name}, with the next start");
        self.flyback.restart = true;
        Poll::Ready(Ok(()))
    }

    fn fit(&mut self, disk: &str, name: &str) -> Answer<()> {
        if disk.contains('/') || name.contains('/') || self.shelf.sticks.find(disk).is_none() {
            return Poll::Ready(Err(Fault::NotFound));
        }
        let to = format!("/{USB}/{disk}/{name}");
        self.change(&format!("{to}.new"), |t, p| match t {
            At::Disk(t) => t.fit(p, &format!("/{name}")),
            At::Net(..) => Poll::Ready(Err(flyback_files::Error::Fault(Fault::ReadOnly))),
        })
    }

    fn beside(&self, name: &str) -> (Vec<String>, bool) {
        self.shelf.sticks.beside(name)
    }

    fn is_from_usb(&self) -> bool {
        seat::is_usb()
    }

    fn boot_order(&self) -> Option<u32> {
        let config = crate::mailbox::ask("bootloader_config").ok()?;
        let order = config.lines().filter_map(|l| l.trim().strip_prefix("BOOT_ORDER=")).next_back()?;
        u32::from_str_radix(order.trim().trim_start_matches("0x"), 16).ok()
    }

    fn growth(&mut self) -> Answer<Growth> {
        // It asks the card at once, which must not be in the middle of a state.
        if self.shelf.is_writing() {
            return Poll::Pending;
        }
        let plan = grow::plan().map_err(why_not)?;
        // Two tables, read and perhaps written and read again.
        Poll::Ready(Ok(Growth { now: plan.now, then: plan.then, fixed: plan.fixed * 512, last: plan.last.map(|why| format!("{why}")) }))
    }

    fn grow(&mut self) -> Answer<()> {
        if self.shelf.is_writing() {
            return Poll::Pending;
        }
        grow::ask().map_err(why_not)?;
        println!("grow: asked for, with the next start");
        self.flyback.restart = true;
        Poll::Ready(Ok(()))
    }

    fn restart(&mut self) -> Answer<()> {
        println!("restart by the shell");
        self.flyback.restart = true;
        Poll::Ready(Ok(()))
    }

    fn power_off(&mut self, anyway: bool) -> Answer<()> {
        self.flyback.off.ask(anyway).map_err(Fault::Other)
    }

    fn blank_disk(&self, path: &str, name: Option<&str>) -> Option<Vec<u8>> {
        let system = System::of_path(path).filter(|s| s.endings().iter().any(|e| e.disk && flyback_emu::has_ending(path, e.name)))?;
        flyback_emu::blank_disk(system, name)
    }

    fn start(&mut self, path: &str) -> Answer<()> {
        if let Some(answer) = self.started(path) {
            return answer;
        }
        match self.place(path) {
            Place::Card => {
                let entry = ready!(self.entry(path))?;
                if entry.kind == Kind::File && flyback_emu::has_ending(&entry.name, app::ENDING) {
                    self.play.start_file(&app_of_file(path).map_err(Fault::Other)?, None);
                    self.flyback.starting = Some(Starting { user: self.user, what: path.to_string(), asked: time::micros() });
                    return Poll::Pending;
                }
                match entry.kind {
                    Kind::Game if System::of_path(path).is_some_and(System::is_text) => return Poll::Ready(Err(Fault::Other("a text adventure is played in the shell: run and its name".to_string()))),
                    Kind::Game => self.play.start_file(path, None),
                    Kind::Folder => return Poll::Ready(Err(Fault::IsAFolder)),
                    _ => return Poll::Ready(Err(Fault::NoGuest)),
                }
            }
            Place::App(_) => self.play.start_file(path, None),
            Place::State(whose, name) => {
                let state = ready!(self.state(whose, name))?;
                if let Some(id) = whose.id.filter(|_| self.play.sum() != Some(whose.game)) {
                    self.play.bring(id, Some(state.slot));
                } else if self.play.sum().is_some() {
                    if !ready!(self.play.go_back(state.slot)) {
                        return Poll::Ready(Err(Fault::Other("the state can't be read".to_string())));
                    }
                    self.play.go_on();
                    return Poll::Ready(Ok(()));
                } else {
                    let Some(last) = self.play.last().cloned() else { return Poll::Ready(Err(Fault::NoGuest)) };
                    self.play.start_file(&last.path, Some(state.slot));
                }
            }
            _ => return Poll::Ready(Err(Fault::NoGuest)),
        }
        self.flyback.starting = Some(Starting { user: self.user, what: path.to_string(), asked: time::micros() });
        Poll::Pending
    }

    fn start_with(&mut self, app: &str, words: &str) -> Answer<()> {
        let what = format!("{app} {words}");
        if let Some(answer) = self.started(&what) {
            return answer;
        }
        match self.place(app) {
            Place::App(system) if system.takes_words() && flyback_emu::are_words(words) => self.play.start_words(system, words),
            _ => return Poll::Ready(Err(Fault::NoGuest)),
        }
        self.flyback.starting = Some(Starting { user: self.user, what, asked: time::micros() });
        Poll::Pending
    }

    fn guest(&self) -> Option<Guest> {
        let (title, frozen, frame) = self.play.guest()?;
        Some(Guest { id: self.play.opened().next()?.id, title: title.to_string(), folder: format!("/{}", self.play.system()?.folder()), frozen, frame })
    }

    fn opened(&self) -> Vec<Open> {
        let names = self.names();
        let front = self.play.guest().is_some();
        let one = |(i, o): (usize, crate::play::Opened)| Open {
            id: o.id, title: o.title.to_string(), what: o.system.about().title, folder: format!("/{OPEN}/{}", names.get(i).map_or("", |n| &n.1)), front: front && i == 0, whole: o.whole,
        };
        self.play.opened().enumerate().map(one).collect()
    }

    fn bring(&mut self, id: u32) -> Answer<()> {
        let key = format!("open {id}");
        if let Some(answer) = self.started(&key) {
            return answer;
        }
        if !self.play.bring(id, None) {
            return Poll::Ready(Err(Fault::NoGuest));
        }
        self.flyback.starting = Some(Starting { user: self.user, what: key, asked: time::micros() });
        Poll::Pending
    }

    fn save(&mut self, id: u32, place: u8) -> Answer<()> {
        self.play.save_of(id, place, self.shelf)
    }

    fn close(&mut self, id: u32) -> Result<(), Fault> {
        self.play.close(id).then_some(()).ok_or(Fault::NoGuest)
    }

    fn kill(&mut self, id: u32) -> Answer<()> {
        if self.flyback.tools.kill(id) {
            return Poll::Ready(Ok(()));
        }
        self.play.kill(id).map(|there| there.then_some(()).ok_or(Fault::NoGuest))
    }

    fn crash(&mut self) -> Option<String> {
        self.play.take_crash()
    }

    fn overlay(&self) -> bool {
        self.menu.overlay
    }

    fn guest_picture(&self) -> Option<Arc<Picture>> {
        self.play.shown()
    }

    fn is_changing(&self) -> bool {
        self.play.is_changing()
    }

    fn go_on(&mut self) -> Result<(), Fault> {
        self.play.go_on().then_some(()).ok_or(Fault::NoGuest)
    }

    fn freeze(&mut self) -> Result<(), Fault> {
        self.play.guest().ok_or(Fault::NoGuest)?;
        self.play.freeze();
        // Whoever types that wants it quiet.
        self.play.hush();
        Ok(())
    }

    fn disks(&self) -> Option<Disks> {
        self.play.drives().map(|d| Disks { count: d.disks, drives: d.inside[..d.count].to_vec() })
    }

    fn insert_disk(&mut self, drive: usize, disk: Option<usize>) -> Result<(), Fault> {
        self.play.insert(drive, disk).then_some(()).ok_or(Fault::NotFound)
    }

    fn options(&self) -> Vec<Choice> {
        let all = flyback_emu::DRIVE_SOUNDS[self.menu.settings.drive_sound];
        let for_all = self.play.for_all();
        let means = |c: &flyback_emu::Choice| if *c == flyback_emu::DRIVE_SOUND { Some(all) } else {
            let which = flyback_emu::FOR_ALL.iter().position(|f| f.name == c.name)?;
            for_all[which].map(|i| c.values[1 + i])
        };
        self.play.options().map(|(c, now)| Choice { name: c.name, values: c.values, now, at_once: c.at_once(), means: means(c) }).collect()
    }

    fn set_option(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        let i = self.play.options().position(|(c, _)| c.name == name);
        i.is_some_and(|i| self.play.set_option(i, value)).then_some(()).ok_or(Fault::NotFound)
    }

    fn for_all(&self) -> Vec<Choice> {
        let all = flyback_emu::FOR_ALL.iter().zip(self.play.for_all());
        // Without the word for "as in all games": that is what is set here.
        all.filter_map(|(c, now)| Some(Choice { name: c.name, values: &c.values[1..], now: now?, at_once: true, means: None })).collect()
    }

    fn set_for_all(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        let which = flyback_emu::FOR_ALL.iter().position(|c| c.name == name).filter(|i| self.play.for_all()[*i].is_some()).ok_or(Fault::NotFound)?;
        self.play.set_for_all(which, value);
        Ok(())
    }

    fn machines(&self) -> (Vec<&'static str>, Option<usize>) {
        let Some(system) = self.play.system() else { return (Vec::new(), None) };
        let now: Vec<usize> = self.play.options().map(|(_, now)| now).collect();
        let all = system.machines();
        (all.iter().map(|m| m.name).collect(), all.iter().position(|m| m.places(system.options().iter()).all(|(i, value)| now.get(i) == Some(&value))))
    }

    fn set_machine(&mut self, machine: usize) {
        self.play.set_machine(machine);
    }

    fn pad(&self, all: bool) -> Option<Pad> {
        let (system, layout) = (self.play.system()?, self.play.layout()?);
        let mut lines = String::new();
        let now = Layer(core::array::from_fn(|button| Some(layout.get(system, all, button))));
        now.write(system, &mut lines).ok()?;
        Some(Pad { lines, does: system.about().functions.iter().map(|f| f.name).collect() })
    }

    fn set_pad(&mut self, all: bool, line: &str) -> Result<(), Fault> {
        let system = self.play.system().ok_or(Fault::NoGuest)?;
        if line.is_empty() {
            self.play.reset_buttons(all);
            return Ok(());
        }
        let mut one = Layer::default();
        let button = one.read(system, line).then(|| one.0.iter().position(Option::is_some)).flatten().ok_or(Fault::NotFound)?;
        self.play.set_button(all, button, one.0[button].unwrap_or_default());
        Ok(())
    }

    fn reset(&mut self, new_disk: bool) -> Result<(), Fault> {
        self.play.guest().ok_or(Fault::NoGuest)?;
        self.play.reset(new_disk);
        Ok(())
    }

    fn door(&mut self) -> &mut Door {
        &mut self.flyback.door
    }

    fn net(&mut self) -> &mut dyn Net {
        &mut self.flyback.lines
    }

    fn intro(&mut self) {
        self.flyback.intro = Some(Saver::Intro);
    }

    fn saver(&mut self, name: &'static str) {
        self.flyback.intro = Saver::from_name(name);
    }

    fn menus(&self) -> Menus {
        let app = |s: &System| App { folder: s.folder(), title: s.about().title, for_files: s.is_for_files() };
        let mut menus = Menus { apps: System::every().filter(|s| (s.about().app || s.about().alone) && self.shelf.has_app(*s)).map(|s| app(&s)).collect(), ..Menus::default() };
        if let Some(system) = self.play.system() {
            let is_app = system.about().app;
            menus.app = is_app.then(|| app(&system));
            // Nobody goes back in a song or a picture by its state: it is chosen again.
            menus.states = !system.is_for_files();
            menus.players = !system.has_ports();
            // Both press the same keys of a PC, and a Macintosh has none.
            menus.port = (!is_app && !matches!(system, System::Pc | System::Mac)).then(|| 1 + (self.play.swapped() == menus.players) as u8);
            (menus.disks, menus.options, menus.machines) = (self.play.drives().is_some(), self.play.options().next().is_some(), !system.machines().is_empty());
            menus.buttons = self.play.layout().is_some();
            menus.hurry = self.play.hurries();
        }
        menus
    }

    fn playing(&self) -> Option<Playing> {
        self.play.playing()
    }

    fn strain(&self) -> Option<&'static str> {
        self.flyback.strain
    }

    fn wish(&mut self, wish: Wish) {
        match wish {
            // The menu that is still open shows it at once.
            Wish::SwapPorts => self.play.swap_ports(),
            Wish::Pause => self.play.pause_song(),
            _ => self.flyback.wishes.push(wish),
        }
    }

    fn receive(&mut self, on: bool) {
        self.flyback.receive(on);
    }

    fn receiving(&self) -> Option<String> {
        self.flyback.receiving.then(|| self.flyback.reception.clone())
    }

    fn end(&mut self) -> Result<(), Fault> {
        self.play.guest().ok_or(Fault::NoGuest)?;
        self.play.end();
        Ok(())
    }

    fn last_game(&self) -> Option<(String, String)> {
        self.play.last().map(|l| (l.title.clone(), l.path.clone()))
    }

    fn setting(&self, name: &str) -> Option<Setting> {
        // For a display that isn't there now autoexec.sh may say it, too: the same card may be used with one.
        let setting = self.menu.settings.setting(name, self.outputs().1 || self.menu.is_by_file())?;
        let value = match name {
            "volume" if self.menu.muted => 0,
            // Off in a kernel for tests, until somebody sets it.
            "baud" => self.flyback.baud(&self.menu.settings) as i32,
            _ => setting.value,
        };
        Some(Setting { value, ..setting })
    }

    fn set(&mut self, name: &str, value: i32) -> Result<(), Fault> {
        let Setting { min, max, .. } = self.setting(name).ok_or(Fault::NotFound)?;
        if !(min..=max).contains(&value) {
            return Err(Fault::Other(format!("{name} takes a number from {min} to {max}")));
        }
        let knob = Knob::of(name).ok_or(Fault::NotFound)?;
        self.flyback.tested &= name != "baud";
        self.menu.change(time::micros(), |s| (knob.set)(s, value));
        if name == "volume" {
            self.menu.muted = false;
            self.audio.set_volume(value as u8);
        }
        if name.starts_with("tick") && !self.menu.is_by_file() {
            // So one hears what one has set.
            self.audio.desk.manner = self.menu.settings.manner;
            self.audio.desk.try_terminal();
        }
        Ok(())
    }

    fn sound(&mut self, event: Event, trial: bool) {
        if trial { self.audio.desk.try_out(event) } else { audio::tell(event) }
    }

    fn play(&mut self, voice: Box<dyn Voice>) -> bool {
        if self.menu.muted || self.menu.settings.volume == 0 {
            return false;
        }
        self.audio.desk.play(voice);
        true
    }

    fn settings(&self) -> &'static [&'static str] {
        &KNOB_NAMES
    }

    fn changed(&self) -> Vec<String> {
        self.menu.settings.lines(self.outputs().1)
    }

    fn start_mode(&self) -> Option<&'static str> {
        self.menu.settings.start
    }

    fn set_start_mode(&mut self, name: Option<&str>) -> Result<(), Fault> {
        self.menu.start_with(name, time::micros()).then_some(()).ok_or(Fault::NotFound)
    }

    fn board(&self) -> Board {
        let output = self.output.map(|o| o.fixed().map_or(OUTPUTS[0], Output::name));
        Board { output, clock: self.clock.map(|c| CLOCKS[c.fast as usize]) }
    }

    fn tone(&mut self, name: &'static str) {
        if let Some(tone) = Tone::from_name(name) {
            self.audio.try_tone(tone);
        }
    }

    fn modes(&self) -> (Vec<(&'static str, u32)>, Option<usize>) {
        let all = self.menu.list_modes(self.outputs().0);
        let now = all.iter().position(|(_, m)| Some(*m) == self.flyback.mode);
        (all.into_iter().map(|(name, m)| (name, (100_000_000_000 / m.period_ns().max(1)) as u32)).collect(), now)
    }

    fn geometry(&self, mode: Option<&str>, pc: bool) -> Option<Geometry> {
        let (mode, is_on) = self.mode_of(mode)?;
        Some(self.menu.settings.geometry(mode, is_on, pc))
    }

    fn set_geometry(&mut self, mode: Option<&str>, pc: bool, values: &[i16]) -> Result<Vec<i16>, Fault> {
        let ((mode, is_on), now) = (self.mode_of(mode).ok_or(Fault::NotFound)?, time::micros());
        if pc {
            let values = values.try_into().map_err(|_| Fault::NotFound)?;
            return self.menu.set_shape(mode, values, now).map(|v| v.to_vec()).map_err(Fault::Other);
        }
        let values = values.try_into().map_err(|_| Fault::NotFound)?;
        let before = self.menu.settings.place(mode);
        let is = self.menu.set_place(mode, is_on, values, now).map_err(Fault::Other)?;
        if self.menu.settings.place(mode) != before {
            self.flyback.wishes.push(Wish::Place);
        }
        Ok(is.to_vec())
    }

    fn shows_pc(&self) -> bool {
        self.flyback.shows_pc
    }

    fn outputs(&self) -> (bool, bool) {
        let has = |output| self.output.is_none_or(|o| o.output == output);
        (has(Output::Crt), has(Output::Hdmi))
    }

    fn memory(&self) -> Vec<(&'static str, u64, u64)> {
        let (used, free) = (heap::kernel_used(), heap::kernel_free());
        let (open, room) = (self.play.opened().filter(|o| o.whole).count(), heap::for_games());
        let tools = tools::memory();
        [("Mem", used, used + free), ("Games", (open * heap::SIZE).min(room), room), ("Tools", tools.0, tools.1)].map(|(name, used, all)| (name, used as u64, all as u64)).into()
    }

    fn helper(&mut self, name: &str) -> Answer<Option<String>> {
        self.shelf.app(name).map_ok(|file| file.map(|f| f.path))
    }

    fn is_ours(&mut self, name: &str, sum: &[u8; 32]) -> Answer<bool> {
        self.shelf.is_ours(name, sum).map(Ok)
    }

    fn start_tool(&mut self, file: &Arc<Vec<u8>>, begin: &Begin) -> Answer<u32> {
        self.flyback.tools.start(file, begin)
    }

    fn look_at_tool(&mut self, id: u32) -> Option<flyback_home::Look> {
        self.flyback.tools.look(id)
    }

    fn tell_tool(&mut self, id: u32, reply: Reply) {
        self.flyback.tools.reply(id, reply);
    }

    fn resize_tool(&mut self, id: u32, size: (u16, u16)) {
        self.flyback.tools.resize(id, size);
    }

    fn end_tool(&mut self, id: u32) {
        self.flyback.tools.end(id);
    }

    fn tasks(&self) -> Vec<Task> {
        let game = |o: crate::play::Opened| {
            let (spent, share) = o.room.map_or((None, 0), |room| { let (us, share) = spent::of_room(room); (Some(us), share) });
            Task { id: Some(o.id), name: o.title.to_string(), state: o.state, memory: o.room.map(|room| heap::guest_used(room) as u64), spent, share }
        };
        let part = |(part, name): (Part, &str)| {
            let (us, share) = spent::of_part(part);
            let is_on = part != Part::Bluetooth || self.menu.settings.bluetooth;
            let memory = (part == Part::Kernel).then(|| heap::kernel_used() as u64);
            Task { id: None, name: name.to_string(), state: if is_on { "on" } else { "off" }, memory, spent: Some(us), share }
        };
        self.play.opened().map(game).chain(self.flyback.tools.tasks()).chain(spent::PARTS.map(part)).collect()
    }

    fn now(&self) -> u64 {
        date::now()
    }

    fn zone(&self) -> Zone {
        self.menu.settings.zone
    }

    fn set_zone(&mut self, zone: Zone) {
        self.menu.change(time::micros(), |s| s.zone = zone);
    }
}

/// The longest turn of the main loop since somebody asked, and of that the network, the menu with the game, the shell, and USB. In microseconds.
#[cfg(feature = "test-keys")]
pub static PARTS: [core::sync::atomic::AtomicU64; 6] = [const { core::sync::atomic::AtomicU64::new(0) }; 6];

/// Since somebody asked: the longest part of a turn, whichever it was, and the longest sleep between two turns. In microseconds.
#[cfg(feature = "test-keys")]
pub static LONGEST: Longest = Longest(core::cell::Cell::new((0, "")), core::cell::Cell::new(0));

#[cfg(feature = "test-keys")]
pub struct Longest(core::cell::Cell<(u64, &'static str)>, core::cell::Cell<u64>);
// SAFETY: only for core 0, which has no interrupts.
#[cfg(feature = "test-keys")]
unsafe impl Sync for Longest {}

/// What a turn of the main loop spends its time with: the part that took longest. A game's pictures leave little time for a long one.
#[derive(Default)]
pub struct Parts {
    meter: Meter,
    #[cfg(feature = "test-keys")]
    now: (u64, u64),
    #[cfg(feature = "test-keys")]
    longest: (u64, &'static str),
}

impl Parts {
    /// Begins a turn, and tells about the one before if it was a long one.
    pub fn turn(&mut self) {
        self.done(Part::Kernel, "the rest");
        self.meter.turn();
        #[cfg(feature = "test-keys")]
        let before = time::micros();
        if rest::rest() {
            self.meter.skip();
        }
        #[cfg(feature = "test-keys")]
        {
            const LONG_US: u64 = 1500;
            LONGEST.1.set(LONGEST.1.get().max(time::micros() - before));
            let (all, (us, name)) = (self.now.1 - self.now.0, core::mem::take(&mut self.longest));
            // In QEMU they are all long.
            if self.now.0 > 0 && all > LONG_US && !cfg!(feature = "qemu-card") {
                println!("turn: {all} us, {us} of them for {name}");
            }
            self.now = (time::micros(), time::micros());
        }
    }

    /// Everything since the last call was this.
    pub fn done(&mut self, part: Part, _name: &'static str) {
        self.meter.done(part);
        #[cfg(feature = "test-keys")]
        {
            let now = time::micros();
            let this = (now - core::mem::replace(&mut self.now.1, now), _name);
            self.longest = self.longest.max(this);
            LONGEST.0.set(LONGEST.0.get().max(this));
        }
    }
}

/// A test wants both outputs from now on: with an adapter that takes the picture from the TV set.
#[cfg(feature = "test-keys")]
pub static BOTH: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// For the probe whose pictures have one colour each: whether a test looks at them, how many were drawn since then, and how many of them had two.
#[cfg(feature = "test-keys")]
pub static COLOURS: [core::sync::atomic::AtomicU32; 3] = [const { core::sync::atomic::AtomicU32::new(0) }; 3];

/// A mode that a test wants, whatever is on the screen: only one of the output there is.
#[cfg(feature = "test-keys")]
pub static MODE: AskedMode = AskedMode(core::cell::Cell::new(None));

#[cfg(feature = "test-keys")]
pub struct AskedMode(pub core::cell::Cell<Option<flyback_proto::Mode>>);
// SAFETY: only for core 0, which has no interrupts.
#[cfg(feature = "test-keys")]
unsafe impl Sync for AskedMode {}

/// Takes a line from the network and logs what the world answers, for scripts/qemu-test.py: `list /`, `write /a.txt 0 text`.
#[cfg(feature = "test-keys")]
#[derive(Default)]
pub struct Test {
    line: Option<String>,
    longest: u64,
    turns: u32,
    bench: crate::measure::Bench,
    /// How much of a file is copied, and what is read of the rest.
    copied: (u64, Vec<u8>),
    fetched: Option<Fetch>,
    /// The same, beside all other questions.
    load: Option<Fetch>,
}

/// Some lines at once that ask a server for a page each.
#[cfg(feature = "test-keys")]
struct Fetch {
    /// The line, whether the question is out, what came with its sum, and how it ended.
    lines: Vec<(flyback_home::LineId, bool, usize, u32, Option<String>)>,
    page: String,
    /// So often each line begins anew, and who opens it.
    again: usize,
    /// Lines that came to their end.
    over: usize,
    way: flyback_home::Way,
    begin: u64,
    open: u64,
}

#[cfg(feature = "test-keys")]
impl Fetch {
    fn new(net: &mut dyn Net, to: &str, host: &str, page: &str, lines: usize, again: usize) -> Result<Self, Fault> {
        use flyback_home::Way;
        let to = to.parse().map_err(|_| Fault::BadName)?;
        let way = if host.is_empty() { Way::Tcp(to) } else { Way::Tls { to, host: host.to_string() } };
        let mut new = Self { lines: Vec::new(), page: page.to_string(), again: again * lines, over: 0, way, begin: time::micros(), open: 0 };
        for _ in 0..lines {
            new.lines.push((net.open(Self::way(&new.way, new.lines.len()))?, false, 0, 0, None));
        }
        Ok(new)
    }

    /// A `#` in the name becomes one of 100 numbers: then the helper has forgotten the server when it comes again, and nothing is taken from the greeting before.
    fn way(way: &flyback_home::Way, n: usize) -> flyback_home::Way {
        use flyback_home::Way;
        match way {
            Way::Tls { to, host } => Way::Tls { to: *to, host: host.replace('#', &(n % 100).to_string()) },
            way => way.clone(),
        }
    }

    fn end(&self, net: &mut dyn Net) {
        self.lines.iter().filter(|l| l.4.is_none()).for_each(|l| net.close(l.0));
    }

    fn poll(&mut self, net: &mut dyn Net) -> Poll<String> {
        use flyback_home::{News, Stage};
        for (line, said, bytes, sum, end) in self.lines.iter_mut().filter(|l| l.4.is_none()) {
            // As much as an app gets in a turn.
            if let Some(News::Bytes(data, _)) = net.news(*line) {
                *bytes += data.len();
                *sum = data.iter().fold(*sum, |sum, b| sum.rotate_left(5) ^ *b as u32);
                continue;
            }
            match net.stage(*line) {
                Stage::Opening => {}
                Stage::Open(_) if !*said => {
                    self.open = self.open.max(time::micros() - self.begin);
                    net.send(*line, format!("GET /{} HTTP/1.0\r\n\r\n", self.page).as_bytes());
                    *said = true;
                }
                Stage::Ended(_) => *end = Some("ended".to_string()),
                Stage::Failed(why) => *end = Some(why.to_string()),
                _ => {}
            }
            if end.is_some() {
                net.close(*line);
                self.over += 1;
                if self.again > 0 && end.as_deref() == Some("ended") && let Ok(new) = net.open(Self::way(&self.way, self.over)) {
                    self.again -= 1;
                    (*line, *said, *end) = (new, false, None);
                }
            }
        }
        if self.lines.iter().any(|l| l.4.is_none()) {
            return Poll::Pending;
        }
        let each: Vec<_> = self.lines.iter().map(|(_, _, bytes, sum, end)| format!("{} {bytes} {sum:08x}", end.as_deref().unwrap_or(""))).collect();
        Poll::Ready(format!("{}; open after {} us, all after {} us", each.join(", "), self.open, time::micros() - self.begin))
    }
}

#[cfg(feature = "test-keys")]
impl Test {
    /// Call in every turn of the main loop.
    pub fn poll(&mut self, new: Option<String>, w: &mut Turn) {
        use crate::println;
        if let Some(line) = new {
            crate::card::LATE.store(0, core::sync::atomic::Ordering::Relaxed);
            // A packet may come twice.
            (self.line, self.longest, self.turns) = (Some(line), 0, 0);
            self.bench = Default::default();
            self.copied = Default::default();
            if let Some(old) = self.fetched.take() {
                old.end(w.net());
            }
        }
        if let Some(load) = &mut self.load {
            _ = load.poll(w.net());
        }
        let Some(line) = &self.line else { return };
        let begin = time::micros();
        // Names have blanks: arguments are divided by bars.
        let mut parts = line.split('|');
        let (verb, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let (a, b) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let from = a.parse().unwrap_or(0);
        let small = |r: Result<(), Fault>| r.map(|()| "done".to_string());
        let answer = match verb {
            "list" => w.list(path).map_ok(|l| l.iter().map(|e| format!("{}:{:?}:{}", e.name, e.kind, e.size)).collect::<Vec<_>>().join(" | ")),
            // Without the time that a long line in the log takes.
            "count" => w.list(path).map_ok(|l| l.len().to_string()),
            "remarks" => w.remarks(path).map_ok(|all| all.join(" | ")),
            "entry" => w.entry(path).map_ok(|e| format!("{e:?}")),
            "read" => {
                let mut data = [0; 64];
                w.read(path, from, &mut data).map_ok(|n| format!("{n} {:?}", String::from_utf8_lossy(&data[..n])))
            }
            // As numbers: letters say nothing about most of them.
            "peek" => {
                let mut data = [0; 32];
                w.read(path, from, &mut data).map_ok(|n| data[..n].iter().map(|b| format!("{b:02x}")).collect::<String>())
            }
            // So many times the text.
            "write" => w.write(path, from, b.repeat(parts.next().and_then(|n| n.parse().ok()).unwrap_or(1)).as_bytes()).map(small),
            "copy" => {
                let (at, piece) = &mut self.copied;
                if piece.is_empty() {
                    piece.resize(MOST, 0);
                    match w.read(path, *at, piece) {
                        Poll::Ready(Ok(n)) => piece.truncate(n),
                        Poll::Ready(Err(why)) => {
                            println!("WORLD {verb}: {path}: {why}");
                            self.line = None;
                            return;
                        }
                        Poll::Pending => {
                            piece.clear();
                            return;
                        }
                    }
                }
                match piece.len() {
                    0 => Poll::Ready(Ok("done".to_string())),
                    n => match w.write(a, *at, piece) {
                        Poll::Ready(Ok(())) => {
                            (*at, *piece) = (*at + n as u64, Vec::new());
                            Poll::Pending
                        }
                        Poll::Ready(Err(why)) => Poll::Ready(Err(why)),
                        Poll::Pending => Poll::Pending,
                    },
                }
            }
            "folder" => w.make_folder(path).map(small),
            "remove" => w.remove(path).map(small),
            "rename" => w.rename(path, a).map(small),
            "replace" => w.replace(path, a).map(small),
            "patch" => w.patch(path, from, parts.next().unwrap_or("").as_bytes()).map(small),
            #[cfg(feature = "usb-sim")]
            "plug" => Poll::Ready(crate::usb_sim::plug(w.shelf.sticks, path.parse().unwrap_or(9), from).map(|()| "done".to_string()).ok_or(Fault::NotFound)),
            #[cfg(feature = "usb-sim")]
            "pull" => Poll::Ready(crate::usb_sim::pull(w.shelf.sticks, path.parse().unwrap_or(9)).ok_or(Fault::NotFound)),
            "settle" => w.settle(path).map(small),
            "eject" => w.eject(path).map_ok(|names| names.join(", ")),
            "may format" => Poll::Ready(w.may_format(path.parse().unwrap_or(0), &Format { divide: Divide::Fat32, label: "NEW".into() })),
            "volumes" => Poll::Ready(Ok(w.volumes().iter().map(|v| format!("{} {} {} {}", v.name, v.kind, v.bytes, v.why)).collect::<Vec<_>>().join(" | "))),
            "games" => {
                let l = w.shelf.library();
                Poll::Ready(Ok((0..l.len()).filter_map(|i| l.get(i)).map(|g| format!("{} in {}", g.title, g.folder)).collect::<Vec<_>>().join(" | ")))
            }
            // What a scan of so many seconds finds, by kinds.
            "radio" => crate::bluetooth::look(&w.flyback.radio, path.parse().unwrap_or(10)).map(Ok),
            // Commands and blocks for reading, commands and blocks for writing, since the start.
            "counts" => Poll::Ready(Ok(format!("{:?}", crate::sd::COUNTS.each_ref().map(|n| n.load(core::sync::atomic::Ordering::Relaxed))))),
            // The next so many starts of the card go wrong, and it has to be started now.
            "refuse" => {
                crate::sd::REFUSE.store(path.parse().unwrap_or(0), core::sync::atomic::Ordering::Relaxed);
                Poll::Ready(Ok(format!("{:?}", crate::sd::Card::new().map(|_| ()))))
            }
            // `firmware|COMMAND`, those of vcgencmd.
            #[cfg(feature = "probe")]
            "firmware" => Poll::Ready(crate::mailbox::ask(path).map_err(|e| Fault::Other(format!("{e:?}")))),
            "a keyboard" => {
                crate::osd::MADE_UP.store(true, core::sync::atomic::Ordering::Relaxed);
                Poll::Ready(Ok("done".to_string()))
            }
            "one gigabyte" => {
                crate::post::shrink();
                Poll::Ready(Ok("done".to_string()))
            }
            // The longest turns, and how often the sound had nothing to play: that of the system, and that of the game.
            "turns" => {
                let [all, net, game, shell, usb, radio] = PARTS.each_ref().map(|n| n.swap(0, core::sync::atomic::Ordering::Relaxed));
                let ((part, name), sleep) = (LONGEST.0.take(), LONGEST.1.take());
                Poll::Ready(Ok(format!("{all} us, net {net}, game {game}, shell {shell}, usb {usb}, radio {radio}, sound away {}, gaps {}, sleep {sleep}, {part} for {name}", w.audio.away(), w.audio.gaps())))
            }
            // What the overlay tells, in thousandths of a picture a second.
            "overlay" => {
                let (m, tell) = (&w.menu.meter, |n: Option<u32>| n.map_or("-".to_string(), |n| n.to_string()));
                Poll::Ready(Ok(format!("{}, vsyncs {}, made {}, fresh {}, load {:?}, trouble {:?}, look {}", if w.menu.overlay { "on" } else { "off" }, tell(m.vsyncs()), tell(m.made()), tell(m.fresh()), m.load(), m.trouble(), m.number)))
            }
            // `rest|0`: core 0 never sleeps, `rest|11`: as always (rest.rs). Without a number nothing changes. How long it has slept.
            "rest" => {
                if let Ok(bit) = path.parse() {
                    rest::set(bit);
                }
                Poll::Ready(Ok(format!("{} of {} us", rest::asleep(), time::micros())))
            }
            "memory" => Poll::Ready(Ok(format!("{} KB", heap::kernel_used() >> 10))),
            "output" => {
                if path == "both" {
                    BOTH.store(true, core::sync::atomic::Ordering::Relaxed);
                }
                Poll::Ready(Ok(w.output.map_or("both".to_string(), |o| o.to_string())))
            }
            "mode" => Poll::Ready(flyback_proto::Mode::from_name(path).ok_or(Fault::NotFound).map(|mode| {
                MODE.0.set(Some(mode));
                "asked".to_string()
            })),
            "colours" => {
                let [_, drawn, mixed] = COLOURS.each_ref().map(|n| n.swap(0, core::sync::atomic::Ordering::Relaxed));
                COLOURS[0].store((path == "on") as u32, core::sync::atomic::Ordering::Relaxed);
                Poll::Ready(Ok(format!("{drawn} drawn, {mixed} mixed")))
            }
            // `card|` what it is; `card|START|BLOCKS|COMMANDS`, behind it `far` or `self`, see `Card::measure`.
            "card" => Poll::Ready(crate::sd::Card::started().and_then(|card| if path.is_empty() { Ok(card.about()) } else {
                let (each, count) = (from as usize, b.parse().unwrap_or(1));
                let (us, sum) = card.measure(path.parse().unwrap_or(0), each, count, parts.next().unwrap_or(""))?;
                Ok(format!("{us} us, {} KB/s, {} us each, sum {sum:016x}", each as u64 * count as u64 * 512_000 / us.max(1), us / count.max(1) as u64))
            }).map_err(|e| Fault::Other(format!("{e}")))),
            "room" => w.room(path).map_ok(|r| format!("{r:?}")),
            "start" => w.start(path).map(small),
            "guest" => Poll::Ready(Ok(format!("{:?} {:?}", w.guest(), w.guest_picture().map(|p| (p.width, p.height))))),
            "playing" => Poll::Ready(Ok(format!("{:?}", w.playing()))),
            "pause" => {
                w.wish(Wish::Pause);
                Poll::Ready(Ok("done".to_string()))
            }
            // What a TV set has got since the last time, see `play::lace::Seen`.
            "hdmi" => Poll::Ready(Ok(w.audio.hdmi.tell())),
            "fields" => Poll::Ready(Ok(w.play.seen.take())),
            "tasks" => Poll::Ready(Ok(format!("{:?}", w.tasks()))),
            "kill" => w.kill(from as u32).map(small),
            "crash" => Poll::Ready(Ok(format!("{:?}", w.crash()))),
            "freeze" => Poll::Ready(small(w.freeze())),
            // As after a minute of playing.
            "keep" => w.play.keep_now(path).map_or(Poll::Pending, |k| Poll::Ready(Ok(k.to_string()))),
            "disks" => Poll::Ready(Ok(format!("{:?}", w.disks()))),
            // `insert|DISK|DRIVE`, a disk that is no number takes it out.
            "insert" => Poll::Ready(small(w.insert_disk(from as usize, path.parse().ok()))),
            "options" => Poll::Ready(Ok(w.options().iter().map(|o| format!("{} {}", o.name, o.said(o.now))).collect::<Vec<_>>().join(" | "))),
            "option" => Poll::Ready(small(w.set_option(path, from as usize))),
            "reset" => Poll::Ready(small(w.reset(false))),
            "go on" => Poll::Ready(small(w.go_on())),
            "end" => Poll::Ready(small(w.end())),
            "off" => w.power_off(false).map(small),
            "last" => w.last_game().map_or(Poll::Pending, |l| Poll::Ready(Ok(format!("{l:?}")))),
            "set" => Poll::Ready(small(w.set(path, from as i32))),
            "setting" => Poll::Ready(Ok(format!("{:?} of {:?}", w.setting(path), w.settings()))),
            "login" => {
                w.door().wants_login = true;
                w.door().login.clone().map_or(Poll::Pending, |l| Poll::Ready(Ok(l)))
            }
            // All calls of apps go there, or where they should: `detour|10.0.2.2:80`, with a name behind it also those with TLS.
            "detour" => {
                w.play.calls.detour = path.parse().ok().map(|to| (to, Some(a.to_string()).filter(|a| !a.is_empty())));
                Poll::Ready(Ok(format!("{:?}", w.play.calls.detour)))
            }
            // A program at this address plays the device with floppy drives: `greaseweazle|10.0.2.2:80`.
            "greaseweazle" => {
                w.flyback.lines.made_up = path.parse().ok();
                Poll::Ready(Ok(format!("{:?}", w.flyback.lines.made_up)))
            }
            "now" => {
                crate::date::set(path.parse().unwrap_or(0));
                Poll::Ready(Ok(crate::date::now().to_string()))
            }
            // `load` and what follows is the same, but runs on beside other questions until `loaded|`.
            // `fetch|IP:PORT|NAME|PAGE|LINES|AGAIN`; without a name there is no TLS.
            "load" => {
                let [lines, again] = [1, 0].map(|usual| parts.next().and_then(|n| n.parse().ok()).unwrap_or(usual));
                Poll::Ready(Fetch::new(w.net(), path, a, b, lines, again).map(|new| {
                    self.load = Some(new);
                    "begun".to_string()
                }))
            }
            // How far it is; it ends.
            "loaded" => Poll::Ready(self.load.take().ok_or(Fault::NotFound).map(|load| {
                load.end(w.net());
                let bytes: usize = load.lines.iter().map(|l| l.2).sum();
                let over = load.lines.iter().filter_map(|l| l.4.clone()).collect::<Vec<_>>();
                format!("{bytes} bytes, {} lines over, {} us; {}", load.over, time::micros() - load.begin, over.join(", "))
            })),
            "fetch" => {
                let [lines, again] = [1, 0].map(|usual| parts.next().and_then(|n| n.parse().ok()).unwrap_or(usual));
                let fetch = match &mut self.fetched {
                    Some(fetch) => Ok(fetch),
                    empty => Fetch::new(w.net(), path, a, b, lines, again).map(|new| empty.insert(new)),
                };
                match fetch.map(|f| f.poll(w.net())) {
                    Ok(Poll::Pending) => Poll::Pending,
                    Ok(Poll::Ready(said)) => {
                        self.fetched = None;
                        Poll::Ready(Ok(said))
                    }
                    Err(why) => Poll::Ready(Err(why)),
                }
            }
            // All that was said, then what is asked now.
            "passes" => Poll::Ready(Ok({
                let passes = &w.door().passes;
                let asks = passes.asks.as_ref().map(|q| format!("{} {}{}", q.who.app, q.what.word(), if q.is_new { " anew" } else { "" }));
                format!("{}? {}", passes.text().replace('\n', ", "), asks.unwrap_or_default())
            })),
            "question" => Poll::Ready(Ok(w.flyback.question.clone().unwrap_or_else(|| "none".to_string()))),
            // "picture": it has drawn one.
            "opened" => Poll::Ready(Ok(w.opened().iter().map(|o| format!("{} {}{}{}{}", o.id, o.folder, if o.front { " front" } else { "" }, if o.whole { "" } else { " away" }, if w.play.picture_of(o.id).is_some() { " picture" } else { "" })).collect::<Vec<_>>().join(" | "))),
            "home" => Poll::Ready(Ok(format!("{:?}", World::home(w)))),
            "quiet" => if w.shelf.is_quiet() { Poll::Ready(Ok("yes".to_string())) } else { Poll::Pending },
            "bring" => w.bring(path.parse().unwrap_or(0)).map(small),
            "save" => w.save(path.parse().unwrap_or(0), from as u8).map(small),
            "shut" => Poll::Ready(small(w.close(path.parse().unwrap_or(0)))),
            "unhost" => {
                w.door().hosts.retain(|h| !h.name.trim_start_matches('[').starts_with(path));
                w.door().hosts_changed = true;
                Poll::Ready(Ok(format!("{} left", w.door().hosts.len())))
            }
            // `on`: something changes on the card before every piece that is loaded. The answer is how often it was until now.
            "restless" => Poll::Ready(Ok(crate::card::RESTLESS.swap((path == "on").into(), core::sync::atomic::Ordering::Relaxed).saturating_sub(1).to_string())),
            // Until something else is asked: this wants to know something in every turn, and turns that change a disk take so many ms more.
            "late" => {
                crate::card::LATE.store(from as u32, core::sync::atomic::Ordering::Relaxed);
                _ = w.entry(path);
                Poll::Pending
            }
            // The card's line has a fault, so many steps from now.
            "stumble" => {
                crate::sd::STUMBLE.store(path.parse().unwrap_or(1), core::sync::atomic::Ordering::Relaxed);
                Poll::Ready(Ok("done".to_string()))
            }
            "raw" | "drink" | "pour" | "hop" | "dab" => self.bench.poll(verb, path, from, b.parse().unwrap_or(1), w.shelf),
            _ => net(w.net(), verb, path, a, b),
        };
        (self.longest, self.turns) = (self.longest.max(time::micros() - begin), self.turns + 1);
        if let Poll::Ready(answer) = answer {
            println!("WORLD {line} = {answer:?}, {} turns, longest {} us", self.turns, self.longest);
            self.line = None;
        }
    }
}

/// `tcp|ADDRESS:PORT`, `listen|PORT`, `udp|`, `icmp|` give the number of a line, the others want it first.
#[cfg(feature = "test-keys")]
fn net(net: &mut dyn Net, verb: &str, first: &str, a: &str, b: &str) -> Answer<String> {
    use flyback_home::{LineId, News, Reply, Stage, Way};
    let line = LineId(first.parse().unwrap_or(0));
    let open = |net: &mut dyn Net, way| Poll::Ready(net.open(way).map(|l| l.0.to_string()));
    let bad = Poll::Ready(Err(Fault::BadName));
    match verb {
        "link" => Poll::Ready(Ok(format!("{:?}", net.link()))),
        "tcp" => first.parse().map_or(bad, |to| open(net, Way::Tcp(to))),
        "listen" => first.parse().map_or(bad, |port| open(net, Way::Listen(port))),
        "udp" => open(net, Way::Udp(None)),
        // `ssh|ADDRESS:PORT|USER|COMMAND`
        "ssh" => first.parse().map_or(bad, |to| {
            let command = Some(b.to_string()).filter(|b| !b.is_empty());
            open(net, Way::Ssh { to, host: "pc".into(), user: a.into(), command, term: "xterm-256color".into(), size: (80, 25) })
        }),
        "answer" => {
            net.answer(line, match a {
                "yes" => Reply::Yes,
                "no" => Reply::No,
                word => Reply::Word(word.into()),
            });
            Poll::Ready(Ok("done".into()))
        }
        "finish" => {
            net.finish(line);
            Poll::Ready(Ok("done".into()))
        }
        "icmp" => open(net, Way::Echo),
        // Once it is decided.
        "stage" => match net.stage(line) {
            Stage::Opening => Poll::Pending,
            stage => Poll::Ready(Ok(format!("{stage:?}"))),
        },
        "say" => Poll::Ready(Ok(net.send(line, a.as_bytes()).to_string())),
        "say to" => a.parse().map_or(bad, |to| net.send_to(line, to, b.as_bytes(), None).map_or(Poll::Pending, |_| Poll::Ready(Ok("done".into())))),
        "ping" => a.parse().map_or(bad, |to| net.echo(line, to, 7, 56, None).map_or(Poll::Pending, |at| Poll::Ready(Ok(format!("at {at}"))))),
        "news" => match net.news(line) {
            None => Poll::Pending,
            // The end of it: the log is slow.
            Some(News::Bytes(b, _)) => Poll::Ready(Ok(String::from_utf8_lossy(&b[b.len().saturating_sub(300)..]).into_owned())),
            Some(News::Packet { from, data, .. }) => Poll::Ready(Ok(format!("{from}: {}", String::from_utf8_lossy(&data)))),
            Some(other) => Poll::Ready(Ok(format!("{other:?}"))),
        },
        "close" => {
            net.close(line);
            Poll::Ready(Ok("done".into()))
        }
        _ => bad,
    }
}
