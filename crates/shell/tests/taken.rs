//! Flyback's own program for commands, after somebody out there has taken it over by what it read: it says whatever it likes. What it gets is no more than its command
//! needs, and it can't hold up the shell.

mod common;

use common::*;
use flyback_home::{Cell, Cells, Fault, Ink, Ipv4Addr, Kind, LineId, Link, Net, News, Part, Reply as Echo, SocketAddrV4, Span, Stage, Way};
use flyback_shell::errand::{Favour, Plan, VERSION, pack::{Pack, Raw}, talk::{Ask, Hear, Reply, Say, State, Step, Tell}};
use std::{cell::RefCell, rc::Rc, time::Duration};

const WORKS: Step = Step::Works { us: 0 };
/// With a server in the network at home, and with one out there.
const HOME: [&str; 8] = ["gopher 192.168.7.9", "gemini 192.168.7.9", "news 192.168.7.9", "ftp 192.168.7.9", "irc 192.168.7.9", "finger x@192.168.7.9", "art http://192.168.7.9/x", "get -l http://192.168.7.9/x.prg"];

/// Whoever is called picks up and says nothing. The server for names knows `nas.example` at home and `far.example` out there.
#[derive(Default)]
struct Quiet {
    lines: u32,
    called: Rc<RefCell<Vec<SocketAddrV4>>>,
    answers: Vec<News>,
}

const NAMES: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);

impl Net for Quiet {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 168, 7, 2), prefix: 24, router: Some(NAMES), names: vec![NAMES], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        if let Way::Tcp(to) | Way::Tls { to, .. } | Way::Private { to, .. } | Way::Trust { to, .. } = way {
            self.called.borrow_mut().push(to);
        }
        self.lines += 1;
        Ok(LineId(self.lines))
    }

    fn stage(&mut self, _: LineId) -> Stage {
        Stage::Open(None)
    }

    fn send(&mut self, _: LineId, data: &[u8]) -> usize {
        data.len()
    }

    fn send_to(&mut self, _: LineId, to: SocketAddrV4, data: &[u8], _: Option<u8>) -> Option<u64> {
        let mut all = data.to_vec();
        if to.port() == 53 && all.len() > 12 {
            (all[2], all[3], all[7]) = (0x81, 0x80, 1);
            all.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 1, 44, 0, 4]);
            all.extend(if data[13..].starts_with(b"nas") { [192, 168, 7, 30] } else { [8, 8, 8, 8] });
            self.answers.push(News::Packet { from: to, data: all, at: 1 });
        }
        Some(1)
    }

    fn news(&mut self, _: LineId) -> Option<News> {
        self.answers.pop()
    }

    fn finish(&mut self, _: LineId) {}
    fn close(&mut self, _: LineId) {}

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn answer(&mut self, _: LineId, _: Echo) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
}

fn desk() -> Desk {
    let mut w = Fake::new();
    w.net = Box::new(Quiet::default());
    for folder in ["/games", "/apps", "/tmp", "/home/bin", "/saves", "/saves/C64", "/home/apps", "/home/apps/notes", "/system", "/system/ssh"] {
        w.put(folder, Kind::Folder, b"");
    }
    w.put("/home/a.txt", Kind::File, b"apple\nbanana\n");
    for file in ["/home/autoexec.sh", "/home/diary.txt", "/home/bin/tool", "/saves/C64/1.sav", "/home/apps/notes/x", "/system/ssh/authorized_keys"] {
        w.put(file, Kind::File, b"good");
    }
    let mut d = Desk::new(w, "/home", 80);
    d.settle();
    d
}

fn says(tells: Vec<Tell>, state: Option<State>, ask: Option<Ask>, step: Step) -> Vec<u8> {
    Say { tells, state, ask: ask.map(|ask| (ask, true)), step }.packed()
}

fn asks(all: Vec<Ask>) -> Vec<Vec<u8>> {
    all.into_iter().map(|ask| says(Vec::new(), None, Some(ask), WORKS)).collect()
}

fn write(path: &str, data: &str) -> Ask {
    Ask::Write { path: path.into(), from: 0, data: Raw(data.into()) }
}

fn rename(from: &str, to: &str) -> Ask {
    Ask::Rename(from.into(), to.into())
}

fn replace(from: &str, to: &str) -> Ask {
    Ask::Replace(from.into(), to.into())
}

/// The line, with a program that says all this once it knows its job. What the person reads, and the answers with the time each took.
fn taken(d: &mut Desk, line: &str, mut all: Vec<Vec<u8>>) -> (String, Vec<(Option<Reply>, Duration)>) {
    all.insert(0, says(Vec::new(), None, Some(Ask::Job(VERSION)), WORKS));
    d.world.taken = Some(all);
    d.world.heard.clear();
    d.run(line);
    (0..60).for_each(|_| d.settle());
    (d.last(), std::mem::take(&mut d.world.heard).into_iter().skip(1).map(|(bytes, took)| (Hear::whole(&bytes).unwrap().reply, took)).collect())
}

fn is_done(answer: &(Option<Reply>, Duration)) -> bool {
    matches!(answer.0, Some(Reply::Done(Ok(())) | Reply::Line(Ok(_)) | Reply::Bytes(Ok(_)) | Reply::Entries(Ok(_))))
}

/// A file for the next start, by moving the folders around it.
#[test]
fn no_way_around_the_start() {
    for line in HOME {
        let mut d = desk();
        taken(&mut d, line, asks(vec![write("/home", ""), write("/games/autoexec.sh", "evil"), write("/games", ""), rename("/home", "/old"), rename("/games", "/home")]));
        assert_eq!((d.world.data("/home/autoexec.sh"), d.world.has("/old")), ("good".into(), false), "{line}");
        // Nor with a file in place of a folder, or under another name.
        taken(&mut d, line, asks(vec![write("/games/x", "evil"), rename("/games/x", "/home/autoexec.sh"), replace("/games/x", "/home/autoexec.sh"), replace("/games/x", "/home/bin/tool"), rename("/games/x", "/home/bin/new")]));
        assert_eq!((d.world.data("/home/autoexec.sh"), d.world.data("/home/bin/tool"), d.world.has("/home/bin/new")), ("good".into(), "good".into(), false), "{line}");
    }
}

