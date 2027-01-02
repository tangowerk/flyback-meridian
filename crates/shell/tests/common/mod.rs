//! A `World` in memory that lets one wait now and then, and complains if it isn't asked as the contract says.
#![allow(dead_code)]

use flyback_home::*;
use flyback_shell::{Button, Layout, Shell};
use flyback_shell::errand::there;
use std::{collections::BTreeMap, sync::{Arc, mpsc::{Receiver, Sender, channel}}, task::Poll, thread::JoinHandle};

pub const NOW: u64 = 1_798_416_000;

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: Kind,
    pub data: Vec<u8>,
    pub time: u64,
}

pub struct Fake {
    /// By the path in lower case.
    pub nodes: BTreeMap<String, Node>,
    pub guest: Option<Guest>,
    /// Others that are open, the one used last at the end.
    pub parked: Vec<(u32, String)>,
    ids: u32,
    most: u32,
    /// Which game in which place.
    pub saved: Vec<(String, u8)>,
    pub started: Vec<String>,
    /// Why the guest went, if it wasn't ended.
    pub crash: Option<String>,
    /// Somebody else has another one started, and it is still loading.
    pub loading: bool,
    pub on_screen: bool,
    pub values: BTreeMap<&'static str, Setting>,
    /// It has a picture for a CRT only.
    pub is_crt: bool,
    /// Place and size of each mode, and the shape of a PC's picture there. Without any there is only HDMI.
    pub geometry: BTreeMap<&'static str, ([i16; 4], [i16; 8])>,
    pub shows_pc: bool,
    pub last: Option<(String, String)>,
    /// Bytes that still fit.
    pub room: usize,
    pub room_is_noted: bool,
    pub growth: Option<Growth>,
    /// Somebody has asked for it.
    pub grows: bool,
    pub restarts: u32,
    pub killed: Vec<u32>,
    /// Switched off, and whether something was lost by it; why something can't be stored.
    pub offs: Vec<bool>,
    pub unstorable: Option<&'static str>,
    /// Reading this fails.
    pub broken: Option<String>,
    /// But not before this byte.
    pub broken_at: u64,
    /// What is to be known of a folder.
    pub remarks: Vec<String>,
    pub asked: u64,
    /// Every question waits so many times at most.
    pub slow: u64,
    /// One question is open for each place: see `World::queue`.
    waits: BTreeMap<String, (String, u64)>,
    /// What is in `/usb` are volumes of their own, and this one takes so many turns for every question.
    pub apart: Option<(&'static str, u64)>,
    /// Nobody but the shell asks, and it has only one question at a time.
    pub alone: bool,
    /// How often somebody else asked while one was open.
    others: u32,
    random: u64,
    pub receives: bool,
    /// The box over the picture.
    pub overlay: bool,
    pub intros: usize,
    pub savers: Vec<&'static str>,
    /// What only menus ask for.
    pub wishes: Vec<Wish>,
    pub door: Door,
    pub net: Box<dyn Net>,
    /// Of whatever game runs.
    pub disks: Option<Disks>,
    /// Disks with all their blocks, and whether somebody has one for himself.
    pub platters: Vec<(Platter, Vec<u8>, bool)>,
    /// The file that a game has open, and where somebody has written into files.
    pub in_game: Option<String>,
    pub patched: Vec<(String, u64)>,
    pub options: Vec<Choice>,
    pub for_all: Vec<Choice>,
    pub machines: (Vec<&'static str>, Option<usize>),
    pub pad: Option<Pad>,
    /// What came for it, and for which games.
    pub pads: Vec<(bool, String)>,
    pub board: Board,
    pub tones: Vec<&'static str>,
    pub start: Option<&'static str>,
    /// The settings are those of the device, and the picture has this mode.
    pub real: Option<(flyback_menu::Menu, flyback_proto::Mode)>,
    pub resets: u32,
    /// Of the pictures of a guest.
    pub size: (usize, usize),
    pub zone: Zone,
    /// Names of sticks: `/usb/NAME`. What was written there and isn't stored yet.
    pub sticks: Vec<String>,
    /// What all sticks call themselves.
    pub maker: &'static str,
    pub unstored: Vec<String>,
    /// How often all was stored.
    pub synced: usize,
    pub make: Make,
    pub erased: Vec<(u32, Format)>,
    pub home: Where,
    /// What it was set to.
    pub homes: Vec<Option<String>>,
    /// What a disk to start from got, in this order.
    pub fitted: Vec<String>,
    pub order: Option<u32>,
    /// Of the sticks.
    pub exfat: Vec<String>,
    /// All sticks are one disk, and whether Flyback was started from it.
    pub one_disk: Option<bool>,
    pub from_usb: bool,
    /// No game may start.
    pub held: bool,
    /// Storage in the network, and what it was told to be opened with.
    pub mounts: Vec<Mounted>,
    pub opened: Vec<Mount>,
    /// Writes something else than it was told.
    pub garbles: bool,
    /// The controllers of what is in front belong to players, not to ports.
    pub players: bool,
    /// Files with this in their name are different once the disk was doubted.
    pub loses: Option<&'static str>,
    /// What was heard, and whether that was only to try it.
    pub sounds: Vec<(Event, bool)>,
    /// The song behind the shell, and what slows the processor down.
    pub playing: Option<Playing>,
    pub strain: Option<&'static str>,
    /// What plays.
    pub voice: Option<Box<dyn Voice>>,
    /// Path and end of the last writing.
    written: Option<(String, u64)>,
    /// Programs that run.
    pub tools: Vec<Tool>,
    /// How they were begun, all of them.
    pub begun: Vec<process::Begin>,
    /// The file of the shell's own commands, and whether it is Flyback's. No list of a folder has it.
    pub commands: Option<Vec<u8>>,
    pub ours: bool,
    /// Sees each thing that it says before the shell does, and may change it. Then it may also crash.
    pub meddles: Option<Meddler>,
    /// Somebody has taken it over: it says these, one after the other, and then is gone.
    pub taken: Option<Vec<Vec<u8>>>,
    /// What it heard after each, and how long the shell needed for that.
    pub heard: Vec<(Vec<u8>, std::time::Duration)>,
}

/// What is in Flyback's own program for the shell's commands. It isn't built for the tests: what it does runs in a thread.
const OWN: &[u8] = b"Flyback's own";
pub const COMMANDS: &str = "/apps/commands.app";
/// A manual.
const BOOKS: &[there::Book] = &[
    there::Book { name: "disks", title: "Disks", part: "Games", about: "change disks in a game", text: "F9 and then Disks changes the disk.\n" },
    there::Book { name: "usb-disks", title: "USB disks", part: "Storage and network", about: "sticks", text: "They are in /usb.\n" },
];
/// Or all of the real one: for who wants to read that.
pub static ALL_OF_IT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn books() -> &'static [there::Book] {
    static ALL: std::sync::LazyLock<Vec<there::Book>> = std::sync::LazyLock::new(|| {
        let keep = |s: String| &*String::leak(s);
        flyback_manual::pages(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).into_iter().map(|p| there::Book { name: keep(p.name), title: keep(p.title), part: keep(p.part), about: keep(p.about), text: keep(p.text) }).collect()
    });
    if ALL_OF_IT.load(std::sync::atomic::Ordering::Relaxed) { &ALL } else { BOOKS }
}

pub type Meddler = Box<dyn FnMut(&mut Vec<u8>)>;

/// Says what it was told to say, whatever it hears.
struct Taken {
    says: std::vec::IntoIter<Vec<u8>>,
    since: Option<std::time::Duration>,
}

/// What this thread has had of a processor: how long something takes isn't to depend on what else the computer does.
pub fn spent() -> std::time::Duration {
    static BEGIN: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    let ns = std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse().ok());
    ns.map_or_else(|| BEGIN.elapsed(), std::time::Duration::from_nanos)
}

struct Own {
    /// `None`: it has ended, whether it crashed or not.
    says: Receiver<Vec<u8>>,
    hears: Option<Sender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}

struct Pipe(Sender<Vec<u8>>, Receiver<Vec<u8>>, std::cell::Cell<u64>);

impl there::Wire for Pipe {
    fn exchange(&mut self, say: &[u8]) -> Option<Vec<u8>> {
        self.0.send(say.into()).ok()?;
        self.1.recv().ok()
    }

