//! Beam's side of `control` in a made-up world.
#[path = "../../shell/tests/common/mod.rs"]
mod common;

use common::Fake;
use luneo_beam_control::{Answer, Ask, Nonsense, take, unpack};
use luneo_beam_home::{Known, Layout, World};
use luneo_beam_remote::{Control, Scene, Stage, Step};
use std::cell::Cell;

struct Desk {
    page: usize,
    pixels: Vec<u32>,
    steps: Vec<Step>,
    holds: bool,
    paused: Option<u64>,
}

impl Stage for Desk {
    fn scene(&self) -> Scene {
        Scene::Shell
    }

    fn menu(&self) -> bool {
        false
    }

    fn keyboard(&self) -> Layout {
        Layout::French
    }

    fn size(&self) -> (usize, usize) {
        (320, 200)
    }

    fn page(&self) -> usize {
        self.page
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        out.copy_from_slice(&self.pixels[y * 320..][..320]);
    }

    fn act(&mut self, step: Step) {
        self.steps.push(step);
        self.holds = matches!(step, Step::Key(_, true));
    }

    fn holds(&self) -> bool {
        self.holds
    }

    fn release(&mut self) {
        self.holds = false;
    }

    fn paused(&self) -> Option<u64> {
        self.paused
    }
}

struct Test {
    control: Control,
    world: Fake,
    desk: Desk,
    now: Cell<u64>,
}

impl Test {
    fn new() -> Self {
        let desk = Desk { page: 0, pixels: vec![7; 320 * 200], steps: vec![], holds: false, paused: None };
        Self { control: Control::default(), world: Fake::new(), desk, now: Cell::new(1) }
    }

    fn ask(&mut self, ask: Ask) {
        self.control.feed(&ask.write());
    }

    /// One turn, and the answer if it came.
    fn turn(&mut self) -> Option<Answer> {
        let clock = || {
            self.now.set(self.now.get() + 10);
            self.now.get()
        };
        self.control.turn(&mut self.world, &mut self.desk, &clock).unwrap();
        self.now.set(self.now.get() + 1000);
        let mut all = vec![];
        loop {
            let piece = self.control.say();
            if piece.is_empty() {
                break;
            }
            assert!(piece.len() <= 16 << 10);
            all.extend(piece);
        }
        take(&mut all, 1 << 24).unwrap().map(|m| Answer::read(&m).unwrap())
    }

    fn answer(&mut self) -> Answer {
        (0..100_000).find_map(|_| self.turn()).expect("an answer")
    }
}

#[test]
fn a_picture_is_whole() {
    let mut t = Test::new();
    assert_eq!((t.turn(), t.control.looked), (None, false));
    t.ask(Ask::Picture);
    assert_eq!(t.turn(), None);
    // No screen saver may come over what is looked at. Nobody has pressed anything, though.
    assert!(t.control.looked && !t.control.used);
    // Another page comes while the first one is packed.
    t.desk.page = 1;
    t.desk.pixels = (0..320 * 200).map(|i| (i * 77) & 0xFF_FFFF).collect();
    let Answer::Picture(320, 200, data) = t.answer() else { panic!() };
    assert_eq!(unpack(&data, 320 * 200), Some(t.desk.pixels.clone()));
    // One that changes all the time comes, too.
    t.ask(Ask::Picture);
    loop {
        t.desk.page += 1;
        if let Some(answer) = t.turn() {
            assert!(matches!(answer, Answer::Picture(320, 200, _)));
            break;
        }
    }
}

#[test]
fn steps_come_in_time_and_in_their_order() {
    let mut t = Test::new();
    let steps = vec![Step::Key(4, true), Step::Rest(50), Step::Key(4, false), Step::Mouse(1, 2, 0)];
    t.ask(Ask::Act(steps.clone()));
    while t.desk.steps.is_empty() {
        assert_eq!(t.turn(), None);
    }
    assert!(t.control.used);
    let begin = t.now.get();
    assert_eq!(t.answer(), Answer::Done);
    assert!(t.now.get() - begin >= 50_000);
    assert_eq!(t.desk.steps, [steps[0], steps[2], steps[3]]);
    t.ask(Ask::Act(vec![Step::Rest(40_000), Step::Rest(40_000)]));
    assert!(matches!(t.answer(), Answer::No(_)));
}

