//! `gopher` against a made-up server: with keys, with the mouse, with a controller, and in a pipe.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, click, desk, picture, run, screen, shows, until};
use common::Desk;
use flyback_shell::Button;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const DOWN: u8 = 0x51;
const LEFT: u8 = 0x50;
const F1: u8 = 0x3A;

fn open(d: &mut Desk, port: u16) {
    d.shell.text(&format!("gopher 192.168.7.9:{port}\n"));
    shows(d, "About this place");
}

#[test]
fn from_page_to_page() {
    let (servers, mut d) = (Servers::start(), desk(80));
    open(&mut d, servers.port("gopher"));
    let s = screen(&d);
    assert!(s[0].starts_with(" 192.168.7.9:") && s[1].starts_with(" gopher://192.168.7.9:"), "{s:?}");
    assert!(s.iter().any(|l| l == "Welcome to a server that only exists for tests. It has a few things of"));
    assert!(!s.concat().contains('\x1b'));
    // The first thing is chosen.
    d.press(ENTER);
    shows(&mut d, "ABOUT");
    let s = screen(&d);
    assert!(s[0].starts_with(" About this place, in a text") && s.iter().any(|l| l == ".one point"), "{s:?}");
    d.press(0x4D);
    shows(&mut d, "the end, not red");
    d.press(LEFT);
    shows(&mut d, "Welcome to a server");
    // Search.
    d.press(DOWN);
    d.press(DOWN);
    d.press(ENTER);
    shows(&mut d, "Search for:");
    d.shell.text("two words");
    d.press(ENTER);
    shows(&mut d, "You looked for two words");
    d.press(ESCAPE);
    shows(&mut d, "Welcome to a server");
    // Find on the page, then a page that is longer than the screen, up to its end and back.
    d.shell.text("/weather");
    d.press(ENTER);
    until(&mut d, "found", |d| screen(d)[24].contains("Enter open"));
    d.press(ENTER);
    shows(&mut d, "Day 1");
    d.press(0x4D);
    shows(&mut d, "Day 100");
    d.press(ENTER);
    until(&mut d, "page", |d| screen(d)[0].starts_with(" Day 100"));
    d.press(ESCAPE);
    shows(&mut d, "Day 99");
    d.press(ESCAPE);
    shows(&mut d, "Welcome to a server");
    d.shell.text("q");
    until(&mut d, "over", |d| !d.shell.is_busy());
}

/// Lines that lead home, nowhere, to the web, or never end.
#[test]
fn bad_places() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let port = servers.port("gopher");
    d.shell.text(&format!("gopher 9.9.9.9:{port}\n"));
    shows(&mut d, "About this place");
    for (row, says) in [
        ("The printer at home", "192.168.7.1:"), ("The same on the web", "http://www.example.org/"), ("Log in", "192.168.7.9:"),
    ] {
        click(&mut d, row);
        shows(&mut d, says);
        d.press(ESCAPE);
        shows(&mut d, "F1 more");
    }
    click(&mut d, "This one is broken");
    shows(&mut d, "this leads nowhere");
    d.press(ESCAPE);
    // The server says 192.168.7.9 for itself: at home, so nothing more can be opened from here.
    click(&mut d, "Red");
    shows(&mut d, "192.168.7.9:");
    d.press(ESCAPE);
    d.shell.text(&format!("g192.168.7.9:{port}/0/ever\n"));
    shows(&mut d, "only the first 512k");
    d.shell.text(&format!("g192.168.7.9:{port}/0/silent\n"));
    shows(&mut d, "Esc stops");
    d.press(ESCAPE);
    shows(&mut d, "G address");
    d.shell.text(&format!("g192.168.7.9:{port}/8guest\n"));
    shows(&mut d, "there as guest");
    d.press(ESCAPE);
    d.shell.text("ghttp://x/\n");
    shows(&mut d, "only addresses with gopher");
    d.press(ENTER);
    d.shell.text(&format!("g192.168.7.9:{port}/h/page.html\n"));
    shows(&mut d, "One & two");
}

#[test]
fn files_and_places() {
    let (servers, mut d) = (Servers::start(), desk(40));
    open(&mut d, servers.port("gopher"));
    let s = screen(&d);
    assert!(s.iter().all(|l| l.chars().count() <= 40) && s.len() == 25, "{s:?}");
    assert!(s.iter().any(|l| l == "Welcome to a server that only exists for") && s.iter().any(|l| l.starts_with(" ≡ About this place, in a text that")), "{s:?}");
    d.press(0x4E);
    click(&mut d, "Everything in one file");
    shows(&mut d, "Save as: all.zip");
    d.press(ENTER);
    shows(&mut d, "saved: ~/all.zip, 0.9M");
    assert_eq!(d.world.nodes["/home/all.zip"].data.len(), 1_000_003);
    // Not again without a question.
    click(&mut d, "Everything in one file");
    shows(&mut d, "Save as:");
    d.press(ENTER);
    shows(&mut d, "is there already");
    d.press(ENTER);
    shows(&mut d, "F1 more");
    // Kept, and there the next time.
    d.press(F1);
    shows(&mut d, "Keep this place");
    d.shell.text("k");
    shows(&mut d, "Name for it:");
    for _ in 0..30 {
        d.press(0x2A);
    }
    d.shell.text("My place\n");
    shows(&mut d, "start page now");
    d.shell.text("q");
    until(&mut d, "over", |d| !d.shell.is_busy());
    d.shell.text("gopher\n");
    shows(&mut d, "My place");
    assert!(d.world.data("/home/gopher.txt").contains(&format!("My place: gopher://192.168.7.9:{}/\n", servers.port("gopher"))));
    let s = screen(&d);
    assert!(s[3].contains("█▀▀ █▀█") && s[5..].iter().any(|l| l.contains("Floodgap")), "{s:?}");
    click(&mut d, "Floodgap");
}