    /// As long as it is asked for, and not the real one: every run is the same.
    fn micros(&self) -> u64 {
        self.2.set(self.2.get() + 1);
        self.2.get()
    }
}

impl Own {
    fn start() -> Self {
        let ((says, said), (hears, heard)) = (channel(), channel());
        let thread = std::thread::Builder::new().stack_size(8 << 20).spawn(move || there::run(&mut Pipe(says, heard, 0.into()), books())).unwrap();
        Self { says: said, hears: Some(hears), thread: Some(thread) }
    }

    fn turn(&mut self, reply: Option<process::Reply>, asked: &mut bool, may_crash: bool) -> Option<Look> {
        if let Some(reply) = reply {
            let process::Reply::Flyback(bytes) = reply else { panic!("{reply:?}") };
            let _ = self.hears.as_ref().unwrap().send(bytes);
            *asked = false;
        }
        if *asked {
            return Some(Look::default());
        }
        Some(match self.says.recv() {
            Ok(bytes) => {
                *asked = true;
                Look { want: Some(process::Want::Flyback(bytes)), ..Look::default() }
            }
            Err(_) => {
                let why = match self.thread.take().map(|t| t.join()) {
                    Some(Err(why)) if !may_crash => std::panic::resume_unwind(why),
                    went => matches!(went, Some(Err(_))).then(|| "went wrong".to_string()),
                };
                Look { end: Some(process::End { code: why.is_some() as i32, why }), ..Look::default() }
            }
        })
    }
}

