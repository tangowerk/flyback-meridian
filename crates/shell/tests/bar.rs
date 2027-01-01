//! The bar and its menus: what is in them, by mouse, keys and pads, and the mouse on the things of the transcript.
mod common;

use common::{Desk, Fake};
use flyback_home::{BarSpot, Kind, Part, Place, Setting, Sheet, Wish, World};
use flyback_shell::{Button, Key};

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const F2: u8 = 0x3B;
const RIGHT: u8 = 0x4F;
const LEFT: u8 = 0x50;
const END: u8 = 0x4D;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;
const TAB: u8 = 0x2B;

fn typing(d: &Desk) -> &str {
    &d.shell.transcript().typing
}

fn typed(d: &Desk) -> &str {
    d.shell.transcript().blocks.last().unwrap().typed.as_deref().unwrap_or("")
}

/// The last thing of this name.
fn find(d: &Desk, name: &str) -> Place {
    let blocks = d.shell.transcript().blocks.iter().enumerate().rev();
    let mut all = blocks.flat_map(|(block, b)| b.parts.iter().enumerate().map(move |(part, p)| (block, part, p)));
    all.find_map(|(block, part, p)| {
        let choice = match p {
            Part::Items(items) => items.iter().position(|i| i.name == name)?,
            Part::Guest { title, .. } => (title == name).then_some(0)?,
            Part::Buttons(names) => names.iter().position(|n| n == name)?,
            Part::Slider { name: n, .. } => (n == name).then_some(0)?,
            _ => return None,
        };
        Some(Place { block, part, choice })
    }).unwrap_or_else(|| panic!("no {name}"))
}

fn right(d: &mut Desk, name: &str) {
    let place = find(d, name);
    d.shell.context(Some(place));
    d.settle();
}

fn title(d: &Desk, name: &str) -> BarSpot {
    BarSpot::Title(d.shell.transcript().bar.titles.iter().position(|t| t == name).unwrap_or_else(|| panic!("no {name}")))
}

fn entry(d: &Desk, name: &str) -> BarSpot {
    let entries = &d.shell.transcript().bar.open.as_ref().expect("a menu").entries;
    BarSpot::Entry(entries.iter().position(|e| e.name == name).unwrap_or_else(|| panic!("no {name}: {entries:?}")))
}

/// Clicks it in the menu that is open.
fn act(d: &mut Desk, name: &str) {
    let spot = Some(entry(d, name));
    assert!(d.shell.bar_down(spot) && d.shell.bar_up(spot));
    d.settle();
}

fn click(d: &mut Desk, menu: &str, name: &str) {
    let spot = Some(title(d, menu));
    assert!(d.shell.bar_down(spot));
    d.settle();
    d.shell.bar_up(spot);
    assert_eq!(d.marked(), (menu, ""));
    act(d, name);
}

const FOLDER: [&str; 3] = ["List folder", "Up one folder", "Home folder"];

