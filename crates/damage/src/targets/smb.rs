//! A server in the network whose answers are the input: the login, folders, files.

use super::{Input, KB, MB, pieces};
use crate::Target;
use luneo_beam_home::Answer;
use luneo_beam_smb::{Goal, Link, Share, Who, Wire, hash};
use std::cell::Cell;
use std::task::Poll;

pub const ALL: &[Target] = &[
    Target { name: "smb-guest", seeds: || seeds(false), run: |d| talk(d, false), longest: 8 * KB, memory: 4 * MB, cases: 1500 },
    Target { name: "smb-login", seeds: || seeds(true), run: |d| talk(d, true), longest: 4 * KB, memory: 4 * MB, cases: 1500 },
];

const HEAD: usize = 64;
const CREATE: u16 = 5;

struct Server<'a> {
    link: Link,
    came: Vec<u8>,
    out: Vec<u8>,
    /// Each answer: a byte that says what else is wrong, the status, the body. An empty one: as it should be.
    answers: Input<'a>,
    said: Vec<Vec<u8>>,
    listed: bool,
}

fn short(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn long(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Numbers one behind the other: how many bytes, and which.
fn numbers(all: &[(usize, u64)]) -> Vec<u8> {
    all.iter().flat_map(|(n, v)| v.to_le_bytes().into_iter().chain([0; 64]).take(*n)).collect()
}

fn entry(name: &str, folder: bool, last: bool) -> Vec<u8> {
    let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let len = (64 + name.len()).next_multiple_of(8);
    let mut e = numbers(&[(4, if last { 0 } else { len as u64 }), (4, 0), (16, 0), (8, 133_000_000_000_000_000), (8, 0), (8, 5000), (8, 0), (4, if folder { 0x10 } else { 0x80 }), (4, name.len() as u64)]);
    e.extend(name);
    e.resize(len, 0);
    e
}

impl Server<'_> {
    /// What a good one says: status and body.
    fn good(&mut self, p: &[u8]) -> (u32, Vec<u8>) {
        let body = &p[HEAD..];
        let status = |s| (s, numbers(&[(2, 9), (7, 0)]));
        match short(p, 12) {
            // 3.1.1 with its three contexts.
            0 => (0, [
                numbers(&[(2, 65), (2, 1), (2, 0x0311), (2, 3), (16, 7), (4, 0x44), (4, 1 << 20), (4, 1 << 20), (4, 1 << 20), (8, 1 << 56), (8, 0), (2, 128), (2, 0), (4, 128)]),
                numbers(&[(2, 1), (2, 38), (4, 0), (2, 1), (2, 32), (2, 1), (32, 9), (2, 0)]),
                numbers(&[(2, 2), (2, 4), (4, 0), (2, 1), (2, 2), (4, 0)]), numbers(&[(2, 8), (2, 4), (4, 0), (2, 1), (2, 0)]),
            ].concat()),
            1 if body.len() > 32 && long(&body[24..], 8) == 1 => {
                let challenge = [b"NTLMSSP\0".to_vec(), numbers(&[(4, 2), (2, 0), (2, 0), (4, 56), (4, 0xE28A_8215), (8, 7), (8, 0), (2, 16), (2, 16), (4, 56), (8, 0), (2, 7), (2, 8), (8, 5), (4, 0)])].concat();
                (0xC000_0016, [numbers(&[(2, 9), (2, 0), (2, 72), (2, challenge.len() as u64)]), challenge].concat())
            }
            1 => (0, numbers(&[(2, 9), (2, 1), (2, 72), (2, 0)])),
            3 => (0, numbers(&[(2, 16), (1, 1), (1, 0), (4, 0), (4, 0), (4, 0x1F01FF)])),
            CREATE => {
                self.listed = false;
                (0, numbers(&[(2, 89), (2, 0), (4, 1), (32, 0), (8, 0), (8, 5000), (4, 0), (4, 0), (16, 5), (8, 0)]))
            }
            6 => (0, numbers(&[(2, 60), (58, 0)])),
            8 => {
                let (len, from) = (long(body, 4), long(body, 8));
                let data = vec![7; 5000usize.saturating_sub(from).min(len)];
                (0, [numbers(&[(2, 17), (1, 80), (1, 0), (4, data.len() as u64), (8, 0)]), data].concat())
            }
            9 => (0, numbers(&[(2, 17), (2, 0), (4, long(body, 4) as u64), (8, 0)])),
            14 if self.listed => status(0x8000_0006),
            14 => {
                self.listed = true;
                let list = [entry("Folder", true, false), entry("a", false, false), entry("Ein längerer Name.d64", false, true)].concat();
                (0, [numbers(&[(2, 9), (2, 72), (4, list.len() as u64)]), list].concat())
            }
            16 => (0, numbers(&[(2, 9), (2, 72), (4, 32), (8, 1000), (8, 500), (8, 500), (4, 8), (4, 512)])),
            17 => (0, numbers(&[(2, 2)])),
            11 => status(0xC000_0010),
            _ => (0, numbers(&[(2, 4), (2, 0)])),
        }
    }

    fn work(&mut self) {
        while let Some(len) = self.came.first_chunk::<4>().map(|c| u32::from_be_bytes([0, c[1], c[2], c[3]]) as usize).filter(|len| 4 + len <= self.came.len()) {
            let packet: Vec<u8> = self.came.drain(..4 + len).skip(4).collect();
            if packet.len() < HEAD || packet[0] == 0xFD {
                self.link = Link::Closed("it wants to be encrypted");
                return;
            }
            self.reply(&packet);
        }
    }

    fn reply(&mut self, packet: &[u8]) {
        let (mut from, mut out) = (0, vec![0; 4]);
        let mut how = 0;
        loop {
            let next = long(packet, from + 20);
            let part = &packet[from..if next == 0 { packet.len() } else { from + next }];
            let good = self.good(part);
            let input = self.answers.piece();
            let (status, body) = match input {
                [h, a, b, c, d, body @ ..] => {
                    how = *h;
                    (u32::from_le_bytes([*a, *b, *c, *d]), body.to_vec())
                }
                _ => good,
            };
            self.said.push([&[0][..], &status.to_le_bytes(), &body].concat());
            let start = out.len();
            // The number of the request, so that somebody waits for it.
            out.extend([b"\xFESMB", &64u16.to_le_bytes()[..], &[1, 0], &status.to_le_bytes(), &part[12..14], &[8, 0], &[1 | (how & 2), 0, 0, 0], &[0; 4], &part[24..32], &part[32..40], &[9, 0, 0, 0, 0, 0, 0, 0], &[0; 16]].concat());
            out.extend(&body);
            from += next;
            if next == 0 {
                break;
            }
            out.resize((out.len() - 4).next_multiple_of(8) + 4, 0);
            let len = if how & 4 != 0 { how as u32 } else { (out.len() - start) as u32 };
            out[start + 20..start + 24].copy_from_slice(&len.to_le_bytes());
        }
        if how & 8 != 0 {
            // The head itself is in the input, too.
            let head = self.answers.piece();
            out.iter_mut().skip(4).zip(head).for_each(|(to, b)| *to ^= b);
        }
        let len = if how & 16 != 0 { how as u32 * 3 } else { (out.len() - 4) as u32 };
        out[..4].copy_from_slice(&len.to_be_bytes());
        self.out.extend(out);
        if how & 0xE0 == 0xE0 {
            self.link = Link::Closed("the server hung up");
        }
    }
}

impl Wire for Server<'_> {
    fn call(&mut self) {
        self.link = Link::Open;
        self.came.clear();
        self.out.clear();
    }

    fn state(&self) -> Link {
        self.link
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        if !self.out.is_empty() {
            let n = take(&self.out);
            self.out.drain(..n);
        }
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.came.extend(bytes);
        self.work();
        bytes.len()
    }

    fn hang_up(&mut self) {
        self.link = Link::Closed("hung up");
    }
}