impl Drop for Own {
    /// What it still wants to say nobody hears.
    fn drop(&mut self) {
        self.hears = None;
        self.says = channel().1;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The file as an update brings it.
pub fn commands_app() -> Vec<u8> {
    use flyback_package::{HELPER, Parts, write};
    write(&Parts { name: "COMMANDS", title: "Commands", version: "1", code: &[0; 4], constants: OWN, needs: HELPER, ..Parts::default() }).unwrap()
}

/// A program as the kernel would run it, but it is a list of things to do: `Fake::tool`.
pub struct Tool {
    pub id: u32,
    begin: process::Begin,
    /// Flyback's own, which is no list.
    own: Option<Own>,
    taken: Option<Taken>,
    todo: std::collections::VecDeque<String>,
    asked: bool,
    reply: Option<process::Reply>,
    said: u32,
}

impl Tool {
    /// `$1` is its first word.
    fn path(&self, word: &str) -> String {
        let word = word.strip_prefix('$').and_then(|n| n.parse().ok()).map_or(word, |n: usize| self.begin.words.get(n).map_or("", |w| w));
        if word.starts_with('/') { word.into() } else { format!("{}/{word}", self.begin.folder.trim_end_matches('/')) }
    }

    fn turn(&mut self, may_crash: bool, heard: &mut Vec<(Vec<u8>, std::time::Duration)>) -> Option<Look> {
        if let Some(taken) = &mut self.taken {
            if let Some(process::Reply::Flyback(bytes)) = self.reply.take() {
                heard.push((bytes, spent().saturating_sub(taken.since.take().unwrap())));
                self.asked = false;
            }
            if self.asked {
                return Some(Look::default());
            }
            let Some(bytes) = taken.says.next() else { return Some(Look { end: Some(process::End { code: 1, why: Some("crashed".into()) }), ..Look::default() }) };
            (self.asked, taken.since) = (true, Some(spent()));
            return Some(Look { want: Some(process::Want::Flyback(bytes)), ..Look::default() });
        }
        if let Some(own) = &mut self.own {
            return own.turn(self.reply.take(), &mut self.asked, may_crash);
        }
        use process::{End, Mode, News, Reply, Want};
        let out = |s: String| News::Out(s.replace("\\n", "\n").replace("\\e", "\x1b").into());
        let Some(line) = self.todo.front().cloned() else {
            return Some(Look { end: Some(End { code: 0, why: None }), ..Look::default() });
        };
        let (what, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let mut look = Look::default();
        // Before `ask` has the rest.
        let mut parts = rest.splitn(2, ' ');
        let (path, more) = (self.path(parts.next().unwrap()), parts.next().unwrap_or(""));
        let to = self.path(more);
        let mut ask = |want: Want| {
            let reply = self.reply.take();
            if reply.is_none() && !self.asked {
                self.asked = true;
                look.want = Some(want);
            }
            if reply.is_some() {
                self.asked = false;
            }
            reply
        };
        match what {
            "out" => look.news.push(out(rest.into())),
            "err" => look.news.push(News::Errors(rest.replace("\\n", "\n").into())),
            "raw" => look.news.push(News::Mode(Mode { raw: true, echo: false, stops: rest != "all", returns: true })),
            "cooked" => look.news.push(News::Mode(Mode::default())),
            "words" => look.news.push(out(format!("{:?}\n", self.begin.words))),
            "value" => {
                let name = format!("{rest}=");
                look.news.push(out(format!("{:?}\n", self.begin.values.iter().find_map(|v| v.strip_prefix(&name)))));
            }
            "spin" => return None,
            "yes" => {
                self.said += 1;
                look.news.push(out("y\n".repeat(100)));
                return Some(look);
            }
            "exit" | "crash" => return Some(Look { end: Some(End { code: rest.parse().unwrap_or(139), why: (what == "crash").then(|| "read at 0x0, an address that is empty (at 0x1234)".into()) }), ..look }),
            // Until the end, in capitals.
            "cat" => match ask(Want::Input { us: None, keys: true, lines: vec![] }) {
                Some(Reply::Input { data, end }) => {
                    if !data.is_empty() {
                        look.news.push(News::Out(data.to_ascii_uppercase()));
                    }
                    if !end {
                        return Some(look);
                    }
                }
                Some(r) => panic!("{r:?}"),
                None => return Some(look),
            },
            // `key 1000`: so long.
            "line" | "key" => match ask(Want::Input { us: rest.parse().ok(), keys: true, lines: vec![] }) {
                Some(Reply::Input { data, end }) => look.news.push(News::Out(format!("<{}{}>\n", String::from_utf8_lossy(&data).escape_debug(), if end { " end" } else { "" }).into())),
                Some(r) => panic!("{r:?}"),
                None => return Some(look),
            },
            _ => {
                let want = match what {
                    "wait" => Want::Wait { us: rest.parse().unwrap() },
                    "look" => Want::Look { path, write: false },
                    "new" => Want::Look { path, write: true },
                    "list" => Want::List(path),
                    "read" => Want::Read { path, from: 0, len: 100_000 },
                    "save" => Want::Save { path, data: more.into() },
                    "more" => Want::More { path, from: 0, behind: false, data: more.into(), last: false },
                    "last" => Want::More { path, from: 0, behind: false, data: more.into(), last: true },
                    "mkdir" => Want::MakeFolder(path),
                    "rm" => Want::Remove { path, folder: false },
                    "mv" => Want::Rename { from: path, to },
                    // `call name port`, then `send`, `came` and `hang` are about the last line; `keys` hears both.
                    "call" | "secure" => Want::Call { host: rest.split(' ').next().unwrap().into(), port: more.parse().unwrap(), secure: what == "secure" },
                    "send" => Want::Send { line: 1, data: rest.replace("\\n", "\n").into() },
                    "came" => Want::Input { us: None, keys: false, lines: vec![1] },
                    "keys" => Want::Input { us: rest.parse().ok(), keys: true, lines: vec![1] },
                    "hang" => Want::HangUp(1),
                    _ => panic!("{line}"),
                };
                match ask(want) {
                    None => return Some(look),
                    Some(Reply::Done) => (),
                    Some(Reply::Bytes(b)) => look.news.push(News::Out(b)),
                    Some(Reply::No(n)) => look.news.push(out(format!("{what}: {n}\n"))),
                    Some(Reply::Line(n)) => look.news.push(out(format!("line {n}\n"))),
                    Some(Reply::Came { line, data, end }) => look.news.push(out(format!("({line} {}{})\n", String::from_utf8_lossy(&data).trim_end(), if end { "end" } else { "" }))),
                    Some(Reply::Input { data, end }) => look.news.push(out(format!("<{}{}>\n", String::from_utf8_lossy(&data).trim_end(), if end { " end" } else { "" }))),
                    Some(Reply::Entry(e)) => look.news.push(out(format!("{} {:?} {}\n", e.name, e.kind, e.size))),
                    Some(Reply::Flyback(_)) => unreachable!(),
                    Some(Reply::Entries(all)) => look.news.push(out(all.iter().map(|e| format!("{}\n", e.name)).collect())),
                }
            }
        }
        self.todo.pop_front();
        Some(look)
    }
}

fn key(path: &str) -> String {
    path.to_lowercase()
}

/// In `/usb` and `/net` are disks, and nothing else.
fn no_disk(path: &str) -> Result<(), Fault> {
    if matches!(parent(&key(path)), "/usb" | "/net") { Err(Fault::ReadOnly) } else { Ok(()) }
}

fn stick(path: &str) -> Option<String> {
    let key = key(path);
    let (all, rest) = ["/usb/", "/net/"].iter().find_map(|all| Some((all, key.strip_prefix(all)?)))?;
    Some(format!("{all}{}", rest.split('/').next().unwrap()))
}

fn parent(path: &str) -> &str {
    &path[..path.rfind('/').unwrap()]
}

impl Fake {
    /// With a key, not from the shell.
    pub fn bring_now(&mut self, title: &str) {
        let id = self.parked.iter().find(|p| p.1 == title).unwrap().0;
        while self.bring(id).is_pending() {}
    }

    fn park(&mut self) {
        if let Some(guest) = self.guest.take() {
            self.parked.push((self.ids, guest.title));
        }
    }

    pub fn empty() -> Self {
        let values = [("volume", 0, 100, 65), ("brightness", 0, 20, 10), ("scanlines", 0, 1, 1)];
        Self {
            is_crt: false,
            geometry: ["288p50", "576i50"].map(|m| (m, ([0; 4], [0; 8]))).into(),
            shows_pc: false,
            nodes: BTreeMap::new(),
            guest: None,
            parked: vec![],
            ids: 0,
            saved: Vec::new(), started: Vec::new(), most: 0,
            crash: None,
            on_screen: false,
            values: values.map(|(n, min, max, value)| (n, Setting { value, min, max, words: &[] })).into(),
            last: None,
            room: 1 << 30,
            room_is_noted: false,
            growth: None,
            grows: false,
            restarts: 0,
            killed: Vec::new(),
            offs: Vec::new(),
            unstorable: None,
            broken: None,
            broken_at: 0,
            remarks: Vec::new(), asked: 0,
            slow: 3,
            waits: BTreeMap::new(),
            apart: None,
            alone: false,
            others: 0,
            loading: false,
            random: 7,
            receives: false,
            overlay: false,
            intros: 0,
            savers: Vec::new(),
            wishes: Vec::new(),
            net: Box::new(NoNet),
            door: Door { ready: true, address: Some("192.0.2.17".into()), name: "beam".into(), host: Some("SHA256:device".into()), ..Door::default() },
            disks: None,
            platters: Vec::new(),
            in_game: None,
            patched: Vec::new(),
            options: Vec::new(),
            for_all: Vec::new(),
            machines: (Vec::new(), None),
            pad: None,
            pads: Vec::new(),
            board: Board::default(),
            tones: Vec::new(),
            start: None,
            real: None,
            resets: 0,
            size: (1, 1),
            zone: Zone::Utc,
            sticks: Vec::new(),
            maker: "Maker Stick",
            unstored: Vec::new(),
            synced: 0,
            make: Make::default(),
            erased: Vec::new(),
            home: Where::Card,
            homes: Vec::new(),
            fitted: Vec::new(),
            order: Some(0xf41),
            exfat: Vec::new(),
            one_disk: None,
            from_usb: false,
            held: false,
            mounts: Vec::new(),
            opened: Vec::new(),
            garbles: false,
            players: false,
            loses: None,
            sounds: Vec::new(),
            playing: None,
            strain: None,
            voice: None,
            written: None,
            tools: Vec::new(),
            begun: Vec::new(),
            commands: Some(commands_app()),
            ours: true,
            meddles: None,
            taken: None,
            heard: Vec::new(),
        }
    }

    pub fn new() -> Self {
        let mut w = Self::empty();
        for folder in ["/games", "/games/c64", "/games/My Songs", "/home", "/home/saves"] {
            w.put(folder, Kind::Folder, b"");
        }
        for game in ["Galaga.d64", "Giana Sisters.d64", "Hessian.crt", "Krakout.d64", "Überfall.d64"] {
            w.put(&format!("/games/c64/{game}"), Kind::Game, &vec![0; 2000 + game.len()]);
        }
        w.put("/games/list.txt", Kind::File, b"galaga 3\ngiana 1\r\nHESSIAN 2");
        w.put("/home/notes.txt", Kind::File, "one\ntwo words\nthree\nfour\nfünf".as_bytes());
        w.put("/home/Ein Brief.txt", Kind::File, "Schöne Grüße\n".as_bytes());
        w
    }

    /// A program that does this, line by line (`Tool::turn`).
    pub fn tool(&mut self, path: &str, does: &str) {
        self.put(path, Kind::File, format!("\x7fELF\n{does}").as_bytes());
    }

    pub fn put(&mut self, path: &str, kind: Kind, data: &[u8]) {
        let name = path.rsplit('/').next().unwrap().into();
        self.nodes.insert(key(path), Node { name, kind, data: data.into(), time: NOW - 7200 });
    }

    pub fn plug(&mut self, name: &str) {
        self.put("/usb", Kind::Folder, b"");
        self.put(&format!("/usb/{name}"), Kind::Folder, b"");
        self.sticks.push(name.into());
    }

    pub fn data(&self, path: &str) -> String {
        String::from_utf8_lossy(&self.nodes.get(&key(path)).unwrap_or_else(|| panic!("no {path}")).data).into_owned()
    }

    pub fn bytes(&self, path: &str) -> Vec<u8> {
        self.nodes.get(&key(path)).unwrap_or_else(|| panic!("no {path}")).data.clone()
    }

    pub fn has(&self, path: &str) -> bool {
        self.nodes.contains_key(&key(path))
    }

    /// As if the person went back to the shell.
    pub fn freeze(&mut self) {
        self.guest.as_mut().unwrap().frozen = true;
        self.on_screen = false;
    }

    pub fn is_waiting(&self) -> bool {
        !self.waits.is_empty()
    }

    /// A question that begins like this has no answer yet.
    pub fn is_asked(&self, begins: &str) -> bool {
        self.waits.values().any(|w| w.0.starts_with(begins))
    }

    fn wait(&mut self, question: String) -> bool {
        self.asked += 1;
        let place = self.apart.and_then(|_| question.split("/usb/").nth(1)).and_then(|p| p.split_once('/')).map_or(String::new(), |p| p.0.to_string());
        assert!(self.apart.is_none() || self.waits.keys().all(|p| *p == place || !p.is_empty() && !place.is_empty()), "{question} while others are open: {:?}", self.waits);
        let left = match self.waits.remove(&place) {
            // As in the kernel: one at a time has the card, until it doesn't come back for its answer.
            Some((q, left)) if q != question && !self.alone && self.others < 1000 => {
                self.waits.insert(place, (q, left));
                self.others += 1;
                return true;
            }
            Some((q, left)) if q == question || self.alone => {
                assert_eq!(q, question, "asked something else while a question was open");
                left
            }
            Some(_) => 0,
            None if self.apart.is_some_and(|(slow, _)| slow == place) => self.apart.map_or(0, |a| a.1),
            None => {
                self.random = self.random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (self.random >> 33) % (self.slow + 1)
            }
        };
        self.others = 0;
        if left > 0 {
            self.waits.insert(place, (question, left - 1));
        }
        left > 0
    }

    fn own_file(&self, path: &str) -> Option<&Vec<u8>> {
        self.commands.as_ref().filter(|_| path == COMMANDS)
    }

    fn node(&self, path: &str) -> Result<&Node, Fault> {
        assert!(path.starts_with('/') && !path.contains("//") && path.split('/').all(|p| ![".", ".."].contains(&p)) && (path == "/" || !path.ends_with('/')), "{path}");
        self.nodes.get(&key(path)).ok_or(Fault::NotFound)
    }

    fn folder(&self, path: &str) -> Result<(), Fault> {
        match path {
            "/" | "" => Ok(()),
            p => self.node(p).and_then(|n| if n.kind == Kind::Folder { Ok(()) } else { Err(Fault::NotAFolder) }),
        }
    }

    fn to_entry(node: &Node) -> Entry {
        Entry { name: node.name.clone(), kind: node.kind, size: node.data.len() as u64, time: node.time }
    }

    fn inside(&self, path: &str) -> Vec<&Node> {
        let folder = key(path.trim_end_matches('/'));
        let mut all: Vec<_> = self.nodes.iter().filter(|(p, _)| parent(p) == folder).map(|(_, n)| n).collect();
        all.sort_by_key(|n| (n.kind != Kind::Folder, n.name.to_lowercase()));
        all
    }
}

macro_rules! slowly {
    ($self:ident, $($words:tt)*) => {
        if $self.wait(format!($($words)*)) {
            return Poll::Pending;
        }
    };
}

impl World for Fake {
    fn memory(&self) -> Vec<(&'static str, u64, u64)> {
        vec![("Mem", 4 << 20, 112 << 20), ("Games", 32 << 20, 256 << 20)]
    }

    fn tasks(&self) -> Vec<Task> {
        let game = |id: u32, name: &str, state| Task { id: Some(id), name: name.into(), state, memory: (state != "stored").then_some(32 << 20), spent: Some(83_000_000 * id as u64), share: if state == "running" { 341 } else { 0 } };
        let front = self.guest.as_ref().map(|g| game(self.ids, &g.title, if g.frozen { "frozen" } else { "running" }));
        let parts = [("shell", "on", 5_250_000, 4), ("sound", "on", 3_725_000_000, 21), ("bluetooth", "off", 0, 0)];
        let parts = parts.map(|(name, state, spent, share)| Task { id: None, name: name.into(), state, memory: None, spent: Some(spent), share });
        front.into_iter().chain(self.parked.iter().rev().map(|(id, name)| game(*id, name, "stored"))).chain(parts).collect()
    }

    fn helper(&mut self, name: &str) -> Answer<Option<String>> {
        slowly!(self, "helper {name}");
        Poll::Ready(Ok(self.commands.as_ref().map(|_| format!("/apps/{name}.app"))))
    }

    fn is_ours(&mut self, name: &str, _: &[u8; 32]) -> Answer<bool> {
        slowly!(self, "is_ours {name}");
        Poll::Ready(Ok(self.ours))
    }

    fn start_tool(&mut self, file: &Arc<Vec<u8>>, begin: &process::Begin) -> Answer<u32> {
        slowly!(self, "start");
        let text = String::from_utf8(file.to_vec()).unwrap();
        if text.contains("damaged") {
            return Poll::Ready(Err(Fault::Other("the file is damaged".into())));
        }
        if self.tools.len() == 8 {
            return Poll::Ready(Err(Fault::Other("too many programs run already".into())));
        }
        let id = 1001 + self.begun.len() as u32;
        self.begun.push(begin.clone());
        let taken = if **file == OWN { self.taken.take().map(|says| Taken { says: says.into_iter(), since: None }) } else { None };
        let own = (**file == OWN && taken.is_none()).then(Own::start);
        self.tools.push(Tool { id, begin: begin.clone(), own, taken, todo: text.lines().skip(1).map(String::from).collect(), asked: false, reply: None, said: 0 });
        Poll::Ready(Ok(id))
    }

    fn look_at_tool(&mut self, id: u32) -> Option<Look> {
        let mut look = self.tools.iter_mut().find(|t| t.id == id)?.turn(self.meddles.is_some(), &mut self.heard)?;
        if let (Some(meddle), Some(process::Want::Flyback(bytes))) = (&mut self.meddles, &mut look.want) {
            meddle(bytes);
        }
        Some(look)
    }

    fn tell_tool(&mut self, id: u32, reply: process::Reply) {
        // As in the kernel: the line may have been stopped before this came.
        let Some(tool) = self.tools.iter_mut().find(|t| t.id == id) else { return };
        assert!(tool.asked && tool.reply.is_none(), "{reply:?}");
        tool.reply = Some(reply);
    }

    fn end_tool(&mut self, id: u32) {
        assert!(self.tools.iter().any(|t| t.id == id));
        self.tools.retain(|t| t.id != id);
    }

    fn kill(&mut self, id: u32) -> Answer<()> {
        slowly!(self, "kill {id}");
        self.killed.push(id);
        if self.guest.is_some() && self.ids == id {
            (self.guest, self.on_screen) = (None, false);
        }
        self.parked.retain(|p| p.0 != id);
        Poll::Ready(Ok(()))
    }

    fn queue(&mut self, path: &str) -> Option<u32> {
        let (name, _) = path.strip_prefix("/usb/")?.split_once('/')?;
        self.apart.map(|_| name.bytes().fold(0, |sum, b| sum * 31 + b as u32))
    }

    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        slowly!(self, "list {path}");
        Poll::Ready(self.folder(path).map(|()| self.inside(path).into_iter().map(Self::to_entry).collect()))
    }

    fn remarks(&mut self, path: &str) -> Answer<Vec<String>> {
        slowly!(self, "remarks {path}");
        Poll::Ready(Ok(if path == "/games" { self.remarks.clone() } else { Vec::new() }))
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        slowly!(self, "entry {path}");
        if let Some(file) = self.own_file(path) {
            return Poll::Ready(Ok(Entry { name: "commands.app".into(), kind: Kind::File, size: file.len() as u64, time: NOW }));
        }
        Poll::Ready(self.node(path).map(Self::to_entry))
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        slowly!(self, "read {path} {from} {}", buffer.len());
        if let Some(file) = self.own_file(path) {
            let rest = &file[file.len().min(from as usize)..];
            let len = rest.len().min(buffer.len());
            buffer[..len].copy_from_slice(&rest[..len]);
            return Poll::Ready(Ok(len));
        }
        if self.broken.as_ref().is_some_and(|b| key(b) == key(path)) && from >= self.broken_at {
            return Poll::Ready(Err(Fault::Other("the card can't be read".into())));
        }
        Poll::Ready(self.node(path).and_then(|n| {
            let rest = &n.data[n.data.len().min(from as usize)..];
            let len = rest.len().min(buffer.len());
            buffer[..len].copy_from_slice(&rest[..len]);
            if n.kind == Kind::Folder { Err(Fault::IsAFolder) } else { Ok(len) }
        }))
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        let sum = data.iter().fold(7u64, |s, b| s.wrapping_mul(31).wrapping_add(*b as u64));
        slowly!(self, "write {path} {from} {} {sum}", data.len());
        no_disk(path)?;
        self.folder(parent(path))?;
        if data.len() > self.room {
            return Poll::Ready(Err(Fault::Full));
        }
        self.room -= data.len();
        if from == 0 {
            match self.nodes.get_mut(&key(path)) {
                Some(n) if n.kind == Kind::Folder => return Poll::Ready(Err(Fault::IsAFolder)),
                Some(n) => n.data.clear(),
                None => self.put(path, Kind::File, b""),
            }
        }
        let node = self.nodes.get_mut(&key(path)).unwrap();
        assert_eq!(from, node.data.len() as u64, "a hole in {path}");
        node.data.extend(data);
        if self.garbles && let Some(last) = node.data.last_mut() {
            *last ^= 1;
        }
        // What is on the card is.
        self.unstored.extend(stick(path).map(|_| path.into()));
        self.written = Some((path.into(), from + data.len() as u64));
        Poll::Ready(Ok(()))
    }

    fn make_folder(&mut self, path: &str) -> Answer<()> {
        slowly!(self, "make {path}");
        no_disk(path)?;
        self.folder(parent(path))?;
        if self.has(path) {
            return Poll::Ready(Err(Fault::Exists));
        }
        self.put(path, Kind::Folder, b"");
        Poll::Ready(Ok(()))
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        slowly!(self, "remove {path}");
        no_disk(path)?;
        self.node(path)?;
        // What was only half written is no loss.
        let is_half = |p: &str| p.ends_with('~') && p.contains(".new");
        assert!(self.sticks.is_empty() || is_half(path) || self.unstored.iter().all(|p| p == path || is_half(p)), "{path} goes before {:?} is stored", self.unstored);
        if !self.inside(path).is_empty() {
            return Poll::Ready(Err(Fault::NotEmpty));
        }
        self.nodes.remove(&key(path));
        Poll::Ready(Ok(()))
    }

    fn patch(&mut self, path: &str, from: u64, new: &[u8]) -> Answer<()> {
        slowly!(self, "patch {path} {from} {}", new.len());
        if self.in_game.as_deref() == Some(path) {
            return Poll::Ready(Err(Fault::Other("a game has it open: end that first".into())));
        }
        self.patched.push((path.into(), from));
        let node = self.nodes.get_mut(&key(path)).ok_or(Fault::NotFound)?;
        node.data.get_mut(from as usize..from as usize + new.len()).ok_or(Fault::Full)?.copy_from_slice(new);
        Poll::Ready(Ok(()))
    }

    fn rename(&mut self, from: &str, to: &str) -> Answer<()> {
        slowly!(self, "rename {from} {to}");
        no_disk(from).and(no_disk(to))?;
        self.node(from)?;
        self.folder(parent(to))?;
        assert_eq!(from.starts_with("/c64"), to.starts_with("/c64"), "not on the same card");
        assert_eq!(stick(from), stick(to), "not on the same stick");
        if self.has(to) && key(from) != key(to) {
            return Poll::Ready(Err(Fault::Exists));
        }
        let start = key(from);
        let moved: Vec<String> = self.nodes.keys().filter(|p| **p == start || p.starts_with(&format!("{start}/"))).cloned().collect();
        for old in moved {
            let mut node = self.nodes.remove(&old).unwrap();
            if old == start {
                node.name = to.rsplit('/').next().unwrap().into();
            }
            self.nodes.insert(key(to) + &old[start.len()..], node);
        }
        Poll::Ready(Ok(()))
    }

    fn replace(&mut self, from: &str, to: &str) -> Answer<()> {
        slowly!(self, "replace {from} {to}");
        no_disk(from).and(no_disk(to))?;
        let new = self.node(from)?.clone();
        assert!(!to.starts_with("/c64") && new.kind != Kind::Folder, "only files on the card");
        if self.node(to).is_ok_and(|n| n.kind == Kind::Folder) {
            return Poll::Ready(Err(Fault::IsAFolder));
        }
        self.nodes.remove(&key(from));
        match self.nodes.get_mut(&key(to)) {
            Some(old) => old.data = new.data,
            None => self.put(to, Kind::File, &new.data),
        }
        Poll::Ready(Ok(()))
    }

    fn boot_order(&self) -> Option<u32> {
        self.order
    }

    fn fit(&mut self, disk: &str, name: &str) -> Answer<()> {
        slowly!(self, "fit {disk} {name}");
        let to = format!("/usb/{disk}/{name}");
        assert!(!self.has(&to) && self.unstored.is_empty());
        let new = self.nodes.remove(&key(&format!("{to}.new"))).expect("nothing to be named");
        self.fitted.push(name.into());
        self.put(&to, Kind::File, &new.data);
        Poll::Ready(Ok(()))
    }

    fn settle(&mut self, path: &str) -> Answer<()> {
        slowly!(self, "settle {path}");
        self.unstored.clear();
        Poll::Ready(Ok(()))
    }

    fn sync(&mut self) -> Answer<()> {
        slowly!(self, "sync");
        self.synced += 1;
        self.unstored.clear();
        Poll::Ready(Ok(()))
    }

    fn make(&self) -> Make {
        self.make.clone()
    }

    fn doubt(&mut self, path: &str) -> Answer<()> {
        slowly!(self, "doubt {path}");
        self.unstored.clear();
        if let Some(name) = self.loses {
            let lost = self.nodes.iter_mut().filter(|(p, _)| stick(p).is_some() && p.contains(&name.to_lowercase()));
            lost.filter_map(|(_, n)| n.data.last_mut()).for_each(|b| *b ^= 1);
        }
        Poll::Ready(Ok(()))
    }

    fn volumes(&self) -> Vec<Volume> {
        let good = self.sticks.iter().map(|n| Volume { name: n.clone(), device: self.maker.into(), kind: if self.exfat.contains(n) { "exFAT" } else { "FAT32" }.into(), bytes: 32 << 30, why: String::new() });
        let other = Volume { name: String::new(), device: "Maker Disk".into(), kind: "exFAT".into(), bytes: 64 << 30, why: "can't be read yet".into() };
        good.chain((!self.sticks.is_empty()).then_some(other)).collect()
    }

    fn devices(&self) -> (Vec<Device>, u32) {
        (self.sticks.iter().map(|_| Device { name: self.maker.into(), speed: "USB 3", milliamperes: 800 }).collect(), 1200)
    }

    fn media(&self) -> Vec<Media> {
        let volume = |n: &String| Volume { name: n.clone(), device: self.maker.into(), kind: "FAT32".into(), bytes: 32 << 30, why: String::new() };
        self.sticks.iter().zip(4..).map(|(n, number)| Media { number, name: self.maker.into(), bytes: 32 << 30, protected: false, volumes: vec![volume(n)] }).collect()
    }

    fn platters(&mut self) -> Vec<Platter> {
        let locked = |p: &(Platter, Vec<u8>, bool)| if p.2 { "somebody is changing it".into() } else { p.0.locked.clone() };
        self.platters.iter().map(|p| Platter { locked: locked(p), ..p.0.clone() }).collect()
    }

    fn platter(&mut self, number: u32, deed: &BlockDeed) -> Answer<Vec<u8>> {
        slowly!(self, "platter {number} {deed:?}");
        let Some((about, data, taken)) = self.platters.iter_mut().find(|p| p.0.number == number) else { return Poll::Ready(Err(Fault::NotFound)) };
        let is_there = |at: u64, count: u64| at.checked_add(count).is_some_and(|end| end <= about.blocks);
        let mut read = Vec::new();
        match deed {
            BlockDeed::Read { at, count } if is_there(*at, *count as u64) => read = data[*at as usize * 512..][..*count as usize * 512].to_vec(),
            BlockDeed::Take if about.locked.is_empty() => *taken = true,
            BlockDeed::GiveBack => *taken = false,
            BlockDeed::Write { at, data: new } if *taken && is_there(*at, new.len() as u64 / 512) => data[*at as usize * 512..][..new.len()].copy_from_slice(new),
            BlockDeed::Store if *taken => (),
            _ => return Poll::Ready(Err(Fault::ReadOnly)),
        }
        Poll::Ready(Ok(read))
    }

    fn is_from_usb(&self) -> bool {
        self.from_usb
    }

    fn beside(&self, name: &str) -> (Vec<String>, bool) {
        self.one_disk.map_or((Vec::new(), false), |started| (self.sticks.iter().filter(|n| *n != name).cloned().collect(), started))
    }

    fn may_format(&self, _: u32, how: &Format) -> Result<String, Fault> {
        if how.label.len() > 11 { Err(Fault::Other("too long".into())) } else { Ok(how.label.to_uppercase()) }
    }

    fn format(&mut self, number: u32, how: &Format) -> Answer<String> {
        slowly!(self, "format {number} {how:?}");
        self.sticks[number as usize - 4] = how.label.clone();
        if how.divide == Divide::System {
            self.sticks = vec!["FLYBACK-SYS".into(), how.label.clone()];
            self.one_disk = Some(false);
        }
        self.erased.push((number, how.clone()));
        Poll::Ready(Ok(how.label.clone()))
    }

    fn formatted(&self) -> Option<(u64, u64)> {
        Some((1, 2))
    }

    fn eject(&mut self, name: &str) -> Answer<Vec<String>> {
        slowly!(self, "eject {name}");
        let Some(i) = self.sticks.iter().position(|n| n.eq_ignore_ascii_case(name)) else { return Poll::Ready(Err(Fault::Other("there is no such volume".into()))) };
        let name = self.sticks.remove(i);
        let start = key(&format!("/usb/{name}"));
        self.nodes.retain(|p, _| *p != start && !p.starts_with(&format!("{start}/")));
        self.unstored.clear();
        Poll::Ready(Ok(vec![name]))
    }

    fn mounts(&self) -> Vec<Mounted> {
        self.mounts.clone()
    }

    fn mount(&mut self, mount: &Mount) -> Answer<()> {
        slowly!(self, "mount {}", mount.name);
        self.opened.push(mount.clone());
        if mount.user.as_ref().is_some_and(|u| u.1 != "right") {
            return Poll::Ready(Err(Fault::Other("wrong user or password".into())));
        }
        self.put("/net", Kind::Folder, b"");
        self.put(&format!("/net/{}", mount.name), Kind::Folder, b"");
        let user = mount.user.as_ref().map(|u| u.0.clone());
        self.mounts.push(Mounted { name: mount.name.clone(), from: format!("//{}/{}", mount.server, mount.share), user, kept: false, state: "SMB 3.1.1, signed".into() });
        Poll::Ready(Ok(()))
    }

    fn keep_mount(&mut self, name: &str, keep: bool) -> Result<(), Fault> {
        self.mounts.iter_mut().find(|m| m.name.eq_ignore_ascii_case(name)).ok_or(Fault::NotFound).map(|m| m.kept = keep)
    }

    fn unmount(&mut self, name: &str) -> Answer<()> {
        slowly!(self, "unmount {name}");
        self.mounts.retain(|m| m.name != name);
        let start = key(&format!("/net/{name}"));
        self.nodes.retain(|p, _| *p != start && !p.starts_with(&format!("{start}/")));
        self.unstored.clear();
        Poll::Ready(Ok(()))
    }

    fn room(&mut self, path: &str) -> Answer<Room> {
        slowly!(self, "room {path}");
        Poll::Ready(self.folder(path).map(|()| Room { free: self.room as u64, all: 30 << 30, about: self.room_is_noted }))
    }

    fn leaves_room(&mut self, path: &str, len: usize) -> Answer<()> {
        slowly!(self, "leaves room {path} {len}");
        Poll::Ready(if path.starts_with("/usb/") || self.room >= (16 << 20) + len { Ok(()) } else { Err(Fault::Full) })
    }

    fn home(&self) -> Where {
        self.home.clone()
    }

    fn hold(&mut self, on: bool) -> Answer<()> {
        self.held = on && self.guest.is_none();
        if on && !self.held { Poll::Ready(Err(Fault::Other("games or apps are open: end them first".into()))) } else { Poll::Ready(Ok(())) }
    }

    fn copied(&mut self, from: &str, to: &str) -> Answer<Option<String>> {
        slowly!(self, "copied {from} {to}");
        // One and the same: what it is known by now.
        if from == to {
            return Poll::Ready(Ok(from.ends_with(".hdf").then(|| format!("{0} {0} {from}\n", if from.starts_with("/usb") { "raw" } else { "known" }))));
        }
        assert!(self.held && self.data(from) == self.data(to));
        Poll::Ready(Ok(from.ends_with(".hdf").then(|| format!("new old {from}\n"))))
    }

    fn set_home(&mut self, disk: Option<&str>) -> Answer<()> {
        slowly!(self, "home {disk:?}");
        assert!(self.held);
        self.homes.push(disk.map(String::from));
        Poll::Ready(Ok(()))
    }

    fn growth(&mut self) -> Answer<Growth> {
        slowly!(self, "growth");
        Poll::Ready(self.growth.clone().ok_or(Fault::Other("the partition has the whole card already".into())))
    }

    fn grow(&mut self) -> Answer<()> {
        slowly!(self, "grow");
        self.grows = true;
        Poll::Ready(Ok(()))
    }

    fn restart(&mut self) -> Answer<()> {
        slowly!(self, "restart");
        self.restarts += 1;
        Poll::Ready(Ok(()))
    }

    fn power_off(&mut self, anyway: bool) -> Answer<()> {
        slowly!(self, "power_off");
        if let Some(why) = self.unstorable.filter(|_| !anyway) {
            return Poll::Ready(Err(Fault::Other(why.into())));
        }
        self.offs.push(anyway);
        Poll::Ready(Ok(()))
    }

    fn blank_disk(&self, path: &str, name: Option<&str>) -> Option<Vec<u8>> {
        path.to_lowercase().ends_with(".d64").then(|| [name.unwrap_or("raw").as_bytes(), &[0; 40_000]].concat())
    }

    fn start(&mut self, path: &str) -> Answer<()> {
        slowly!(self, "start {path}");
        let node = self.node(path)?.clone();
        if !matches!(node.kind, Kind::Game | Kind::State) {
            return Poll::Ready(Err(Fault::NoGuest));
        }
        let title = node.name.rsplit_once('.').map_or(node.name.as_str(), |n| n.0).to_string();
        // A state of an open one.
        let title = path.strip_prefix("/open/").and_then(|p| p.split('/').next()).map_or(title, String::from);
        self.started.push(path.into());
        self.last = Some((title.clone(), path.into()));
        self.park();
        // One that is open keeps its number.
        self.ids = self.parked.iter().position(|p| p.1 == title).map_or(self.most + 1, |at| self.parked.remove(at).0);
        self.most = self.most.max(self.ids);
        self.guest = Some(Guest { id: self.ids, title, folder: "/c64".into(), frozen: false, frame: 1 });
        self.on_screen = true;
        for folder in ["/c64", "/c64/video", "/c64/disk", "/c64/states"] {
            self.put(folder, Kind::Folder, b"");
        }
        let mut memory = vec![0; 65536];
        memory[0x400..0x408].copy_from_slice(&[19, 3, 15, 18, 5, 32, 0x34, 0x32]);
        self.put("/c64/memory", Kind::File, &memory);
        self.put("/c64/video/border", Kind::Value, b"14");
        self.put("/c64/disk/scores.seq", Kind::File, b"AAA 100\rBBB 90\r");
        self.put("/c64/states/1", Kind::State, b"state");
        Poll::Ready(Ok(()))
    }

    fn start_with(&mut self, app: &str, words: &str) -> Answer<()> {
        let answer = self.start(app);
        if answer.is_ready()
            && let Some(last) = self.started.last_mut()
        {
            *last += &format!(" {words}");
        }
        answer
    }

    fn opened(&self) -> Vec<Open> {
        let one = |id, title: &str, front| Open { id, title: title.into(), what: "C64", folder: format!("/open/{title}"), front, whole: true };
        let front = self.guest.iter().filter(|_| !self.loading).map(|g| one(self.ids, &g.title, true));
        front.chain(self.parked.iter().rev().map(|(id, title)| one(*id, title, false))).collect()
    }

    fn bring(&mut self, id: u32) -> Answer<()> {
        slowly!(self, "bring {id}");
        let at = self.parked.iter().position(|p| p.0 == id).ok_or(Fault::NoGuest)?;
        let (id, title) = self.parked.remove(at);
        self.park();
        self.ids = id;
        self.guest = Some(Guest { id, title, folder: "/c64".into(), frozen: false, frame: 1 });
        self.on_screen = true;
        Poll::Ready(Ok(()))
    }

    fn save(&mut self, id: u32, place: u8) -> Answer<()> {
        slowly!(self, "save {id} {place}");
        let title = self.opened().into_iter().find(|o| o.id == id).ok_or(Fault::NoGuest)?.title;
        if !matches!(self.home, Where::Card | Where::Disk(_)) {
            return Poll::Ready(Err(Fault::NoCard));
        }
        if self.room < 1000 {
            return Poll::Ready(Err(Fault::Full));
        }
        for folder in ["/open".into(), format!("/open/{title}"), format!("/open/{title}/states")] {
            self.put(&folder, Kind::Folder, b"");
        }
        self.saved.push((title.clone(), place));
        self.put(&format!("/open/{title}/states/{place}"), Kind::State, b"state");
        Poll::Ready(Ok(()))
    }

    fn close(&mut self, id: u32) -> Result<(), Fault> {
        if self.guest.is_some() && id == self.ids {
            return self.end();
        }
        let at = self.parked.iter().position(|p| p.0 == id).ok_or(Fault::NoGuest)?;
        self.parked.remove(at);
        Ok(())
    }

    fn guest(&self) -> Option<Guest> {
        self.guest.clone().filter(|_| !self.loading)
    }

    fn is_changing(&self) -> bool {
        self.loading
    }

    fn crash(&mut self) -> Option<String> {
        self.crash.take()
    }

    fn guest_picture(&self) -> Option<Arc<Picture>> {
        let (width, height) = self.size;
        self.guest.as_ref().map(|g| Arc::new(Picture { width, height, pixels: vec![g.title.len() as u32; width * height] }))
    }

    fn freeze(&mut self) -> Result<(), Fault> {
        let guest = self.guest.as_mut().ok_or(Fault::NoGuest)?;
        (guest.frozen, self.on_screen) = (true, false);
        Ok(())
    }

    fn disks(&self) -> Option<Disks> {
        self.guest.as_ref().and(self.disks.clone())
    }

    fn options(&self) -> Vec<Choice> {
        self.options.clone()
    }

    fn set_option(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        self.options.iter_mut().find(|o| o.name == name).ok_or(Fault::NotFound)?.now = value;
        Ok(())
    }

    fn for_all(&self) -> Vec<Choice> {
        self.for_all.clone()
    }

    fn set_for_all(&mut self, name: &str, value: usize) -> Result<(), Fault> {
        self.for_all.iter_mut().find(|o| o.name == name).ok_or(Fault::NotFound)?.now = value;
        Ok(())
    }

    fn machines(&self) -> (Vec<&'static str>, Option<usize>) {
        self.machines.clone()
    }

    fn set_machine(&mut self, machine: usize) {
        self.machines.1 = Some(machine);
    }

    fn pad(&self, _: bool) -> Option<Pad> {
        self.pad.clone()
    }

    fn set_pad(&mut self, all: bool, line: &str) -> Result<(), Fault> {
        let what = line.split(' ').nth(1).unwrap_or("nothing");
        if what != "nothing" && !what.starts_with("key-") && !self.pad.as_ref().ok_or(Fault::NoGuest)?.does.contains(&what) {
            return Err(Fault::NotFound);
        }
        self.pads.push((all, line.into()));
        Ok(())
    }

    fn board(&self) -> Board {
        self.board
    }

    fn tone(&mut self, name: &'static str) {
        self.tones.push(name);
    }

    fn start_mode(&self) -> Option<&'static str> {
        self.real.as_ref().map_or(self.start, |r| r.0.settings.start)
    }

    fn set_start_mode(&mut self, name: Option<&str>) -> Result<(), Fault> {
        if let Some((menu, _)) = &mut self.real {
            return menu.start_with(name, 0).then_some(()).ok_or(Fault::NotFound);
        }
        self.start = name.map(|n| ["288p50", "576i50"].into_iter().find(|m| *m == n).ok_or(Fault::NotFound)).transpose()?;
        Ok(())
    }

    fn changed(&self) -> Vec<String> {
        self.real.as_ref().map_or(Vec::new(), |r| r.0.settings.lines(!self.is_crt))
    }

    fn reset(&mut self, new_disk: bool) -> Result<(), Fault> {
        self.guest.as_ref().ok_or(Fault::NoGuest)?;
        self.resets += if new_disk { 100 } else { 1 };
        Ok(())
    }

    fn insert_disk(&mut self, drive: usize, disk: Option<usize>) -> Result<(), Fault> {
        *self.disks.as_mut().filter(|d| disk.is_none_or(|n| n < d.count)).and_then(|d| d.drives.get_mut(drive)).ok_or(Fault::NotFound)? = disk;
        Ok(())
    }

    fn net(&mut self) -> &mut dyn Net {
        &mut *self.net
    }

    fn door(&mut self) -> &mut Door {
        &mut self.door
    }

    fn go_on(&mut self) -> Result<(), Fault> {
        let guest = self.guest.as_mut().filter(|g| g.frozen).ok_or(Fault::NoGuest)?;
        guest.frozen = false;
        self.on_screen = true;
        Ok(())
    }

    fn intro(&mut self) {
        self.intros += 1;
    }

    fn saver(&mut self, name: &'static str) {
        self.savers.push(name);
    }

    fn menus(&self) -> Menus {
        let app = |folder, title, for_files| bar::App { folder, title, for_files };
        let runs = self.guest.is_some();
        Menus { apps: vec![app("ringlet", "Ringlet", false), app("player", "Music player", true)], app: None, states: runs, port: runs.then_some(2 - self.players as u8), players: self.players, disks: self.disks.is_some(), options: !self.options.is_empty(), machines: false, buttons: false, hurry: runs.then_some(false) }
    }

    fn playing(&self) -> Option<Playing> {
        self.playing.clone()
    }

    fn strain(&self) -> Option<&'static str> {
        self.strain
    }