#[test]
fn a_person_goes_first() {
    let mut t = Test::new();
    t.ask(Ask::Act(vec![Step::Key(4, true), Step::Rest(5000), Step::Key(5, true)]));
    while t.desk.steps.is_empty() {
        t.turn();
    }
    (t.desk.paused, t.desk.holds) = (Some(3_000_000), false);
    assert_eq!(t.answer(), Answer::Paused(3000, 2));
    t.ask(Ask::Bring(0));
    assert_eq!(t.answer(), Answer::Paused(3000, 0));
    t.desk.paused = None;
    // Something held from one question to the next: it hears that it isn't any more, once.
    t.ask(Ask::Act(vec![Step::Key(4, true)]));
    assert_eq!(t.answer(), Answer::Done);
    t.desk.holds = false;
    t.turn();
    t.ask(Ask::Act(vec![]));
    assert_eq!(t.answer(), Answer::Paused(0, 0));
    t.ask(Ask::Act(vec![]));
    assert_eq!(t.answer(), Answer::Done);
    // Held from before, and steps on their way: said once, not twice.
    t.ask(Ask::Act(vec![Step::Key(4, true)]));
    assert_eq!(t.answer(), Answer::Done);
    let before = t.desk.steps.len();
    t.ask(Ask::Act(vec![Step::Mouse(1, 0, 0), Step::Rest(5000), Step::Key(5, true)]));
    while t.desk.steps.len() == before {
        t.turn();
    }
    (t.desk.paused, t.desk.holds) = (Some(3_000_000), false);
    assert!(matches!(t.answer(), Answer::Paused(3000, _)));
    t.desk.paused = None;
    t.ask(Ask::Act(vec![]));
    assert_eq!(t.answer(), Answer::Done);
    // Whether another PC may come in is for people only.
    t.world.door().asks = Some(Known { key: [1; 32], print: String::new(), name: String::new() });
    t.ask(Ask::Act(vec![Step::Key(0x28, true)]));
    assert!(matches!(t.answer(), Answer::No(_)));
    assert!(!t.desk.steps.contains(&Step::Key(0x28, true)));
}

#[test]
fn letting_go_oneself_is_no_person() {
    let mut t = Test::new();
    // As a long hold comes in two questions, or a mouse that drags: down in one, up in the next, and then a rest.
    for after in [vec![], vec![Step::Rest(50)], vec![Step::Rest(50), Step::Key(4, true), Step::Rest(50), Step::Key(4, false), Step::Rest(50)]] {
        t.ask(Ask::Act(vec![Step::Key(4, true)]));
        assert_eq!(t.answer(), Answer::Done);
        t.ask(Ask::Act([vec![Step::Rest(50), Step::Key(4, false)], after].concat()));
        assert_eq!(t.answer(), Answer::Done);
        t.ask(Ask::Act(vec![Step::Key(5, true), Step::Key(5, false)]));
        assert_eq!(t.answer(), Answer::Done);
    }
}

#[test]
fn nothing_is_held_for_ever() {
    let mut t = Test::new();
    t.ask(Ask::Act(vec![Step::Key(4, true)]));
    t.answer();
    let end = t.now.get() + 60_000_000;
    while t.now.get() < end - 10_000 {
        t.now.set(t.now.get() + 5000);
        t.turn();
        assert!(t.desk.holds);
    }
    t.now.set(end + 10_000);
    t.turn();
    assert!(!t.desk.holds);
}

#[test]
fn waits_for_a_change_or_for_none() {
    let mut t = Test::new();
    t.ask(Ask::Wait { still: None, most: 500, spare: 0 });
    assert!(matches!(t.answer(), Answer::Waited(false, 500..600)));
    t.ask(Ask::Wait { still: None, most: 5000, spare: 0 });
    (0..100).for_each(|_| assert_eq!(t.turn(), None));
    (t.desk.pixels[5], t.desk.page) = (1, 1);
    assert!(matches!(t.answer(), Answer::Waited(true, 100..300)));
    // A cursor that blinks, and then a line that is written.
    t.ask(Ask::Wait { still: Some(300), most: 9000, spare: 1 });
    let begin = t.now.get();
    let answer = loop {
        let since = t.now.get() - begin;
        t.desk.pixels[5] = (since / 50_000 % 2) as u32;
        if since < 400_000 {
            t.desk.pixels[320 * 100..320 * 101].fill(since as u32 / 40_000);
        }
        t.desk.page += 1;
        if let Some(answer) = t.turn() {
            break answer;
        }
    };
    assert!(matches!(answer, Answer::Waited(true, 600..900)), "{answer:?}");
}

#[test]
fn tells_what_is_open() {
    let mut t = Test::new();
    t.ask(Ask::State);
    let Answer::State(state) = t.answer() else { panic!() };
    assert_eq!((state.scene, state.keyboard, state.games.len(), state.disks), (Scene::Shell, Layout::French as u8, 0, 0));
    t.ask(Ask::Bring(99));
    assert!(matches!(t.answer(), Answer::No(_)));
    t.ask(Ask::Insert { drive: 0, disk: Some(1) });
    assert!(matches!(t.answer(), Answer::No(_)));
    t.control.feed(&[1, 0, 0, 0, 77]);
    assert_eq!(t.control.turn(&mut t.world, &mut t.desk, &|| 0), Err(Nonsense));
}
