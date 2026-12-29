//! The commands for the network, against a made-up one.
mod common;

use common::{Desk, Fake};
use luneo_beam_home::{Fault, Ipv4Addr, Kind, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Way, Why};
use std::{cell::RefCell, collections::BTreeMap, collections::VecDeque, rc::Rc};

const SERVER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 53);
const FAR: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
const SILENT: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 9);

struct Cable {
    way: Way,
    news: VecDeque<News>,
    stage: Stage,
    finished: bool,
    heard: Vec<u8>,
}

/// Its time goes on by a millisecond with every news that is asked for.
#[derive(Default)]
struct Wires {
    open: BTreeMap<u32, Cable>,
    next: u32,
    time: u64,
    /// What came to port 7 and all others.
    heard: Vec<u8>,
    /// Answers of the server for names are cut off.
    cut: bool,
}

#[derive(Clone, Default)]
struct Net1(Rc<RefCell<Wires>>);

fn dns(question: &[u8], cut: bool) -> Vec<u8> {
    let mut all = question.to_vec();
    let (mut name, mut at) = (String::new(), 12);
    while question[at] != 0 {
        let n = question[at] as usize;
        name += std::str::from_utf8(&question[at + 1..][..n]).unwrap();
        name.push('.');
        at += n + 1;
    }
    let kind = question[at + 2];
    (all[2], all[3]) = (0x81, 0x80);
    let mut record = |kind: u8, data: &[u8]| {
        all[7] += 1;
        all.extend([0xC0, 12, 0, kind, 0, 1, 0, 0, 1, 44, 0, data.len() as u8]);
        all.extend(data);
    };
    match (name.as_str(), kind) {
        ("far.example.", 1) => record(1, &FAR.octets()),
        ("silent.example.", 1) => record(1, &SILENT.octets()),
        ("far.example.", 15) => record(15, b"\x00\x0a\x04mail\xc0\x0c"),
        ("7.100.51.198.in-addr.arpa.", 12) => record(12, b"\x03far\x07example\x00"),
        ("far.example.", _) => (),
        _ => all[3] |= 3,
    }
    if cut {
        all[2] |= 2;
        all[7] = 0;
        all.truncate(question.len());
    }
    all
}

impl Net for Net1 {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 0, 2, 17), prefix: 24, router: Some(Ipv4Addr::new(192, 0, 2, 1)), names: vec![SERVER], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        let w = &mut *self.0.borrow_mut();
        w.next += 1;
        let mut news = VecDeque::new();
        let stage = match &way {
            Way::Tcp(to) if *to.ip() == SILENT => Stage::Opening,
            Way::Tcp(to) if [7, 23, 53].contains(&to.port()) => {
                if to.port() == 23 {
                    news.push_back(News::Bytes(b"hello\n".to_vec(), false));
                }
                Stage::Open(Some(*to))
            }
            Way::Tcp(_) => Stage::Failed(Fault::Other("refused".into())),
            Way::Listen(_) => {
                news.push_back(News::Bytes(b"a call\n".to_vec(), false));
                Stage::Ended(None)
            }
            _ => Stage::Open(None),
        };
        w.open.insert(w.next, Cable { way, news, stage, finished: false, heard: Vec::new() });
        Ok(LineId(w.next))
    }

    fn stage(&mut self, line: LineId) -> Stage {
        self.0.borrow().open.get(&line.0).map_or(Stage::Failed(Fault::NotFound), |c| c.stage.clone())
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        let w = &mut *self.0.borrow_mut();
        let c = w.open.get_mut(&line.0).unwrap();
        assert!(!c.finished, "sent after the end");
        // Never all at once.
        let some = &data[..data.len().min(3)];
        c.heard.extend(some);
        let Way::Tcp(to) = c.way else { panic!() };
        if to.port() == 53 {
            if c.heard.len() > 2 && c.heard.len() == 2 + c.heard[1] as usize {
                let answer = dns(&c.heard[2..], false);
                let mut bytes = (answer.len() as u16).to_be_bytes().to_vec();
                bytes.extend(answer);
                let rest = bytes.split_off(5);
                c.news.extend([News::Bytes(bytes, false), News::Bytes(rest, false)]);
            }
            return some.len();
        }
        w.heard.extend(some);
        if to.port() == 7 {
            c.news.push_back(News::Bytes(some.to_vec(), false));
        }
        some.len()
    }

    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], _: Option<u8>) -> Option<u64> {
        let w = &mut *self.0.borrow_mut();
        let (at, cut) = (w.time, w.cut);
        let news = &mut w.open.get_mut(&line.0).unwrap().news;
        if to == SocketAddrV4::new(SERVER, 53) {
            // Somebody else answers first, and an answer to something else comes.
            news.push_back(News::Packet { from: SocketAddrV4::new(FAR, 53), data: dns(data, false), at });
            let mut wrong = dns(data, false);
            wrong[0] ^= 1;
            news.push_back(News::Packet { from: to, data: wrong, at });
            news.push_back(News::Packet { from: to, data: dns(data, cut), at: at + 12_340 });
        } else if to.port() == 7 {
            news.push_back(News::Packet { from: to, data: data.to_vec(), at });
        }
        Some(at)
    }

    fn echo(&mut self, line: LineId, to: Ipv4Addr, number: u16, bytes: usize, hops: Option<u8>) -> Option<u64> {
        let w = &mut *self.0.borrow_mut();
        let at = w.time;
        let news = &mut w.open.get_mut(&line.0).unwrap().news;
        match hops.unwrap_or(64) {
            1 => news.push_back(News::Lost { from: Ipv4Addr::new(192, 0, 2, 1), number, why: Why::Hops, at: at + 500 }),
            // This router says nothing.
            2 => (),
            _ if to == SILENT => (),
            _ => news.push_back(News::Echo { from: to, number, bytes, ttl: 57, at: at + 12_340 }),
        }
        Some(at)
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        let w = &mut *self.0.borrow_mut();
        w.time += 1000;
        w.open.get_mut(&line.0)?.news.pop_front()
    }

    fn finish(&mut self, line: LineId) {
        let w = &mut *self.0.borrow_mut();
        let c = w.open.get_mut(&line.0).unwrap();
        c.finished = true;
        if let Way::Tcp(_) = c.way {
            c.stage = Stage::Ended(None);
        }
    }

    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}

    fn close(&mut self, line: LineId) {
        assert!(self.0.borrow_mut().open.remove(&line.0).is_some(), "closed twice");
    }
}

