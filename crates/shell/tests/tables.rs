//! Tables on a real screen: no line is wider than it, whatever somebody has called his files, sticks and networks. Through a pipe all of it goes.
//! `cargo test -p flyback-shell --test tables -- --nocapture` shows them.
mod common;

use common::{Desk, Fake, flat};
use flyback_home::*;
use flyback_menu::{Menu, Settings};
use flyback_proto::Mode;

const LONG: &str = "The Great Giana Sisters - Zurück ins Land der Träume (1987)(Time Warp)[cr Someone][t +9].d64";

fn world() -> Fake {
    let mut w = Fake::new();
    w.put(&format!("/games/c64/{LONG}"), Kind::Game, &[0; 174_848]);
    w.put("/games/c64/A Folder With a Name That Is Longer Than a Line of a Television", Kind::Folder, b"");
    w.put("/games/c64/A Folder With a Name That Is Longer Than a Line of a Television/Readme, please read me first.txt", Kind::File, &[b'a'; 12_345]);
    w.nodes.values_mut().for_each(|n| n.time = common::NOW);
    w.plug("T7");
    w.plug("HOLIDAYS-IN-NORWAY-AND-SWEDEN-2026");
    w.put("/net", Kind::Folder, b"");
    w.put("/net/music", Kind::Folder, b"");
    w.maker = "Samsung Portable SSD T7 Shield, Generation 2, Revision B";
    w.mounts = vec![
        Mounted { name: "music".into(), from: "//diskstation.home.example/music-of-the-eighties".into(), user: Some("somebody".into()), kept: true, state: "SMB 3.1.1, encrypted".into() },
        Mounted { name: "A share with a long name".into(), from: "//192.0.2.44/x".into(), user: None, kept: false, state: "the server doesn't answer, the next try is in 30 seconds".into() },
    ];
    let title = "The Great Giana Sisters - Back to Dreamland";
    for folder in ["/open".to_string(), format!("/open/{title}"), format!("/open/{title}/states")] {
        w.put(&folder, Kind::Folder, b"");
    }
    w.put(&format!("/open/{title}/states/1"), Kind::State, b"x");
    w.disks = Some(Disks { count: 3, drives: vec![Some(0), None] });
    w.guest = Some(Guest { title: title.into(), folder: "/c64".into(), frozen: true, frame: 0, id: 1 });
    w.parked = vec![(3, "Krakout".into()), (4, "Another Game With a Very Long Name Indeed".into())];
    w.options = [("floppy", &["normal", "fast"][..], None), ("run-ahead", &["as set", "off", "1", "2", "3", "4", "5", "6"], Some("off")), ("sound-chip-filter", &["as set", "old", "new", "like the one from a real machine"], Some("old"))]
        .map(|(name, values, means)| Choice { name, values, now: 0, at_once: true, means }).into();
    w.machines = (vec!["A500 1 MB, as usual", "A500 512 KB, for early games and the first demos"], Some(0));
    w.pad = Some(Pad { lines: "button-a fire auto-3\n".into(), does: vec!["up", "down", "left", "right", "fire", "fire2", "fire3", "up-and-fire", "space", "return"] });
    let wave = |name: &str, lock| Wave { name: name.into(), strength: -61, channel: 1, lock, needs_password: true, is_ours: true };
    w.door.wifi.works = true;
    w.door.wifi.near = vec![wave("Lighthouse", "WPA2"), wave("The Neighbours Have 32 Letters!!", "only WPA3"), wave("Office", "WPA2 with names")];
    w.door.air.paired = ["Xbox Wireless Controller", "Somebody's Extraordinarily Long Keyboard Name", "Pad"].map(|name| Paired { name: name.into(), here: true, battery: Some("almost empty, charging".into()), ..Paired::read("a b c d e").unwrap() }).into();
    w.door.known = vec![Known { key: [0; 32], print: format!("SHA256:{}", "Ab3/".repeat(11)), name: "somebody@a-very-long-name-of-a-computer.example".into() }];
    w.door.hosts = vec![Host { key: [0; 32], print: format!("SHA256:{}", "Ab3/".repeat(11)), name: "[computer.somewhere.example]:2222".into() }];
    w.door.wired.cable = Some((1000, false));
    w.door.passes.openers = vec![("https".into(), "flash".into()), ("http".into(), "an-app-with-a-long-name-of-its-own".into())];
    w.is_crt = true;
    w.real = Some((Menu::new(Settings::default()), Mode::from_name("576i50").unwrap()));
    w.net = Box::new(Names);
    w
}

/// Only an address, with more servers than anybody has.
struct Names;

