//! Programs for this processor in the shell: words, pipes, files, permissions, the terminal. What the kernel does the test plays (`Fake::tool`).
mod common;
#[path = "common/sockets.rs"]
mod sockets;

use common::{Desk, Fake};
use sockets::Sockets;
use flyback_home::{Event, Kind, Part};
use flyback_shell::Key;
use std::{io::{BufRead, BufReader, Write}, net::TcpListener};

fn desk(tools: &[(&str, &str)]) -> Desk {
    let mut w = Fake::new();
    w.put("/home/bin", Kind::Folder, b"");
    for (name, does) in tools {
        w.tool(&format!("/home/bin/{name}"), does);
    }
    Desk::new(w, "/home", 80)
}

/// Its answer to one line.
fn run(does: &str, line: &str) -> String {
    let mut d = desk(&[("t", does)]);
    let said = d.run(line);
    assert!(d.world.tools.is_empty(), "{line}: still runs");
    said
}

/// Also until half a line is shown.
#[test]
fn a_crash_is_heard() {
    let mut d = desk(&[("t", "crash"), ("u", "exit 3")]);
    for (line, heard) in [("t", vec![Event::Crash]), ("u", vec![]), ("cat nothing", vec![Event::Error])] {
        d.run(line);
        d.turn();
        assert_eq!(std::mem::take(&mut d.world.sounds).into_iter().map(|(event, _)| event).collect::<Vec<_>>(), heard, "{line}");
    }
}

fn settle(d: &mut Desk) {
    for _ in 0..300 {
        d.turn();
    }
    d.settle();
}

/// Until this line is on the screen. A server of this computer answers when it gets the processor, and that may take longer than the quiet turns of `settle`.
fn until(d: &mut Desk, line: &str) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        settle(d);
        if screen(d).is_some_and(|s| s.iter().any(|l| l == line)) || std::time::Instant::now() > end {
            return;
        }
    }
}

/// As long as a question is deaf.
fn wait(d: &mut Desk) {
    settle(d);
    d.now += 1_000_000;
    settle(d);
}

fn screen(d: &Desk) -> Option<Vec<String>> {
    d.shell.transcript().blocks.last()?.parts.iter().rev().find_map(|p| match p {
        Part::Cells(c) => Some(c.cells.chunks(c.columns).map(|row| row.iter().map(|c| c.letter).collect::<String>().trim_end().to_string()).collect()),
        _ => None,
    })
}

#[test]
fn words_values_and_codes() {
    assert_eq!(run("words", "t a 'b c' *.txt"), "[\"t\", \"a\", \"b c\", \"Ein Brief.txt\", \"notes.txt\"]");
    assert_eq!(run("value HOME\nvalue X\nvalue TERM", "X=5 t"), "Some(\"/home/tools/t\")\nSome(\"5\")\nSome(\"xterm-256color\")");
    assert_eq!(run("exit 3", "t; echo $?"), "3");
    assert_eq!(run("exit 3", "t || echo no"), "no");
    assert_eq!(run("out hello\\n", "t && echo yes"), "hello\nyes");
    // Without an end of the line, and with the codes for colours.
    assert_eq!(run("out \\e[1mbold\\e[0m", "t"), "bold");
    assert_eq!(run("crash 139", "t; echo $?"), "t: read at 0x0, an address that is empty (at 0x1234)\n139");
    assert_eq!(run("damaged", "t; echo $?"), "t: the file is damaged\n126");
    assert_eq!(run("", "type t"), "t is a program: /home/bin/t");
}

#[test]
fn in_pipes_and_files() {
    assert_eq!(run("cat", "echo one two | t"), "ONE TWO");
    assert_eq!(run("cat", "echo one two | t | t | wc -w"), "2");
    assert_eq!(run("cat", "t < notes.txt | head -n 1"), "ONE");
    assert_eq!(run("cat", "t <<< word"), "WORD");
    assert_eq!(run("yes", "t | head -n 3"), "y\ny\ny");
    assert_eq!(run("cat", "yes | t | head -n 2"), "Y\nY");
    assert_eq!(run("out a\\n\nerr b\\n", "t > o; cat o"), "b\na");
    assert_eq!(run("out a\\n\nerr b\\n", "t > o 2>&1; cat o"), "a\nb");
    assert_eq!(run("out a\\n\nerr b\\n", "t 2> o; cat o"), "a\nb");
    assert_eq!(run("out a\\n\nerr b\\n", "t 2> /dev/null"), "a");
    assert_eq!(run("out a\\n\nerr b\\n", "x=$(t 2>&1); echo \"<$x>\""), "<a\nb>");
    assert_eq!(run("out 5", "echo $(( $(t) + 1 ))"), "6");
    // Bytes stay as they are.
    let mut d = desk(&[("t", "cat")]);
    d.world.put("/home/b", Kind::File, &[0, 0xFF, b'a', 0x80, 10]);
    d.run("t < b > c");
    assert_eq!(d.world.nodes["/home/c"].data, [0, 0xFF, b'A', 0x80, 10]);
}

