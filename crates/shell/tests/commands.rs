//! Every command, in a world that answers late.
mod common;
#[path = "common/pack.rs"]
mod pack;

use common::{Desk, Fake, flat};
use pack::zip;
use flyback_home::{Format, Choice, Disks, Growth, Kind, Make, Divide, Part, Paired, Setting, Stands, Where, World, places};
use flyback_shell::{Button, Seat};

fn desk() -> Desk {
    Desk::new(Fake::new(), "/", 80)
}

/// With a game that is frozen.
fn guest() -> Desk {
    let mut d = desk();
    d.run("run /games/c64/galaga.d64");
    d.world.freeze();
    d.settle();
    d
}

#[test]
fn folders() {
    let mut d = desk();
    assert_eq!(d.run("ls"), "games, home");
    assert_eq!(d.run("LS Games"), "c64, My Songs, list.txt (27)");
    assert_eq!(d.run("cd GAMES/my\" \"songs"), "");
    assert_eq!((d.shell.folder(), d.shell.transcript().folder.as_str()), ("/games/My Songs", "/games/My Songs"));
    assert_eq!(d.run("ls"), "empty");
    assert_eq!(d.run("pwd"), "/games/My Songs");
    d.run("cd");
    assert_eq!(d.shell.transcript().folder, "~");
    d.run("cd ../games/c64/..");
    assert_eq!(d.shell.folder(), "/games");
    assert_eq!(d.run("cd list.txt"), "cd: /games/list.txt: not a folder");
    assert_eq!(d.run("cd nowhere"), "cd: /games/nowhere: not found");
    assert_eq!(d.run("ls c64/*.crt"), "Hessian.crt (1.9k)");
    assert_eq!(d.run("ls *.x"), "ls: *.x: nothing fits in /games");
    assert_eq!(d.run("ls list.txt"), "list.txt (27)");
    assert!(d.run("ls -l").contains("list.txt      27  2026-12-27 22:00"));
    assert_eq!(d.run("ls -x"), "ls: there is no -x. Use: ls [-l] [-a] [-t] [-S] [-r] [-R] [-d] [folder ...]");
    assert_eq!(d.run("mkdir \"Neue Töne\""), "");
    assert!(d.world.has("/games/Neue Töne"));
    assert_eq!(d.run("mkdir c64"), "mkdir: /games/c64: exists already");
    d.world.room = 1 << 30;
    assert_eq!(d.run("df"), "1.0G free of 30G");
    (d.world.room, d.world.room_is_noted) = (1 << 30, true);
    assert_eq!(d.run("df"), "about 1.0G free of 30G");
}

#[test]
fn texts() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("cat notes.txt"), "one\ntwo words\nthree\nfour\nfünf");
    assert_eq!(d.run("cat \"ein brief.txt\""), "Schöne Grüße");
    assert_eq!(d.run("cat /games/list.txt"), "galaga 3\ngiana 1\nHESSIAN 2");
    assert_eq!(d.run("head -n 2 notes.txt"), "one\ntwo words");
    assert_eq!(d.run("tail -2 notes.txt"), "four\nfünf");
    assert_eq!(d.run("from 4 notes.txt"), "four\nfünf");
    assert_eq!(d.run("cat notes.txt | from 2 | head -n 1"), "two words");
    assert_eq!(d.run("grep t notes.txt"), "two words\nthree");
    assert_eq!((d.run("grep T notes.txt"), d.run("grep -i T notes.txt"), d.run("grep -iF TW notes.txt")), ("nothing found".into(), "two words\nthree".into(), "two words".into()));
    assert_eq!(d.run("grep -v t notes.txt"), "one\nfour\nfünf");
    assert_eq!(d.run("grep xyz notes.txt"), "nothing found");
    assert_eq!(d.run("sort notes.txt"), "four\nfünf\none\nthree\ntwo words");
    assert_eq!(d.run("cat notes.txt | sort -r | tail -n 1"), "four");
    assert_eq!(d.run("wc notes.txt"), "5 lines  6 words  30 bytes");
    assert_eq!(d.run("echo hello  'a | b'"), "hello a | b");
    assert_eq!(d.run("cat ."), "cat: ~: is a folder");
    assert_eq!(d.run("cat"), "cat: which file? Use: cat [-n] file ...");
    // Numbers for whoever goes on with them, the last line only with its end.
    assert_eq!(d.run("wc notes.txt \"Ein Brief.txt\" | tail -n 1"), " 5  8 46 total");
    assert_eq!(d.run("notes.txt"), "one\ntwo words\nthree\nfour\nfünf");
}

#[test]
fn bytes() {
    let mut d = guest();
    d.columns = 40;
    d.run("clear");
    assert_eq!(d.run("hex /c64/memory | from $0400 | head -n 2"), "0400 13 03 0f 12 05 20 34 32 SCORE 42\n0408 00 00 00 00 00 00 00 00 ........");
    d.columns = 80;
    // When a state was saved.
    let states = d.run("ls -l /c64/states");
    assert!(states.starts_with("1  5  2026-") && states.contains(':'), "{states}");
    assert_eq!(d.run("hex ~/notes.txt | head -n 1"), "0000  6f 6e 65 0a 74 77 6f 20  77 6f 72 64 73 0a 74 68  one.two words.th");
    assert_eq!(d.run("echo AB | hex"), format!("0000  41 42 0a {}AB.", " ".repeat(5 * 3 + 1 + 8 * 3 + 1)));
    // It went straight to the address.
    d.world.asked = 0;
    d.run("hex /c64/memory | from $f000 | head -n 1");
    assert!(d.world.asked < 40, "{}", d.world.asked);
    assert_eq!(d.run("cat /c64/memory"), "This isn't a text.\n<Show its bytes>");
    d.shell.button(Button::Up, true);
    d.shell.button(Button::Ok, true);
    d.shell.button(Button::Ok, false);
    d.settle();
    // Its last 2000 lines.
    assert!(d.last().starts_with("8300  00 00") && d.last().lines().last().is_some_and(|l| l.starts_with("fff0")));
}

#[test]
fn into_files() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("echo eins > \"Neu ä.txt\"");
    d.run("echo zwei >> 'neu ä.txt'");
    assert_eq!(d.world.data("/home/Neu ä.txt"), "eins\nzwei\n");
    d.run("ls /games/c64 | grep .crt > liste");
    assert_eq!(d.world.data("/home/liste"), "Hessian.crt\n");
    // Bytes stay as they are.
    d.run("cat /games/c64/krakout.d64 > copy");
    assert_eq!(d.world.data("/home/copy").len(), 2011);
    d.run("cat nothing > new");
    assert!(!d.world.has("/home/new"));
    assert_eq!(d.run("cat notes.txt nothing > new; echo $?"), "cat: ~/nothing: not found\n1");
    assert_eq!(d.world.data("/home/new"), d.world.data("/home/notes.txt"));
    d.run("grep xyz notes.txt > empty");
    assert_eq!(d.world.data("/home/empty"), "");
    assert_eq!(d.run("sort notes.txt > NOTES.txt"), "sort: ~/notes.txt: is being read by the same line");
    assert_eq!(d.run("cat notes.txt >> notes.txt"), "cat: ~/notes.txt: is being read by the same line");
    two_write(&mut d);
    assert_eq!(d.run("echo a > saves"), "echo: ~/saves: is a folder");
    assert_eq!(d.run("echo a > x/y"), "echo: ~/x/y: not found");
    d.world.put("/home/long", Kind::File, "0123456789abcde\n".repeat(5000).as_bytes());
    d.run("cat long | grep a > long2");
    assert_eq!(d.world.data("/home/long2"), d.world.data("/home/long"));
}

#[test]
fn copies() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("cp notes.txt saves"), "1 file");
    assert_eq!(d.run("cp notes.txt \"ein brief.txt\" saves/"), "~/saves/notes.txt is there already. Replace it?\n<Replace> <Keep> <All>");
    assert_eq!(d.focus().as_deref(), Some("Replace"));
    d.shell.text("k");
    d.settle();
    assert_eq!(d.last(), "~/saves/notes.txt is there already. Replace it?\nKeep\n1 file");
    assert_eq!(d.run("cp -r /games ~/all"), "6 files");
    assert_eq!(d.world.data("/home/all/c64/Überfall.d64").len(), 2013);
    assert!(d.world.has("/home/all/my songs"));
    assert_eq!(d.run("cp all all/x"), "cp: ~/all: can't go into itself");
    assert_eq!(d.run("cp notes.txt ."), "cp: ~/notes.txt: is the same file");
    assert_eq!(d.run("cp notes.txt new/"), "cp: ~/new: not found");
    assert_eq!(d.run("cp *.txt nowhere"), "cp: ~/nowhere: not found");
    assert_eq!(d.run("cp notes.txt"), "cp: where to? Use: cp [-r] [-f | -i | -n | -u] from ... to");
    assert_eq!(d.run("ls /games/c64 | grep -i g | cp saves"), "2 files");
    assert!(d.world.has("/home/saves/galaga.d64"));
    d.world.put("/home/empty", Kind::File, b"");
    assert_eq!(d.run("cp empty empty2"), "1 file");
    assert_eq!(d.world.data("/home/empty2"), "");
}

/// What is there already, as `cp` and `mv` were told, and `rm -i`.
#[test]
fn only_if_it_may() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/new", Kind::File, b"new");
    d.world.put("/home/there", Kind::File, b"there");
    assert_eq!(d.run("cp -n new there; cat there"), "0 files\nthere");
    assert_eq!(d.run("cp -i new there"), "~/there is there already. Replace it?\n<Replace> <Keep>");
    d.shell.text("k");
    d.settle();
    assert_eq!(d.world.data("/home/there"), "there");
    // The original stays with it.
    d.run("mv -n new there");
    assert!(d.world.has("/home/new"));
    assert_eq!(d.run("rm -i new there"), "Remove new?\n<Remove> <Keep>");
    d.shell.text("k");
    d.settle();
    assert_eq!(d.last(), "Remove new?\nKeep\nRemove there?\n<Remove> <Keep>");
    d.shell.text("r");
    d.settle();
    assert!(d.world.has("/home/new") && !d.world.has("/home/there"));
    // Also a script asks who sits there.
    d.world.put("/home/s.sh", Kind::File, b"rm -i new\necho behind");
    d.run("./s.sh");
    d.shell.text("r");
    d.settle();
    assert!(!d.world.has("/home/new") && d.last().ends_with("behind"), "{}", d.last());
}

/// Folders below each other, and what they need.
#[test]
fn all_below() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.run("mkdir -p a/b; echo x > a/one; echo xyz > a/b/two");
    assert_eq!(d.run("ls -R a"), "a:\nb, one (2)\n\na/b:\ntwo (4)");
    assert_eq!(d.run("echo $(ls a/b/*)"), "a/b/two");
    assert_eq!(d.run("ls a/b/*"), "two (4)");
    assert_eq!(d.run("du -a a"), "     2  a/one\n     4  a/b/two\n     4  a/b\n     6  a");
    assert_eq!(d.run("du -ac -d 1 a a/one"), "     2  a/one\n     4  a/b\n     6  a\n     2  a/one\n     8  total");
    assert_eq!(d.run("du -d x a"), "du: -d x isn't a number");
}

#[test]
fn faults_of_the_card() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/big", Kind::File, &[b'x'; 100_000]);
    d.world.room = 50_000;
    assert_eq!(d.run("cp big big2"), "cp: ~/big2: the card is full");
    assert!(!d.world.has("/home/big2"), "half a file stayed");
    assert_eq!(d.run("cat big > big3"), "cat: ~/big3: the card is full");
    assert!(!d.world.has("/home/big3"));
    d.world.room = 1 << 30;
    d.world.broken = Some("/games/c64/krakout.d64".into());
    let said = d.run("cp /games/c64 saves");
    assert_eq!(said, "3 files done, then:\ncp: /games/c64/Krakout.d64: the card can't be read");
    assert!(d.world.has("/home/saves/c64/hessian.crt") && !d.world.has("/home/saves/c64/krakout.d64"));
    // Nothing is lost.
    d.run("run /games/c64/galaga.d64");
    d.world.broken = Some("/home/big".into());
    d.run("mv big /c64/disk");
    assert!(d.world.has("/home/big"));
}

/// Whenever the power goes, the old file or the new one is there as a whole.
#[test]
fn never_half_a_file() {
    let (old, new) = ("old\n".repeat(20_000), "new!\n".repeat(20_000));
    for line in ["cp -f new file", "cat new > file", "cat new | head -n 99999 > FILE", "mv -f new file", "{ cat new; } > file"] {
        let mut d = Desk::new(Fake::new(), "/home", 80);
        d.world.put("/home/file", Kind::File, old.as_bytes());
        d.world.put("/home/new", Kind::File, new.as_bytes());
        // Left from the last time the power went.
        d.world.put("/home/file.new~", Kind::File, b"half");
        let wanted = d.world.data("/home/new");
        d.shell.text(line);
        d.shell.text("\n");
        d.turn();
        while d.shell.is_busy() {
            d.turn();
            let now = d.world.data("/home/file");
            assert!(now == old || now == wanted, "{line}: {} bytes", now.len());
        }
        assert!(d.world.data("/home/file") == wanted, "{line}: {}", d.last());
        assert!(line.starts_with("mv") || !d.world.has("/home/file.new~"), "{line}");
    }
}

#[test]
fn many_last_lines() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("seq 5000 | tail -n 1000 | wc -l"), "1000");
    assert_eq!(d.run("seq 5000 | tail -n 1000 | tail -n 1"), "5000");
}

