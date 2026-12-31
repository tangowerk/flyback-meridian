//! https over made-up cables: a server that is rustls, too, and the helper beside `Lines`, as the kernel has it.
mod common;
#[path = "../../tls/tests/common/mod.rs"]
mod other;

use common::{Both, FAR, now};
use luneo_beam_home::{Fault, LineId, MOST_LINES, Net, SocketAddrV4, Stage, Way};
use luneo_beam_tls::Engine;
use other::{BOTH, NOW, engine, server};
use rustls::{ServerConfig, ServerConnection};
use smoltcp::iface::SocketHandle;
use std::io::{Read, Write};
use std::sync::Arc;

const S: usize = 1000;

struct Served {
    socket: SocketHandle,
    tls: ServerConnection,
    heard: Vec<u8>,
    /// Still to be sent.
    says: Vec<u8>,
}

struct World {
    net: Both,
    engine: Engine,
    config: Arc<ServerConfig>,
    served: Vec<Served>,
    questions: usize,
    clock: Option<u64>,
}

impl World {
    fn new(chain: &str) -> Self {
        Self { net: Both::new(), engine: engine(), config: server(chain, "leaf", BOTH), served: Vec::new(), questions: 0, clock: Some(NOW) }
    }

    fn call(&mut self, host: &str) -> LineId {
        let port = 440 + self.served.len() as u16;
        let socket = self.net.listener(port);
        self.served.push(Served { socket, tls: ServerConnection::new(self.config.clone()).unwrap(), heard: Vec::new(), says: Vec::new() });
        self.net.lines.open(Way::Tls { to: SocketAddrV4::new(FAR, port), host: host.to_string() }).unwrap()
    }

    /// One question of the helper in each turn, as in the kernel.
    fn turns(&mut self, n: usize) {
        for _ in 0..n {
            self.net.turns(1);
            for s in &mut self.served {
                let socket = self.net.there.sockets.get_mut::<smoltcp::socket::tcp::Socket>(s.socket);
                while socket.can_recv() {
                    let bytes = socket.recv(|b| (b.len(), b.to_vec())).unwrap();
                    let mut rest = &bytes[..];
                    while !rest.is_empty() && s.tls.read_tls(&mut rest).is_ok() {
                        let _ = s.tls.process_new_packets();
                        let _ = s.tls.reader().read_to_end(&mut s.heard);
                    }
                }
                if !s.tls.is_handshaking() && !s.tls.wants_write() && !s.says.is_empty() {
                    let n = s.says.len().min(20_000);
                    s.tls.writer().write_all(&s.says.drain(..n).collect::<Vec<_>>()).unwrap();
                }
                struct Out<'a>(&'a mut smoltcp::socket::tcp::Socket<'static>);
                impl Write for Out<'_> {
                    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                        Ok(if self.0.can_send() { self.0.send_slice(data).unwrap() } else { 0 })
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                while s.tls.wants_write() && s.tls.write_tls(&mut Out(socket)).unwrap() > 0 {}
            }
            let mut question = Vec::new();
            if self.net.lines.question(self.clock, || Some([(now() / 1000) as u8; 32]), &mut question) {
                self.questions += 1;
                let mut answer = Vec::new();
                self.engine.answer(&question, &mut answer).unwrap();
                self.net.lines.answered(&answer).unwrap();
            }
        }
    }

    fn tcp(&mut self, n: usize) -> &mut smoltcp::socket::tcp::Socket<'static> {
        let socket = self.served[n].socket;
        self.net.tcp(socket)
    }
}

fn failed(stage: Stage) -> Fault {
    let Stage::Failed(why) = stage else { panic!("{stage:?}") };
    why
}