#[test]
fn in_scripts() {
    let mut d = desk(&[("t", "line"), ("up", "cat")]);
    d.world.put("/home/bin/s", Kind::File, b"#!/bin/sh\nfor i in 1 2 3; do t; done\nwhile read x; do echo \"$x\" | up; done");
    assert_eq!(d.run("printf 'a\\nb\\nc\\nd\\ne\\n' | s | wc -l"), "3");
    assert_eq!(d.run("up() { echo mine; }; up"), "mine");
}

#[test]
fn a_person_types() {
    let mut d = desk(&[("t", "out Name? \nline\nline\nline")]);
    d.shell.text("t\n");
    settle(&mut d);
    assert_eq!(d.last(), "Name?");
    d.shell.text("Kim\n");
    settle(&mut d);
    assert_eq!(d.last(), "Name? Kim\n<Kim\\n>");
    d.shell.text("\n");
    settle(&mut d);
    assert!(d.last().ends_with("<\\n>"), "{}", d.last());
    // Ctrl+D
    d.shell.press_key(Key::Ctrl('d'), false, true, false);
    settle(&mut d);
    assert!(d.last().ends_with("< end>"), "{}", d.last());
    assert!(d.world.tools.is_empty());
}

#[test]
fn stopped() {
    for does in ["spin", "line", "wait 100000000", "yes"] {
        let mut d = desk(&[("t", does)]);
        d.shell.text("t\n");
        for _ in 0..200 {
            d.turn();
        }
        assert_eq!(d.world.tools.len(), 1, "{does}");
        d.shell.press_key(Key::Ctrl('c'), false, true, false);
        settle(&mut d);
        assert!(d.world.tools.is_empty(), "{does}");
        assert!(d.last().ends_with("stopped"), "{does}: {}", d.last());
        assert_eq!(d.run("echo on"), "on");
    }
}

#[test]
fn files_by_name() {
    assert_eq!(run("read $1", "t notes.txt | head -n 1"), "one");
    assert_eq!(run("save $1 new\nread $1", "t x.txt"), "new");
    assert_eq!(run("read x.txt", "echo a > x.txt; t --in=x.txt"), "a");
    assert_eq!(run("list $1", "t /games | head -n 1"), "c64");
    assert_eq!(run("look $1\nlook nothing", "t notes.txt"), "notes.txt File 30\nlook: 2");
    // The names around it.
    assert_eq!(run("list /home", "t | wc -l"), "4");
    // A folder of its own, and what it makes in /tmp.
    let mut d = desk(&[("T", "save /home/tools/t/scores 12\nread /home/tools/t/scores\nnew /tmp/x\nsave /tmp/x abc\nread /tmp/x\nrm /tmp/x")]);
    d.world.put("/tmp", Kind::Folder, b"");
    assert_eq!(d.run("T"), "12abc");
    assert_eq!((d.world.data("/home/tools/t/scores"), d.world.has("/tmp/x")), ("12".into(), false));
    // In pieces, and moved.
    assert_eq!(run("more a one\nlast a two\nmv a b\nread b", "t a b"), "onetwo");
    assert_eq!(run("mkdir d\nmkdir d", "t d"), "mkdir: 17");
}

