//! Commands that aren't in the kernel but in Flyback's own program, `/apps/commands.app`: what people hear if it is missing or somebody else's, and that nothing is
//! left of a command that was stopped or has crashed. That they do what they should is tested with all others.

mod common;

use common::*;
use flyback_home::{Cell, Cells, Kind, Way};
use flyback_shell::errand::{Favour, pack::{Pack, Raw}, talk::{Ask, Say, State, Step, Tell}};

fn desk() -> Desk {
    let mut w = Fake::new();
    w.put("/home/a.txt", Kind::File, b"apple\nbanana\n");
    let mut d = Desk::new(w, "/home", 80);
    d.settle();
    d
}

/// Neither runs, and nobody is asked whether it may.
#[test]
fn only_beams_own() {
    let mut d = desk();
    d.world.commands = None;
    assert_eq!(d.run("ed a.txt"), "ed: commands.app is missing: update Flyback again, or copy the one of this Flyback into /apps");
    // Only ftp:// needs it: an address with http fails for its own reason.
    for command in ["curl", "wget"] {
        assert_eq!(d.run(&format!("{command} ftp://192.168.7.9/x")), format!("{command}: commands.app is missing: update Flyback again, or copy the one of this Flyback into /apps"));
        assert!(!d.run(&format!("{command} http://192.168.7.9/x")).contains("commands.app"), "{}", d.last());
    }
    d.world.commands = Some(commands_app());
    d.world.ours = false;
    assert_eq!(d.run("ed a.txt"), "ed: commands.app isn't the one of this Flyback: update Flyback again, or copy the one of this Flyback into /apps");
    d.world.commands = Some(b"BEAMAPP but damaged".into());
    assert!(d.run("ed a.txt").starts_with("ed: commands.app can't be used ("), "{}", d.last());
    assert_eq!(d.world.begun.len(), 0);
    // Once it was looked at it is kept, but not for one that has changed since.
    d.world.commands = Some(commands_app());
    d.world.ours = true;
    assert_eq!(d.run("printf '1p\\n' | ed -s a.txt"), "apple");
    d.world.ours = false;
    assert_eq!(d.run("printf '2p\\n' | ed -s a.txt"), "banana");
    d.world.commands.as_mut().unwrap().push(0);
    assert!(d.run("printf '2p\\n' | ed -s a.txt").contains("can't be used"), "{}", d.last());
}

/// A program that somebody runs by its path is a stranger, also if it is this one: it isn't kept as ours.
#[test]
fn a_stranger_stays_one() {
    let mut d = desk();
    d.world.ours = false;
    d.run("/apps/commands.app");
    assert!(d.run("printf '1p\\n' | ed -s a.txt").contains("isn't the one of this Flyback"), "{}", d.last());
}

/// One of a Flyback that spoke with it in another way.
#[test]
fn an_old_one_says_so() {
    let mut d = desk();
    d.world.meddles = Some(Box::new(|bytes| {
        let mut say = Say::whole(bytes).unwrap();
        if let Some((Ask::Job(version), _)) = &mut say.ask {
            *version -= 1;
            *bytes = say.packed();
        }
    }));
    assert_eq!(d.run("printf '1p\\n' | ed -s a.txt"), "ed: commands.app is of another Flyback: update Flyback again, or copy the one of this Flyback into /apps");
    d.world.meddles = None;
    assert!(d.world.tools.is_empty());
}

/// The words go where those of all commands go, and what they stand for stays.
#[test]
fn as_if_it_were_built_in() {
    let mut d = desk();
    assert_eq!(d.run("printf '1p\\nq\\n' | ed -s a.txt | tr a-z A-Z"), "APPLE");
    assert_eq!(d.run("printf 'zz\\n' | ed -s a.txt > said; echo $?; cat said"), "1\n?");
    assert_eq!(d.run("x=$(printf '$p\\n' | ed -s a.txt); echo [$x]"), "[banana]");
    assert_eq!(d.run("for i in 1 2 3; do printf \"$i\"p'\\n' | ed -s a.txt; done"), "apple\nbanana\n?");
    // Without the end of the last line, too.
    for line in ["printf '1d\\nw b.txt' | ed -s a.txt", "printf '1d\\nw b.txt' > s.ed; ed -s a.txt < s.ed"] {
        d.run(&format!("rm -f b.txt; {line}"));
        assert_eq!(d.world.data("/home/b.txt"), "banana\n", "{line}");
    }
    // Two of them in one line, and the file that one of them reads.
    assert_eq!(d.run("printf '1p\\n' | ed -s a.txt | ed -s a.txt"), "?");
    assert!(d.world.tools.is_empty());
}

