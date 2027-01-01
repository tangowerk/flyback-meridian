//! `news` against a made-up server: reading, threads, marks, writing, and servers that behave badly.
#![allow(dead_code)]
mod common;
#[path = "common/classics.rs"]
mod classics;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, click, desk, picture, run, screen, shows, until};
use common::Desk;
use luneo_beam_home::Kind::File;
use luneo_beam_shell::Button;

const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const DOWN: u8 = 0x51;
const LEFT: u8 = 0x50;
const END: u8 = 0x4D;

fn begin(d: &mut Desk, servers: &Servers, groups: &str) {
    d.world.put("/home/news.txt", File, format!("# mine\nserver: 192.168.7.9 {}\nname: Kim <kim@example.org>\n", servers.port("nntp")).as_bytes());
    // Somebody has said yes to that server before.
    d.world.door.visits.allow("news", std::net::SocketAddrV4::new([192, 168, 7, 9].into(), servers.port("nntp")));
    if !groups.is_empty() {
        d.world.put("/home/.newsrc", File, groups.as_bytes());
    }
}

/// Until the server has told how many are new there.
fn counted(d: &mut Desk, group: &str, n: &str) {
    until(d, "counts", |d| screen(d).iter().any(|l| l.starts_with(&format!(" {group} ")) && l.trim_end().ends_with(n)));
}

fn control(d: &mut Desk, usage: u8) {
    d.shell.key(0xE0, true);
    d.press(usage);
    d.shell.key(0xE0, false);
}

#[test]
fn the_first_time() {
    let (servers, mut d) = (Servers::start(), desk(80));
    d.shell.text("news\n");
    shows(&mut d, "Server for news:");
    d.shell.text(&format!("192.168.7.9:{}\n", servers.port("nntp")));
    shows(&mut d, "Find groups");
    assert!(d.world.data("/home/news.txt").contains(&format!("server: 192.168.7.9 {}\n", servers.port("nntp"))));
    d.press(ENTER);
    shows(&mut d, "Groups with:");
    d.shell.text("sys.tv\n");
    shows(&mut d, "comp.sys.tv.repair");
    assert!(!screen(&d).concat().contains("private"));
    d.shell.text("+");
    shows(&mut d, "is one of yours now");
    d.press(LEFT);
    shows(&mut d, "Find groups");
    shows(&mut d, "comp.sys.tv ");
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());
    assert_eq!(d.world.data("/home/.newsrc"), "comp.sys.tv: \n");
}

#[test]
fn threads_and_articles() {
    let (servers, mut d) = (Servers::start(), desk(80));
    begin(&mut d, &servers, "comp.sys.tv: 1-101\ncomp.gone: 1-5\n");
    d.shell.text("news\n");
    until(&mut d, "counts", |d| screen(d).iter().any(|l| l.contains("comp.sys.tv") && l.trim_end().ends_with('4')));
    d.press(ENTER);
    shows(&mut d, "4 new");
    let s = screen(&d);
    let at = |words: &str| s.iter().position(|l| l.contains(words)).unwrap_or_else(|| panic!("{words}\n{}", s.join("\n")));
    // The newest thread first, answers below what they answer to.
    assert!(at("Scan lines") < at("Which tube") && at("Which tube") < at("Ada") && at("Ada") < at("Kim") && at("Kim") < at("Grüße to all") && s.concat().contains("Jörg"), "{s:?}");
    assert!(s[at("Ada")].contains("└") && !s.concat().contains('\x1b'));
    // From one that is new to the next one.
    d.press(ENTER);
    shows(&mut d, "line 10");
    d.shell.text("n");
    shows(&mut d, "Schön");
    let s = screen(&d).join("\n");
    assert!(s.contains("Schön  gesagt.") && s.contains("\n.with a point") && s.contains("> What somebody writes") && s.contains("3 Oct"), "{s}");
    d.shell.text("n");
    shows(&mut d, "A picture.");
    assert!(screen(&d).concat().contains("tower.png"));
    d.shell.text("u");
    shows(&mut d, "it is new again");
    d.press(LEFT);
    shows(&mut d, "2 new");
    d.shell.text("c");
    shows(&mut d, "all of them are read");
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());
    assert_eq!(d.world.data("/home/.newsrc"), "comp.sys.tv: 1-105\ncomp.gone: 1-5\n");
}

