//! What the shell sees of this device: the card's files, the running game as a folder, settings.
//!
//! `Beam` stays, `Turn` borrows for one turn of the main loop what the answers need, and is the `World`.

use crate::{audio::Audio, card::{Shelf, User}, date, play::Play, println, time};
use alloc::{format, string::{String, ToString}, sync::Arc, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_emu::{Inside, System};
use luneo_beam_gpu::Effect;
use luneo_beam_home::{Answer, Door, Entry, Fault, Guest, Kind, Net, Picture, Setting, World};
use luneo_beam_menu::{Age, Menu};
use luneo_beam_net::Lines;
use luneo_beam_remote::{FOLDER, SECRETS};
use luneo_beam_saves::{BLOCK, HEAD, Head, Slot, THUMB, head, thumb};

/// Reading in the machine: more takes too long for one turn.
const MOST: usize = 16 << 10;
/// After this long the rest is left for the next turn.
const PIECE_US: u64 = 1000;
/// `letters`: 1 small, 2 large. `keyboard`: 1 German, 2 US.
const SETTINGS: [&str; 4] = ["volume", "letters", "keyboard", "effect"];

/// What stays from one turn to the next.
pub struct Beam {
    states: States,
    pub receiving: bool,
    /// How that goes, or would go.
    pub reception: String,
    /// The game or state that is being started.
    starting: Option<String>,
    pub door: Door,
    /// Connections of the shell to others.
    pub lines: Lines,
}

impl Default for Beam {
    fn default() -> Self {
        let taken = &[luneo_beam_proto::PORT, luneo_beam_remote::PORT, date::PORT];
        Self { states: States::default(), receiving: false, reception: String::new(), starting: None, door: Door::default(), lines: Lines::new(time::micros, taken) }
    }
}

impl Beam {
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
    picture: Option<Arc<Picture>>,
}

pub struct Turn<'a> {
    pub beam: &'a mut Beam,
    pub shelf: &'a mut Shelf,
    pub play: &'a mut Play,
    pub menu: &'a mut Menu,
    pub audio: &'a mut Audio,
    /// Who asks.
    pub user: User,
}

/// The folder with the keys belongs to the server: the shell may look, but let nobody in by writing there.
fn is_keys(path: &str) -> bool {
    path.split('/').map(|p| p.trim_end_matches(['.', ' '])).find(|p| !p.is_empty()).is_some_and(|p| p.eq_ignore_ascii_case(FOLDER.trim_matches('/')))
}

fn is_secret(path: &str) -> bool {
    let name = |path: &str| path.trim_end_matches(['/', '.', ' ']).rsplit('/').next().map(str::to_ascii_lowercase);
    is_keys(path) && SECRETS.iter().any(|s| name(s) == name(path))
}

