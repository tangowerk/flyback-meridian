//! SSH to a made-up host. The real `sshd` is asked in scripts/qemu-test.py.
mod common;

use common::*;
use luneo_beam_home::{Ask, Fault, LineId, Net, News, Reply, SocketAddrV4, Stage, Way};
use smoltcp::iface::SocketHandle;
use smoltcp::socket::tcp;
use sunset::{ChanData, ChanHandle, Event, KeyType, PubKey, Runner, ServEvent, Server, SignKey};

/// Says back what it hears, in capitals; the command `fail` complains and ends with 3.
struct Host {
    key: SignKey,
    password: &'static str,
    /// Lets this key in.
    knows: Option<[u8; 32]>,
    socket: SocketHandle,
    runner: Runner<'static, Server>,
    chan: Option<ChanHandle>,
    asked: Vec<String>,
    say: Vec<u8>,
    complain: Vec<u8>,
    ends: Option<u32>,
    calls: usize,
}

impl Host {
    fn new(b: &mut Both, password: &'static str) -> Self {
        let socket = b.listener(22);
        Self { key: SignKey::generate(KeyType::Ed25519, None).unwrap(), password, knows: None, socket, runner: Runner::new_server_owned(), chan: None, asked: vec![], say: vec![], complain: vec![], ends: None, calls: 0 }
    }

    fn turn(&mut self, b: &mut Both) {
        let socket = b.tcp(self.socket);
        if !socket.is_open() || !socket.may_recv() && !socket.is_listening() && socket.state() != tcp::State::SynReceived {
            socket.abort();
            socket.listen(22).unwrap();
            (self.runner, self.chan, self.ends) = (Runner::new_server_owned(), None, None);
            self.calls += 1;
            return;
        }
        let mut settled = false;
        for _ in 0..20 {
            settled |= self.step();
        }
        while settled && self.runner.is_input_ready() && socket.can_recv() {
            if socket.recv(|bytes| self.runner.input(bytes).map_or((bytes.len(), 0), |n| (n, n))).unwrap() == 0 {
                break;
            }
        }
        while socket.can_send() && !self.runner.output_buf().is_empty() {
            let n = socket.send_slice(self.runner.output_buf()).unwrap();
            self.runner.consume_output(n);
        }
    }

    fn step(&mut self) -> bool {
        self.event() && self.talk()
    }

    /// Whether there was none.
    fn event(&mut self) -> bool {
        let Ok(event) = self.runner.progress() else { return false };
        let mut quiet = false;
        match event {
            Event::Serv(ServEvent::Hostkeys(h)) => h.hostkeys(&[&self.key]).unwrap(),
            Event::Serv(ServEvent::FirstAuth(a)) => {
                self.asked.push(format!("user {}", a.username().unwrap()));
                a.reject().unwrap();
            }
            Event::Serv(ServEvent::PasswordAuth(a)) => if a.password().unwrap() == self.password { a.allow().unwrap() } else { a.reject().unwrap() },
            Event::Serv(ServEvent::PubkeyAuth(a)) => {
                let good = matches!(a.pubkey().unwrap(), PubKey::Ed25519(k) if Some(k.key.0) == self.knows);
                if good { a.allow().unwrap() } else { a.reject().unwrap() }
            }
            Event::Serv(ServEvent::OpenSession(o)) => self.chan = Some(o.accept().unwrap()),
            Event::Serv(ServEvent::SessionPty(p)) => {
                let size = p.size().unwrap();
                self.asked.push(format!("{} {}x{}", p.term().unwrap(), size.cols, size.rows));
                p.succeed().unwrap();
            }
            Event::Serv(ServEvent::SessionWinChange(w)) => {
                let size = w.size().unwrap();
                self.asked.push(format!("now {}x{}", size.cols, size.rows));
            }
            Event::Serv(ServEvent::SessionShell(r)) => r.succeed().unwrap(),
            Event::Serv(ServEvent::SessionExec(r)) => {
                let command = r.command().unwrap().to_string();
                r.succeed().unwrap();
                if command == "fail" {
                    (self.complain, self.ends) = (b"no\n".into(), Some(3));
                }
                self.asked.push(command);
            }
            Event::Serv(ServEvent::SessionSubsystem(r)) => {
                self.asked.push(format!("subsystem {}", r.command().unwrap()));
                r.succeed().unwrap();
            }
            Event::None => quiet = true,
            _ => (),
        }
        quiet
    }