#[test]
fn writing() {
    let (servers, mut d) = (Servers::start(), desk(80));
    begin(&mut d, &servers, "comp.sys.tv: 1-100\n");
    d.shell.text("news\n");
    counted(&mut d, "comp.sys.tv", "5");
    click(&mut d, "comp.sys.tv ");
    shows(&mut d, "5 new");
    click(&mut d, "Which tube is the best?  ");
    shows(&mut d, "What somebody writes");
    d.shell.text("r");
    until(&mut d, "the editor", |d| screen(d).is_empty() && d.shell.is_busy());
    d.settle();
    // Nothing new in it: not sent.
    d.press(ESCAPE);
    shows(&mut d, "there is nothing new in it");
    d.press(ENTER);
    until(&mut d, "the editor", |d| screen(d).is_empty());
    d.settle();
    control(&mut d, END);
    d.shell.text("A round one.\n.");
    control(&mut d, 0x16);
    d.press(ESCAPE);
    shows(&mut d, "Send it?");
    assert!(screen(&d).concat().contains("Everybody can read it in"));
    d.press(DOWN);
    d.press(ENTER);
    shows(&mut d, "it is on its way");
    d.press(LEFT);
    d.press(LEFT);
    shows(&mut d, "Find groups");
    click(&mut d, "comp.sys.tv ");
    // In its thread, below what it answers to.
    click(&mut d, "6 Oct 26");
    shows(&mut d, "A round one.");
    assert!(screen(&d).iter().any(|l| l == ".") && !d.world.has("/home/article.txt"));
}

#[test]
fn who_comes() {
    let (servers, mut d) = (Servers::start(), desk(40));
    begin(&mut d, &servers, "private.group: \n");
    d.shell.text("news\n");
    shows(&mut d, "Your name at this server:");
    d.shell.text("kim\n");
    shows(&mut d, "Password of kim");
    d.shell.text("wrong\n");
    shows(&mut d, "Sorry");
    d.press(ENTER);
    d.shell.text("l");
    shows(&mut d, "Password of kim");
    d.shell.text("secret");
    assert!(!screen(&d).concat().contains("secret"));
    d.press(ENTER);
    until(&mut d, "one", |d| screen(d).iter().any(|l| l.contains("private.group") && l.trim_end().ends_with('1')));
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());
    let kept = d.world.data("/home/news.txt");
    assert!(kept.contains("user: kim\n") && kept.contains("# mine") && !kept.contains("secret"), "{kept}");
}

#[test]
fn bad_ones_and_a_controller() {
    let (servers, mut d) = (Servers::start(), desk(40));
    begin(&mut d, &servers, "test.slow: \ntest.ever: \n");
    d.shell.text("news\n");
    counted(&mut d, "test.ever", "1");
    d.push(Button::Ok);
    shows(&mut d, "1 new");
    // The server has hung up meanwhile: it is called again.
    d.push(Button::Ok);
    shows(&mut d, "still here");
    d.push(Button::Back);
    shows(&mut d, "Answer...");
    d.push(Button::Ok);
    shows(&mut d, "0 new");
    d.push(Button::Back);
    d.push(Button::Ok);
    shows(&mut d, "Find groups");
    click(&mut d, "test.ever");
    shows(&mut d, "1 new");
    d.press(ENTER);
    shows(&mut d, "that is too much");
    d.press(ESCAPE);
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());
}

#[test]
fn in_a_pipe() {
    let (servers, mut d) = (Servers::start(), desk(80));
    let port = servers.port("nntp");
    let e = run(&mut d, "news -p comp.sys.tv | cat");
    assert!(e.contains("which server?"), "{e}");
    let e = run(&mut d, &format!("news -s 192.168.7.9:{port} -g tv | cat"));
    assert!(e.contains("5  comp.sys.tv\n") && e.contains("1  comp.sys.tv.repair"), "{e}");
    let e = run(&mut d, &format!("news -s 192.168.7.9:{port} -p comp.sys.tv | grep Ada"));
    assert!(e.contains("103  Ada") && e.contains("Re: Which tube"), "{e}");
    let e = run(&mut d, &format!("news -s 192.168.7.9:{port} -p comp.sys.tv 101"));
    assert!(e.contains("From: Jo Smith <jo@a.example>") && e.contains("Grüße"), "{e}");
    let e = run(&mut d, &format!("news -s 192.168.7.9:{port} -p comp.none"));
    assert!(e.contains("no such group"), "{e}");
    let e = run(&mut d, &format!("news -s 192.168.7.9:{} -p comp.none", servers.port("gopher")));
    assert!(e.contains("192.168.7.9"), "{e}");
}

/// `PICTURES=folder cargo test -p luneo-beam-shell --test news pictures` writes how it looks.
#[test]
fn pictures() {
    let servers = Servers::start();
    for columns in [40, 80] {
        let mut d = desk(columns);
        begin(&mut d, &servers, "comp.sys.tv: 1-101\ncomp.sys.tv.repair: \ncomp.empty: \n");
        d.shell.text("news\n");
        until(&mut d, "counts", |d| screen(d).iter().any(|l| l.contains("comp.sys.tv ") && l.trim_end().ends_with('4')));
        picture(&d, "news-groups");
        d.press(ENTER);
        shows(&mut d, "4 new");
        picture(&d, "news-threads");
        d.shell.text("n");
        shows(&mut d, "line 10");
        d.shell.text("n");
        shows(&mut d, "Schön");
        picture(&d, "news-article");
    }
}
