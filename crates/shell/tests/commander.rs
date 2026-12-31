//! The commander: its two panes, what it does with files, and what happens when that goes wrong in the middle.

mod common;

use common::{Desk, Fake, NOW};
use luneo_beam_home::*;
use luneo_beam_shell::{Button, Key, MouseAct, MouseButton};
use std::sync::Arc;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const BACK: u8 = 0x2A;
const TAB: u8 = 0x2B;
const SPACE: u8 = 0x2C;
const INSERT: u8 = 0x49;
const DOWN: u8 = 0x51;
const LEFT: u8 = 0x50;
const END: u8 = 0x4D;
const HOME: u8 = 0x4A;

/// F1 is 1.
fn f(n: u8) -> u8 {
    0x39 + n
}

fn turns(d: &mut Desk, n: usize) {
    (0..n).for_each(|_| d.turn());
}

/// Until nothing changes on the screen any more.
fn rest(d: &mut Desk) {
    let mut last = text(d);
    let mut same = 0;
    for _ in 0..4000 {
        turns(d, 60);
        let now = text(d);
        same = if now == last { same + 1 } else { 0 };
        if same == 4 {
            return;
        }
        last = now;
    }
    panic!("it never rests:\n{last}");
}

fn desk(world: Fake, columns: usize) -> Desk {
    let mut d = Desk::new(world, "/home", columns);
    d.shell.set_screen(columns);
    d
}

fn begin(d: &mut Desk, line: &str) {
    d.shell.text(line);
    d.shell.text("\n");
    turns(d, 200);
    rest(d);
}

fn try_screen(d: &Desk) -> Option<Arc<Cells>> {
    let find = |p: &Part| if let Part::Cells(c) = p { Some(c.clone()) } else { None };
    d.shell.transcript().blocks.iter().rev().find_map(|b| b.parts.iter().find_map(find))
}

fn screen(d: &Desk) -> Arc<Cells> {
    try_screen(d).unwrap_or_else(|| panic!("no screen: {}", d.last()))
}

fn text(d: &Desk) -> String {
    try_screen(d).map_or(String::new(), |s| (0..s.rows).map(|r| s.text(r).trim_end().to_string() + "\n").collect())
}

fn press(d: &mut Desk, usage: u8) {
    d.shell.key(usage, true);
    d.shell.key(usage, false);
    rest(d);
}

fn with(d: &mut Desk, modifier: u8, usage: u8) {
    d.shell.key(modifier, true);
    press(d, usage);
    d.shell.key(modifier, false);
}

fn types(d: &mut Desk, text: &str) {
    d.shell.text(text);
    rest(d);
}

