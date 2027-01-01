//! A question is only answered by a key or a button that is pressed once it is there. Whatever was held already is not meant for it: whoever presses Enter on a line or a link
//! for a moment too long would have said yes.
#![allow(dead_code)]
#[path = "common/classics.rs"]
mod classics;
mod common;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, click, screen, shows, until};
use common::{Desk, Fake};
use flyback_home::{Kind, Part};
use flyback_shell::{Button, Key};
use flyback_systems::others::learn;
use std::sync::Once;

const ENTER: u8 = 0x28;
const O: u8 = 0x12;
const K: u8 = 0x0E;
const F5: u8 = 0x3E;
const DOWN: u8 = 0x51;
const R: u8 = 0x15;

fn desk() -> Desk {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| _ = learn("name: flash\ntitle: Flash\nversion: 1\nauthor: Somebody\nlicence: MIT\nopens: http https\n").unwrap());
    let mut w = Fake::new();
    w.net = Box::new(sockets::Sockets::default());
    w.put("/apps/flash", Kind::Game, b"");
    for name in ["a", "b", "c"] {
        w.put(&format!("/home/{name}"), Kind::File, b"x");
    }
    Desk::new(w, "/home", 80)
}

fn turns(d: &mut Desk, ms: usize) {
    (0..ms).for_each(|_| d.turn());
}

/// Still held afterwards.
fn hold(d: &mut Desk, usage: u8, ms: usize) {
    d.shell.key(usage, true);
    turns(d, ms);
}

/// Without waiting for what comes of it.
fn tap(d: &mut Desk, usage: u8) {
    hold(d, usage, 20);
    d.shell.key(usage, false);
}

fn has(d: &Desk, names: &str) -> bool {
    names.chars().all(|n| d.world.has(&format!("/home/{n}")))
}

fn question(d: &Desk) -> Option<Vec<String>> {
    d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).rev().find_map(|p| if let Part::Buttons(all) = p { Some(all.clone()) } else { None })
}

#[test]
fn on_the_line() {
    let mut d = desk();
    // Enter repeats only in a terminal elsewhere; letters do everywhere.
    d.shell.text("rm -i a b c");
    hold(&mut d, ENTER, 3000);
    assert!(has(&d, "abc") && question(&d).is_some(), "{}", d.last());
    // To let go is enough, and each press is for one question.
    d.shell.key(ENTER, false);
    turns(&mut d, 50);
    hold(&mut d, ENTER, 3000);
    assert!(!has(&d, "a") && has(&d, "bc"), "{}", d.last());
    d.shell.key(ENTER, false);
    // Letters are answers, too.
    hold(&mut d, R, 3000);
    assert!(!has(&d, "b") && has(&d, "c") && d.shell.transcript().typing.is_empty(), "{}", d.last());
    d.shell.key(R, false);
    // Another key counts while one is still held.
    d.press(ENTER);
    assert!(!has(&d, "c") && question(&d).is_none(), "{}", d.last());

    d.shell.text("open https://a.example");
    hold(&mut d, ENTER, 3000);
    assert!(question(&d).is_some() && d.world.started.is_empty(), "{}", d.last());
    d.shell.key(ENTER, false);
    d.press(ENTER);
    assert_eq!(d.world.started, ["/apps/flash https://a.example"]);
}

/// OK of a controller waits until it is let go if the thing below it has a menu of its own: a question that came meanwhile isn't meant.
#[test]
fn with_a_controller() {
    let mut d = desk();
    d.run("ls");
    d.push(Button::Up);
    assert!(d.focus().is_some());
    d.shell.button(Button::Ok, true);
    turns(&mut d, 20);
    d.shell.run("rm -i a b");
    turns(&mut d, 50);
    assert!(question(&d).is_some());
    d.shell.button(Button::Ok, false);
    d.settle();
    assert!(has(&d, "ab"), "{}", d.last());
    d.push(Button::Ok);
    assert!(!has(&d, "a") && has(&d, "b"), "{}", d.last());
}

/// Nobody hears there that a key is let go.
#[test]
fn in_a_terminal_elsewhere() {
    let mut d = desk();
    let press = |d: &mut Desk, key: Key| d.shell.press_key(key, false, false, false);
    "rm -i a b c".chars().for_each(|c| press(&mut d, Key::Char(c)));
    press(&mut d, Key::Enter);
    turns(&mut d, 500);
    for _ in 0..60 {
        press(&mut d, Key::Enter);
        turns(&mut d, 33);
    }
    turns(&mut d, 300);
    assert!(has(&d, "abc") && question(&d).is_some(), "{}", d.last());
    // Once more, soon after.
    press(&mut d, Key::Enter);
    turns(&mut d, 200);
    assert!(!has(&d, "a") && has(&d, "bc"), "{}", d.last());
    press(&mut d, Key::Enter);
    turns(&mut d, 200);
    assert!(!has(&d, "b") && has(&d, "c") && question(&d).is_some(), "{}", d.last());
    // Another key counts at once: somebody quick, or a script that waits for the question.
    press(&mut d, Key::Char('k'));
    turns(&mut d, 5);
    assert!(has(&d, "c") && question(&d).is_none(), "{}", d.last());
    "rm -i c".chars().for_each(|c| press(&mut d, Key::Char(c)));
    press(&mut d, Key::Enter);
    while question(&d).is_none() {
        d.turn();
    }
    press(&mut d, Key::Char('r'));
    turns(&mut d, 20);
    assert!(!has(&d, "c"), "{}", d.last());
}