/// Written beside its place, and there once it is whole.
#[test]
fn onto_a_share() {
    let servers = Servers::start();
    for (name, row) in [("gopher", "Everything in one file"), ("gemini", "A file")] {
        let mut d = desk(80);
        d.world.put("/net", flyback_home::Kind::Folder, b"");
        d.world.put("/net/pub", flyback_home::Kind::Folder, b"");
        run(&mut d, "cd /net/pub");
        if name == "gopher" { open(&mut d, servers.port(name)) } else { gemini(&mut d, servers.port(name)) }
        click(&mut d, row);
        shows(&mut d, "Save as: all.zip");
        d.press(ENTER);
        shows(&mut d, "all.zip, 0.9M");
        assert!(d.world.nodes["/net/pub/all.zip"].data.len() == 1_000_003 && !d.world.has("/net/pub/all.zip.new~"), "{name}");
    }
}

/// Only up, down, OK and back.
#[test]
fn with_a_controller() {
    let (servers, mut d) = (Servers::start(), desk(40));
    d.world.put("/home/gopher.txt", flyback_home::Kind::File, format!("Here: gopher://192.168.7.9:{}/\n", servers.port("gopher")).as_bytes());
    d.shell.text("gopher\n");
    shows(&mut d, "Here");
    d.push(Button::Ok);
    // Nobody knows who has written that address. Asked once, it is known.
    shows(&mut d, "The notes of gopher lead to");
    d.push(Button::Down);
    d.push(Button::Ok);
    shows(&mut d, "About this place");
    d.push(Button::Down);
    d.push(Button::Ok);
    shows(&mut d, "Day 5");
    d.push(Button::Left);
    shows(&mut d, "About this place");
    d.push(Button::Back);
    shows(&mut d, "Small letters");
    d.push(Button::Up);
    d.push(Button::Up);
    d.push(Button::Ok);
    until(&mut d, "80 columns", |d| screen(d).iter().any(|l| l.starts_with("Welcome to a server that only exists for tests.")));
    d.push(Button::Back);
    shows(&mut d, "Leave");
    d.push(Button::Up);
    d.push(Button::Ok);
    until(&mut d, "over", |d| !d.shell.is_busy());
}

#[test]
fn in_a_pipe() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let at = format!("192.168.7.9:{}", servers.port("gopher"));
    assert_eq!(run(&mut d, &format!("gopher -p {at}/0/day/7 | tr -d '\\r'")), "Day 7");
    assert_eq!(run(&mut d, &format!("gopher -p '{at}/7/find%09sea' | tail -n 1")), format!("All about sea  gopher://{at}/0/about.txt"));
    assert_eq!(run(&mut d, &format!("gopher -o x.zip {at}/9/all.zip; wc -c < x.zip")).lines().last(), Some("1000003"));
    assert!(run(&mut d, "gopher -p").contains("which address?"));
}

fn gemini(d: &mut Desk, port: u16) {
    d.shell.text(&format!("gemini 192.168.7.9:{port}\n"));
    shows(d, "Welcome to a place");
}