#[test]
fn files() {
    let mut w = Fake::new();
    w.put("/home/go.sh", Kind::File, b"echo went");
    w.put("/home/raw.bin", Kind::File, b"x");
    let mut d = Desk::new(w, "/home", 80);
    d.run("ls");
    d.shell.text("echo ");
    for (name, wanted) in [
        ("saves", &["Open", "Go there", "Take name"][..]), ("notes.txt", &["Open", "Edit", "Take name", "Delete"]), ("go.sh", &["Run", "Edit", "Take name", "Delete"]), ("raw.bin", &["Open", "Take name", "Delete"]),
    ] {
        right(&mut d, name);
        assert_eq!((d.menu(), d.marked(), d.focus().as_deref()), ([wanted, &FOLDER].concat(), ("File", ""), Some(name)));
        assert_eq!(d.shell.transcript().bar.open.as_ref().unwrap().entries[0].name, name);
        // Once more: away with it.
        right(&mut d, name);
        assert!(d.menu().is_empty());
    }
    d.shell.context(None);
    d.settle();
    assert_eq!(d.menu().len(), 6, "for what has the focus");
    // A click beside it only closes it.
    assert!(d.shell.bar_down(None) && !d.shell.bar_down(None));

    right(&mut d, "Ein Brief.txt");
    act(&mut d, "Take name");
    assert_eq!((typing(&d), d.focus()), ("echo \"Ein Brief.txt\"", None));
    // A space only where there is none, and what is on the line stays.
    let place = find(&d, "saves");
    d.shell.take_name(place);
    assert_eq!(typing(&d), "echo \"Ein Brief.txt\" saves");
    right(&mut d, "notes.txt");
    act(&mut d, "Delete");
    assert_eq!((typed(&d), typing(&d)), ("rm notes.txt", "echo \"Ein Brief.txt\" saves"));
    assert!(d.world.has("/home/notes.txt") && d.shell.is_busy(), "it asks first");
    // Its buttons can be clicked, but not while a menu is over them.
    let yes = Place { choice: 0, ..d.shell.transcript().focus.unwrap() };
    right(&mut d, "saves");
    assert_eq!((d.menu(), d.shell.does(yes)), (FOLDER.to_vec(), false));
    d.press(ESCAPE);
    assert!(d.shell.does(yes) && d.shell.is_busy());
    d.shell.click(yes);
    d.settle();
    assert!(!d.world.has("/home/notes.txt"));
    right(&mut d, "saves");
    act(&mut d, "Go there");
    assert_eq!((typed(&d), d.shell.folder()), ("cd saves", "/home/saves"));
    click(&mut d, "File", "Up one folder");
    assert_eq!((typed(&d), d.shell.folder()), ("cd ..", "/home"));
}

#[test]
fn games() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    assert_eq!(d.shell.transcript().bar.titles, ["Flyback", "File", "Edit", "View", "Apps"]);
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    // The picture of the one in front stands for it.
    right(&mut d, "Galaga");
    assert_eq!((d.marked().0, d.menu()), ("Galaga", vec!["Go on", "Save state...", "Load state...", "Back 10 seconds", "Fast forward", "Joystick in port 2", "List states", "Reset...", "End game"]));
    act(&mut d, "Reset...");
    assert_eq!((d.world.wishes.as_slice(), d.menu().len()), (&[Wish::Show(Sheet::Reset)][..], 0));
    // Back from there one is where one was, and the joystick keeps it open.
    d.shell.reopen_bar();
    d.settle();
    assert_eq!(d.marked(), ("Galaga", "Reset..."));
    d.press(UP);
    d.press(UP);
    d.press(ENTER);
    assert_eq!((d.world.wishes.last(), d.marked()), (Some(&Wish::SwapPorts), ("Galaga", "Joystick in port 2")));
    act(&mut d, "List states");
    assert_eq!(typed(&d), "ls /c64/states");
    click(&mut d, "Galaga", "Go on");
    assert!(!d.world.guest.as_ref().unwrap().frozen);

    // Another one: this one is still open, behind it.
    d.world.freeze();
    d.settle();
    d.run("run krakout");
    d.world.freeze();
    d.settle();
    right(&mut d, "Galaga");
    assert_eq!((d.marked().0, &d.menu()[..3]), ("File", &["Go there", "States", "End"][..]));
    act(&mut d, "End");
    assert_eq!((typed(&d), d.world.opened().len()), ("stop Galaga", 1));
    right(&mut d, "Galaga");
    assert_eq!(d.menu()[..3], ["Start", "Its folder", "Take name"]);
    act(&mut d, "Take name");
    assert_eq!(typing(&d), "Galaga.d64");
    // It ends while its menu is there.
    right(&mut d, "Krakout");
    assert_eq!(d.marked().0, "Krakout");
    d.world.guest = None;
    d.settle();
    assert!(d.menu().is_empty() && d.shell.transcript().bar.titles.len() == 5);
}

