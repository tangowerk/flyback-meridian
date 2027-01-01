//! Copying and pasting: what is marked with the mouse, and what the line, a text and `clip` do with it.
mod common;

use common::{Desk, Fake};
use flyback_home::{Part, Place, Point, Touch};

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const C: u8 = 0x06;
const V: u8 = 0x19;
const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;

fn at(block: usize, part: usize, line: usize, at: usize) -> Touch {
    Touch { edge: Point { block, part, line, at }, letter: at }
}

fn typed(at: usize) -> Touch {
    self::at(Point::TYPING, 0, 0, at)
}

impl Desk {
    /// Down at the first, over the others, and up.
    fn drags(&mut self, way: &[Touch]) {
        self.shell.grab(Some(way[0]), None, None);
        for t in way {
            self.shell.pull(Some(*t), None, 0);
            self.turn();
        }
        self.shell.let_go();
        self.settle();
    }

    /// Long enough that the next click is the first again.
    fn pause(&mut self) {
        self.now += 1_000_000;
        self.turn();
    }

    fn clip(&mut self) -> String {
        self.run("clip")
    }

    fn with(&mut self, held: &[u8], usage: u8) {
        held.iter().for_each(|k| self.shell.key(*k, true));
        self.press(usage);
        held.iter().for_each(|k| self.shell.key(*k, false));
        self.settle();
    }

    fn typing(&self) -> &str {
        &self.shell.transcript().typing
    }

    /// The last block, and its first text.
    fn text(&self) -> usize {
        self.shell.transcript().blocks.len() - 1
    }
}

fn desk() -> Desk {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    d.run("clear");
    d.run("printf 'echo one\\necho two /a-b.c, x\\nlast\\n'");
    d
}

#[test]
fn marks_and_copies() {
    let mut d = desk();
    let b = d.text();
    // From the left to the right, and over lines from below to above.
    d.drags(&[at(b, 1, 0, 1), at(b, 1, 0, 4)]);
    assert_eq!(d.shell.transcript().marked, Some((at(b, 1, 0, 1).edge, at(b, 1, 0, 4).edge)));
    assert_eq!(d.clip(), "cho");
    d.drags(&[at(b, 1, 2, 2), at(b, 1, 1, 3), at(b, 1, 0, 5)]);
    assert_eq!(d.clip(), "one\necho two /a-b.c, x\nla");
    // To and fro: what is marked follows the pointer.
    d.drags(&[at(b, 1, 1, 5), at(b, 1, 2, 4), at(b, 1, 1, 8)]);
    assert_eq!(d.clip(), "two");
    // A click alone copies nothing, and takes the mark away.
    d.drags(&[at(b, 1, 0, 1), at(b, 1, 0, 4)]);
    d.pause();
    d.drags(&[at(b, 1, 0, 2)]);
    assert_eq!(d.shell.transcript().marked, None);
    assert_eq!(d.clip(), "cho");
    // Through the transcript into the line.
    d.shell.text("abc");
    d.settle();
    let last = d.text();
    d.drags(&[typed(5), at(last, 0, 0, 0)]);
    d.with(&[CTRL], C);
    assert_eq!(d.shell.transcript().marked, None, "keys take it away");
    assert_eq!(d.clip(), "~ clip\ncho\n~ abc");
}

#[test]
fn words_and_lines() {
    let mut d = desk();
    let b = d.text();
    for (clicks, letter, copied) in [(2, 11, "/a-b.c"), (3, 11, "echo two /a-b.c, x"), (2, 15, ",")] {
        d.pause();
        for _ in 0..clicks {
            d.shell.grab(Some(at(b, 1, 1, letter)), None, None);
            d.shell.let_go();
            d.turn();
        }
        assert_eq!(d.clip(), copied);
    }
    // The second click is held: by words.
    d.pause();
    d.shell.grab(Some(at(b, 1, 1, 6)), None, None);
    d.shell.let_go();
    d.turn();
    d.drags(&[at(b, 1, 1, 6), at(b, 1, 1, 10)]);
    assert_eq!(d.clip(), "two /a-b.c");
    // Too slow.
    d.pause();
    for _ in 0..2 {
        d.drags(&[at(b, 1, 1, 6)]);
        d.pause();
    }
    assert_eq!(d.shell.transcript().marked, None);
}

