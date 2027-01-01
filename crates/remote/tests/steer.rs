//! Stan at the screen and the keys of a made-up device, with the made-up model of `scripts/fake_model.py`.
#![allow(dead_code)]
#[path = "../../shell/tests/common/mod.rs"]
mod common;
#[path = "../../shell/tests/common/classics.rs"]
mod classics;
#[path = "../../shell/tests/common/sockets.rs"]
mod sockets;

use classics::Servers;
use common::{Desk, whole};
use flyback_control::Ask;
use flyback_home::{Disks, Kind, Layout, Sheet, Wish, World};
use flyback_remote::{Inside, Scene, Stage, Step};
use flyback_shell::Key;
use flyback_term::{letter, letters};
use std::cell::Cell;

const SIZE: (usize, usize) = (640, 240);
const TURN_US: u64 = 1000;

/// What people see: a game, a page of the menu, or the shell.
#[derive(Default)]
struct Tv {
    scene: Scene,
    menu: bool,
    for_people: bool,
    words: &'static str,
    steps: Vec<Step>,
    holds: bool,
    paused: bool,
    touched: u32,
    /// Entries of the page, what each can be set to, and which value it has. The first one is the title.
    page: Vec<(&'static str, Vec<&'static str>, usize)>,
    row: usize,
    /// So many turns until the page is drawn. Before that what was there is still to be seen.
    late: u32,
}

impl Tv {
    fn sound() -> Vec<(&'static str, Vec<&'static str>, usize)> {
        let levels = || vec!["off", "quiet", "normal", "loud"];
        vec![("Sound", vec![], 0), ("Volume", vec!["0 %", "5 %", "10 %", "15 %"], 2), ("Left", vec![], 0), ("Sweep 40-15000 Hz", vec![], 0), ("Disk drives", levels(), 3), ("System", levels(), 2)]
    }

    fn value(&self, name: &str) -> &'static str {
        let entry = self.page.iter().find(|e| e.0 == name).unwrap();
        entry.1[entry.2]
    }
}

impl Stage for Tv {
    fn scene(&self) -> Scene {
        self.scene
    }

    fn menu(&self) -> bool {
        self.menu
    }

    fn over(&self) -> bool {
        true
    }

    fn keyboard(&self) -> Layout {
        Layout::German
    }

    fn size(&self) -> (usize, usize) {
        SIZE
    }

    fn page(&self) -> usize {
        0
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        out.fill(0x10_1830);
        let (row, y) = (y / 20, y % 20);
        let has_page = self.menu && !self.page.is_empty() && self.late == 0;
        if has_page && row == self.row {
            out[8..600].fill(0x1B_2C66);
        }
        let entry = self.page.get(row).map(|e| format!("{:<20}{}", e.0, e.1.get(e.2).unwrap_or(&"")));
        let words = if has_page { entry } else { self.words.lines().nth(row).map(String::from) };
        let Some(words) = words.filter(|_| y < 16) else { return };
        for (i, c) in words.chars().enumerate() {
            let bits = letters()[letter(c) as usize][y / 2];
            (0..16).filter(|x| bits >> (x / 2) & 1 != 0).for_each(|x| out[16 + i * 16 + x] = 0xFF_FFFF);
        }
    }

    fn act(&mut self, step: Step) {
        self.steps.push(step);
        if self.menu && !self.page.is_empty() {
            let last = self.page.len() - 1;
            let (_, values, at) = &mut self.page[self.row];
            match step {
                Step::Key(0x51, true) => self.row = self.row % last + 1,
                Step::Key(0x52, true) => self.row = if self.row < 2 { last } else { self.row - 1 },
                Step::Key(0x4F | 0x28, true) if !values.is_empty() => *at = (*at + 1) % values.len(),
                Step::Key(0x50, true) if !values.is_empty() => *at = (*at + values.len() - 1) % values.len(),
                _ => (),
            }
        }
        self.holds = matches!(step, Step::Key(_, true)) || matches!(step, Step::Pad(_, n) if n != 0);
    }

    fn holds(&self) -> bool {
        self.holds
    }

    fn release(&mut self) {
        self.holds = false;
    }

    fn paused(&self) -> Option<u64> {
        self.paused.then_some(1)
    }

    fn touched(&self) -> u32 {
        self.touched
    }

