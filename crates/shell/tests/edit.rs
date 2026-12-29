//! `edit`: typing, saving, leaving.
mod common;

use common::{Desk, Fake, flat, parts};
use luneo_beam_home::{Ink, Kind, Page, Part, Place};
use luneo_beam_shell::Button;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const BACKSPACE: u8 = 0x2A;
const TAB: u8 = 0x2B;
const HOME: u8 = 0x4A;
const PAGE_UP: u8 = 0x4B;
const DELETE: u8 = 0x4C;
const END: u8 = 0x4D;
const PAGE_DOWN: u8 = 0x4E;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;
const CTRL: u8 = 0xE0;
const SHIFT: u8 = 0xE1;

trait Hands {
    fn with(&mut self, held: &[u8], usage: u8);
    fn ctrl(&mut self, letter: char);
    fn page(&self) -> &Page;
}

impl Hands for Desk {
    fn with(&mut self, held: &[u8], usage: u8) {
        held.iter().for_each(|h| self.shell.key(*h, true));
        self.press(usage);
        held.iter().for_each(|h| self.shell.key(*h, false));
    }

    /// On a German keyboard.
    fn ctrl(&mut self, letter: char) {
        let letter = match letter { 'y' => 'z', 'z' => 'y', l => l };
        self.with(&[CTRL], letter as u8 - b'a' + 4);
    }

    fn page(&self) -> &Page {
        let last = self.shell.transcript().blocks.last().unwrap();
        last.parts.iter().find_map(|p| if let Part::Page(p) = p { Some(p) } else { None }).expect("a page")
    }
}

fn text(p: &Page) -> Vec<String> {
    p.rows.iter().filter(|r| r.number > 0).map(|r| flat(&r.line)).collect()
}

fn desk() -> Desk {
    Desk::new(Fake::new(), "/home", 40)
}

fn asks(d: &Desk) -> bool {
    d.shell.transcript().blocks.last().unwrap().parts.iter().any(|p| matches!(p, Part::Buttons(_)))
}

#[test]
fn a_new_file() {
    let mut d = desk();
    d.run("edit hello.sh");
    assert_eq!(d.focus().as_deref(), Some("the text"));
    assert!(!d.shell.is_busy());
    d.shell.text("if true; then\n  echo hi\necho Grüße\n");
    d.settle();
    // The second line's indentation went on.
    assert_eq!(text(d.page()), ["if true; then", "  echo hi", "  echo Grüße", ""]);
    assert_eq!(d.page().cursor, Some((3, 2)));
    assert!(!d.world.has("/home/hello.sh"), "only Ctrl+S saves");
    assert!(d.last().contains("=hello.sh  new"));
    d.ctrl('s');
    assert_eq!(d.world.data("/home/hello.sh"), "if true; then\n  echo hi\n  echo Grüße\n  ");
    assert!(!d.world.has("/home/hello.sh.new~"));
    assert!(d.last().contains("=saved"), "{}", d.last());
    d.press(ESCAPE);
    assert_eq!((d.focus(), d.page().open, asks(&d)), (None, false, false));
    assert_eq!(d.run("pwd"), "/home");
    // Chosen, it opens again.
    d.press(TAB);
    assert_eq!(d.focus().as_deref(), Some("the text"));
    d.press(ENTER);
    assert_eq!(d.shell.transcript().blocks.last().unwrap().typed.as_deref(), Some("edit hello.sh"));
    assert!(d.page().open && d.page().rows[0].line[0].ink == Ink::Bright);
}

#[test]
fn leaving_asks() {
    let mut d = desk();
    let before = d.world.data("/home/notes.txt");
    d.run("edit notes.txt");
    d.shell.text("x");
    d.press(ESCAPE);
    assert_eq!(d.focus().as_deref(), Some("Save"));
    assert!(d.last().contains("Save notes.txt?\n<Save> <Discard> <Go on editing>"), "{}", d.last());
    // All ways out of the question go on, and nothing else gets anywhere.
    for escape in [ESCAPE, 0x0A] {
        d.press(escape);
        assert_eq!((d.focus().as_deref(), asks(&d)), (Some("the text"), false));
        d.press(ESCAPE);
    }
    d.shell.text("y");
    d.ctrl('l');
    d.press(UP);
    d.shell.click_line(0);
    d.shell.wheel(3);
    d.settle();
    assert!(asks(&d));
    d.ctrl('c');
    assert!(d.page().open && !asks(&d));
    d.push(Button::Back);
    d.push(Button::Right);
    d.push(Button::Ok);
    assert_eq!((d.focus(), d.page().open), (None, false));
    assert_eq!(text(d.page())[0], "one", "what is on the card");
    assert_eq!(d.world.data("/home/notes.txt"), before);

    d.run("edit notes.txt");
    d.shell.text("x");
    d.press(ESCAPE);
    d.press(ENTER);
    assert_eq!((d.world.data("/home/notes.txt"), d.page().open), (format!("x{before}"), false));

    // What was taken back isn't a change.
    d.run("edit notes.txt");
    d.shell.text("y");
    d.ctrl('z');
    d.press(ESCAPE);
    assert!(!asks(&d) && !d.page().open);
}