#[test]
fn a_click_is_still_one() {
    let mut d = Desk::new(Fake::new(), "/games", 40);
    d.run("ls");
    let b = d.text();
    let c64 = d.shell.transcript().blocks[b].parts.iter().find_map(|p| if let Part::Items(items) = p { items.iter().position(|i| i.name == "c64") } else { None }).expect("the folder");
    let thing = Place { block: b, part: 0, choice: c64 };
    let blocks = d.shell.transcript().blocks.len();
    // Nothing happens before it is let go, and a hand that shakes marks nothing.
    d.shell.grab(Some(at(b, 1, c64, 1)), Some(thing), None);
    d.settle();
    assert_eq!(d.shell.transcript().blocks.len(), blocks);
    d.shell.pull(Some(at(b, 1, c64, 2)), Some(thing), 0);
    d.shell.let_go();
    d.settle();
    assert!(d.shell.transcript().blocks.len() > blocks, "it opens the folder");
    // Marked from the same place it opens nothing.
    let blocks = d.shell.transcript().blocks.len();
    d.shell.grab(Some(at(b, 1, c64, 0)), Some(thing), None);
    d.shell.pull(Some(at(b, 1, c64, 3)), Some(thing), 0);
    d.shell.let_go();
    d.settle();
    assert_eq!(d.shell.transcript().blocks.len(), blocks);
    assert_eq!(d.clip(), "c64");
    // The middle button: what is marked goes first, else it is the name.
    d.shell.middle(Some(thing));
    d.settle();
    assert!(d.typing().contains("c64"));
}

#[test]
fn several_lines_wait_for_enter() {
    let mut d = desk();
    let b = d.text();
    d.drags(&[at(b, 1, 0, 0), at(b, 1, 1, 8)]);
    let blocks = d.shell.transcript().blocks.len();
    d.shell.middle(None);
    d.settle();
    assert_eq!((d.typing(), d.shell.transcript().blocks.len()), ("echo one\necho two", blocks));
    // In the middle of a line, with the keys.
    d.shell.click_line(5);
    d.with(&[CTRL, SHIFT], V);
    assert_eq!(d.typing(), "echo echo one\necho twoone\necho two");
    d.press(ENTER);
    assert_eq!(d.last(), "echo one\ntwoone\ntwo");
    assert_eq!(d.shell.transcript().blocks.len(), blocks + 1);
    // Signs that nobody sees, and line ends of others.
    d.run("printf 'a\\tb\\033[31m\\r\\nc\\n\\n' | clip");
    d.shell.paste();
    d.settle();
    assert_eq!(d.typing(), "a b[31m\nc");
    d.with(&[CTRL], C);
    // Ctrl+Shift+C copies what is marked in the line and keeps it.
    d.shell.text("hallo");
    d.settle();
    d.drags(&[typed(2), typed(7)]);
    d.with(&[CTRL], C);
    assert_eq!(d.clip(), "hallo");
    d.shell.text("hallo");
    d.settle();
    d.shell.grab(Some(typed(2)), None, None);
    d.shell.pull(Some(typed(5)), None, 0);
    d.with(&[CTRL, SHIFT], C);
    d.shell.release();
    d.with(&[CTRL, SHIFT], V);
    assert_eq!(d.typing(), "hallohal");
}