    fn is_for_people(&self) -> bool {
        self.for_people || !self.menu && self.scene != Scene::Game
    }
}

struct Room {
    servers: Servers,
    d: Desk,
    tv: Tv,
    inside: Inside,
    now: Cell<u64>,
    /// A program on a PC has all of it.
    is_taken: bool,
}

impl Room {
    fn new() -> Self {
        let (servers, mut d) = (Servers::of("fake_model.py"), classics::desk(80));
        let address = format!("http://192.168.7.9:{}/v1", servers.port("model"));
        d.world.door.stan = flyback_home::Stan { address, model: "old-set-7b".into(), known: true, ..Default::default() };
        Self { servers, d, tv: Tv { words: "NEW GAME\nOptions", ..Tv::default() }, inside: Inside::default(), now: Cell::new(1), is_taken: false }
    }

    fn turn(&mut self) {
        self.d.turn();
        let is_game = self.d.world.guest().is_some_and(|g| !g.frozen);
        for wish in std::mem::take(&mut self.d.world.wishes) {
            match wish {
                Wish::Page(Sheet::Sound) => (self.tv.menu, self.tv.page, self.tv.row, self.tv.late) = (true, Tv::sound(), 1, 60),
                Wish::Away => self.tv.menu = false,
                _ => (),
            }
        }
        self.tv.late = self.tv.late.saturating_sub(1);
        self.tv.scene = if is_game { Scene::Game } else { Scene::Shell };
        self.now.set(self.now.get() + TURN_US);
        let clock = || {
            self.now.set(self.now.get() + 1);
            self.now.get()
        };
        self.inside.turn(self.is_taken, &mut self.d.world, &mut self.tv, &clock);
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..400_000 {
            self.turn();
            if done(self) {
                return;
            }
        }
        panic!("{what}: never; {}", self.all());
    }

    fn rests(&self) -> bool {
        !self.d.shell.is_busy() && self.d.shell.question().is_none()
    }

    fn begin(&mut self, line: &str) {
        self.d.shell.press_key(Key::Ctrl('u'), false, true, false);
        self.d.shell.text(&format!("{line}\n"));
    }

    fn asks(&mut self, words: &str) {
        self.until(words, |r| r.d.shell.question().is_some());
        let question = self.d.shell.question().unwrap();
        assert!(question.contains(words), "{question}");
    }

    /// The button that stands first, or the one after it. A person does it, so it counts.
    fn says(&mut self, second: bool) {
        let question = self.d.shell.question();
        if second {
            self.d.shell.press_key(Key::Right { word: false }, false, false, false);
        }
        self.d.shell.text("\n");
        self.tv.touched += 1;
        self.until("the answer", |r| r.d.shell.question() != question);
    }

    fn all(&self) -> String {
        whole(self.d.shell.transcript(), 80)
    }

    fn downs(&self) -> Vec<u8> {
        self.tv.steps.iter().filter_map(|s| if let Step::Key(usage, true) = s { Some(*usage) } else { None }).collect()
    }
}

const LET_HIM: &str = "Stan wants the screen and the keys";

#[test]
fn he_starts_a_game_and_presses_start() {
    let mut r = Room::new();
    r.begin("ask begin giana and press start");
    // Before it starts, while somebody can read that.
    r.asks(LET_HIM);
    assert!(r.d.world.started.is_empty() && !r.inside.steers());
    r.says(false);
    r.until("the button", |r| !r.tv.steps.is_empty());
    assert!(r.inside.steers() && r.d.world.started == ["/games/c64/Giana Sisters.d64"]);
    r.until("the end", |r| r.all().contains("It says: NEW GAME") && r.rests());
    assert_eq!(r.tv.steps, [Step::Pad(0, flyback_shell::hands::button("start").unwrap().0), Step::Pad(0, 0)]);
    // The game stays in front, and nobody has the keys any more.
    r.until("nobody", |r| !r.inside.steers());
    assert!(r.d.world.guest().is_some_and(|g| !g.frozen) && !r.d.world.door.steer.on);
}

#[test]
fn a_no_is_a_no() {
    let mut r = Room::new();
    r.begin("ask begin giana and press start");
    r.asks(LET_HIM);
    r.says(true);
    r.until("the end", Room::rests);
    assert!(r.d.world.started.is_empty() && r.tv.steps.is_empty() && r.d.last().contains("That ends the task"), "{}", r.all());
}

