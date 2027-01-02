//! `less`, `man` and `watch`: what is in sight after some keys.
mod common;

use common::{Desk, Fake, flat, whole};
use flyback_home::{Kind, Page, Part};
use flyback_shell::{Button, Key};

fn page(d: &Desk) -> Option<&Page> {
    d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).find_map(|p| if let Part::Page(p) = p { Some(p) } else { None })
}

fn desk(columns: usize) -> Desk {
    let mut w = Fake::new();
    w.slow = 0;
    let lines: String = (1..=500).map(|n| format!("line {n}{}\n", if n % 100 == 42 { " Needle and more" } else { "" })).collect();
    w.put("/home/x", Kind::File, lines.as_bytes());
    w.put("/home/wide", Kind::File, format!("{}\n\tb\r\nlast", "0123456789".repeat(20)).as_bytes());
    let mut d = Desk::new(w, "/home", columns);
    // One row is for what stands below the text.
    d.shell.set_rows(21, 21);
    d
}

fn open(line: &str) -> Desk {
    let mut d = desk(80);
    d.run(line);
    assert!(page(&d).is_some(), "{line}: {}", d.last());
    d
}

/// `⎋` Escape, `⏎` Enter, `⇟` `⇞` pages, `↓` `↑` `←` `→`. Returns the first row, how many there are, and what is below them.
fn keys(d: &mut Desk, keys: &str) -> String {
    for c in keys.chars() {
        let word = false;
        d.shell.press_key(match c {
            '⎋' => Key::Escape,
            '⏎' => Key::Enter,
            '⌫' => Key::Backspace { word },
            '⇟' => Key::PageDown,
            '⇞' => Key::PageUp,
            '↓' => Key::Down { shift: false },
            '↑' => Key::Up { shift: false },
            '→' => Key::Right { word },
            '←' => Key::Left { word },
            '␃' => Key::Ctrl('c'),
            c => Key::Char(c),
        }, false, c == '␃', false);
        d.settle();
    }
    seen(d)
}

fn seen(d: &Desk) -> String {
    let Some(page) = page(d) else { return "closed".into() };
    let status = flat(&page.status[0]);
    format!("{}|{}", flat(&page.rows[0].line), status.split("   ").next().unwrap())
}

#[test]
fn turning_pages() {
    let mut d = open("less x");
    assert_eq!(seen(&d), "line 1|x  20");
    for (typed, wanted) in [
        ("j", "line 2|x  21"), ("↓⏎", "line 4|x  23"), ("k↑", "line 2|x  21"), (" ", "line 22|x  41"), ("⇟", "line 42 Needle and more|x  61"), ("b⇞⇞", "line 1|x  20"),
        ("d", "line 11|x  30"), ("u", "line 1|x  20"), ("40g", "line 40|x  59"), ("5j", "line 45|x  64"), ("G", "line 481|x  500 (END)"), ("j ", "line 481|x  500 (END)"),
        ("k", "line 480|x  499/500 99%"), ("50p", "line 251|x  270/500 54%"), ("g", "line 1|x  20/500 4%"), (":100⏎", "line 100|x  119/500 23%"), ("7", "line 100|:7"), ("⎋", "closed"),
    ] {
        assert_eq!(keys(&mut d, typed), wanted, "{typed}");
    }
    // Nothing stays of it, and the next line is typed as always.
    assert_eq!(d.run("echo ok"), "ok");
    assert!(!whole(d.shell.transcript(), 80).contains("line 1"));
    for out in ["q", "Q", "⎋", "␃", ":q⏎"] {
        assert_eq!(keys(&mut open("less x"), out), "closed");
    }
}

#[test]
fn finding() {
    let mut d = open("less x");
    for (typed, wanted) in [
        ("/Needle⏎", "line 42 Needle and more|x  61"), ("n", "line 142 Needle and more|x  161"), ("nn", "line 342 Needle and more|x  361"), ("N", "line 242 Needle and more|x  261"),
        ("?line 1.$⏎", "line 19|x  38"), ("n", "line 18|x  37"), ("/⏎", "line 19|x  38"), ("/nothing⏎", "line 19|not found"), ("/needle⏎", "line 19|not found"),
        ("-i/needle⏎", "line 42 Needle and more|x  61/500 12%"), ("/(⏎", "line 42 Needle and more|"), ("/ab⌫⌫⌫", "line 42 Needle and more|x  61/500 12%"),
    ] {
        let now = keys(&mut d, typed);
        assert!(now.starts_with(wanted), "{typed}: {now}");
    }
    let row = &page(&d).unwrap().rows[0];
    assert_eq!(row.marked, 8..14);
}