#[test]
fn too_long_for_the_line() {
    let mut d = desk();
    d.run("seq 5000 | clip");
    d.shell.paste();
    d.settle();
    assert_eq!(d.typing(), "");
    assert!(d.last().contains("Too long"), "{}", d.last());
    assert!(d.run("clip | tail -n 1").ends_with("5000"));
    d.run("seq 9000 | clip");
    d.shell.paste();
    d.settle();
    assert!(d.typing().is_empty() && d.last().contains("Too long"), "{}", d.last());
    d.run("seq 5000 | clip");
    // More than the clipboard takes: what was in it stays.
    d.run("seq 60000 | clip");
    while d.shell.is_busy() {
        d.turn();
    }
    let said = d.last();
    assert!(said.contains("clip: takes up to"), "{said}");
    assert!(d.run("clip | tail -n 1").ends_with("5000"));
}

/// Escape closes the menu, then it takes the mark away, and only then it is the shell's.
#[test]
fn one_after_the_other() {
    let mut d = desk();
    let b = d.text();
    d.shell.text("abc");
    d.settle();
    d.shell.grab(Some(at(b, 1, 0, 0)), None, None);
    d.shell.pull(Some(at(b, 1, 0, 4)), None, 0);
    // A menu that is opened by a key meanwhile: what is below the pointer then changes nothing.
    d.shell.menu_key(false);
    d.settle();
    d.shell.pull(Some(at(b, 1, 2, 2)), None, 1);
    d.shell.let_go();
    d.settle();
    assert_eq!((d.marked().0.is_empty(), d.shell.transcript().marked.is_some()), (false, true));
    d.press(ESCAPE);
    assert_eq!((d.marked().0.is_empty(), d.shell.transcript().marked.is_some(), d.typing()), (true, true, "abc"));
    d.push(flyback_shell::Button::Back);
    assert_eq!((d.shell.transcript().marked, d.typing()), (None, "abc"));
    d.press(ESCAPE);
    assert_eq!(d.typing(), "");
    assert_eq!(d.clip(), "echo");
}

/// Whoever is asked for one line gets one.
#[test]
fn into_a_question() {
    let mut d = desk();
    d.run("printf 'one\\ntwo' | clip");
    d.run("read name; echo \"<$name>\"");
    d.shell.paste();
    d.settle();
    assert_eq!(d.typing(), "one");
    d.press(ENTER);
    assert!(d.last().ends_with("<one>"), "{}", d.last());
}

/// From the clipboard of a PC: nothing runs before Enter, also with a line end behind it.
#[test]
fn from_a_terminal() {
    let mut d = desk();
    d.run("echo mine | clip");
    d.shell.paste_text("echo one\necho two\n");
    d.settle();
    assert_eq!(d.typing(), "echo one\necho two");
    d.press(ENTER);
    assert_eq!((d.last().as_str(), d.clip().trim()), ("one\ntwo", "mine"));
    d.shell.paste_text(&"x".repeat(5000));
    d.settle();
    assert!(d.typing().is_empty() && d.last().contains("Too long for the line. edit"), "{}", d.last());
    // A command that reads lines gets one after the other, and what is left runs only with Enter.
    d.run("read name; read more; echo \"$more, $name\"");
    d.shell.paste_text("1 a\n2\tb\necho c\necho d\n");
    d.settle();
    assert_eq!((d.last().lines().last(), d.typing()), (Some("2 b, 1 a"), "echo c\necho d"));
    d.press(ENTER);
    assert_eq!(d.last(), "c\nd");
    d.run("for i in $(seq 300); do read line; echo $line; done > /home/lines.txt");
    d.shell.paste_text(&"a line\n".repeat(300));
    d.settle();
    d.run("wc -l < /home/lines.txt");
    assert_eq!(d.last().trim(), "300");
    // Ctrl+C is the end of all of it.
    d.run("read name; sleep 100");
    d.shell.paste_text("a\necho b\n");
    d.turn();
    d.shell.key(CTRL, true);
    d.press(C);
    d.shell.key(CTRL, false);
    d.settle();
    assert_eq!(d.typing(), "");
}