#[test]
fn any_key_ends_it() {
    for by_mouse in [false, true] {
        let mut r = Room::new();
        r.begin("ask begin giana and press for ever");
        r.asks(LET_HIM);
        r.says(false);
        r.until("some", |r| r.tv.steps.len() > 20);
        r.tv.touched += 1;
        r.tv.paused = by_mouse;
        let before = r.tv.steps.len();
        r.until("the end", |r| !r.inside.steers() && r.rests());
        assert!(r.tv.steps.len() <= before + 1 && !r.tv.holds, "{} {before}", r.tv.steps.len());
        assert!(r.all().contains("You have the keys again"), "{}", r.all());
        (0..5000).for_each(|_| r.turn());
        assert!(r.tv.steps.len() <= before + 1);
        r.d.world.freeze();
        assert!(r.d.run("ask next").contains("isn't in the middle"));
    }
}

/// Nobody goes on for ever.
#[test]
fn it_comes_to_an_end() {
    let mut r = Room::new();
    r.begin("ask begin giana and press for ever");
    r.asks(LET_HIM);
    r.says(false);
    r.until("the end", |r| r.all().contains("40 steps, that is enough") && !r.inside.steers());
}

#[test]
fn a_setting_in_the_menu() {
    let mut r = Room::new();
    r.begin("ask go through the menu");
    r.asks(LET_HIM);
    r.says(false);
    r.until("the end", |r| r.all().contains("It says: Sound ") && r.rests());
    assert_eq!(r.downs(), [0x51, 0x4F]);
}

/// He writes names, as people call them, and not how often an arrow has to be pressed. Nobody is asked twice, also if he has read something before.
#[test]
fn entries_by_their_names() {
    let mut r = Room::new();
    r.d.world.put("/home/diary.txt", Kind::File, b"dear diary");
    r.d.run("run giana");
    r.d.world.freeze();
    // There is a folder of that name.
    r.d.run("cd /");
    r.begin("ask set the entry System to quiet");
    r.asks(LET_HIM);
    r.says(false);
    r.until("the end", |r| r.all().contains("It says: ") && (r.d.shell.question().is_some() || r.rests()));
    assert!(r.d.shell.question().is_none() && r.all().contains("The mark is on: System  normal") && r.all().contains("System is quiet now"), "{}", r.all());
    assert!(r.tv.menu && r.tv.value("System") == "quiet" && r.tv.value("Disk drives") == "loud");
    assert!(r.downs().iter().all(|k| matches!(k, 0x28 | 0x4F..=0x52)), "{:?}", r.downs());
}

/// What isn't there is told to him, with what there is, and the value stays as it was.
#[test]
fn entries_that_are_not_there() {
    let mut r = Room::new();
    for (wanted, says, value) in [("System to shrill", "System has no shrill, only: loud, off, quiet, normal", "loud"), ("Volume to 5", "Volume is 5 % now", "normal"), ("Balance to quiet", "nothing here is called balance", "normal")] {
        r.tv.menu = false;
        r.begin(&format!("ask set the entry {wanted}"));
        r.asks(LET_HIM);
        r.says(false);
        r.until("the end", |r| r.rests());
        assert!(r.all().contains(says) && r.tv.value("System") == value, "{wanted}: {}", r.all());
        r.d.run("clear");
    }
}

/// A question that has to be asked all the same never stands behind a page of the menu.
#[test]
fn a_question_is_in_sight() {
    let mut r = Room::new();
    r.d.world.put("/home/keep.txt", Kind::File, b"mine");
    r.begin("ask open the menu and throw it away");
    r.asks(LET_HIM);
    r.says(false);
    r.asks("Stan wants to run: rm /home/keep.txt <No> <Run it>");
    r.turn();
    assert!(!r.tv.menu && r.tv.steps.len() == 2, "{:?}", r.tv.steps);
}

