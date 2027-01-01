//! Keys, buttons and the mouse.
mod common;

use common::{Desk, Fake};
use flyback_home::{Choice, Kind, Part, Place, World};
use flyback_shell::{Button, Key, Layout, Shell};

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const TAB: u8 = 0x2B;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;

fn typing(d: &Desk) -> &str {
    &d.shell.transcript().typing
}

fn many(columns: usize) -> Desk {
    let mut w = Fake::new();
    for i in 0..8 {
        w.put(&format!("/home/saves/the state {i}"), Kind::State, b"");
    }
    let mut d = Desk::new(w, "/home/saves", columns);
    d.run("ls /games/c64");
    d.run("ls");
    d
}

#[test]
fn a_fresh_shell() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    assert_eq!(d.last(), "Flyback. help tells what it can do.");
    assert_eq!(d.focus(), None);
    d.press(ENTER);
    assert_eq!(d.shell.transcript().blocks.len(), 1);

    // What was played before the start is nobody's business but the user's.
    let mut w = Fake::new();
    w.last = Some(("Giana Sisters".into(), "/games/c64/Giana Sisters.d64".into()));
    let d = Desk::new(w, "/home", 40);
    assert_eq!(d.last(), "Flyback. help tells what it can do.");
    assert_eq!(d.focus(), None);
}

#[test]
fn from_one_game_to_the_other() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    d.run("run krakout");
    d.settle();
    let blocks = d.shell.transcript().blocks.len();
    // The kernel does it, by a key; the shell only sees another guest. However often, it is one block, and one that is there already comes down.
    for (title, more) in [("Galaga", 1), ("Krakout", 0), ("Galaga", 1)] {
        let id = d.world.opened().iter().find(|o| o.title == title).unwrap().id;
        while d.world.bring(id).is_pending() {}
        d.settle();
        assert_eq!(d.shell.transcript().blocks.len(), blocks + more, "{title}");
        assert_eq!(d.last(), format!("({title})"));
    }
    d.world.freeze();
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("Galaga"));
}

#[test]
fn several_games_by_name() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    assert_eq!(d.run("open"), "Nothing is open. run starts a game or an app.");
    for game in ["galaga", "giana", "krakout"] {
        d.run(&format!("run {game}"));
        d.world.freeze();
        d.settle();
    }
    let open = d.run("open");
    assert!(open.find("Krakout") < open.find("Giana") && open.find("Giana") < open.find("Galaga"), "{open}");
    assert_eq!(d.run("go tetris"), "go: tetris isn't open");
    assert_eq!(d.run("go g"), "go: g: 2 open ones start like this");
    d.run("go gal");
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Galaga");
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("stop giana"), "Giana Sisters ended. Its state is kept.");
    assert_eq!(d.run("stop"), "Galaga ended. Its state is kept.");
    // Without one in front the last one is meant.
    d.run("go");
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Krakout");
}

#[test]
fn letters_go_to_the_line() {
    let mut w = Fake::new();
    w.last = Some(("Galaga".into(), "/games/c64/Galaga.d64".into()));
    let mut d = Desk::new(w, "/home", 40);
    assert_eq!(d.run("pwd"), "/home");
    assert!(d.focus().is_none() && !d.world.on_screen);
}

#[test]
fn the_start_is_told_first() {
    let mut w = Fake::new();
    w.last = Some(("Galaga".into(), "/games/c64/Galaga.d64".into()));
    let mut shell = Shell::new(Layout::German, "/");
    shell.wait();
    shell.report("Memory", "948 MB", true);
    shell.turn(&mut w, 40);
    shell.report("Storage", "SD\nboot", true);
    shell.report("Network", "no\ncable", false);
    // Keys that only want to get on do nothing else.
    shell.text("\n ");
    shell.button(Button::Ok, true);
    shell.button(Button::Ok, false);
    shell.turn(&mut w, 40);
    assert_eq!(shell.transcript().blocks.len(), 1);
    let Part::Text(lines) = &shell.transcript().blocks[0].parts[0] else { panic!() };
    let lines: Vec<String> = lines.iter().map(|l| l.iter().map(|s| s.text.as_str()).collect()).collect();
    assert_eq!(lines, ["Memory   948 MB", "Storage  SD", "         boot", "Network  no", "         cable !"]);
    shell.begin();
    shell.turn(&mut w, 40);
    // The report and the greeting.
    assert_eq!(shell.transcript().blocks.len(), 2);
    assert!(shell.transcript().focus.is_none() && !shell.transcript().starting);
}

