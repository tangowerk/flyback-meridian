//! Programs of the shell that stand still while somebody is elsewhere, as games do.

mod common;
#[path = "../../story/tests/common/mod.rs"]
mod stories;

use common::{Desk, Fake, flat};
use luneo_beam_home::{Kind, Part, Stands, World};
use luneo_beam_shell::{MOST_ASIDE, Seat, next_seat};

const CTRL: u8 = 0xE0;
const S: u8 = 0x16;
const ESCAPE: u8 = 0x29;
const DOWN: u8 = 0x51;

fn desk(columns: usize) -> Desk {
    let mut w = Fake::new();
    let long: String = (0..300).map(|n| format!("line {n}\n")).collect();
    w.put("/home/long.txt", Kind::File, long.as_bytes());
    w.put("/home/notes.txt", Kind::File, b"one\n");
    w.put("/games/Moves.z3", Kind::Game, &stories::moves());
    let mut d = Desk::new(w, "/home", columns);
    d.shell.set_screen(columns);
    d
}

/// As Super+Tab does it, without games.
fn tab(d: &mut Desk) -> Seat {
    let at = d.shell.seat();
    let to = next_seat(&[], &d.shell.programs(), at);
    go(d, to);
    to
}

fn go(d: &mut Desk, to: Seat) {
    d.shell.go_to(to);
    for _ in 0..600 {
        d.turn();
    }
    assert_eq!(d.shell.seat(), to, "{:?}", d.shell.take_news());
}

fn says(d: &mut Desk, line: &str) {
    d.shell.text(line);
    d.shell.text("\n");
    for _ in 0..600 {
        d.turn();
    }
}

/// What the program in front shows.
fn seen(d: &Desk) -> String {
    let t = d.shell.transcript();
    let f = t.focus.expect("no program");
    let rows: Vec<String> = match &t.blocks[f.block].parts[f.part] {
        Part::Page(p) => p.rows.iter().map(|r| &r.line).chain(&p.status).map(flat).collect(),
        Part::Cells(c) => (0..c.rows).map(|r| c.text(r)).chain(c.status.iter().map(flat)).collect(),
        other => panic!("{other:?}"),
    };
    rows.join("\n")
}

/// Titles in the transcript, and how they stand.
fn lines(d: &Desk) -> Vec<(String, Stands)> {
    let parts = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts);
    parts.filter_map(|p| if let Part::Guest { title, stands, .. } = p { Some((title.clone(), *stands)) } else { None }).collect()
}

#[test]
fn a_program_stands_still_while_the_prompt_works() {
    for columns in [40, 80] {
        let mut d = desk(columns);
        says(&mut d, "less long.txt");
        d.press(DOWN);
        d.press(DOWN);
        let before = seen(&d);
        assert!(before.starts_with("line 2\n"), "{before}");
        go(&mut d, Seat::Prompt);
        assert!(!d.shell.is_writing() && !d.shell.is_busy());
        assert_eq!(lines(&d), [("less long.txt".into(), Stands::Open)]);
        // It is told once.
        assert!(d.last().contains("less long.txt stands still"), "{}", d.last());
        assert_eq!(d.run("echo hello"), "hello");
        assert!(d.run("ls").contains("notes.txt"));
        assert_eq!(tab(&mut d), Seat::Program(501));
        assert_eq!(seen(&d), before);
        // Its line is where it is now, and it is all there at once.
        assert_eq!(lines(&d), []);
        assert_eq!(d.shell.transcript().blocks.last().unwrap().typed.as_deref(), Some("less long.txt"));
        d.shell.slowly(30);
        assert!(d.shell.coming().is_none());
        d.press(DOWN);
        assert!(seen(&d).starts_with("line 3\n"), "{}", seen(&d));
        d.shell.text("q");
        d.settle();
        assert_eq!((d.shell.seat(), d.shell.programs()), (Seat::Prompt, vec![]));
        assert_eq!(d.run("echo still here"), "still here");
    }
}

#[test]
fn a_text_that_isnt_saved_survives_it() {
    for columns in [40, 80] {
        let mut d = desk(columns);
        says(&mut d, "edit notes.txt");
        d.shell.text("new ");
        d.settle();
        go(&mut d, Seat::Prompt);
        assert_eq!(d.shell.unsaved().as_deref(), Some("notes.txt"));
        assert_eq!(d.run("cat notes.txt"), "one");
        let last = d.run("ps");
        assert!(last.contains("501 frozen") && last.contains("edit notes.txt"), "{last}");
        // Its beginning is enough, that of its file, too.
        d.run("go notes");
        assert_eq!(d.shell.seat(), Seat::Program(501));
        assert!(seen(&d).starts_with("new one"), "{}", seen(&d));
        d.shell.text("and more ");
        d.shell.key(CTRL, true);
        d.press(S);
        d.shell.key(CTRL, false);
        assert_eq!(d.world.nodes["/home/notes.txt"].data, b"new and more one\n");
        go(&mut d, Seat::Prompt);
        assert_eq!(d.shell.unsaved(), None);
    }
}

