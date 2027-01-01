//! SSH in both directions: a stranger at the door, somebody who was let in, and a host that was called.

use super::{Input, KB, MB, pieces};
use crate::Target;
use crate::common::Fake;
use crate::ssh::{Frame, Peer, Said, kexinit, string};
use ed25519_dalek::SigningKey;
use flyback_home::{Kind, Known, World, places};
use flyback_remote::{Caller, Remote, Scene, Stage, State, Step, Wire, keys, print};
use flyback_shell::{Layout, Shell};
use std::cell::Cell;

pub const ALL: &[Target] = &[
    Target { name: "ssh-door", seeds: strangers, run: |d| _ = door(d, false), longest: 8 * KB, memory: 8 * MB, cases: 300 },
    Target { name: "ssh-inside", seeds: guests, run: |d| _ = door(d, true), longest: 8 * KB, memory: 24 * MB, cases: 300 },
    Target { name: "ssh-away", seeds: hosts, run: |d| _ = away(d), longest: 8 * KB, memory: 8 * MB, cases: 300 },
    Target { name: "sftp-answers", seeds: replies, run: client, longest: 8 * KB, memory: 4 * MB, cases: 2000 },
];

/// Both of them are made up.
const KNOWN: [u8; 32] = [1; 32];
const STRANGER: [u8; 32] = [2; 32];

/// How a packet is made from its piece: the first byte.
const SIGNED: u8 = 1;
const AS_IT_IS: u8 = 2;
const PADDING: u8 = 4;
const LENGTH: u8 = 8;
const NEW_KEYS: u8 = 16;
/// Not a packet at all.
const PLAIN: u8 = 32;

/// The rest of the input behind the first four pieces: packets.
fn send(peer: &mut Peer, piece: &[u8]) {
    let mut input = Input(piece);
    let how = input.byte();
    if how & PLAIN != 0 {
        return peer.out.extend(input.0);
    }
    if how & NEW_KEYS != 0 {
        return peer.exchange();
    }
    let mut frame = Frame::default();
    if how & PADDING != 0 {
        frame.padding = Some(input.byte());
    }
    if how & LENGTH != 0 {
        frame.length = Some(u32::from(input.word()) << (input.byte() % 17));
    }
    let mut packet = input.0.to_vec();
    if how & SIGNED != 0 {
        packet = peer.sign(&packet);
    }
    if how & AS_IT_IS == 0 && packet.first() == Some(&94) && packet.len() >= 9 {
        // Data of a channel, and in it a packet of SFTP: the lengths.
        let n = packet.len() as u32 - 9;
        packet[5..9].copy_from_slice(&n.to_be_bytes());
        if n >= 5 {
            packet[9..13].copy_from_slice(&(n - 4).to_be_bytes());
        }
    }
    peer.send(&packet, frame);
}

fn said(input: &mut Input) -> Said {
    Said { version: input.piece().to_vec(), init: input.piece().to_vec(), exchange: input.piece().to_vec(), newkeys: input.piece().to_vec() }
}

struct Net<'a> {
    peer: &'a mut Peer,
    open: &'a mut bool,
    ended: bool,
}

impl Wire for Net<'_> {
    fn is_open(&self) -> bool {
        *self.open
    }

    fn from(&self) -> String {
        "192.0.2.9".into()
    }

    fn listen(&mut self, _: bool) {}

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        let n = take(&self.peer.out);
        assert!(n <= self.peer.out.len());
        self.peer.out.drain(..n);
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.peer.feed(bytes);
        bytes.len()
    }

    fn has_ended(&self) -> bool {
        self.ended
    }

    fn close(&mut self) {
        *self.open = false;
    }
}

struct Screen;

impl Stage for Screen {
    fn scene(&self) -> Scene {
        Scene::Shell
    }

    fn menu(&self) -> bool {
        false
    }

    fn keyboard(&self) -> Layout {
        Layout::German
    }

    fn size(&self) -> (usize, usize) {
        (320, 200)
    }