#[test]
fn a_full_card_keeps_the_old_one() {
    let mut d = desk();
    let before = d.world.data("/home/notes.txt");
    d.run("edit notes.txt");
    d.shell.text("new ");
    d.world.room = 10;
    d.ctrl('s');
    assert!(d.last().contains("=not saved: the card is full"), "{}", d.last());
    assert_eq!(d.world.data("/home/notes.txt"), before);
    assert!(!d.world.has("/home/notes.txt.new~"));
    d.press(ESCAPE);
    d.press(ENTER);
    assert!(d.page().open && !asks(&d), "it stays open if it can't be saved");
    d.world.room = 1000;
    d.ctrl('s');
    assert_eq!(d.world.data("/home/notes.txt"), format!("new {before}"));
}

#[test]
fn never_over_somebody_elses_file() {
    let mut d = desk();
    d.world.put("/home/notes.txt.new", Kind::File, b"mine");
    d.run("edit notes.txt");
    d.shell.text("x");
    d.ctrl('s');
    assert_eq!((d.world.data("/home/notes.txt.new"), d.world.has("/home/notes.txt.new~")), ("mine".into(), false));
    assert!(d.world.data("/home/notes.txt").starts_with("xone"));
}

#[test]
fn line_ends_and_large_texts() {
    let mut d = desk();
    d.world.put("/home/dos.txt", Kind::File, b"a\r\nb\r\n");
    d.run("edit dos.txt");
    d.with(&[CTRL], END);
    d.shell.text("c\n");
    d.ctrl('s');
    d.press(ESCAPE);
    assert_eq!(d.world.data("/home/dos.txt"), "a\r\nb\r\nc\r\n");

    // In many pieces, and typed in while it is saved.
    let long = "Zeile äöü\n".repeat(15_000);
    d.world.put("/home/long", Kind::File, long.as_bytes());
    d.run("edit long");
    d.shell.text("1");
    d.shell.key(CTRL, true);
    d.shell.key(0x16, true);
    d.shell.key(0x16, false);
    d.shell.key(CTRL, false);
    (0..5).for_each(|_| d.turn());
    d.shell.text("2");
    d.settle();
    assert!(d.world.data("/home/long") == format!("1{long}"));
    d.press(ESCAPE);
    assert!(asks(&d), "the 2 isn't saved");
    d.press(ENTER);
    assert!(d.world.data("/home/long") == format!("12{long}") && !d.page().open);
}

#[test]
fn what_is_no_text() {
    let mut d = desk();
    d.world.put("/home/large", Kind::File, &vec![b'a'; 300_000]);
    d.world.put("/home/bytes", Kind::File, b"abc\0");
    d.world.put("/home/latin", Kind::File, b"Gr\xFC\xDFe");
    for (line, says) in [
        ("edit", "edit: which file? Use: edit file"),
        ("edit saves", "~/saves: is a folder"),
        ("edit large", "~/large: is too large, edit takes up to 256k"),
        ("edit bytes", "~/bytes: isn't a text in UTF-8"),
        ("edit latin", "~/latin: isn't a text in UTF-8"),
        ("edit /games/c64/Galaga.d64", "/games/c64/Galaga.d64: isn't a text in UTF-8"),
        ("edit no/x", "~/no: not found"),
        ("edit notes.txt/x", "~/notes.txt: not a folder"),
        ("edit a:b", "~/a:b: a name can't be like this"),
    ] {
        assert_eq!(d.run(line), says);
        assert_eq!(d.focus(), None);
    }
}

#[test]
fn on_the_disk_of_a_guest() {
    let mut d = desk();
    d.run("run /games/c64/gal");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("edit /c64/video/border"), "/c64/video/border: is a value. border = something changes it");
    d.run("edit /c64/disk/scores.seq");
    assert_eq!(text(d.page()), ["AAA 100", "BBB 90", ""]);
    d.shell.text("x\n");
    d.ctrl('s');
    assert_eq!(d.world.data("/c64/disk/scores.seq"), "x\rAAA 100\rBBB 90\r");
    assert!(!d.world.has("/c64/disk/scores.seq.new"));
}