/// As for apps: Flyback has something to write, too.
#[test]
fn the_last_of_the_card_is_not_for_programs() {
    let mut d = desk(&[("t", "save $1 12\nmore $2 34\nlast $2 5\nmkdir $3"), ("u", "more $1 1\nmore $1 23456789012345678")]);
    d.world.room = (16 << 20) + 1;
    assert_eq!(d.run("t a b c"), "t: ~/a: the card is full\nsave: 28\nt: ~/b: the card is full\nmore: 28");
    assert!(d.world.has("/home/c") && !d.world.has("/home/a"));
    d.world.room -= 2;
    assert!(d.run("t a b d").ends_with("mkdir: 28"));
    d.world.room = (16 << 20) + 20;
    assert_eq!(d.run("t a b d"), "");
    assert_eq!((d.world.data("/home/a"), d.world.data("/home/b")), ("12".into(), "345".into()));
    // In the middle: what was there stays, and nothing is left over.
    let before = d.run("ls");
    assert_eq!(d.run("u a"), "u: ~/a: the card is full\nmore: 28");
    assert_eq!((d.world.data("/home/a"), d.run("ls")), ("12".into(), before));
}

#[test]
fn everything_else_is_asked() {
    let mut d = desk(&[("t", "read notes.txt\nread /home/Ein%20Brief.txt")]);
    d.shell.text("t\n");
    settle(&mut d);
    assert!(d.last().contains("t wants to read ~/notes.txt"), "{}", d.last());
    assert!(d.last().contains("<Not now> <Always> <Never>"), "{}", d.last());
    // Too early for anybody to have read it, and then Enter alone allows nothing.
    d.shell.text("a");
    settle(&mut d);
    assert!(!d.last().contains("one"), "{}", d.last());
    wait(&mut d);
    d.shell.text("\n");
    settle(&mut d);
    assert!(d.last().contains("read: 13\nread: 13"), "{}", d.last());
    d.shell.text("t\n");
    wait(&mut d);
    d.shell.text("a");
    settle(&mut d);
    assert!(d.last().contains("one\ntwo words"), "{}", d.last());
    // It is kept, for this program.
    assert!(d.run("t").starts_with("one"));
    assert!(d.run("allow").contains("t         files     yes"));
    d.world.tool("/home/bin/t", "read notes.txt\nout new");
    d.shell.text("t\n");
    settle(&mut d);
    assert!(d.last().contains("wants to read"), "{}", d.last());
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    settle(&mut d);
    assert!(d.run("allow set t no").contains("t         files     no"));
    assert_eq!(d.run("t"), "read: 13\nnew");
    // Also when its file is gone.
    assert_eq!(d.run("rm -f bin/t; allow set t ask"), "1 removed\nNo app wants the internet or your files.");
    assert!(d.run("allow set nothing yes").contains("there is no app or program nothing"));
}

/// The program chooses the name: however long it is, the question is there as a whole.
#[test]
fn a_question_stays_in_sight() {
    let mut d = desk(&[("t", &format!("save /music/{}end x", "x/".repeat(1000)))]);
    d.shell.text("t\n");
    settle(&mut d);
    assert!(d.last().starts_with("t wants to write to /music/x/x/x") && d.last().len() < 250, "{}", d.last());
    assert!(d.last().contains("x/x/end, which you haven't given it. May it use all your files, now and later?"), "{}", d.last());
}

#[test]
fn some_places_are_shut() {
    for path in ["/system/x", "/home/bin/evil", "/home/bin./evil", "/Home/AUTOEXEC.SH ", "/home/autoexec.sh", "/saves/x", "/home/apps/notes/x"] {
        let mut d = desk(&[("t", "save $1 x\nout end")]);
        let said = d.run(&format!("allow set t yes; t '{path}'"));
        assert!(said.contains("no program may write there\nsave: 13\nend"), "{said}");
        assert!(!d.world.has(path) && !d.world.nodes.keys().any(|n| n.contains("evil")));
    }
    // Keys and what belongs to them nobody sees.
    let mut d = desk(&[("t", "read /ssh/host")]);
    d.world.put("/ssh", Kind::Folder, b"");
    d.world.put("/ssh/host", Kind::File, b"secret");
    assert_eq!(d.run("t /ssh/host"), "read: 13");
    // Nor those on another disk that a system may start from, though that is named.
    let mut d = desk(&[("t", "read /usb/A/system/ssh/host\nread /usb/A/x")]);
    d.world.plug("A");
    for folder in ["system", "system/ssh"] {
        d.world.put(&format!("/usb/A/{folder}"), Kind::Folder, b"");
    }
    d.world.put("/usb/A/system/ssh/host", Kind::File, b"secret");
    d.world.put("/usb/A/x", Kind::File, b"open");
    assert_eq!(d.run("t /usb/A"), "read: 13\nopen");
    // A FAT card has a second name for it.
    let mut d = desk(&[("t", "save $1 x\nout end")]);
    for (short, name) in [("/home/autoex~1.sh", "Autoexec.sh"), ("/home/letter~1.txt", "Letter to Kim.txt")] {
        d.world.put(short, Kind::File, b"mine");
        d.world.nodes.get_mut(short).unwrap().name = name.into();
    }
    assert!(d.run("allow set t yes; t /home/AUTOEX~1.SH").contains("no program may write there\nsave: 13\nend"), "{}", d.last());
    assert_eq!((d.run("t /home/letter~1.txt"), d.world.data("/home/autoex~1.sh"), d.world.data("/home/letter~1.txt")), ("end".into(), "mine".into(), "x".into()));
}