fn desk() -> (Desk, Net1) {
    let net = Net1::default();
    let mut world = Fake::new();
    world.net = Box::new(net.clone());
    (Desk::new(world, "/home", 80), net)
}

/// Until the command has ended. All its lines have to be closed then.
fn run(d: &mut Desk, net: &Net1, line: &str) -> String {
    d.shell.text(&format!("{line}\n"));
    for _ in 0..60_000 {
        d.turn();
        if !d.shell.is_busy() {
            d.settle();
            assert!(net.0.borrow().open.is_empty(), "{line}: left open");
            return d.last();
        }
    }
    panic!("{line}: never ends: {}", d.last());
}

#[test]
fn names() {
    let (mut d, net) = desk();
    assert_eq!(run(&mut d, &net, "nslookup far.example"), "Server: 192.0.2.53\nAddress: 198.51.100.7");
    assert_eq!(run(&mut d, &net, "nslookup 198.51.100.7"), "Server: 192.0.2.53\nName: far.example");
    assert!(run(&mut d, &net, "nslookup no.example").contains("no.example: there is no such name"));
    assert!(run(&mut d, &net, "nslookup a..b").contains("no name can be like this"));
    assert_eq!(run(&mut d, &net, "dig far.example mx +short"), "10 mail.far.example.");
    let all = run(&mut d, &net, "dig @192.0.2.53 far.example");
    assert!(all.contains(";; NOERROR, id ") && all.contains("far.example. 300 IN A 198.51.100.7") && all.contains(";; 12.3 ms from 192.0.2.53"), "{all}");
    assert_eq!(run(&mut d, &net, "dig -x 198.51.100.7 +short"), "far.example.");
    assert!(run(&mut d, &net, "dig no.example").contains("NXDOMAIN"));
    // Too long for a packet: over a line.
    net.0.borrow_mut().cut = true;
    assert_eq!(run(&mut d, &net, "dig far.example +short"), "198.51.100.7");
}

#[test]
fn echoes() {
    let (mut d, net) = desk();
    let said = run(&mut d, &net, "ping -c 2 far.example");
    assert_eq!(said, "far.example is 198.51.100.7, 56 bytes\n1: 56 bytes from 198.51.100.7, ttl 57, 12.3 ms\n2: 56 bytes from 198.51.100.7, ttl 57, 12.3 ms\n2 sent, 2 came back, 0 % lost\nshortest 12.3 ms, average 12.3 ms, longest 12.3 ms");
    let said = run(&mut d, &net, "ping -c 2 198.51.100.9 || echo bad");
    assert!(said.contains("1: no answer\n2: no answer\n2 sent, 0 came back, 100 % lost\nbad"), "{said}");
    assert!(run(&mut d, &net, "ping -c 1 -t 1 198.51.100.7").contains("1: 192.0.2.1 says: too many routers on the way"));
    assert!(run(&mut d, &net, "ping -c 0x far.example").contains("takes a number"));
    // Through a pipe, and only as much as is wanted.
    assert_eq!(run(&mut d, &net, "ping -c 0 198.51.100.7 | grep ttl | head 1 | cut -d , -f 2"), " ttl 57");
}