    fn wish(&mut self, wish: Wish) {
        match wish {
            Wish::ToShell if self.guest.is_some() => self.freeze(),
            Wish::End => _ = self.end(),
            Wish::Pause => self.playing.iter_mut().for_each(|p| p.paused = !p.paused),
            Wish::Overlay => self.overlay ^= true,
            _ => (),
        }
        self.wishes.push(wish);
    }

    fn overlay(&self) -> bool {
        self.overlay
    }

    fn receive(&mut self, on: bool) {
        self.receives = on;
    }

    fn receiving(&self) -> Option<String> {
        self.receives.then(|| "Waiting for a picture at 192.0.2.17.".into())
    }

    fn end(&mut self) -> Result<(), Fault> {
        self.guest.take().ok_or(Fault::NoGuest)?;
        self.on_screen = false;
        self.nodes.retain(|p, _| !p.starts_with("/c64"));
        Ok(())
    }

    fn last_game(&self) -> Option<(String, String)> {
        self.last.clone()
    }

    fn setting(&self, name: &str) -> Option<Setting> {
        self.real.as_ref().map_or_else(|| self.values.get(name).copied(), |r| r.0.settings.setting(name, !self.is_crt || r.0.is_by_file()))
    }

    fn set(&mut self, name: &str, value: i32) -> Result<(), Fault> {
        if self.real.is_some() {
            let s = self.setting(name).ok_or(Fault::NotFound)?;
            assert!((s.min..=s.max).contains(&value));
        }
        if let Some((menu, _)) = &mut self.real {
            menu.change(0, |s| (flyback_menu::Knob::of(name).unwrap().set)(s, value));
            return Ok(());
        }
        let s = self.values.get_mut(name).ok_or(Fault::NotFound)?;
        assert!((s.min..=s.max).contains(&value));
        s.value = value;
        Ok(())
    }

