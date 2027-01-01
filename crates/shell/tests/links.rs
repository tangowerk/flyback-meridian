//! Words behind the name of an app, and who opens a link.
#![allow(dead_code)]
#[path = "common/classics.rs"]
mod classics;
mod common;
#[path = "common/sockets.rs"]
mod sockets;

use classics::{Servers, click, screen, shows, until};
use common::{Desk, Fake};
use flyback_home::Kind;
use flyback_systems::others::learn;
use std::sync::Once;

const LEFT: u8 = 0x50;
const RIGHT: u8 = 0x4F;
const ENTER: u8 = 0x28;

fn desk() -> Desk {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let app = |name: &str, title: &str, more: &str| learn(&format!("name: {name}\ntitle: {title}\nversion: 1\nauthor: Somebody\nlicence: MIT\n{more}\n")).unwrap();
        app("flash", "Flash", "opens: http https\nendings: htm");
        app("rival", "Flash", "opens: https gopher");
        app("hello", "Hello", "words: yes\nendings: txt");
        app("mute", "Mute", "");
        app("gone", "Gone", "opens: ftp");
    });
    let mut w = Fake::new();
    for name in ["flash", "rival", "hello", "mute"] {
        w.put(&format!("/apps/{name}"), Kind::Game, b"");
    }
    w.put("/home/note.txt", Kind::File, b"x");
    w.put("/home/page.htm", Kind::Game, b"x");
    Desk::new(w, "/home", 60)
}

/// What was started with this line, and what the shell said.
fn begun(d: &mut Desk, line: &str) -> (Vec<String>, String) {
    d.world.started.clear();
    // Whoever was started before is laid aside.
    if d.world.guest.is_some() {
        d.world.freeze();
    }
    let said = d.run(line);
    (d.world.started.clone(), said)
}

#[test]
fn words_reach_an_app_that_takes_them() {
    let mut d = desk();
    for line in ["flash example.org", "run flash example.org", "/apps/flash example.org", "run /apps/flash.app example.org"] {
        let (started, said) = begun(&mut d, line);
        assert_eq!(started, ["/apps/flash example.org"], "{line}: {said}");
    }
    assert_eq!(begun(&mut d, "hello you  'and  me' -x").0, ["/apps/hello you and  me -x"]);
    assert_eq!(begun(&mut d, "hello").0, ["/apps/hello"]);
    assert_eq!(begun(&mut d, "X=there; hello $X").0, ["/apps/hello there"]);
    let (started, said) = begun(&mut d, "mute you");
    assert!(started.is_empty() && said.contains("takes no words"), "{said}");
    // A file that it opens is one, as always.
    assert_eq!(begun(&mut d, "flash page.htm").0, ["/home/page.htm"]);
    assert_eq!(begun(&mut d, "flash other.htm").0, ["/apps/flash other.htm"]);
    let (started, said) = begun(&mut d, &format!("hello {}", "x".repeat(2001)));
    assert!(started.is_empty() && said.contains("2000 letters at most"), "{said}");
    let (started, said) = begun(&mut d, "hello $(printf 'a\\033b')");
    assert!(started.is_empty(), "{said}");
}