#[test]
fn a_fault_keeps_the_old_one() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let old = d.world.data("/home/notes.txt");
    d.world.put("/home/big", Kind::File, &[b'x'; 100_000]);
    d.world.room = 50_000;
    assert_eq!(d.run("cp -f big notes.txt"), "cp: ~/notes.txt: the card is full");
    d.world.room = 50_000;
    assert_eq!(d.run("cat big > notes.txt"), "cat: ~/notes.txt: the card is full");
    d.world.room = 1 << 30;
    d.run("cat nothing nobody > notes.txt");
    d.shell.text("cat big big big > notes.txt\n");
    (0..30).for_each(|_| d.turn());
    d.shell.key(0xE0, true);
    d.shell.key(6, true);
    d.shell.key(6, false);
    d.shell.key(0xE0, false);
    d.settle();
    assert_eq!(d.world.data("/home/notes.txt"), old);
    assert!(!d.world.has("/home/notes.txt.new~"));
    // A file inside a file, both in the same line; a fault in there leaves the outer one alone.
    d.run("{ cat big; echo in > notes.txt; cat nothing; echo out; } > notes.txt 2>&1");
    let now = d.world.data("/home/notes.txt");
    assert!(now.len() > 100_000 && now.ends_with("~/nothing: not found\nout\n"), "{}", &now[now.len() - 60..]);
    assert!(!d.world.nodes.keys().any(|p| p.ends_with('~')));
}

#[test]
fn remarks_of_a_folder() {
    let mut d = desk();
    d.world.remarks = vec!["pc.app is no app".into()];
    let list = d.run("ls /games");
    assert!(list.starts_with("c64, ") && list.ends_with("pc.app is no app"), "{list}");
    assert!(d.run("ls -l /games").ends_with("pc.app is no app"));
    // Only there, and never for a script.
    for line in ["ls /", "ls -d /games", "ls /games | cat", "echo $(ls /games)"] {
        assert!(!d.run(line).contains("no app"), "{line}");
    }
}

#[test]
fn moves() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("mv notes.txt Notizen.txt"), "");
    assert_eq!(d.world.nodes["/home/notizen.txt"].name, "Notizen.txt");
    d.run("mv notizen.txt NOTIZEN.txt");
    assert_eq!(d.world.nodes["/home/notizen.txt"].name, "NOTIZEN.txt");
    d.run("mv *.txt saves");
    assert!(d.world.has("/home/saves/notizen.txt") && d.world.has("/home/saves/ein brief.txt"));
    d.run("mv saves /games");
    assert!(d.world.has("/games/saves/notizen.txt") && !d.world.has("/home/saves"));
    assert_eq!(d.run("mv /games /games/c64"), "mv: /games: can't go into itself");
    d.run("echo a > a");
    d.run("echo b > b");
    d.run("mv a b");
    assert_eq!(d.focus().as_deref(), Some("Replace"));
    d.press(0x28);
    assert_eq!(d.world.data("/home/b"), "a\n");
    assert!(!d.world.has("/home/a"));
    // From a disk of the guest it is copied and removed.
    d.run("run /games/c64/galaga.d64");
    d.world.freeze();
    d.run("mv /c64/disk/scores.seq .");
    assert!(d.world.has("/home/scores.seq") && !d.world.has("/c64/disk/scores.seq"));
}

#[test]
fn grows() {
    let mut d = desk();
    assert_eq!(d.run("grow"), "grow: the partition has the whole card already");
    d.world.growth = Some(Growth { now: 63 << 20, then: 59 << 30, fixed: 32 << 20, last: None });
    d.world.room = (30 << 30) - 6_000_000;
    let question = d.run("grow");
    assert!(question.starts_with("The files have 63M now, and would have 59G. They are copied") && question.contains("about 30 seconds.") && question.ends_with("\n<Not now> <Restart and do it>"), "{question}");
    // Whoever only presses OK hasn't read it.
    d.push(Button::Ok);
    assert!(!d.world.grows);
    d.world.growth.as_mut().unwrap().last = Some("the card gives back something else than was written".into());
    d.world.room = 0;
    let question = d.run("grow");
    assert!(question.starts_with("Last time it came to nothing: the card gives back something else than was written. The files") && question.contains(" minutes."), "{question}");
    d.push(Button::Right);
    d.push(Button::Ok);
    assert!(d.world.grows && d.last().ends_with("It restarts"), "{}", d.last());
}

#[test]
fn removes() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    assert_eq!(d.run("rm galaga.d64"), "Remove Galaga.d64?\n<Remove> <Keep>");
    d.push(Button::Right);
    d.push(Button::Ok);
    assert!(d.world.has("/games/c64/galaga.d64"));
    d.run("rm galaga.d64");
    d.push(Button::Back);
    assert_eq!(d.last(), "Remove Galaga.d64?\nstopped");
    d.run("rm galaga.d64");
    d.push(Button::Ok);
    assert_eq!(d.last(), "Remove Galaga.d64?\nRemove\n1 removed");
    assert!(!d.world.has("/games/c64/galaga.d64"));
    assert_eq!(d.run("rm /games/c64"), "rm: /games/c64: is a folder. rm -r removes it and all in it");
    assert_eq!(d.run("rm *.d64"), "Remove these 3 files?\n<Remove> <Keep>");
    // Another line means no.
    assert_eq!(d.run("echo no"), "no");
    assert_eq!(d.run("rm -rf ."), "5 removed");
    assert_eq!(d.shell.folder(), "/games");
    assert_eq!(d.run("rm -r /"), "rm: /: can't be changed");
    assert_eq!(d.run("rm nothing"), "rm: /games/nothing: not found");
    assert_eq!(d.run("rm -f nothing"), "");
}

#[test]
fn games_are_found_from_anywhere() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    assert_eq!(d.run("run nothing"), "run: no game, app, song or picture begins with nothing");
    assert_eq!(d.run("run g"), "run: g: 2 names start like this");
    assert_eq!(d.run("run galaga"), "(Galaga)");
    // An app without a file, also if there is a folder of its name.
    let mut d = desk();
    d.world.put("/apps", Kind::Folder, b"");
    d.world.put("/apps/ringlet", Kind::Game, b"");
    d.world.put("/ringlet", Kind::Folder, b"");
    assert_eq!(d.run("run home"), "run: ~: isn't a game, a song, a picture or a state");
    assert_eq!(d.run("run ringlet"), "(ringlet)");
}

/// Title, whether it isn't the one in front any more, and what is said below it.
fn cards(d: &Desk) -> Vec<(String, bool, String)> {
    let parts = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts);
    parts.filter_map(|p| if let Part::Guest { title, stands, lines } = p { Some((title.clone(), *stands != Stands::Here, lines.iter().map(flat).collect::<Vec<_>>().join(" / "))) } else { None }).collect()
}

#[test]
fn cards_of_games_that_somebody_else_starts() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    let card = |title: &str, still, words: &str| (title.to_string(), still, words.to_string());
    d.run("run galaga");
    // Over SSH: for a while nobody is in front, and that is no end.
    for (game, before) in [("Krakout", "Galaga"), ("Hessian", "Krakout")] {
        d.world.loading = true;
        d.settle();
        let file = if game == "Hessian" { "Hessian.crt" } else { "Krakout.d64" };
        while d.world.start(&format!("/games/c64/{file}")).is_pending() {}
        d.world.loading = false;
        d.settle();
        assert!(cards(&d).contains(&card(before, true, "")) || before == "Krakout", "{:?}", cards(&d));
    }
    d.world.freeze();
    d.settle();
    assert_eq!(cards(&d)[0], card("Galaga", true, ""));
    assert_eq!(cards(&d).last(), Some(&card("Hessian", false, "")));
    // There, and not from the beginning.
    let id = d.world.opened().iter().find(|o| o.title == "Galaga").unwrap().id;
    d.press(0x52);
    while d.focus().as_deref() != Some("Galaga") {
        d.press(0x52);
    }
    d.press(0x28);
    d.settle();
    assert_eq!(d.world.guest().map(|g| (g.id, g.frozen)), Some((id, false)));
    // One that ends behind the one in front, and the one in front.
    d.world.freeze();
    d.settle();
    d.world.bring_now("Hessian");
    d.settle();
    d.world.close(id).unwrap();
    d.world.freeze();
    d.settle();
    assert_eq!(cards(&d)[0], card("Galaga", true, ""));
    d.run("stop");
    assert!(cards(&d).iter().all(|c| c.1), "{:?}", cards(&d));
}

/// Super+Tab goes round all that is open, and one line for each program is enough.
#[test]
fn going_round_leaves_one_line_each() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    let names = |d: &Desk| cards(d).into_iter().map(|c| c.0).collect::<Vec<_>>();
    d.world.put("/home/notes.txt", Kind::File, b"one\n");
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    d.run("run krakout");
    d.world.freeze();
    d.settle();
    // As the first command left it, and below what was typed after it.
    assert_eq!(names(&d), ["Galaga", "Krakout"]);
    d.shell.text("less ~/notes.txt\n");
    d.settle();
    let program = d.shell.programs()[0];
    for round in 0..5 {
        for game in ["Galaga", "Krakout"] {
            if d.world.guest().is_some_and(|g| g.title == game) { d.world.guest.as_mut().unwrap().frozen = false } else { d.world.bring_now(game) }
            d.settle();
            assert_eq!(cards(&d).iter().filter(|c| !c.1).map(|c| &c.0[..]).collect::<Vec<_>>(), [game], "{round}");
        }
        d.world.freeze();
        d.settle();
        for to in [Seat::Program(program), Seat::Prompt] {
            d.shell.go_to(to);
            d.settle();
        }
        let all = names(&d);
        assert!(all.iter().filter(|n| *n == "Galaga").count() <= 2 && all.iter().filter(|n| *n == "Krakout").count() == 1, "{round}: {all:?}");
    }
    // Enter still leads to the one in the line, and what is written between stays where it is.
    let before = names(&d);
    d.run("echo between");
    d.world.bring_now("Galaga");
    d.settle();
    assert_eq!(names(&d), [&before[..], &["Galaga".to_string()]].concat());
    d.world.freeze();
    d.settle();
    assert_eq!(d.focus().as_deref(), Some("Galaga"));
}

#[test]
fn songs_and_pictures_are_found_from_anywhere() {
    let mut d = desk();
    for (path, kind) in [("/apps", Kind::Folder), ("/apps/ringlet", Kind::Game), ("/music", Kind::Folder), ("/music/Amber Waltz.xm", Kind::Game), ("/music/old", Kind::Folder), ("/music/old/bells.mod", Kind::Game), ("/music/notes.txt", Kind::File), ("/pictures", Kind::Folder), ("/pictures/lake.jpg", Kind::Game)] {
        d.world.put(path, kind, b"");
    }
    for (typed, line) in [("ringl", "ringlet "), ("run ring", "run ringlet "), ("run amb", "run \"Amber Waltz.xm\" "), ("run la", "run lake.jpg "), ("run not", "run not"), ("ls lak", "ls lak")] {
        d.shell.text(typed);
        d.press(0x2b);
        d.settle();
        assert_eq!(d.shell.transcript().typing, line, "{typed}");
        d.press(0x29);
        d.settle();
    }
    assert_eq!(d.run("run lake"), "(lake)");
    d.world.freeze();
    // Deeper ones, too, and a whole name counts more than the start of others.
    assert_eq!(d.run("run bells"), "(bells)");
    d.world.freeze();
    d.world.put("/music/Galaga theme.xm", Kind::Game, b"");
    assert_eq!(d.run("run galaga"), "(Galaga)");
    d.world.freeze();
    assert!(d.run("open").contains("Galaga (C64, in front)"), "{}", d.last());
    assert!(d.run("help apps").contains("/music"));
}

#[test]
fn the_disks_of_a_game_are_one() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    let run = |d: &mut Desk, name: &str| {
        let said = d.run(&format!("run {name}"));
        d.world.freeze();
        d.world.started.pop().unwrap_or(said)
    };
    // The second one is found first.
    for name in ["c64/Quiet Orbit (Disk 2 of 2).d64", "c64/Quiet Orbit (Disk 1 of 2).d64", "c64/Quiet Orbit II s1.d64", "c64/Quiet Orbit II s2.d64"] {
        d.world.put(&format!("/games/{name}"), Kind::Game, b"x");
    }
    assert_eq!(run(&mut d, "quiet orbit"), "/games/c64/Quiet Orbit (Disk 1 of 2).d64");
    assert_eq!(run(&mut d, "quiet orbit ii"), "/games/c64/Quiet Orbit II s1.d64");
    // Whoever names one gets that one.
    assert_eq!(run(&mut d, "'quiet orbit (disk 2'"), "/games/c64/Quiet Orbit (Disk 2 of 2).d64");
    // Two games.
    assert_eq!(run(&mut d, "quiet"), "run: quiet: 2 names start like this");
    // The same in another folder is another one, and so is a file of another kind. Its first disk doesn't have to be there.
    d.world.put("/games/c64/more", Kind::Folder, b"");
    d.world.put("/games/c64/more/Far (Disk 3).d64", Kind::Game, b"x");
    d.world.put("/games/c64/more/Far (Disk 2).zip", Kind::Game, b"x");
    assert_eq!(run(&mut d, "fa"), "run: fa: 2 names start like this");
    d.world.put("/games/c64/more/Far (Disk 5).d64", Kind::Game, b"x");
    assert_eq!(run(&mut d, "fa"), "run: fa: 2 names start like this");
    d.run("rm -f '/games/c64/more/Far (Disk 2).zip'");
    assert_eq!(run(&mut d, "fa"), "/games/c64/more/Far (Disk 3).d64");
}

#[test]
fn ls_l_is_sorted_by_what_it_shows() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    d.run("mkdir /s; cd /s");
    // 1.9 KB and 2 KB both begin with a small digit, 900 with a large one.
    for (name, size) in [("b.txt", 1900), ("a.txt", 900), ("C.txt", 150_000), ("d.txt", 2100)] {
        d.world.put(&format!("/s/{name}"), Kind::File, &vec![b'x'; size]);
    }
    // Through a file, where each has a line of its own.
    let run = |d: &mut Desk, line: &str| {
        d.run(&format!("{line} > /out"));
        d.run("cat /out")
    };
    let names = |text: String| text.lines().map(|l| l.split(' ').next().unwrap().to_string()).collect::<Vec<_>>().join(" ");
    for (command, want) in [("sort -k size", "a.txt b.txt d.txt C.txt"), ("sort -r -k size", "C.txt d.txt b.txt a.txt"), ("grep txt | sort -k size", "a.txt b.txt d.txt C.txt"), ("sort -k size | head -n 2", "a.txt b.txt")] {
        assert_eq!((names(run(&mut d, &format!("ls | {command}"))), names(run(&mut d, &format!("ls -l | {command}")))), (want.into(), want.into()), "{command}");
    }
    assert_eq!(names(d.run("ls -l | sort -k time")), names(run(&mut d, "ls | sort -k time")));
    // Text as ever for all others: capitals first, and the same letters.
    assert_eq!(names(d.run("ls -l | sort")), "C.txt a.txt b.txt d.txt");
    let shown = d.run("ls -l").replace("txt   900", "txt  900");
    assert_eq!(d.run("ls -l | cat"), shown);
    d.run("ls -l > /list");
    assert_eq!((d.run("cat /list"), d.run("ls -l | grep b.txt")), (shown.clone(), shown.lines().find(|l| l.starts_with("b.txt")).unwrap().to_string()));
}