enum Place<'a> {
    Card,
    /// In the guest's own folder.
    Guest(&'a str),
    States,
    State(&'a str),
}

fn is_game(name: &str) -> bool {
    System::of_file(name).is_some()
}

fn with_kind(mut entry: Entry) -> Entry {
    if entry.kind == Kind::File && is_game(&entry.name) {
        entry.kind = Kind::Game;
    }
    entry
}

fn folder(name: &str) -> Entry {
    Entry { name: name.to_string(), kind: Kind::Folder, size: 0, time: 0, picture: None }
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

    fn entry(&self, state: &State) -> Entry {
        let age = Age { now: date::now(), then: state.head.time };
        let name = format!("{}, {age}", state.key(self.newest()));
        Entry { name, kind: Kind::State, size: (state.head.blocks() * BLOCK) as u64, time: state.head.time, picture: state.picture.clone() }
    }

    fn find(&self, name: &str) -> Result<&State, Fault> {
        let key = name.split(',').next().unwrap_or("").trim();
        self.found.iter().find(|s| s.key(self.newest()).eq_ignore_ascii_case(key)).ok_or(Fault::NotFound)
    }
}

impl Turn<'_> {
    fn place<'p>(&mut self, path: &'p str) -> Place<'p> {
        // Whoever asks for something else doesn't wait for the start any more.
        if self.user == User::Shell {
            self.beam.starting = None;
        }
        let path = path.trim_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        if !self.system().is_some_and(|s| first.eq_ignore_ascii_case(s.folder())) {
            return Place::Card;
        }
        let (first, name) = rest.split_once('/').unwrap_or((rest, ""));
        match first.eq_ignore_ascii_case("states") {
            true if name.is_empty() => Place::States,
            true => Place::State(name),
            false => Place::Guest(rest),
        }
    }

    /// Whose folder there is: the running game's. Without one there are still the states of the last game.
    fn system(&self) -> Option<System> {
        self.play.system().or_else(|| System::of_path(&self.play.last()?.path))
    }

    /// Something in the machine. Without one there is nothing but the states.
    fn inside<T>(&mut self, ask: impl FnOnce(&mut dyn Inside) -> Answer<T>) -> Answer<T> {
        self.play.inside(ask)
    }

    /// Something that changes the card at `path`.
    fn change(&mut self, path: &str, ask: impl FnMut(&mut crate::card::Tree) -> luneo_beam_files::Answer<(), crate::sd::Error>) -> Answer<()> {
        if self.user != User::Remote && is_keys(path) {
            return Poll::Ready(Err(Fault::ReadOnly));
        }
        let done = self.shelf.tree(self.user, ask);
        if done.is_ready() {
            // Also after a fault: something may have changed before it.
            self.shelf.changed(path);
        }
        done
    }

    /// Reads the beginning of each state, if that hasn't been done yet.
    fn states(&mut self) -> Answer<()> {
        let game = self.play.sum().or_else(|| self.play.last().map(|l| l.game));
        let Some((system, game)) = self.system().zip(game) else { return Poll::Ready(Err(Fault::NoGuest)) };
        let (of, start) = ((game, self.shelf.states_number()), time::micros());
        let s = &mut self.beam.states;
        if s.of != Some(of) {
            *s = States { of: Some(of), data: vec![0; HEAD * BLOCK], ..States::default() };
        }
        while let Some(slot) = Slot::all().nth(s.next) {
            if time::micros() > start + PIECE_US {
                return Poll::Pending;
            }
            let path = path(system, slot, game);
            let n = match ready!(self.shelf.tree(self.user, |t| t.read(&path, s.got as u64, &mut s.data[s.got..]))) {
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
                let picture = thumb(&s.data).map(|t| Arc::new(Picture { width: THUMB.0, height: THUMB.1, pixels: t.to_vec() }));
                s.found.push(State { slot, head, picture });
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

    fn state(&mut self, name: &str) -> Answer<State> {
        self.states().map(|done| done.and_then(|()| self.beam.states.find(name).cloned()))
    }
}

impl World for Turn<'_> {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        Poll::Ready(match self.place(path) {
            Place::Card => {
                let list = ready!(self.shelf.tree(self.user, |t| t.list(path)));
                list.map(|list| {
                    let mut list: Vec<Entry> = list.into_iter().map(|f| with_kind(f.entry)).collect();
                    if path.trim_matches('/').is_empty()
                        && let Some(system) = self.system()
                    {
                        insert(&mut list, folder(system.folder()));
                    }
                    list
                })
            }
            Place::Guest("") => {
                let mut list = if self.play.sum().is_some() { ready!(self.inside(|i| i.list("")))? } else { Vec::new() };
                insert(&mut list, folder("states"));
                Ok(list)
            }
            Place::Guest(path) => ready!(self.inside(|i| i.list(path))),
            Place::States => ready!(self.states()).map(|()| {
                let states = &self.beam.states;
                states.found.iter().map(|s| states.entry(s)).collect()
            }),
            Place::State(name) => ready!(self.state(name)).and(Err(Fault::NotAFolder)),
        })
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        Poll::Ready(match self.place(path) {
            Place::Card => ready!(self.shelf.tree(self.user, |t| t.find(path))).map(|f| with_kind(f.entry)),
            Place::Guest("") => self.system().map(|s| folder(s.folder())).ok_or(Fault::NotFound),
            Place::Guest(path) => ready!(self.inside(|i| i.entry(path))),
            Place::States => Ok(folder("states")),
            Place::State(name) => ready!(self.state(name)).map(|s| self.beam.states.entry(&s)),
        })
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        match self.place(path) {
            Place::Card if self.user != User::Remote && is_secret(path) => Poll::Ready(Err(Fault::Other("nobody gets to read this key".to_string()))),
            Place::Card => self.shelf.tree(self.user, |t| t.read(path, from, buffer)),
            Place::Guest("") | Place::States => Poll::Ready(Err(Fault::IsAFolder)),
            Place::Guest(path) => {
                let n = buffer.len().min(MOST);
                self.inside(|i| i.read(path, from, &mut buffer[..n]))
            }
            Place::State(name) => {
                let state = ready!(self.state(name))?;
                // Behind it is room for a larger one.
                let left = (state.head.blocks() * BLOCK) as u64;
                let n = (buffer.len() as u64).min(left.saturating_sub(from)) as usize;
                let path = state.path(self.system().ok_or(Fault::NotFound)?);
                self.shelf.tree(self.user, |t| t.read(&path, from, &mut buffer[..n]))
            }
        }
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        match self.place(path) {
            Place::Card => self.change(path, |t| t.write(path, from, data)),
            Place::Guest("") | Place::States => Poll::Ready(Err(Fault::IsAFolder)),
            Place::Guest(path) => self.inside(|i| i.write(path, from, data)),
            Place::State(_) => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn make_folder(&mut self, path: &str) -> Answer<()> {
        match self.place(path) {
            Place::Card => self.change(path, |t| t.make_folder(path)),
            Place::Guest("") | Place::States => Poll::Ready(Err(Fault::Exists)),
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        match self.place(path) {
            Place::Card => self.change(path, |t| t.remove(path)),
            Place::Guest("") | Place::States => Poll::Ready(Err(Fault::ReadOnly)),
            Place::Guest(path) => self.inside(|i| i.remove(path)),
            Place::State(name) => {
                let state = ready!(self.state(name))?;
                let path = state.path(self.system().ok_or(Fault::NotFound)?);
                ready!(self.change(&path, |t| t.remove(&path)))?;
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
        match (self.place(from), self.place(to)) {
            (Place::Card, Place::Card) if self.user != User::Remote && is_keys(to) => Poll::Ready(Err(Fault::ReadOnly)),
            (Place::Card, Place::Card) => {
                ready!(self.change(from, |t| t.rename(from, to)))?;
                self.shelf.changed(to);
                Poll::Ready(Ok(()))
            }
            (Place::Guest(from), Place::Guest(to)) => self.inside(|i| i.rename(from, to)),
            (Place::State(_) | Place::States, Place::State(_) | Place::States) => Poll::Ready(Err(Fault::ReadOnly)),
            _ => Poll::Ready(Err(Fault::Other("only a copy can go there".to_string()))),
        }
    }

    fn replace(&mut self, from: &str, to: &str) -> Answer<()> {
        match (self.place(from), self.place(to)) {
            (Place::Card, Place::Card) if self.user != User::Remote && is_keys(to) => Poll::Ready(Err(Fault::ReadOnly)),
            (Place::Card, Place::Card) => {
                ready!(self.change(from, |t| t.replace(from, to)))?;
                self.shelf.changed(to);
                Poll::Ready(Ok(()))
            }
            _ => Poll::Ready(Err(Fault::ReadOnly)),
        }
    }

    fn room(&mut self, path: &str) -> Answer<(u64, u64)> {
        match self.place(path) {
            Place::Guest(path) if self.play.sum().is_some() => self.inside(|i| i.room(path)),
            _ => self.shelf.tree(self.user, |t| t.room()),
        }
    }

    fn start(&mut self, path: &str) -> Answer<()> {
        if self.beam.starting.as_deref() == Some(path) {
            let result = match self.play.result() {
                None => return Poll::Pending,
                Some(result) => result,
            };
            self.beam.starting = None;
            return Poll::Ready(result.map_err(Fault::Other));
        }
        match self.place(path) {
            Place::Card => {
                let entry = with_kind(ready!(self.shelf.tree(self.user, |t| t.find(path)))?.entry);
                match entry.kind {
                    Kind::Game => self.play.start_file(path, None),
                    Kind::Folder => return Poll::Ready(Err(Fault::IsAFolder)),
                    _ => return Poll::Ready(Err(Fault::NoGuest)),
                }
            }
            Place::State(name) => {
                let state = ready!(self.state(name))?;
                if self.play.sum().is_some() {
                    if !self.play.go_back(state.slot, self.shelf) {
                        return Poll::Ready(Err(Fault::Other("the state can't be read".to_string())));
                    }
                    self.play.go_on();
                    return Poll::Ready(Ok(()));
                }
                let Some(last) = self.play.last().cloned() else { return Poll::Ready(Err(Fault::NoGuest)) };
                self.play.start_file(&last.path, Some(state.slot));
            }
            _ => return Poll::Ready(Err(Fault::NoGuest)),
        }
        self.beam.starting = Some(path.to_string());
        Poll::Pending
    }

    fn guest(&self) -> Option<Guest> {
        let (title, frozen, frame) = self.play.guest()?;
        Some(Guest { title: title.to_string(), folder: format!("/{}", self.play.system()?.folder()), frozen, frame })
    }

    fn crash(&mut self) -> Option<String> {
        self.play.take_crash()
    }

    fn guest_picture(&self) -> Option<Arc<Picture>> {
        self.play.last_picture()
    }

    fn go_on(&mut self) -> Result<(), Fault> {
        self.play.go_on().then_some(()).ok_or(Fault::NoGuest)
    }

    fn freeze(&mut self) -> Result<(), Fault> {
        self.play.guest().ok_or(Fault::NoGuest)?;
        self.play.freeze();
        Ok(())
    }

    fn disks(&self) -> Option<(usize, usize)> {
        self.play.disks()
    }

    fn insert_disk(&mut self, disk: usize) -> Result<(), Fault> {
        self.play.insert(disk).then_some(()).ok_or(Fault::NotFound)
    }

    fn door(&mut self) -> &mut Door {
        &mut self.beam.door
    }

    fn net(&mut self) -> &mut dyn Net {
        &mut self.beam.lines
    }

    fn receive(&mut self, on: bool) {
        self.beam.receive(on);
    }

    fn receiving(&self) -> Option<String> {
        self.beam.receiving.then(|| self.beam.reception.clone())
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
        let settings = &self.menu.settings;
        match name {
            "volume" => Some(Setting { value: if self.menu.muted { 0 } else { settings.volume.into() }, min: 0, max: 100 }),
            "letters" => Some(Setting { value: 1 + settings.large as i32, min: 1, max: 2 }),
            "keyboard" => Some(Setting { value: 1 + settings.us as i32, min: 1, max: 2 }),
            // Over HDMI: how the picture is drawn.
            "effect" => Some(Setting { value: Effect::ALL.iter().position(|e| *e == settings.effect)? as i32, min: 0, max: Effect::ALL.len() as i32 - 1 }),
            _ => None,
        }
    }

    fn set(&mut self, name: &str, value: i32) -> Result<(), Fault> {
        let Setting { min, max, .. } = self.setting(name).ok_or(Fault::NotFound)?;
        if !(min..=max).contains(&value) {
            return Err(Fault::Other(format!("{name} takes a number from {min} to {max}")));
        }
        let now = time::micros();
        match name {
            "volume" => {
                self.menu.change(now, |s| s.volume = value as u8);
                self.menu.muted = false;
                self.audio.set_volume(value as u8);
            }
            "letters" => self.menu.change(now, |s| s.large = value == 2),
            "keyboard" => self.menu.change(now, |s| s.us = value == 2),
            _ => self.menu.change(now, |s| s.effect = Effect::ALL[value as usize]),
        }
        Ok(())
    }

    fn settings(&self) -> &'static [&'static str] {
        &SETTINGS
    }

    fn now(&self) -> u64 {
        date::now()
    }
}

/// Takes a line from the network and logs what the world answers, for scripts/qemu-test.py: `list /`, `write /a.txt 0 text`.
#[cfg(feature = "test-keys")]
#[derive(Default)]
pub struct Test {
    line: Option<String>,
    longest: u64,
    turns: u32,
}

#[cfg(feature = "test-keys")]
impl Test {
    /// Call in every turn of the main loop.
    pub fn poll(&mut self, new: Option<String>, w: &mut Turn) {
        use crate::println;
        if let Some(line) = new {
            // A packet may come twice.
            (self.line, self.longest, self.turns) = (Some(line), 0, 0);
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
            "list" => w.list(path).map_ok(|l| l.iter().map(|e| format!("{}:{:?}:{}{}", e.name, e.kind, e.size, if e.picture.is_some() { ":picture" } else { "" })).collect::<Vec<_>>().join(" | ")),
            "entry" => w.entry(path).map_ok(|e| format!("{e:?}")),
            "read" => {
                let mut data = [0; 64];
                w.read(path, from, &mut data).map_ok(|n| format!("{n} {:?}", String::from_utf8_lossy(&data[..n])))
            }
            // So many times the text.
            "write" => w.write(path, from, b.repeat(parts.next().and_then(|n| n.parse().ok()).unwrap_or(1)).as_bytes()).map(small),
            "folder" => w.make_folder(path).map(small),
            "remove" => w.remove(path).map(small),
            "rename" => w.rename(path, a).map(small),
            "replace" => w.replace(path, a).map(small),
            "room" => w.room(path).map_ok(|r| format!("{r:?}")),
            "start" => w.start(path).map(small),
            "guest" => Poll::Ready(Ok(format!("{:?} {:?}", w.guest(), w.guest_picture().map(|p| (p.width, p.height))))),
            "freeze" => Poll::Ready(small(w.freeze())),
            "disks" => Poll::Ready(Ok(format!("{:?}", w.disks()))),
            "insert" => Poll::Ready(small(w.insert_disk(path.parse().unwrap_or(usize::MAX)))),
            "go on" => Poll::Ready(small(w.go_on())),
            "end" => Poll::Ready(small(w.end())),
            "last" => w.last_game().map_or(Poll::Pending, |l| Poll::Ready(Ok(format!("{l:?}")))),
            "set" => Poll::Ready(small(w.set(path, from as i32))),
            "setting" => Poll::Ready(Ok(format!("{:?} of {:?}", w.setting(path), w.settings()))),
            "login" => {
                w.door().wants_login = true;
                w.door().login.clone().map_or(Poll::Pending, |l| Poll::Ready(Ok(l)))
            }
            "unhost" => {
                w.door().hosts.retain(|h| !h.name.trim_start_matches('[').starts_with(path));
                w.door().hosts_changed = true;
                Poll::Ready(Ok(format!("{} left", w.door().hosts.len())))
            }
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
    use luneo_beam_home::{LineId, News, Reply, Stage, Way};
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