    fn page(&self) -> usize {
        1
    }

    fn line(&mut self, y: usize, out: &mut [u32]) {
        out.fill(y as u32);
    }

    fn act(&mut self, _: Step) {}

    fn holds(&self) -> bool {
        false
    }

    fn release(&mut self) {}

    fn paused(&self) -> Option<u64> {
        None
    }
}

/// This device is called. Whoever isn't known must never be anybody. The kinds of its packets come back.
fn door(data: &[u8], known: bool) -> (Vec<u8>, Vec<String>) {
    let mut input = Input(data);
    let key = if known { KNOWN } else { STRANGER };
    let mut peer = Peer::new(true, key, said(&mut input));
    let mut world = Fake::empty();
    world.put("/games", Kind::Folder, b"");
    world.put("/games/a.d64", Kind::Game, &[7; 3000]);
    let public = SigningKey::from_bytes(&KNOWN).verifying_key().to_bytes();
    world.put("/ssh", Kind::Folder, b"");
    world.put(places::HOST, Kind::File, &[b'5'; 64]);
    world.put(places::KNOWN, Kind::File, keys::write(&[Known { key: public, print: print(&public), name: "somebody".into() }], false).as_bytes());
    let (mut shell, mut remote) = (Shell::new(Layout::German, "/"), Remote::default());
    let now = Cell::new(1_000_000);
    let clock = || {
        now.set(now.get() + 50);
        now.get()
    };
    // The card is read first.
    (0..100).for_each(|_| remote.keep(&mut world, now.get()));
    assert!(world.door().is_open() && world.door().host.is_some());
    let mut open = true;
    let mut signed = !known;
    let mut quiet = 0;
    for turn in 0.. {
        assert!(turn < 20_000, "it doesn't end");
        now.set(now.get() + 1000);
        let before = (peer.out.len(), peer.heard.len());
        let ended = quiet > 3 && input.is_empty();
        remote.wire(0, &mut Net { peer: &mut peer, open: &mut open, ended }, world.door(), &clock);
        remote.poll(&mut shell, &mut world, 80, now.get());
        remote.files(&mut world);
        remote.control(&mut world, &mut Screen, &clock);
        remote.record(world.door(), &mut |_, _| None);
        shell.turn(&mut world, 80);
        if !known {
            assert!(!remote.is_here() && remote.size().is_none(), "a stranger came in");
        }
        if !open {
            break;
        }
        // The next one as soon as nothing moves any more.
        quiet = if before == (peer.out.len(), peer.heard.len()) { quiet + 1 } else { 0 };
        if peer.ready && peer.out.is_empty() && !signed {
            signed = true;
            enter(&mut peer);
        } else if quiet > if peer.ready { 0 } else { 3 } && !input.is_empty() {
            send(&mut peer, input.piece());
            quiet = 0;
        } else if quiet > 60 {
            break;
        }
    }
    remote.wire(0, &mut Net { peer: &mut peer, open: &mut false, ended: true }, world.door(), &clock);
    remote.poll(&mut shell, &mut world, 80, now.get());
    (peer.heard, remote.log)
}

fn wish(peer_key: [u8; 32], user: &str, signed: bool) -> Vec<u8> {
    let key = SigningKey::from_bytes(&peer_key);
    [&[50][..], &string(user.as_bytes()), &string(b"ssh-connection"), &string(b"publickey"), &[signed as u8], &string(b"ssh-ed25519"), &string(&crate::ssh::public(&key))].concat()
}

fn enter(peer: &mut Peer) {
    peer.send(&[&[5][..], &string(b"ssh-userauth")].concat(), Frame::default());
    let wish = peer.sign(&wish(KNOWN, "me", true));
    peer.send(&wish, Frame::default());
}