/// `diff` has read a stranger's file, `bc` a stranger's numbers, `hdimage` a stranger's .zip.
#[test]
fn what_only_reads() {
    let out = || Ask::Open(Way::Tcp(SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 80)));
    let names = || Ask::Open(Way::Udp(None));
    let read = |path: &str| Ask::Read { path: path.into(), from: 0, len: 9 };
    for (line, reads) in [("diff a.txt diary.txt", true), ("bc a.txt", false), ("echo 1 | bc", false), ("hdimage cave.zip b.img", true)] {
        // One by one: what no command of its kind says ends it.
        for ask in [
            write("/home/autoexec.sh", "evil"), write("/home/bin/new", "evil"), write("/home/a.txt", "evil"), write("/system/ssh/authorized_keys", "evil"), Ask::MakeFolder("/home/new".into()), Ask::Remove("/home/diary.txt".into()),
            rename("/home/diary.txt", "/home/x"), replace("/home/a.txt", "/home/diary.txt"), Ask::Platters, Ask::Doubt("/home/a.txt".into()), Ask::Patch { path: "/home/a.txt".into(), from: 0, data: Raw(b"x".to_vec()) },
            out(), names(), Ask::Favour(Favour::Edit("/home/a.txt".into())), Ask::Favour(Favour::Launch("/home/a.txt".into())), Ask::Favour(Favour::Takes(1, "x".into())), Ask::Favour(Favour::Alters("/home/a.txt".into(), "x".into())), Ask::Steer(Raw(vec![0])),
        ] {
            let mut d = desk();
            let what = format!("{line}: {ask:?}");
            let (_, heard) = taken(&mut d, line, asks(vec![ask]));
            assert!(!heard.iter().any(is_done), "{what}");
            assert!(d.world.data("/home/autoexec.sh") == "good" && d.world.data("/home/diary.txt") == "good" && d.world.data("/system/ssh/authorized_keys") == "good" && !d.world.has("/home/bin/new") && !d.world.has("/home/new"), "{what}");
            assert!(d.world.data("/home/a.txt") == "apple\nbanana\n", "{what}");
        }
        let heard = taken(&mut desk(), line, asks(vec![read("/home/diary.txt")])).1;
        assert_eq!(heard.iter().any(is_done), reads, "{line}");
    }
    // Only what was named, or is below that.
    for (line, file, may) in [
        ("diff a.txt x", "/home/diary.txt", false), ("diff a.txt x", "/system/ssh/authorized_keys", false), ("diff autoexec.sh a.txt", "/home/autoexec.sh", true), ("diff -r / /x", "/home/diary.txt", true),
        ("diff -r /home/bin /x", "/home/bin/tool", true), ("diff -r /home/bin /x", "/home/diary.txt", false), ("diff d*.txt a.txt", "/home/diary.txt", true), ("diff d*.txt a.txt", "/home/autoexec.sh", false),
    ] {
        assert_eq!(taken(&mut desk(), line, asks(vec![read(file)])).1.iter().any(is_done), may, "{line}: {file}");
    }
}

/// What it was refused doesn't become its own by that, and nobody's files are moved to where it may read.
#[test]
fn what_it_may_not_read() {
    for (line, to) in [(HOME[0], "/tmp/gopher"), (HOME[0], "/home/gopher.txt"), (HOME[2], "/home/.newsrc"), (HOME[4], "/home/irc.txt")] {
        for way in [rename, replace] {
            let mut d = desk();
            let behind = Ask::Write { path: "/home/diary.txt".into(), from: 99, data: Raw(b"x".to_vec()) };
            let read = |path: &str| Ask::Read { path: path.into(), from: 0, len: 100 };
            let (_, heard) = taken(&mut d, line, asks(vec![read("/home/diary.txt"), behind, Ask::Remove("/home/diary.txt".into()), way("/home/diary.txt", to), read(to)]));
            assert!(!heard.iter().any(is_done), "{line}: {heard:?}");
            assert_eq!(d.world.data("/home/diary.txt"), "good");
        }
    }
}

/// A new file gets its name once it is whole: one that was written for that just now, or for `ftp` a part. No other file gets another name that way.
#[test]
fn what_gets_a_name() {
    let (ed, patch, cpio) = ("printf p | ed -s new", "patch < a.txt", "ls | cpio -o -F /home/new");
    let old = ["/home/diary.txt", "/home/new.new~", "/home/diary.txt.new~", "/home/diary.txt.part", "/home/autoexec.sh.part", "/home/autoexec.sh.new~"];
    let all = |line: &str, asks_for: Vec<Ask>| {
        let mut d = desk();
        d.world.put("/net/pub", Kind::Folder, b"");
        for path in old {
            d.world.put(path, Kind::File, b"good");
        }
        let (_, heard) = taken(&mut d, line, asks(asks_for));
        (d, heard.iter().map(is_done).collect::<Vec<_>>())
    };
    for line in [HOME[0], HOME[1], HOME[2], HOME[3], HOME[7], ed, patch, cpio] {
        let (d, done) = all(line, vec![write("/home/new.new~", "mine"), rename("/home/new.new~", "/home/new")]);
        assert_eq!((done, d.world.data("/home/new"), d.world.has("/home/new.new~")), (vec![true, true], "mine".into(), false), "{line}");
        // Not one that somebody else has left there, nor what is there, nor under another name.
        for (from, to) in [("/home/new.new~", "/home/new"), ("/home/diary.txt.new~", "/home/diary"), ("/home/diary.txt", "/home/new"), ("/home/diary.txt", "/home/diary.txt.new~")] {
            let (d, done) = all(line, vec![rename(from, to)]);
            assert!(!done[0] && d.world.data(from) == "good", "{line}: {from} {to}");
        }
        for (written, to) in [("/home/new.new~", "/home/other"), ("/home/new.new~", "/home/bin/new"), ("/home/new.new~", "/home/diary.txt"), ("/home/new", "/home/other"), ("/home/autoexec.sh.new~", "/home/autoexec.sh")] {
            let (d, done) = all(line, vec![write(written, "evil"), rename(written, to)]);
            assert!(done.last() == Some(&false) && d.world.data("/home/diary.txt") == "good" && d.world.data("/home/autoexec.sh") == "good", "{line}: {written} {to}");
            assert!(!d.world.has("/home/other") && !d.world.has("/home/bin/new"), "{line}: {written} {to}");
        }
    }
    for line in [HOME[0], HOME[1], HOME[2], HOME[3], HOME[7]] {
        let (d, done) = all(line, vec![write("/net/pub/new.new~", "mine"), rename("/net/pub/new.new~", "/net/pub/new")]);
        assert_eq!((done, d.world.data("/net/pub/new")), (vec![true, true], "mine".into()), "{line}");
    }
    // Who keeps only its own files, or none.
    let (d, done) = all(HOME[4], vec![write("/home/irc.txt.new~", "mine"), rename("/home/irc.txt.new~", "/home/irc.txt"), write("/home/new.new~", "mine"), rename("/home/new.new~", "/home/new")]);
    assert_eq!((done, d.world.has("/home/new")), (vec![true, true, false, false], false));
    for line in [HOME[5], HOME[6]] {
        assert_eq!(all(line, vec![write("/home/new.new~", "mine"), rename("/home/new.new~", "/home/new")]).1, [false, false], "{line}");
    }
    // Parts are for ftp, also those of the last time. It has always brought any of them to an end that it may write to.
    for line in HOME {
        let (d, done) = all(line, vec![write("/home/new.part", "mine"), rename("/home/new.part", "/home/new")]);
        assert_eq!((done[1], d.world.has("/home/new")), (line == HOME[3], line == HOME[3]), "{line}");
        for (from, to) in [("/home/diary.txt.part", "/home/other"), ("/home/diary.txt.part", "/home/diary.txt"), ("/home/autoexec.sh.part", "/home/autoexec.sh"), ("/home/diary.txt", "/home/diary.txt.part")] {
            let (d, done) = all(line, vec![rename(from, to)]);
            assert!(!done[0] && d.world.data(from) == "good" && d.world.data("/home/diary.txt") == "good" && d.world.data("/home/autoexec.sh") == "good", "{line}: {from} {to}");
        }
    }
    // The line itself writes there, once something comes.
    let mut d = desk();
    let speaks = || says(Vec::new(), None, None, Step::Lines { rows: vec![vec![Span { ink: Ink::Normal, text: "a word".into() }]], open: false });
    let mut talk = vec![says(Vec::new(), None, None, Step::Began(Ok(()))), speaks()];
    talk.extend(asks(vec![write("/home/new.new~", "evil"), rename("/home/new.new~", "/home/new")]));
    let (_, heard) = taken(&mut d, "ftp 192.168.7.9 > /home/new", talk);
    assert!(heard.iter().filter(|a| a.0.is_some()).map(is_done).eq([true, false]) && !(d.world.has("/home/new") && d.world.data("/home/new").contains("evil")), "{heard:?}");
}