struct Test<'a> {
    share: Share,
    server: Server<'a>,
    now: Cell<u64>,
}

impl<'a> Test<'a> {
    fn new(data: &'a [u8], login: bool) -> Self {
        let who = login.then(|| Who { user: "u".into(), secret: hash("p") });
        let server = Server { link: Link::Closed(""), came: Vec::new(), out: Vec::new(), answers: Input(data), said: Vec::new(), listed: false };
        Self { share: Share::new(Goal { server: "nas".into(), share: "x".into(), who }), server, now: Cell::new(1_000_000) }
    }

    fn ask<T>(&mut self, mut ask: impl FnMut(&mut Share) -> Answer<T>) -> Option<T> {
        let begin = self.now.get();
        loop {
            self.now.set(self.now.get() + 1000);
            let now = &self.now;
            self.share.poll(&mut self.server, &|| now.get(), now.get(), 1_700_000_000);
            if self.server.out.is_empty() {
                self.now.set(self.now.get() + 500_000);
            }
            if let Poll::Ready(done) = ask(&mut self.share) {
                return done.ok();
            }
            assert!(self.now.get() < begin + 1_000_000_000, "it waits for ever");
        }
    }

    fn everything(&mut self) {
        self.ask(|s| s.list(1, "/"));
        self.ask(|s| s.find(1, "/a"));
        let mut buffer = vec![0; 3000];
        for at in [0, 3000, 5000] {
            self.ask(|s| s.read(1, "/a", at, &mut buffer));
        }
        self.ask(|s| s.write(1, "/c", 0, &[3; 2000]));
        self.ask(|s| s.write(1, "/c", 2000, &[3; 2000]));
        self.ask(|s| s.settle(1, "/"));
        self.ask(|s| s.rename(1, "/c", "/d", true));
        self.ask(|s| s.room(1));
        self.ask(|s| s.make_folder(1, "/e"));
        self.ask(|s| s.remove(1, "/e"));
        self.ask(|s| s.patch(1, "/a", 10, &[1; 100]));
        self.ask(|s| s.leave());
        _ = (self.share.state(), self.share.take_log(), self.share.is_quiet());
    }
}

fn seeds(login: bool) -> Vec<Vec<u8>> {
    let mut t = Test::new(&[], login);
    t.everything();
    let said: Vec<&[u8]> = t.server.said.iter().map(|s| &s[..]).collect();
    // 3.0.2, with neither contexts nor a hash.
    let mut old = t.server.said.clone();
    if let Some(first) = old.first_mut() {
        first[5 + 4..5 + 6].copy_from_slice(&0x0302u16.to_le_bytes());
        first.truncate(5 + 64);
    }
    vec![pieces(&said), pieces(&old.iter().map(|s| &s[..]).collect::<Vec<_>>())]
}

fn talk(data: &[u8], login: bool) {
    Test::new(data, login).everything();
}
