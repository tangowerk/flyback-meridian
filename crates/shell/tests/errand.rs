//! Commands that aren't in the kernel but in Beam's own program, `/apps/commands.app`: what people hear if it is missing or somebody else's, and that nothing is
//! left of a command that was stopped or has crashed. That they do what they should is tested with all others.

mod common;

use common::*;
use luneo_beam_home::{Cell, Cells, Kind};
use luneo_beam_shell::errand::{pack::{Pack, Raw}, talk::{Ask, Say, Step, Tell}};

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
    assert_eq!(d.run("ed a.txt"), "ed: commands.app is missing. It comes with every update of Beam, and belongs into /apps");
    d.world.commands = Some(commands_app());
    d.world.ours = false;
    assert_eq!(d.run("ed a.txt"), "ed: commands.app isn't the one of this Beam. It comes with every update of Beam, and belongs into /apps");
    d.world.commands = Some(b"BEAMAPP but damaged".into());
    assert!(d.run("ed a.txt").starts_with("ed: commands.app can't be used: "), "{}", d.last());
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
    assert!(d.run("printf '1p\\n' | ed -s a.txt").contains("isn't the one of this Beam"), "{}", d.last());
}

/// The words go where those of all commands go, and what they stand for stays.
#[test]
fn as_if_it_were_built_in() {
    let mut d = desk();
    assert_eq!(d.run("printf '1p\\nq\\n' | ed -s a.txt | tr a-z A-Z"), "APPLE");
    assert_eq!(d.run("printf 'zz\\n' | ed -s a.txt > said; echo $?; cat said"), "1\n?");
    assert_eq!(d.run("x=$(printf '$p\\n' | ed -s a.txt); echo [$x]"), "[banana]");
    assert_eq!(d.run("for i in 1 2 3; do printf \"$i\"p'\\n' | ed -s a.txt; done"), "apple\nbanana\n?");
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
    let (_, d) = ask("finger kim@192.168.7.9", write("/home/new"));
    assert!(d.world.has("/home/new"));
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
        assert_eq!(d.run("printf '1p\\n' | ed -s a.txt").contains("shouldn't"), !good);
    }
}

/// Stopped in the middle: the line is free again, and nothing of it is left.
#[test]
fn stopped() {
    let mut d = desk();
    d.run("ed a.txt");
    assert_eq!(d.world.tools.len(), 1);
    d.shell.button(luneo_beam_shell::Button::Back, true);
    d.shell.button(luneo_beam_shell::Button::Back, false);
    d.settle();
    for (key, down) in [(0xE0, true), (6, true), (6, false), (0xE0, false)] {
        d.shell.key(key, down);
    }
    d.settle();
    assert!(d.world.tools.is_empty());
    assert_eq!(d.run("echo ok"), "ok");
}