    fn sound(&mut self, event: Event, trial: bool) {
        self.sounds.push((event, trial));
    }

    fn play(&mut self, voice: Box<dyn Voice>) -> bool {
        self.voice = Some(voice);
        true
    }

    fn settings(&self) -> &'static [&'static str] {
        if self.real.is_some() { &flyback_menu::KNOB_NAMES } else { &["volume", "keyboard", "brightness", "scanlines", "drive-sound", "show-mode", "status"] }
    }

    fn modes(&self) -> (Vec<(&'static str, u32)>, Option<usize>) {
        if let Some((menu, on)) = &self.real {
            let all = menu.list_modes(self.outputs().0);
            let now = all.iter().position(|m| m.1 == *on);
            return (all.into_iter().map(|m| (m.0, 5000)).collect(), now);
        }
        (vec![("288p50", 5008), ("576i50", 5000)], Some(0))
    }

    fn geometry(&self, mode: Option<&str>, pc: bool) -> Option<Geometry> {
        if let Some((menu, on)) = &self.real {
            let mode = mode.map_or(Some(*on), |name| Some(menu.list_modes(true).into_iter().find(|m| m.0 == name)?.1))?;
            return Some(menu.settings.geometry(mode, mode == *on, pc));
        }
        let mode = ["288p50", "576i50"].into_iter().find(|m| mode.is_none_or(|name| *m == name))?;
        let (place, shape) = self.geometry.get(mode)?;
        let is_on = mode == "288p50";
        Some(Geometry { mode, is_on, values: if !pc { place.to_vec() } else if is_on { shape.to_vec() } else { Vec::new() } })
    }

    fn set_geometry(&mut self, mode: Option<&str>, pc: bool, values: &[i16]) -> Result<Vec<i16>, Fault> {
        if let Some((menu, on)) = &mut self.real {
            let mode = mode.map_or(*on, |name| menu.list_modes(true).into_iter().find(|m| m.0 == name).unwrap().1);
            return if pc { menu.set_shape(mode, values.try_into().unwrap(), 0).map(|v| v.to_vec()) } else { menu.set_place(mode, mode == *on, values.try_into().unwrap(), 0).map(|v| v.to_vec()) }.map_err(Fault::Other);
        }
        let (place, shape) = self.geometry.get_mut(mode.unwrap_or("288p50")).ok_or(Fault::NotFound)?;
        if pc {
            shape.copy_from_slice(values);
            return Ok(values.to_vec());
        }
        if values[0] > 40 {
            return Err(Fault::Other("x goes no further than +40".into()));
        }
        *place = [values[0], values[1], values[2] / 2 * 2, values[3] / 2 * 2];
        Ok(place.to_vec())
    }

    fn shows_pc(&self) -> bool {
        self.shows_pc
    }

    fn outputs(&self) -> (bool, bool) {
        (true, !self.is_crt)
    }

    fn now(&self) -> u64 {
        NOW
    }

    fn zone(&self) -> Zone {
        self.real.as_ref().map_or(self.zone, |r| r.0.settings.zone)
    }

    fn set_zone(&mut self, zone: Zone) {
        match &mut self.real {
            Some((menu, _)) => menu.change(0, |s| s.zone = zone),
            None => self.zone = zone,
        }
    }
}