    fn talk(&mut self) -> bool {
        let Some(chan) = &self.chan else { return true };
        let mut data = [0; 500];
        if self.runner.read_channel_ready().is_some() {
            let n = self.runner.read_channel(chan, ChanData::Normal, &mut data).unwrap();
            self.say.extend(data[..n].to_ascii_uppercase());
        }
        for (kind, bytes) in [(ChanData::Normal, &mut self.say), (ChanData::Stderr, &mut self.complain)] {
            let n = self.runner.write_channel(chan, kind, bytes).unwrap_or(0);
            bytes.drain(..n);
        }
        if self.runner.is_channel_eof(chan) && self.ends.is_none() {
            self.ends = Some(0);
        }
        if let Some(code) = self.ends
            && self.say.is_empty()
            && self.complain.is_empty()
            && self.runner.channel_exit_status(chan, code).is_ok()
        {
            let chan = self.chan.take().unwrap();
            self.runner.channel_done(chan).unwrap();
        }
        true
    }
}

fn call(b: &mut Both, command: Option<&str>) -> LineId {
    let way = Way::Ssh { to: SocketAddrV4::new(THERE, 22), host: "pc".into(), user: "me".into(), command: command.map(Into::into), term: "xterm-256color".into(), size: (80, 25) };
    b.lines.open(way).unwrap()
}

/// Until something is decided.
fn stage(b: &mut Both, host: &mut Host, line: LineId) -> Stage {
    for _ in 0..2000 {
        b.turns(1);
        host.turn(b);
        if b.lines.stage(line) != Stage::Opening {
            break;
        }
    }
    b.lines.stage(line)
}

fn hear(b: &mut Both, host: &mut Host, line: LineId, turns: usize) -> (Vec<u8>, Vec<u8>) {
    let (mut all, mut errors) = (vec![], vec![]);
    for _ in 0..turns {
        b.turns(1);
        host.turn(b);
        while let Some(News::Bytes(bytes, e)) = b.lines.news(line) {
            if e { &mut errors } else { &mut all }.extend(bytes);
        }
    }
    (all, errors)
}

const OPEN: Stage = Stage::Open(Some(SocketAddrV4::new(THERE, 22)));

#[test]
fn a_new_host_a_password_and_a_talk() {
    let mut b = Both::new();
    let mut host = Host::new(&mut b, "secret");
    let line = call(&mut b, None);
    let Stage::Asks(Ask::Host { fingerprint, changed: false }) = stage(&mut b, &mut host, line) else { panic!("{:?}", b.lines.stage(line)) };
    assert!(fingerprint.starts_with("SHA256:") && fingerprint.len() == 50);
    assert_eq!(b.lines.send(line, b"too early"), 0);
    // The person takes their time.
    b.turns(60_000);
    assert!(b.door.hosts.is_empty());
    b.lines.answer(line, Reply::Yes);
    assert_eq!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Password));
    assert!(b.door.hosts_changed && b.door.wants_login);
    assert_eq!((&b.door.hosts[0].name[..], &b.door.hosts[0].print), ("pc", &fingerprint));
    b.lines.answer(line, Reply::Word("wrong".into()));
    assert_eq!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Password));
    b.lines.answer(line, Reply::Word("secret".into()));
    assert_eq!(stage(&mut b, &mut host, line), OPEN);
    b.lines.resize(line, (132, 50));
    // More than any window or buffer holds, there and back.
    let all: Vec<u8> = (0..60_000).map(|i| b'a' + (i % 23) as u8).collect();
    let (mut sent, mut back) = (0, vec![]);
    for _ in 0..3000 {
        sent += b.lines.send(line, &all[sent..]);
        back.extend(hear(&mut b, &mut host, line, 1).0);
    }
    assert!(back == all.to_ascii_uppercase(), "{sent} sent, {} back", back.len());
    assert_eq!(host.asked[host.asked.len() - 3..], ["user me", "xterm-256color 80x25", "now 132x50"]);
    // The host is known now, and somebody else pretends to be it.
    b.lines.close(line);
    hear(&mut b, &mut host, line, 20);
    let line = call(&mut b, None);
    assert_eq!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Password));
    b.lines.answer(line, Reply::No);
    assert_eq!(b.lines.stage(line), Stage::Failed(Fault::Other("no password".into())));
    host.key = SignKey::generate(KeyType::Ed25519, None).unwrap();
    let line = call(&mut b, None);
    assert!(matches!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Host { changed: true, .. })));
    b.lines.answer(line, Reply::No);
    assert_eq!(b.lines.stage(line), Stage::Failed(Fault::Other("not trusted".into())));
    assert_eq!((b.door.hosts.len(), &b.door.hosts[0].print), (1, &fingerprint), "the old one stays");
}