#[test]
fn stopped() {
    let (mut d, net) = desk();
    for line in ["ping -c 0 198.51.100.7", "nc 198.51.100.9 80", "nc 198.51.100.7 7", "nslookup x 198.51.100.9"] {
        for turns in [1, 2, 3, 4, 5, 9, 200] {
            d.shell.text(&format!("{line}\n"));
            (0..turns).for_each(|_| d.turn());
            d.shell.key(0xE0, true);
            d.press(6);
            d.shell.key(0xE0, false);
            d.settle();
            assert!(!d.shell.is_busy() && net.0.borrow().open.is_empty(), "{line} after {turns}");
        }
    }
}

#[test]
fn the_way() {
    let (mut d, net) = desk();
    let said = run(&mut d, &net, "traceroute far.example");
    assert_eq!(said, "to 198.51.100.7, over 30 routers at most\n 1  192.0.2.1 0.50 ms 0.50 ms 0.50 ms\n 2  * * *\n 3  far.example (198.51.100.7) 12.3 ms 12.3 ms 12.3 ms");
    let said = run(&mut d, &net, "traceroute -n -m 3 -q 1 198.51.100.9 || echo not there");
    assert!(said.ends_with(" 3  *\nnot there"), "{said}");
}

#[test]
fn lines() {
    let (mut d, net) = desk();
    assert_eq!(run(&mut d, &net, "echo Hallo Grüße | nc far.example 7"), "Hallo Grüße");
    assert_eq!(run(&mut d, &net, "echo packet | nc -u -w 1 198.51.100.7 7"), "packet");
    assert_eq!(run(&mut d, &net, "nc -l 99 < /dev/null; nc -l 99").lines().last(), Some("a call"));
    assert!(run(&mut d, &net, "nc far.example 81 || echo no").contains("nc: refused"));
    assert!(run(&mut d, &net, "nc -w 1 198.51.100.9 7").contains("no answer"));
    assert_eq!(run(&mut d, &net, "nc -z far.example 5-9"), "far.example 7 open");
    // More than fits at once, into a file.
    d.world.put("/home/large", Kind::File, "0123456789\n".repeat(900).as_bytes());
    run(&mut d, &net, "nc 198.51.100.7 7 < large > back");
    assert_eq!(d.world.data("/home/back"), d.world.data("/home/large"));
}

#[test]
fn typed() {
    let (mut d, net) = desk();
    d.shell.text("nc far.example 23\n");
    (0..300).for_each(|_| d.turn());
    assert!(d.last().contains("hello"), "{}", d.last());
    d.shell.text("who is there\n");
    (0..100).for_each(|_| d.turn());
    d.shell.text("bye\n");
    (0..100).for_each(|_| d.turn());
    assert_eq!(net.0.borrow().heard, b"who is there\nbye\n");
    // The other side hangs up: the next line is a command again.
    net.0.borrow_mut().open.values_mut().for_each(|c| c.stage = Stage::Ended(None));
    (0..100).for_each(|_| d.turn());
    assert!(!d.shell.is_busy());
    assert_eq!(d.run("echo there"), "there");
}

#[test]
fn words_without_a_line_end() {
    let (mut d, net) = desk();
    let say = |d: &mut Desk, words: &str| {
        net.0.borrow_mut().open.values_mut().for_each(|c| c.news.push_back(News::Bytes(words.into(), false)));
        (0..300).for_each(|_| d.turn());
    };
    d.shell.text("nc far.example 23\n");
    (0..300).for_each(|_| d.turn());
    say(&mut d, "login: ");
    assert!(d.last().ends_with("hello\nlogin:"), "{}", d.last());
    d.shell.text("me\n");
    say(&mut d, "good day\r\nmore");
    assert!(d.last().ends_with("hello\nlogin: me\ngood day\nmore"), "{}", d.last());
    say(&mut d, " and more\n");
    say(&mut d, "end\n");
    assert!(d.last().ends_with("\nmore and more\nend"), "{}", d.last());
}

#[test]
fn a_ping_that_is_stopped_says_how_it_went() {
    let (mut d, _) = desk();
    for (line, said) in [("ping -c 0 far.example", true), ("ping -c 0 far.example | grep ttl", false)] {
        d.shell.text(&format!("{line}\n"));
        (0..3000).for_each(|_| d.turn());
        d.shell.key(0xE0, true);
        d.press(6);
        d.shell.key(0xE0, false);
        let all = d.last();
        let end: Vec<_> = all.lines().rev().take(3).collect();
        assert_eq!(end[0], "stopped");
        assert_eq!(end[1].starts_with("shortest 12.3 ms, average 12.3 ms") && end[2].ends_with("came back, 0 % lost"), said, "{all}");
    }
    assert!(!d.run("echo a").contains("lost"));
}

#[test]
fn without_a_network() {
    let mut d = Desk::new(Fake::new(), "/home", 80);
    assert!(d.run("ping far.example").contains("ping: no network yet"));
    assert!(d.run("nc 198.51.100.7 7").contains("nc: no network"));
    assert!(d.run("ping").contains("Use: ping"));
}
