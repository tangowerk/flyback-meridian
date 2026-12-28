//! Every command, in a world that answers late.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Kind, Part};
use luneo_beam_shell::Button;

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
    assert_eq!(d.run("cd list.txt"), "/games/list.txt: not a folder");
    assert_eq!(d.run("cd nowhere"), "/games/nowhere: not found");
    assert_eq!(d.run("ls c64/*.crt"), "[Hessian.crt (1.9k)]");
    assert_eq!(d.run("ls *.x"), "*.x: nothing fits");
    assert_eq!(d.run("ls list.txt"), "list.txt (27)");
    assert!(d.run("ls -l").contains("list.txt  27  2026-12-27 22:00"));
    assert_eq!(d.run("ls -x"), "ls: there is no -x. Use: ls [-l] [folder ...]");
    assert_eq!(d.run("mkdir \"Neue Töne\""), "");
    assert!(d.world.has("/games/Neue Töne"));
    assert_eq!(d.run("mkdir c64"), "/games/c64: exists already");
    assert_eq!(d.run("df"), "1.0G free of 30G");
}

#[test]
fn texts() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert_eq!(d.run("cat notes.txt"), "one\ntwo words\nthree\nfour\nfünf");
    assert_eq!(d.run("cat \"ein brief.txt\""), "Schöne Grüße");
    assert_eq!(d.run("cat /games/list.txt"), "galaga 3\ngiana 1\nHESSIAN 2");
    assert_eq!(d.run("head 2 notes.txt"), "one\ntwo words");
    assert_eq!(d.run("tail -2 notes.txt"), "four\nfünf");
    assert_eq!(d.run("from 4 notes.txt"), "four\nfünf");
    assert_eq!(d.run("cat notes.txt | from 2 | head 1"), "two words");
    assert_eq!(d.run("grep T notes.txt"), "two words\nthree");
    assert_eq!(d.run("grep -v t notes.txt"), "one\nfour\nfünf");
    assert_eq!(d.run("grep xyz notes.txt"), "nothing found");
    assert_eq!(d.run("sort notes.txt"), "four\nfünf\none\nthree\ntwo words");
    assert_eq!(d.run("cat notes.txt | sort -r | tail 1"), "four");
    assert_eq!(d.run("wc notes.txt"), "5 lines  6 words  30 bytes");
    assert_eq!(d.run("echo hello  'a | b'"), "hello a | b");
    assert_eq!(d.run("cat ."), "~: is a folder");
    assert_eq!(d.run("cat"), "cat: which file? Use: cat file ...");
    assert_eq!(d.run("wc notes.txt \"Ein Brief.txt\" | grep line"), "5 lines  7 words  46 bytes");
    assert_eq!(d.run("notes.txt"), "one\ntwo words\nthree\nfour\nfünf");
}

#[test]
fn bytes() {
    let mut d = guest();
    d.columns = 40;
    d.run("clear");
    assert_eq!(d.run("hex /c64/memory | from $0400 | head 2"), "0400 13 03 0f 12 05 20 34 32 SCORE 42\n0408 00 00 00 00 00 00 00 00 ........");
    d.columns = 80;
    assert_eq!(d.run("hex ~/notes.txt | head 1"), "0000  6f 6e 65 0a 74 77 6f 20  77 6f 72 64 73 0a 74 68  one.two words.th");
    assert_eq!(d.run("echo AB | hex"), format!("0000  41 42 0a {}AB.", " ".repeat(5 * 3 + 1 + 8 * 3 + 1)));
    // It went straight to the address.
    d.world.asked = 0;
    d.run("hex /c64/memory | from $f000 | head 1");
    assert!(d.world.asked < 40, "{}", d.world.asked);
    assert_eq!(d.run("cat /c64/memory"), "This isn't a text.\n<Show its bytes>");
    d.shell.button(Button::Up, true);
    d.shell.button(Button::Ok, true);
    d.settle();
    assert!(d.last().starts_with("0000  00 00"));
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
    d.run("cat notes.txt nothing > new");
    assert!(!d.world.has("/home/new"));
    d.run("grep xyz notes.txt > empty");
    assert_eq!(d.world.data("/home/empty"), "");
    assert_eq!(d.run("sort notes.txt > NOTES.txt"), "~/notes.txt: is being read by the same line");
    assert_eq!(d.run("cat notes.txt >> notes.txt"), "~/notes.txt: is being read by the same line");
    assert_eq!(d.run("echo a > saves"), "~/saves: is a folder");
    assert_eq!(d.run("echo a > x/y"), "~/x/y: not found");
    d.world.put("/home/long", Kind::File, "0123456789abcde\n".repeat(5000).as_bytes());
    d.run("cat long | grep A > long2");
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
    assert_eq!(d.run("cp all all/x"), "~/all: can't go into itself");
    assert_eq!(d.run("cp notes.txt ."), "~/notes.txt: is the same file");
    assert_eq!(d.run("cp notes.txt new/"), "~/new: not found");
    assert_eq!(d.run("cp *.txt nowhere"), "~/nowhere: not found");
    assert_eq!(d.run("cp notes.txt"), "cp: where to? Use: cp from ... to");
    assert_eq!(d.run("ls /games/c64 | grep g | cp saves"), "2 files");
    assert!(d.world.has("/home/saves/galaga.d64"));
    d.world.put("/home/empty", Kind::File, b"");
    assert_eq!(d.run("cp empty empty2"), "1 file");
    assert_eq!(d.world.data("/home/empty2"), "");
}