/// Shell and world together, as the main loop has them.
pub struct Desk {
    pub shell: Shell,
    pub world: Fake,
    pub columns: usize,
    pub now: u64,
    /// What else the main loop does in each turn.
    pub after: Option<fn(&mut Fake, u64)>,
}

impl Desk {
    pub fn new(world: Fake, folder: &str, columns: usize) -> Self {
        // Nobody comes back for what was asked before.
        let world = Fake { alone: true, waits: Default::default(), ..world };
        let mut desk = Self { shell: Shell::new(Layout::German, folder), world, columns, now: 0, after: None };
        // Without the compiler's best each call needs many times as much: the tests have threads for that.
        if cfg!(debug_assertions) {
            desk.shell.set_stack(100 << 20);
        }
        desk.settle();
        desk
    }

    pub fn turn(&mut self) {
        self.now += 1000;
        if let Some(voice) = &mut self.world.voice
            && !(0..48).all(|_| voice.next().is_some())
        {
            self.world.voice = None;
        }
        self.shell.time(self.now);
        self.shell.turn(&mut self.world, self.columns);
        if let Some(after) = self.after {
            after(&mut self.world, self.now);
        }
    }

    /// Until nothing happens any more, or a question is open.
    pub fn settle(&mut self) {
        let mut quiet = 0;
        for _ in 0..200_000 {
            let before = (self.shell.transcript().version, self.world.asked);
            self.turn();
            quiet = if (self.shell.transcript().version, self.world.asked) == before { quiet + 1 } else { 0 };
            if quiet > 60 {
                return;
            }
        }
        panic!("never ends");
    }