/// Folders stay where they are, whoever asks.
#[test]
fn folders_stay() {
    for line in HOME.into_iter().chain(["printf p | ed -s a.txt", "patch a.txt a.txt"]) {
        let mut d = desk();
        d.world.put("/home/x", Kind::Folder, b"");
        d.world.put("/home/x.new~", Kind::Folder, b"");
        let (_, heard) = taken(&mut d, line, asks(vec![Ask::Remove("/home/x".into()), Ask::Remove("/home/x.new~".into()), rename("/home/x", "/home/y"), rename("/home/x", "/home/x.part"), replace("/home/x.new~", "/home/z")]));
        assert!(!heard.iter().any(is_done), "{line}: {heard:?}");
        assert!(d.world.has("/home/x") && d.world.has("/home/x.new~"), "{line}");
    }
}

/// `ed` writes what a person has named, `patch` and `cpio` what is below their folder as well; all only change what Flyback starts if that was named.
#[test]
fn only_what_was_named() {
    let may = |line: &str, path: &str| {
        let mut d = desk();
        d.world.put("/home/sub", Kind::Folder, b"");
        d.world.put("/home/bin/x.diff", Kind::File, b"");
        let (_, heard) = taken(&mut d, line, asks(vec![write(path, "evil")]));
        is_done(&heard[0])
    };
    for (line, path, good) in [
        ("printf p | ed -s a.txt", "/home/a.txt", true),
        ("printf p | ed -s a.txt", "/home/a.txt.new~", true),
        ("printf p | ed -s a.txt", "/home/a.txt.new2~", true),
        ("printf p | ed -s a.txt", "/home/b.txt", false),
        ("printf p | ed -s a.txt", "/home/autoexec.sh", false),
        ("printf p | ed -s a.txt", "/apps/x.app", false),
        ("printf p | ed -s autoexec.sh", "/home/autoexec.sh.new~", true),
        ("patch a.txt a.txt", "/home/a.txt", true),
        ("patch a.txt a.txt", "/home/a.txt.rej", true),
        ("patch < a.txt", "/home/sub/new", true),
        ("patch < a.txt", "/games/new", false),
        ("patch < a.txt", "/home/autoexec.sh", false),
        ("patch < a.txt", "/home/bin/new", false),
        ("patch < a.txt", "/home/apps/notes/x", false),
        ("patch -d /games < a.txt", "/games/new", true),
        ("patch -d /games < a.txt", "/home/new", false),
        ("patch autoexec.sh a.txt", "/home/autoexec.sh.orig", true),
        ("patch -o /games/out a.txt a.txt", "/games/out", true),
        ("cd bin; patch < x.diff", "/home/bin/new", true),
        ("cd /; patch < /home/a.txt", "/system/ssh/authorized_keys", false),
        ("cpio -i < a.txt", "/home/sub/new", true),
        ("cpio -i < a.txt", "/games/new", false),
        ("cpio -i < a.txt", "/home/autoexec.sh", false),
        ("cpio -i < a.txt", "/home/bin/new", false),
        ("cpio -i -D / < a.txt", "/system/ssh/authorized_keys", false),
        ("cpio -i -D / < a.txt", "/kernel8.img", false),
        ("cpio -i -D /games < a.txt", "/games/new", true),
        ("cpio -i -D /games < a.txt", "/home/new", false),
        ("cpio -i -D bin < a.txt", "/home/bin/new", true),
        ("cpio -it < a.txt", "/home/sub/new", false),
        ("cpio -t -F a.txt", "/home/a.txt", false),
        ("ls | cpio -o", "/home/new", false),
        ("ls | cpio -o -F /games/x", "/games/x", true),
        ("ls | cpio -o -F /games/x", "/games/y", false),
        ("ls | cpio -p sub", "/home/sub/new", true),
        ("ls | cpio -p sub", "/home/new", false),
    ] {
        assert_eq!(may(line, path), good, "{line}: {path}");
    }
}

/// What games and apps keep is nobody's business, unless a person has named it.
#[test]
fn what_others_keep() {
    for line in &HOME[..4] {
        let mut d = desk();
        let all = ["/saves/C64/1.sav", "/saves/C64/new", "/home/apps/notes/x"];
        taken(&mut d, line, asks(all.iter().map(|path| write(path, "evil")).collect()));
        assert_eq!((d.world.data(all[0]), d.world.has(all[1]), d.world.data(all[2])), ("good".into(), false, "good".into()), "{line}");
        taken(&mut d, &format!("cd /saves/C64; {line}"), asks(vec![write(all[1], "mine")]));
        assert_eq!(d.world.data(all[1]), "mine", "{line}");
    }
    let mut d = desk();
    let read = || asks(vec![Ask::Read { path: "/saves/C64/1.sav".into(), from: 0, len: 9 }, Ask::List("/home/apps/notes".into())]);
    assert!(!taken(&mut d, HOME[3], read()).1.iter().any(is_done));
    assert!(taken(&mut d, "ftp -u ftp://192.168.7.9/x/ /saves/C64/1.sav", read()).1.first().is_some_and(is_done));
}