#[test]
fn into_a_text() {
    let mut d = desk();
    d.run("printf 'one\\ntwo' | clip");
    d.run("edit /home/a.txt");
    d.shell.paste();
    d.settle();
    d.with(&[CTRL], 0x16);
    d.press(ESCAPE);
    assert_eq!(d.run("cat /home/a.txt"), "one\ntwo");
    // vi: only where letters are typed.
    d.run("vi /home/b.txt");
    d.shell.middle(None);
    d.settle();
    assert!(d.last().contains("i first"), "{}", d.last());
    d.shell.text("i");
    d.shell.middle(None);
    d.settle();
    d.press(ESCAPE);
    d.shell.text(":wq\n");
    d.settle();
    assert_eq!(d.run("cat /home/b.txt"), "one\ntwo");
}

#[test]
fn at_the_edge_it_goes_on() {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    d.run("seq 100");
    let b = d.text();
    d.shell.grab(Some(at(b, 1, 90, 0)), None, None);
    for _ in 0..200 {
        d.shell.pull(Some(at(b, 1, 80, 0)), None, -1);
        d.turn();
    }
    // 200 ms, a line every 50.
    assert_eq!(d.shell.transcript().back, 4);
    for _ in 0..500 {
        d.shell.pull(Some(at(b, 1, 95, 0)), None, 1);
        d.turn();
    }
    assert_eq!(d.shell.transcript().back, 0);
    // The answers before it are thrown away while it is held.
    d.shell.text("clear\n");
    d.settle();
    d.shell.pull(Some(typed(1)), None, 0);
    d.shell.let_go();
    assert_eq!(d.shell.transcript().marked, None);
}

#[test]
fn the_menu() {
    let mut d = desk();
    let entry = |d: &mut Desk| {
        while d.marked().0 != "Edit" {
            d.press(if d.marked().0.is_empty() { 0x3B } else { 0x4F });
        }
        let can: Vec<String> = d.menu().into_iter().filter(|n| ["Copy", "Paste"].contains(n)).map(String::from).collect();
        d.press(ESCAPE);
        can.join(" ")
    };
    assert_eq!(entry(&mut d), "");
    let b = d.text();
    d.drags(&[at(b, 1, 0, 0), at(b, 1, 0, 4)]);
    assert_eq!(entry(&mut d), "Copy Paste", "opening the bar keeps the mark");
    d.shell.text("x");
    d.settle();
    assert_eq!(entry(&mut d), "Paste");
}

#[test]
fn whatever_is_marked() {
    // Numbers that fit to nothing: no panic, whatever is there.
    let mut seed = 7u64;
    let mut dice = |n: usize| {
        seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (seed >> 33) as usize % n
    };
    let mut d = Desk::new(Fake::new(), "/games", 40);
    for i in 0..3000 {
        let mut any = || match dice(5) {
            0 => typed(dice(30)),
            _ => at(dice(12), dice(4), dice(12), dice(40)),
        };
        let (from, to) = (any(), any());
        match i % 7 {
            0 => d.shell.text(["ls\n", "clear\n", "set\n", "help\n", "echo ä ö\n", "edit x\n"][dice(6)]),
            1 => d.shell.paste(),
            2 => d.press([ESCAPE, ENTER, 0x3B, 0x52][dice(4)]),
            _ => (),
        }
        d.shell.grab(Some(from), None, None);
        d.shell.pull(Some(to), None, dice(3) as i32 - 1);
        d.turn();
        if dice(3) > 0 {
            d.shell.let_go();
        }
        d.turn();
    }
}

/// One long line for a command that reads: what fits comes at once and not letter by letter, which took seconds. Each letter is a new state of the page.
#[test]
fn a_long_line_from_a_terminal() {
    let mut d = desk();
    d.run("read name");
    let before = d.shell.transcript().version;
    d.shell.paste_text(&"x".repeat(200_000));
    d.turn();
    assert!(d.shell.transcript().version - before < 10, "{}", d.shell.transcript().version - before);
    d.settle();
    assert_eq!(d.typing().len(), 4000);
    assert!(d.last().contains("Too long for one line"), "{}", d.last());
    d.press(ENTER);
    d.run("echo ${#name}");
    assert_eq!(d.last(), "4000");
}