#[test]
fn faults_of_the_card() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/big", Kind::File, &[b'x'; 100_000]);
    d.world.room = 50_000;
    assert_eq!(d.run("cp big big2"), "~/big2: the card is full");
    assert!(!d.world.has("/home/big2"), "half a file stayed");
    assert_eq!(d.run("cat big > big3"), "~/big3: the card is full");
    assert!(!d.world.has("/home/big3"));
    d.world.room = 1 << 30;
    d.world.broken = Some("/games/c64/krakout.d64".into());
    let said = d.run("cp /games/c64 saves");
    assert_eq!(said, "3 files done, then:\n/games/c64/Krakout.d64: the card can't be read");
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
    for line in ["cp -f new file", "cat new > file", "cat new | head 99999 > FILE", "mv -f new file", "{ cat new; } > file"] {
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
    assert_eq!(d.run("seq 5000 | tail 1000 | wc -l"), "1000");
    assert_eq!(d.run("seq 5000 | tail 1000 | tail 1"), "5000");
}

#[test]
fn a_fault_keeps_the_old_one() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    let old = d.world.data("/home/notes.txt");
    d.world.put("/home/big", Kind::File, &[b'x'; 100_000]);
    d.world.room = 50_000;
    assert_eq!(d.run("cp -f big notes.txt"), "~/notes.txt: the card is full");
    d.world.room = 50_000;
    assert_eq!(d.run("cat big > notes.txt"), "~/notes.txt: the card is full");
    d.world.room = 1 << 30;
    d.run("cat big nothing > notes.txt");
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
    assert_eq!(d.run("mv /games /games/c64"), "/games: can't go into itself");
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
    assert_eq!(d.run("rm /games/c64"), "/games/c64: is a folder. rm -r removes it and all in it");
    assert_eq!(d.run("rm *.d64"), "Remove these 3 files?\n<Remove> <Keep>");
    // Another line means no.
    assert_eq!(d.run("echo no"), "no");
    assert_eq!(d.run("rm -rf ."), "5 removed");
    assert_eq!(d.shell.folder(), "/games");
    assert_eq!(d.run("rm -r /"), "/: can't be changed");
    assert_eq!(d.run("rm nothing"), "/games/nothing: not found");
    assert_eq!(d.run("rm -f nothing"), "");
}

#[test]
fn games_are_found_from_anywhere() {
    let mut d = Desk::new(Fake::new(), "/", 80);
    assert_eq!(d.run("run nothing"), "/nothing: not found");
    assert_eq!(d.run("run g"), "g: 2 games start like this");
    assert_eq!(d.run("run galaga"), "(Galaga: running)");
}