#[test]
fn games() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    assert_eq!(d.run("go"), "go: nothing is frozen");
    assert_eq!(d.run("stop"), "stop: nothing is running");
    assert_eq!(d.run("run g"), "run: g: 2 names start like this");
    assert_eq!(d.run("run ../list.txt"), "run: /games/list.txt: isn't a game, a song, a picture or a state");
    assert_eq!(d.run("run gia"), "(Giana Sisters)");
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    assert_eq!(d.last(), "(Giana Sisters)");
    assert_eq!(d.focus().as_deref(), Some("Giana Sisters"));
    d.press(0x28);
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    d.run("go");
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    // It came down to the end, and what was above says so.
    let guests: Vec<Stands> = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Guest { stands, .. } = p { Some(*stands) } else { None }).collect();
    assert_eq!(guests, [Stands::Open, Stands::Here]);
    d.run("ls | grep -i kra | run");
    assert_eq!(d.last(), "(Krakout)");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("stop"), "Krakout ended. Its state is kept.");
    let t = d.shell.transcript();
    let ended: Vec<_> = t.blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Guest { title, stands, .. } = p { Some((title.as_str(), *stands)) } else { None }).collect();
    assert_eq!(ended.last(), Some(&("Krakout", Stands::Ended)));
    assert!(ended.iter().all(|g| g.1 != Stands::Here), "{ended:?}");
}

#[test]
fn values() {
    let mut d = guest();
    assert_eq!(d.run("ls /c64/video"), "border (14)");
    assert_eq!(d.run("/c64/video/border = 2"), "");
    assert_eq!(d.run("/c64/video/border"), "2");
    d.run("cd /c64/video");
    d.run("Border = $0f");
    assert_eq!(d.world.data("/c64/video/border"), "$0f");
    d.run("echo 7 > border");
    assert_eq!(d.world.data("/c64/video/border"), "7");
    assert_eq!(d.run("~/notes.txt = 2"), "~/notes.txt: isn't a value. echo text > file writes a file");
    assert_eq!(d.run("nothing = 2"), "/c64/video/nothing: not found");
    assert_eq!(d.run("volume"), "volume 0--65--100");
    assert_eq!(d.run("volume = 30"), "");
    assert_eq!(d.run("set Volume"), "volume 0--30--100");
    for line in ["volume 40", "set volume 41", "set volume = 42", "volume=44", "VOLUME = 43"] {
        assert_eq!(d.run(line), "", "{line}");
    }
    assert_eq!(d.world.values["volume"].value, 43);
    assert_eq!(d.run("volume 101"), "volume: goes from 0 to 100");
    assert_eq!(d.run("volume loud"), "volume: goes from 0 to 100");
    d.run("scanlines off");
    assert_eq!(d.world.values["scanlines"].value, 0);
    assert_eq!(d.run("set | grep bright"), "brightness 0--10--20");
    assert_eq!(d.run("set | wc"), "3 lines  6 words  36 bytes");
    assert_eq!(d.run("set nothing"), "set: nothing: no such setting. set shows them all");
}

/// One of several that isn't there is told, and the rest is done.
#[test]
fn some_are_missing() {
    for (line, said) in [
        ("cat fruit none a.txt; echo $?", "cat: ~/none: not found\napple\na\n1"),
        ("cat none nobody; echo $?", "cat: ~/none: not found\ncat: ~/nobody: not found\n1"),
        ("cat fruit texts; echo $?", "cat: ~/texts: is a folder\napple\n1"),
        ("ls -d fruit none; echo $?", "ls: ~/none: not found\nfruit (6)\n2"),
        ("grep apple fruit none; echo $?", "grep: ~/none: not found\nfruit:apple\n2"),
        ("grep x fruit none; echo $?", "grep: ~/none: not found\n2"),
        ("grep -q apple fruit none; echo $?", "grep: ~/none: not found\n0"),
        ("awk '{ print $1 }' none fruit; echo $?", "awk: ~/none: not found\napple\n2"),
        ("mkdir texts new; echo $?; ls -d new", "mkdir: ~/texts: exists already\n1\nnew"),
        ("touch none/x new; echo $?; ls -d new", "touch: ~/none/x: not found\n1\nnew (0)"),
        ("rmdir texts none new; echo $?", "rmdir: ~/none: not found\nrmdir: ~/new: not found\n1"),
        ("rm -f fruit none; echo $?; ls -d fruit", "1 removed\n0\nls: ~/fruit: not found"),
        ("rm -f fruit texts; echo $?", "rm: ~/texts: is a folder. rm -r removes it and all in it\n1 removed\n1"),
        ("cp fruit none texts; echo $?; cat texts/fruit", "cp: ~/none: not found\n1 file\n1\napple"),
        // The one that is left doesn't become the target.
        ("mv fruit none new; echo $?; cat fruit", "mv: ~/none: not found\nmv: ~/new: not found\n1\napple"),
        ("cp fruit a.txt texts; cp -f texts texts; echo $?", "2 files\ncp: ~/texts: can't go into itself\n1"),
        ("ls none 2>/dev/null | wc -l; cat none | wc -l", "0\ncat: ~/none: not found\n0"),
        ("ls -Q | wc -l", "ls: there is no -Q. Use: ls [-l] [-a] [-t] [-S] [-r] [-R] [-d] [folder ...]\n0"),
        ("for f in none fruit; do cat $f; done; echo $?", "cat: ~/none: not found\napple\n0"),
        ("if cat none; then echo a; else echo b; fi", "cat: ~/none: not found\nb"),
    ] {
        let mut w = Fake::new();
        w.put("/home/fruit", Kind::File, b"apple\n");
        w.put("/home/a.txt", Kind::File, b"a\n");
        w.put("/home/texts", Kind::Folder, b"");
        assert_eq!(Desk::new(w, "/home", 80).run(line), said, "{line}");
    }
}

#[test]
fn entries_stay_entries() {
    let mut d = Desk::new(Fake::new(), "/games", 80);
    assert_eq!(d.run("ls c64 | grep -i gal"), "Galaga.d64 (1.9k)");
    assert_eq!(d.run("ls c64 | sort -r | head -n 2"), "Überfall.d64 (1.9k), Krakout.d64 (1.9k)");
    assert_eq!(d.run("ls c64 | sort -k size | tail -n 1"), "Giana Sisters.d64 (1.9k)");
    assert_eq!(d.run("ls c64 | from 5"), "Überfall.d64 (1.9k)");
    assert_eq!(d.run("ls c64 | wc"), "5 entries  9.8k");
    assert_eq!(d.run("ls -d /games/c64 | rm"), "rm: /games/c64: is a folder. rm -r removes it and all in it");
    assert_eq!(d.run("cd c64; ls -d . ../c64 | rm"), "rm: /games/c64: is a folder. rm -r removes it and all in it\nrm: /games/c64: is a folder. rm -r removes it and all in it");
    assert_eq!(d.run("echo a | rm"), "rm: takes files out of a pipe, not text");
}

#[test]
fn through_all_folders() {
    let mut d = Desk::new(Fake::new(), "/games", 80);
    assert_eq!(d.run("find -name *.txt"), "list.txt (27)");
    assert_eq!(d.run("find ~ -type d"), "~, ~/saves");
    assert_eq!(d.run("find . -maxdepth 1 -type f"), "./list.txt (27)");
    assert_eq!(d.run("echo $(find /games/c64 -name 'g*')"), "/games/c64/Galaga.d64 /games/c64/Giana Sisters.d64");
    assert_eq!(d.run("find / -name '*.crt' | wc -l"), "1");
    // They are still the files themselves, wherever they are.
    d.run("find / -name \"*.d64\" | grep Gal | cp ~");
    assert!(d.world.has("/home/galaga.d64"));
    d.run("find -name hess* | run");
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Hessian");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("find none"), "find: /games/none: not found");
    assert!(d.run("find -perm 3").starts_with("find: there is no -perm. Use: find"));
    assert!(d.run("find -name").starts_with("find: -name what?"));

    let mut d = Desk::new(Fake::new(), "/games", 80);
    d.world.put("/games/c64/deep", Kind::Folder, b"");
    d.world.put("/games/c64/deep/x", Kind::File, &[0; 5000]);
    assert_eq!(d.run("du"), "  4.8k  ./c64/deep\n   14k  ./c64\n     0  ./My Songs\n   14k  .");
    assert_eq!(d.run("du -sk c64 list.txt | sort -n"), "     1  list.txt\n    15  c64");
}

#[test]
fn parts_of_lines() {
    for (line, said) in [
        ("printf 'a:b:c\\nd\\n1:2\\n' | cut -d: -f2-", "b:c\nd\n2"),
        ("printf 'a:b:c\\nd\\n1:2\\n' | cut -d : -f 1,3 -s", "a:c\n1"),
        ("echo Grüße | cut -c 3-4,1", "Güß"),
        ("cut -c1-3 notes.txt | head -n 2", "one\ntwo"),
        ("echo a | cut", "cut: which parts? Use: cut -f 1,3-5 [-d :] [-s] | -c 1-9 [file ...]"),
        ("echo a | cut -c 0", "cut: 0 isn't like 1,3-5"),
        ("printf 'a\\na\\nb\\na\\n' | uniq", "a\nb\na"),
        ("printf 'a\\na\\nb\\nA\\n' | sort | uniq -ci", "   3 A\n   1 b"),
        ("printf 'a\\na\\nb\\n' | uniq -d; printf 'a\\na\\nb\\n' | uniq -u", "a\nb"),
        ("echo Grüße aus Köln | tr a-zäöü A-ZÄÖÜ", "GRÜßE AUS KÖLN"),
        ("echo Über | tr [:upper:] [:lower:]", "über"),
        ("cat notes.txt | tr '\\n' ' '", "one two words three four fünf"),
        ("echo a1b22 | tr -cd 0-9", "122"),
        ("echo aabbcc | tr -s ab; echo 'a   b' | tr -s ' '; echo hello | tr -s a-y b-z", "abcc\na b\nifmp"),
        ("echo a-b | tr - _", "a_b"),
        ("echo a | tr", "tr: which letters? Use: tr [-c] [-d] [-s] letters [letters]"),
        ("cat notes.txt | { read a; tr a-z A-Z; } | head -n 1", "TWO WORDS"),
    ] {
        assert_eq!(desk_at_home().run(line), said, "{line}");
    }
}

fn desk_at_home() -> Desk {
    Desk::new(Fake::new(), "/home", 80)
}

#[test]
fn into_files_on_the_way() {
    let mut d = desk_at_home();
    let old = d.world.data("/home/notes.txt");
    assert_eq!(d.run("ls /games/c64 | grep -i gal | tee a notes.txt"), "Galaga.d64 (1.9k)");
    assert_eq!((d.world.data("/home/a"), d.world.data("/home/notes.txt")), ("Galaga.d64\n".into(), "Galaga.d64\n".into()));
    assert_eq!(d.run("printf x | tee -a a | wc -c; cat a"), "1\nGalaga.d64\nx");
    d.world.put("/home/notes.txt", Kind::File, old.as_bytes());
    assert_eq!(d.run("cat notes.txt | tee new notes.txt"), "tee: ~/notes.txt: is being read by the same line");
    assert_eq!(d.run("echo a | tee new NEW"), "tee: ~/NEW: is named twice");
    assert!(!d.world.has("/home/new"));
    d.world.broken = Some("/home/a".into());
    assert_eq!(d.run("cat a | tee notes.txt"), "cat: ~/a: the card can't be read");
    assert_eq!(d.run("echo a | tee"), "a");
    assert_eq!(d.world.data("/home/notes.txt"), old);
    assert!(!d.world.nodes.keys().any(|p| p.ends_with('~')));
}

#[test]
fn hidden_files() {
    let mut d = desk_at_home();
    d.run("echo x > .hidden");
    assert!(!d.run("ls").contains("hidden") && !d.run("ls *").contains("hidden") && !d.run("echo *").contains("hidden"));
    assert!(d.run("ls -a").contains(".hidden") && d.run("ls .h*").contains(".hidden"));
    assert_eq!(d.run("cat .hidden"), "x");
}

#[test]
fn lines_from_before() {
    let mut w = Fake::new();
    let mut d = Desk::new(w, "/home", 80);
    d.run("echo one");
    d.run("echo two");
    d.run("echo two");
    assert_eq!(d.world.data("/home/.history"), "echo one\necho two\n");
    assert_eq!(d.run("history"), "echo one\necho two");
    // Switched on again, and quicker than the card.
    w = d.world;
    w.slow = 40;
    let mut d = Desk { shell: flyback_shell::Shell::new(flyback_shell::Layout::German, "/home"), world: w, columns: 80, after: None, now: 0 };
    d.shell.text("echo three\n");
    d.settle();
    for line in ["echo three", "history", "echo two", "echo one", "echo one"] {
        d.press(0x52);
        assert_eq!(d.shell.transcript().typing, line);
    }
    assert_eq!(d.world.data("/home/.history"), "echo one\necho two\nhistory\necho three\n");
    d.press(0x29);
    assert_eq!((d.run("history 2"), d.run("history -c")), ("history\necho three".into(), String::new()));
    d.run("history");
    d.press(0x52);
    d.press(0x52);
    assert_eq!(d.shell.transcript().typing, "history");
    d.press(0x29);
    // Large ones become small again; long ones are read from their end.
    let large: String = (0..20_000).map(|i| format!("echo {i}\n")).collect();
    d.world.put("/home/.history", Kind::File, large.as_bytes());
    d.world.slow = 3;
    let mut d = Desk::new(d.world, "/home", 80);
    d.run("pwd");
    let now = d.world.data("/home/.history");
    assert!(now.len() < 5000 && now.ends_with("echo 19999\npwd\n"), "{} {now}", now.len());
    // Without a card, and without a home.
    let mut w = Fake::empty();
    let mut d = Desk::new(w, "/", 80);
    d.run("pwd");
    assert_eq!(d.world.data("/home/.history"), "pwd\n");
    w = Fake::new();
    w.room = 0;
    let mut d = Desk::new(w, "/", 80);
    for _ in 0..3 {
        assert_eq!(d.run("pwd"), "/");
    }
    assert!(!d.shell.is_busy());
}