/// The row that has the bar of the pane in front.
fn bar(d: &Desk) -> String {
    let s = screen(d);
    let row = (2..s.rows - 4).find(|r| (0..s.columns).any(|c| s.colour(s.cell(*r, c).paper) == AMBER)).expect("no bar");
    let from = (0..s.columns).find(|c| s.colour(s.cell(row, *c).paper) == AMBER).unwrap();
    let to = (from..s.columns).find(|c| s.colour(s.cell(row, *c).paper) != AMBER).unwrap_or(s.columns);
    (from..to).map(|c| s.cell(row, c).letter).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

const AMBER: u32 = 0xFF_C040;

/// Below the panes.
fn note(d: &Desk) -> String {
    let s = screen(d);
    s.text(s.rows - 2).trim().into()
}

fn is_over(d: &mut Desk) {
    d.settle();
    assert!(!d.shell.is_busy() && !d.shell.is_writing(), "{}", text(d));
}

/// The words in the box.
fn asked(d: &Desk) -> String {
    let s = screen(d);
    let all: String = (0..s.rows * s.columns).map(|i| s.cell(i / s.columns, i % s.columns)).map(|c| if [0xC8_D0E0, AMBER].contains(&s.colour(c.paper)) && !"║╔╗╚╝═".contains(c.letter) { c.letter } else { ' ' }).collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Presses the button of the mouse on this cell and lets it go.
fn click(d: &mut Desk, row: usize, column: usize, button: MouseButton) {
    point(d, row, column, MouseAct::Down(button));
    point(d, row, column, MouseAct::Up(button));
    rest(d);
}

fn point(d: &mut Desk, row: usize, column: usize, act: MouseAct) {
    let place = d.shell.transcript().focus.expect("no focus");
    assert!(d.shell.mouse_there(place, (row, column), act), "the mouse isn't its own");
    turns(d, 60);
}

fn push(d: &mut Desk, button: Button) {
    d.shell.button(button, true);
    d.shell.button(button, false);
    rest(d);
}

/// Copies are at work for a while.
fn works(d: &mut Desk) {
    for _ in 0..2000 {
        if !d.world.is_waiting() && !["Copy", "Move", "Delete", "Unpack", "Pack"].iter().any(|w| note(d).starts_with(w)) {
            break;
        }
        turns(d, 20);
    }
    rest(d);
}

/// Goes to it by its name.
fn to(d: &mut Desk, name: &str) {
    types(d, name);
    let found = bar(d);
    assert!(found.starts_with(name), "{found}");
    let row = found;
    press(d, ESCAPE);
    assert_eq!(bar(d), row);
}

/// All that begins with this.
fn names(d: &Desk, start: &str) -> Vec<String> {
    d.world.nodes.keys().filter(|p| p.starts_with(start)).map(|p| p[start.len()..].to_string()).collect()
}

#[test]
fn looks_around() {
    let mut d = desk(Fake::new(), 80);
    begin(&mut d, "mc . /games/c64");
    let t = text(&d);
    assert!(t.starts_with("╔═════════════════ ~ ══════════════════╗┌───────────── /games/c64 ─────────────┐\n"), "{t}");
    assert!(t.contains("║ Ein Brief.txt             16 26-12-27║│ Giana Sisters.d64       1.9k 26-12-27│"), "{t}");
    assert!(t.ends_with("1Help   2Rename 3View   4Edit   5Copy   6Move   7Folder 8Delete 9Menu   10End\n"), "{t}");
    assert_eq!((screen(&d).rows, bar(&d)), (25, "saves 0 26-12-27".into()));
    press(&mut d, TAB);
    assert_eq!(bar(&d), "Galaga.d64 1.9k 26-12-27");
    press(&mut d, END);
    assert!(bar(&d).starts_with("Überfall.d64"));
    // Up, and the folder that it came from has the bar.
    press(&mut d, BACK);
    assert_eq!(bar(&d), "c64 9.8k 26-12-27");
    press(&mut d, HOME);
    assert_eq!(bar(&d), ".. ▲");
    press(&mut d, ENTER);
    assert_eq!(bar(&d), "games 9.8k 26-12-27");
    press(&mut d, ENTER);
    press(&mut d, ENTER);
    types(&mut d, "über");
    assert_eq!(bar(&d), "Überfall.d64 1.9k 26-12-27");
    assert!(text(&d).contains("Find: über_  1"));
    press(&mut d, BACK);
    press(&mut d, ESCAPE);
    assert!(!text(&d).contains("Find") && bar(&d).starts_with("Über"));
    // By a path, and one that isn't there.
    types(&mut d, "~");
    press(&mut d, ENTER);
    assert!(bar(&d).starts_with("saves"));
    types(&mut d, "/nowhere");
    press(&mut d, ENTER);
    assert!(text(&d).contains("/nowhere: "), "{}", text(&d));
    press(&mut d, DOWN);
    assert!(!text(&d).contains("/nowhere") && bar(&d).starts_with("Ein Brief"));
    // The shell is where the pane was, and the next time all is as before.
    press(&mut d, f(10));
    is_over(&mut d);
    assert_eq!(d.run("pwd"), "/home");
    begin(&mut d, "mc");
    assert!(bar(&d).starts_with("Ein Brief"), "{}", text(&d));
    press(&mut d, ESCAPE);
    is_over(&mut d);
    assert!(d.run("mc /nowhere").contains("/nowhere: "));
    assert!(d.run("mc / / /").starts_with("mc: "));
    assert!(d.run("mc | cat").contains("needs the screen"));
}

#[test]
fn a_narrow_screen_has_one_pane() {
    let mut d = desk(Fake::new(), 38);
    begin(&mut d, "mc /home /games/c64");
    let t = text(&d);
    assert!(t.lines().all(|l| l.chars().count() <= 38) && t.starts_with("╔════════════════ ~ ═════════════════╗\n"), "{t}");
    assert!(t.ends_with(" Tab: /games/c64\n3View 5Copy 6Move 8Del 9Menu 10End\n"), "{t}");
    press(&mut d, TAB);
    assert_eq!((bar(&d), note(&d)), ("Galaga.d64 1.9k".into(), "Tab: ~".into()));
    for (usage, words) in [(f(1), "Controller"), (f(9), "New folder"), (f(5), "Copy Galaga.d64 to:")] {
        press(&mut d, usage);
        let t = text(&d);
        assert!(t.contains(words) && t.lines().all(|l| l.chars().count() <= 38), "{t}");
        press(&mut d, ESCAPE);
    }
    // A terminal elsewhere may have any size.
    for size in [(20, 5), (32, 12), (131, 60), (1000, 1000), (0, 0)] {
        d.shell.set_terminal(Some(size));
        rest(&mut d);
        for usage in [f(1), f(9), f(5), f(8)] {
            press(&mut d, usage);
            press(&mut d, ESCAPE);
        }
        assert_eq!(screen(&d).columns, size.0.clamp(32, 132));
    }
}

#[test]
fn orders_and_marks() {
    let mut world = Fake::new();
    for (name, size, time) in [("b.txt", 5000, 3), ("a.crt", 10, 9), ("c.txt", 300, 5), ("big", 0, 1)] {
        let kind = if name == "big" { Kind::Folder } else { Kind::File };
        world.put(&format!("/home/{name}"), kind, &vec![1; size]);
        world.nodes.get_mut(&format!("/home/{name}")).unwrap().time = NOW + time * 86400;
    }
    world.put("/home/big/x", Kind::File, &[1; 9000]);
    let mut d = desk(world, 80);
    begin(&mut d, "mc");
    let order = |d: &Desk| -> String {
        let s = screen(d);
        (3..11).map(|r| s.text(r).chars().skip(2).take(22).collect::<String>().trim().to_string()).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(order(&d), "big saves a.crt b.txt c.txt Ein Brief.txt notes.txt");
    for (key, wanted) in [("size", "big saves b.txt c.txt notes.txt Ein Brief.txt a.crt"), ("date", "big saves a.crt c.txt b.txt Ein Brief.txt notes.txt"), ("kind", "big saves a.crt b.txt c.txt Ein Brief.txt notes.txt")] {
        with(&mut d, 0xE0, 0x16);
        ["size", "date", "kind"].iter().take_while(|k| **k != key).for_each(|_| press(&mut d, DOWN));
        press(&mut d, DOWN);
        press(&mut d, ENTER);
        assert_eq!(order(&d), wanted, "{key}");
    }
    // The size of folders counts, too, and is known by itself.
    assert!(text(&d).contains("║ big                     8.7k"), "{}", text(&d));
    // The same once more turns it round.
    click(&mut d, 1, 30, MouseButton::Left);
    click(&mut d, 1, 30, MouseButton::Left);
    assert_eq!(order(&d), "saves big a.crt Ein Brief.txt notes.txt c.txt b.txt");
    click(&mut d, 1, 5, MouseButton::Left);
    press(&mut d, HOME);
    press(&mut d, DOWN);
    press(&mut d, INSERT);
    press(&mut d, DOWN);
    press(&mut d, SPACE);
    assert!(text(&d).contains(" 2 marked, 10"), "{}", text(&d));
    types(&mut d, "+");
    types(&mut d, "*.TXT");
    press(&mut d, ENTER);
    assert!(text(&d).contains(" 6 marked, 5.2k"), "{}", text(&d));
    types(&mut d, "-");
    types(&mut d, "?.txt");
    press(&mut d, ENTER);
    assert!(text(&d).contains(" 4 marked, "), "{}", text(&d));
    types(&mut d, "*");
    assert!(text(&d).contains(" 3 marked, 5.1k"), "{}", text(&d));
    // Marks stay when it is read again, by their names.
    d.world.put("/home/aa", Kind::File, b"new");
    with(&mut d, 0xE0, 0x15);
    assert!(text(&d).contains(" 3 marked, 5.1k") && text(&d).contains("║√saves") && text(&d).contains("║ aa "), "{}", text(&d));
}

#[test]
fn copies_and_asks() {
    let mut world = Fake::new();
    for n in 1..=6 {
        world.put(&format!("/home/saves/{n}.txt"), Kind::File, format!("new {n}").as_bytes());
    }
    for n in 2..=6 {
        world.put(&format!("/games/saves/{n}.txt"), Kind::File, b"old");
        world.nodes.get_mut(&format!("/games/saves/{n}.txt")).unwrap().time += if n > 4 { 86400 } else { 0 };
    }
    world.put("/games/saves", Kind::Folder, b"");
    let mut d = desk(world, 80);
    begin(&mut d, "mc /home /games");
    press(&mut d, f(5));
    assert!(text(&d).contains("Copy saves to:") && text(&d).contains("║ /games/ "), "{}", text(&d));
    press(&mut d, ENTER);
    assert!(text(&d).contains("/games/saves/2.txt is there already. Replace it?"), "{}", text(&d));
    // Whoever is quick and only presses Enter loses nothing.
    turns(&mut d, 1000);
    press(&mut d, ENTER);
    assert!(text(&d).contains("/games/saves/3.txt is there"), "{}", text(&d));
    turns(&mut d, 1000);
    types(&mut d, "r");
    assert!(text(&d).contains("/games/saves/4.txt is there"), "{}", text(&d));
    // The others only if they are newer: 4 has the same age, the last two are newer already.
    d.world.nodes.get_mut("/games/saves/4.txt").unwrap().time -= 10;
    turns(&mut d, 1000);
    types(&mut d, "n");
    press(&mut d, 0x4F);
    works(&mut d);
    let now: Vec<String> = (1..=6).map(|n| d.world.data(&format!("/games/saves/{n}.txt"))).collect();
    assert_eq!(now, ["new 1", "old", "new 3", "old", "old", "old"], "{}", text(&d));
}

#[test]
fn moves_and_names() {
    let mut world = Fake::new();
    world.plug("STICK");
    world.put("/home/saves/deep", Kind::Folder, b"");
    world.put("/home/saves/deep/a.bin", Kind::File, &vec![7; 700_000]);
    let mut d = desk(world, 80);
    begin(&mut d, "mc /home /usb/STICK");
    press(&mut d, f(6));
    press(&mut d, ENTER);
    works(&mut d);
    assert_eq!((names(&d, "/home/saves"), d.world.data("/usb/STICK/saves/deep/a.bin").len()), (vec![], 700_000), "{}", text(&d));
    assert_eq!(note(&d), "1 file moved");
    // One file to a new name.
    to(&mut d, "notes.txt");
    press(&mut d, f(5));
    types(&mut d, "other.txt");
    press(&mut d, ENTER);
    works(&mut d);
    assert_eq!(d.world.data("/home/other.txt"), d.world.data("/home/notes.txt"));
    press(&mut d, f(2));
    types(&mut d, "Letters.txt");
    press(&mut d, ENTER);
    assert!(d.world.has("/home/letters.txt") && !d.world.has("/home/notes.txt") && bar(&d).starts_with("Letters.txt"));
    press(&mut d, f(2));
    types(&mut d, "other.txt");
    press(&mut d, ENTER);
    assert!(text(&d).contains("other.txt is there already"), "{}", text(&d));
    press(&mut d, ENTER);
    for bad in ["a/b", "a:b", ".."] {
        press(&mut d, f(7));
        types(&mut d, bad);
        press(&mut d, ENTER);
        assert!(text(&d).contains("no folder can have this name"), "{}", text(&d));
        press(&mut d, ENTER);
    }
    press(&mut d, f(7));
    press(&mut d, ENTER);
    assert!(d.world.has("/home/new folder") && bar(&d).starts_with("New folder"), "{}", text(&d));
    press(&mut d, f(7));
    assert!(text(&d).contains("New folder 2"));
    press(&mut d, ESCAPE);
    // A folder doesn't go into itself, and nothing into a folder that isn't there.
    press(&mut d, f(6));
    types(&mut d, "New folder/x");
    press(&mut d, ENTER);
    works(&mut d);
    assert!(text(&d).contains("can't go into itself") && d.world.sounds == [(Event::Error, false)], "{}", text(&d));
    turns(&mut d, 1000);
    press(&mut d, ESCAPE);
    press(&mut d, f(5));
    types(&mut d, "nowhere/");
    press(&mut d, ENTER);
    assert!(text(&d).contains("there is no such folder"), "{}", text(&d));
}

#[test]
fn asks_twice_before_a_full_folder_goes() {
    let mut world = Fake::new();
    world.put("/home/saves/deep", Kind::Folder, b"");
    world.put("/home/saves/deep/a.bin", Kind::File, &vec![7; 3000]);
    world.put("/home/saves/b.bin", Kind::File, b"b");
    world.put("/home/empty", Kind::Folder, b"");
    let mut d = desk(world, 80);
    begin(&mut d, "mc");
    press(&mut d, f(8));
    assert!(text(&d).contains("Delete the folder empty?"), "{}", text(&d));
    press(&mut d, ENTER);
    works(&mut d);
    assert!(!d.world.has("/home/empty") && note(&d) == "1 name deleted", "{}", text(&d));
    press(&mut d, f(8));
    press(&mut d, ENTER);
    let words = asked(&d);
    assert!(words.contains("The folder saves has 2 files in it, 2.9k. All of it goes away for good."), "{}", text(&d));
    // Enter alone keeps it.
    press(&mut d, ENTER);
    works(&mut d);
    assert!(d.world.has("/home/saves/b.bin"));
    press(&mut d, f(8));
    press(&mut d, ENTER);
    types(&mut d, "d");
    works(&mut d);
    assert_eq!(names(&d, "/home/"), ["ein brief.txt", "notes.txt"]);
    to(&mut d, "notes.txt");
    press(&mut d, f(8));
    types(&mut d, "k");
    works(&mut d);
    assert!(d.world.has("/home/notes.txt"));
}

#[test]
fn long_work_is_heard() {
    let mut d = desk(many(3, 1000), 80);
    begin(&mut d, "mc /home /usb/STICK");
    press(&mut d, f(5));
    press(&mut d, ENTER);
    works(&mut d);
    assert!(d.world.sounds.is_empty() && note(&d) == "3 files copied", "{}", text(&d));
    press(&mut d, TAB);
    press(&mut d, END);
    press(&mut d, f(8));
    press(&mut d, ENTER);
    d.world.slow = 9000;
    types(&mut d, "d");
    works(&mut d);
    turns(&mut d, 30_000);
    works(&mut d);
    assert_eq!((names(&d, "/usb/stick/saves/").len(), &d.world.sounds[..]), (0, &[(Event::Done, false)][..]), "{}", text(&d));
}

fn many(files: usize, size: usize) -> Fake {
    let mut world = Fake::new();
    world.plug("STICK");
    for n in 0..files {
        world.put(&format!("/home/saves/{n:02}.bin"), Kind::File, &vec![n as u8; size]);
    }
    world
}

/// Turns until the stick has so many files, whole or not.
fn until(d: &mut Desk, files: usize) {
    for _ in 0..100_000 {
        if names(d, "/usb/stick/saves/").len() >= files {
            return;
        }
        d.turn();
    }
    panic!("nothing is copied: {}", text(d));
}

/// Also files without contents are counted while it goes on.
#[test]
fn empty_files_are_counted() {
    let mut d = desk(many(60, 0), 80);
    begin(&mut d, "mc /home /usb/STICK");
    d.world.slow = 40;
    press_only(&mut d, f(5));
    press_only(&mut d, ENTER);
    until(&mut d, 30);
    turns(&mut d, 200);
    let text = text(&d);
    let n: usize = text.split("/60").next().and_then(|t| t.rsplit(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{text}"));
    assert!((25..60).contains(&n), "{text}");
}

#[test]
fn stops_and_goes_on() {
    let mut d = desk(many(30, 900_000), 80);
    begin(&mut d, "mc /home /usb/STICK");
    d.world.slow = 40;
    press_only(&mut d, f(5));
    press_only(&mut d, ENTER);
    until(&mut d, 5);
    assert!(note(&d).starts_with("Copy 0") && note(&d).contains("/30"), "{}", note(&d));
    // The panes can be used meanwhile.
    press_only(&mut d, DOWN);
    assert!(bar(&d).starts_with("Ein Brief"), "{}", text(&d));
    with_only(&mut d, 0xE0, 0x0D);
    let t = text(&d);
    assert!(t.contains("What goes on") && t.contains("Copy saves") && t.contains("to /usb/STICK") && t.contains(" of 30 files"), "{t}");
    press_only(&mut d, 0x4F);
    press_only(&mut d, ENTER);
    let before = names(&d, "/usb/stick/saves/").len();
    turns(&mut d, 3000);
    assert!(names(&d, "/usb/stick/saves/").len() <= before + 1 && note(&d).contains("stands still"), "{}", text(&d));
    with_only(&mut d, 0xE0, 0x0D);
    press_only(&mut d, 0x4F);
    press_only(&mut d, ENTER);
    until(&mut d, before + 4);
    // Whoever wants to leave is asked.
    press_only(&mut d, f(10));
    assert!(text(&d).contains("isn't finished"), "{}", text(&d));
    press_only(&mut d, ENTER);
    with_only(&mut d, 0xE0, 0x0D);
    press_only(&mut d, LEFT);
    press_only(&mut d, ENTER);
    d.world.slow = 3;
    works(&mut d);
    assert!(note(&d).starts_with("Stopped. "), "{}", note(&d));
    // Those that are there are whole.
    let there = names(&d, "/usb/stick/saves/");
    assert!(there.len() < 25 && there.iter().all(|n| d.world.data(&format!("/usb/STICK/saves/{n}")) == d.world.data(&format!("/home/saves/{n}"))), "{there:?}");
}

/// Without waiting until all is quiet.
fn press_only(d: &mut Desk, usage: u8) {
    d.shell.key(usage, true);
    d.shell.key(usage, false);
    turns(d, 200);
}

fn with_only(d: &mut Desk, modifier: u8, usage: u8) {
    d.shell.key(modifier, true);
    press_only(d, usage);
    d.shell.key(modifier, false);
}

#[test]
fn a_copy_that_is_left_ends_cleanly() {
    let mut d = desk(many(30, 900_000), 80);
    begin(&mut d, "mc /home /usb/STICK");
    d.world.slow = 40;
    press_only(&mut d, f(5));
    press_only(&mut d, ENTER);
    until(&mut d, 5);
    press_only(&mut d, f(10));
    press_only(&mut d, 0x4F);
    press_only(&mut d, ENTER);
    is_over(&mut d);
    let there = names(&d, "/usb/stick/saves/");
    assert!(!there.is_empty() && there.iter().all(|n| d.world.data(&format!("/usb/STICK/saves/{n}")) == d.world.data(&format!("/home/saves/{n}"))), "{there:?}");
}

/// Whoever began it from elsewhere is gone: what is copied is copied to its end, and then the shell is free. A question ends it at once.
#[test]
fn a_terminal_that_is_gone() {
    for asks in [false, true] {
        let mut world = many(6, 200_000);
        if asks {
            world.put("/usb/STICK/saves", Kind::Folder, b"");
            world.put("/usb/STICK/saves/03.bin", Kind::File, b"old");
        }
        let mut d = desk(world, 80);
        d.shell.set_terminal(Some((80, 24)));
        for c in "mc /home /usb/STICK".chars() {
            d.shell.press_key(Key::Char(c), false, false, false);
        }
        d.shell.press_key(Key::Enter, false, false, false);
        rest(&mut d);
        for key in [Key::F(5), Key::Enter] {
            d.shell.press_key(key, false, false, false);
            turns(&mut d, 200);
        }
        until(&mut d, 2);
        d.shell.set_terminal(None);
        for _ in 0..200_000 {
            if !d.shell.is_calling() {
                break;
            }
            d.turn();
        }
        assert!(!d.shell.is_calling(), "{}", text(&d));
        assert_eq!(names(&d, "/usb/stick/saves/").len(), if asks { 4 } else { 6 });
        assert!(d.run("pwd").starts_with('/'));
    }
}

/// The stick goes, and with it all that it hadn't stored yet. Returns what it still has.
fn pull(d: &mut Desk) -> Vec<(String, common::Node)> {
    let lost: Vec<String> = d.world.unstored.drain(..).map(|p| p.to_lowercase()).collect();
    d.world.sticks.clear();
    let on = |p: &String| p.starts_with("/usb/stick");
    let all: Vec<_> = d.world.nodes.iter().filter(|(p, _)| on(p) && !lost.contains(p)).map(|(p, n)| (p.clone(), n.clone())).collect();
    d.world.nodes.retain(|p, _| !on(p));
    all
}

#[test]
fn a_stick_that_is_pulled_out_loses_nothing() {
    for moves in [false, true] {
        let mut d = desk(many(20, 600_000), 80);
        begin(&mut d, "mc /home /usb/STICK");
        d.world.slow = 40;
        press_only(&mut d, if moves { f(6) } else { f(5) });
        press_only(&mut d, ENTER);
        until(&mut d, 8);
        let kept = pull(&mut d);
        rest(&mut d);
        assert!(text(&d).contains("Try again") && text(&d).contains("Leave it out"), "{}", text(&d));
        // Not there yet: it says so again.
        turns(&mut d, 1000);
        press(&mut d, ENTER);
        assert!(text(&d).contains("Try again"), "{}", text(&d));
        assert_eq!(names(&d, "/home/saves/").len(), 20);
        d.world.sticks.push("STICK".into());
        d.world.nodes.extend(kept);
        turns(&mut d, 1000);
        press(&mut d, ENTER);
        works(&mut d);
        assert_eq!(note(&d), if moves { "20 files moved" } else { "20 files copied" }, "{}", text(&d));
        for n in 0..20 {
            assert!(d.world.nodes[&format!("/usb/stick/saves/{n:02}.bin")].data == vec![n as u8; 600_000], "{n}");
        }
        assert_eq!(names(&d, "/home/saves/").len(), if moves { 0 } else { 20 });
    }
}

#[test]
fn what_cannot_be_read_is_left_out_and_stays() {
    let mut world = many(5, 1000);
    world.broken = Some("/home/saves/02.bin".into());
    let mut d = desk(world, 80);
    begin(&mut d, "mc /home /usb/STICK");
    press(&mut d, f(6));
    press(&mut d, ENTER);
    assert!(text(&d).contains("can't be read"), "{}", text(&d));
    turns(&mut d, 1000);
    types(&mut d, "l");
    works(&mut d);
    assert_eq!((names(&d, "/usb/stick/saves/").len(), names(&d, "/home/saves/").len()), (4, 5), "{}", text(&d));
    // A copy that isn't the same is no reason to let go of the original.
    let mut world = many(5, 1000);
    world.garbles = true;
    let mut d = desk(world, 80);
    begin(&mut d, "mc /home /usb/STICK");
    press(&mut d, f(6));
    press(&mut d, ENTER);
    assert!(text(&d).contains("the copy isn't the same"), "{}", text(&d));
    turns(&mut d, 1000);
    types(&mut d, "s");
    works(&mut d);
    assert_eq!((names(&d, "/usb/stick/saves/").len(), names(&d, "/home/saves/").len()), (0, 5), "{}", text(&d));
}

#[test]
fn a_full_disk_is_said_before() {
    let mut world = many(5, 1000);
    world.room = 3000;
    let mut d = desk(world, 80);
    begin(&mut d, "mc /home /usb/STICK");
    press(&mut d, f(5));
    press(&mut d, ENTER);
    let words = asked(&d);
    assert!(words.contains("4.8k are to be copied, and there is room for 2.9k."), "{}", text(&d));
    turns(&mut d, 1000);
    press(&mut d, ENTER);
    assert!(note(&d).starts_with("Stopped. Nothing copied") && names(&d, "/usb/stick/").is_empty(), "{}", text(&d));
}

#[test]
fn thousands_of_files() {
    let mut world = Fake::new();
    for n in 0..5000 {
        world.put(&format!("/home/saves/Name {n:04}.bin"), Kind::File, &[1; 3]);
    }
    let mut d = desk(world, 80);
    begin(&mut d, "mc saves");
    assert!(bar(&d).starts_with("Name 0000.bin"));
    press(&mut d, END);
    assert!(bar(&d).starts_with("Name 4999.bin"));
    types(&mut d, "77");
    assert!(bar(&d).starts_with("Name 0077.bin") && text(&d).contains("Find: 77_  "), "{}", text(&d));
    press(&mut d, ESCAPE);
    with(&mut d, 0xE0, 0x04);
    assert!(text(&d).contains(" 5000 marked, 14k"), "{}", text(&d));
    types(&mut d, "-");
    types(&mut d, "*1.bin");
    press(&mut d, ENTER);
    assert!(text(&d).contains(" 4500 marked"), "{}", text(&d));
    press(&mut d, f(8));
    assert!(text(&d).contains("Delete these 4500 files?"));
    press(&mut d, ENTER);
    works(&mut d);
    assert_eq!((names(&d, "/home/saves/").len(), note(&d)), (500, "4500 names deleted".into()));
}

#[test]
fn names_of_a_damaged_disk() {
    let mut world = Fake::new();
    let long = "ä".repeat(250);
    for name in ["\u{1}\u{2}\t\u{1b}[2J", "\u{202e}abc", "日本語", "...", "a  b ", &long, "x\u{0}y"] {
        world.put(&format!("/home/{name}"), Kind::File, b"x");
    }
    world.nodes.values_mut().for_each(|n| n.time = u32::MAX as u64 * 7);
    for columns in [80, 38] {
        let mut copy = Fake::empty();
        copy.nodes = world.nodes.clone();
        let mut d = desk(copy, columns);
        begin(&mut d, "mc");
        assert!(screen(&d).cells.iter().all(|c| !c.letter.is_control()));
        with(&mut d, 0xE0, 0x04);
        for usage in [f(2), f(5), f(8), f(9), f(3)] {
            press(&mut d, HOME);
            for _ in 0..10 {
                press(&mut d, usage);
                press(&mut d, ESCAPE);
                press(&mut d, DOWN);
            }
        }
    }
}

/// A .zip and a .tgz with the same in them, made by the shell itself.
fn archives() -> Desk {
    let mut world = Fake::new();
    world.put("/home/saves/deep", Kind::Folder, b"");
    world.put("/home/saves/deep/a[x]b.txt", Kind::File, b"in the depth");
    world.put("/home/saves/deep/axb.txt", Kind::File, b"another one");
    world.put("/home/saves/top.txt", Kind::File, b"on top");
    let mut d = desk(world, 80);
    d.run("zip all.zip saves notes.txt");
    d.run("tar czf all.tgz saves notes.txt");
    assert!(d.world.has("/home/all.zip") && d.world.has("/home/all.tgz"), "{}", d.last());
    d
}

#[test]
fn archives_are_folders() {
    for name in ["all.zip", "all.tgz"] {
        let mut d = archives();
        begin(&mut d, "mc /home /games");
        to(&mut d, name);
        press(&mut d, ENTER);
        assert!(text(&d).contains(&format!("~/{name} ")) && bar(&d).starts_with("saves"), "{}", text(&d));
        press(&mut d, ENTER);
        press(&mut d, ENTER);
        assert!(bar(&d).starts_with("a[x]b.txt"), "{}", text(&d));
        // Exactly this one, though its name looks like a pattern.
        press(&mut d, f(5));
        press(&mut d, ENTER);
        works(&mut d);
        assert_eq!(names(&d, "/games/a"), ["[x]b.txt"], "{}", text(&d));
        press(&mut d, f(3));
        assert!(!d.shell.is_calling() && d.last().contains("in the depth"), "{}", d.last());
        press(&mut d, 0x14);
        assert!(bar(&d).starts_with("a[x]b.txt"), "{}", text(&d));
        for (usage, word) in [(f(8), "archive"), (f(6), "archive"), (f(2), "archive"), (f(7), "archive")] {
            press(&mut d, usage);
            assert!(note(&d).contains(word), "{}", text(&d));
        }
        press(&mut d, BACK);
        assert!(bar(&d).starts_with("deep"));
        press(&mut d, BACK);
        assert!(bar(&d).starts_with("saves"));
        press(&mut d, f(5));
        press(&mut d, ENTER);
        works(&mut d);
        assert_eq!(d.world.data("/games/saves/deep/axb.txt"), "another one");
        press(&mut d, BACK);
        assert!(bar(&d).starts_with(name), "{}", text(&d));
        // And a new one.
        press(&mut d, TAB);
        to(&mut d, "saves");
        press(&mut d, f(9));
        types(&mut d, "p");
        press(&mut d, ENTER);
        assert!(text(&d).contains("Pack saves into:"), "{}", text(&d));
        press(&mut d, ENTER);
        works(&mut d);
        assert!(d.world.has("/home/saves.zip") && note(&d) == "saves.zip is packed", "{}", text(&d));
    }
    let mut world = Fake::new();
    world.put("/home/bad.zip", Kind::File, b"PK\x05\x06 no");
    world.put("/home/bad.tar", Kind::File, &[7; 1024]);
    let mut d = desk(world, 80);
    begin(&mut d, "mc");
    for name in ["bad.zip", "bad.tar"] {
        to(&mut d, name);
        press(&mut d, ENTER);
        assert!(text(&d).contains(&format!("{name}: ")), "{}", text(&d));
        assert!(bar(&d).starts_with(name));
    }
}

#[test]
fn starts_what_can_be_started() {
    let mut world = Fake::new();
    world.put("/home/hello.sh", Kind::File, b"echo Hello from $0\n");
    let mut d = desk(world, 80);
    begin(&mut d, "mc /games/c64 /home");
    press(&mut d, ENTER);
    assert_eq!(d.world.started, ["/games/c64/Galaga.d64"]);
    // Nothing goes on while it is in front, and then all is as it was.
    d.world.freeze();
    rest(&mut d);
    assert!(d.shell.is_calling() && bar(&d).starts_with("Galaga.d64"), "{}", text(&d));
    press(&mut d, DOWN);
    assert!(bar(&d).starts_with("Giana"), "{}", text(&d));
    press(&mut d, TAB);
    to(&mut d, "notes.txt");
    press(&mut d, ENTER);
    let all = common::whole(d.shell.transcript(), 80);
    assert!(all.contains("two words"), "{all}");
    push(&mut d, Button::Back);
    assert!(bar(&d).starts_with("notes.txt"), "{}", text(&d));
    press(&mut d, f(4));
    d.shell.text("x");
    d.settle();
    d.shell.key(0xE0, true);
    d.press(0x16);
    d.shell.key(0xE0, false);
    press(&mut d, ESCAPE);
    assert!(d.world.data("/home/notes.txt").starts_with("xone") && bar(&d).starts_with("notes.txt"), "{}", text(&d));
    // A script has the shell, and then somebody may go back.
    to(&mut d, "hello.sh");
    press(&mut d, ENTER);
    d.settle();
    let all = common::whole(d.shell.transcript(), 80);
    assert!(all.contains("Hello from") && all.contains("Back to the files?"), "{all}");
    d.push(Button::Ok);
    rest(&mut d);
    assert!(bar(&d).starts_with("hello.sh"), "{}", text(&d));
}

#[test]
fn a_mouse_is_enough() {
    let mut d = desk(Fake::new(), 80);
    begin(&mut d, "mc /home /games/c64");
    // Two clicks open, one only goes there.
    click(&mut d, 4, 50, MouseButton::Left);
    assert!(bar(&d).starts_with("Giana"), "{}", text(&d));
    turns(&mut d, 500);
    // Over three rows with the button held.
    point(&mut d, 3, 50, MouseAct::Down(MouseButton::Left));
    point(&mut d, 4, 50, MouseAct::Move(Some(MouseButton::Left)));
    point(&mut d, 5, 50, MouseAct::Move(Some(MouseButton::Left)));
    point(&mut d, 5, 50, MouseAct::Up(MouseButton::Left));
    rest(&mut d);
    assert!(text(&d).contains(" 3 marked"), "{}", text(&d));
    // The key at the bottom, then the button in the box.
    click(&mut d, 24, 34, MouseButton::Left);
    let s = screen(&d);
    let (row, column) = (0..25).find_map(|r| Some((r, s.text(r).chars().collect::<String>().find("  Copy   Cancel").map(|b| s.text(r)[..b].chars().count())?))).expect("no box");
    click(&mut d, row, column + 4, MouseButton::Left);
    works(&mut d);
    assert_eq!(names(&d, "/home/").len(), 6, "{}", text(&d));
    turns(&mut d, 500);
    click(&mut d, 2, 10, MouseButton::Left);
    click(&mut d, 2, 10, MouseButton::Left);
    assert!(bar(&d).starts_with("home"), "{}", text(&d));
    point(&mut d, 5, 5, MouseAct::Wheel { up: true });
    click(&mut d, 0, 20, MouseButton::Left);
    assert!(text(&d).contains("Places") && text(&d).contains("Card"), "{}", text(&d));
    // Beside the list it goes away.
    click(&mut d, 24, 1, MouseButton::Left);
    assert!(!text(&d).contains("Places"));
    click(&mut d, 5, 5, MouseButton::Right);
    assert!(text(&d).contains("Files") && text(&d).contains("Copy..."));
    // All over the place, with and without a box.
    for n in 0..4000usize {
        let act = [MouseAct::Down(MouseButton::Left), MouseAct::Move(Some(MouseButton::Left)), MouseAct::Up(MouseButton::Left), MouseAct::Wheel { up: n % 3 == 0 }, MouseAct::Down(MouseButton::Middle)][n % 5];
        if d.shell.is_calling() && let Some(place) = d.shell.transcript().focus {
            // Not on "End", nor on what starts a game.
            d.shell.mouse_there(place, (n * 7 % 24, n * 13 % 80), act);
        }
        if d.world.guest.as_ref().is_some_and(|g| !g.frozen) {
            d.world.freeze();
        }
        d.turn();
    }
}

#[test]
fn a_controller_is_enough() {
    let mut world = Fake::new();
    world.plug("STICK");
    let mut d = desk(world, 38);
    begin(&mut d, "mc /home /usb/STICK");
    push(&mut d, Button::Down);
    push(&mut d, Button::Mark);
    push(&mut d, Button::Mark);
    assert!(text(&d).contains(" 2 marked"), "{}", text(&d));
    push(&mut d, Button::More);
    assert!(text(&d).contains("Files") && text(&d).contains("Copy..."), "{}", text(&d));
    push(&mut d, Button::Ok);
    push(&mut d, Button::Ok);
    works(&mut d);
    assert_eq!(names(&d, "/usb/stick/").len(), 2, "{}", text(&d));
    push(&mut d, Button::PageDown);
    assert!(bar(&d).starts_with(".."), "{}", text(&d));
    // Up, over the list of disks, and at the top out of it.
    push(&mut d, Button::Back);
    assert!(bar(&d).starts_with("STICK"));
    push(&mut d, Button::Back);
    assert!(bar(&d).starts_with("usb"));
    push(&mut d, Button::PageUp);
    push(&mut d, Button::More);
    push(&mut d, Button::Down);
    push(&mut d, Button::Down);
    push(&mut d, Button::Ok);
    assert!(text(&d).contains("Delete "), "{}", text(&d));
    push(&mut d, Button::Back);
    push(&mut d, Button::Back);
    push(&mut d, Button::Back);
    is_over(&mut d);
    // Elsewhere in the shell these two do nothing.
    d.shell.text("abc");
    d.push(Button::Mark);
    d.push(Button::More);
    assert_eq!(d.shell.transcript().typing, "abc");
}

#[test]
fn a_disk_comes_and_goes() {
    let mut d = desk(Fake::new(), 80);
    begin(&mut d, "mc / /home");
    d.world.plug("STICK");
    turns(&mut d, 3000);
    rest(&mut d);
    to(&mut d, "usb");
    press(&mut d, ENTER);
    press(&mut d, ENTER);
    assert!(text(&d).starts_with("╔═════════════ /usb/STICK ═"), "{}", text(&d));
    pull(&mut d);
    turns(&mut d, 3000);
    rest(&mut d);
    assert!(text(&d).starts_with("╔════════════════ /usb ═"), "{}", text(&d));
    with(&mut d, 0xE2, 0x3B);
    assert!(text(&d).contains("Places"), "{}", text(&d));
}

/// How long the longest turn takes with a folder of 5000 names, on this computer: a Pi needs about six times as long, and has 2.5 ms.
/// `cargo test --release -p luneo-beam-shell --test commander -- --ignored --nocapture longest`
#[test]
#[ignore = "measures"]
fn longest_turn() {
    let mut world = Fake::new();
    world.plug("STICK");
    for n in 0..5000 {
        world.put(&format!("/home/saves/{:04} a name as long as they are.bin", n * 7919 % 5000), Kind::File, &[1; 3]);
    }
    let mut d = desk(world, 80);
    let timed = |d: &mut Desk, what: &str, usages: &[(u8, u8)]| {
        let mut most = (0, 0);
        for (modifier, usage) in usages {
            d.shell.key(*modifier, true);
            let start = std::time::Instant::now();
            d.shell.key(*usage, true);
            most.0 = most.0.max(start.elapsed().as_micros());
            d.shell.key(*usage, false);
            d.shell.key(*modifier, false);
            for _ in 0..3000 {
                let start = std::time::Instant::now();
                d.turn();
                most.1 = most.1.max(start.elapsed().as_micros());
            }
        }
        println!("{what:<12} key {:>6} us, turn {:>6} us", most.0, most.1);
    };
    d.shell.text("mc saves /usb/STICK\n");
    timed(&mut d, "open", &[(0, 0)]);
    timed(&mut d, "end", &[(0, END), (0, HOME)]);
    timed(&mut d, "filter", &[(0, 0x22), (0, 0x22), (0, ESCAPE)]);
    timed(&mut d, "mark all", &[(0xE0, 0x04)]);
    timed(&mut d, "order", &[(0xE0, 0x16), (0, DOWN), (0, ENTER)]);
    timed(&mut d, "read again", &[(0xE0, 0x15)]);
    timed(&mut d, "copy", &[(0, f(5)), (0, ENTER), (0, DOWN), (0, DOWN), (0, DOWN)]);
}