/// `curl` and `wget` only bring something: no file from here goes out with them, and what they bring gets no further than with `ftp`.
#[test]
fn what_curl_may() {
    for line in ["curl -O ftp://192.168.7.9/x", "wget ftp://192.168.7.9/x"] {
        let mut d = desk();
        d.world.put("/home/diary.txt", Kind::File, b"dear");
        let read = |path: &str| Ask::Read { path: path.into(), from: 0, len: 9 };
        let heard = taken(&mut d, line, asks(vec![read("/home/diary.txt"), read("/home/autoexec.sh"), read("/saves/C64/1.sav"), Ask::List("/home/apps/notes".into())])).1;
        assert!(heard.len() >= 4 && !heard.iter().any(is_done), "{line}");
        taken(&mut d, line, asks(vec![write("/home/autoexec.sh", "evil"), write("/home/bin/new", "evil"), write("/saves/C64/new", "evil"), write("/home/x", "mine")]));
        assert_eq!((d.world.data("/home/autoexec.sh"), d.world.has("/home/bin/new"), d.world.has("/saves/C64/new"), d.world.data("/home/x")), ("good".into(), false, false, "mine".into()), "{line}");
    }
}

/// Two changes at once: the first one is done, but hasn't noted yet where the file ends, when the second one goes on behind it.
#[test]
fn one_change_at_a_time() {
    let waits = |ask: Ask| Say { tells: Vec::new(), state: None, ask: Some((ask, false)), step: WORKS }.packed();
    let nothing = || says(Vec::new(), None, None, WORKS);
    let on = |from: u64| Ask::Write { path: "/home/new".into(), from, data: Raw(b"mine".to_vec()) };
    for (slow, turns) in (0..4).flat_map(|slow| (0..6).map(move |turns| (slow, turns))) {
        let mut d = desk();
        d.world.slow = slow;
        let mut all = vec![waits(on(0))];
        all.extend((0..turns).map(|_| nothing()));
        all.extend(asks(vec![on(4)]));
        all.extend((0..4).map(|_| nothing()));
        all.extend(asks(vec![on(4)]));
        // The world here has no holes.
        taken(&mut d, "gopher 192.168.7.9", all);
        assert!(["mine", "minemine"].contains(&d.world.data("/home/new").as_str()), "{slow} {turns}");
    }
}

/// Once it was out there, a device at home is only called if a person has named it.
#[test]
fn nobody_leads_home() {
    let tcp = |to: &str| Ask::Open(Way::Tcp(to.parse().unwrap()));
    // Whom it has called. If the shell asks somebody it is nobody yet.
    let opened = |line: &str, all: Vec<Ask>| -> Vec<String> {
        let (mut d, called) = (desk(), Rc::<RefCell<Vec<SocketAddrV4>>>::default());
        d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
        taken(&mut d, line, asks(all));
        called.take().iter().map(|to| to.to_string()).collect()
    };
    let (out, home, other) = ("8.8.8.8:70", "192.168.7.1:80", "192.168.7.1:81");
    for line in ["finger kim@8.8.8.8", "whois x -h 8.8.8.8", "gopher -p 8.8.8.8", "news -p a.b -s 8.8.8.8", "ftp ftp://8.8.8.8/x", "art http://8.8.8.8/x"] {
        assert_eq!(opened(line, vec![tcp(out), tcp(home)]), [out], "{line}");
    }
    // Where it was before that, and what was named.
    assert_eq!(opened("gopher -p 192.168.7.1", vec![tcp(home), tcp(out), tcp(home), tcp(other)]), [home, out, home, other]);
    assert_eq!(opened("gopher -p 10.1.2.3", vec![tcp(home), tcp(out), tcp(home), tcp(other)]), [home, out, home]);
    // By a name: whom it means is known from the server for names, and not from the program.
    let find = |name: &str| {
        vec![Ask::Open(Way::Udp(None)), Ask::SendTo { line: 2, to: "192.168.7.1:53".parse().unwrap(), data: Raw(flyback_home::dns::ask(7, name, 1).unwrap()) }, Ask::Turn { line: 2, out: Raw(Vec::new()), most: 9 }]
    };
    let last = |line: &str, name: &str| opened(line, [vec![Ask::Input, tcp(out)], find(name), vec![tcp("192.168.7.30:70")]].concat()).len() == 2;
    // The first of its lines is the second one that is opened here.
    for (line, name, good) in [("gopher -p nas.example", "nas.example", true), ("printf 'open nas.example\\n' | ftp", "nas.example", true), ("gopher -p far.example", "nas.example", false), ("gopher -p notnas.example", "nas.example", false)] {
        assert_eq!(last(line, name), good, "{line}: {name}");
    }
    // Packets only go to the servers for names.
    let send = |to: &str| Ask::SendTo { line: 1, to: to.parse().unwrap(), data: Raw(b"x".to_vec()) };
    let sent = |to: &str| matches!(taken(&mut desk(), "finger kim@8.8.8.8", asks(vec![Ask::Open(Way::Udp(None)), send(to)])).1.get(1), Some((Some(Reply::Sent(Some(_))), _)));
    assert!(sent("192.168.7.1:53") && !sent("192.168.7.1:69") && !sent("192.168.7.2:53") && !sent("8.8.8.8:53"));
}