impl Net for Names {
    fn link(&self) -> Option<Link> {
        let a = |n| Ipv4Addr::new(192, 168, 254, n);
        Some(Link { address: a(117), prefix: 24, router: Some(a(1)), names: vec![a(101), a(102), a(103)], mac: [0xAB; 6] })
    }
    fn open(&mut self, _: Way) -> Result<LineId, Fault> {
        Err(Fault::NotFound)
    }
    fn stage(&mut self, _: LineId) -> Stage {
        unreachable!()
    }
    fn send(&mut self, _: LineId, _: &[u8]) -> usize {
        unreachable!()
    }
    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        unreachable!()
    }
    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        unreachable!()
    }
    fn news(&mut self, _: LineId) -> Option<News> {
        unreachable!()
    }
    fn finish(&mut self, _: LineId) {}
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn close(&mut self, _: LineId) {}
}

/// Sentences between or below the rows: the screen breaks them between two words.
const SENTENCES: &[&str] = &[
    "Together they may take", "Wi-Fi is on and rests", "No network is kept", "format 4 erases", "What is there is the work of others", "/net/A share with a long name: not found", "wc: /games/c64/A Folder With a Name That Is Longer Than a Line of a Television: is a folder",
];

/// Every one that says something in rows.
const ALL: &[&str] = &[
    "ls -l /games/c64", "ls -la /", "ls -lR /games", "ls -ld /games/c64/*", "ls -l /home", "tree /", "stat /games/c64/The*", "file /games/c64/*", "file /home/*", "du -a /games", "du /", "df", "usb", "format", "mount", "open", "ps", "free", "free -b",
    "option", "option machine", "button", "ip", "wifi", "bluetooth", "ssh", "ssh hosts", "allow", "set", "mode", "menu", "geometry", "shape", "port", "disk", "output", "zone", "cal", "cal 2027", "wc /games/c64/*", "xxd /home/notes.txt", "xxd -p /home/notes.txt",
    "od /home/notes.txt", "od -t x1z /home/notes.txt", "od -c /home/notes.txt", "hex /home/notes.txt", "unzip -l /home/long.zip", "tar -tvf /home/long.tar", "cpio -itvF /home/long.cpio", "uptime", "ver", "save", "help", "help files", "help ls", "get -l",
];

/// The lines of text that the last one said.
fn rows(d: &Desk) -> Vec<String> {
    let block = d.shell.transcript().blocks.last().unwrap();
    block.parts.iter().filter_map(|p| if let Part::Text(lines) = p { Some(lines.iter().map(flat).collect::<Vec<_>>()) } else { None }).flatten().collect()
}

#[test]
fn none_is_wider_than_the_screen() {
    for columns in [40, 80] {
        let mut d = Desk::new(world(), "/home", columns);
        d.shell.set_screen(columns);
        d.run("cd /games/c64; zip /home/long.zip *; tar cf /home/long.tar *; find . | cpio -o > /home/long.cpio; cd /home");
        let mut wide = Vec::new();
        for line in ALL {
            d.run(line);
            println!("--- {columns}: {line}");
            for row in rows(&d) {
                let n = row.chars().count();
                if SENTENCES.iter().any(|s| row.starts_with(s)) {
                    continue;
                }
                println!("{row}{}", if n > columns { format!("   <<< {n}") } else { String::new() });
                if n > columns {
                    wide.push(format!("{line}: {row}"));
                }
            }
        }
        assert!(wide.is_empty(), "{columns}:\n{}", wide.join("\n"));
    }
}

/// What a script gets, and whoever sends a line by SSH: every letter, in every column.
#[test]
fn through_a_pipe_goes_all_of_it() {
    let all = ["ls -l /games/c64", "du -a /games", "tree /games", "file /games/c64/*", "wc /games/c64/*.d64", "df", "usb", "mount", "ps", "allow", "ssh hosts", "bluetooth", "ip", "set", "option", "stat /games/c64/The*", "xxd /home/notes.txt", "od /home/notes.txt"];
    let (mut narrow, mut wide) = (Desk::new(world(), "/home", 40), Desk::new(world(), "/home", 400));
    for line in all {
        for how in [format!("{line} | cat"), format!("x=$({line}); echo \"$x\""), format!("{line} > /home/out.txt; cat /home/out.txt")] {
            let (a, b) = (narrow.run(&how), wide.run(&how));
            assert_eq!(a, b, "{how}");
            assert!(!a.contains('…') && a.lines().any(|l| l.chars().count() > 40), "{how}: {a}");
        }
    }
    // A line that came over SSH.
    assert!(narrow.shell.exec("ls -l /games/c64; tree /games"));
    let mut out = Vec::new();
    loop {
        narrow.turn();
        let heard = narrow.shell.hear();
        out.extend(heard.out);
        if heard.done.is_some() {
            break;
        }
    }
    assert_eq!(String::from_utf8(out).unwrap().matches(LONG).count(), 2);
}