/// Over a game: a line of the shell brings the shell, everything else leaves the game where it is.
#[test]
fn over_a_game() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    d.run("run krakout");
    d.world.freeze();
    d.settle();
    d.run("run galaga");
    d.shell.set_over(true);
    d.shell.call_bar();
    d.settle();
    assert!(d.shell.is_bar_here() && d.menu().is_empty());
    d.shell.leave_bar();
    assert!(!d.shell.is_bar_open());
    d.shell.menu_key(false);
    // Keys that come before the menu is made aren't lost.
    d.shell.button(Button::Down, true);
    d.shell.button(Button::Down, false);
    d.settle();
    assert_eq!((d.marked(), d.menu().len()), (("Galaga", "To the shell"), 10));
    d.press(UP);
    d.press(ENTER);
    assert!(!d.shell.is_bar_open() && d.world.wishes == [Wish::GoOn] && d.world.on_screen);
    for (digit, wish) in [('4', Wish::SwapPorts), ('2', Wish::Show(Sheet::SaveState)), ('6', Wish::End)] {
        d.shell.close_bar();
        d.shell.menu_key(false);
        d.shell.press_key(Key::Char(digit), false, false, false);
        d.settle();
        assert_eq!(d.world.wishes.last(), Some(&wish));
    }
    // The game has ended. All of that in one turn: closed, opened and chosen, in this order.
    d.shell.reopen_bar();
    d.shell.button(Button::Back, true);
    d.shell.button(Button::Back, false);
    d.shell.menu_key(false);
    d.shell.press_key(Key::Char('4'), false, false, false);
    d.settle();
    assert_eq!((d.world.wishes.last(), d.shell.is_bar_open()), (Some(&Wish::Show(Sheet::Images)), false));
    // Through the time of the game, from the menu or with the keys that stand beside it.
    d.run("run galaga");
    for (letter, wish) in [("f", Wish::Hurry), ("b", Wish::Rewind)] {
        d.shell.menu_key(false);
        d.shell.text(letter);
        d.press(ENTER);
        assert!(d.world.wishes.last() == Some(&wish) && !d.shell.is_bar_open() && d.world.on_screen);
    }
    d.world.wishes.clear();
    d.shell.menu_key(false);
    d.press(TAB);
    d.shell.text("h");
    d.press(ENTER);
    assert_eq!((d.world.wishes.as_slice(), typed(&d), d.world.on_screen), (&[Wish::ToShell][..], "help", false));
    assert!(d.shell.take_ran() && !d.shell.take_ran());
    // An app starts without the shell between.
    d.shell.menu_key(false);
    d.push(Button::PageUp);
    d.shell.text("r");
    assert_eq!(d.marked(), ("Apps", "Ringlet"));
    d.press(ENTER);
    assert_eq!(d.world.wishes.last(), Some(&Wish::Start("/apps/ringlet".into())));
    d.shell.menu_key(false);
    d.push(Button::PageUp);
    act(&mut d, "Krakout");
    assert_eq!(typed(&d), "go Krakout");
    // What is over the shell is closed when that has the screen again.
    d.shell.menu_key(false);
    d.shell.set_over(false);
    d.settle();
    assert!(!d.shell.is_bar_open());
}