/// Four pieces for the exchange of keys, then packets.
fn talk(exchange: [&[u8]; 4], packets: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let packets: Vec<Vec<u8>> = packets.iter().map(|(how, p)| [&[*how][..], p].concat()).collect();
    let all: Vec<&[u8]> = exchange.into_iter().chain(packets.iter().map(|p| &p[..])).collect();
    pieces(&all)
}

const NONE: [&[u8]; 4] = [b""; 4];

fn strangers() -> Vec<Vec<u8>> {
    let service = || (0, [&[5][..], &string(b"ssh-userauth")].concat());
    let none = (0, [&[50][..], &string(b"me"), &string(b"ssh-connection"), &string(b"none")].concat());
    let password = (0, [&[50][..], &string(b"me"), &string(b"ssh-connection"), &string(b"password"), &[0], &string(b"secret")].concat());
    let strict = kexinit("curve25519-sha256,ext-info-c,kex-strict-c-v00@openssh.com", "chacha20-poly1305@openssh.com,aes256-ctr");
    let hybrid = kexinit("mlkem768x25519-sha256", "aes256-ctr");
    let half = [&[30][..], &string(&[3; 1184 + 32])].concat();
    vec![
        talk(NONE, &[service(), none.clone(), password, (0, wish(STRANGER, "me", false)), (SIGNED, wish(STRANGER, "me", true)), (0, wish(KNOWN, "me", false)), (SIGNED, wish(KNOWN, "me", true))]),
        talk([b"SSH-2.0-other words\r\n", &strict, b"", b""], &[service(), none, (NEW_KEYS, vec![]), (0, session(0)), (0, vec![2, 0, 0, 0, 0]), (0, [&[1, 0, 0, 0, 11][..], &string(b"bye"), &string(b"")].concat())]),
        talk([b"", &hybrid, &half, b""], &[]),
        talk(NONE, &[(PADDING | LENGTH, vec![9, 100, 0, 0, 2, 0, 0, 0, 0]), (PLAIN, vec![1; 50])]),
    ]
}

fn session(channel: u32) -> Vec<u8> {
    [&[90][..], &string(b"session"), &channel.to_be_bytes(), &0x20_0000u32.to_be_bytes(), &0x8000u32.to_be_bytes()].concat()
}

fn request(kind: &str, rest: &[u8]) -> (u8, Vec<u8>) {
    (0, [&[98, 0, 0, 0, 0][..], &string(kind.as_bytes()), &[1], rest].concat())
}

/// Data for the channel; its lengths are put in when it is sent.
fn words(data: &[u8]) -> (u8, Vec<u8>) {
    (0, [&[94, 0, 0, 0, 0, 0, 0, 0, 0][..], data].concat())
}