#[test]
fn a_person_says_once_who_opens_links() {
    let mut d = desk();
    let (started, said) = begun(&mut d, "open https://example.org/a?b=1#c");
    assert!(started.is_empty() && said.contains("Which app shall open https links from now on?"), "{said}");
    assert!(said.contains("Flash") && said.contains("Flash (rival)") && said.contains("None"), "{said}");
    d.press(RIGHT);
    d.press(ENTER);
    d.settle();
    assert_eq!(d.world.started, ["/apps/rival https://example.org/a?b=1#c"]);
    // From now on nobody asks, and Flyback still has gopher itself.
    assert_eq!(d.world.door.passes.openers, [("https".into(), "rival".into())]);
    assert!(d.world.door.passes.changed);
    assert_eq!(begun(&mut d, "open HTTPS://example.org").0, ["/apps/rival HTTPS://example.org"]);
    assert!(begun(&mut d, "allow").1.contains("rival     opens     https links"), "{}", d.last());
    // The only one for http has to be allowed as well.
    let (started, said) = begun(&mut d, "open http://example.org");
    assert!(started.is_empty() && said.contains("Shall Flash, by \"Somebody\", open http links from now on?"), "{said}");
    d.press(ENTER);
    d.settle();
    assert_eq!(d.world.started, ["/apps/flash http://example.org"]);
    assert_eq!(d.world.door.passes.opener("https"), Some("rival"), "what was said stays");
    // Without a kind it is one for the web.
    assert_eq!(begun(&mut d, "open example.org").0, ["/apps/rival example.org"]);
    begun(&mut d, "open -a flash");
    assert_eq!(begun(&mut d, "open example.org").0, ["/apps/flash example.org"]);
    assert_eq!(begun(&mut d, "open -a rival https://b.example").0, ["/apps/rival https://b.example"]);
    begun(&mut d, "open -a ask");
    assert!(d.world.door.passes.openers.is_empty());
    // Its file has gone: it isn't asked any more.
    begun(&mut d, "open -a rival");
    d.world.nodes.remove("/apps/rival");
    let (started, said) = begun(&mut d, "open https://example.org");
    assert!(started.is_empty() && said.contains("Shall Flash, by \"Somebody\", open https"), "{said}");
    d.press(RIGHT);
    d.press(ENTER);
    d.settle();
    assert!(d.world.started.is_empty());
    d.press(LEFT);
}

#[test]
fn nobody_takes_links_by_itself() {
    let mut d = desk();
    // Flyback's own keeps its links until somebody says otherwise.
    let (started, said) = begun(&mut d, "open gopher://example.org");
    assert!(started.is_empty() && !said.contains("Shall"), "{said}");
    let mut d = desk();
    d.run("open -a rival gopher://example.org");
    assert_eq!(d.world.started, ["/apps/rival gopher://example.org"]);
    d.world.freeze();
    d.run("open -a gopher");
    assert_eq!(d.world.door.passes.opener("gopher"), None);
    // Nobody is there to ask.
    d.world.put("/home/a.sh", Kind::File, b"open https://example.org\n");
    d.world.started.clear();
    let said = d.run("sh a.sh");
    if d.world.started.is_empty() && !said.contains("Which") {
        assert!(said.contains("open -a flash or open -a rival"), "{said}");
    }
    for (line, why) in [
        ("open ftp://example.org", "No app here opens ftp links"), ("open wais://example.org", "No app here opens wais links"), ("open nothing", "is no address"), ("open -a nobody", "there is no app nobody"),
        ("open -a hello", "there is no app hello that opens links"), ("open -a flash gopher://a", "opens only http and https links"), ("open 'https://a b'", "no spaces"), ("open a b", "too many words"), ("open /home", "is a folder"),
    ] {
        let (started, said) = begun(&mut d, line);
        assert!(started.is_empty() && said.contains(why), "{line}: {said}");
    }
    assert_eq!(begun(&mut d, "open page.htm").0, ["/home/page.htm"]);
    assert!(!d.run("open").contains("no address"));
}

const DOWN: u8 = 0x51;
const F1: u8 = 0x3A;
const ESCAPE: u8 = 0x29;

/// With the made-up servers.
fn online() -> (Servers, Desk) {
    let mut d = desk();
    d.world.net = Box::new(sockets::Sockets::default());
    (Servers::start(), d)
}