#[test]
fn the_rest() {
    let mut d = desk();
    assert_eq!(d.run("date"), "2026-12-28 00:00 UTC");
    for command in ["ls", "cd", "pwd", "cat", "hex", "head", "tail", "from", "grep", "sort", "wc", "echo", "cp", "mv", "rm", "mkdir", "mkdisk", "hdimage", "unzip", "df", "run", "go", "stop", "set", "date", "zone", "clear", "help", "find", "du", "uniq", "cut", "tr", "tee", "history"] {
        assert!(format!("\n{}", d.run("help all")).contains(&format!("\n{command} ")), "{command}");
        assert!(d.run(&format!("help {command}")).starts_with(command));
    }
    // Each one answers `--help`, those of the shell's language, too.
    let all = d.run("help all");
    let names: Vec<_> = all.lines().filter(|l| !l.starts_with(' ')).filter_map(|l| l.split(' ').next()).collect();
    assert!(names.len() > 100, "{}", names.len());
    for name in names.iter().filter(|n| !["echo", "printf", "expr", "test"].contains(n)) {
        assert!(d.run(&format!("{name} --help")).starts_with(name), "{name}: {}", d.last());
        assert_eq!(d.run(&format!("help {name}")), d.run(&format!("{name} --help")));
    }
    // What isn't an option is told in the same way by all.
    for name in names.iter().filter(|n| !["echo", "printf", "expr", "test", "eval", "let", "true", "false", "find", "set"].contains(n)) {
        let said = d.run(&format!("{name} -Q; echo $?"));
        assert!(said.starts_with(&format!("{name}: there is no -Q. Use: {name}")) && said.ends_with("\n2"), "{said}");
    }
    assert_eq!(d.run("foo"), "foo: no such command. help shows them all");
    assert_eq!(d.run("ls }; fi"), "fi without if");
    d.run("clear");
    assert!(d.shell.transcript().blocks.is_empty());
    // What the same line says after it is seen, also a question.
    assert_eq!((d.run("echo a; clear; echo b; clear; echo c"), d.shell.transcript().blocks.len()), ("c".into(), 1));
    d.run("clear; read x; clear; echo $x");
    d.shell.text("yes\n");
    d.settle();
    assert_eq!(d.last(), "yes");
}

/// Not in a script: one that runs again after it would never end.
#[test]
fn it_restarts() {
    let mut d = desk();
    assert_eq!((d.run("reboot"), d.world.restarts), ("It restarts".into(), 1));
    d.world.put("/home/again.sh", Kind::File, b"reboot\necho on\n");
    assert_eq!((d.run("/home/again.sh"), d.world.restarts), ("reboot: not in a script, it might never end\non".into(), 1));
    assert!(d.shell.exec("reboot"));
    d.settle();
    let heard = d.shell.hear();
    assert_eq!((heard.out, heard.done, d.world.restarts), (b"It restarts\n".to_vec(), Some(0), 2));
}

#[test]
fn what_is_at_work() {
    let mut d = desk();
    let table = d.run("ps");
    assert_eq!(table, "
 ID STATE    CPU%     MEM     TIME NAME
  - on        0.4       -     0:05 shell
  - on        2.1       -  1:02:05 sound
  - off       0.0       -     0:00 bluetooth".trim_start_matches('\n'));
    for line in ["ps aux", "ps -ef", "ps -A", "ps ax"] {
        assert_eq!(d.run(line), table, "{line}");
    }
    assert!(d.run("ps kim").contains("ps | grep kim") && d.run("ps -k").contains("there is no -k"));
    assert_eq!(d.run("ps | grep sound | awk '{ print $1, $5 }'"), "- 1:02:05");

    // Two games, one of them in front.
    d.run("run gal");
    d.world.freeze();
    d.settle();
    let first = d.world.opened()[0].clone();
    let line = d.run("ps | grep Gal");
    assert!(line.starts_with(&format!("{:>3} frozen    0.0     32M", first.id)) && line.ends_with(&first.title), "{line}");
    assert_eq!(d.run("ps | grep -c frozen"), "1");

    // Nothing is asked, and it is told what became of it.
    assert_eq!(d.run("kill shell"), "kill: shell is a part of Flyback and can't be ended");
    assert_eq!(d.run("kill nobody"), "kill: nobody isn't open");
    assert!(d.run("kill").contains("which one? ps shows them. Use: kill"));
    assert!(d.world.killed.is_empty());
    assert_eq!(d.run(&format!("kill -9 {}", first.id)), format!("{} is ended. What it did since its last state is lost.", first.title));
    assert_eq!((d.world.killed.clone(), d.world.opened().len()), (vec![first.id], 0));
    d.run("run gal");
    d.world.freeze();
    d.settle();
    d.world.put("/home/end.sh", Kind::File, b"kill -15 gal nobody\necho $?");
    let said = d.run("/home/end.sh");
    assert!(said.contains("is ended.") && said.contains("nobody isn't open") && said.ends_with('1'), "{said}");
    assert_eq!(d.world.killed.len(), 2);
}

#[test]
fn what_is_busy_again_and_again() {
    for (columns, header) in [(80, " ID STATE    CPU%     MEM     TIME NAME"), (40, " ID STATE    CPU%     MEM NAME")] {
        let mut d = Desk::new(Fake::new(), "/", columns);
        d.shell.run("top");
        (0..20).for_each(|_| d.turn());
        let seen = d.last();
        assert!(seen.contains(header) && seen.contains("up 0 min") && seen.contains("Mem 4.0M of 112M"), "{seen}");
        // What is busy stands above.
        assert!(seen.find("sound") < seen.find("shell"), "{seen}");
        assert!(seen.lines().all(|l| l.chars().count() <= columns + 1), "{seen}");
        // The next one after two seconds.
        d.now += 61_000_000;
        (0..20).for_each(|_| d.turn());
        assert!(d.last().contains("up 1 min"), "{}", d.last());
        // The arrows only move it.
        d.press(0x51);
        assert!(d.last().contains(header));
        d.shell.text("x");
        d.settle();
        assert!(!d.last().contains(header) && d.shell.transcript().typing.is_empty());
    }
    let mut d = desk();
    assert!(d.run("top -b | head -n 4").lines().nth(3).unwrap().starts_with(" ID"));
    assert!(d.run("top -d x").contains("top: -d x: which number?"));
    // Over SSH as a single line nobody would end it.
    assert!(d.shell.exec("top"));
    d.settle();
    assert_eq!(d.shell.hear().done, Some(0));
}

#[test]
fn it_switches_off() {
    let mut d = desk();
    for (line, n) in [("poweroff", 1), ("halt", 2), ("shutdown now", 3), ("shutdown -h now", 4), ("shutdown -P", 5)] {
        assert_eq!((d.run(line), d.world.offs.len()), ("Everything is stored. It switches off".into(), n), "{line}");
    }
    assert_eq!((d.run("shutdown -r now"), d.world.restarts), ("It restarts".into(), 1));
    for line in ["shutdown -h +5", "poweroff now now", "shutdown -k now", "shutdown -r now now"] {
        assert!(d.run(line).contains("Use: poweroff"), "{line}: {}", d.last());
    }
    d.world.put("/home/off.sh", Kind::File, b"poweroff\necho on\n");
    assert_eq!(d.run("/home/off.sh"), "poweroff: not in a script: nobody could switch it on again from here\non");
    assert_eq!(d.world.offs, [false; 5]);
    // What would be lost: a person says so, and nobody else does.
    d.world.offs.clear();
    d.world.unstorable = Some("HOLIDAY isn't plugged in");
    assert_eq!(d.run("poweroff"), "HOLIDAY isn't plugged in.\n<Not now> <Switch off anyway>");
    d.push(Button::Ok);
    assert!(d.world.offs.is_empty());
    assert!(d.shell.exec("poweroff"));
    d.settle();
    let heard = d.shell.hear();
    assert_eq!((heard.errors, heard.done, d.world.offs.len()), (b"poweroff: HOLIDAY isn't plugged in\n".to_vec(), Some(1), 0));
    d.run("poweroff");
    d.push(Button::Right);
    d.push(Button::Ok);
    assert!(d.last().ends_with("It switches off") && d.world.offs == [true], "{}", d.last());
}

/// What somebody types who hasn't been here before.
#[test]
fn a_stranger_is_helped() {
    let mut d = Desk::new(Fake::new(), "/games", 40);
    let all = d.run("help");
    assert!(all.lines().count() < 60 && all.lines().all(|l| l.chars().count() <= 40) && all.starts_with("files    ls cd pwd cat less edit vi mc\n         cp mv rm mkdir rmdir touch\n         mkdisk hdimage unzip"), "{all}");
    for (line, said) in [
        ("cd /; dir -d /games", "/games"),
        ("pause", "pause: no such command. Here it is freeze: stop the running game or app for a while"),
        ("man pwd | cat", "pwd\nwhere you are\n-L -P  taken: there are no links"),
        ("help dir | head -n 2", "dir is ls here:\nls [-l] [-a] [-t] [-S] [-r] [-R] [-d]"),
        ("clear --help", "clear\nempty the screen"),
        ("unset --help | head -n 1", "unset name ..."),
        ("ping --help | tail -n 1", "> ping -c 10 192.0.2.1"),
        ("echo --help", "--help"),
        ("ls --nothing", "ls: there is no --nothing. Use: ls [-l] [-a] [-t] [-S] [-r] [-R] [-d] [folder ...]"),
        ("help volume", "volume [0 to 100]\na setting. volume alone shows a slider; volume 100 and volume = 100 are the same"),
        ("run nothing at all", "run: no game, app, song or picture begins with nothing at all"),
        ("cd my songs; pwd", "/games/My Songs"),
        ("cat ../home/Ein Brief.txt", "cat: ~/Ein: not found. With spaces it needs quotes: \"../home/Ein Brief.txt\""),
        ("date now", "date: now: how to show it begins with a +. Use: date [-u] [-I] [-d time | -r file] [+%Y-%m-%d]"),
    ] {
        assert_eq!(d.run(line), said, "{line}");
        d.run("cd /games");
    }
    assert_eq!((d.run("ls -xh list.txt"), d.run("ls list.txt")), ("ls: there is no -x. Use: ls [-l] [-a] [-t] [-S] [-r] [-R] [-d] [folder ...]".into(), "list.txt (27)".into()));
    // All of it in large letters: only an example may be longer.
    let names: Vec<String> = d.run("help all").lines().filter(|l| !l.starts_with(' ')).filter_map(|l| l.split(' ').next().map(String::from)).collect();
    for name in names {
        for line in d.run(&format!("help {name}")).lines().filter(|l| !l.starts_with("> ")) {
            assert!(line.chars().count() <= 40 || !line.trim().contains(' '), "{name}: {line}");
        }
    }
    assert!(d.run("help vi").starts_with("vi file\n") && d.run("help games").contains("\nstop "));
    d.run("run giana sis");
    assert!(d.world.guest.is_some());
}

#[test]
fn whose_work_it_is() {
    let said = desk().run("about");
    for words in ["General Public License, version 3", "no warranty", "github.com/tangowerk/flyback-meridian", "/system/licenses"] {
        assert!(said.replace('\n', " ").contains(words), "{words}: {said}");
    }
}

/// Not while a game has the screen.
#[test]
fn start_screen() {
    let mut d = desk();
    assert_eq!((d.run("intro"), d.world.intros), (String::new(), 1));
    d.run("run giana");
    assert!(d.world.guest().is_some_and(|g| !g.frozen));
    d.run("intro");
    assert_eq!(d.world.intros, 1);
}

/// The one that is set, or another one, but none that isn't there, and not over a game.
#[test]
fn screen_savers() {
    let mut d = desk();
    let set = |d: &mut Desk, value| _ = d.world.values.insert("saver", Setting { value, min: 0, max: 3, words: &["off", "intro", "stars", "clock"] });
    set(&mut d, 2);
    assert_eq!((d.run("saver"), d.run("saver CLOCK"), d.world.savers.clone()), (String::new(), String::new(), vec!["stars", "clock"]));
    set(&mut d, 0);
    for (line, words) in [("saver", "it is off"), ("saver off", "set saver off"), ("saver moon", "There are intro stars clock"), ("saver stars clock", "saver")] {
        let said = d.run(line).replace('\n', " ");
        assert!(said.contains(words), "{line}: {said}");
    }
    d.run("run giana");
    assert!(d.world.guest().is_some_and(|g| !g.frozen));
    // Here the shell sleeps then; whoever is elsewhere hears why.
    d.shell.set_apart(true);
    assert_eq!(d.run("saver stars"), "saver: Giana Sisters has the screen. freeze stops it for a while");
    assert_eq!(d.world.savers.len(), 2);
}

#[test]
fn zones() {
    let mut d = Desk::new(Fake::new(), "/games", 80);
    // Not set by anybody.
    assert_eq!(d.run("zone").lines().next(), Some("zone utc  # 00:00 UTC"));
    assert_eq!(d.run("zone cet"), "zone cet  # Central Europe, 01:00 CET");
    assert_eq!((d.run("date"), d.run("date +%z")), ("2026-12-28 01:00 CET".into(), "+0100".into()));
    assert!(d.run("ls -l").contains("list.txt      27  2026-12-27 23:00"));
    assert_eq!(d.run("zone -3:30; date"), "zone -3:30  # 20:30 UTC-3:30\n2026-12-27 20:30 UTC-3:30");
    // In a pipe only the words, with a person a choice.
    assert_eq!(d.run("zone | wc -l"), "1");
    assert_eq!(d.run("zone > z; cat z; echo $(zone)"), "zone -3:30  # 20:30 UTC-3:30\nzone -3:30 # 20:30 UTC-3:30");
    assert!(d.run("zone").contains("Central Europe"));
    assert_eq!(d.run("zone mars"), "zone: mars isn't known. Use: zone [cet|uk|utc|+5:30]");
    assert_eq!(d.run("zone UTC"), "zone utc  # 00:00 UTC");
}

#[test]
fn empty_disks() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("mkdisk -n Mine a.d64"), "a.d64, 39k");
    assert!(d.world.data("/home/a.d64").starts_with("Mine\0") && d.world.data("/home/a.d64").len() == 40_004);
    // It is asked first, and the old one stays.
    d.run("mkdisk a.d64");
    assert!(d.shell.is_busy());
    d.shell.text("k");
    d.settle();
    assert!(d.world.data("/home/a.d64").starts_with("Mine"));
    assert_eq!(d.run("mkdisk -f a.d64"), "a.d64, 39k");
    assert!(d.world.data("/home/a.d64").starts_with("raw"));
    d.world.room = (3 << 20) + (256 << 10);
    for (line, says) in [("mkdisk -s 2M Work.HDF", "Work.HDF, 2.0M"), ("mkdisk -s 300000 b.hdf", "b.hdf, 292k"), ("mkdisk -s 256k mac.img", "mac.img, 256k"), ("mkdisk -s 4M c.hdf", "mkdisk: ~/c.hdf: needs 4.0M, there is room for 731k")] {
        assert_eq!(d.run(line), says);
    }
    assert!(d.world.data("/home/Work.HDF") == "\0".repeat(2 << 20) && d.world.data("/home/b.hdf").len() == 585 * 512);
    for line in ["mkdisk c.hdf", "mkdisk -s 200k c.hdf", "mkdisk -s 3000M c.hdf", "mkdisk -n Work c.hdf", "mkdisk -t ofs -s 1M c.hdf", "mkdisk -t ofs a.adf", "mkdisk c.txt", "mkdisk", "mkdisk -s 1M c.hdf x"] {
        assert!(d.run(line).starts_with("mkdisk: "), "{line}");
    }
    // Ctrl+C takes away what there is of it.
    d.world.room = 3 << 20;
    d.shell.text("mkdisk -s 2M c.hdf\n");
    (0..60).for_each(|_| d.turn());
    assert!(d.shell.is_busy() && d.world.has("/home/c.hdf"));
    [(0xE0, true), (6, true), (6, false), (0xE0, false)].into_iter().for_each(|(key, down)| d.shell.key(key, down));
    assert_eq!(d.run("ls saves"), "empty");
    assert!(!d.world.has("/home/c.hdf"));
}

