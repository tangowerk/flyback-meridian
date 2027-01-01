//! A made-up server that lets in guests, and does everything wrong that can be done wrong.

use crate::wire::Writer;
use crate::{Goal, Link, Share, State, Who, Wire, line, msg};
use alloc::{collections::BTreeMap, format, string::{String, ToString}, vec, vec::Vec};
use core::cell::Cell;
use core::task::Poll;
use flyback_home::Answer;

struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % below.max(1)
    }
}

/// What it does with its answers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Good,
    /// One of so many answers has bytes that are wrong.
    Damaged(usize),
    /// It hangs up after so many bytes.
    Cut(usize),
    /// It says nothing more after so many bytes, but the connection stays.
    Silent(usize),
    /// "Wait", again and again.
    Pending,
    /// The login is good, but nothing proves it.
    Unsigned,
    /// Names that lead somewhere else.
    Names,
    /// The same entries for ever.
    Endless,
    /// Only noise.
    Noise,
    /// Good, but it takes seconds to store something.
    Slow,
    /// The same, but it goes on with everything else meanwhile, and the second file can't be stored.
    Busy,
}

struct Server {
    way: Way,
    random: Random,
    link: Link,
    came: Vec<u8>,
    out: Vec<u8>,
    said: usize,
    calls: usize,
    files: BTreeMap<String, Vec<u8>>,
    /// The name, whether it was listed, whether nobody else may write or rename it, and whether it may be renamed here.
    open: BTreeMap<u8, (String, bool, bool, bool)>,
    /// What waits until something is stored, and for how long.
    late: Vec<(usize, Vec<u8>)>,
    stored: usize,
    /// So many files were being stored at once.
    most: usize,
    ids: u8,
}