#[test]
fn pictures_from_the_network() {
    const OFF: &str = "No pictures from the network any more.";
    let mut d = Desk::new(Fake::new(), "/", 80);
    // By a key: the shell says so and stays free.
    d.world.receives = true;
    d.settle();
    assert_eq!(d.last(), "Waiting for a picture at 192.0.2.17. Super+F10 ends it.");
    assert_eq!(d.run("pwd"), "/");
    d.world.receives = false;
    d.settle();
    assert_eq!(d.last(), OFF);
    // As a program, until Escape or the key.
    for key in [true, false] {
        d.shell.text("receive\n");
        for _ in 0..50 {
            d.shell.turn(&mut d.world, 80);
        }
        assert!(d.world.receives && !d.shell.is_busy());
        if key {
            d.press(ESCAPE);
        } else {
            d.world.receives = false;
        }
        d.settle();
        assert!(!d.world.receives);
        assert_eq!(d.last().contains(OFF), !key, "{}", d.last());
        let blocks = d.shell.transcript().blocks.len();
        d.settle();
        assert_eq!(d.shell.transcript().blocks.len(), blocks);
    }
}

#[test]
fn grids() {
    // 13 letters for a state, and 24 for a game with its size.
    for (columns, across, above) in [(40, 3, "Überfall.d64"), (80, 6, "Krakout.d64")] {
        let state = |i: usize| Some(format!("the state {i}"));
        let mut d = many(columns);
        d.push(Button::Up);
        assert_eq!(d.focus(), state(0));
        d.push(Button::Right);
        d.push(Button::Down);
        assert_eq!(d.focus(), state(1 + across));
        d.push(Button::Left);
        d.push(Button::Up);
        assert_eq!(d.focus(), state(0));
        d.push(Button::Up);
        // Into the last row of the answer above.
        assert_eq!(d.focus().unwrap(), above);
        d.push(Button::Down);
        assert_eq!(d.focus(), state(0));
        for _ in 0..8usize.div_ceil(across) {
            d.push(Button::Down);
        }
        assert_eq!(d.focus(), None);
        d.push(Button::Up);
        d.press(0x4D);
        assert_eq!(d.focus(), state(7));
        d.push(Button::Right);
        assert_eq!(d.focus(), state(7));
        d.press(ESCAPE);
        assert_eq!(d.focus(), None);
    }
}

#[test]
fn only_a_pad() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    d.push(Button::Ok);
    assert_eq!(d.focus().as_deref(), Some("games"));
    d.push(Button::Ok);
    assert_eq!(d.shell.transcript().blocks.last().unwrap().typed.as_deref(), Some("ls games"));
    assert_eq!(d.focus().as_deref(), Some("c64"));
    d.push(Button::Ok);
    d.push(Button::Right);
    assert_eq!(d.focus().as_deref(), Some("Giana Sisters.d64"));
    // Back is up again, to where one was, and in the end to the line.
    d.push(Button::Back);
    assert_eq!(d.focus().as_deref(), Some("c64"));
    d.push(Button::Back);
    assert_eq!(d.focus().as_deref(), Some("games"));
    d.push(Button::Back);
    d.push(Button::Back);
    assert_eq!(d.focus(), None);
    // Lines to go through.
    d.push(Button::Right);
    assert_eq!(typing(&d), "ls");
    d.push(Button::Right);
    d.push(Button::Right);
    assert_eq!(typing(&d), "ls home");
    d.push(Button::Right);
    assert_eq!(typing(&d), "volume");
    d.push(Button::Ok);
    assert_eq!(d.focus().as_deref(), Some("volume 65"));
    d.push(Button::Right);
    assert_eq!((d.focus().as_deref(), d.world.values["volume"].value), (Some("volume 70"), 70));
    d.push(Button::Ok);
    d.push(Button::Left);
    d.push(Button::Back);
    assert_eq!(typing(&d), "");
    // A text goes to the end, and back leads to its file.
    d.run("ls ~");
    d.push(Button::Up);
    d.push(Button::Right);
    d.push(Button::Ok);
    assert_eq!((d.last().as_str(), d.focus()), ("Schöne Grüße", None));
    d.push(Button::Back);
    assert_eq!(d.focus().as_deref(), Some("Ein Brief.txt"));
}