#[test]
fn without_a_mouse() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    // Nothing has the focus.
    d.press(F2);
    assert_eq!((d.focus(), d.marked()), (None, ("Flyback", "About Flyback")));
    d.press(F2);
    assert!(d.menu().is_empty());
    d.press(F2);
    for (key, marked) in [(DOWN, ("Flyback", "Help")), (UP, ("Flyback", "About Flyback")), (UP, ("Flyback", "Switch off...")), (DOWN, ("Flyback", "About Flyback")), (LEFT, ("Apps", "Games...")), (RIGHT, ("Flyback", "About Flyback")), (RIGHT, ("File", "List folder")), (END, ("File", "Home folder"))] {
        d.press(key);
        assert_eq!(d.marked(), marked);
    }
    for (letter, marked) in [("h", "Home folder"), ("L", "List folder"), ("l", "List folder"), ("x", "List folder")] {
        d.shell.text(letter);
        assert_eq!(d.marked().1, marked);
    }
    d.press(ENTER);
    assert_eq!((typed(&d), typing(&d)), ("ls", ""));
    assert_eq!(d.focus().as_deref(), Some("saves"));
    d.press(F2);
    assert_eq!((d.marked(), d.menu().len()), (("File", "Open"), 6));
    d.press(ESCAPE);
    assert_eq!((d.focus().as_deref(), d.menu().len()), (Some("saves"), 0));
    // Letters go to the line, as ever.
    d.shell.text("x");
    assert_eq!((typing(&d), d.focus()), ("x", None));
    d.press(0x2A);

    // A pad: OK for long.
    d.push(Button::Up);
    assert_eq!(d.focus().as_deref(), Some("saves"));
    d.shell.button(Button::Ok, true);
    (0..400).for_each(|_| d.turn());
    assert!(d.menu().is_empty() && !d.shell.is_busy());
    (0..200).for_each(|_| d.turn());
    d.shell.button(Button::Ok, false);
    d.settle();
    assert_eq!(d.marked(), ("File", "Open"), "letting go chooses nothing");
    d.push(Button::Back);
    assert_eq!((d.menu().len(), d.focus().as_deref()), (0, Some("saves")));
    d.press(F2);
    d.push(Button::Down);
    d.push(Button::Ok);
    assert_eq!(d.shell.folder(), "/home/saves");
    // Nobody is there any more.
    d.press(F2);
    d.now += 61_000_000;
    d.settle();
    assert!(!d.shell.is_bar_open());
}

#[test]
fn the_mouse_in_the_bar() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert!(!d.shell.bar_move(Some(BarSpot::Title(0))) && !d.shell.bar_up(None));
    // Held down: along the titles, and let go on something.
    d.shell.bar_down(Some(title(&d, "Flyback")));
    d.settle();
    d.shell.bar_move(Some(title(&d, "Edit")));
    d.settle();
    assert_eq!(d.menu(), ["Clear line", "Clear screen", "Letters..."]);
    d.shell.bar_move(Some(title(&d, "Flyback")));
    d.settle();
    let help = Some(entry(&d, "Help"));
    d.shell.bar_move(help);
    assert_eq!(d.marked(), ("Flyback", "Help"));
    d.shell.bar_move(Some(BarSpot::Ground));
    assert_eq!(d.marked(), ("Flyback", ""));
    d.shell.bar_up(help);
    d.settle();
    assert_eq!(typed(&d), "help");
    // Let go beside it: nothing. The same title twice: it closes.
    d.shell.bar_down(Some(title(&d, "Flyback")));
    d.settle();
    d.shell.bar_up(None);
    assert!(!d.shell.is_bar_open());
    for open in [true, false] {
        let spot = Some(title(&d, "View"));
        d.shell.bar_down(spot);
        d.settle();
        d.shell.bar_up(spot);
        assert_eq!(d.shell.is_bar_open(), open);
    }
    click(&mut d, "View", "40 columns");
    assert_eq!(typed(&d), "columns 40");
    click(&mut d, "View", "Mode...");
    assert_eq!(d.world.wishes, [Wish::Show(Sheet::Mode)]);
    // Whether a new mode is told, where a device has that.
    d.world.values.insert("show-mode", Setting { value: 1, min: 0, max: 1, words: &["off", "on"] });
    for (now, line) in [(0, "set show-mode off"), (1, "set show-mode on")] {
        click(&mut d, "View", "Tell a new mode");
        assert_eq!((typed(&d), d.world.values["show-mode"].value), (line, now));
    }
    // What can't be done can't be chosen, and the menu stays.
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    click(&mut d, "Edit", "Clear screen");
    assert!(d.shell.transcript().blocks.is_empty());
}