#[test]
fn the_whole_screen() {
    let mut d = desk(&[("t", "out before\\n\nraw\nout \\e[2J\\e[3;5HHere\nkey\nkey\ncooked\nout Bye\\n")]);
    d.shell.text("t\n");
    settle(&mut d);
    let s = screen(&d).unwrap();
    assert_eq!((s.len(), &*s[2]), (25, "    Here"));
    d.shell.press_key(Key::Char('q'), false, false, false);
    settle(&mut d);
    assert!(screen(&d).unwrap()[2].contains("Here<q>"), "{:?}", screen(&d));
    d.shell.press_key(Key::Up { shift: false }, false, false, false);
    settle(&mut d);
    // What it says at the end stays.
    assert!(d.last().contains("Bye"), "{}", d.last());
    assert!(d.world.tools.is_empty());
    assert_eq!(d.run("echo on"), "on");
    // Without the codes for a screen of its own it is only text.
    let mut d = desk(&[("t", "out \\e[2J\\e[HHello\\n")]);
    assert_eq!(d.run("echo | t"), "Hello");
}

#[test]
fn ctrl_c_on_its_screen() {
    let mut d = desk(&[("t", "raw\nkey\nspin")]);
    d.shell.text("t\n");
    settle(&mut d);
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    settle(&mut d);
    assert!(d.world.tools.is_empty(), "{}", d.last());
    // It wants that key itself: F9 ends it.
    let mut d = desk(&[("t", "raw all\nkey\nkey\nkey")]);
    d.shell.text("t\n");
    settle(&mut d);
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    settle(&mut d);
    assert!(screen(&d).unwrap()[0].contains("<\\u{3}>"), "{:?}", screen(&d));
    d.shell.press_key(Key::F(9), false, false, false);
    settle(&mut d);
    assert!(d.last().contains("End it"), "{}", d.last());
    d.shell.text("\n");
    settle(&mut d);
    assert!(d.world.tools.is_empty());
    assert_eq!(d.run("echo on"), "on");
}

/// Runs a line that calls somebody, until it is done: the answers come when this computer gets to them.
fn run_out(d: &mut Desk, line: &str) -> String {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    d.run(line);
    while d.shell.is_busy() && std::time::Instant::now() < end {
        d.settle();
    }
    d.last()
}

/// Answers each line in capitals, and hangs up after `bye`.
fn server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            let mut lines = BufReader::new(socket.try_clone().unwrap()).lines();
            while let Some(Ok(line)) = lines.next() {
                if line == "slow" {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
                let _ = socket.write_all(format!("{}\n", line.to_uppercase()).as_bytes());
                if line == "bye" {
                    break;
                }
            }
        }
    });
    port
}

fn online(does: &str) -> Desk {
    let mut d = desk(&[("t", does)]);
    d.world.net = Box::new(Sockets::default());
    d
}