fn guests() -> Vec<Vec<u8>> {
    let pty = [string(b"xterm-256color"), [80u32, 25, 0, 0].iter().flat_map(|n| n.to_be_bytes()).collect(), string(&[1, 0, 0, 0, 3, 0])].concat();
    let sftp = |kind: u8, parts: &[&[u8]]| words(&[&[0, 0, 0, 0, kind, 0, 0, 0, 7][..], &parts.concat()].concat());
    let path = |p: &str| string(p.as_bytes());
    let handle = string(&0u32.to_be_bytes());
    let file = |kind, more: &[&[u8]]| sftp(kind, &[&[&path("/games/a.d64")[..]][..], more].concat());
    let open = |flags: u8| file(3, &[&[0, 0, 0, flags], &[0; 4]]);
    let start = |name| vec![(0, session(0)), request("subsystem", &string(name))];
    let more = |begin: Vec<(u8, Vec<u8>)>, rest: Vec<(u8, Vec<u8>)>| talk(NONE, &[begin, rest].concat());
    use flyback_control::Ask;
    let steps = vec![Step::Key(4, true), Step::Rest(20), Step::Key(4, false), Step::Mouse(3, -3, 1), Step::Button(0, true), Step::Pad(0, 5)];
    let asks = [Ask::State, Ask::Picture, Ask::Act(steps), Ask::Wait { still: Some(100), most: 1000, spare: 2 }, Ask::Bring(0), Ask::Insert { drive: 0, disk: Some(1) }];
    let typed = |keys: &[u8]| (AS_IT_IS, [&[94, 0, 0, 0, 0][..], &string(keys)].concat());
    let end = || vec![(0, vec![96, 0, 0, 0, 0]), (0, vec![97, 0, 0, 0, 0])];
    vec![
        more(vec![(0, session(0)), request("pty-req", &pty), request("env", &[string(b"LANG"), string(b"C")].concat()), request("shell", b"")], [vec![(AS_IT_IS, [&[94, 0, 0, 0, 0][..], &string(b"ls\r\x1b[A\x1b[200~x\x1b[201~\r")].concat()), request("window-change", &[0, 0, 0, 90, 0, 0, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0]), (0, vec![93, 0, 0, 0, 0, 0, 0, 1, 0]), (NEW_KEYS, vec![])], end()].concat()),
        // A terminal that says what it can do, and what is pasted into a line and into a command that reads.
        more(vec![(0, session(0)), request("pty-req", &pty), request("shell", b"")], [vec![typed(b"\x1bP>|kitty(0.40.1)\x1b\\\x1bP1$r48:2:1:2:3m\x1b\\\x1b[?2026;2$y\x1b[?62;4c"), typed(b"\x1b[200~echo a\recho b\r\x1b[201~\r"), request("window-change", &[0, 0, 0, 200, 0, 0, 0, 60, 0, 0, 0, 0, 0, 0, 0, 0]), typed(b"read a; read b\r"), typed(b"\x1b[200~one\ttwo\r\nthree\rfour\x1b[201~"), typed(b"\x1b[20;2~\x1b[<0;3;1M\x1b[<0;3;1m\x1b[21~ls /\r"), request("window-change", &[0, 0, 0, 5, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]), typed(b"\x1b]0;x\x07\x1b_Gi=1;OK\x1b\\\x03")], end()].concat()),
        more(vec![(0, session(0)), request("exec", &string(b"ls /games"))], end()),
        more(start(b"sftp"), [vec![words(&[0, 0, 0, 0, 1, 0, 0, 0, 3]), sftp(16, &[&path(".")]), sftp(17, &[&path("/games")]), sftp(11, &[&path("/games")]), sftp(12, &[&handle]), sftp(12, &[&handle]), sftp(4, &[&handle])], end()].concat()),
        more(start(b"sftp"), vec![words(&[0, 0, 0, 0, 1, 0, 0, 0, 3]), open(1), sftp(8, &[&handle]), sftp(5, &[&handle, &[0; 8], &[0, 0, 40, 0]]), sftp(4, &[&handle]), open(0x1A), sftp(6, &[&handle, &[0; 8], &string(b"some data")]), sftp(4, &[&handle])]),
        more(start(b"sftp"), vec![words(&[0, 0, 0, 0, 1, 0, 0, 0, 3]), sftp(14, &[&path("/new"), &[0; 4]]), sftp(18, &[&path("/games/a.d64"), &path("/new/b.d64")]), sftp(13, &[&path("/new/b.d64")]), sftp(15, &[&path("/new")]), sftp(200, &[&path("posix-rename@openssh.com"), &path("/a"), &path("/b")]), file(9, &[&[0, 0, 0, 1], &[0; 8]])]),
        more(start(flyback_control::NAME.as_bytes()), asks.iter().map(|a| (AS_IT_IS, [&[94, 0, 0, 0, 0][..], &string(&a.write())].concat())).collect()),
        more(start(flyback_record::NAME.as_bytes()), vec![(AS_IT_IS, [&[94, 0, 0, 0, 0][..], &string(&[1, 1])].concat())]),
    ]
}