fn online() -> (Servers, Desk) {
    let (servers, mut d) = (Servers::start(), desk());
    d.run("open -a flash");
    (servers, d)
}

/// A link in a program with the whole screen, which runs in a room of its own.
#[test]
fn a_link_in_gopher_and_news() {
    let (servers, mut d) = online();
    d.shell.text(&format!("gopher 192.168.7.9:{}\n", servers.port("gopher")));
    shows(&mut d, "The same on the web");
    to(&mut d, "The same on the web");
    hold(&mut d, ENTER, 3000);
    shows(&mut d, "Open http://www.example.org/ with Flash?");
    assert!(d.world.started.is_empty());
    d.shell.key(ENTER, false);
    turns(&mut d, 50);
    d.press(ENTER);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
    d.world.freeze();
    d.world.started.clear();
    // A name for a file: the line is there with one already.
    click(&mut d, "Everything in one file");
    shows(&mut d, "Save as: all.zip");
    hold(&mut d, ENTER, 30);
    shows(&mut d, "saved: ~/all.zip");
    d.shell.key(ENTER, false);
    to(&mut d, "Everything in one file");
    hold(&mut d, ENTER, 3000);
    shows(&mut d, "Save as: all.zip");
    d.shell.key(ENTER, false);
    d.press(0x29);
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());

    d.world.put("/home/news.txt", Kind::File, format!("server: 192.168.7.9 {}\nname: Kim <kim@example.org>\n", servers.port("nntp")).as_bytes());
    d.world.put("/home/.newsrc", Kind::File, b"comp.sys.tv: 1-101\n");
    d.world.door.visits.allow("news", std::net::SocketAddrV4::new([192, 168, 7, 9].into(), servers.port("nntp")));
    d.shell.text("news\n");
    until(&mut d, "counts", |d| screen(d).iter().any(|l| l.contains("comp.sys.tv") && l.trim_end().ends_with('4')));
    d.press(ENTER);
    shows(&mut d, "4 new");
    click(&mut d, "Ada");
    shows(&mut d, "gesagt.");
    // The letter that looks for a link is the one of the button, too.
    hold(&mut d, O, 3000);
    shows(&mut d, "Open https://news.example/tv?a=1 with Flash?");
    assert!(d.world.started.is_empty());
    d.shell.key(O, false);
    d.press(O);
    until(&mut d, "the app", |d| !d.world.started.is_empty());

    // The same from a terminal elsewhere.
    d.world.freeze();
    d.world.started.clear();
    shows(&mut d, "gesagt.");
    let press = |d: &mut Desk| d.shell.press_key(Key::Char('o'), false, false, false);
    press(&mut d);
    turns(&mut d, 400);
    for _ in 0..60 {
        press(&mut d);
        turns(&mut d, 33);
    }
    shows(&mut d, "Open https://news.example/tv?a=1 with Flash?");
    turns(&mut d, 500);
    assert!(d.world.started.is_empty());
    press(&mut d);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
}

/// Goes to the row with these words, which has dark letters then.
fn to(d: &mut Desk, words: &str) {
    for _ in 0..60 {
        let t = d.shell.transcript();
        let cells = t.blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Cells(c) = p { Some(c) } else { None }).next_back().unwrap();
        if (0..cells.rows).any(|r| cells.cells[r * cells.columns + 1].paper == 2 && cells.text(r).contains(words)) {
            return;
        }
        d.press(DOWN);
    }
    panic!("{words}\n{}", screen(d).join("\n"));
}

#[test]
fn in_the_commander() {
    let mut d = desk();
    d.shell.set_screen(80);
    d.world.put("/games/saves", Kind::Folder, b"");
    d.world.put("/home/saves", Kind::Folder, b"");
    for name in ["1", "2", "3"] {
        d.world.put(&format!("/home/saves/{name}"), Kind::File, b"new");
        d.world.put(&format!("/games/saves/{name}"), Kind::File, b"old");
    }
    d.shell.text("mc /home /games\n");
    shows(&mut d, "saves");
    turns(&mut d, 1000);
    d.press(F5);
    shows(&mut d, "Copy saves to:");
    tap(&mut d, ENTER);
    shows(&mut d, "/games/saves/1 is there already. Replace it?");
    turns(&mut d, 1000);
    // Keep. So long that the next question takes keys again, too.
    hold(&mut d, K, 5000);
    shows(&mut d, "/games/saves/2 is there already. Replace it?");
    d.shell.key(K, false);
    tap(&mut d, K);
    shows(&mut d, "/games/saves/3 is there already. Replace it?");
}