    /// Types the line, runs it, and gives what the last block says.
    pub fn run(&mut self, line: &str) -> String {
        self.shell.text(line);
        self.shell.text("\n");
        self.settle();
        self.last()
    }

    pub fn press(&mut self, usage: u8) {
        self.shell.key(usage, true);
        self.shell.key(usage, false);
        self.settle();
    }

    pub fn push(&mut self, button: Button) {
        self.shell.button(button, true);
        self.shell.button(button, false);
        self.settle();
    }

    pub fn last(&self) -> String {
        self.shell.transcript().blocks.last().map_or(String::new(), |b| parts(&b.parts, self.columns))
    }

    /// What can be chosen in the menu that is open.
    pub fn menu(&self) -> Vec<&str> {
        let open = self.shell.transcript().bar.open.as_ref();
        open.into_iter().flat_map(|o| &o.entries).filter(|e| e.kind == bar::Kind::Choice).map(|e| &*e.name).collect()
    }

    /// Its title, and what is marked in it.
    pub fn marked(&self) -> (&str, &str) {
        let bar = &self.shell.transcript().bar;
        bar.open.as_ref().map_or(("", ""), |o| (&*bar.titles[o.title], o.mark.map_or("", |m| &*o.entries[m].name)))
    }

    /// Name of what has the focus.
    pub fn focus(&self) -> Option<String> {
        let t = self.shell.transcript();
        let f = t.focus?;
        Some(match &t.blocks[f.block].parts[f.part] {
            Part::Items(items) => items[f.choice].name.clone(),
            Part::Buttons(names) => names[f.choice].clone(),
            Part::Slider { name, value, .. } => format!("{name} {value}"),
            Part::Guest { title, .. } => title.clone(),
            Part::Page(_) => "the text".into(),
            Part::Cells(_) => "the screen".into(),
            Part::Text(_) => panic!("text has the focus"),
        })
    }
}