/// This device calls. The host's packets come one after the other.
fn away(data: &[u8]) -> (State, Vec<u8>) {
    let mut input = Input(data);
    let how = input.byte();
    let mut peer = Peer::new(false, STRANGER, said(&mut input));
    let mut caller = match how & 3 {
        0 => Caller::new("me".into(), None, "xterm-256color".into(), (80, 25)),
        1 => Caller::new("me".into(), Some("ls".into()), "xterm".into(), (80, 25)),
        _ => Caller::files("me".into()),
    };
    let host = SigningKey::from_bytes(&STRANGER).verifying_key().to_bytes();
    let trusted = (how & 4 == 0).then_some(host);
    caller.begin(trusted, (how & 8 == 0).then_some(KNOWN));
    let now = Cell::new(1_000_000);
    let clock = || {
        now.set(now.get() + 50);
        now.get()
    };
    let (mut quiet, mut told) = (0, 0);
    for turn in 0.. {
        assert!(turn < 20_000, "it doesn't end");
        let before = (peer.out.len(), peer.heard.len());
        let n = caller.feed(&peer.out);
        peer.out.drain(..n);
        caller.turn(&clock);
        let out = caller.output().to_vec();
        caller.sent(out.len());
        peer.feed(&out);
        while let Some(flyback_home::News::Bytes(bytes, _)) = caller.news() {
            told += bytes.len();
        }
        if trusted.is_none() {
            assert!(!matches!(caller.state(), State::Open | State::Ended(_)) && !peer.heard.contains(&50), "a host that nobody trusts");
        }
        if !matches!(caller.state(), State::Greets | State::Open) {
            caller.trust(true);
            caller.password(Some("secret".into()));
            break;
        }
        if turn == 30 {
            caller.send(b"some words");
            caller.resize((100, 40));
        }
        quiet = if before == (peer.out.len(), peer.heard.len()) { quiet + 1 } else { 0 };
        if quiet > if peer.ready { 0 } else { 3 } && !input.is_empty() {
            send(&mut peer, input.piece());
            quiet = 0;
        } else if quiet > 40 {
            break;
        }
    }
    let state = caller.state().clone();
    caller.finish();
    caller.turn(&clock);
    caller.hung_up("over");
    assert!(told <= data.len() + 1000);
    (state, peer.heard)
}

fn hosts() -> Vec<Vec<u8>> {
    let accept = || (0, [&[6][..], &string(b"ssh-userauth")].concat());
    let failure = || (0, [&[51][..], &string(b"publickey,password"), &[0]].concat());
    let open = || (0, [&[91][..], &[0, 0, 0, 0], &[0, 0, 0, 0], &0x20_0000u32.to_be_bytes(), &0x8000u32.to_be_bytes()].concat());
    let success = || (0, vec![99, 0, 0, 0, 0]);
    let data = |text: &[u8]| (AS_IT_IS, [&[94, 0, 0, 0, 0][..], &string(text)].concat());
    let end = |kind: &str, rest: &[u8]| (0, [&[98, 0, 0, 0, 0][..], &string(kind.as_bytes()), &[0], rest].concat());
    let error = (0, [&[95, 0, 0, 0, 0, 0, 0, 0, 1][..], &string(b"oh")].concat());
    let banner = (0, [&[53][..], &string(b"Welcome\n"), &string(b"")].concat());
    let info = (0, [&[7, 0, 0, 0, 1][..], &string(b"server-sig-algs"), &string(b"ssh-ed25519,rsa-sha2-256")].concat());
    let with = |how: u8, rest: Vec<u8>| [vec![how], rest].concat();
    vec![
        with(0, talk(NONE, &[info, accept(), banner, (0, vec![52]), open(), success(), success(), data(b"hello\r\n"), error, (0, vec![93, 0, 0, 0, 0, 0, 0, 1, 0]), end("exit-status", &[0, 0, 0, 3]), (0, vec![96, 0, 0, 0, 0]), (0, vec![97, 0, 0, 0, 0])])),
        with(1, talk(NONE, &[accept(), (0, vec![52]), open(), success(), (NEW_KEYS, vec![]), data(b"words"), end("exit-signal", &[string(b"KILL"), vec![0], string(b"gone"), string(b"")].concat()), (0, vec![97, 0, 0, 0, 0])])),
        with(2, talk(NONE, &[accept(), failure(), (0, [&[1, 0, 0, 0, 2][..], &string(b"no \x1b[2J more"), &string(b"")].concat())])),
        with(2, talk(NONE, &[accept(), (0, vec![52]), (0, [&[92, 0, 0, 0, 0, 0, 0, 0, 1][..], &string(b"no"), &string(b"")].concat())])),
        with(8, talk(NONE, &[accept(), failure()])),
        with(4, talk([b"a line before\r\nSSH-2.0-x\r\n", b"", b"", b""], &[accept()])),
    ]
}