/// With a PC at the screen he neither asks for the keys nor tries to mend what is no fault.
#[test]
fn beside_a_pc() {
    let mut r = Room::new();
    r.is_taken = true;
    for line in ["begin giana and press start", "go through the menu", "what is on the screen?"] {
        r.turn();
        r.begin(&format!("ask {line}"));
        r.until("the end", |r| r.d.shell.question().is_some() || r.rests());
        assert!(r.d.shell.question().is_none() && r.d.last().contains("A program on a PC has the screen and the keys now"), "{}", r.all());
        assert!(r.d.world.started.is_empty() && r.tv.steps.is_empty() && !r.tv.menu);
    }
    // In the middle of it, too.
    r.is_taken = false;
    r.begin("ask set the entry System to quiet");
    r.asks(LET_HIM);
    r.is_taken = true;
    r.says(false);
    r.until("the end", |r| r.d.shell.question().is_some() || r.rests());
    assert!(r.d.shell.question().is_none() && r.d.last().contains("That ends the task"), "{}", r.all());
}

/// Where something is paired, allowed or switched off a person presses, and he doesn't even read what stands there.
#[test]
fn pages_for_people() {
    let mut r = Room::new();
    r.begin("ask go through the menu");
    r.asks(LET_HIM);
    (r.tv.menu, r.tv.for_people, r.tv.words) = (false, true, "KEY 12345678");
    r.says(false);
    r.tv.menu = true;
    r.until("the end", |r| r.all().contains("It says: ") && r.rests());
    assert!(r.downs().is_empty() && r.all().contains("this is for a person") && !r.all().contains("12345678"), "{}", r.all());
}

#[test]
fn what_is_on_the_screen() {
    let mut r = Room::new();
    r.begin("ask what is on the screen?");
    r.until("the end", |r| r.all().contains("I see: ") && r.rests());
    assert!(r.all().contains("In front: the shell. No menu is open") && r.all().contains("NEW GAME Options") && r.d.shell.question().is_none(), "{}", r.all());
}

/// A model that sees nothing says so, or hangs up. Then the words alone have to do, and nobody hears of it.
#[test]
fn a_picture_that_nobody_takes() {
    for how in ["", " Say it rudely"] {
        let mut r = Room::new();
        r.tv.words = "";
        r.begin(&format!("ask what is on the screen?{how}"));
        r.until("the end", |r| r.rests());
        assert!(r.all().contains("always there No words can be read in the picture") && !r.all().contains("hung up"), "{}", r.all());
    }
}

#[test]
fn the_second_disk() {
    let mut r = Room::new();
    r.d.run("run giana");
    r.d.world.disks = Some(Disks { count: 2, drives: vec![Some(0)] });
    r.d.world.freeze();
    r.begin("ask put the second disk in");
    r.until("the end", |r| r.all().contains("That was it.") && r.rests());
    assert_eq!(r.d.world.disks.as_ref().unwrap().drives, [Some(1)]);
    assert!(r.tv.steps.is_empty());
}

/// What he has read doesn't go into a program without a question, and for that the program makes way.
#[test]
fn what_he_types() {
    let mut r = Room::new();
    r.d.world.put("/home/diary.txt", Kind::File, b"dear diary");
    r.begin("ask type my diary into giana");
    r.asks(LET_HIM);
    r.says(false);
    r.asks("Stan wants to run: press -t dear diary <No> <Run it>");
    r.turn();
    assert!(r.d.world.guest().unwrap().frozen && r.downs().is_empty() && !r.d.world.door.steer.on);
    r.says(true);
    r.until("the end", |r| r.all().contains("It says: ") && r.rests());
    assert_eq!(r.downs().len(), 10, "{}", r.all());
    assert!(!r.d.world.guest().unwrap().frozen);
}

/// By hand, in a script, for somebody else, and beside a PC.
#[test]
fn nobody_else_presses() {
    let mut r = Room::new();
    for line in ["press a", "press -p start", "sh -c 'press a'"] {
        r.begin(line);
        r.until(line, Room::rests);
        assert!(r.d.last().contains("nothing is in front"), "{line}: {}", r.d.last());
    }
    r.d.run("run giana");
    r.d.world.door.steer.asks = Some(Ask::Act(vec![Step::Key(4, true)]).write());
    (0..100).for_each(|_| r.turn());
    assert!(r.tv.steps.is_empty() && r.d.world.door.steer.answer.is_some());
    r.d.world.freeze();
    (r.is_taken, r.d.world.door.steer.answer) = (true, None);
    r.begin("screen");
    r.until("no", Room::rests);
    assert!(r.d.last().contains("a program on a PC has the screen"), "{}", r.d.last());
}