#[test]
fn long_lines() {
    let mut d = open("less wide");
    let width = Page::width(80, 0, true);
    let rows = |d: &Desk| page(d).unwrap().rows.iter().map(|r| flat(&r.line)).collect::<Vec<_>>();
    assert_eq!(rows(&d)[0].len(), width);
    assert_eq!(rows(&d)[3..7], ["        b", "last", "~", "~"]);
    keys(&mut d, "-S");
    assert_eq!(rows(&d)[1..4], ["        b", "last", "~"]);
    assert_eq!(page(&d).unwrap().rows[0].cut, (false, true));
    keys(&mut d, "→");
    assert_eq!((page(&d).unwrap().rows[0].cut, &rows(&d)[0][..3]), ((true, true), "012"));
    keys(&mut d, "←-N");
    assert_eq!((page(&d).unwrap().numbers, page(&d).unwrap().rows[1].number), (3, 2));
}

#[test]
fn pipes_and_places_without_a_screen() {
    assert_eq!(seen(&open("seq 100 | less")), "1|the pipe  20");
    // What never ends is only read as far as somebody goes.
    let mut d = open("yes | less");
    assert!(keys(&mut d, "  ").starts_with("y|the pipe  60"));
    keys(&mut d, "q");
    assert_eq!(d.run("echo $?"), "0");
    let mut d = desk(80);
    assert_eq!(d.run("less x | head -n 2"), "line 1\nline 2");
    d.run("less x > y");
    assert_eq!(d.world.data("/home/y"), d.world.data("/home/x"));
    assert_eq!(d.run("less none"), "less: ~/none: not found");
    assert!(d.run("less").contains("less: which"));
    d.world.put("/home/b", Kind::File, &[1, 0, 2, 0, 255]);
    assert_eq!(d.run("less b"), "less: b isn't a text. hex shows its bytes");
    assert!(d.shell.exec("less x"));
    d.settle();
    assert!(String::from_utf8(d.shell.hear().out).unwrap().ends_with("line 500\n"));
}

/// A text that is still being written.
#[test]
fn one_that_goes_on() {
    let mut d = desk(80);
    d.shell.text("tail -n 3 -f x | less\n");
    (0..200).for_each(|_| d.turn());
    assert!(seen(&d).starts_with("line 498|the pipe  3"), "{}", seen(&d));
    let mut data = d.world.data("/home/x").into_bytes();
    data.extend(b"new one\n");
    d.world.put("/home/x", Kind::File, &data);
    (0..200).for_each(|_| {
        d.now += 20_000;
        d.turn();
    });
    assert_eq!(flat(&page(&d).unwrap().rows[3].line), "new one");
    d.shell.press_key(Key::Char('q'), false, false, false);
    d.settle();
    assert_eq!(seen(&d), "closed");
}

#[test]
fn buttons_wheel_and_small_screens() {
    let mut d = open("less x");
    d.push(Button::Ok);
    assert_eq!(seen(&d), "line 21|x  40");
    d.push(Button::Down);
    d.shell.wheel(3);
    d.settle();
    assert_eq!(seen(&d), "line 19|x  38");
    d.shell.wheel(-5);
    d.settle();
    assert_eq!(seen(&d), "line 24|x  43");
    d.push(Button::Back);
    assert_eq!(seen(&d), "closed");
    let mut d = desk(40);
    d.run("less x");
    let status: Vec<_> = page(&d).unwrap().status.iter().map(flat).collect();
    assert_eq!(status, ["x  19", "Space on  b back  / find  q end"]);
}