/// What a host says to somebody who wants its files.
fn client(data: &[u8]) {
    use flyback_sftp::{Ask, Client};
    let mut input = Input(data);
    let mut c = Client::default();
    let handle = [1; 4];
    let asks = [
        Ask::Open("/a"), Ask::Read(&handle, 0, 1000), Ask::OpenFolder("/"), Ask::List(&handle), Ask::Look("/a"), Ask::Whole("."), Ask::Create("/b"), Ask::Write(&handle, 0, b"some"), Ask::Close(&handle), Ask::Remove("/b"),
        Ask::MakeFolder("/c"), Ask::Rename("/a", "/b"),
    ];
    asks.into_iter().for_each(|a| _ = c.ask(a));
    while !input.is_empty() {
        let (how, mut packet) = (input.byte(), input.piece().to_vec());
        if how & AS_IT_IS == 0 {
            packet.splice(..0, (packet.len() as u32).to_be_bytes());
        }
        c.feed(&packet);
        loop {
            match c.answer() {
                Ok(Some(_)) => (),
                Ok(None) => break,
                Err(_) => return,
            }
        }
        _ = (c.is_ready(), c.open());
        c.sent(100);
    }
}

fn replies() -> Vec<Vec<u8>> {
    let about = [0u32, 5000, 0o100_644, 7, 9].iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
    let about = [&[0, 0, 0, 13][..], &about].concat();
    let name = |n: &[u8]| [string(n), string(b"-rw-r--r-- 1 x x 5000 Jan 1 x"), about.clone()].concat();
    let all = [
        [&[2, 0, 0, 0, 3][..], &string(b"some@example.com"), &string(b"1")].concat(),
        [&[102, 0, 0, 0, 1][..], &string(&[1; 4])].concat(),
        [&[103, 0, 0, 0, 2][..], &string(b"what is in it")].concat(),
        [&[102, 0, 0, 0, 3][..], &string(&[2; 4])].concat(),
        [&[104, 0, 0, 0, 4, 0, 0, 0, 2][..], &name(b"a"), &name(b"\xFFb")].concat(),
        [&[105, 0, 0, 0, 5][..], &about].concat(),
        [&[101, 0, 0, 0, 6, 0, 0, 0, 4][..], &string(b"no"), &string(b"en")].concat(),
    ];
    vec![all.iter().flat_map(|p| [&[0][..], &(p.len() as u16).to_le_bytes(), p].concat()).collect()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Else only the first checks would be tried.
    #[test]
    fn the_examples_come_far() {
        for s in guests() {
            let (heard, log) = door(&s, true);
            // Let in, a session, and what was wanted.
            assert!([52, 91, 99].iter().all(|k| heard.contains(k)), "{heard:?} {log:?}");
        }
        let heard: Vec<Vec<u8>> = strangers().iter().map(|s| door(s, false).0).collect();
        assert!(heard.iter().all(|h| h.contains(&31)) && heard[0].ends_with(&[60, 51]), "{heard:?}");
        let states: Vec<State> = hosts().iter().map(|s| away(s).0).collect();
        assert!(matches!(states[..], [State::Ended(Some(3)), State::Ended(Some(255)), State::Failed(_), State::Failed(_), ..]), "{states:?}");
    }
}