#[test]
fn a_game_in_between() {
    let mut d = desk();
    d.run("run /games/c64/gal");
    d.world.freeze();
    d.settle();
    d.run("edit notes.txt");
    d.shell.text("x");
    // By the menu, not the shell.
    d.world.guest.as_mut().unwrap().frozen = false;
    d.settle();
    d.world.freeze();
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("the text"));
    d.shell.text("y");
    d.ctrl('s');
    assert!(d.world.data("/home/notes.txt").starts_with("xyone"));
}

#[test]
fn marking_and_the_clipboard() {
    let mut d = desk();
    d.run("edit notes.txt");
    d.with(&[SHIFT], DOWN);
    d.with(&[SHIFT, CTRL], RIGHT);
    // "one" with the end of its line, and "two ".
    assert_eq!((d.page().rows[0].marked.clone(), d.page().rows[1].marked.clone()), (0..4, 0..4));
    d.ctrl('x');
    assert_eq!(text(d.page())[0], "words");
    d.with(&[CTRL], END);
    d.ctrl('v');
    assert_eq!(text(d.page()), ["words", "three", "four", "fünfone", "two"]);
    d.press(ESCAPE);
    d.shell.text("d");
    d.settle();
    // It is still there in another text.
    d.run("edit other");
    d.ctrl('v');
    d.ctrl('v');
    assert_eq!(text(d.page()), ["one", "two one", "two"]);
    d.ctrl('a');
    d.shell.text("z");
    d.settle();
    assert_eq!(text(d.page()), ["z"]);
    d.ctrl('z');
    d.ctrl('z');
    d.ctrl('y');
    d.with(&[CTRL, SHIFT], 0x1C);
    assert_eq!(text(d.page()), ["z"]);
    // Tabs: two spaces; marked lines go in and out.
    d.press(BACKSPACE);
    d.press(TAB);
    d.shell.text("a\nb");
    d.settle();
    d.ctrl('a');
    d.press(TAB);
    assert_eq!(text(d.page()), ["    a", "    b"]);
    d.with(&[SHIFT], TAB);
    d.with(&[SHIFT], TAB);
    assert_eq!(text(d.page()), ["a", "b"]);
    d.press(LEFT);
    assert_eq!(d.page().cursor, Some((0, 0)));
    d.press(DELETE);
    d.press(END);
    d.shell.text("c");
    d.press(HOME);
    assert_eq!((text(d.page())[0].as_str(), d.page().cursor), ("c", Some((0, 0))));
}

#[test]
fn finding() {
    let mut d = desk();
    d.run("edit notes.txt");
    d.ctrl('f');
    assert_eq!(d.page().cursor, Some((d.page().rows.len(), 6)));
    d.shell.text("O");
    d.settle();
    let marks = |d: &Desk| d.page().rows.iter().enumerate().filter(|(_, r)| !r.marked.is_empty()).map(|(i, r)| (i, r.marked.clone())).collect::<Vec<_>>();
    assert_eq!(marks(&d), [(0, 0..1)]);
    d.press(ENTER);
    assert_eq!(marks(&d), [(1, 2..3)]);
    d.press(ENTER);
    d.press(ENTER);
    d.press(ENTER);
    assert_eq!(marks(&d), [(0, 0..1)]);
    d.press(UP);
    assert_eq!(marks(&d), [(3, 1..2)]);
    d.shell.text("zz");
    d.settle();
    assert!(d.last().contains("=Find: Ozz  not there"), "{}", d.last());
    d.press(BACKSPACE);
    d.press(BACKSPACE);
    d.press(ESCAPE);
    assert!(d.page().open);
    d.shell.text("X");
    d.settle();
    assert_eq!(text(d.page())[0], "Xne");
}