#[test]
fn there_and_back() {
    let mut w = World::new("good");
    let line = w.call("a.example");
    assert!(w.net.lines.wants_helper());
    assert_eq!(w.net.lines.send(line, b"too early"), 0);
    w.turns(60);
    assert_eq!(w.net.lines.stage(line), Stage::Open(Some(SocketAddrV4::new(FAR, 440))));
    let request = vec![7; 40_000];
    let mut sent = 0;
    while sent < request.len() {
        let n = w.net.lines.send(line, &request[sent..]);
        assert!(n <= 16 << 10);
        sent += n;
        w.turns(1);
    }
    let page: Vec<u8> = (0..300_000u32).map(|n| (n >> 3) as u8).collect();
    w.served[0].says = page.clone();
    // Nobody fetches it: the other side has to wait, and what is here has a limit.
    w.turns(3 * S);
    assert_eq!(w.served[0].heard, request);
    let mut got = w.net.bytes(line);
    assert!((60 << 10..130 << 10).contains(&got.len()) && !w.served[0].says.is_empty(), "{}", got.len());
    for _ in 0..600 {
        w.turns(3);
        got.extend(w.net.bytes(line));
    }
    assert!(got == page, "{} of {}", got.len(), page.len());
    assert!(matches!(w.net.lines.stage(line), Stage::Open(_)));
    // Quiet lines ask nothing.
    let before = w.questions;
    w.turns(100);
    assert_eq!(w.questions, before);
    w.served[0].tls.send_close_notify();
    w.turns(20);
    assert_eq!(w.net.lines.stage(line), Stage::Ended(None));
    w.net.lines.close(line);
    assert!(!w.net.lines.wants_helper());
    w.turns(20);
    assert_eq!(failed(w.net.lines.stage(line)), Fault::NotFound);
}

#[test]
fn not_the_web() {
    let mut w = World::new("good");
    let mut strict = ServerConfig::clone(&w.config);
    strict.alpn_protocols = vec![b"nntp".to_vec()];
    w.config = Arc::new(strict);
    let web = w.call("a.example");
    w.turns(60);
    assert_eq!(failed(w.net.lines.stage(web)), Fault::Secure("it refuses https".into()));
    let (port, socket) = (600, w.net.listener(600));
    w.served.push(Served { socket, tls: ServerConnection::new(w.config.clone()).unwrap(), heard: Vec::new(), says: b"200 hello\r\n".to_vec() });
    let news = w.net.lines.open(Way::Private { to: SocketAddrV4::new(FAR, port), host: "a.example".into() }).unwrap();
    w.turns(60);
    assert_eq!(w.net.bytes(news), b"200 hello\r\n");
}

/// Nobody vouches for it: who it is comes first, and it can be told from another one.
#[test]
fn whoever_it_is() {
    let mut prints = Vec::new();
    for chain in ["self_signed", "self_signed", "expired"] {
        let mut w = World::new(chain);
        let (port, socket) = (600, w.net.listener(600));
        w.served.push(Served { socket, tls: ServerConnection::new(w.config.clone()).unwrap(), heard: Vec::new(), says: b"20 \r\n".to_vec() });
        let line = w.net.lines.open(Way::Trust { to: SocketAddrV4::new(FAR, port), host: "a.example".into() }).unwrap();
        w.turns(60);
        let said = w.net.bytes(line);
        assert_eq!((said.len(), &said[32..]), (37, &b"20 \r\n"[..]), "{chain}");
        assert!(w.served[0].heard.is_empty());
        prints.push(said[..32].to_vec());
    }
    assert!(prints[0] == prints[1] && prints[1] != prints[2]);
}

#[test]
fn several_at_a_time() {
    let mut w = World::new("good");
    let lines: Vec<_> = (0..MOST_LINES).map(|_| w.call("a.example")).collect();
    assert!(w.net.lines.open(Way::Tls { to: SocketAddrV4::new(FAR, 1), host: "a.example".into() }).is_err());
    for (i, s) in w.served.iter_mut().enumerate() {
        s.says = vec![i as u8; 50_000];
    }
    w.turns(400);
    let mut got = vec![Vec::new(); MOST_LINES];
    for _ in 0..100 {
        w.turns(5);
        lines.iter().zip(&mut got).for_each(|(l, g)| g.extend(w.net.bytes(*l)));
    }
    assert!(got.iter().enumerate().all(|(i, g)| *g == vec![i as u8; 50_000]));
    // The helper forgets those that are closed: there is room for eight more.
    lines.iter().for_each(|l| w.net.lines.close(*l));
    w.turns(20);
    let more: Vec<_> = (0..MOST_LINES).map(|_| w.call("a.example")).collect();
    w.turns(100);
    assert!(more.iter().all(|l| matches!(w.net.lines.stage(*l), Stage::Open(_))));
}