/// Whatever it says instead of what it should: the command ends with a word about it, and the line is free.
#[test]
fn gone_mad() {
    for (at, new) in [(1, &b""[..]), (1, &[255; 40]), (3, &[0; 5]), (2, &[9; 9])] {
        let mut d = desk();
        let mut n = 0;
        d.world.meddles = Some(Box::new(move |bytes| {
            n += 1;
            if n == at {
                *bytes = new.into();
            }
        }));
        assert_eq!(d.run("printf '1p\\nw b.txt\\n' | ed -s a.txt"), "ed: commands.app says what it shouldn't", "{at}");
        d.world.meddles = None;
        assert!(d.world.tools.is_empty());
        assert_eq!(d.run("echo ok"), "ok");
    }
}

/// What it asks for where a stranger's words may have led it. The keys of this device are nobody's business there, a file that the line writes stays that one's, and lines
/// into the network are only its own.
#[test]
fn not_its_business() {
    let ask = |command: &str, ask: Ask| {
        let mut d = desk();
        ["/ssh", "/system", "/system/ssh"].into_iter().for_each(|f| d.world.put(f, Kind::Folder, b""));
        let mut asks = Some(ask);
        d.world.meddles = Some(Box::new(move |bytes| {
            let mut say = Say::whole(bytes).unwrap();
            if !matches!(say.ask, Some((Ask::Job(_), _))) && let Some(ask) = asks.take() {
                (say.ask, say.step) = (Some((ask, true)), Step::Works { us: 0 });
                *bytes = say.packed();
            }
        }));
        (d.run(command), d)
    };
    let write = |path: &str| Ask::Write { path: path.into(), from: 0, data: Raw(b"mine".into()) };
    for path in ["/system/ssh/authorized_keys", "/SYSTEM/ssh/authorized_keys", "system/ssh/authorized_keys", "/home/../system/ssh/authorized_keys", "/ssh/authorized_keys"] {
        let (_, d) = ask("finger kim@192.168.7.9", write(path));
        assert!(!d.world.has("/ssh/authorized_keys") && !d.world.has("/system/ssh/authorized_keys"), "{path}");
    }
    // Each command may do what its own code does; `ed` only with files that somebody has named.
    let (asks, saves, keeps, near) = ("finger kim@192.168.7.9", "gopher 192.168.7.9", "irc 192.168.7.9", "printf p | ed -s a.txt");
    for (command, path, may) in [
        (asks, "/home/new", false), (saves, "/home/new", true), (keeps, "/home/new", false), (near, "/home/new", false), ("printf p | ed -s new", "/home/new", true), (keeps, "/home/irc.txt", true), (keeps, "/home/irc.txt.new~", true),
        (keeps, "/home/gopher.txt", false), (saves, "/home/autoexec.sh", false), (saves, "/home/AUTOEXEC.sh.", false), (saves, "/home/bin/ls", false), (saves, "/config.txt", false),
        (saves, "/apps/commands.app", false), (saves, "/kernel8.img", false), (saves, "/home/AUTOEX~1.SH", false), (saves, "/usb/1/kernel8.img", false), ("ftp 192.168.7.9", "/home/autoexec.sh", false),
    ] {
        let (_, d) = ask(command, write(path));
        assert_eq!(d.world.has(path), may, "{command}: {path}");
    }
    // No holes, and nothing behind a file that is gone.
    for (path, from, ends) in [("/home/a.txt", 5, "apple\nbanana\n"), ("/home/a.txt", u64::MAX, "apple\nbanana\n"), ("/home/a.txt", 13, "apple\nbanana\nmine")] {
        let (_, d) = ask(near, Ask::Write { path: path.into(), from, data: Raw(b"mine".into()) });
        assert_eq!(d.world.data(path), ends, "{from}");
    }
    assert!(!ask("printf p | ed -s none", Ask::Write { path: "/home/none".into(), from: 4, data: Raw(b"mine".into()) }).1.world.has("/home/none"));
    // Who is there already may name it, and stands for it.
    let (_, d) = ask("mkdir -p bin; cd bin; gopher 192.168.7.9", write("/home/bin/new"));
    assert!(d.world.has("/home/bin/new"));
    let gone = |command: &str, ask_for: Ask| !ask(command, ask_for).1.world.has("/home/a.txt");
    let away = || Ask::Remove("/home/a.txt".into());
    assert!(!gone(asks, away()) && !gone(saves, away()) && !gone(keeps, away()) && gone(near, away()));
    assert!(!gone(saves, Ask::Rename("/home/a.txt".into(), "/home/x".into())));
    let strange = |command: &str, ask_for: Ask| ask(command, ask_for).0.contains("says what it shouldn't");
    let to = "192.168.7.9:70".parse().unwrap();
    assert!(strange(near, Ask::Open(Way::Tcp(to))) && strange(saves, Ask::Open(Way::Listen(70))) && strange(saves, Ask::Open(Way::Private { to, host: "x".into() })) && strange(asks, Ask::Open(Way::Trust { to, host: "x".into() })));
    for path in ["/home/a.txt", "/tmp/gopher", "/tmp/gopher.sh", "/tmp/gopher/x.png", "/tmp/gopher.png/../../home/x.png"] {
        assert!(strange(saves, Ask::Favour(Favour::Launch(path.into()))) && strange(saves, Ask::Favour(Favour::Edit(path.into()))), "{path}");
    }
    // What it calls unfinished the shell removes if the line is stopped.
    let mut d = desk();
    let mut first = true;
    d.world.meddles = Some(Box::new(move |bytes| {
        let mut say = Say::whole(bytes).unwrap();
        if !matches!(say.ask, Some((Ask::Job(_), _))) && core::mem::take(&mut first) {
            (say.state, say.step) = (Some(State { unfinished: vec!["/home/a.txt".into()], ..State::default() }), Step::Ends(Err("over".into())));
            *bytes = say.packed();
        }
    }));
    d.run("printf p | ed -s a.txt");
    assert!(d.world.has("/home/a.txt"));
    // But what it has begun to write goes.
    for unfinished in [false, true] {
        let mut d = desk();
        let mut n = 0;
        d.world.meddles = Some(Box::new(move |bytes| {
            let mut say = Say::whole(bytes).unwrap();
            if !matches!(say.ask, Some((Ask::Job(_), _))) {
                n += 1;
                let half = String::from("/home/half");
                (say.state, say.ask, say.step) = match n {
                    1 => (None, Some((Ask::Write { path: half, from: 0, data: Raw(b"x".into()) }, true)), Step::Works { us: 0 }),
                    _ => (Some(State { unfinished: if unfinished { vec![half] } else { Vec::new() }, ..State::default() }), None, Step::Ends(Ok(()))),
                };
                *bytes = say.packed();
            }
        }));
        d.run("printf p | ed -s half");
        assert_eq!(d.world.has("/home/half"), !unfinished);
    }
    // The line itself writes there.
    let mut d = desk();
    d.run("printf '1p\\nw out\\n2p\\n' | ed -s a.txt > out");
    assert_eq!(d.world.data("/home/out"), "apple\n?\nbanana\n");
    for ask_for in [Ask::Close(1), Ask::Stage(7), Ask::Finish(0), Ask::Turn { line: 3, out: Raw(Vec::new()), most: 1 }, Ask::Job(1), Ask::Job(9)] {
        assert_eq!(ask("printf p | ed -s a.txt", ask_for.clone()).0, "ed: commands.app says what it shouldn't", "{ask_for:?}");
    }
    let cells = |columns, rows, n| Tell::Cells(Cells { columns, rows, cells: vec![Cell { letter: 'a', ink: 0, paper: 0, underline: false, blink: false }; n], ..Cells::default() });
    for (tell, good) in [(cells(40, 25, 1000), true), (cells(40, 25, 999), false), (cells(1000, 1, 1000), false), (cells(usize::MAX, 2, 0), false)] {
        let mut d = desk();
        let mut tell = Some(tell);
        d.world.meddles = Some(Box::new(move |bytes| {
            let mut say = Say::whole(bytes).unwrap();
            say.tells.extend(tell.take());
            *bytes = say.packed();
        }));
        assert_eq!(d.run("gopher 192.168.7.9").contains("shouldn't"), !good);
    }
}