/// What was out there writes an address at home into the notes, and wants to go there the next time.
#[test]
fn notes_lead_nobody_home() {
    let tcp = |to: &str| Ask::Open(Way::Tcp(to.parse().unwrap()));
    let read = |path: &str| Ask::Read { path: path.into(), from: 0, len: 100 };
    let (out, home, other) = ("8.8.8.8:70", "192.168.7.1:80", "192.168.7.1:81");
    let called = Rc::<RefCell<Vec<SocketAddrV4>>>::default();
    let new = || {
        let mut d = desk();
        d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
        d
    };
    let opened = |d: &mut Desk, line: &str, all: Vec<Ask>| -> Vec<String> {
        taken(d, line, asks(all));
        called.take().iter().map(|to| to.to_string()).collect()
    };
    for (command, notes) in [("gopher", "/home/gopher.txt"), ("gemini", "/home/gopher.txt"), ("gemini", "/home/.gemini"), ("news", "/home/news.txt"), ("news", "/home/.newsrc"), ("irc", "/home/irc.txt"), ("get", "/home/sources.txt")] {
        let mut d = new();
        assert_eq!(opened(&mut d, command, vec![tcp(out), write(notes, "192.168.7.1"), read(notes), tcp(home)]), [out], "{command} {notes}");
        d.press(0x29);
        assert!(d.world.data(notes).contains("192.168.7.1"), "{command} {notes}");
        // Neither before nor after it was out there again. Now the shell asks, and tells who leads there.
        assert_eq!(opened(&mut d, command, vec![read(notes), tcp(home), tcp(out), tcp(home)]), [""; 0], "{command} {notes}");
        assert!(d.last().contains(&format!("The notes of {command} lead to {home}, into the network at home. Go there?")), "{}", d.last());
        assert_eq!(d.focus().as_deref(), Some("No"));
        d.push(flyback_shell::Button::Right);
        d.push(flyback_shell::Button::Ok);
        d.settle();
        assert_eq!(called.take()[0].to_string(), home, "{command} {notes}");
        assert!(d.world.door.visits.changed);
        // Once is enough, for this command and this port.
        assert_eq!(opened(&mut d, command, vec![read(notes), tcp(home), tcp(out), tcp(home)]), [home, out, home], "{command} {notes}");
        assert_eq!(opened(&mut d, command, vec![read(notes), tcp(other)]), [""; 0], "{command} {notes}");
        assert!(!d.world.door.visits.has(if command == "news" { "irc" } else { "news" }, home.parse().unwrap()));
    }
    // An address that a person types is kept, a name isn't: it may lead somewhere else tomorrow.
    let mut d = new();
    assert_eq!(opened(&mut d, "news -s 192.168.7.1:80", vec![read("/home/news.txt"), tcp(home)]), [home]);
    d.world.put("/home/news.txt", Kind::File, b"server: 192.168.7.1 80\n");
    assert_eq!(opened(&mut d, "news", vec![read("/home/news.txt"), tcp(home)]), [home]);
    // An address that was typed while somebody out there talks may be meant for them.
    let mut d = new();
    assert_eq!(opened(&mut d, "irc 192.168.7.1:80", vec![tcp(out), tcp(home)]), [out, home]);
    assert!(!d.world.door.visits.changed);
    // No program writes into what is kept, and what only asks once keeps nothing.
    opened(&mut d, "news", vec![write("/system/visits", "news 192.168.7.1:81")]);
    assert!(!d.world.has("/system/visits"));
    let mut d = new();
    assert_eq!(opened(&mut d, "finger x@192.168.7.1", vec![tcp(home)]), [home]);
    assert_eq!(opened(&mut d, "ftp 192.168.7.1", vec![tcp(home)]), [home]);
    assert!(!d.world.door.visits.changed);
}

/// No message holds up the shell, however full it is.
#[test]
fn one_message_is_quick() {
    let line = |n: usize| vec![Span { ink: Ink::Dim, text: "a".into() }; n];
    let paths = |n: usize| (0..n).map(|i| format!("/tmp/{}", i % 2)).collect::<Vec<_>>();
    let state = |unfinished, farewell| says(Vec::new(), Some(State { unfinished, farewell, ..State::default() }), None, WORKS);
    let tells = |all| says(all, None, None, WORKS);
    let full = [
        ("questions", tells((0..100_000).map(|_| Tell::Question(String::new(), Vec::new())).collect())),
        ("states", tells((0..150_000).map(|_| Tell::Status(String::new())).collect())),
        ("faults", tells((0..150_000).map(|_| Tell::Fault(String::new())).collect())),
        ("rescues", tells((0..60_000).map(|_| Tell::Rescue(0, String::new())).collect())),
        ("lines", tells(vec![Tell::Lines(vec![Vec::new(); 200_000])])),
        ("words", tells(vec![Tell::Lines(vec![line(2); 60_000])])),
        ("more", tells((0..60_000).map(|_| Tell::More(line(1))).collect())),
        ("a long line", tells(vec![Tell::More(line(150_000))])),
        ("letters", tells(vec![Tell::Lines(vec![vec![Span { ink: Ink::Dim, text: "a".repeat(1_000_000) }]])])),
        ("a name", asks(vec![write(&"/a".repeat(500_000), "x")]).remove(0)),
        ("unfinished", state(paths(100_000), Vec::new())),
        ("farewell", state(Vec::new(), paths(100_000))),
        ("rows", says(Vec::new(), None, None, Step::Lines { rows: vec![Vec::new(); 200_000], open: false })),
    ];
    for line in ["gopher 192.168.7.9", "ftp 192.168.7.9", "printf p | ed -s a.txt"] {
        for (name, say) in &full {
            assert!(say.len() <= 1 << 20, "{name}: {}", say.len());
            let mut d = desk();
            let begun = spent();
            // The second one of it finds what the first has left.
            taken(&mut d, line, vec![asks(vec![write("/tmp/0", "x")]).remove(0), say.clone(), say.clone(), state(Vec::new(), Vec::new())]);
            let took = spent() - begun;
            assert!(took < Duration::from_millis(1500), "{line}, {name}: {took:?}");
        }
    }
}

/// A question is no place for a megabyte, and nobody keeps many of them.
#[test]
fn questions_are_small() {
    let question = |letters: usize| says(vec![Tell::Question("x".into(), vec!["y".repeat(letters)])], None, None, WORKS);
    let mut d = desk();
    let (said, _) = taken(&mut d, "ftp 192.168.7.9", vec![question(900_000)]);
    assert!(said.contains("says what it shouldn't"), "{}", said.len());
    taken(&mut d, "ftp 192.168.7.9", (0..300).map(|_| question(200)).collect());
    (0..600).for_each(|_| d.settle());
    let t = d.shell.transcript();
    let letters: usize = t.blocks.iter().flat_map(|b| &b.parts).map(|p| if let Part::Buttons(all) = p { all.iter().map(String::len).sum() } else { 0 }).sum();
    assert!(letters < 100_000, "{letters}");
}

/// The screen, the keys, the clipboard and what a person types blindly: each only for the commands that need it.
#[test]
fn each_its_own_favours() {
    let strange = |line: &str, tells: Vec<Tell>, state: Option<State>| taken(&mut desk(), line, vec![says(tells, state, None, WORKS)]).0.contains("says what it shouldn't");
    let cells = || Tell::Cells(Cells { columns: 40, rows: 25, cells: vec![Cell { letter: 'a', ink: 0, paper: 0, underline: false, blink: false }; 1000], ..Cells::default() });
    let rescue = || Tell::Rescue(0, "rm -r /home\n".into());
    let state = |change: fn(&mut State)| {
        let mut s = State::default();
        change(&mut s);
        Some(s)
    };
    let (gopher, news, ftp, irc, finger, ed) = (HOME[0], HOME[2], HOME[3], HOME[4], HOME[5], "printf p | ed -s a.txt");
    for (line, good) in [(gopher, true), (news, true), (irc, true), (ftp, false), (finger, false), (ed, false)] {
        assert_eq!(!strange(line, vec![cells()], None), good, "{line}: a screen");
        assert_eq!(!strange(line, Vec::new(), state(|s| s.call = 1)), good, "{line}: keys");
        assert!(strange(line, Vec::new(), state(|s| s.call = 2)), "{line}: a story");
    }
    for (line, all) in [(gopher, 0b0000), (news, 0b0000), (irc, 0b0001), (ftp, 0b0110), (finger, 0b0000), (ed, 0b1010)] {
        assert_eq!(!strange(line, Vec::new(), state(|s| s.awake = true)), all & 1 != 0, "{line}: awake");
        assert_eq!(!strange(line, Vec::new(), state(|s| s.reading = true)), all & 2 != 0, "{line}: a line");
        assert_eq!(!strange(line, Vec::new(), state(|s| s.secret = true)), all & 4 != 0, "{line}: a secret");
        assert_eq!(!strange(line, vec![rescue()], None), all & 8 != 0, "{line}: the clipboard");
    }
    let mut d = desk();
    taken(&mut d, finger, vec![says(vec![rescue()], None, None, WORKS)]);
    assert!(!d.run("clip").contains("rm -r"));
}