#[test]
fn stopping() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/big", Kind::File, &[b'x'; 16_000_000]);
    let ctrl_c = |d: &mut Desk| {
        d.shell.key(0xE0, true);
        d.shell.key(6, true);
        d.shell.key(6, false);
        d.shell.key(0xE0, false);
    };
    for turns in [1, 3, 20, 50, 51, 52, 53, 54, 200] {
        d.shell.text("cp big big2\n");
        (0..turns).for_each(|_| d.turn());
        assert!(d.shell.is_busy());
        ctrl_c(&mut d);
        // The next one comes at once, and a question that was open is still asked to its end (the world looks after that).
        let said = d.run("ls saves");
        assert_eq!(said, "empty");
        assert!(!d.shell.is_busy() && !d.world.has("/home/big2"), "{turns}");
        let blocks = &d.shell.transcript().blocks;
        assert!(common::parts(&blocks[blocks.len() - 2].parts, 80).ends_with("stopped"));
        assert!(blocks.iter().all(|b| !b.busy));
    }
}

#[test]
fn long_answers() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.slow = 0;
    d.world.put("/home/long", Kind::File, (1..=5000).map(|i| format!("{i}\n")).collect::<String>().as_bytes());
    // It goes through without a question, and the last ones stay.
    let said = d.run("cat long");
    assert!(!d.shell.is_busy() && said.starts_with("3001\n") && said.ends_with("\n5000"));
    assert_eq!(d.run("cat long | sort | head -n 3"), "1\n10\n100");
    assert_eq!(d.run("tail -n 1 long"), "5000");
    d.world.put("/home/longer", Kind::File, &b"a\n".repeat(20_000));
    assert_eq!(d.run("sort longer"), "sort: more than 10000 lines");
    for i in 0..3000 {
        d.world.put(&format!("/games/many/{i}"), Kind::File, b"");
    }
    d.world.put("/games/many", Kind::Folder, b"");
    assert!(d.run("ls /games/many").ends_with("and 1000 more: | grep finds them"));
    for _ in 0..300 {
        d.run("ls /games/c64");
    }
    assert!(d.shell.transcript().blocks.len() <= 100);
    d.run("ls /games/many");
    d.run("ls /games/many");
    d.run("ls /games/many");
    d.run("ls /games/many");
    assert_eq!(d.shell.transcript().blocks.len(), 2);
}

#[test]
fn the_disk_of_a_game_can_be_changed() {
    let mut d = desk();
    assert!(d.run("disk 2").contains("nothing is running"));
    let mut d = guest();
    assert!(d.run("disk").contains("nothing to change"));
    d.world.disks = Some(Disks { count: 3, drives: vec![Some(0)] });
    assert_eq!(d.run("disk"), "disk 1  # of 3");
    assert_eq!(d.run("disk 3"), "Disk 3 of 3 is in the drive");
    assert_eq!(d.world.disks.as_ref().unwrap().drives, [Some(2)]);
    for bad in ["disk 4", "disk 0", "disk x"] {
        assert!(d.run(bad).contains("a number from 1 to 3"), "{bad}");
    }
    assert_eq!(d.run("disk"), "disk 3  # of 3");
    d.world.disks = Some(Disks { count: 3, drives: vec![Some(0), None] });
    assert_eq!(d.run("disk"), "disk -d 1 1  # of 3, in drive 1\ndisk -d 2 -e  # empty, in drive 2");
    assert_eq!(d.run("disk -d 2 2"), "Disk 2 of 3 is in drive 2");
    assert_eq!(d.run("disk -e"), "Nothing is in drive 1");
    assert_eq!(d.world.disks.as_ref().unwrap().drives, [None, Some(1)]);
    assert!(d.run("disk -d 3 1").contains("a drive from 1 to 2"));
}

#[test]
fn a_game_has_settings_of_its_own() {
    let mut d = desk();
    assert!(d.run("option").contains("nothing is running") && d.run("reset").contains("nothing is running"));
    let mut d = guest();
    assert!(d.run("option").contains("nothing to set"));
    d.world.options = vec![Choice { name: "chips", values: &["ocs", "ecs"], now: 0, at_once: false, means: None }, Choice { name: "memory", values: &["512k", "1m", "2m"], now: 1, at_once: true, means: None }];
    assert_eq!(d.run("option"), "option chips ocs  # or ecs\noption memory 1m  # or 512k, 2m");
    assert_eq!(d.run("option CHIPS ecs"), "chips ecs from the next reset on");
    assert_eq!(d.run("option chips"), "option chips ecs  # or ocs");
    assert_eq!(d.run("option memory 2m"), "memory 2m from now on");
    assert!(d.run("option chips aga").contains("ocs or ecs") && d.run("option speed").contains("there is no speed"));
    // One that may follow what is set for all games.
    d.world.options = vec![Choice { name: "drive-sound", values: &["as set", "off", "loud"], now: 0, at_once: true, means: Some("off") }];
    assert_eq!(d.run("option"), "option drive-sound as set  # or off, loud; that is off now");
    assert_eq!(d.run("option drive-sound loud"), "drive-sound loud from now on");
    assert_eq!(d.run("option drive-sound as set"), "drive-sound as set (off) from now on");
    assert_eq!(d.run("option drive-sound \"as set\""), "drive-sound as set (off) from now on");
    d.run("reset");
    assert_eq!(d.world.resets, 1);
}

#[test]
fn a_setting_may_have_words() {
    let mut d = desk();
    d.world.values.insert("drive-sound", Setting { value: 2, min: 0, max: 3, words: &["off", "soft", "normal", "loud"] });
    assert_eq!(d.run("set drive-sound"), "drive-sound normal  # or off, soft or loud");
    for (line, value) in [("set drive-sound off", 0), ("drive-sound LOUD", 3), ("set drive-sound = soft", 1)] {
        assert_eq!((d.run(line).as_str(), d.world.values["drive-sound"].value), ("", value), "{line}");
    }
    // Its number does, too: some had only numbers before.
    assert_eq!((d.run("set drive-sound 2").as_str(), d.world.values["drive-sound"].value), ("", 2));
    assert_eq!(d.run("set drive-sound 4"), "set: drive-sound is off or soft or normal or loud");
    assert_eq!(d.run("help drive-sound"), "drive-sound [off, soft, normal, loud]\na setting. drive-sound alone says what it is; drive-sound off and drive-sound = off are the same");
}

/// `drive-sound` stands for any setting that isn't there now.
#[test]
fn what_belongs_to_the_other_output_says_so() {
    let mut d = desk();
    d.world.values.remove("drive-sound");
    assert_eq!(d.run("set drive-sound off"), "set: drive-sound: can't be set now");
    d.world.is_crt = true;
    for (line, who) in [("set drive-sound off", "set: "), ("drive-sound", "")] {
        assert_eq!(d.run(line), format!("{who}drive-sound: only for a display over HDMI, and this picture is for a CRT"));
    }
    assert!(!d.run("set").contains("drive-sound"));
}

#[test]
fn all_is_stored() {
    let mut d = desk();
    d.world.plug("HOLIDAY");
    assert_eq!(d.run("sync; echo $?"), "0");
    assert_eq!(d.world.synced, 1);
    // One place: only that.
    assert_eq!(d.run("sync /home /usb/HOLIDAY; sync nothing; echo $?"), "sync: /nothing: not found\n1");
    assert_eq!(d.world.synced, 1);
}

#[test]
fn which_beam() {
    let mut d = desk();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(d.run("ver"), format!("Flyback {version}\nstarted from RAM"));
    let make = Make { codename: "ZAPHOD".into(), built: Some(1_798_000_000), kernel: "kernelb.img".into(), board: 0xD0_3114, ..Make::default() };
    d.world.make = make.clone();
    assert_eq!(d.run("version"), format!("Flyback {version} \"ZAPHOD\"\nbuilt 2026-12-23 04:26 UTC\nkernelb.img on the card\nRaspberry Pi 4 Model B 1.4, 8 GB (d03114)"));
    for (board, said) in [(0xA0_3111, "Raspberry Pi 4 Model B 1.1, 1 GB (a03111)"), (0xC0_3130, "Raspberry Pi 400 1.0, 4 GB (c03130)"), (0xB0_FFF7, "Raspberry Pi 1.7, 2 GB (b0fff7)"), (0x12, "Raspberry Pi (12)")] {
        d.world.make = Make { board, on_trial: true, from_usb: true, ..make.clone() };
        assert_eq!(d.run("ver | tail -n 2"), format!("kernelb.img on the USB disk, on trial\n{said}"));
    }
}

#[test]
fn sticks() {
    let mut d = desk();
    assert_eq!((d.run("usb"), d.run("eject")), ("Nothing is plugged in.".into(), "eject: no stick is plugged in".into()));
    let card = d.run("df");
    d.world.plug("HOLIDAY");
    assert_eq!(d.run("eject x"), "eject: x: there is no such volume");
    assert_eq!(d.run("usb"), "Maker Stick: USB 3, up to 800 mA\n/usb/HOLIDAY  32G FAT32\nMaker Disk  64G exFAT: can't be read yet");
    assert_eq!(d.run("df"), format!("{card}  /\n{card}  /usb/HOLIDAY"));
    assert_eq!(d.run("df /usb/holiday"), card);
    // Copies, and moves with a look at the copy.
    let long: Vec<u8> = (0..700_000u32).map(|i| (i * 7 / 5) as u8).collect();
    d.world.put("/games/long.bin", Kind::File, &long);
    let list = d.world.data("/games/list.txt");
    assert_eq!(d.run("cp /games/list.txt /usb/holiday"), "1 file");
    assert!(d.world.unstored.is_empty() && d.world.data("/usb/HOLIDAY/list.txt") == list);
    assert_eq!(d.run("mv /games/long.bin /usb/holiday/there.bin"), "");
    assert!(!d.world.has("/games/long.bin") && d.world.data("/usb/HOLIDAY/there.bin").into_bytes() == String::from_utf8_lossy(&long).into_owned().into_bytes());
    d.world.plug("OTHER");
    assert_eq!(d.run("mv -f /usb/holiday/list.txt /games/list.txt"), "");
    assert_eq!((d.world.data("/games/list.txt"), d.world.has("/usb/holiday/list.txt")), (list.clone(), false));
    // Within one it only gets another name.
    assert_eq!(d.run("mv /usb/holiday/there.bin /usb/HOLIDAY/here.bin"), "");
    d.world.garbles = true;
    assert_eq!(d.run("mv /games/list.txt /usb/other"), "mv: /usb/OTHER/list.txt: the copy isn't the same, nothing was moved");
    d.world.garbles = false;
    assert_eq!((d.world.data("/games/list.txt"), d.world.has("/usb/other/list.txt")), (list, false));
    assert_eq!(d.run("mv /usb/holiday/here.bin /usb/other"), "");
    assert!(d.world.has("/usb/other/here.bin") && !d.world.has("/usb/holiday/here.bin"));
    // What is on none but a stick is found there.
    for folder in ["games", "games/c64"] {
        d.world.put(&format!("/usb/OTHER/{folder}"), Kind::Folder, b"");
    }
    d.world.put("/usb/OTHER/games/c64/Quite alone.d64", Kind::Game, b"");
    d.run("run quite");
    assert_eq!(d.world.guest().unwrap().title, "Quite alone");
    d.world.freeze();
    d.settle();
    // The names of sticks for Tab, and nothing is left where one was.
    assert_eq!(d.run("eject"), "eject: which one? HOLIDAY, OTHER");
    d.run("cd /usb/other");
    assert_eq!(d.run("eject /usb/other/"), "OTHER can be pulled out");
    assert_eq!(d.shell.folder(), "/");
    assert_eq!(d.run("eject"), "HOLIDAY can be pulled out");
}