#[test]
fn it_calls() {
    let port = server();
    let does = format!("call 198.18.0.1 {port}\nsend hello\\n\ncame\nsend bye\\n\ncame\ncame\nsend late\nhang\nsend x");
    // One at home a person has to name; nobody else is asked for that.
    let mut d = online(&does);
    assert!(d.run("allow set t internet yes").contains("t         internet  yes"));
    assert!(d.run("t").starts_with("t: 198.18.0.1:"), "{}", d.last());
    assert!(d.last().contains("is at home: name it on the command line\ncall: 13"), "{}", d.last());
    assert_eq!(run_out(&mut d, "t 198.18.0.1"), "line 1\n(1 HELLO)\n(1 BYE)\n(1 end)\nsend: 32\nsend: 9");
    assert_eq!(run_out(&mut d, &format!("t 198.18.0.1:{port} | head -n 1")), "line 1");
    // Asked once, and only for this.
    let mut d = online(&does.replace("198.18.0.1", "8.8.8.8"));
    d.shell.text("t\n");
    settle(&mut d);
    assert!(d.last().contains(&format!("t wants to call 8.8.8.8:{port}. May it use the internet, now and later?")), "{}", d.last());
    wait(&mut d);
    d.shell.text("a");
    settle(&mut d);
    assert!(d.last().contains("(1 HELLO)\n(1 BYE)"), "{}", d.last());
    assert!(!d.run("allow").contains("files"));
    assert!(d.run("allow set t no").contains("t         internet  no"));
    assert!(d.run("t").starts_with("call: 13"), "{}", d.last());
    // Nobody there, no TLS, and mail.
    let mut d = online("call 8.8.8.8 1\nsecure 8.8.8.60 443\ncall 8.8.8.8 25");
    d.run("allow set t yes");
    assert_eq!(d.run("t"), "t: 8.8.8.8:1: nobody listens there\ncall: 111\nt: 8.8.8.60:443: its certificate has expired\nsecure: 111\nt: 8.8.8.8:25: no program may send mail\ncall: 13");
}

#[test]
fn it_hears_keys_and_a_line() {
    let port = server();
    let mut d = online(&format!("raw\ncall 8.8.8.8 {port}\nsend one\\n\nkeys\nkeys\nkeys 50000\nsend two\\n\nkeys\nout end\nkey"));
    d.run("allow set t yes");
    d.shell.text("t\n");
    until(&mut d, "(1 ONE)");
    let s = screen(&d).unwrap();
    assert_eq!(s[..2], ["line 1", "(1 ONE)"], "{s:?}");
    d.shell.press_key(Key::Char('q'), false, false, false);
    until(&mut d, "end");
    let s = screen(&d).unwrap();
    assert_eq!(s[2..6], ["<q>", "<>", "(1 TWO)", "end"], "{s:?}");
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    settle(&mut d);
    assert!(d.world.tools.is_empty());
    // What comes on the line while the pipe has something, too, isn't lost, whichever is first.
    let mut d = online(&format!("call 8.8.8.8 {port}\n{}send bye\\n\n{}", "send hello\\n\nkeys\nkeys\n".repeat(100), "came\n".repeat(100)));
    d.run("allow set t yes");
    d.shell.text("for i in $(seq 150); do sleep 0.00$((i % 7)); echo $i; done | t; echo over\n");
    for _ in 0..500 {
        settle(&mut d);
        if d.last().ends_with("over") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!((d.last().matches("HELLO").count(), d.last().matches("BYE").count()), (100, 1), "{}", d.last());
    // Nor does it take away the question of F9.
    let mut d = online(&format!("raw\ncall 8.8.8.8 {port}\nsend slow\\n\nkeys\nkey"));
    d.run("allow set t yes");
    d.shell.text("t\n");
    settle(&mut d);
    d.shell.press_key(Key::F(9), false, false, false);
    settle(&mut d);
    std::thread::sleep(std::time::Duration::from_millis(600));
    settle(&mut d);
    assert!(d.last().contains("End it"), "{}", d.last());
    d.shell.text("\n");
    settle(&mut d);
    assert!(d.world.tools.is_empty());
}

/// What a program has said in a slice of its time isn't shown in one turn: the sound of a game beside it has to go on.
#[test]
fn nobody_waits_for_its_screen() {
    // Each of them moves the whole screen.
    let mut d = desk(&[("t", &format!("raw\nout {}end", "\\n".repeat(60_000)))]);
    d.shell.text("t\n");
    let shown = |d: &Desk| screen(d).is_some_and(|s| s.iter().any(|row| row.contains("end")));
    let mut turns = 0;
    while !shown(&d) {
        d.turn();
        turns += 1;
        assert!(turns < 1000, "never shown");
    }
    assert!(turns > 50, "{turns}");
}