#[test]
fn only_a_keyboard() {
    let mut d = Desk::new(Fake::new(), "/games", 40);
    d.run("ls");
    assert_eq!(d.focus(), None);
    d.press(UP);
    assert_eq!(typing(&d), "ls");
    d.press(DOWN);
    assert_eq!(typing(&d), "");
    d.press(TAB);
    assert_eq!(d.focus().as_deref(), Some("c64"));
    d.press(ENTER);
    assert_eq!(d.focus().as_deref(), Some("Galaga.d64"));
    d.press(RIGHT);
    d.press(ENTER);
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Giana Sisters");
    d.world.freeze();
    d.settle();
    d.shell.text("l");
    assert_eq!((d.focus(), typing(&d)), (None, "l"));
    // What is on the line stays when something is chosen.
    d.shell.key(0xE1, true);
    d.press(UP);
    d.shell.key(0xE1, false);
    assert_eq!(d.focus().as_deref(), Some("Giana Sisters"));
    d.press(ENTER);
    assert!(d.world.on_screen);
    assert_eq!(typing(&d), "l");
    // A value is put on the line.
    d.world.freeze();
    d.settle();
    d.press(ESCAPE);
    d.press(ESCAPE);
    d.run("ls /c64/video");
    d.press(TAB);
    d.press(ENTER);
    assert_eq!(typing(&d), "/c64/video/border = ");
    d.run("5");
    assert_eq!(d.world.data("/c64/video/border"), "5");
}

#[test]
fn completion() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 40);
    let mut tab = |line: &str, times: usize| {
        d.shell.text(line);
        for _ in 0..times {
            d.press(TAB);
        }
        let typed = typing(&d).to_string();
        d.press(ESCAPE);
        typed
    };
    assert_eq!(tab("gre", 1), "grep ");
    assert_eq!(tab("vol", 1), "volume ");
    assert_eq!(tab("run k", 1), "run Krakout.d64 ");
    assert_eq!(tab("run ü", 1), "run Überfall.d64 ");
    assert_eq!(tab("run g", 1), "run Galaga.d64 ");
    assert_eq!(tab("run g", 2), "run \"Giana Sisters.d64\" ");
    assert_eq!(tab("run g", 3), "run Galaga.d64 ");
    assert_eq!(tab("cd ../m", 1), "cd \"../My Songs/");
    assert_eq!(tab("cd ../l", 1), "cd ../l");
    assert_eq!(tab("ls /g", 2), "ls /games/c64/");
    assert_eq!(tab("cat ~/ein", 1), "cat \"~/Ein Brief.txt\" ");
    assert_eq!(tab("nothing/x", 2), "nothing/x");
    assert_eq!((tab("load l", 1), tab("load b", 1), tab("save 3", 1)), ("load last ".into(), "load before ".into(), "save 3 ".into()));
    assert_eq!(d.run("cat \"~/Ein Brief.txt\" "), "Schöne Grüße");

    // The hint, and taking it.
    d.run("clear");
    d.shell.text("run gia");
    d.settle();
    assert_eq!(d.shell.transcript().hint, "na Sisters.d64");
    d.press(RIGHT);
    assert_eq!(typing(&d), "run \"Giana Sisters.d64\"");
    d.press(ESCAPE);
    d.shell.text("cat");
    assert_eq!(d.shell.transcript().hint, " \"~/Ein Brief.txt\"");
    d.press(LEFT);
    assert_eq!(d.shell.transcript().hint, "");
}

#[test]
fn completion_waits_for_a_command() {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    d.world.put("/home/big", Kind::File, &[1; 300_000]);
    d.shell.text("cp big big2\n");
    (0..10).for_each(|_| d.turn());
    d.shell.text("cat no");
    d.press(TAB);
    assert_eq!(typing(&d), "cat notes.txt ");
    assert!(d.world.has("/home/big2"));
}

#[test]
fn lines_wait_for_each_other() {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    d.shell.text("echo a > x\necho b >> x\ncat x\n");
    d.settle();
    assert_eq!(d.last(), "a\nb");
}

#[test]
fn a_mouse() {
    let mut d = Desk::new(Fake::new(), "/games", 40);
    d.run("ls c64");
    d.run("volume");
    let blocks = d.shell.transcript().blocks.len();
    let slider = Place { block: blocks - 1, part: 0, choice: 0 };
    for value in [10, 20, 300] {
        d.shell.drag(slider, value);
    }
    d.settle();
    assert_eq!(d.world.values["volume"].value, 100);
    d.shell.click(slider);
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("volume 100"));
    d.shell.click(Place { block: blocks - 2, part: 0, choice: 3 });
    d.settle();
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Krakout");
    // Nothing is there.
    d.shell.click(Place { block: 99, part: 0, choice: 0 });
    d.shell.click(Place { block: 0, part: 0, choice: 0 });
    d.shell.drag(Place { block: blocks - 2, part: 0, choice: 1 }, 5);
    d.settle();
    d.shell.wheel(3);
    assert_eq!((d.shell.transcript().back, d.focus()), (3, None));
    d.shell.wheel(1000);
    assert!(d.shell.transcript().back < 200);
    d.shell.scrolled(12);
    d.shell.wheel(-3);
    assert_eq!(d.shell.transcript().back, 9);
    d.shell.text("abc");
    assert_eq!(d.shell.transcript().back, 0);
    d.shell.click_line(1);
    d.shell.text("X");
    assert_eq!(typing(&d), "aXbc");
}