#[test]
fn what_would_be_lost_is_said() {
    let mut d = desk(80);
    says(&mut d, "edit notes.txt");
    d.shell.text("new ");
    go(&mut d, Seat::Prompt);
    for (line, done) in [("reboot", "Restart anyway"), ("poweroff", "Switch off anyway")] {
        d.run(line);
        assert_eq!(d.focus().as_deref(), Some("Not now"));
        assert!(d.last().contains("notes.txt is still open and isn't saved"), "{}", d.last());
        d.press(ESCAPE);
        assert_eq!((d.world.restarts, d.world.offs.len()), (if line == "reboot" { 0 } else { 1 }, 0));
        d.run(line);
        d.shell.text(&done[..1]);
        d.settle();
    }
    assert_eq!((d.world.restarts, d.world.offs.len()), (1, 1));
    // Not in a script, where nobody is asked.
    assert!(d.run("poweroff | cat").contains("isn't saved"), "{}", d.last());
    d.run("kill 501");
    assert!(d.last().contains("notes.txt isn't saved"), "{}", d.last());
    d.shell.text("k");
    d.settle();
    assert_eq!(d.shell.programs(), [501]);
    d.run("kill edit");
    d.shell.text("e");
    d.settle();
    assert!(d.last().contains("edit notes.txt is ended"), "{}", d.last());
    assert_eq!((d.shell.programs(), lines(&d)), (vec![], vec![("edit notes.txt".into(), Stands::Gone)]));
    assert_eq!(d.world.nodes["/home/notes.txt"].data, b"one\n");
    // Without a question.
    says(&mut d, "edit notes.txt");
    d.shell.text("new ");
    go(&mut d, Seat::Prompt);
    d.run("kill -9 502");
    assert_eq!((d.shell.programs(), d.shell.unsaved()), (vec![], None));
}

#[test]
fn a_story_goes_on_where_it_was() {
    let mut d = desk(80);
    says(&mut d, "run moves");
    says(&mut d, "north");
    says(&mut d, "cave");
    let before = seen(&d);
    go(&mut d, Seat::Prompt);
    assert_eq!(lines(&d), [("moves".into(), Stands::Open)]);
    // It keeps where it is although nobody is there any more.
    for _ in 0..8000 {
        d.turn();
    }
    assert!(d.world.nodes.keys().any(|k| k.starts_with("/saves/story/") && k.ends_with("last.auto")), "{:?}", d.world.nodes.keys());
    says(&mut d, "edit notes.txt");
    go(&mut d, Seat::Prompt);
    assert_eq!(d.run("open"), "edit notes.txt: frozen, go 502\nmoves: frozen, go 501");
    assert_eq!([tab(&mut d), tab(&mut d), tab(&mut d)], [Seat::Program(501), Seat::Program(502), Seat::Prompt]);
    // The line in the transcript leads there, too.
    d.shell.text("go moves\n");
    d.settle();
    assert_eq!((d.shell.seat(), seen(&d)), (Seat::Program(501), before));
}

#[test]
fn a_question_and_the_line_stay_as_they_were() {
    let mut d = desk(80);
    d.shell.text("echo half");
    d.settle();
    // From one to the other, and the line that somebody was typing is still there.
    assert_eq!(tab(&mut d), Seat::Prompt);
    assert_eq!(d.shell.transcript().typing, "echo half");
    d.press(ESCAPE);
    says(&mut d, "edit notes.txt");
    d.shell.text("x");
    d.press(ESCAPE);
    let asked = d.focus();
    assert!(asked.is_some() && asked.as_deref() != Some("the text"), "{asked:?}");
    go(&mut d, Seat::Prompt);
    assert_eq!(d.run("echo half"), "half");
    go(&mut d, Seat::Program(501));
    assert_eq!(d.focus(), asked);
    d.press(ESCAPE);
    assert!(seen(&d).starts_with("xone"), "{}", seen(&d));
}

#[test]
fn only_a_few() {
    let mut d = desk(40);
    for n in 0..MOST_ASIDE {
        says(&mut d, "less long.txt");
        go(&mut d, Seat::Prompt);
        assert_eq!(d.shell.programs().len(), n + 1);
    }
    says(&mut d, "edit notes.txt");
    d.shell.go_to(Seat::Prompt);
    d.settle();
    assert!(d.shell.is_writing() && d.shell.take_news().unwrap().contains("4 programs"));
    // One can still go to another one: that makes room.
    go(&mut d, Seat::Program(502));
    go(&mut d, Seat::Program(505));
    d.press(ESCAPE);
    assert_eq!((d.shell.seat(), d.shell.programs().len()), (Seat::Prompt, MOST_ASIDE));
    // Of the same name only the number tells which one.
    let names: Vec<String> = d.shell.standing().into_iter().map(|s| s.0).collect();
    assert!(names.contains(&"501".into()) && names.len() == MOST_ASIDE, "{names:?}");
    d.run("kill 501 502 503 504");
    assert!(d.shell.programs().is_empty());
}

