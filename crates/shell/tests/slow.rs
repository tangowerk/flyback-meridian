//! The screen of the device as a terminal with a slow line.

mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Kind, Limit, Part, Tick};
use luneo_beam_shell::{Button, Key};

const SPEED: u32 = 30;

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
            if self.limit.is_none() && !self.d.shell.is_busy() {
                return ms;
            }
            self.go(1);
        }
        panic!("never there");
    }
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
    // A text on the whole screen, one that somebody writes, a question, and what somebody elsewhere wants.
    for line in ["less long.txt", "edit long.txt"] {
        t.enter(line);
        assert_eq!(t.limit, None, "{line}");
        t.d.shell.press_key(Key::Escape, false, false, false);
        t.d.shell.text("q");
        t.d.settle();
        t.d.shell.press_key(Key::Ctrl('c'), false, true, false);
        t.go(100);
        t.wait();
    }
    let mut t = Tube::new(80);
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