#[test]
fn only_what_is_in_sight() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let all: String = (1..=500).map(|i| format!("{i} {}\n", "abc ".repeat(i % 40))).collect();
    d.world.put("/home/all.txt", Kind::File, all.as_bytes());
    d.shell.set_rows(25, 25);
    d.run("edit all.txt");
    assert_eq!((d.page().rows.len(), d.page().numbers, d.page().status.len()), (20, 3, 1));
    d.press(PAGE_DOWN);
    d.press(PAGE_DOWN);
    assert_eq!((d.page().rows[19].number, d.page().cursor), (39, Some((19, 0))));
    // Longer than the screen is wide.
    d.press(END);
    let row = &d.page().rows[19];
    assert_eq!((row.cut, d.page().cursor.unwrap().1 < Page::width(80, 3, false)), ((true, false), true));
    d.press(HOME);
    assert_eq!(d.page().rows[19].cut, (false, true));
    // The wheel leaves the cursor where it is, a click takes it along, and a key goes back to it.
    d.shell.wheel(-100);
    d.settle();
    assert_eq!((d.page().rows[0].number, d.page().cursor), (120, None));
    d.press(LEFT);
    assert_eq!(d.page().cursor, Some((0, 55)), "the end of line 38");
    d.shell.wheel(1000);
    d.settle();
    let place = d.shell.transcript().focus.unwrap();
    d.shell.click_text(place, 4, 70);
    d.settle();
    assert_eq!((d.page().rows[4].number, d.page().cursor), (5, Some((4, 22))));
    d.with(&[CTRL], END);
    assert_eq!(d.page().rows[19].number, 501);
    d.press(PAGE_UP);
    assert_eq!(d.page().cursor, Some((0, 0)));
    // In another size.
    d.columns = 40;
    d.shell.set_rows(19, 19);
    d.settle();
    assert_eq!((d.page().rows.len(), d.page().numbers, d.page().status.len()), (13, 0, 2));
    assert!(parts(&[Part::Page(d.page().clone())], 40).lines().all(|l| l.chars().count() <= 39));
    // Another thing leaves it first.
    d.shell.click(Place { block: 0, part: 0, choice: 0 });
    d.settle();
    assert!(!d.page().open);
    assert_eq!(d.page().rows.len(), 8);
}

/// Whatever is typed, on a slow card: it is saved as it is, and can be taken back up to the beginning.
#[test]
fn any_keys() {
    let files = ["", "one\ntwo words\n\n\tthree\n", "dos\r\nlines\r\n", "mixed\r\nlines\n", "cbm\rlines"];
    std::thread::scope(|s| (0..).zip(files).for_each(|(seed, file)| drop(s.spawn(move || any_keys_in(file, 5 + seed)))));
}

fn any_keys_in(file: &str, seed: u64) {
    const KEYS: [u8; 14] = [ENTER, BACKSPACE, TAB, HOME, PAGE_UP, DELETE, END, PAGE_DOWN, RIGHT, LEFT, DOWN, UP, 0x04, 0x34];
    let mut random = seed;
    let mut dice = move |n: usize| {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) as usize % n
    };
    for _ in 0..6 {
        let mut w = Fake::new();
        w.slow = 20;
        w.put("/home/x.sh", Kind::File, file.as_bytes());
        let mut d = Desk::new(w, "/home", [40, 80, 11][dice(3)]);
        d.run("edit x.sh");
        for _ in 0..300 {
            let held: &[u8] = [&[][..], &[], &[SHIFT], &[CTRL], &[SHIFT, CTRL]][dice(5)];
            held.iter().for_each(|h| d.shell.key(*h, true));
            let usage = KEYS[dice(KEYS.len())];
            d.shell.key(usage, true);
            d.shell.key(usage, false);
            held.iter().for_each(|h| d.shell.key(*h, false));
            match dice(12) {
                0 => d.shell.text(["\"", "# ", "if ", "€"][dice(4)]),
                1 => d.shell.wheel(dice(9) as i32 - 4),
                2 => ['x', 'c', 'v', 'z', 'y', 's'][dice(6)..][..1].iter().for_each(|c| d.ctrl(*c)),
                _ => (),
            }
            (0..dice(4)).for_each(|_| d.turn());
        }
        d.shell.text("end");
        d.ctrl('s');
        let last = d.world.data("/home/x.sh");
        assert!(last.contains("end") && !d.world.has("/home/x.sh.new~"), "{last:?}");
        for (letter, wanted) in [('z', file), ('y', &last)] {
            (0..900).for_each(|_| {
                d.shell.key(CTRL, true);
                let usage = if letter == 'z' { 0x1C } else { 0x1D };
                d.shell.key(usage, true);
                d.shell.key(usage, false);
                d.shell.key(CTRL, false);
            });
            d.ctrl('s');
            assert_eq!(d.world.data("/home/x.sh"), wanted);
        }
    }
}