#[test]
fn values_and_folders_dont_get_mixed_up() {
    let mut d = desk(80);
    d.run("x=1; f() { local x=2; less $1; echo in $x; }");
    says(&mut d, "f long.txt; y=5; echo then $x");
    go(&mut d, Seat::Prompt);
    assert_eq!(d.run("echo $x [$1]"), "1 []");
    d.run("x=7; cd /games");
    go(&mut d, Seat::Program(501));
    d.shell.text("q");
    d.settle();
    // The line goes on with its own.
    assert!(d.last().contains("in 2") && d.last().contains("then 1"), "{}", d.last());
    assert_eq!(d.run("echo $x; pwd"), "7\n/games");
}

#[test]
fn commands_that_only_work_stay() {
    let mut d = desk(80);
    d.shell.text("sleep 5\n");
    (0..100).for_each(|_| d.turn());
    // That isn't a program with a screen of its own.
    assert_eq!((d.shell.seat(), d.shell.programs()), (Seat::Prompt, vec![]));
    d.shell.go_to(Seat::Prompt);
    (0..100).for_each(|_| d.turn());
    assert!(d.shell.is_busy() && d.shell.take_news().is_none());
}

#[test]
fn whoever_works_elsewhere_isnt_disturbed() {
    let mut d = desk(80);
    d.shell.set_terminal(Some((80, 24)));
    for c in "less long.txt".chars() {
        d.shell.press_key(luneo_beam_shell::Key::Char(c), false, false, false);
    }
    d.shell.press_key(luneo_beam_shell::Key::Enter, false, false, false);
    d.settle();
    assert!(d.shell.is_writing());
    assert_eq!(d.shell.seat(), Seat::Prompt);
    d.shell.go_to(Seat::Prompt);
    d.settle();
    assert!(d.shell.is_writing());
    // With a line of its own one can still look what stands still.
    d.shell.set_terminal(None);
    assert_eq!(d.world.tasks().iter().filter(|t| t.id.is_some()).count(), 0);
}

#[test]
fn a_menu_has_them() {
    let mut d = desk(80);
    says(&mut d, "less long.txt");
    let open = |d: &mut Desk| {
        d.shell.menu_key(false);
        d.settle();
        for _ in 0..8 {
            if d.marked().0 == "Apps" {
                return;
            }
            d.press(0x4F);
        }
        panic!("no such menu: {:?} {:?}", d.menu(), d.marked());
    };
    open(&mut d);
    assert!(d.menu().contains(&"To the prompt"), "{:?}", d.menu());
    d.shell.text("to");
    d.press(ESCAPE);
    go(&mut d, Seat::Prompt);
    open(&mut d);
    assert!(d.menu().contains(&"less long.txt") && !d.menu().contains(&"To the prompt"), "{:?}", d.menu());
    d.shell.text("l");
    d.press(0x28);
    assert_eq!(d.shell.seat(), Seat::Program(501));
}

#[test]
fn a_line_of_the_menu_puts_it_aside() {
    let mut d = desk(80);
    says(&mut d, "edit notes.txt");
    d.shell.text("new ");
    d.settle();
    assert!(d.shell.run("echo from the menu"));
    d.settle();
    assert_eq!((d.shell.seat(), d.shell.unsaved().as_deref()), (Seat::Prompt, Some("notes.txt")));
    assert!(d.last().contains("from the menu"), "{}", d.last());
    d.run("go");
    assert!(seen(&d).starts_with("new one"), "{}", seen(&d));
}

#[test]
fn whatever_is_done_nothing_breaks() {
    let mut d = desk(40);
    let mut random = 7u64;
    let mut roll = |n: u64| {
        random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) % n
    };
    for _ in 0..4000 {
        match roll(12) {
            0 => d.shell.text("less long.txt\n"),
            1 => d.shell.text("edit notes.txt\n"),
            2 => d.shell.text("run moves\n"),
            3 => d.shell.text("mc\n"),
            4 => d.shell.text(["kill -9 501 502 503\n", "go 504\n", "go\n", "ps\n", "clear\n", "echo a\n"][roll(6) as usize]),
            5 => d.shell.text(["q", "x", "n", "1"][roll(4) as usize]),
            6 => d.press(ESCAPE),
            7 => d.shell.go_to(Seat::Prompt),
            8 => d.shell.go_to(Seat::Program(501 + roll(40) as u32)),
            9 => {
                d.shell.slowly(30);
            }
            10 => _ = d.shell.run("echo menu"),
            _ => {
                let at = d.shell.seat();
                let to = next_seat(&[], &d.shell.programs(), at);
                d.shell.go_to(to);
            }
        }
        for _ in 0..roll(60) {
            d.turn();
            assert!(d.shell.programs().len() <= MOST_ASIDE + 1);
            // Each has one line, or the screen.
            let open = lines(&d).iter().filter(|l| l.1 == Stands::Open).count();
            assert!(open <= d.shell.standing().len());
        }
    }
}
