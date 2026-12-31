//! Programs for this processor in the shell: words, pipes, files, permissions, the terminal. What the kernel does the test plays (`Fake::tool`).
mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Kind, Part};
use luneo_beam_shell::Key;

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
fn settle(d: &mut Desk) {
    for _ in 0..300 {
        d.turn();
    }
    d.settle();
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

#[test]
fn everything_else_is_asked() {
    let mut d = desk(&[("t", "read notes.txt\nread /home/Ein%20Brief.txt")]);
    d.shell.text("t\n");
    settle(&mut d);
    assert!(d.last().contains("t wants to read ~/notes.txt"), "{}", d.last());
    assert!(d.last().contains("<Always>"), "{}", d.last());
    d.shell.text("\n");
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
    assert!(d.run("allow t no").contains("t         files     no"));
    assert_eq!(d.run("t"), "read: 13\nnew");
    assert!(d.run("allow nothing yes").contains("there is no app or program nothing"));
}

#[test]
fn some_places_are_shut() {
    for path in ["/system/x", "/home/bin/evil", "/home/bin./evil", "/Home/AUTOEXEC.SH ", "/home/autoexec.sh", "/saves/x", "/home/apps/notes/x"] {
        let mut d = desk(&[("t", "save $1 x\nout end")]);
        let said = d.run(&format!("allow t yes; t '{path}'"));
        assert!(said.contains("no program may write there\nsave: 13\nend"), "{said}");
        assert!(!d.world.has(path) && !d.world.nodes.keys().any(|n| n.contains("evil")));
    }
    // Keys and what belongs to them nobody sees.
    let mut d = desk(&[("t", "read /ssh/host")]);
    d.world.put("/ssh", Kind::Folder, b"");
    d.world.put("/ssh/host", Kind::File, b"secret");
    assert_eq!(d.run("t /ssh/host"), "read: 13");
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
