//! What a line does that runs for Stan without anybody having been asked (crates/shell/src/guard.rs), whatever was thought of it before.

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