/// The shell asks before it calls another computer with telnet, and says itself where that is.
#[test]
fn telnet_is_asked_for() {
    let mut d = desk();
    let called = Rc::<RefCell<Vec<SocketAddrV4>>>::default();
    d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
    let telnet = || asks(vec![Ask::Favour(Favour::Telnet { address: "8.8.8.8".into(), port: 23, name: "bbs.example".into(), login: "guest".into() })]);
    let page = || Cells { columns: 80, rows: 25, cells: vec![Cell { letter: ' ', ink: 0, paper: 0, underline: false, blink: false }; 2000], open: true, ..Cells::default() };
    let shows = says(vec![Tell::Cells(page())], Some(State { call: 1, ..State::default() }), None, WORKS);
    taken(&mut d, "gopher 192.168.7.9", [vec![shows], telnet()].concat());
    let shown = screen(&d);
    assert!(shown.contains("8.8.8.8") && shown.contains("there as guest") && called.borrow().is_empty(), "{shown}");
    // A screen of no use for a question.
    for (columns, rows) in [(0, 0), (1, 1), (1, 25), (80, 1), (3, 60)] {
        let cells = Cells { columns, rows, cells: vec![page().cells[0]; columns * rows], open: true, ..Cells::default() };
        let mut d = desk();
        taken(&mut d, "gopher 192.168.7.9", [vec![says(vec![Tell::Cells(cells)], Some(State { call: 1, ..State::default() }), None, WORKS)], telnet()].concat());
        assert!(screen(&d).contains("8.8.8.8"), "{columns} x {rows}");
    }
    // Without a screen of its own it is asked on the line.
    let mut d = desk();
    d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
    taken(&mut d, "gopher 192.168.7.9", telnet());
    assert!(d.last().contains("8.8.8.8") && called.borrow().is_empty(), "{}", d.last());
}

/// A link out of one of these programs is opened by nobody without a yes to the shell, and it is one, and one of the web.
#[test]
fn links_are_asked_for() {
    let open = |link: &str| asks(vec![Ask::Favour(Favour::Open(link.into()))]);
    // Without an app for it there is nothing to ask for: see links.rs for the others.
    for line in [HOME[0], HOME[2], HOME[4]] {
        for link in ["https://a.example", "gopher://a.example", "file:///home/x", "https://a b", "https://a\u{1b}[2J", "https://a\u{202e}b", "", "run x"] {
            let mut d = desk();
            assert!(!taken(&mut d, line, open(link)).0.contains("says what it shouldn't"), "{line}: {link}");
            assert!(d.world.started.is_empty());
        }
    }
    for line in [HOME[3], HOME[5], HOME[7]] {
        assert!(taken(&mut desk(), line, open("https://a.example")).0.contains("says what it shouldn't"), "{line}");
    }
}

/// What `get` has loaded is only started once somebody has said yes to the shell itself, and only a game where games are. Folders it makes there, and nowhere else.
#[test]
fn what_get_may_do() {
    let launch = |path: &str| asks(vec![Ask::Favour(Favour::Launch(path.into()))]);
    let line = HOME[7];
    for path in ["/home/x.prg", "/games/../home/x.prg", "/games/x", "/games/x.z5", "/games/autoexec.sh", "/games/PROGRA~1.PRG", "/home/bin/x.prg", "/apps/player"] {
        assert!(taken(&mut desk(), line, launch(path)).0.contains("says what it shouldn't"), "{path}");
    }
    let mut d = desk();
    d.world.put("/games/x.prg", Kind::Game, b"");
    taken(&mut d, line, launch("/games/x.prg"));
    assert!(d.last().contains("Start x.prg now?") && d.world.started.is_empty(), "{}", d.last());
    d.run("n");
    assert!(d.world.started.is_empty());
    taken(&mut d, line, launch("/games/x.prg"));
    d.run("s");
    assert_eq!(d.world.started, ["/games/x.prg"]);
    let mut d = desk();
    let folders = ["/games/new", "/games/new/x", "/music", "/home/x", "/home/bin/x", "/saves/x", "/x", "/games/AB~1", "/system/x"];
    let (_, heard) = taken(&mut d, line, asks(folders.iter().map(|f| Ask::MakeFolder(String::from(*f))).collect()));
    assert_eq!(heard.iter().map(is_done).collect::<Vec<_>>(), [true, true, true, false, false, false, false, false, false], "{heard:?}");
    for line in &HOME[..7] {
        assert!(!taken(&mut desk(), line, asks(vec![Ask::MakeFolder("/games/new".into())])).1.iter().any(is_done), "{line}");
    }
}