#[test]
fn a_disk_to_start_from() {
    let mut d = desk();
    let yes = |d: &mut common::Desk| {
        d.push(Button::Right);
        d.push(Button::Ok);
        d.last()
    };
    assert!(d.run("bootdisk").contains("erases nothing"));
    for name in ["T7", "SYS"] {
        d.world.plug(name);
    }
    d.world.exfat.push("T7".into());
    let said = d.run("bootdisk /usb/T7");
    assert!(said.contains("can't start from exFAT, only from FAT32. /usb/T7 stays as it is") && said.contains("small stick"), "{said}");
    let system = ["update.pub", "bcm2711-rpi-4-b.dtb", "fixup4.dat", "kernelb.img", "start4.elf"];
    for name in system {
        d.world.put(&format!("/{name}"), Kind::File, name.repeat(9000).as_bytes());
    }
    d.world.put("/kernel8.img", Kind::File, b"the one before");
    d.world.put("/tryboot.txt", Kind::File, b"kernel=kernel8.img");
    d.world.put("/config.txt", Kind::File, b"arm_64bit=1\n");
    assert!(d.run("bootdisk SYS").contains("doesn't say which kernel"));
    d.world.put("/config.txt", Kind::File, b"arm_64bit=1\nkernel=kernelb.img\n");
    d.world.put("/apps", Kind::Folder, b"");
    d.world.put("/apps/radio", Kind::Folder, b"");
    d.world.put("/apps/radio/list.txt", Kind::File, b"stations");
    for folder in places::FOLDERS {
        d.world.put(folder, Kind::Folder, b"");
    }
    let ours = [places::SETTINGS[0], places::SETTINGS[1], places::RADIO, "/system/licenses/licenses.txt"];
    let private = [places::HOST, places::KNOWN, places::SHARES, places::PERMISSIONS, places::PAIRED];
    for path in ours.iter().chain(&private) {
        d.world.put(path, Kind::File, path.as_bytes());
    }
    d.world.put("/usb/SYS/mine.txt", Kind::File, b"mine");
    // An older kernel may come back, which looks for all that elsewhere.
    for note in ["", "state: copied\n"] {
        d.world.put(places::MOVED, Kind::File, note.as_bytes());
        assert!(d.run("bootdisk SYS").contains("only on trial yet"));
    }
    d.world.put(places::MOVED, Kind::File, b"state: moved\n");
    let start = d.world.nodes.remove("/start4.elf").unwrap();
    assert!(d.run("bootdisk SYS").contains("start4.elf isn't there"));
    d.world.nodes.insert("/start4.elf".into(), start);
    let before = d.world.nodes.keys().cloned().collect::<Vec<_>>();
    // Not wanted.
    assert!(d.run("bootdisk sys").contains("Games and states stay on the card."));
    d.push(Button::Ok);
    assert_eq!(d.world.nodes.keys().cloned().collect::<Vec<_>>(), before);
    // A copy that is another one: nothing gets a name that the bootloader looks for.
    d.world.garbles = true;
    d.run("bootdisk SYS");
    let said = yes(&mut d);
    assert!(said.contains("the copy isn't the same") && d.world.fitted.is_empty(), "{said}");
    d.world.garbles = false;
    // Or it was right, and the disk loses it afterwards.
    let before = d.world.nodes.clone();
    for name in ["start4.elf", "list.txt", "BEAM-A.CFG"] {
        d.world.loses = Some(name);
        d.run("bootdisk SYS");
        let said = yes(&mut d);
        assert!(said.contains(&format!("{name}: this disk doesn't keep what is written to it. Use another one")) && d.world.fitted.is_empty(), "{name}: {said}");
        d.world.nodes = before.clone();
    }
    d.world.loses = None;
    // Beside an exFAT home.
    d.world.home = Where::Disk("T7".into());
    d.world.put(places::HOME, Kind::File, b"id: 7");
    let said = d.run("bootdisk SYS");
    assert!(said.contains("Flyback's home stays the disk T7"), "{said}");
    let said = yes(&mut d);
    assert!(said.contains("The system is on /usb/SYS") && said.contains("take the card out"), "{said}");
    assert_eq!(d.world.fitted.len(), system.len() + 1);
    assert_eq!(d.world.fitted[system.len() - 1..], ["config.txt", "start4.elf"]);
    for name in system.iter().chain(&["config.txt", "apps/radio/list.txt"]).copied().chain(ours.map(|p| &p[1..])).chain([&places::MOVED[1..]]) {
        assert_eq!(d.world.data(&format!("/usb/SYS/{name}")), d.world.data(&format!("/{name}")), "{name}");
    }
    assert_eq!((d.world.data("/usb/SYS/system/home.txt"), d.world.data("/usb/SYS/mine.txt")), ("id: 7".into(), "mine".into()));
    for name in ["kernel8.img", "tryboot.txt", "beam-home.txt"].into_iter().chain(private.map(|p| &p[1..])) {
        assert!(!d.world.has(&format!("/usb/SYS/{name}")), "{name}");
    }
    assert!(d.world.nodes.keys().all(|k| !k.contains(".new")));
    // The home on the same disk, and the large part of it taken for the small one.
    d.world.one_disk = Some(false);
    assert!(d.run("bootdisk T7").contains("the system goes beside it, bootdisk /usb/SYS"));
    assert!(d.run("bootdisk SYS").contains("Flyback's home is on the same disk, as /usb/T7: nothing else has to be plugged in."));
    d.push(Button::Ok);
    let said = d.run("home");
    assert!(said.contains("The system is on /usb/SYS, too, the same as on the card"), "{said}");
    d.world.one_disk = Some(true);
    d.world.from_usb = true;
    let said = d.run("home");
    assert!(said.contains("started from the same disk") && !said.contains("The system is on"), "{said}");
    (d.world.one_disk, d.world.from_usb) = (None, false);
    // Another order of the bootloader.
    d.world.order = Some(0xf14);
    assert!(d.run("bootdisk SYS").contains("also with the card in"));
    let said = yes(&mut d);
    assert!(said.contains("The next start is from it") && said.contains("pull it out"), "{said}");
    for (order, never) in [(Some(0xf1), true), (Some(0xf21), true), (Some(0xf241), false), (None, false)] {
        d.world.order = order;
        assert_eq!(d.run("bootdisk SYS").contains("doesn't start from USB"), never, "{order:x?}");
        d.push(Button::Ok);
    }
    // Pairings are keys: they only come along if somebody says so.
    d.world.order = Some(0xf41);
    let has = "/usb/SYS/system/bluetooth";
    let paired = |line: &str| Paired::read(line).unwrap();
    d.world.door.air.paired = vec![paired("p01 02 03 04 Kim's Keyboard")];
    let asks = d.run("bootdisk SYS");
    assert!(asks.contains("Copy the system") && !asks.contains("Bluetooth"), "{asks}");
    let asks = yes(&mut d);
    assert!(asks.contains("By Bluetooth 1 device is paired here. Do the pairings come along? They are keys") && !asks.contains("Kim"), "{asks}");
    d.push(Button::Ok);
    assert!(d.last().contains("SSH and Bluetooth have to be paired anew there.") && !d.world.has(has), "{}", d.last());
    d.world.door.air.paired.push(paired("r05 06 07 08 A Pad"));
    d.run("bootdisk SYS");
    assert!(yes(&mut d).contains("By Bluetooth 2 devices are paired here."));
    d.push(Button::Ok);
    // Nothing else is written then.
    let home = core::mem::replace(&mut d.world.home, Where::Card);
    d.run("bootdisk SYS");
    yes(&mut d);
    d.world.garbles = true;
    let said = yes(&mut d);
    assert!(said.contains("system/bluetooth: the copy isn't the same") && !d.world.has(has), "{said}");
    (d.world.garbles, d.world.home) = (false, home);
    d.run("bootdisk SYS");
    yes(&mut d);
    let said = yes(&mut d);
    assert!(said.contains("SSH has to be paired anew there."), "{said}");
    assert_eq!(d.world.data(has), "p01 02 03 04 Kim's Keyboard\nr05 06 07 08 A Pad\n");
    // Others in place of those, or not.
    d.world.door.air.paired.pop();
    for (takes, lines) in [(false, 2), (true, 1)] {
        d.run("bootdisk SYS");
        assert!(yes(&mut d).contains("come along, in place of those on the disk?"));
        if takes { drop(yes(&mut d)) } else { d.push(Button::Ok) }
        assert!(d.last().contains("SSH has to be paired anew there."), "{}", d.last());
        assert_eq!(d.world.data(has).lines().count(), lines);
    }
    assert!(d.world.nodes.keys().all(|k| !k.contains(".new")));
    d.world.door.air.paired.clear();
    // Once more: all is there. And one with another system isn't overwritten.
    d.world.fitted.clear();
    d.run("bootdisk SYS");
    let said = yes(&mut d);
    assert!(said.contains("The system is on /usb/SYS") && d.world.fitted.is_empty(), "{said}");
    d.world.put("/usb/SYS/kernelb.img", Kind::File, b"another");
    let said = d.run("bootdisk SYS");
    assert!(said.contains("/usb/SYS/kernelb.img is there already and is another one"), "{said}");
}

