//! `irc` against a made-up server: channels, people, colours, a server that floods, and a game in front.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, click, desk, picture, screen, shows, until};
use common::Desk;
use luneo_beam_shell::{Button, Seat};

const ENTER: u8 = 0x28;
const TAB: u8 = 0x2B;
const UP: u8 = 0x52;
const F1: u8 = 0x3A;
const PAGE_UP: u8 = 0x4B;

fn begin(d: &mut Desk, servers: &Servers) {
    d.shell.text(&format!("irc -n beamtest 192.168.7.9:{} tv\n", servers.port("irc")));
    shows(d, "4 here");
}

fn ends(d: &mut Desk) {
    d.shell.text("/quit\n");
    until(d, "the end", |d| !d.shell.is_busy());
}

#[test]
fn talking() {
    let (servers, mut d) = (Servers::start(), desk(80));
    begin(&mut d, &servers);
    shows(&mut d, "topic: Tubes and more");
    // It has asked whether we are there.
    shows(&mut d, "ada: pong was :are you there");
    d.shell.text("hello\n");
    shows(&mut d, "* ada waves");
    let s = screen(&d).join("\n");
    assert!(s.contains("beamtest: hello") && s.contains("ada: hello beamtest, this is red and not this") && !s.contains('\x1b') && !s.contains('\x03'), "{s}");
    shows(&mut d, "max is gone: Ping timeout");
    // Somebody wrote to us alone; what program this is nobody hears.
    assert!(screen(&d)[1].contains("!max"), "{}", screen(&d)[1]);
    d.shell.text("said?\n");
    shows(&mut d, "ada: NICK");
    assert!(!screen(&d).join("\n").contains("VERSION"));
    click(&mut d, "!max");
    d.shell.text("/msg max good evening\n");
    shows(&mut d, "beamtest: good evening");
    let s = screen(&d).join("\n");
    assert!(s.contains("max: only for you"), "{s}");
    d.shell.text("/close\n");
    d.shell.text("/join closed\n");
    shows(&mut d, "Cannot join channel (+i)");
    // Nicks are completed, and lines come back.
    d.shell.text("bo");
    d.press(TAB);
    d.shell.text("x\n");
    shows(&mut d, "Bob[1]: x");
    d.press(UP);
    d.shell.text("y\n");
    shows(&mut d, "Bob[1]: xy");
    d.shell.text("/msg NickServ identify secret\n");
    shows(&mut d, "****");
    assert!(!screen(&d).join("\n").contains("secret"));
    d.press(UP);
    assert!(!screen(&d).join("\n").contains("secret"));
    d.press(ENTER);
    d.shell.text("/nick other\n");
    shows(&mut d, "you are other now");
    d.shell.text("/nonsense\n");
    shows(&mut d, "/help shows what there is");
    ends(&mut d);
}

#[test]
fn the_first_time() {
    let (servers, mut d) = (Servers::start(), desk(40));
    d.shell.text("irc\n");
    shows(&mut d, "Server for IRC:");
    d.shell.text(&format!("192.168.7.9:{}\n", servers.port("irc")));
    shows(&mut d, "Your nick there:");
    d.shell.text("taken\n");
    shows(&mut d, "taken_");
    shows(&mut d, "Welcome to a made-up network");
    d.press(F1);
    shows(&mut d, "Join a channel...");
    d.push(Button::Down);
    d.push(Button::Down);
    d.push(Button::Ok);
    shows(&mut d, "Channel:");
    d.shell.text("tv\n");
    shows(&mut d, "4 here");
    ends(&mut d);
    let kept = d.world.data("/home/irc.txt");
    assert!(kept.contains(&format!("server: 192.168.7.9 {}\n", servers.port("irc"))) && kept.contains("nick: taken\n"), "{kept}");
}

#[test]
fn floods_and_a_line_that_is_gone() {
    let (servers, mut d) = (Servers::start(), desk(80));
    begin(&mut d, &servers);
    d.shell.text("flood\n");
    shows(&mut d, "ada: after it");
    d.press(PAGE_UP);
    d.shell.text("quit\n");
    shows(&mut d, "Enter calls again.");
    assert!(screen(&d)[0].contains("no line"));
    d.press(ENTER);
    shows(&mut d, "4 here");
    ends(&mut d);
    assert!(d.run("irc -n 1a 192.168.7.9").contains("a nick has letters"));
    let e = d.run("irc -n beamtest 'a b'");
    assert!(e.contains('b') && !d.shell.is_busy(), "{e}");
}

/// The command goes on while a game has the screen, and ends with its command.
#[test]
fn behind_a_game() {
    let (servers, mut d) = (Servers::start(), desk(80));
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    begin(&mut d, &servers);
    d.shell.text("hello\n");
    d.world.guest.as_mut().unwrap().frozen = false;
    d.world.on_screen = true;
    for _ in 0..300 {
        d.turn();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Whoever is gone now has heard it while the game was in front, and answered.
    drop(servers);
    d.world.freeze();
    shows(&mut d, "* ada waves");
    ends(&mut d);
}

/// The same at the prompt: it isn't in front, but the line is kept, and what was said meanwhile is there when somebody comes back.
#[test]
fn behind_the_prompt() {
    let (servers, mut d) = (Servers::start(), desk(80));
    begin(&mut d, &servers);
    let Seat::Program(number) = d.shell.seat() else { panic!("can't be left") };
    d.shell.text("hello\n");
    d.shell.go_to(Seat::Prompt);
    until(&mut d, "the prompt", |d| !d.shell.is_writing());
    // It asks beside whatever works at the prompt.
    d.shell.text("seq 3000 | sort -n | tail -n 1\n");
    for _ in 0..500 {
        d.turn();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(d.last().contains("3000"), "{}", d.last());
    assert!(d.shell.standing()[0].1.goes_on);
    d.shell.go_to(Seat::Program(number));
    until(&mut d, "irc again", |d| d.shell.is_writing());
    shows(&mut d, "* ada waves");
    // Ended while nobody looks.
    d.shell.go_to(Seat::Prompt);
    until(&mut d, "the prompt", |d| !d.shell.is_writing());
    d.shell.text(&format!("kill {number}\n"));
    until(&mut d, "its end", |d| d.shell.standing().is_empty());
}

/// `PICTURES=folder cargo test -p luneo-beam-shell --test irc pictures` writes how it looks.
#[test]
fn pictures() {
    let servers = Servers::start();
    for columns in [40, 80] {
        let mut d = desk(columns);
        begin(&mut d, &servers);
        d.shell.text("hello\n");
        shows(&mut d, "max is gone");
        d.shell.text("Somebody writes a line that is longer than a TV set is wide, so that it goes on below.\n");
        shows(&mut d, "goes on below.");
        d.shell.text("and one more");
        d.settle();
        picture(&d, "irc");
        d.press(ENTER);
        ends(&mut d);
    }
}