#[test]
fn who_it_is_matters() {
    for (chain, host, text) in [("expired", "a.example", "expired"), ("good", "b.example", "another name"), ("stranger", "a.example", "nobody known")] {
        let mut w = World::new(chain);
        let line = w.call(host);
        w.turns(60);
        let Fault::Certificate(why) = failed(w.net.lines.stage(line)) else { panic!("{chain}") };
        assert!(why.contains(text), "{why}");
        assert_eq!((w.net.lines.send(line, b"secret"), w.net.bytes(line)), (0, vec![]));
        w.turns(20);
        // We have hung up.
        assert!(!w.tcp(0).may_recv() && w.served[0].heard.is_empty());
    }
}

#[test]
fn what_is_cut_off_has_no_end() {
    let mut w = World::new("good");
    let line = w.call("a.example");
    w.served[0].says = b"half of it".to_vec();
    w.turns(60);
    w.tcp(0).close();
    w.turns(30);
    assert_eq!(w.net.bytes(line), b"half of it");
    assert_eq!(failed(w.net.lines.stage(line)), Fault::Other("the connection was cut off".into()));
    // In the middle of the greeting.
    let line = w.call("a.example");
    w.turns(2);
    w.tcp(1).abort();
    w.turns(30);
    assert!(matches!(failed(w.net.lines.stage(line)), Fault::Secure(_) | Fault::Other(_)));
}

#[test]
fn who_never_greets() {
    let mut w = World::new("good");
    let line = w.net.lines.open(Way::Tls { to: SocketAddrV4::new(FAR, 9), host: "a.example".into() }).unwrap();
    w.turns(30);
    assert_eq!(failed(w.net.lines.stage(line)), Fault::Other("refused".into()));
    w.net.listener(80);
    let line = w.net.lines.open(Way::Tls { to: SocketAddrV4::new(FAR, 80), host: "a.example".into() }).unwrap();
    w.turns(24 * S);
    assert_eq!(w.net.lines.stage(line), Stage::Opening);
    w.turns(2 * S);
    assert_eq!(failed(w.net.lines.stage(line)), Fault::Other("no answer".into()));
}

#[test]
fn without_the_time_nothing_goes_out() {
    let mut w = World::new("good");
    w.clock = None;
    let line = w.call("a.example");
    w.turns(4 * S);
    assert_eq!((w.net.lines.stage(line), w.questions), (Stage::Opening, 0));
    // Now it has come.
    w.clock = Some(NOW);
    w.turns(60);
    assert!(matches!(w.net.lines.stage(line), Stage::Open(_)));
    w.clock = Some(0);
    let line = w.call("a.example");
    w.turns(6 * S);
    let Fault::Secure(why) = failed(w.net.lines.stage(line)) else { panic!() };
    assert!(why.contains("the time"), "{why}");
}

#[test]
fn a_helper_that_is_lost() {
    let mut w = World::new("good");
    let (a, b) = (w.call("a.example"), w.call("a.example"));
    w.turns(60);
    let late = w.call("a.example");
    w.net.lines.lose("the helper has crashed", false);
    let gone = Fault::Secure("the helper has crashed".into());
    assert_eq!((failed(w.net.lines.stage(a)), failed(w.net.lines.stage(b))), (gone.clone(), gone.clone()));
    // Another one that knows nothing: whoever wasn't known goes on.
    w.engine = engine();
    w.turns(60);
    assert!(matches!(w.net.lines.stage(late), Stage::Open(_)));
    w.net.lines.lose("there is none", true);
    assert_eq!(failed(w.net.lines.stage(late)), Fault::Secure("there is none".into()));
}

/// It is a guest: nothing that it says is believed.
#[test]
fn a_helper_that_lies() {
    let mut w = World::new("good");
    let line = w.call("a.example");
    let mut question = Vec::new();
    while !w.net.lines.question(w.clock, || Some([1; 32]), &mut question) {
        w.net.turns(1);
    }
    for bytes in [&[][..], &[0; 40], &[0xFF; 1000]] {
        assert!(w.net.lines.answered(bytes).is_err());
    }
    let mut answer = Vec::new();
    luneo_beam_secure::Answer { call: 77, stage: luneo_beam_secure::Stage::Open, send: b"x", plain: b"y" }.put(&mut answer);
    assert!(w.net.lines.answered(&answer).is_err());
    assert_eq!((w.net.lines.stage(line), w.net.bytes(line)), (Stage::Opening, vec![]));
    // No random numbers.
    w.net.lines.lose("", false);
    let line = w.call("a.example");
    w.net.turns(20);
    assert!(!w.net.lines.question(w.clock, || None, &mut question));
    assert!(matches!(failed(w.net.lines.stage(line)), Fault::Secure(_)));
}