#[test]
fn man() {
    let mut d = open("man ls");
    assert!(seen(&d).starts_with("ls ["), "{}", seen(&d));
    keys(&mut d, "q");
    assert!(d.run("man nothing").contains("nothing"));
    assert!(d.run("man -k calendar").starts_with("cal "));
    assert_eq!(d.run("man -k qqq"), "man: nothing has to do with qqq. man lists all pages, help all commands");
    assert_eq!(d.run("man cal | head -n 1"), "cal [-s] [-y] [[month] year]");
}

/// Its pages are in commands.app, and so is what looks in them.
#[test]
fn the_manual() {
    let mut d = open("man disks");
    assert_eq!(seen(&d), "Disks  (Games)|man disks  3 (END)");
    keys(&mut d, "q");
    assert_eq!(d.run("man disks | cat"), "Disks  (Games)\n\nF9 and then Disks changes the disk.");
    assert_eq!(d.run("man USB disks | tail -n 1"), "They are in /usb.");
    // The only one that begins so.
    assert_eq!(d.run("man usb-d | tail -n 1"), "They are in /usb.");
    let all = d.run("man | cat");
    assert!(all.starts_with("Games\ndisks") && all.contains("\nusb-disks  sticks\n") && all.contains("man -k sound"), "{all}");
    let found = d.run("man -k disk");
    assert!(found.contains("mkdisk  ") && found.contains("\nman disks  change disks in a game") && found.contains("\nman usb-disks"), "{found}");
    assert!(d.run("man -k changes the disk").ends_with("man disks  change disks in a game"), "{}", d.last());
    assert!(d.run("man disks nothing like that").contains("has nothing called"));
    // A group of commands has no page, but help knows it, and a setting has neither.
    assert!(d.run("man files | cat").starts_with("ls  ") && d.run("man volume | cat").contains("volume"), "{}", d.last());
    // Without the file what the kernel knows is still there, and it says what is missing.
    d.world.commands = None;
    assert!(d.run("man ls | head -n 1").starts_with("ls ["));
    assert!(d.run("man files | cat").starts_with("ls  "));
    for line in ["man", "man disks"] {
        assert!(d.run(line).starts_with("man: commands.app is missing: update Flyback again"), "{line}: {}", d.last());
    }
    let found = d.run("man -k disk");
    assert!(found.contains("mkdisk  ") && found.contains("commands.app is missing"), "{found}");
}

#[test]
fn watching() {
    let mut d = desk(80);
    d.world.put("/home/n", Kind::File, b"1\n");
    let wait = |d: &mut Desk| (0..200).for_each(|_| {
        d.now += 20_000;
        d.turn();
    });
    d.shell.text("watch -n 1 'cat n; echo two' && echo over\n");
    wait(&mut d);
    let rows = |d: &Desk| page(d).unwrap().rows.iter().take(3).map(|r| flat(&r.line)).collect::<Vec<_>>();
    assert_eq!(rows(&d), ["1", "two", "~"]);
    assert!(flat(&page(&d).unwrap().status[0]).contains("every 1s: cat n; echo two"));
    d.world.put("/home/n", Kind::File, b"5\n");
    wait(&mut d);
    assert_eq!(rows(&d)[0], "5");
    d.shell.press_key(Key::Char('q'), false, false, false);
    d.settle();
    assert_eq!((seen(&d).as_str(), d.last().as_str()), ("closed", "over"));
    // Until something is new.
    d.shell.text("watch -g -n 1 cat n; echo new\n");
    wait(&mut d);
    d.world.put("/home/n", Kind::File, b"6\n");
    wait(&mut d);
    assert_eq!((seen(&d).as_str(), d.last().as_str()), ("closed", "new"));
    // Something that never ends can be left, too.
    d.shell.text("watch 'while true; do true; done'\n");
    (0..100).for_each(|_| d.turn());
    d.shell.press_key(Key::Char('q'), false, false, false);
    d.settle();
    assert_eq!(seen(&d), "closed");
    assert!(d.run("( exec > y; watch ls )").contains("only somebody in front of a screen"));
    assert!(d.run("( exec > y; less x ); wc -l y").contains("500"));
    assert!(d.run("watch ls | cat").contains("only somebody in front of a screen"));
    assert!(d.run("watch -n x ls").contains("isn't a number of seconds"));
    assert!(d.run("watch").contains("watch: which command?"));
}