#[test]
fn a_key_opens_and_commands_end_with_their_code() {
    let mut b = Both::new();
    let mut host = Host::new(&mut b, "");
    let seed = [7; 32];
    host.knows = Some(sunset::ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes());
    b.lines.login = Some(seed);
    let line = call(&mut b, Some("fail"));
    assert!(matches!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Host { .. })));
    b.lines.answer(line, Reply::Yes);
    let mut words = (vec![], vec![]);
    for _ in 0..200 {
        let (all, errors) = hear(&mut b, &mut host, line, 1);
        words.0.extend(all);
        words.1.extend(errors);
    }
    assert_eq!((b.lines.stage(line), &words.1[..]), (Stage::Ended(Some(3)), &b"no\n"[..]));
    b.lines.close(line);
    // Input that ends: `cat | ssh pc sort`.
    let line = call(&mut b, Some("shout"));
    assert_eq!(stage(&mut b, &mut host, line), OPEN);
    assert_eq!(b.lines.send(line, b"hey"), 3);
    b.lines.finish(line);
    assert_eq!(hear(&mut b, &mut host, line, 100).0, b"HEY");
    assert_eq!(b.lines.stage(line), Stage::Ended(Some(0)));
    assert!(!b.door.wants_login);
}

#[test]
fn what_goes_wrong_is_said() {
    let mut b = Both::new();
    let mut host = Host::new(&mut b, "x");
    let line = call(&mut b, None);
    stage(&mut b, &mut host, line);
    b.lines.answer(line, Reply::Yes);
    for _ in 0..3 {
        assert_eq!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Password));
        b.lines.answer(line, Reply::Word("y".into()));
    }
    assert_eq!(stage(&mut b, &mut host, line), Stage::Failed(Fault::Other("wrong password".into())));
    // Cut in the middle of a talk.
    let line = call(&mut b, None);
    stage(&mut b, &mut host, line);
    b.lines.answer(line, Reply::Word("x".into()));
    assert_eq!(stage(&mut b, &mut host, line), OPEN);
    b.tcp(host.socket).abort();
    b.turns(5);
    assert_eq!(b.lines.stage(line), Stage::Failed(Fault::Other("the connection is broken".into())));
    // Something else that talks first.
    let web = b.listener(80);
    let line = b.lines.open(Way::Ssh { to: SocketAddrV4::new(THERE, 80), host: "web".into(), user: "me".into(), command: None, term: "x".into(), size: (80, 25) }).unwrap();
    b.turns(10);
    b.tcp(web).send_slice("HTTP/1.0 400 what\r\n".repeat(200).as_bytes()).unwrap();
    b.turns(50);
    assert!(matches!(b.lines.stage(line), Stage::Failed(_)), "{:?}", b.lines.stage(line));
    let line = b.lines.open(Way::Ssh { to: SocketAddrV4::new(THERE, 81), host: "none".into(), user: "me".into(), command: None, term: "x".into(), size: (80, 25) }).unwrap();
    b.turns(10);
    assert_eq!(b.lines.stage(line), Stage::Failed(Fault::Other("refused".into())));
}

/// `scp`: the same way in, then bytes both ways, no terminal.
#[test]
fn files_of_others() {
    let mut b = Both::new();
    let mut host = Host::new(&mut b, "x");
    let line = b.lines.open(Way::Files { to: SocketAddrV4::new(THERE, 22), host: "pc".into(), user: "me".into() }).unwrap();
    assert!(matches!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Host { changed: false, .. })));
    b.lines.answer(line, Reply::Yes);
    assert_eq!(stage(&mut b, &mut host, line), Stage::Asks(Ask::Password));
    b.lines.answer(line, Reply::Word("x".into()));
    assert_eq!(stage(&mut b, &mut host, line), OPEN);
    // There is no window whose size could change.
    b.lines.resize(line, (40, 25));
    assert_eq!(b.lines.send(line, b"packet"), 6);
    b.lines.finish(line);
    assert_eq!(hear(&mut b, &mut host, line, 100).0, b"PACKET");
    assert_eq!(b.lines.stage(line), Stage::Ended(Some(0)));
    assert!(host.asked.contains(&"subsystem sftp".to_string()) && !host.asked.iter().any(|a| a.contains("40x25") || a.contains("now")), "{:?}", host.asked);
}