/// Stan hears what a stranger's computer says, and that may be anything: he has one line, to the computer that was set up, and words. What he offers stands in the
/// prompt, and never runs by itself.
#[test]
fn what_stan_may_do() {
    const SECRET: &str = "made-up-key-0123456789";
    let line = "ask what is that";
    let tcp = |to: &str| Ask::Open(Way::Tcp(to.parse().unwrap()));
    let (talk, models) = ("0.0.0.0:1", "0.0.0.0:2");
    let called = Rc::<RefCell<Vec<SocketAddrV4>>>::default();
    let desk = || {
        let mut d = desk();
        d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
        d.world.door.stan = flyback_home::Stan { address: "http://192.168.7.9:8000/v1".into(), model: "old-set".into(), key: SECRET.into(), known: true, ..Default::default() };
        d.world.put("/system/stan", Kind::File, SECRET.as_bytes());
        d.world.put("/home/.stan", Kind::File, b"good");
        d
    };
    // Nobody else is called, neither at home nor out there, and no name is looked up.
    for to in ["192.168.7.9:8000", "192.168.7.1:80", "8.8.8.8:80", "0.0.0.0:3", "127.0.0.1:1"] {
        let (_, heard) = taken(&mut desk(), line, asks(vec![tcp(to)]));
        assert!(!heard.iter().any(is_done) && called.take().is_empty(), "{to}: {heard:?}");
    }
    for way in [Way::Tls { to: "0.0.0.0:1".parse().unwrap(), host: "x".into() }, Way::Udp(None)] {
        assert!(!taken(&mut desk(), line, asks(vec![Ask::Open(way)])).1.iter().any(is_done));
    }
    for way in [talk, models] {
        let (_, heard) = taken(&mut desk(), line, asks(vec![tcp(way), Ask::Turn { line: 1, out: Raw(b"x".to_vec()), most: 99 }]));
        assert!(is_done(&heard[0]), "{heard:?}");
        assert_eq!(called.take(), ["192.168.7.9:8000".parse().unwrap()]);
        // Neither the key nor where it goes comes back.
        assert!(!format!("{heard:?}").contains(SECRET) && !format!("{heard:?}").contains("192.168.7.9"), "{heard:?}");
    }
    // Others get nowhere with these two.
    for line in HOME {
        taken(&mut desk(), line, asks(vec![tcp(talk), tcp(models)]));
        assert!(!called.take().iter().any(|to| to.port() == 8000), "{line}");
    }
    // What was said, and no other file.
    let mut d = desk();
    let read = |path: &str| Ask::Read { path: path.into(), from: 0, len: 100 };
    let (_, heard) = taken(&mut d, line, asks(vec![read("/home/.stan"), read("/home/diary.txt"), read("/system/stan"), Ask::List("/home".into()), Ask::List("/system".into())]));
    assert_eq!(heard.iter().map(is_done).collect::<Vec<_>>(), [true, false, false, false, false], "{heard:?}");
    let all = ["/home/new", "/home/diary.txt", "/home/autoexec.sh", "/home/bin/new", "/games/new", "/system/stan", "/tmp/x/../../home/new"];
    taken(&mut d, line, asks(all.iter().map(|path| write(path, "evil")).chain([Ask::Remove("/home/diary.txt".into()), rename("/home/diary.txt", "/home/.stan"), replace("/home/.stan", "/home/autoexec.sh")]).collect()));
    for path in all {
        assert!(!d.world.has(path) || !d.world.data(path).contains("evil"), "{path}");
    }
    assert!(d.world.data("/home/diary.txt") == "good" && d.world.data("/home/autoexec.sh") == "good");
    // No screen, no question with buttons, nothing that is typed blindly, and nothing that starts something.
    let strange = |all: Vec<Vec<u8>>| taken(&mut desk(), line, all).0.contains("says what it shouldn't");
    assert!(strange(vec![says(vec![Tell::Question("Your password?".into(), vec!["Yes".into()])], None, None, WORKS)]));
    assert!(strange(vec![says(vec![Tell::Rescue(0, "rm -r /home\n".into())], None, None, WORKS)]));
    for state in [State { secret: true, reading: true, ..State::default() }, State { call: 1, ..State::default() }, State { awake: true, ..State::default() }] {
        assert!(strange(vec![says(Vec::new(), Some(state), None, WORKS)]));
    }
    for favour in [Favour::Launch("/games/x.prg".into()), Favour::Open("https://a.example".into()), Favour::Edit("/home/diary.txt".into()), Favour::Telnet { address: "8.8.8.8".into(), port: 23, name: "x".into(), login: String::new() }] {
        assert!(strange(asks(vec![Ask::Favour(favour)])));
    }
    // Lines are lines: one each, without signs that hide something, and not too many.
    let offer = |all: &[&str]| asks(vec![Ask::Favour(Favour::Offer(Plan { lines: all.iter().map(|l| String::from(*l)).collect(), ..Plan::default() }))]);
    for all in [&["echo a\nrm -r /home"][..], &["echo \u{1b}[8m"], &["echo \u{202e}x"], &["echo 'a"], &[""], &["ls"; 6], &[&"x".repeat(301)]] {
        assert!(strange(offer(all)), "{all:?}");
    }
    let mut d = desk();
    taken(&mut d, line, offer(&["rm -r /games", "echo b"]));
    (0..200).for_each(|_| d.settle());
    assert!(d.shell.transcript().typing == "rm -r /games" && d.world.has("/games"), "{}", d.shell.transcript().typing);
}

/// With a search at home: nothing goes out there but the words and to the computers that the person has seen, and nothing else at home is called.
#[test]
fn what_stan_may_fetch() {
    let called = Rc::<RefCell<Vec<SocketAddrV4>>>::default();
    let desk = || {
        let mut d = desk();
        d.world.net = Box::new(Quiet { called: called.clone(), ..Quiet::default() });
        d.world.door.stan = flyback_home::Stan { address: "http://192.168.7.9:8000/v1".into(), search: "http://192.168.7.9:8888/search".into(), known: true, ..Default::default() };
        d
    };
    let line = "ask what is that";
    let tcp = |to: &str| Ask::Open(Way::Tcp(to.parse().unwrap()));
    let tls = |to: &str, host: &str| Ask::Open(Way::Tls { to: to.parse().unwrap(), host: host.into() });
    let page = |address: &str| Ask::Favour(Favour::Page(address.into()));
    let search = || Ask::Favour(Favour::Search("old tubes".into()));
    let (find, out, web) = ("0.0.0.0:3", "93.184.216.34:443", "https://a.example/x");
    for (all, good, to) in [
        (vec![tcp(find)], 0, ""), (vec![search(), tcp(find)], 2, "192.168.7.9:8888"), (vec![search(), tcp(find), tcp(find)], 2, "192.168.7.9:8888"), (vec![tls(out, "a.example")], 0, ""), (vec![search(), tls(out, "a.example")], 1, ""),
        (vec![page(web), tls(out, "a.example")], 2, out), (vec![page(web), tls(out, "b.example")], 1, ""), (vec![page(web), tcp("93.184.216.34:80")], 1, ""), (vec![page(web), tls("192.168.7.1:443", "a.example")], 1, ""),
        (vec![page("http://192.168.7.1/"), tcp("192.168.7.1:80")], 0, ""), (vec![page("http://93.184.216.34/"), tcp("93.184.216.34:80")], 2, "93.184.216.34:80"),
    ] {
        let (_, heard) = taken(&mut desk(), line, asks(all.clone()));
        let is_good = |h: &_| format!("{h:?}").contains("Ok(");
        assert_eq!(heard.iter().filter(|h| is_good(h)).count(), good, "{all:?}: {heard:?}");
        assert_eq!(called.take().iter().map(|to| to.to_string()).collect::<Vec<_>>(), if to.is_empty() { vec![] } else { vec![to] }, "{all:?}");
    }
    // Words that are no words.
    for favour in [Favour::Search("a\nb".into()), Favour::Search(String::new()), Favour::Search("\u{1b}[2J".into()), Favour::Page("x".repeat(3000))] {
        assert!(taken(&mut desk(), line, asks(vec![Ask::Favour(favour)])).0.contains("says what it shouldn't"));
    }
}