fn u16_at(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn u32_at(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

impl Server {
    fn new(way: Way, seed: u64) -> Self {
        let files = BTreeMap::from([("a".to_string(), vec![7; 700_000]), ("b".to_string(), b"text".to_vec())]);
        Self { way, random: Random(seed), link: Link::Closed(""), came: Vec::new(), out: Vec::new(), said: 0, calls: 0, files, open: BTreeMap::new(), late: Vec::new(), stored: 0, most: 0, ids: 0 }
    }

    fn entry(name: &str, size: usize, folder: bool, last: bool) -> Vec<u8> {
        let name = crate::wire::utf16(name);
        let w = Writer::default().u32(if last { 0 } else { (64 + name.len()).next_multiple_of(8) as u32 }).u32(0).u64(0).u64(0).u64(133_000_000_000_000_000).u64(0).u64(size as u64).u64(0);
        let mut e = w.u32(if folder { 0x10 } else { 0x80 }).u32(name.len() as u32).bytes(&name).0;
        e.resize(e.len().next_multiple_of(8), 0);
        e
    }

    /// Status and body of an answer.
    fn answer(&mut self, p: &[u8], last: &mut u8) -> (u32, Vec<u8>) {
        let command = u16_at(p, 12) as u16;
        let body = &p[64..];
        let id = |at: usize, last: u8| match body.get(at) { Some(0xFF) | None => last, Some(id) => *id };
        let w = Writer::default();
        match command {
            line::NEGOTIATE => (0, w.u16(65).u16(1).u16(0x0302).u16(0).zeros(16).u32(4).u32(1 << 20).u32(1 << 20).u32(1 << 20).zeros(16).u16(128).u16(0).u32(0).0),
            line::SETUP => {
                let token = &body[24..];
                let hello = u32_at(token, 8) == 1;
                let more = w.u16(9).u16(if hello || self.way == Way::Unsigned { 0 } else { 1 }).u16(72);
                if !hello {
                    return (0, more.u16(0).0);
                }
                let challenge = Writer::default().bytes(b"NTLMSSP\0").u32(2).u16(0).u16(0).u32(56).u32(0xE28A_8215).u64(7).u64(0).u16(4).u16(4).u32(56).u64(0).u32(0).0;
                (0xC000_0016, more.u16(challenge.len() as u16).bytes(&challenge).0)
            }
            line::TREE => (0, w.u16(16).u8(1).u8(0).u32(0).u32(0).u32(0x1F01FF).0),
            line::CREATE => {
                let (what, options) = (u32_at(body, 36) as u32, u32_at(body, 40) as u32);
                let name = crate::wire::text(&body[56..56 + u16_at(body, 46)]).to_lowercase();
                let folder = options & msg::FOLDER != 0;
                if u32_at(body, 24) as u32 != msg::READS && self.open.values().any(|o| o.0 == name && o.2) {
                    return (0xC000_0043, w.u16(9).zeros(7).0);
                }
                if what == msg::EMPTY {
                    self.files.insert(name.clone(), Vec::new());
                } else if !folder && !self.files.contains_key(&name) {
                    return (0xC000_0034, w.u16(9).zeros(7).0);
                }
                self.ids = self.ids.wrapping_add(1) % 200;
                *last = self.ids;
                let size = self.files.get(&name).map_or(0, Vec::len);
                self.open.insert(self.ids, (name, false, u32_at(body, 32) as u32 == msg::SHARE_READ, u32_at(body, 24) & 0x1_0000 != 0));
                (0, w.u16(89).u16(0).u32(1).zeros(32).u64(0).u64(size as u64).u32(0).u32(0).bytes(&[self.ids; 16]).u64(0).0)
            }
            line::CLOSE => {
                self.open.remove(&id(8, *last));
                (0, w.u16(60).zeros(58).0)
            }
            line::READ => {
                let (len, from) = (u32_at(body, 4), u32_at(body, 8));
                let data = self.open.get(&id(16, *last)).and_then(|o| self.files.get(&o.0)).and_then(|f| f.get(from..(from + len).min(f.len()))).unwrap_or(&[]);
                (0, w.u16(17).u8(80).u8(0).u32(data.len() as u32).u64(0).bytes(data).0)
            }
            line::WRITE => {
                let (len, from) = (u32_at(body, 4), u32_at(body, 8));
                if let Some(f) = self.open.get(&id(16, *last)).and_then(|o| self.files.get_mut(&o.0)) {
                    f.resize(f.len().max(from + len), 0);
                    f[from..from + len].copy_from_slice(&body[48..48 + len]);
                }
                (0, w.u16(17).u16(0).u32(len as u32).u64(0).0)
            }
            line::FLUSH => {
                self.stored += 1;
                if self.way == Way::Busy && self.stored == 2 { (0xC000_007F, w.u16(9).zeros(7).0) } else { (0, w.u16(4).u16(0).0) }
            }
            line::SET if body.len() > 32 + 20 && body[3] == 10 => {
                let Some((from, _, _, true)) = self.open.get(&id(16, *last)).cloned() else { return (0xC000_0128, w.u16(9).zeros(7).0) };
                let to = crate::wire::text(&body[32 + 20..32 + 20 + u32_at(body, 32 + 16)]).to_lowercase();
                if body[32] == 0 && self.files.contains_key(&to) {
                    return (0xC000_0035, w.u16(9).zeros(7).0);
                }
                self.open.values_mut().filter(|o| o.0 == from).for_each(|o| o.0 = to.clone());
                if let Some(data) = self.files.remove(&from) {
                    self.files.insert(to, data);
                }
                (0, w.u16(2).0)
            }
            line::LIST => {
                let Some(open) = self.open.get_mut(&id(8, *last)) else { return (0xC000_0128, w.u16(9).zeros(7).0) };
                if core::mem::replace(&mut open.1, true) && self.way != Way::Endless {
                    return (0x8000_0006, w.u16(9).zeros(7).0);
                }
                let mut list = Vec::new();
                if self.way == Way::Names {
                    for name in ["..", ".", "../../etc", "a\\b", "x\u{1b}[2J", "", "/"] {
                        list.extend(Self::entry(name, 1, false, false));
                    }
                }
                if self.way == Way::Endless {
                    (0..600).for_each(|i| list.extend(Self::entry(&format!("{i}"), 1, false, false)));
                }
                list.extend(Self::entry("Folder", 0, true, false));
                list.extend(Self::entry("a", if self.open.values().any(|o| o.0 == "a" && o.2) { 700_000 } else { self.files.get("a").map_or(0, Vec::len) }, false, true));
                (0, w.u16(9).u16(72).u32(list.len() as u32).bytes(&list).0)
            }
            line::QUERY => (0, w.u16(9).u16(72).u32(32).u64(1000).u64(500).u64(500).u32(8).u32(512).0),
            line::SET => (0, w.u16(2).0),
            line::CONTROL => (0xC000_0010, w.u16(9).zeros(7).0),
            _ => (0, w.u16(4).u16(0).0),
        }
    }

    fn work(&mut self) {
        while let Some(len) = self.came.get(..4).map(|l| u32::from_be_bytes([0, l[1], l[2], l[3]]) as usize)
            && self.came.len() >= 4 + len
        {
            let packet: Vec<u8> = self.came.drain(..4 + len).skip(4).collect();
            if self.way == Way::Slow && (!self.late.is_empty() || u16_at(&packet, 12) as u16 == line::FLUSH) {
                self.late.push((if self.late.is_empty() { 200 } else { 0 }, packet));
                continue;
            }
            if self.way == Way::Busy && u16_at(&packet, 12) as u16 == line::FLUSH {
                self.late.push((50, packet));
                self.most = self.most.max(self.late.len());
                continue;
            }
            self.reply(packet);
        }
    }

    fn reply(&mut self, packet: Vec<u8>) {
        let (mut from, mut out, mut last) = (0, vec![0; 4], 0);
        loop {
            let next = u32_at(&packet, from + 20);
            let part = &packet[from..if next == 0 { packet.len() } else { from + next }];
            let (status, body) = self.answer(part, &mut last);
            let pending = self.way == Way::Pending && u16_at(part, 12) as u16 == line::READ;
            let start = out.len();
            let w = Writer(out).bytes(b"\xFESMB").u16(64).u16(1).u32(if pending { 0x103 } else { status }).bytes(&part[12..14]).u16(8).u32(if pending { 3 } else { 1 }).u32(0);
            let w = w.bytes(&part[24..32]).u64(if pending { 5 } else { u32_at(part, 36) as u64 }).u64(9).zeros(16);
            out = w.bytes(&body).0;
            from += next;
            if next == 0 {
                break;
            }
            out.resize((out.len() - 4).next_multiple_of(8) + 4, 0);
            let len = (out.len() - start) as u32;
            out[start + 20..start + 24].copy_from_slice(&len.to_le_bytes());
        }
        let len = (out.len() - 4) as u32;
        out[..4].copy_from_slice(&len.to_be_bytes());
        match self.way {
            Way::Damaged(n) if self.random.next(n) == 0 => {
                for _ in 0..1 + self.random.next(4) {
                    // Mostly where the numbers are.
                    let most = if self.random.next(3) > 0 { out.len().min(200) } else { out.len() };
                    let at = self.random.next(most);
                    out[at] = [0, 0xFF, 1, 0x80, self.random.next(256) as u8][self.random.next(5)];
                }
                if self.random.next(3) == 0 {
                    out.truncate(4 + self.random.next(out.len()));
                    let len = (out.len() - 4) as u32;
                    out[..4].copy_from_slice(&len.to_be_bytes());
                }
            }
            Way::Noise => out.iter_mut().for_each(|b| *b = self.random.next(256) as u8),
            Way::Cut(n) | Way::Silent(n) => out.truncate(n.saturating_sub(self.said)),
            _ => {}
        }
        self.said += out.len();
        self.out.extend(out);
    }
}

impl Wire for Server {
    fn call(&mut self) {
        (self.link, self.said) = (Link::Open, 0);
        self.calls += 1;
        self.came.clear();
        self.out.clear();
        self.open.clear();
        self.late.clear();
    }

    fn state(&self) -> Link {
        match self.way {
            Way::Cut(n) if self.said >= n && self.out.is_empty() && self.link == Link::Open => Link::Closed("the server hung up"),
            _ => self.link,
        }
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        if self.way == Way::Busy {
            self.late.iter_mut().for_each(|l| l.0 -= 1);
            while self.late.first().is_some_and(|l| l.0 == 0) {
                let packet = self.late.remove(0).1;
                self.reply(packet);
            }
        } else if let Some(first) = self.late.first_mut() {
            first.0 = first.0.saturating_sub(1);
            if first.0 == 0 {
                let packet = self.late.remove(0).1;
                self.reply(packet);
            }
        }
        let n = self.out.len().min(1 + self.random.next(100_000));
        if n > 0 {
            let n = take(&self.out[..n]);
            self.out.drain(..n);
        }
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        let n = bytes.len().min(1 + self.random.next(100_000));
        self.came.extend(&bytes[..n]);
        self.work();
        n
    }

    fn hang_up(&mut self) {
        self.link = Link::Closed("hung up");
    }
}

struct Test {
    share: Share,
    server: Server,
    now: Cell<u64>,
}

impl Test {
    fn new(way: Way, seed: u64, who: Option<Who>) -> Self {
        Self { share: Share::new(Goal { server: "nas".into(), share: "x".into(), who }), server: Server::new(way, seed), now: Cell::new(1_000_000) }
    }

    /// Whatever the server does, there is an answer after a while.
    fn ask<T>(&mut self, mut ask: impl FnMut(&mut Share) -> Answer<T>) -> Result<T, String> {
        let begin = self.now.get();
        loop {
            self.now.set(self.now.get() + 1000);
            let now = &self.now;
            self.share.poll(&mut self.server, &|| now.get(), now.get(), 1_700_000_000);
            // Time goes faster while nothing happens.
            if self.server.out.is_empty() {
                self.now.set(self.now.get() + 20_000);
            }
            if let Poll::Ready(done) = ask(&mut self.share) {
                return done.map_err(|f| f.to_string());
            }
            assert!(self.now.get() < begin + 400_000_000, "waits for ever: {:?} {:?}", self.server.way, self.share.state());
        }
    }

    fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let (mut all, mut buffer) = (Vec::new(), vec![0; 300_000]);
        loop {
            match self.ask(|s| s.read(1, path, all.len() as u64, &mut buffer))? {
                0 => return Ok(all),
                n => all.extend(&buffer[..n]),
            }
        }
    }

    fn everything(&mut self) {
        let _ = self.ask(|s| s.list(1, "/"));
        let _ = self.ask(|s| s.find(1, "/a"));
        let _ = self.read("/a");
        let data = vec![3; 300_000];
        let _ = self.ask(|s| s.write(1, "/c", 0, &data));
        let _ = self.ask(|s| s.write(1, "/c", 300_000, &data));
        let _ = self.ask(|s| s.settle(1, "/"));
        let _ = self.ask(|s| s.rename(1, "/c", "/d", true));
        let _ = self.ask(|s| s.room(1));
        let _ = self.ask(|s| s.make_folder(1, "/e"));
        let _ = self.ask(|s| s.remove(1, "/e"));
        let _ = self.ask(|s| s.leave());
    }
}

#[test]
fn a_good_one() {
    let mut t = Test::new(Way::Good, 1, None);
    let names: Vec<_> = t.ask(|s| s.list(1, "/")).unwrap().into_iter().map(|f| f.entry.name).collect();
    assert_eq!(names, ["Folder", "a"]);
    assert_eq!(t.read("/a").unwrap(), vec![7; 700_000]);
    let data = vec![3; 300_000];
    t.ask(|s| s.write(1, "/c", 0, &data)).unwrap();
    t.ask(|s| s.write(1, "/c", 300_000, &data)).unwrap();
    assert!(!t.share.is_quiet());
    t.ask(|s| s.settle(1, "/")).unwrap();
    assert!(t.share.is_quiet());
    assert_eq!(t.server.files["c"], vec![3; 600_000]);
    // What was read ahead isn't old after somebody wrote there.
    let mut buffer = vec![0; 50_000];
    for i in 0..14 {
        assert_eq!(t.ask(|s| s.read(1, "/a", i * 50_000, &mut buffer)), Ok(50_000));
        assert_eq!(buffer, vec![if i > 2 { 9 } else { 7 }; 50_000], "{i}");
        // The second time the file is open for that already.
        if i == 0 || i == 2 {
            t.ask(|s| s.patch(2, "/a", 150_000, &vec![7 + i as u8; 550_000])).unwrap();
        }
    }
    t.ask(|s| s.write(1, "/a", 700_000, b"end")).unwrap();
    assert_eq!(t.ask(|s| s.read(1, "/a", 700_000, &mut buffer)), Ok(3));
    let room = t.ask(|s| s.room(1)).unwrap();
    assert_eq!((room.all, room.free), (4_096_000, 2_048_000));
    assert_eq!(t.read("/none").unwrap_err(), "not found");
    assert_eq!(t.server.calls, 1);
}

#[test]
fn storing_takes_a_while() {
    let mut t = Test::new(Way::Slow, 1, None);
    t.ask(|s| s.write(1, "/a", 700_000, b"end")).unwrap();
    // Somebody looks at the folder: that isn't worth storing it.
    let list = t.ask(|s| s.list(2, "/")).unwrap();
    assert_eq!((list[1].entry.size, t.server.stored), (700_003, 0));
    // Nobody goes on with it, so it is put away; just then somebody wants to have it.
    let end = t.now.get() + 5_100_000;
    while t.now.get() < end {
        t.ask(|_| Poll::Ready(Ok(()))).unwrap();
    }
    t.ask(|_| Poll::Ready(Ok(()))).unwrap();
    assert!(!t.share.is_quiet() && !t.server.late.is_empty());
    assert_eq!(t.ask(|s| s.list(2, "/")).unwrap()[1].entry.size, 700_003);
    t.ask(|s| s.rename(1, "/a", "/z", true)).unwrap();
    assert_eq!((t.server.files["z"].len(), t.server.stored), (700_003, 1));
}

#[test]
fn many_small_files_on_a_busy_disk() {
    let mut t = Test::new(Way::Busy, 1, None);
    let begin = t.now.get();
    for i in 0..60 {
        t.ask(|s| s.write(1, &format!("/f{i}"), 0, b"text")).unwrap();
    }
    // Each of them needs a second there, but not one after the other.
    let took = t.now.get() - begin;
    assert!(took < 12_000_000, "{took} us");
    assert!((8..=20).contains(&t.server.most), "{} at once", t.server.most);
    // One of them went wrong: nobody was told yet, so whoever wants to be sure hears it, and which one.
    let why = t.ask(|s| s.settle(1, "/")).unwrap_err();
    assert!(why.contains("no room left") && why.starts_with("f1:"), "{why}");
    t.ask(|s| s.settle(1, "/")).unwrap();
    assert_eq!((t.server.stored, t.server.open.len()), (60, 0));
    assert!(t.share.is_quiet());
}

/// As the shell writes them: under another name until all of it is there.
#[test]
fn new_files_get_their_name_before_they_are_stored() {
    let mut t = Test::new(Way::Busy, 1, None);
    let begin = t.now.get();
    for i in 0..60 {
        t.ask(|s| s.write(1, &format!("/f{i}.new~"), 0, b"text")).unwrap();
        t.ask(|s| s.rename(1, &format!("/f{i}.new~"), &format!("/f{i}"), false)).unwrap();
        assert!(t.server.files.contains_key(&format!("f{i}")));
    }
    let took = t.now.get() - begin;
    assert!(took < 12_000_000, "{took} us");
    assert!((5..=20).contains(&t.server.most), "{} at once", t.server.most);
    // By its new name.
    let why = t.ask(|s| s.settle(1, "/")).unwrap_err();
    assert!(why.contains("no room left") && why.starts_with("f1:"), "{why}");
    assert_eq!((t.server.stored, t.server.open.len()), (60, 0));
    // What is there stays, and the new one keeps the name that it has.
    t.ask(|s| s.write(1, "/new", 0, b"more")).unwrap();
    assert!(t.ask(|s| s.rename(1, "/new", "/f2", false)).unwrap_err().contains("already"));
    assert_eq!((&*t.server.files["f2"], &*t.server.files["new"]), (&b"text"[..], &b"more"[..]));
    // Before an old one makes way the new one is stored.
    t.ask(|s| s.rename(1, "/new", "/f2", true)).unwrap();
    assert_eq!((t.server.stored, t.server.open.len(), &*t.server.files["f2"]), (61, 0, &b"more"[..]));
}

/// What went wrong with an old file of that name isn't told of the new one.
#[test]
fn a_new_file_is_not_the_one_that_was_lost() {
    let mut t = Test::new(Way::Busy, 1, None);
    for i in 0..2 {
        t.ask(|s| s.write(1, &format!("/f{i}"), 0, b"text")).unwrap();
    }
    // The second one is lost, and nobody asks.
    while t.server.stored < 2 || !t.share.is_quiet() {
        _ = t.ask(|s| s.list(1, "/"));
    }
    t.ask(|s| s.write(1, "/f1.new~", 0, b"once more")).unwrap();
    t.ask(|s| s.rename(1, "/f1.new~", "/f1", false)).unwrap_err();
    t.ask(|s| s.rename(1, "/f1.new~", "/f1", true)).unwrap();
    t.ask(|s| s.settle(1, "/f1")).unwrap();
    assert_eq!(&*t.server.files["f1"], b"once more");
}

#[test]
fn damaged_answers() {
    for seed in 0..1500 {
        Test::new(Way::Damaged(1 + seed as usize % 12), seed, None).everything();
    }
    for seed in 0..50 {
        Test::new(Way::Noise, seed, None).everything();
    }
}

#[test]
fn cut_off_and_silent() {
    for i in 0..300 {
        // First every place in the login, then further behind.
        let n = if i < 150 { i * 7 } else { i * i * 9 };
        for way in [Way::Cut(n), Way::Silent(n)] {
            let mut t = Test::new(way, i as u64, None);
            // What looks whole is whole.
            if let Ok(all) = t.read("/a") {
                assert_eq!(all, vec![7; 700_000]);
            }
            let (mut stored, data) = (true, vec![5; 90_000]);
            for i in 0..5 {
                stored &= t.ask(|s| s.write(1, "/e", i * 90_000, &data)).is_ok();
            }
            if stored && t.ask(|s| s.settle(1, "/e")).is_ok() {
                assert_eq!(t.server.files["e"], vec![5; 450_000]);
            }
            t.everything();
        }
    }
}

#[test]
fn waiting_has_an_end() {
    let mut t = Test::new(Way::Pending, 1, None);
    let begin = t.now.get();
    assert!(t.read("/a").is_err());
    assert!(t.now.get() - begin > 60_000_000);
}

#[test]
fn nobody_pretends_to_be_the_server() {
    let who = Some(Who { user: "u".into(), secret: crate::hash("p") });
    for (way, words) in [(Way::Unsigned, "can't prove"), (Way::Good, "would take anybody as a guest")] {
        let mut t = Test::new(way, 1, who.clone());
        let why = t.ask(|s| s.list(1, "/")).unwrap_err();
        assert!(why.contains(words), "{why}");
        assert!(!matches!(t.share.state(), State::Up(_)));
    }
}

#[test]
fn names_that_lead_elsewhere() {
    let mut t = Test::new(Way::Names, 1, None);
    let names: Vec<_> = t.ask(|s| s.list(1, "/")).unwrap().into_iter().map(|f| f.entry.name).collect();
    assert_eq!(names, ["Folder", "a"]);
    assert!(Test::new(Way::Endless, 1, None).ask(|s| s.list(1, "/")).unwrap_err().contains("more than"));
}