#[test]
fn while_a_text_is_open() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("edit notes.txt");
    d.shell.text("ab");
    click(&mut d, "Edit", "Undo");
    click(&mut d, "Edit", "Select all");
    click(&mut d, "Edit", "Cut");
    click(&mut d, "Edit", "Paste");
    click(&mut d, "Edit", "Paste");
    click(&mut d, "File", "Save");
    let twice = d.world.data("/home/notes.txt");
    assert_eq!(twice[..twice.len() / 2], twice[twice.len() / 2..]);
    // No line can be run now: it is dim.
    let spot = Some(title(&d, "Flyback"));
    d.shell.bar_down(spot);
    d.settle();
    assert!(!d.menu().contains(&"Help") && d.menu().contains(&"System..."));
    act_dim(&mut d, "Help");
    assert!(d.shell.is_bar_open() && d.shell.is_writing());
    click_other(&mut d, "File", "Close");
    assert!(!d.shell.is_writing());
    d.run("vi notes.txt");
    assert!(d.shell.transcript().is_whole());
    d.press(F2);
    d.press(RIGHT);
    assert_eq!(d.menu(), ["Close"]);
    d.press(ENTER);
    assert!(!d.shell.is_writing());
}

fn act_dim(d: &mut Desk, name: &str) {
    let spot = Some(entry(d, name));
    d.shell.bar_down(spot);
    d.shell.bar_up(spot);
    d.settle();
}

fn click_other(d: &mut Desk, menu: &str, name: &str) {
    let spot = Some(title(d, menu));
    d.shell.bar_move(spot);
    d.settle();
    act(d, name);
}

/// What is in front is pulled down only if there is something behind it: from the menu View, over a program from its own.
#[test]
fn pulls_down() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    let is_dim = |d: &Desk| d.shell.transcript().bar.open.as_ref().unwrap().entries.iter().find(|e| e.name == "Pull down").map(|e| e.kind == flyback_home::bar::Kind::Dim);
    d.shell.bar_down(Some(title(&d, "View")));
    d.settle();
    assert_eq!(is_dim(&d), Some(true));
    d.shell.close_bar();
    d.shell.set_pull(true);
    click(&mut d, "View", "Pull down");
    assert_eq!(d.world.wishes, [Wish::Pull]);
    // The pages that have a digit are still where Back leads to.
    d.shell.menu_key(false);
    d.settle();
    d.shell.press_key(Key::Char('1'), false, false, false);
    d.shell.reopen_bar();
    d.settle();
    assert_eq!((d.world.wishes.last(), d.marked()), (Some(&Wish::Show(Sheet::Mode)), ("View", "Mode...")));
    d.shell.close_bar();

    d.run("run galaga");
    d.shell.set_over(true);
    d.shell.menu_key(false);
    d.settle();
    let menu = d.menu();
    assert_eq!((menu[menu.len() - 3..].to_vec(), is_dim(&d)), (vec!["Pull down", "Reset...", "End game"], Some(false)));
    act(&mut d, "Pull down");
    assert_eq!((d.world.wishes.last(), d.shell.is_bar_open(), d.world.on_screen), (Some(&Wish::Pull), false, true));
    d.shell.bar_down(Some(title(&d, "View")));
    d.settle();
    assert_eq!(is_dim(&d), None);
}

/// Only the pages of the output that there is.
#[test]
fn a_crt_has_no_effects() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    for is_crt in [false, true] {
        d.world.is_crt = is_crt;
        d.shell.bar_down(Some(title(&d, "View")));
        d.settle();
        let menu = d.menu();
        assert!(menu.contains(&"Geometry...") && !menu.contains(&"PC picture..."));
        assert_eq!(menu.contains(&"Effects..."), !is_crt);
        d.shell.close_bar();
        d.settle();
    }
}