/// The power goes, or the disk is pulled out, after any number of turns: the bootloader finds all of the system or nothing to start from, and the
/// same command goes on from there.
#[test]
fn a_disk_to_start_from_cut_short() {
    let files = ["config.txt", "bcm2711-rpi-4-b.dtb", "fixup4.dat", "kernelb.img", "start4.elf", "system/moved.txt", "system/home.txt", "apps/radio/list.txt"];
    let (mut turns, mut seen) = (0, [0; 3]);
    loop {
        let mut d = desk();
        d.world.plug("T7");
        d.world.plug("FLYBACK-SYS");
        (d.world.one_disk, d.world.home) = (Some(false), Where::Disk("T7".into()));
        for folder in ["/apps", "/apps/radio", "/system"] {
            d.world.put(folder, Kind::Folder, b"");
        }
        for name in files {
            d.world.put(&format!("/{name}"), Kind::File, name.repeat(3000).as_bytes());
        }
        d.world.put("/config.txt", Kind::File, b"kernel=kernelb.img\n");
        d.world.put(places::MOVED, Kind::File, b"state: moved\n");
        d.run("bootdisk FLYBACK-SYS");
        d.push(Button::Right);
        d.shell.button(Button::Ok, true);
        d.shell.button(Button::Ok, false);
        (0..turns).for_each(|_| d.turn());
        let there = |w: &Fake, name: &str| w.has(&format!("/usb/FLYBACK-SYS/{name}"));
        let is_whole = |w: &Fake| files.iter().all(|f| there(w, f) && w.data(&format!("/usb/FLYBACK-SYS/{f}")) == w.data(&format!("/{f}")));
        let can_start = there(&d.world, "start4.elf");
        assert!(!can_start || is_whole(&d.world), "after {turns} turns");
        let is_over = d.last().contains("The system is on /usb/FLYBACK-SYS.");
        seen[if can_start { 2 } else { there(&d.world, "kernelb.img") as usize }] += 1;
        // The next start.
        let mut d = Desk::new(d.world, "/", 80);
        d.run("bootdisk FLYBACK-SYS");
        d.push(Button::Right);
        d.push(Button::Ok);
        assert!(is_whole(&d.world) && d.last().contains("The system is on /usb/FLYBACK-SYS."), "after {turns} turns: {}", d.last());
        assert!(d.world.nodes.keys().all(|k| !k.contains(".new")), "after {turns} turns");
        if is_over {
            break;
        }
        turns += 1;
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
}

#[test]
fn moves_home() {
    let mut d = desk();
    let yes = |d: &mut common::Desk| {
        d.push(Button::Right);
        d.push(Button::Ok);
        d.last()
    };
    let is_card = "Games and states are on the card.\nhome set /usb/NAME copies them to a disk and uses that from then on. It asks before.";
    assert_eq!((d.run("home"), d.run("home set card")), (is_card.into(), is_card.into()));
    assert_eq!(d.run("home set T7"), "home: there is no disk T7. usb shows what is plugged in");
    d.world.plug("T7");
    d.world.put("/games/amiga", Kind::Folder, b"");
    d.world.put("/games/amiga/Work.hdf", Kind::File, &[7; 70_000]);
    d.world.put("/saves", Kind::Folder, b"");
    d.world.put("/saves/C64", Kind::Folder, b"");
    d.world.put("/saves/C64/1.A0", Kind::File, b"a state");
    d.world.put("/config.txt", Kind::File, b"kernel");
    let before = d.world.nodes.keys().cloned().collect::<Vec<_>>();
    let said = d.run("home set /usb/t7");
    assert!(said.contains("from the card to /usb/T7") && said.contains("No game can be played meanwhile") && said.contains("Nothing is deleted"), "{said}");
    d.push(Button::Ok);
    assert!(!d.world.held && d.world.homes.is_empty() && d.world.nodes.keys().cloned().collect::<Vec<_>>() == before, "not wanted, but done");
    // The copy is another one than the original: the card stays the home.
    d.world.garbles = true;
    d.run("home set T7");
    let said = yes(&mut d);
    assert!(said.contains("the copy isn't the same") && d.world.homes.is_empty() && !d.world.held, "{said}");
    d.world.garbles = false;
    // Something else is there already.
    d.world.put("/usb/T7/games/list.txt", Kind::File, b"another");
    let said = d.run("home set T7");
    assert!(said.contains("/usb/T7/games/list.txt is there already and is another one"), "{said}");
    let same = d.world.data("/games/list.txt").replace('3', "4");
    d.world.put("/usb/T7/games/list.txt", Kind::File, same.as_bytes());
    d.run("home set T7");
    let said = yes(&mut d);
    assert!(said.contains("is another one") && d.world.data("/usb/T7/games/list.txt") == same && d.world.homes.is_empty(), "{said}");
    d.world.nodes.remove("/usb/t7/games/list.txt");
    // What was copied before stays, the rest is added; only the typed lines are always newer than their copy.
    assert!(d.world.has("/home/.history"));
    d.world.put("/usb/T7/home", Kind::Folder, b"");
    d.world.put("/usb/T7/home/.history", Kind::File, b"pwd\n");
    d.run("home set T7");
    let said = yes(&mut d);
    assert!(said.contains("and the same.") && said.ends_with("Flyback restarts, and its home is /usb/T7."), "{said}");
    assert_eq!(d.world.homes, [Some("T7".into())]);
    for path in before.iter().filter(|p| ["/games", "/saves", "/home"].iter().any(|f| p.starts_with(f))) {
        assert_eq!(d.world.data(path), d.world.data(&format!("/usb/t7{path}")), "{path}");
    }
    assert!(!d.world.has("/usb/T7/config.txt") && d.world.nodes.keys().all(|k| !k.contains(".new")));
    assert_eq!(d.world.data("/usb/T7/saves/moved.txt"), "new old /games/amiga/Work.hdf\n");
    // One that has a mark is taken as it is.
    d.world.put("/usb/T7/beam-home.txt", Kind::File, b"id: 1");
    d.world.put("/games/new.d64", Kind::Game, b"new");
    let said = d.run("home set T7");
    assert!(said.contains("was Flyback's home before") && said.contains("nothing is copied"), "{said}");
    yes(&mut d);
    assert!(d.world.homes.len() == 2 && !d.world.has("/usb/T7/games/new.d64"));
    // A PC has copied it: the hard disks have other places now, and those that aren't there any more are left out.
    let known = "known known /games/amiga/Work.hdf\n";
    assert_eq!(d.run("home note"), "1 hard disk of / noted: a copy that a PC makes of all files finds their states again.");
    assert_eq!(d.world.data("/saves/disks.txt"), known);
    d.world.put("/usb/T7/saves/disks.txt", Kind::File, format!("{known}known known /games/amiga/gone.hdf\nnonsense\n").as_bytes());
    d.run("home set T7");
    yes(&mut d);
    assert!(d.world.homes.len() == 3 && !d.world.has("/usb/T7/saves/disks.txt"));
    assert_eq!(d.world.data("/usb/T7/saves/moved.txt"), "new old /games/amiga/Work.hdf\nraw known /games/amiga/Work.hdf\n");
    // Without a list nothing is added.
    d.run("home set T7");
    yes(&mut d);
    assert_eq!(d.world.data("/usb/T7/saves/moved.txt").lines().count(), 2);
    // While a game is open, and without room.
    d.world.plug("Small");
    d.world.room = 1 << 20;
    assert!(d.run("home set small").contains("has only 1.0M free"), "{}", d.last());
    d.run("run galaga");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("home set T7"), "home: games or apps are open: end them first");
    d.run("stop");
    d.world.put("/home/bad.sh", Kind::File, b"home set T7");
    assert!(d.run("/home/bad.sh").contains("only a person can do that"), "{}", d.last());
    // Back, and how it stands.
    d.world.home = flyback_home::Where::Disk("T7".into());
    let said = d.run("home");
    assert!(said.contains("Those of the card are in /card") && !said.contains("The system is on it"), "{said}");
    // The system is on it, too: which one starts, and when.
    d.world.put("/config.txt", Kind::File, b"kernel=kernelb.img\n");
    d.world.put("/kernelb.img", Kind::File, &[1; 300_000]);
    d.world.put("/usb/T7/config.txt", Kind::File, b"kernel=kernel8.img\n");
    d.world.put("/usb/T7/kernel8.img", Kind::File, &[1; 300_000]);
    d.world.put("/usb/T7/start4.elf", Kind::File, b"firmware");
    assert!(d.run("home").contains("The system is on it, too, the same as on the card: without the card Flyback starts from that."), "{}", d.last());
    d.world.put("/usb/T7/kernel8.img", Kind::File, &[2; 300_000]);
    assert!(d.run("home").contains("ANOTHER VERSION than on the card"), "{}", d.last());
    // Already the home, but a PC has copied it here since `home note`: its hard disks are to be known again.
    d.world.nodes.remove("/saves/disks.txt");
    assert!(!d.run("home set /usb/T7").contains("Take it"));
    d.world.put("/usb/T7/saves/disks.txt", Kind::File, b"");
    d.world.put("/saves/disks.txt", Kind::File, b"");
    assert!(d.run("home set /usb/T7").contains("<Not now> <Take it>"), "{}", d.last());
    d.push(Button::Ok);
    d.run("home set card");
    yes(&mut d);
    assert_eq!(d.world.homes.last(), Some(&None));
    d.world.home = flyback_home::Where::Missed("T7".into(), false);
    assert!(d.run("home").contains("This time it is the card, and what you save stays there."));
}

#[test]
fn formats() {
    let mut d = desk();
    assert_eq!(d.run("format"), "Nothing is plugged in that could be formatted.");
    d.world.plug("HOLIDAY");
    d.world.plug("Other");
    assert_eq!(d.run("format"), "4  32G  Maker Stick: HOLIDAY (FAT32, 32G)\n5  32G  Maker Stick: Other (FAT32, 32G)\nformat 4 erases that one and makes it new. It asks before.");
    assert_eq!(d.run("format 7"), "format: there is no 7. format alone shows what is plugged in");
    assert_eq!(d.run("format -t ntfs 4"), "format: fat32, exfat or system? Use: format [-t fat32|exfat|system] [-n name] [disk]");
    assert_eq!(d.run("format -n \"much too long a name\" 4"), "format: Maker Stick: too long");
    assert_eq!(d.run("format 4 exfat; echo $?"), "format: that is now format -t exfat -n NAME 1\n2");
    assert!(d.run("format -n Games").contains("which disk?"));
    let question = d.run("format --type=exfat -n Games holiday");
    assert_eq!(question, "Maker Stick, 32G. On it: HOLIDAY (FAT32, 32G). ALL OF IT WILL BE ERASED, for good. Then it is empty: one partition with exFAT, named GAMES.\n<Not now> <Go on>");
    // Whoever only presses OK hasn't read it, and OK twice isn't enough either.
    d.push(Button::Ok);
    assert!(d.world.erased.is_empty());
    for typed in ["", "other", "games"] {
        d.run("format -t exfat -n Games holiday");
        d.push(Button::Right);
        d.push(Button::Ok);
        assert!(d.last().contains("To erase it type its name: HOLIDAY"), "{}", d.last());
        assert!(d.run(typed).ends_with("That isn't its name. Nothing was changed.") && d.world.erased.is_empty(), "{}", d.last());
    }
    d.run("format -t exfat -n Games 4");
    d.push(Button::Right);
    d.push(Button::Ok);
    let done = d.run("holiday");
    assert!(done.ends_with("/usb/GAMES is empty and ready, exFAT, 32G"), "{done}");
    assert_eq!(d.world.erased, [(4, Format { divide: Divide::Exfat, label: "GAMES".into() })]);
    // The old name stays if nobody wants another one. Tab knows the names.
    assert!(d.run("format /usb/other").contains("with FAT32, named OTHER."));
    d.push(Button::Ok);
    // One for the system and one for all else; next time it is still called after the large one.
    let question = d.run("format -t system -n t7 other");
    assert!(question.ends_with("Then it is empty: a small partition with FAT32 for Flyback's system, FLYBACK-SYS, and all the rest with exFAT, named T7.\n<Not now> <Go on>"), "{question}");
    d.push(Button::Right);
    d.push(Button::Ok);
    let done = d.run("other");
    assert!(done.ends_with("/usb/T7 is empty and ready, exFAT\n/usb/FLYBACK-SYS is the small one for the system, FAT32\nNext: home set /usb/T7 for games and states. After the restart: bootdisk /usb/FLYBACK-SYS"), "{done}");
    assert_eq!(d.world.erased.pop(), Some((5, Format { divide: Divide::System, label: "T7".into() })));
    // Nothing without a person.
    d.world.put("/home/bad.sh", Kind::File, b"format 5\nyes | format 5");
    assert!(d.run("/home/bad.sh").contains("only a person can do that"), "{}", d.last());
    assert_eq!(d.world.erased.len(), 1);
}

#[test]
fn storage_in_the_network() {
    let mut d = desk();
    assert_eq!(d.run("mount"), "Nothing is mounted. Use: mount [-u user] [-k] [//server/share] [name]");
    assert_eq!(d.run("umount"), "umount: nothing is mounted");
    for (line, says) in [
        ("mount nas", "where?"), ("mount //nas", "where?"), ("mount //nas/", "where?"), ("mount //nas:x/a", "where?"), ("mount //n s/a", "where?"), ("mount //nas/a/b", "only a whole share: //nas/a"), ("mount //nas/a b/c", "can't be called"),
        ("mount //nas/a b c", "too many words"), ("mount //nas/a -u", "-u what?"), ("mount //nas/a -x", "there is no -x"), ("mount -k music", "music: isn't mounted"), ("umount music", "umount: nothing is mounted"), ("mount -k", "what?"),
    ] {
        let said = d.run(line);
        assert!(said.contains(says) || line == "umount music" && said.ends_with("music: isn't mounted"), "{line}: {said}");
    }
    assert!(d.world.opened.is_empty());
    let card = d.run("df");
    // As a guest, and written as others do it.
    assert_eq!(d.run("mount \"smb://192.0.2.9:4450/Public Files\" pub"), "/net/pub is there\nShall pub come back after each start?\n<Not now> <Keep it>");
    d.push(Button::Ok);
    let m = d.world.opened.pop().unwrap();
    assert_eq!((m.server.as_str(), m.port, m.share.as_str(), m.user), ("192.0.2.9", Some(4450), "Public Files", None));
    assert!(d.run("mount //nas/x PUB").contains("/net/PUB is there already"));
    // The password is typed, and nowhere to be seen.
    for (word, says) in [("wrong7", "mount: nas: wrong user or password"), ("right", "whoever has the card can use it.\n<Not now> <Keep it>")] {
        d.run("mount //nas/music -u kim");
        assert!(d.last().ends_with("Password of kim for nas:"), "{}", d.last());
        d.shell.text(word);
        assert!(!common::whole(d.shell.transcript(), 80).contains(word));
        d.shell.text("\n");
        d.settle();
        assert!(d.last().ends_with(says), "{}", d.last());
        assert_eq!(d.world.opened.pop().unwrap().user, Some(("kim".into(), word.into())));
    }
    // Another line is an answer, too.
    assert_eq!(d.run("mount"), "/net/pub  //192.0.2.9/Public Files as a guest: SMB 3.1.1, signed\n/net/music  //nas/music as kim: SMB 3.1.1, signed");
    assert!(d.run("mount -k music").contains("Whoever takes the card out"));
    assert!(!d.run("mount -k /net/pub").contains("card"));
    assert!(d.run("mount").contains("as kim, kept:"));
    assert_eq!(d.run("df"), format!("{card}  /\n{card}  /net/pub\n{card}  /net/music"));
    // Files that are on their way have another name, also new ones.
    let long: Vec<u8> = (0..1_500_000u32).map(|i| (i * 7 / 5) as u8).collect();
    d.world.put("/games/long.bin", Kind::File, &long);
    d.shell.run("cp /games/long.bin /net/music");
    let mut seen = false;
    for _ in 0..200 {
        d.turn();
        seen |= d.world.has("/net/music/long.bin.new~");
        assert!(!d.world.has("/net/music/long.bin") || d.world.nodes["/net/music/long.bin"].data == long);
    }
    d.settle();
    assert!(seen && d.world.nodes["/net/music/long.bin"].data == long && !d.world.has("/net/music/long.bin.new~"));
    assert_eq!(d.run("mv /net/music/long.bin /net/pub/other.bin"), "");
    assert!(d.world.has("/net/pub/other.bin") && !d.world.has("/net/music/long.bin"));
    d.world.put("/net/music/games", Kind::Folder, b"");
    d.world.put("/net/music/games/Quite alone.d64", Kind::Game, b"");
    d.run("run quite");
    assert_eq!(d.world.guest().unwrap().title, "Quite alone");
    d.world.freeze();
    d.settle();
    d.world.plug("HOLIDAY");
    assert_eq!(d.run("umount holiday"), "umount: holiday is a stick: eject holiday");
    d.run("cd /net/music/games");
    assert_eq!(d.run("umount"), "umount: which one? pub, music");
    assert_eq!(d.run("umount /net/MUSIC/"), "music is gone");
    assert_eq!(d.shell.folder(), "/");
    assert_eq!(d.run("umount"), "pub is gone");
}

/// Whether a share comes back after each start: only a person is asked, and once.
#[test]
fn a_share_may_be_kept() {
    let mut d = desk();
    let kept = |d: &Desk| d.world.mounts.iter().filter(|m| m.kept).map(|m| m.name.clone()).collect::<Vec<_>>();
    let is_asked = |said: String| said.ends_with("<Not now> <Keep it>");
    assert!(is_asked(d.run("mount //nas/music")));
    d.push(Button::Ok);
    assert!(!d.shell.is_asking() && kept(&d).is_empty());
    d.run("umount music");
    // Not again for the same one, however it is written, but for another one.
    assert_eq!(d.run("mount //NAS:445/Music"), "/net/Music is there");
    assert!(is_asked(d.run("mount //nas/films")));
    // It is no question that anybody has to answer.
    assert!(!d.shell.is_asking());
    d.push(Button::Right);
    d.push(Button::Ok);
    assert!(d.last().ends_with("films comes back after each start, until umount films"), "{}", d.last());
    assert_eq!(kept(&d), ["films"]);
    // `-k` says it already.
    assert!(!d.run("mount -k //nas/a").contains("Not now"));
    // Nobody is there in a script, in a pipe or in what runs with the start.
    d.world.put("/home/m.sh", Kind::File, b"mount //nas/b\necho on");
    assert_eq!(d.run("/home/m.sh"), "/net/b is there\non");
    assert_eq!(d.run("mount //nas/c | cat"), "/net/c is there");
    d.world.put("/home/autoexec.sh", Kind::File, b"mount //nas/d\necho on");
    d.shell.startup("/home/autoexec.sh");
    d.settle();
    assert!(d.last().ends_with("on") && !d.last().contains("Not now"), "{}", d.last());
    // A line from elsewhere isn't asked, and ends a question that is open.
    assert!(is_asked(d.run("mount //nas/e")));
    assert!(d.shell.exec("mount //nas/f"));
    d.settle();
    assert_eq!(d.shell.hear().out, b"/net/f is there\n");
    assert_eq!(kept(&d), ["films", "a"]);
    // From a disk it is stored there.
    d.world.from_usb = true;
    d.run("mount //nas/g -u kim");
    d.shell.text("right\n");
    d.settle();
    assert!(d.last().contains("stored on the disk then"), "{}", d.last());
}