#[test]
fn a_capsule() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let port = servers.port("gemini");
    gemini(&mut d, port);
    let s = screen(&d);
    assert!(s[0].starts_with(" A capsule ") && s[1].starts_with(&format!(" gemini://192.168.7.9:{port}/")) && s[24].contains("Never seen before"), "{s:?}");
    // Paragraphs aren't joined, what is drawn stays as it is, and no line has anything that a screen obeys.
    assert!(s.iter().any(|l| l.starts_with("This one stays apart.")) && !s.concat().contains(['\x1b', '`']), "{s:?}");
    d.press(0x4D);
    shows(&mut d, "  /\\_/\\   ( drawn )");
    d.press(0x4A);
    // One that has moved, and back over a link that is only a point.
    click(&mut d, "It has moved");
    shows(&mut d, "Back to the beginning");
    assert!(screen(&d)[1].contains("/about.gmi"));
    d.press(ENTER);
    shows(&mut d, "Welcome to a place");
    click(&mut d, "Asks for a word");
    shows(&mut d, "Which word?");
    d.shell.text("a b&c\n");
    shows(&mut d, "You said a%20b%26c");
    d.press(LEFT);
    click(&mut d, "Asks for a secret");
    shows(&mut d, "Which number?");
    d.shell.text("sesame");
    d.turn();
    assert!(!screen(&d).concat().contains("sesame"));
    d.press(ENTER);
    shows(&mut d, "You said sesame");
    d.press(LEFT);
    for (row, says) in [
        ("Leads in circles", "it leads in circles"), ("The web", "https://www.example.org/"), ("Leads into the web", "it leads to "), ("Nothing", "51 Not here"), ("Wants to know who you are", "Flyback has none"),
    ] {
        click(&mut d, row);
        shows(&mut d, says);
        d.press(ESCAPE);
        shows(&mut d, "F1 more");
    }
    click(&mut d, "A file");
    shows(&mut d, "Save as: all.zip");
    d.press(ENTER);
    shows(&mut d, "saved: ~/all.zip, 0.9M");
    // An address without a protocol is one of Gemini here.
    d.shell.text(&format!("g192.168.7.9:{port}/about.gmi\n"));
    shows(&mut d, "Back to the beginning");
    d.press(LEFT);
    shows(&mut d, "A picture");
    // What is new is no picture for this world, whatever it is called: so one is there.
    d.world.put("/tmp", flyback_home::Kind::Folder, b"");
    d.world.put("/tmp/gopher.png", flyback_home::Kind::Game, b"old");
    click(&mut d, "A picture");
    until(&mut d, "picture", |d| d.world.started.last().is_some_and(|p| p == "/tmp/gopher.png"));
    assert!(d.world.nodes["/tmp/gopher.png"].data.starts_with(b"\x89PNG"));
}

/// A server out there may not lead to one at home, and one that shows another certificate gets nothing before somebody agrees.
#[test]
fn who_is_trusted() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let sockets = sockets::Sockets::default();
    let print = sockets.print.clone();
    d.world.net = Box::new(sockets);
    let at = format!("9.9.9.9:{}", servers.port("gemini"));
    d.shell.text(&format!("gemini {at}\n"));
    shows(&mut d, "Welcome to a place");
    click(&mut d, "Leads to a printer");
    shows(&mut d, "into the network at home");
    d.press(ENTER);
    let line = |n: u8| format!("{at} {}\n", format!("{n:02x}").repeat(32));
    assert_eq!(d.world.data("/home/.gemini"), line(0));
    *print.lock().unwrap() = 0xAB;
    click(&mut d, "About this place");
    shows(&mut d, "another certificate");
    // Whoever only presses Enter agrees to nothing.
    d.press(ENTER);
    shows(&mut d, "F1 more");
    assert!(screen(&d)[0].contains("A capsule") && d.world.data("/home/.gemini") == line(0));
    click(&mut d, "About this place");
    shows(&mut d, "another certificate");
    d.shell.text("t");
    shows(&mut d, "Back to the beginning");
    assert_eq!(d.world.data("/home/.gemini"), line(0xAB));
    d.shell.text("q");
    until(&mut d, "over", |d| !d.shell.is_busy());
    // Nobody can be asked in a pipe.
    assert_eq!(run(&mut d, &format!("gemini -p {at}/about.gmi | head -n 1")), "# About");
    *print.lock().unwrap() = 1;
    let said = run(&mut d, &format!("gemini -p {at}/about.gmi"));
    assert!(said.starts_with("gemini: 9.9.9.9:") && said.contains("another certificate") && d.world.data("/home/.gemini") == line(0xAB), "{said}");
    d.world.put("/home/.gemini", flyback_home::Kind::File, b"");
    assert_eq!(run(&mut d, &format!("gemini -p '{at}/ask?x' | tr -d '\\r'")), "You said x");
    assert!(run(&mut d, &format!("gemini -p {at}/ask")).contains("it asks: Which word?"));
    assert!(run(&mut d, &format!("gemini -p {at}/rubbish")).contains("it doesn't speak Gemini"));
    assert_eq!(run(&mut d, &format!("gemini -o x.zip {at}/all.zip; wc -c < x.zip")).lines().last(), Some("1000003"));
}

/// `PICTURES=folder cargo test -p flyback-shell --test gopher pictures` writes how it looks.
#[test]
fn pictures() {
    let servers = Servers::start();
    for columns in [40, 80] {
        let mut d = desk(columns);
        d.shell.text("gopher\n");
        shows(&mut d, "Floodgap");
        picture(&d, "gopher-start");
        d.shell.text(&format!("g192.168.7.9:{}\n", servers.port("gopher")));
        shows(&mut d, "About this place");
        d.press(DOWN);
        d.turn();
        d.turn();
        picture(&d, "gopher-menu");
        d.press(0x52);
        d.press(ENTER);
        shows(&mut d, "ABOUT");
        picture(&d, "gopher-text");
        d.press(F1);
        shows(&mut d, "Leave");
        picture(&d, "gopher-more");
        d.press(ESCAPE);
        d.shell.text(&format!("ggemini://192.168.7.9:{}/\n", servers.port("gemini")));
        shows(&mut d, "Welcome to a place");
        d.press(DOWN);
        d.turn();
        d.turn();
        picture(&d, "gemini");
    }
}