#[test]
fn games() {
    let mut d = Desk::new(Fake::new(), "/games/c64", 80);
    assert_eq!(d.run("go"), "go: no game is frozen");
    assert_eq!(d.run("stop"), "stop: no game is running");
    assert_eq!(d.run("run g"), "g: 2 games start like this");
    assert_eq!(d.run("run ../list.txt"), "/games/list.txt: isn't a game or a state");
    assert_eq!(d.run("run gia"), "(Giana Sisters: running)");
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    assert_eq!(d.last(), "(Giana Sisters: frozen / Enter goes on)");
    assert_eq!(d.focus().as_deref(), Some("Giana Sisters"));
    d.press(0x28);
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    d.run("go");
    assert!(d.world.on_screen);
    d.world.freeze();
    d.settle();
    // It came down to the end, and what was above is a picture now.
    let guests: Vec<bool> = d.shell.transcript().blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Guest { still, .. } = p { Some(still.is_some()) } else { None }).collect();
    assert_eq!(guests, [true, false]);
    d.run("ls | grep kra | run");
    assert_eq!(d.last(), "(Krakout: running)");
    d.world.freeze();
    d.settle();
    assert_eq!(d.run("stop"), "Krakout ended. Its state is kept.");
    let t = d.shell.transcript();
    assert!(t.blocks.iter().flat_map(|b| &b.parts).all(|p| !matches!(p, Part::Guest { still: None, .. })));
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
    assert_eq!(d.run("set | wc"), "3 lines  9 words  42 bytes");
    assert_eq!(d.run("set nothing"), "nothing: no such setting. set shows them all");
}

#[test]
fn entries_stay_entries() {
    let mut d = Desk::new(Fake::new(), "/games", 80);
    assert_eq!(d.run("ls c64 | grep gal"), "[Galaga.d64 (1.9k)]");
    assert_eq!(d.run("ls c64 | sort -r | head 2"), "[Überfall.d64 (1.9k), Krakout.d64 (1.9k)]");
    assert_eq!(d.run("ls c64 | sort size | tail 1"), "[Giana Sisters.d64 (1.9k)]");
    assert_eq!(d.run("ls c64 | from 5"), "[Überfall.d64 (1.9k)]");
    assert_eq!(d.run("ls c64 | wc"), "5 entries  9.8k");
    assert_eq!(d.run("ls | rm"), "/games/c64: is a folder. rm -r removes it and all in it");
    assert_eq!(d.run("echo a | rm"), "rm: takes files out of a pipe, not text");
}

#[test]
fn the_rest() {
    let mut d = desk();
    assert_eq!(d.run("date"), "2026-12-28 00:00 UTC");
    for command in ["ls", "cd", "pwd", "cat", "hex", "head", "tail", "from", "grep", "sort", "wc", "echo", "cp", "mv", "rm", "mkdir", "df", "run", "go", "stop", "set", "date", "clear", "help"] {
        assert!(d.run("help").contains(&format!("\n{command} ")) || command == "ls", "{command}");
        assert!(d.run(&format!("help {command}")).starts_with(command));
    }
    assert_eq!(d.run("foo"), "foo: no such command. help shows them all");
    assert_eq!(d.run("ls }; fi"), "fi without if");
    d.run("clear");
    assert!(d.shell.transcript().blocks.is_empty());
}

#[test]
fn stopping() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    d.world.put("/home/big", Kind::File, &[b'x'; 1_000_000]);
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
    assert!(d.run("cat long").ends_with("\n500\nThere is more.\n<More> <Enough>"));
    d.press(0x28);
    assert!(d.last().ends_with("\n1000\nThere is more.\n<More> <Enough>"));
    d.shell.text("e");
    d.settle();
    assert!(!d.shell.is_busy());
    assert_eq!(d.run("cat long | sort | head 3"), "1\n10\n100");
    assert_eq!(d.run("tail 1 long"), "5000");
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
    assert!(d.run("disk 2").contains("no game is running"));
    let mut d = guest();
    assert!(d.run("disk").contains("nothing to change"));
    d.world.disks = Some((0, 3));
    assert_eq!(d.run("disk"), "Disk 1 of 3");
    assert_eq!(d.run("disk 3"), "Disk 3 of 3 is in the drive");
    assert_eq!(d.world.disks, Some((2, 3)));
    for bad in ["disk 4", "disk 0", "disk x"] {
        assert!(d.run(bad).contains("a number from 1 to 3"), "{bad}");
    }
    assert_eq!(d.run("disk"), "Disk 3 of 3");
}