/// `save` and `load`: the places of an open game.
#[test]
fn places_for_states() {
    let mut d = desk();
    assert_eq!(d.run("save 1"), "save: nothing is open. run starts a game");
    assert_eq!(d.run("load last"), "load: nothing is open. run starts a game");
    d.run("run gal");
    d.world.freeze();
    assert_eq!(d.run("load 1"), "load: place 1 of Galaga is empty");
    assert_eq!(d.run("load before"), "load: Galaga has no such state yet");
    for line in ["save 0", "load 9", "save 200"] {
        assert!(d.run(line).ends_with(": a place from 1 to 8"), "{line}");
    }
    assert_eq!(d.run("save 1"), "Galaga is saved in place 1. load 1 goes back to it");
    // Whoever saves stays in the shell, whoever loads is in the game.
    assert!(d.world.guest.as_ref().unwrap().frozen && !d.world.on_screen);
    d.run("load 1");
    assert_eq!(d.world.started.last().unwrap(), "/open/Galaga/states/1");
    assert!(d.world.on_screen && !d.world.guest.as_ref().unwrap().frozen);
    d.world.freeze();

    // Another one by its name; it doesn't come to the front.
    d.run("run krak");
    d.world.freeze();
    assert_eq!(d.run("save 3 gal"), "Galaga is saved in place 3. load 3 goes back to it");
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Krakout");
    assert_eq!(d.run("save 2"), "Krakout is saved in place 2. load 2 goes back to it");
    assert_eq!(d.world.saved, [("Galaga".into(), 1), ("Galaga".into(), 3), ("Krakout".into(), 2)]);
    assert_eq!(d.run("save 3 nothing"), "save: nothing isn't open");
    assert!(d.run("load gal").contains('3') && !d.run("save").contains('3'));
    d.run("load 3 gal");
    assert_eq!(d.world.guest.as_ref().unwrap().title, "Galaga");
    d.world.freeze();

    // What can go wrong is said, and a script can ask for it.
    assert_eq!(d.run("load 7 2>/dev/null || echo empty"), "empty");
    d.world.room = 0;
    assert_eq!(d.run("save 1"), "save: Galaga isn't saved: the card is full");
    d.world.home = Where::Disk("T7".into());
    assert_eq!(d.run("save 1"), "save: Galaga isn't saved: the disk T7 is full");
    d.world.home = Where::Gone("T7".into());
    assert_eq!(d.run("save 1"), "save: Galaga isn't saved: Flyback's home, the disk T7, was pulled out");
}

#[test]
fn files_out_of_a_zip() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.room = 4 << 20;
    // Some of it doesn't get smaller, and more than is read or written at once.
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..700_000).map(|i| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); if i < 300_000 { (seed >> 24) as u8 & 0x7F } else { b'a' + (i / 1000 % 26) as u8 } }).collect();
    let whole = zip(&[("Read me.txt", b"hello"), ("dos/Disk.img", &noise), ("dos/sub/b.txt", b"b"), ("empty", b"")]);
    d.world.put("/home/My Games.zip", Kind::File, &whole);
    d.world.put("/999.zip", Kind::Game, &zip(&[("999-c1.c1", b"x"), ("999-c2.c2", b"x"), ("999-m1.m1", b"x"), ("999-p1.p1", b"x")]));
    assert_eq!(d.run("run /999.zip"), "run: /999.zip is a game for the Neo Geo and belongs into its folder: mv /999.zip /games/neogeo");
    assert_eq!(d.run("unzip -l 'My Games.zip'"), "     5  Read me.txt\n  683k  dos/Disk.img\n     1  dos/sub/b.txt\n     0  empty\n  683k  4 files");
    assert_eq!(d.run("unzip 'My Games.zip'"), "4 files, 683k");
    assert!(d.world.data("/home/dos/Disk.img").as_bytes() == noise);
    assert_eq!(["Read me.txt", "dos/sub/b.txt", "empty"].map(|n| d.world.data(&format!("/home/{n}"))), ["hello", "b", ""]);
    // Nothing is replaced without a word.
    d.world.put("/home/Read me.txt", Kind::File, b"mine");
    d.run("unzip 'My Games.zip' *.txt");
    assert!(d.shell.is_busy());
    d.shell.text("k");
    d.settle();
    d.shell.text("k");
    d.settle();
    assert_eq!((d.shell.is_busy(), d.world.data("/home/Read me.txt")), (false, "mine".into()));
    assert_eq!(d.run("unzip -o 'My Games.zip' 'read me.txt'"), "1 file, 5");
    assert_eq!(d.world.data("/home/Read me.txt"), "hello");
    // Elsewhere, and only some: by a folder, a last name, a pattern.
    assert_eq!(d.run("unzip 'My Games.zip' dos -d /home/new/deep"), "2 files, 683k");
    assert!(d.world.has("/home/new/deep/dos/Disk.img") && !d.world.has("/home/new/deep/empty"));
    assert_eq!(d.run("unzip 'My Games.zip' B.TXT *mpty -d some"), "2 files, 1");
    assert!(d.world.has("/home/some/dos/sub/b.txt") && d.world.has("/home/some/empty"));
    d.world.room = 100_000;
    for (line, says) in [
        ("unzip 'My Games.zip' nothing", "unzip: nothing isn't in it. -l lists what is"), ("unzip 'My Games.zip' -d x/y", "unzip: ~/x/y: needs 683k, there is room for 97k"),
        ("unzip", "unzip: which file? Use: unzip [-l] [-f] file.zip [name ...] [-d folder]"), ("unzip dos", "unzip: ~/dos: is a folder"), ("unzip 'Read me.txt'", "unzip: ~/Read me.txt: it isn't a .zip, or the end of it is missing"),
    ] {
        assert_eq!(d.run(line), says);
    }
    assert!(!d.world.has("/home/x"));
}

#[test]
fn a_zip_that_wants_harm() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.room = 4 << 20;
    for name in ["../up.txt", "/root.txt", "a/../../up.txt", "a\\..\\..\\up.txt", "a//b"] {
        d.world.put("/home/bad.zip", Kind::File, &zip(&[("good.txt", b"x"), (name, b"x")]));
        assert_eq!(d.run("unzip bad.zip"), "unzip: ~/bad.zip: a file in the .zip has a name that leads out of its folder, or none that a file can have");
        assert!(!d.world.has("/home/good.txt") && !d.world.has("/up.txt") && !d.world.has("/root.txt"));
    }
    // It would write over what it is read from.
    d.world.put("/home/bad.zip", Kind::File, &zip(&[("BAD.zip", b"x")]));
    assert_eq!(d.run("unzip -o bad.zip"), "unzip: ~/BAD.zip: is the .zip itself");
    // Damaged in the middle: what there is of it goes away, and the old one stays.
    let mut damaged = zip(&[("a.txt", b"fine"), ("b.txt", &b"0123456789abcdef".repeat(20_000))]);
    let at = damaged.windows(5).position(|w| w == b"b.txt").unwrap() + 40;
    damaged[at] ^= 0x55;
    d.world.put("/home/bad.zip", Kind::File, &damaged);
    d.world.put("/home/b.txt", Kind::File, b"old");
    let said = d.run("unzip -o bad.zip");
    assert!(said.starts_with("1 file done, then:") && said.contains("~/bad.zip: b.txt: the .zip is damaged"), "{said}");
    assert_eq!((d.world.data("/home/a.txt"), d.world.data("/home/b.txt")), ("fine".into(), "old".into()));
    assert!(!d.world.has("/home/b.txt.new~"));
}

/// The first start with a keyboard asks which one it is. With keys that are the same on all of them, or a pad; and nobody has to answer.
#[test]
fn asks_for_the_keyboard() {
    let desk = || {
        let mut w = Fake::new();
        w.values.insert("keyboard", Setting { value: 1, min: 1, max: 6, words: &[] });
        let mut d = Desk::new(w, "/", 40);
        d.shell.ask_keyboard();
        d.settle();
        assert!(d.last().contains("Which keyboard do you have?") && d.last().contains("German"), "{}", d.last());
        d
    };
    // Enter, or OK on a remote or a pad: German.
    let mut d = desk();
    d.push(Button::Ok);
    d.settle();
    assert_eq!((d.world.values["keyboard"].value, d.last().contains("The German one. keyboard ask asks again.")), (1, true), "{}", d.last());
    // To the right, then OK.
    let mut d = desk();
    d.push(Button::Right);
    d.push(Button::Ok);
    d.settle();
    assert_eq!(d.world.values["keyboard"].value, 2);
    // By its letter, which is where it is on all of them.
    for (usage, value) in [(0x0A, 1), (0x18, 2), (0x05, 3), (0x09, 4), (0x0C, 5), (0x16, 6)] {
        let mut d = desk();
        d.press(usage);
        d.settle();
        assert_eq!(d.world.values["keyboard"].value, value);
    }
    let mut d = desk();
    d.press(0x18);
    d.settle();
    assert!(!d.shell.is_busy());
    // Another line instead, Back, and a line from the network: all of them go on, and nothing was said about the keyboard.
    let mut d = desk();
    d.world.values.get_mut("keyboard").unwrap().value = 2;
    assert_eq!(d.run("echo 5"), "5");
    let mut d = desk();
    d.push(Button::Back);
    d.settle();
    assert_eq!(d.run("echo 6"), "6");
    let mut d = desk();
    d.world.values.get_mut("keyboard").unwrap().value = 2;
    assert!(d.shell.exec("echo 7"));
    d.settle();
    let heard = d.shell.hear();
    assert_eq!((heard.done, d.world.values["keyboard"].value), (Some(0), 2));
    // It isn't one of the lines from before, and can be asked for.
    assert!(!d.run("history").contains("keyboard"));
    d.shell.text("keyboard ask\n");
    d.settle();
    assert!(d.last().contains("Which keyboard"));
}

/// In the root only what is the user's is shown, and all of it to whoever asks for all.
#[test]
fn the_root_has_what_is_ones_own() {
    let mut world = Fake::new();
    for (path, kind) in [("/system", Kind::Folder), ("/tmp", Kind::Folder), ("/overlays", Kind::Folder), ("/config.txt", Kind::File), ("/kernelb.img", Kind::File), ("/start4.elf", Kind::File), ("/map.dat", Kind::File), ("/home/config.txt", Kind::File)] {
        world.put(path, kind, b"x");
    }
    let mut d = Desk::new(world, "/", 80);
    let said = d.run("ls");
    assert!(said.contains("games") && said.contains("map.dat"), "{said}");
    let aside = ["system", "tmp", "overlays", "config.txt", "kernelb.img", "start4.elf"];
    for line in ["ls", "ls /", "ls -l /", "tree -L 1 /", "cd /home; ls .."] {
        let said = d.run(line);
        assert!(!aside.iter().any(|a| said.contains(a)), "{line}: {said}");
    }
    let said = d.run("ls -a /");
    assert!(aside.iter().all(|a| said.contains(a)), "{said}");
    // Whoever names it gets it, and elsewhere such a name is one's own.
    assert!(d.run("ls /config.txt").contains("config.txt") && d.run("ls /home").contains("config.txt"));
    assert_eq!(d.run("cd /; for f in *.txt; do echo $f; done"), "config.txt");
}

/// Two in one line who write the same file. Behind its end both have their place; who begins it anew has it alone.
fn two_write(d: &mut Desk) {
    d.run("cd /home; seq 3000 > long");
    let busy = "~/both: is being written by the same line";
    for old in [false, true] {
        for line in ["cat long | tee both > both", "cat long | tee both | tee both | wc -l", "cat long | tee both | cat >> both", "cat long | tee -a both > both", "{ cat long; echo a > BOTH; } > both"] {
            d.run("rm -f both");
            if old {
                d.run("echo old > both");
            }
            let said = d.run(line);
            assert!(said.contains(busy), "{line}: {said}");
            assert_eq!(d.run("echo new > both; cat both"), "new", "{line}");
        }
        let long: String = (1..=3000).map(|i| format!("{i}\n")).collect();
        for (line, twice) in [("cat long | tee -a both >> both", true), ("{ cat long; ls nothing; } >> both 2>> both", false), ("{ cat long; echo a >> both; echo b; } >> both", false)] {
            d.run("rm -f both");
            let mut all = String::new();
            if old {
                d.run("echo old > both");
                all += "old\n";
            }
            assert_eq!(d.run(line), "", "{line}");
            let data = d.world.data("/home/both");
            // Pieces of one may be between those of the other: nothing is lost.
            let count = |text: &str| text.lines().filter(|l| l.parse::<u32>().is_ok()).count();
            assert!(data.starts_with(&all) && data.len() >= all.len() + long.len() * (1 + twice as usize), "{line}: {}", data.len());
            assert!(twice || count(&data) >= 2999, "{line}: {}", count(&data));
            assert!(!line.contains("ls") || data.contains("not found"), "{line}");
        }
    }
    d.run("rm -f new both long; true >> new");
    assert_eq!(d.world.data("/home/new"), "");
    d.run("echo a | tee new > /dev/null; echo b >> new; ls nothing 2>> new");
    assert_eq!(d.world.data("/home/new"), "a\nb\nls: ~/nothing: not found\n");
    d.run("rm new; cd -");
}