/// `cargo test --release -p luneo-beam-shell --test edit -- --ignored --nocapture time`
#[test]
#[ignore]
fn time_of_a_turn() {
    for (name, file) in [("lines", "some words in a line\n".repeat(12_400)), ("empty lines", "\n".repeat(262_000)), ("one line", "äbc ".repeat(52_000)), ("dos", "a\r\n".repeat(87_000))] {
        let mut w = Fake::new();
        w.slow = 0;
        w.put("/home/x.sh", Kind::File, file.as_bytes());
        let mut d = Desk::new(w, "/home", 80);
        let longest = |d: &mut Desk, what: &str, turns: usize, start: &mut dyn FnMut(&mut Desk)| {
            let all = (0..turns).map(|n| {
                let begin = std::time::Instant::now();
                if n == 0 {
                    start(d);
                }
                d.shell.turn(&mut d.world, 80);
                begin.elapsed()
            });
            println!("{name}, {what}: {:?}", all.max().unwrap());
        };
        longest(&mut d, "open", 100, &mut |d| d.shell.text("edit x.sh\n"));
        for (what, held, usage) in [("end", &[CTRL][..], END), ("letter", &[], 4), ("left", &[], LEFT), ("up", &[], UP), ("page up", &[], PAGE_UP), ("home", &[CTRL], HOME), ("letter", &[], 4), ("find", &[CTRL], 0x09), ("x", &[], 0x1B), ("done", &[], ESCAPE), ("all", &[CTRL], 0x04), ("cut", &[CTRL], 0x1B), ("back", &[CTRL], 0x1C), ("save", &[CTRL], 0x16)] {
            longest(&mut d, what, 100, &mut |d| {
                held.iter().for_each(|h| d.shell.key(*h, true));
                d.shell.key(usage, true);
                d.shell.key(usage, false);
                held.iter().for_each(|h| d.shell.key(*h, false));
            });
        }
    }
}

#[test]
fn saved_under_another_name() {
    let mut d = desk();
    d.world.put("/home/a.txt", Kind::File, b"old");
    d.world.put("/home/b.txt", Kind::File, b"other");
    d.run("edit a.txt");
    d.shell.text("new ");
    d.ctrl('o');
    d.settle();
    let line = flat(&d.page().status[0]);
    assert!(line.contains("Save as: ") && line.contains("a.txt"), "{line}");
    // Another one, that isn't there.
    (0..5).for_each(|_| d.press(BACKSPACE));
    d.shell.text("c.sh\n");
    d.settle();
    assert_eq!((d.world.data("/home/c.sh").as_str(), d.world.data("/home/a.txt").as_str()), ("new old", "old"));
    assert!(flat(&d.page().status[0]).contains("c.sh"));
    // One that is there: it asks, and Escape goes on.
    d.ctrl('o');
    (0..4).for_each(|_| d.press(BACKSPACE));
    d.shell.text("b.txt\n");
    d.settle();
    assert!(d.last().contains("<Replace> <Another name> <Go on editing>"), "{}", d.last());
    d.press(ESCAPE);
    d.settle();
    assert_eq!(d.world.data("/home/b.txt"), "other");
    assert!(d.page().open && flat(&d.page().status[0]).contains("c.sh"));
    d.ctrl('o');
    (0..4).for_each(|_| d.press(BACKSPACE));
    d.shell.text("b.txt\n");
    d.settle();
    d.press(ENTER);
    d.settle();
    assert_eq!(d.world.data("/home/b.txt"), "new old");
    // A folder that isn't there: it keeps its name.
    d.ctrl('o');
    d.shell.text("/x/y\n");
    d.settle();
    d.shell.text("!");
    d.ctrl('s');
    d.settle();
    assert!(d.world.data("/home/b.txt").contains('!'));
}

#[test]
fn marked_with_the_mouse() {
    let mut d = desk();
    d.world.put("/home/a.txt", Kind::File, b"one two three\nfour\nfive\n");
    d.run("edit a.txt");
    let place = d.shell.transcript().focus.unwrap();
    let marked = |d: &Desk| d.page().rows.iter().map(|r| r.marked.len()).collect::<Vec<_>>();
    // With its button held, then what is typed replaces it.
    d.shell.click_text(place, 0, 4);
    d.shell.drag_text(place, 0, 6);
    d.shell.drag_text(place, 0, 7);
    d.settle();
    assert_eq!(marked(&d)[0], 3);
    d.shell.text("2");
    d.settle();
    assert_eq!(text(d.page())[0], "one 2 three");
    // Twice: a word.
    d.shell.click_text(place, 1, 2);
    d.shell.click_text(place, 1, 2);
    d.settle();
    assert_eq!(marked(&d)[1], 4);
    // Three times: the line.
    d.shell.click_text(place, 1, 2);
    d.shell.text("x");
    d.settle();
    assert_eq!(text(d.page())[1], "xfive");
    // With Shift up to there.
    d.shell.click_text(place, 0, 0);
    d.shell.key(SHIFT, true);
    d.shell.click_text(place, 0, 3);
    d.shell.key(SHIFT, false);
    d.press(DELETE);
    d.settle();
    assert_eq!(text(d.page())[0], " 2 three");
}
