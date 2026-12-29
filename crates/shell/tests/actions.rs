//! The mouse on the things of the transcript, and what can be done with them, also without one.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Kind, Part, Place, World};
use luneo_beam_shell::Button;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const F2: u8 = 0x3B;
const RIGHT: u8 = 0x4F;
const DOWN: u8 = 0x51;
const UP: u8 = 0x52;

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
            Part::Items { items, .. } => items.iter().position(|i| i.name == name)?,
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

/// Clicks a button of the row.
fn act(d: &mut Desk, name: &str) {
    let actions = d.shell.transcript().actions.clone().unwrap();
    let choice = actions.names.iter().position(|n| n == name).unwrap_or_else(|| panic!("{:?}", actions.names));
    let place = Place { choice, ..d.shell.transcript().focus.unwrap() };
    assert!(d.shell.does(place));
    d.shell.click(place);
    d.settle();
}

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
        assert_eq!(d.actions(), wanted);
        assert_eq!(d.focus().unwrap(), format!("<{}>", wanted[0]));
    }
    // Once more, or on nothing.
    right(&mut d, "raw.bin");
    assert_eq!((d.actions().len(), d.focus().as_deref()), (0, Some("raw.bin")));
    right(&mut d, "saves");
    d.shell.context(None);
    assert!(d.actions().is_empty());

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
    // Nothing else while it asks; its buttons can be clicked.
    right(&mut d, "saves");
    assert!(d.actions().is_empty());
    let yes = Place { choice: 0, ..d.shell.transcript().focus.unwrap() };
    assert!(d.shell.does(yes));
    d.shell.click(yes);
    d.settle();
    assert!(!d.world.has("/home/notes.txt"));
    right(&mut d, "saves");
    act(&mut d, "Go there");
    assert_eq!((typed(&d), d.shell.folder()), ("cd saves", "/home/saves"));
}

#[test]
fn games() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    right(&mut d, "Galaga");
    assert_eq!(d.actions(), ["Go on", "States", "Reset", "End"]);
    // Nothing is lost by one click.
    act(&mut d, "Reset");
    assert_eq!((d.actions(), d.world.resets), (vec!["Yes, reset", "No"], 0));
    act(&mut d, "No");
    assert_eq!((d.actions().len(), d.world.resets, d.focus().as_deref()), (0, 0, Some("Galaga")));
    right(&mut d, "Galaga");
    act(&mut d, "Reset");
    act(&mut d, "Yes, reset");
    assert_eq!((typed(&d), d.world.resets), ("reset", 1));
    right(&mut d, "Galaga");
    act(&mut d, "States");
    assert_eq!(typed(&d), "ls /c64/states");
    let picture = find(&d, "Galaga");
    d.shell.click(picture);
    d.settle();
    assert!(!d.world.guest.as_ref().unwrap().frozen);

    // Another one: this one is still open, behind it.
    d.world.freeze();
    d.settle();
    d.run("run krakout");
    d.world.freeze();
    d.settle();
    right(&mut d, "Galaga");
    assert_eq!(d.actions(), ["Go there", "States", "End"]);
    act(&mut d, "End");
    assert_eq!((typed(&d), d.world.opened().len()), ("stop Galaga", 1));
    right(&mut d, "Galaga");
    assert_eq!(d.actions(), ["Start", "Its folder", "Take name"]);
    act(&mut d, "Take name");
    assert_eq!(typing(&d), "Galaga.d64");
    // It ends while its row is there: what it offered is no longer true.
    right(&mut d, "Krakout");
    d.world.guest = None;
    d.settle();
    assert!(d.actions().is_empty());
}

#[test]
fn without_a_mouse() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    // Nothing to do anything with.
    d.press(F2);
    assert_eq!(d.focus(), None);
    d.run("ls");
    d.press(F2);
    assert_eq!((d.focus().as_deref(), d.actions().len()), (Some("<Open>"), 3));
    d.press(RIGHT);
    assert_eq!(d.focus().as_deref(), Some("<Go there>"));
    for (key, focus) in [(UP, Some("saves")), (ESCAPE, Some("saves")), (F2, Some("saves")), (DOWN, None)] {
        d.press(key);
        assert_eq!((d.focus().as_deref(), d.actions().len()), (focus, 0));
        d.press(UP);
        d.press(ESCAPE);
        d.press(F2);
    }
    // Letters go to the line, as ever.
    d.shell.text("x");
    assert_eq!((typing(&d), d.focus(), d.actions().len()), ("x", None, 0));
    d.press(0x2A);

    // A pad: OK for long.
    d.push(Button::Up);
    assert_eq!(d.focus().as_deref(), Some("saves"));
    d.shell.button(Button::Ok, true);
    (0..400).for_each(|_| d.turn());
    assert!(d.actions().is_empty() && !d.shell.is_busy());
    (0..200).for_each(|_| d.turn());
    d.shell.button(Button::Ok, false);
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("<Open>"), "letting go chooses nothing");
    d.push(Button::Right);
    d.push(Button::Back);
    assert_eq!(d.focus().as_deref(), Some("saves"));
    d.press(F2);
    d.push(Button::Right);
    d.push(Button::Ok);
    assert_eq!(d.shell.folder(), "/home/saves");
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
    assert!(d.actions().is_empty());
}
