//! The screen of the device as a terminal with a slow line.

mod common;
#[path = "../../story/tests/common/mod.rs"]
mod stories;

use common::{Desk, Fake, flat};
use flyback_home::{Kind, Limit, Part, Tick, World};
use flyback_shell::{Button, Key};

const SPEED: u32 = 30;
const PAGE_DOWN: u8 = 0x4E;
const DOWN: u8 = 0x51;
const END: u8 = 0x4D;
const CTRL: u8 = 0xE0;
const S: u8 = 0x16;

struct Tube {
    d: Desk,
    limit: Option<Limit>,
    ticks: Vec<Tick>,
}

impl Tube {
    fn new(columns: usize) -> Self {
        let mut w = Fake::new();
        let long: String = (0..300).map(|n| format!("line {n}\n")).collect();
        w.put("/home/long.txt", Kind::File, long.as_bytes());
        w.put("/games/Moves.z3", Kind::Game, &stories::moves());
        w.put("/home/short.txt", Kind::File, b"twenty letters here.\nand ten...\n");
        let mut t = Self { d: Desk::new(w, "/home", columns), limit: None, ticks: Vec::new() };
        t.go(1);
        t.ticks.clear();
        t
    }

    /// So many milliseconds.
    fn go(&mut self, ms: usize) {
        for _ in 0..ms {
            self.d.turn();
            self.limit = self.d.shell.slowly(SPEED);
            self.ticks.extend(self.d.shell.take_tick());
        }
    }

    fn enter(&mut self, line: &str) {
        self.d.shell.text(line);
        self.d.shell.text("\n");
        self.go(100);
    }

    /// Until all of it is there. Returns how long it took, in milliseconds.
    fn wait(&mut self) -> usize {
        for ms in 0..100_000 {
            if self.limit.is_none() && self.d.shell.coming().is_none() && (self.d.shell.is_writing() || !self.d.shell.is_busy()) {
                return ms;
            }
            self.go(1);
        }
        panic!("never there");
    }

    /// The rows of the program in front: as they are, and as the screen has them.
    fn rows(&self) -> (Vec<String>, Vec<String>) {
        let rows = |part: &Part| match part {
            Part::Page(p) => p.rows.iter().map(|r| &r.line).chain(&p.status).map(flat).collect(),
            Part::Cells(c) => (0..c.rows).map(|r| c.text(r)).chain(c.status.iter().map(flat)).collect(),
            _ => Vec::new(),
        };
        let t = self.d.shell.transcript();
        let f = t.focus.expect("no program");
        let all = rows(&t.blocks[f.block].parts[f.part]);
        let shown = self.d.shell.coming().map_or(all.clone(), |c| {
            assert_eq!(c.place, f);
            rows(c.part)
        });
        (all, shown)
    }

    fn letters(&self) -> (usize, usize) {
        let (all, shown) = self.rows();
        let count = |rows: Vec<String>| rows.iter().flat_map(|r| r.chars()).filter(|c| *c != ' ').count();
        (count(all), count(shown))
    }

    /// Of the keyboard at the device.
    fn key(&mut self, usage: u8) {
        self.d.shell.key(usage, true);
        self.d.shell.key(usage, false);
    }
}

#[test]
fn programs_come_letter_by_letter() {
    for columns in [40, 80] {
        for line in ["less long.txt", "edit long.txt", "vi long.txt", "mc", "run moves"] {
            let mut t = Tube::new(columns);
            t.enter(line);
            t.go(900);
            let (all, shown) = t.letters();
            // 30 letters a second, and the ways between them.
            assert!(all > 30 && (10..=30).contains(&shown), "{line}: {shown} of {all}");
            assert!(t.ticks.iter().filter(|t| matches!(t, Tick::Letter(_))).count() + 5 > shown, "{line}: {:?}", t.ticks);
            let (all, shown) = t.rows();
            let last = shown.iter().rposition(|r| !r.is_empty()).unwrap();
            assert_eq!(all[..last], shown[..last], "{line}: not in the order one reads");
            let ms = t.wait();
            assert!((300..90_000).contains(&ms), "{line}: {ms}");
            assert_eq!(t.rows().0, t.rows().1);
        }
    }
}