/// Over SSH F2 opens it for that terminal, and at the device nobody is disturbed.
#[test]
fn from_afar() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("run /games/c64/Galaga.d64");
    d.shell.set_over(true);
    d.shell.press_key(Key::F(2), false, false, false);
    d.settle();
    assert!(d.shell.is_bar_open() && !d.shell.is_bar_here());
    assert_eq!(d.marked().0, "Flyback");
    assert!(!d.menu().contains(&"System..."), "pages are for whoever sees the picture");
    d.shell.press_key(Key::Down { shift: false }, false, false, false);
    assert_eq!(d.marked().1, "Help");
}

/// The menu is open while the start is still being told: what it couldn't do then it can do after that.
#[test]
fn while_the_start_is_told() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.shell.wait();
    d.shell.menu_key(false);
    d.settle();
    assert_eq!(d.marked(), ("Flyback", "Sound..."));
    assert!(!d.menu().contains(&"Help"));
    d.shell.begin();
    d.settle();
    assert_eq!(d.marked(), ("Flyback", "Sound..."));
    assert!(d.menu().contains(&"Help"));
}

#[test]
fn the_clock() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let was = d.shell.transcript().bar.clock.clone();
    assert_eq!(was, "00:00");
    d.world.zone = flyback_home::Zone::parse("+5:30").unwrap();
    d.settle();
    assert_eq!(d.shell.transcript().bar.clock, "05:30");
}

#[test]
fn clicks_into_the_line() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("ls");
    d.shell.text("abc");
    d.press(UP);
    d.shell.click_line(1);
    assert_eq!((d.focus(), d.shell.transcript().cursor), (None, 1));
    d.shell.click_line(99);
    d.shell.text("d");
    assert_eq!(typing(&d), "abcd");
    d.press(ENTER);
}

#[test]
fn what_a_click_does() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("volume");
    let volume = find(&d, "volume");
    d.shell.take_name(volume);
    assert_eq!(typing(&d), "volume");
    assert!(d.shell.does(volume) && !d.shell.does(Place { block: 0, part: 0, choice: 0 }) && !d.shell.does(Place { block: 77, ..volume }));
    right(&mut d, "volume");
    assert_eq!(d.menu(), FOLDER);
}

/// What is pressed between the choice of a page and its opening is meant for the page, not for the line.
#[test]
fn keys_wait_for_a_page() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    // All in one turn: the menu isn't even made.
    d.shell.menu_key(false);
    d.shell.text("822");
    d.shell.button(Button::Ok, true);
    d.shell.button(Button::Ok, false);
    d.shell.turn(&mut d.world, 80);
    assert_eq!(d.world.wishes, [Wish::Show(Sheet::System)]);
    assert_eq!((d.shell.take_page_keys(), typing(&d)), (Some(vec![Key::Char('2'), Key::Char('2'), Key::Enter]), ""));
    // The menu is there, the rest comes with the choice. A terminal goes on with the line.
    d.shell.menu_key(false);
    d.settle();
    d.shell.text("8");
    assert!(d.shell.waits_for_page() && !d.shell.is_bar_open());
    d.shell.text("2");
    d.shell.button(Button::Down, true);
    d.shell.press_key(Key::Char('x'), false, false, false);
    d.shell.turn(&mut d.world, 80);
    assert_eq!((d.shell.take_page_keys(), typing(&d)), (Some(vec![Key::Char('2'), Key::Down { shift: false }]), "x"));
    // Nothing is kept once it was told.
    d.shell.button(Button::Down, false);
    d.shell.text("y");
    d.shell.turn(&mut d.world, 80);
    assert_eq!((d.shell.take_page_keys(), typing(&d)), (None, "xy"));
}

