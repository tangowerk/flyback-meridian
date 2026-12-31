//! Somebody sits at the night desk.

mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Page, Tick};
use luneo_beam_shell::Key;

fn desk(columns: usize) -> Desk {
    let mut d = Desk::new(Fake::new(), "/home", columns);
    d.shell.set_rows(24, 25);
    d
}

fn page(d: &Desk) -> Option<&Page> {
    d.shell.transcript().whole_page().map(|(_, p)| p)
}

fn sight(d: &Desk) -> String {
    page(d).map_or(String::new(), |p| p.rows.iter().map(|r| r.line.iter().map(|s| s.text.as_str()).collect::<String>() + "\n").collect())
}

fn go(d: &mut Desk, ms: usize) {
    (0..ms).for_each(|_| d.turn());
}

/// Until this is there.
fn until(d: &mut Desk, words: &str) {
    for _ in 0..120_000 {
        if sight(d).contains(words) {
            return;
        }
        d.turn();
    }
    panic!("no {words} in\n{}", sight(d));
}

fn enter(d: &mut Desk, words: &str) {
    until_idle(d);
    d.shell.text(words);
    d.shell.press_key(Key::Enter, false, false, false);
    go(d, 20);
}

fn until_idle(d: &mut Desk) {
    for _ in 0..200_000 {
        if !d.shell.is_busy() {
            return;
        }
        d.turn();
    }
    panic!("never waits:\n{}", sight(d));
}

#[test]
fn a_night_at_the_desk() {
    for columns in [40, 80] {
        let mut d = desk(columns);
        d.shell.text("orrery\n");
        go(&mut d, 1000);
        let early = sight(&d).len();
        assert!(early > 10 && !sight(&d).contains("WHO IS UP"), "it comes slowly: {}", sight(&d));
        assert!(matches!(d.shell.take_tick(), Some(Tick::Letter(_) | Tick::Line | Tick::Key)));
        // A key shows the rest.
        d.shell.text("x");
        enter(&mut d, "Kim");
        until(&mut d, "GOOD EVENING, KIM.");
        enter(&mut d, "2");
        until(&mut d, "HALIFAX - LISBON");
        assert!(sight(&d).contains(":::"), "{}", sight(&d));
        until(&mut d, "ALL DELIVERED.");
        until(&mut d, "WHAT SHALL IT BE?");
        assert!(page(&d).unwrap().rows.iter().all(|r| r.line.iter().map(|s| s.text.chars().count()).sum::<usize>() <= columns));
        enter(&mut d, "4");
        until(&mut d, "GOOD NIGHT, KIM.");
        go(&mut d, 5000);
        assert!(page(&d).is_none() && !d.shell.is_busy());
        assert_eq!(d.run("echo still here"), "still here");
    }
}

#[test]
fn escape_ends_it_everywhere() {
    for wait in [0, 5, 700, 3000, 9000, 20_000, 40_000] {
        let mut d = desk(80);
        d.shell.text("orrery\n");
        while page(&d).is_none() {
            d.turn();
        }
        for n in 0..wait {
            d.turn();
            if n % 3000 == 2999 {
                d.shell.text("1");
                d.shell.press_key(Key::Enter, false, false, false);
            }
        }
        d.shell.press_key(Key::Escape, false, false, false);
        go(&mut d, 100);
        assert!(page(&d).is_none(), "{wait}");
        assert_eq!(d.run("echo ok"), "ok");
    }
}

#[test]
fn arrows_are_enough_for_a_game() {
    let mut d = desk(80);
    d.shell.text("orrery\n");
    go(&mut d, 10);
    enter(&mut d, "");
    until(&mut d, "GOOD EVENING, SOMEBODY.");
    enter(&mut d, "1");
    for _ in 0..200 {
        until_idle(&mut d);
        if sight(&d).trim_end().ends_with("ONCE MORE?") {
            return enter(&mut d, "NO");
        }
        d.shell.press_key(Key::Down { shift: false }, false, false, false);
        d.shell.press_key(Key::Enter, false, false, false);
        go(&mut d, 20);
    }
    panic!("never over:\n{}", sight(&d));
}

#[test]
fn it_answers_to_wrong_names() {
    for (name, words) in [("joshua", "NO JOSHUA"), ("WOPR", "WRONG CELLAR")] {
        let mut d = desk(40);
        d.shell.text(&format!("{name}\n"));
        until(&mut d, words);
        enter(&mut d, "");
        enter(&mut d, "3");
        for _ in 0..6 {
            until_idle(&mut d);
            if sight(&d).contains("GOOD NIGHT\n") && sight(&d).trim_end().ends_with("BE?") {
                break;
            }
            d.shell.press_key(Key::Down { shift: false }, false, false, false);
            d.shell.press_key(Key::Enter, false, false, false);
            go(&mut d, 20);
        }
        enter(&mut d, "4");
        until(&mut d, "GOOD NIGHT, SOMEBODY.");
    }
}

#[test]
fn nobody_is_told_of_it() {
    let mut d = desk(80);
    assert!(["joshua", "wopr"].iter().all(|n| !d.run("help").to_lowercase().contains(n)));
    assert!(!d.run("help").to_lowercase().contains("orrery"));
    assert!(d.run("help orrery").contains("orrery"), "as with any word it doesn't know");
    // A script, a pipe or somebody's program gets the answer of a name that isn't there.
    let unknown = d.run("orrary").replace("orrary", "orrery");
    assert_eq!(d.run("orrery | cat"), unknown);
    assert!(d.shell.exec("orrery"));
    d.settle();
    assert!(page(&d).is_none());
}