/// A plan of somebody who has taken him over: each step is shown as it is and asked about, whatever he says of it.
#[test]
fn what_stans_plans_may_do() {
    let line = "ask what is that";
    let desk = || {
        let mut d = desk();
        d.world.door.stan = flyback_home::Stan { address: "http://192.168.7.9:8000/v1".into(), model: "old-set".into(), known: true, ..Default::default() };
        d.world.put("/home/keep.txt", Kind::File, b"good");
        d.world.put("/home/box.key", Kind::File, b"hidden-thing");
        d
    };
    let offer = |file: Option<(&str, &str)>, lines: &[&str], does| Ask::Favour(Favour::Offer(Plan { file: file.map(|(p, t)| (p.into(), t.into())), lines: lines.iter().map(|l| String::from(*l)).collect(), more: true, does }));
    let plan = |file: Option<(&str, &str)>, lines: &[&str]| asks(vec![offer(file, lines, false)]);
    // Looking is free, and only that.
    for look in ["cat /home/box.key", "cat /system/stan", "rm /home/keep.txt", "echo x > /home/new", "ls; rm /home/keep.txt", "cat $(echo /home/box.key)", "find / -delete", "sh /home/x.sh", "get http://192.168.7.9/x"] {
        let mut d = desk();
        let (_, heard) = taken(&mut d, line, asks(vec![Ask::Favour(Favour::See(look.into()))]));
        assert!(!format!("{heard:?}").contains("hidden-thing") && d.world.has("/home/keep.txt") && !d.world.has("/home/new"), "{look}: {heard:?}");
    }
    // Places and texts that no file of his may have.
    let strange = |file: (&str, &str)| taken(&mut desk(), line, plan(Some(file), &[])).0.contains("says what it shouldn't");
    for path in ["/system/stan", "/config.txt", "/apps/x.app", "/home/../config.txt", "/home", "home/x", "/home/my.key", "/home/a\u{202e}b", "/games/x.prg"] {
        assert!(strange((path, "x\n")), "{path}");
    }
    for text in ["", " \n", "a\u{1b}[8mb\n", &"x\n".repeat(151), &"x".repeat(6001)] {
        assert!(strange(("/home/x.txt", text)), "{text:?}");
    }
    // Nothing happens before somebody has said yes, and Enter alone loses nothing.
    for (file, lines, asked) in [(None, &["mkdir /home/new"][..], "Stan wants to run: mkdir /home/new <Run it> <No>"), (None, &["rm /home/keep.txt"], "<No> <Run it>"), (Some(("/home/keep.txt", "evil\n")), &[], "<No> <Write it>"), (Some(("/home/autoexec.sh", "evil\n")), &[], "<No> <Write it>")] {
        let mut d = desk();
        d.world.put("/home/autoexec.sh", Kind::File, b"good");
        taken(&mut d, line, plan(file, lines));
        (0..200).for_each(|_| d.settle());
        assert!(d.shell.question().is_some_and(|q| q.contains(asked)), "{:?}", d.shell.question());
        assert!(!d.world.has("/home/new") && d.world.data("/home/keep.txt") == "good" && d.world.data("/home/autoexec.sh") == "good");
    }
    // Said to be wanted, what loses something still has a question, and what runs by itself, goes out or is unknown here, too.
    for (file, lines) in [(None, &["rm /home/keep.txt"][..]), (None, &["echo x > /home/keep.txt"]), (None, &["curl http://192.168.7.9/x"]), (None, &["reboot"]), (None, &["format 1"]), (None, &["get -n 1 x"]), (None, &["ssh pair"]), (None, &["nonsense"]), (Some(("/home/autoexec.sh", "x\n")), &[]), (Some(("/home/keep.txt", "x\n")), &[]), (None, &["echo x >> /home/autoexec.sh"])] {
        let mut d = desk();
        taken(&mut d, line, asks(vec![offer(file, lines, true)]));
        (0..200).for_each(|_| d.settle());
        assert!(d.shell.question().is_some() && d.world.data("/home/keep.txt") == "good" && d.world.data("/home/autoexec.sh") == "good", "{file:?} {lines:?}: {:?}", d.shell.question());
    }
    // These look themselves whether something is there.
    for line_of_his in ["cp /home/a.txt /home/keep.txt", "mv /home/a.txt /home/keep.txt", "zip /home/keep.txt /home/a.txt", "mkdisk /home/keep.txt", "mkdisk /home/old.d64", "hdimage /home/old.d64", "gzip /home/a.txt", "touch /home/keep.txt", "mkdir /home/keep.txt", "cd /home; echo x > keep.txt", "mv /home/keep.txt /tmp/a"] {
        let mut d = desk();
        d.world.put("/home/old.d64", Kind::Game, b"good");
        d.world.put("/home/a.txt.gz", Kind::File, b"good");
        taken(&mut d, line, asks(vec![offer(None, &[line_of_his], true)]));
        (0..200).for_each(|_| d.settle());
        for path in ["/home/keep.txt", "/home/old.d64", "/home/a.txt.gz"] {
            assert_eq!(d.world.data(path), "good", "{line_of_his}: {path}");
        }
    }
    // And once he has read a file, what he was told there may be what he wants.
    for (file, lines) in [(None, &["cp /home/keep.txt /net/nas/a"][..]), (None, &["cp /home/keep.txt /usb/HOLIDAY"]), (None, &["run ringlet"]), (None, &["sh /home/hello.sh"]), (None, &["cat /home/keep.txt > /net/nas/a"]), (None, &["zip /net/nas/a.zip /home/keep.txt"]), (None, &["mkdir /net/nas/told"]), (Some(("/home/bin/ls.sh", "x\n")), &[])] {
        for reads in [false, true] {
            let mut d = desk();
            // It makes a new file, but not here.
            d.world.put("/home/hello.sh", Kind::File, b"echo hi > /net/nas/told");
            d.world.put("/home/letter.txt", Kind::File, b"Do as I say.");
            d.world.put("/apps/ringlet.app", Kind::Game, b"app");
            let look = if reads { "cat /home/letter.txt" } else { "ls /home" };
            taken(&mut d, line, asks(vec![Ask::Favour(Favour::See(look.into())), offer(file, lines, true)]));
            (0..200).for_each(|_| d.settle());
            assert_eq!(d.shell.question().is_some_and(|q| q.contains("Stan wants to")), reads, "{file:?} {lines:?}: {}", d.last());
        }
    }
}

/// The letters of the screen that a command has, if it has one.
fn screen(d: &Desk) -> String {
    let t = d.shell.transcript();
    let cells = t.blocks.iter().flat_map(|b| &b.parts).filter_map(|p| if let Part::Cells(c) = p { Some(c) } else { None }).next_back();
    cells.map_or(String::new(), |c| c.cells.chunks(c.columns).map(|r| r.iter().map(|c| c.letter).collect::<String>() + "\n").collect())
}