/// What somebody out there has written leads on only with a key on the link and one more on its address.
#[test]
fn a_link_in_gopher() {
    let (servers, mut d) = online();
    d.world.nodes.remove("/apps/rival");
    d.shell.text(&format!("gopher 192.168.7.9:{}\n", servers.port("gopher")));
    click(&mut d, "The same on the web");
    // The first time it is also asked who opens such ones.
    shows(&mut d, "http://www.example.org/: Shall Flash");
    d.press(DOWN);
    d.press(ENTER);
    shows(&mut d, "About this place");
    assert!(d.world.started.is_empty() && d.world.door.passes.opener("http").is_none());
    click(&mut d, "The same on the web");
    shows(&mut d, "Shall Flash");
    d.press(ENTER);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
    assert_eq!((d.world.started.as_slice(), d.world.door.passes.opener("https")), (&["/apps/flash http://www.example.org/".to_string()][..], Some("flash")));
    // Gopher is still where it was, and from now on only the address is shown.
    d.world.freeze();
    d.world.started.clear();
    shows(&mut d, "About this place");
    click(&mut d, "The same on the web");
    shows(&mut d, "Open http://www.example.org/ with Flash?");
    d.press(ESCAPE);
    shows(&mut d, "About this place");
    assert!(d.world.started.is_empty());
}

#[test]
fn a_link_without_an_app() {
    let (servers, mut d) = online();
    ["flash", "rival"].iter().for_each(|a| _ = d.world.nodes.remove(&format!("/apps/{a}")));
    d.shell.text(&format!("gopher 192.168.7.9:{}\n", servers.port("gopher")));
    click(&mut d, "The same on the web");
    shows(&mut d, "No app here opens http links");
    shows(&mut d, "http://www.example.org/");
}

#[test]
fn links_in_news_and_irc() {
    let (servers, mut d) = online();
    d.run("open -a flash");
    d.world.put("/home/news.txt", Kind::File, format!("server: 192.168.7.9 {}\nname: Kim <kim@example.org>\n", servers.port("nntp")).as_bytes());
    d.world.put("/home/.newsrc", Kind::File, b"comp.sys.tv: 1-101\n");
    // Somebody has said yes to that server before.
    d.world.door.visits.allow("news", std::net::SocketAddrV4::new([192, 168, 7, 9].into(), servers.port("nntp")));
    d.shell.text("news\n");
    until(&mut d, "counts", |d| screen(d).iter().any(|l| l.contains("comp.sys.tv") && l.trim_end().ends_with('4')));
    d.press(ENTER);
    shows(&mut d, "4 new");
    click(&mut d, "Ada");
    shows(&mut d, "gesagt.");
    d.shell.text("o");
    shows(&mut d, "Open https://news.example/tv?a=1 with Flash?");
    d.press(ENTER);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
    assert_eq!(d.world.started, ["/apps/flash https://news.example/tv?a=1"]);
    d.world.freeze();
    d.world.started.clear();
    shows(&mut d, "gesagt.");
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());

    d.shell.text(&format!("irc -n beamtest 192.168.7.9:{} tv\n", servers.port("irc")));
    shows(&mut d, "4 here");
    d.shell.text("/open\n");
    shows(&mut d, "there is no link");
    d.press(ENTER);
    d.shell.text("one http://a.example/1, two (https://b.example/2).\n");
    shows(&mut d, "two (");
    d.press(F1);
    shows(&mut d, "Open a link...");
    d.shell.text("o");
    shows(&mut d, "None");
    d.press(DOWN);
    d.press(ENTER);
    shows(&mut d, "Open https://b.example/2 with Flash?");
    d.press(ENTER);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
    assert_eq!(d.world.started, ["/apps/flash https://b.example/2"]);
}

/// Somebody elsewhere asks for a line while the app that a link has opened is in front, and the program with the link stands behind it: they hear why not, and don't wait.
#[test]
fn a_line_from_elsewhere_behind_a_link() {
    let (servers, mut d) = online();
    d.run("open -a flash");
    d.shell.text(&format!("gopher 192.168.7.9:{}\n", servers.port("gopher")));
    click(&mut d, "The same on the web");
    shows(&mut d, "Open http://www.example.org/ with Flash?");
    d.press(ENTER);
    until(&mut d, "the app", |d| !d.world.started.is_empty());
    for _ in 0..2000 {
        d.turn();
    }
    assert!(!d.shell.exec("echo in") && d.shell.is_taken());
    d.world.freeze();
    shows(&mut d, "About this place");
    d.shell.text("q");
    until(&mut d, "the end", |d| !d.shell.is_busy());
    assert!(!d.shell.is_taken() && d.shell.exec("echo in"));
}