pub fn flat(line: &Line) -> String {
    line.iter().map(|s| s.text.as_str()).collect::<String>().trim_end().into()
}

/// An answer as text.
pub fn parts(parts: &[Part], columns: usize) -> String {
    let mut all = Vec::new();
    for part in parts {
        match part {
            Part::Text(lines) => all.extend(lines.iter().map(flat)),
            Part::Items(items) => {
                for row in items.chunks(grid_columns(items, columns)) {
                    let names = row.iter().map(|i| if i.note.is_empty() { i.name.clone() } else { format!("{} ({})", i.name, i.note) });
                    all.push(names.collect::<Vec<_>>().join(", "));
                }
            }
            Part::Slider { name, value, min, max } => all.push(format!("{name} {min}--{value}--{max}")),
            Part::Cells(cells) => all.extend((0..cells.rows).map(|r| cells.text(r))),
            Part::Page(page) => {
                all.extend(page.rows.iter().map(|r| format!("|{}", flat(&r.line))));
                all.extend(page.status.iter().map(|l| format!("={}", flat(l))));
            }
            Part::Buttons(names) => all.push(format!("<{}>", names.join("> <"))),
            Part::Guest { title, stands, lines } => {
                let words = lines.iter().map(flat).collect::<Vec<_>>().join(" / ");
                all.push(format!("({title}{}{}{words})", if *stands == Stands::Here { "" } else { ", still" }, if words.is_empty() { "" } else { ": " }));
            }
        }
    }
    all.join("\n")
}

pub fn whole(t: &Transcript, columns: usize) -> String {
    let mut all = String::new();
    for b in &t.blocks {
        if let Some(typed) = &b.typed {
            all += &format!("{} {typed}\n", b.folder);
        }
        all += &parts(&b.parts, columns);
        all += if b.parts.is_empty() { "" } else { "\n" };
    }
    all + &format!("{} {}", t.folder, t.typing)
}

/// So many blocks with a file system in them, and a file.
pub fn made(blocks: u64, line: &[&str], file: &str) -> Vec<u8> {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path: std::path::PathBuf = std::env::temp_dir().join(format!("part-{}-{}", std::process::id(), MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::File::create(&path).unwrap().set_len(blocks * 512).unwrap();
    let tool = |line: &[&str]| {
        let out = std::process::Command::new(line[0]).args(&line[1..]).env("PATH", "/usr/sbin:/sbin:/usr/bin:/bin").env("MTOOLS_SKIP_CHECK", "1").output().unwrap_or_else(|e| panic!("{line:?}: {e}"));
        assert!(out.status.success(), "{line:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    let name = path.to_str().unwrap();
    tool(&[line, &[name]].concat());
    if !file.is_empty() {
        let (from, to) = (format!("{name}.txt"), format!("::{file}"));
        std::fs::write(&from, vec![b'x'; 300_000]).unwrap();
        tool(&["mcopy", "-i", name, &from, &to]);
        std::fs::remove_file(from).unwrap();
    }
    let all = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    all
}

/// A disk of so many blocks with these partitions: type, first block, what is in it.
pub fn disk(blocks: u64, parts: &[(u8, u64, &[u8])]) -> Vec<u8> {
    let mut all = vec![0; blocks as usize * 512];
    for (i, (kind, from, data)) in parts.iter().enumerate() {
        let e = 446 + 16 * i;
        all[e + 4] = *kind;
        all[e + 8..e + 12].copy_from_slice(&(*from as u32).to_le_bytes());
        all[e + 12..e + 16].copy_from_slice(&(data.len() as u32 / 512).to_le_bytes());
        all[*from as usize * 512..][..data.len()].copy_from_slice(data);
    }
    all[510..512].copy_from_slice(&[0x55, 0xAA]);
    all
}