/// Stopped in the middle: the line is free again, and nothing of it is left.
#[test]
fn stopped() {
    let mut d = desk();
    d.run("ed a.txt");
    assert_eq!(d.world.tools.len(), 1);
    d.shell.button(flyback_shell::Button::Back, true);
    d.shell.button(flyback_shell::Button::Back, false);
    d.settle();
    for (key, down) in [(0xE0, true), (6, true), (6, false), (0xE0, false)] {
        d.shell.key(key, down);
    }
    d.settle();
    assert!(d.world.tools.is_empty());
    assert_eq!(d.run("echo ok"), "ok");
}

/// As large as `ed` takes them: more than goes over the border at once.
#[test]
fn large_ones() {
    let mut d = desk();
    let all: String = (0..19_000).map(|i| format!("{i:05} {}\n", "x".repeat(94))).collect();
    d.world.put("/home/big", Kind::File, all.as_bytes());
    let settled = |d: &mut Desk, line: &str| {
        d.run(line);
        (0..400).for_each(|_| d.settle());
        d.last()
    };
    let len = all.len().to_string();
    assert_eq!(settled(&mut d, "printf ',p\\n' | ed -s big | wc -c").trim(), len);
    d.world.put("/home/d", Kind::File, format!("--- big\n+++ big\n@@ -19000 +19000 @@\n-{}\n+last\n", all.lines().last().unwrap()).as_bytes());
    settled(&mut d, "patch big d; tail -n 1 big; wc -l big");
    assert!(d.last().contains("last") && d.last().contains("19000"), "{}", d.last());
    d.world.put("/home/big", Kind::File, all.as_bytes());
    settled(&mut d, "ed big");
    for line in ["$s/.*/last/", "1s/.*/first/", "2d"] {
        settled(&mut d, line);
    }
    for (key, down) in [(0xE0, true), (6, true), (6, false), (0xE0, false)] {
        d.shell.key(key, down);
    }
    settled(&mut d, "clip > saved; wc -c saved; head -n 2 saved; tail -n 1 saved");
    let saved = d.world.data("/home/saved");
    assert_eq!((saved.len(), saved.lines().next(), saved.lines().last()), (all.len() - 101 - 95 - 96, Some("first"), Some("last")));
    assert!(saved.lines().nth(1).unwrap().starts_with("00002 "));
}

/// In the network they write beside the place, and the new file gets its name when it is whole.
#[test]
fn onto_a_share() {
    let mut d = desk();
    d.world.put("/net", Kind::Folder, b"");
    d.world.put("/net/pub", Kind::Folder, b"");
    d.run("cd /net/pub");
    for _ in 0..2 {
        assert_eq!(d.run("printf '1d\\nw b.txt\\n' | ed -s /home/a.txt; cat b.txt"), "banana");
        assert_eq!(d.run("printf 'b.txt\\n' | cpio -o -F all.cpio > said; cpio -t < all.cpio 2> /dev/null"), "b.txt");
        assert_eq!(d.run("mkdir -p out; cpio -iu -D out < all.cpio > said; cat out/b.txt"), "banana");
        d.world.put("/net/pub/d", Kind::File, b"--- /dev/null\n+++ c.txt\n@@ -0,0 +1 @@\n+cherry\n");
        d.run("rm -f c.txt; patch < d");
        let said = d.last();
        assert!(d.world.has("/net/pub/c.txt") && d.world.data("/net/pub/c.txt") == "cherry\n", "{said}");
    }
    assert!(!d.world.nodes.keys().any(|p| p.contains(".new")), "{:?}", d.world.nodes.keys());
}