#[test]
fn a_key_shows_the_rest_of_a_program_and_does_what_it_does() {
    let mut t = Tube::new(80);
    t.enter("less long.txt");
    t.go(200);
    t.key(PAGE_DOWN);
    // All of the first page was there when the next one began to write over it.
    t.go(1);
    let (all, shown) = t.rows();
    assert!(all[0] != "line 0" && shown[1] == "line 1" && shown.last().unwrap().contains("Space"), "{all:?} {shown:?}");
    t.wait();
    // One line more: all others move at once.
    t.key(DOWN);
    t.go(1);
    let (all, shown) = t.rows();
    let rows = all.len() - 1;
    assert_eq!(all[..rows - 1], shown[..rows - 1]);
    assert!(shown[rows - 1].len() < 2 && all[rows - 1].starts_with("line"), "{shown:?}");
    // The wheel, too. The mouse alone is in no hurry.
    t.d.shell.wheel(-3);
    t.go(1);
    assert_eq!(t.rows().0[..rows - 3], t.rows().1[..rows - 3]);
    t.d.shell.text("q");
    t.go(5);
    assert!(!t.d.shell.is_writing() && t.d.shell.coming().is_none());
}

#[test]
fn whoever_types_in_a_program_sees_it_at_once() {
    for columns in [40, 80] {
        for line in ["edit new.txt", "run moves"] {
            let mut t = Tube::new(columns);
            t.enter(line);
            t.key(END);
            t.go(100);
            t.wait();
            t.ticks.clear();
            for c in ["n", "o", "r", "t", "h", " "] {
                t.d.shell.text(c);
                t.go(40);
                assert!(t.d.shell.coming().is_none(), "{line} {c}");
            }
            assert_eq!(t.ticks, [Tick::Key; 6], "{line}");
        }
    }
}

#[test]
fn nothing_typed_into_a_slow_program_is_lost() {
    let mut t = Tube::new(40);
    t.enter("edit new.txt");
    let words = "all of this is typed much faster than it could come";
    for c in words.split_inclusive(|_| true) {
        t.d.shell.text(c);
        t.go(3);
    }
    t.d.shell.key(CTRL, true);
    t.key(S);
    t.d.shell.key(CTRL, false);
    t.go(200);
    assert_eq!(t.d.world.nodes["/home/new.txt"].data, words.as_bytes());
}

#[test]
fn who_sits_elsewhere_isnt_held_up() {
    let mut t = Tube::new(80);
    for c in "less long.txt\n".chars() {
        t.d.shell.press_key(if c == '\n' { Key::Enter } else { Key::Char(c) }, false, false, false);
    }
    t.go(100);
    assert!(t.d.shell.is_writing() && t.d.shell.coming().is_none());
    // What they see is the transcript, which has everything whoever began it.
    let mut t = Tube::new(80);
    t.enter("less long.txt");
    assert!(t.d.shell.coming().is_some() && t.rows().0[3] == "line 3");
}

#[test]
fn the_computer_in_the_cellar_writes_by_itself() {
    let mut t = Tube::new(80);
    t.enter("wopr");
    for _ in 0..3000 {
        t.go(1);
        assert!(t.d.shell.coming().is_none());
    }
    assert!(t.d.shell.is_writing(), "{}", t.d.last());
}

#[test]
fn letters_come_one_after_the_other() {
    let mut t = Tube::new(80);
    t.enter("cat short.txt");
    // The command is over long before its text is there.
    assert!(!t.d.shell.is_busy() && t.limit.is_some());
    let first = t.limit.unwrap();
    t.go(300);
    let then = t.limit.unwrap();
    assert_eq!((first.block, first.line), (then.block, 0));
    assert!((8..=10).contains(&(then.letters - first.letters)), "{first:?} {then:?}");
    // 30 letters at 30 a second, and the way back.
    let ms = 400 + t.wait();
    assert!((900..1300).contains(&ms), "{ms}");
    assert_eq!(t.ticks.iter().filter(|t| matches!(t, Tick::Line)).count(), 1);
    assert!(t.ticks.iter().filter(|t| matches!(t, Tick::Letter(_))).count() > 20);
    t.go(100);
    assert_eq!(t.limit, None);
}