/// With a controller the menu stands at the left edge, and there the arrows go up and down through the menus. Over a game it does so for everybody.
#[test]
fn as_a_column() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let is_column = |d: &Desk| { let b = &d.shell.transcript().bar; (b.column && b.open.is_some(), b.on_edge) };
    d.shell.menu_key(false);
    d.settle();
    assert_eq!(is_column(&d), (false, false));
    d.shell.menu_key(true);
    d.settle();
    assert!(!d.shell.is_bar_open(), "either of them closes it");
    // That was the controller's key, and this is the keyboard's.
    d.press(F2);
    d.settle();
    assert_eq!((is_column(&d), d.shell.is_bar_open()), ((false, false), true));
    d.press(F2);
    d.settle();
    d.shell.menu_key(true);
    d.settle();
    assert_eq!((is_column(&d), d.marked()), ((true, false), ("Flyback", "About Flyback")));
    for (button, on_edge, marked) in [
        (Button::Right, false, ("Flyback", "About Flyback")), (Button::Down, false, ("Flyback", "Help")), (Button::Left, true, ("Flyback", "")), (Button::Left, true, ("Flyback", "")), (Button::Down, true, ("File", "")),
        (Button::Up, true, ("Flyback", "")), (Button::Up, true, ("Apps", "")), (Button::Right, false, ("Apps", "Games...")), (Button::PageDown, false, ("Flyback", "About Flyback")), (Button::PageUp, false, ("Apps", "Games...")),
        (Button::Left, true, ("Apps", "")), (Button::PageUp, true, ("View", "")), (Button::Ok, false, ("View", "40 columns")),
    ] {
        d.push(button);
        assert_eq!((is_column(&d), d.marked()), ((true, on_edge), marked), "{button:?}");
    }
    // Letters and digits as in the bar, also from the edge.
    d.push(Button::Left);
    d.shell.text("g");
    d.settle();
    assert_eq!((is_column(&d), d.marked()), ((true, false), ("View", "Geometry...")));
    d.press(ENTER);
    assert_eq!(d.world.wishes, [Wish::Show(Sheet::Position)]);
    // After the page it is there again, where it was.
    d.shell.reopen_bar();
    d.settle();
    assert_eq!((is_column(&d), d.marked()), ((true, false), ("View", "Geometry...")));
    // With a mouse: what the pointer goes to on the edge opens, and a click there leaves it open.
    d.shell.bar_move(Some(title(&d, "Edit")));
    d.settle();
    let edit = Some(title(&d, "Edit"));
    d.shell.bar_down(edit);
    d.shell.bar_up(edit);
    d.settle();
    assert_eq!((is_column(&d).0, d.marked()), (true, ("Edit", "")));
    d.push(Button::Back);
    assert_eq!((is_column(&d), d.shell.is_bar_open()), ((false, false), false));
    // The next one who wants it has a keyboard.
    d.press(F2);
    assert_eq!((is_column(&d), d.marked()), ((false, false), ("Flyback", "About Flyback")));
    d.press(ESCAPE);

    d.run("run /games/c64/Galaga.d64");
    d.shell.set_over(true);
    d.shell.menu_key(false);
    d.settle();
    assert_eq!((is_column(&d), d.marked()), ((true, false), ("Galaga", "Go on")));
    // Pushed on at the upper edge it is the bar: there the picture is pulled down.
    d.shell.close_bar();
    d.shell.call_bar();
    d.shell.bar_down(Some(title(&d, "Galaga")));
    d.settle();
    assert_eq!((is_column(&d), d.marked()), ((false, false), ("Galaga", "")));
}

/// The digits stay with what they did, whatever is missing in the menu.
#[test]
fn digits_in_the_menu_of_a_program() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    d.run("run galaga");
    d.shell.set_over(true);
    for (digit, wish) in [("1", Some(Wish::GoOn)), ("2", Some(Wish::Show(Sheet::SaveState))), ("3", Some(Wish::Show(Sheet::LoadState))), ("4", Some(Wish::SwapPorts)), ("5", Some(Wish::Show(Sheet::Reset))), ("7", Some(Wish::Hurry)), ("8", Some(Wish::Rewind)), ("9", None), ("0", None), ("6", Some(Wish::End))] {
        d.world.wishes.clear();
        d.shell.menu_key(true);
        d.settle();
        d.shell.text(digit);
        d.settle();
        assert_eq!(d.world.wishes.last(), wish.as_ref(), "{digit}");
        d.shell.close_bar();
    }
}