#[test]
fn sliders_show_the_truth() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    d.run("volume");
    d.run("volume = 12");
    let blocks = &d.shell.transcript().blocks;
    assert!(matches!(blocks[blocks.len() - 2].parts[..], [Part::Slider { value: 12, .. }]));
}

#[test]
fn keys_that_are_held() {
    let mut d = Desk::new(Fake::new(), "/", 40);
    d.shell.key(4, true);
    (0..401).for_each(|_| d.turn());
    assert_eq!(typing(&d), "aa");
    (0..36).for_each(|_| d.turn());
    assert_eq!(typing(&d), "aaa");
    d.shell.release();
    (0..500).for_each(|_| d.turn());
    assert_eq!(typing(&d), "aaa");
    d.shell.set_layout(Layout::Us);
    d.press(0x1C);
    assert_eq!(typing(&d), "aaay");
}

#[test]
fn questions_wait_while_one_looks_around() {
    let mut d = Desk::new(Fake::new(), "/home", 40);
    d.run("ls");
    d.run("rm notes.txt");
    d.push(Button::Up);
    assert_eq!(d.focus().as_deref(), Some("notes.txt"));
    d.push(Button::Down);
    assert_eq!(d.focus().as_deref(), Some("Remove"));
    // Clearing keeps it.
    d.shell.key(0xE0, true);
    d.press(0x0F);
    d.shell.key(0xE0, false);
    assert_eq!((d.shell.transcript().blocks.len(), d.focus().as_deref()), (1, Some("Remove")));
    d.shell.text("r");
    d.settle();
    assert!(!d.world.has("/home/notes.txt") && !d.shell.is_busy());
}

#[test]
fn a_guest_that_was_there_before() {
    let mut w = Fake::new();
    w.slow = 0;
    assert!(w.start("/games/c64/Galaga.d64").is_ready());
    w.freeze();
    let mut d = Desk::new(w, "/", 40);
    assert_eq!((d.last().as_str(), d.focus().as_deref()), ("(Galaga)", Some("Galaga")));
    // It ends by itself.
    d.world.guest = None;
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("Galaga"));
    assert_eq!(d.last(), "(Galaga, still)");
}

#[test]
fn a_guest_that_crashes() {
    let mut w = Fake::new();
    w.slow = 0;
    assert!(w.start("/games/c64/Galaga.d64").is_ready());
    w.freeze();
    let mut d = Desk::new(w, "/", 40);
    (d.world.guest, d.world.crash) = (None, Some("made to (probe.rs:1)".into()));
    d.settle();
    assert!(d.last().contains("crashed: made to (probe.rs:1)"), "{}", d.last());
    // The shell is as it was.
    d.run("echo still here");
    assert!(d.last().contains("still here"), "{}", d.last());
}

/// What is in no folder: settings of the guest and who is in the list of `dial`.
#[test]
fn tab_knows_names() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    d.world.put("/home/dial.txt", Kind::File, b"# mine\nThe Hub: telnet 198.51.100.7\nThe Pit: ssh me@198.51.100.7\nAda: telnet 198.51.100.8\n");
    let tab = |d: &mut Desk, line: &str| {
        d.shell.text(line);
        d.settle();
        d.press(TAB);
        d.settle();
        let typed = d.shell.transcript().typing.clone();
        d.shell.press_key(Key::Ctrl('c'), false, true, false);
        d.settle();
        typed
    };
    assert_eq!(tab(&mut d, "option ch"), "option ch");
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    d.world.options = vec![Choice { name: "chips", values: &["ocs", "ecs"], now: 0, at_once: false, means: None }, Choice { name: "memory", values: &["512k", "1m", "2m"], now: 1, at_once: false, means: None }];
    for (line, whole) in [
        ("option ch", "option chips "), ("option ", "option chips "), ("option chips e", "option chips ecs "), ("option CHIPS ", "option CHIPS ocs "), ("option memory 1", "option memory 1m "),
        ("option speed ", "option speed "), ("option chips ecs ", "option chips ecs "),
        ("dial ad", "dial add "), ("dial ada", "dial Ada "), ("dial the h", "dial the h"), ("dial \"the h", "dial \"The Hub\" "), ("dial the", "dial \"The "), ("dial re", "dial remove "),
        ("dial remove a", "dial remove Ada "), ("dial remove \"the p", "dial remove \"The Pit\" "), ("dial add a", "dial add a"),
    ] {
        assert_eq!(tab(&mut d, line), whole, "{line}");
    }
}