#[test]
fn any_key_shows_the_rest() {
    for how in 0..4 {
        let mut t = Tube::new(80);
        t.enter("cat long.txt");
        t.go(1000);
        assert!(t.limit.is_some());
        match how {
            0 => t.d.shell.text("x"),
            1 => t.d.push(Button::Up),
            2 => t.d.shell.wheel(1),
            _ => t.d.shell.text("cat short.txt\n"),
        }
        t.go(1);
        if how < 3 {
            assert_eq!(t.limit, None, "{how}");
            // The next answer comes slowly again.
            t.d.shell.press_key(Key::Ctrl('c'), false, true, false);
            t.enter("cat short.txt");
        }
        t.go(100);
        assert!(t.limit.is_some_and(|l| l.block + 1 == t.d.shell.transcript().blocks.len()), "{how}: {:?}", t.limit);
    }
}

#[test]
fn work_is_as_fast_as_ever() {
    let mut t = Tube::new(80);
    t.enter("cat long.txt > copy.txt; for i in 1 2 3; do cat long.txt; done | wc -l");
    let mut turns = 0;
    while t.d.shell.is_busy() {
        t.go(1);
        turns += 1;
    }
    assert!(turns < 1000, "{turns}");
    assert!(t.d.world.has("/home/copy.txt"));
}

#[test]
fn what_is_no_answer_is_there_at_once() {
    let mut t = Tube::new(80);
    // A question, and what somebody elsewhere wants.
    t.enter("rm short.txt");
    assert!(matches!(t.d.shell.transcript().blocks.last().unwrap().parts.last(), Some(Part::Buttons(_))));
    assert_eq!(t.limit, None);
    let mut t = Tube::new(80);
    assert!(t.d.shell.exec("cat long.txt"));
    t.go(300);
    assert_eq!(t.limit, None);
}

#[test]
fn names_come_in_rows() {
    let mut t = Tube::new(40);
    t.enter("ls");
    let limit = t.limit.unwrap();
    assert!(matches!(t.d.shell.transcript().blocks[limit.block].parts[limit.part], Part::Items(_)));
    let ms = t.wait();
    assert!((500..10_000).contains(&ms), "{ms}");
}

#[test]
fn more_than_the_shell_keeps_doesnt_confuse_it() {
    let mut t = Tube::new(80);
    t.enter("i=0; while [ $i -lt 40 ]; do cat long.txt; i=$((i+1)); done");
    t.go(20_000);
    let l = t.limit.unwrap();
    assert!(l.block < t.d.shell.transcript().blocks.len());
    t.d.shell.text("clear\n");
    t.go(500);
    assert_eq!(t.wait(), 0);
}

#[test]
fn typing_ticks_and_isnt_held_up() {
    let mut t = Tube::new(80);
    t.d.shell.text("a");
    t.go(1);
    assert_eq!((t.ticks.as_slice(), t.d.shell.transcript().typing.as_str()), (&[Tick::Key][..], "a"));
    // Nothing is said, nothing ticks.
    t.go(1000);
    assert_eq!(t.ticks.len(), 1);
}

#[test]
fn a_guest_that_comes_back_to_the_end_is_written_there() {
    let mut t = Tube::new(80);
    t.enter("run /games/c64/Galaga.d64");
    t.d.world.freeze();
    t.wait();
    // What the shell says by itself doesn't keep the line of the game where it is: that one comes down to the end, with a smaller number than what was said.
    t.d.shell.tell("Krakout.d64 is in /games/c64 now, and started");
    while t.d.world.start("/games/c64/Krakout.d64").is_pending() {}
    t.go(300);
    assert!(t.limit.is_some(), "that is written already");
    t.d.world.bring_now("Galaga");
    t.go(100);
    t.d.world.freeze();
    t.wait();
    let blocks = &t.d.shell.transcript().blocks;
    assert!(blocks.last().unwrap().typed.as_deref().is_some_and(|l| l.starts_with("run")), "{blocks:?}");
    t.enter("echo and on");
    t.wait();
    assert_eq!(t.d.last(), "and on");
}
