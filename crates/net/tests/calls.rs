//! What an app gets of the network, against a made-up one.
use flyback_home::{Calling, Caller, Door, Fault, Ipv4Addr, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Use, Way};
use flyback_net::{Calls, MOST_CALLS, PIECE, is_outside};
use std::collections::BTreeMap;

const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);
const S: u64 = 1_000_000;

#[derive(Default)]
struct Fake {
    open: BTreeMap<u32, (Way, Vec<News>, Stage, Vec<u8>)>,
    last: u32,
    /// What the server for names says to any question; nothing: it is silent.
    names: Option<Vec<[u8; 4]>>,
    /// Bytes that wait for whoever calls.
    page: Vec<u8>,
}

impl Net for Fake {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 168, 7, 20), prefix: 24, router: Some(ROUTER), names: vec![ROUTER], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        self.last += 1;
        let news = if let Way::Tcp(_) = way { vec![News::Bytes(self.page.clone(), false)] } else { Vec::new() };
        let stage = if let Way::Tcp(to) = way { Stage::Open(Some(to)) } else { Stage::Open(None) };
        self.open.insert(self.last, (way, news, stage, Vec::new()));
        Ok(LineId(self.last))
    }

    fn stage(&mut self, line: LineId) -> Stage {
        self.open.get(&line.0).map_or(Stage::Failed(Fault::NotFound), |c| c.2.clone())
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        self.open.get_mut(&line.0).unwrap().3.extend(data);
        data.len()
    }

    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], _: Option<u8>) -> Option<u64> {
        assert_eq!(to, SocketAddrV4::new(ROUTER, 53));
        if let Some(names) = &self.names {
            let mut answer = data.to_vec();
            (answer[2], answer[3], answer[7]) = (0x81, 0x80, names.len() as u8);
            names.iter().for_each(|a| answer.extend([&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4][..], a].concat()));
            let mut wrong = answer.clone();
            wrong[0] ^= 1;
            let news = &mut self.open.get_mut(&line.0).unwrap().1;
            // Not from the server, not to this question, no answer at all, and the right one.
            news.push(News::Packet { from: SocketAddrV4::new(Ipv4Addr::new(8, 8, 4, 4), 53), data: answer.clone(), at: 0 });
            news.extend([wrong, vec![1, 2, 3], answer].map(|data| News::Packet { from: to, data, at: 0 }));
        }
        Some(0)
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        self.open.get_mut(&line.0).filter(|c| !c.1.is_empty()).map(|c| c.1.remove(0))
    }

    fn close(&mut self, line: LineId) {
        assert!(self.open.remove(&line.0).is_some(), "closed twice");
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn finish(&mut self, _: LineId) {}
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
}

fn failed(state: Calling) -> String {
    let Calling::Failed(why) = state else { panic!("{state:?}") };
    why
}

fn door(may: Option<bool>) -> Door {
    let mut door = Door { ready: true, ..Door::default() };
    if let Some(may) = may {
        door.passes.read(if may { "weather yes" } else { "weather no" });
    }
    door
}

fn app(name: &str) -> Caller {
    Caller { app: name.into(), ..Caller::default() }
}

fn asked(door: &Door) -> Option<&str> {
    door.passes.asks.as_ref().map(|q| &q.who.app[..])
}

fn tos(net: &Fake) -> Vec<String> {
    net.open.values().filter_map(|c| if let Way::Tcp(to) = c.0 { Some(to.to_string()) } else { None }).collect()
}

#[test]
fn a_person_decides_once() {
    for told in [Some(true), Some(false), None] {
        let (mut net, mut door, mut calls) = (Fake { names: Some(vec![[93, 184, 216, 34]]), ..Fake::default() }, door(None), Calls::default());
        calls.poll(&mut net, &mut door, &app("weather"), 0);
        let id = calls.call("far.example", 80, false, 0).unwrap();
        calls.poll(&mut net, &mut door, &app("weather"), 1);
        assert_eq!((asked(&door), calls.take(&mut net, id, 9, 1).1, net.last), (Some("weather"), Calling::Asks, 0));
        // It may take its time.
        calls.poll(&mut net, &mut door, &app("weather"), 500 * S);
        assert_eq!(calls.take(&mut net, id, 9, 500 * S).1, Calling::Asks);
        door.passes.told = Some(told);
        (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 500 * S));
        assert_eq!((asked(&door), door.passes.given.first().map(|p| p.may), door.passes.changed), (None, told, told.is_some()));
        let state = calls.take(&mut net, id, 9, 500 * S).1;
        assert!(if told == Some(true) { state == Calling::Open } else { failed(state).contains("may not") });
        // Another call: no more questions in this run.
        let again = calls.call("far.example", 80, false, 501 * S).unwrap();
        (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 501 * S));
        assert_eq!((asked(&door), matches!(calls.take(&mut net, again, 9, 501 * S).1, Calling::Failed(_))), (None, told != Some(true)));
        // The next app has to ask for itself.
        calls.poll(&mut net, &mut door, &app("radio"), 502 * S);
        assert!(net.open.is_empty() && matches!(calls.take(&mut net, id, 9, 0).1, Calling::Failed(_)));
        calls.call("far.example", 80, false, 502 * S).unwrap();
        calls.poll(&mut net, &mut door, &app("radio"), 502 * S);
        assert_eq!(asked(&door), Some("radio"));
        calls.end(&mut net, &mut door);
        assert_eq!(asked(&door), None);
    }
}

#[test]
fn a_card_that_is_slow_is_waited_for() {
    let (mut net, mut closed, mut calls) = (Fake::default(), Door::default(), Calls::default());
    calls.poll(&mut net, &mut closed, &app("weather"), 0);
    calls.call("far.example", 80, false, 0).unwrap();
    calls.poll(&mut net, &mut closed, &app("weather"), S);
    assert_eq!(asked(&closed), None);
    calls.poll(&mut net, &mut closed, &app("weather"), 9 * S);
    assert!(asked(&closed).is_some());
    // Now it says something, and the name is looked up.
    closed.ready = true;
    closed.passes.read("weather yes");
    calls.poll(&mut net, &mut closed, &app("weather"), 10 * S);
    assert_eq!(asked(&closed), None);
    assert_eq!(net.last, 1);
}

#[test]
fn nothing_leads_into_the_home() {
    let net = Fake::default();
    for inside in [
        "0.0.0.0", "10.1.2.3", "127.0.0.1", "100.64.0.1", "100.127.255.255", "169.254.1.1", "172.16.0.1", "172.31.255.255", "192.168.0.1", "192.168.7.99", "192.0.0.8", "192.0.2.1", "192.88.99.1", "198.18.0.1", "198.19.9.9", "198.51.100.1",
        "203.0.113.5", "224.0.0.1", "240.0.0.1", "255.255.255.255",
    ] {
        assert!(!is_outside(inside.parse().unwrap(), net.link().as_ref()), "{inside}");
    }
    for outside in ["1.1.1.1", "9.255.255.255", "100.63.0.1", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.167.1.1", "192.169.1.1", "198.17.0.1", "198.20.0.1", "223.255.255.255"] {
        assert!(is_outside(outside.parse().unwrap(), net.link().as_ref()), "{outside}");
    }
    // Whoever has other addresses at home.
    let link = Link { address: Ipv4Addr::new(9, 9, 9, 9), prefix: 8, router: Some(Ipv4Addr::new(8, 1, 1, 1)), names: vec![Ipv4Addr::new(8, 2, 2, 2)], mac: [0; 6] };
    assert!(["9.1.2.3", "8.1.1.1", "8.2.2.2"].iter().all(|a| !is_outside(a.parse().unwrap(), Some(&link))));
    assert!(is_outside(Ipv4Addr::new(8, 8, 8, 8), Some(&link)) && is_outside(Ipv4Addr::new(8, 8, 8, 8), Some(&Link { prefix: 32, ..link })));

    // By its address, by a name that says such a one, and by one that has both.
    for (host, names, to) in [("192.168.7.1", vec![], None), ("evil.example", vec![[192, 168, 7, 1]], None), ("both.example", vec![[10, 0, 0, 1], [93, 184, 216, 34]], Some("93.184.216.34:8000"))] {
        let (mut net, mut door, mut calls) = (Fake { names: Some(names), ..Fake::default() }, door(Some(true)), Calls::default());
        calls.poll(&mut net, &mut door, &app("weather"), 0);
        let id = calls.call(host, 8000, false, 0).unwrap();
        (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 0));
        let state = calls.take(&mut net, id, 9, 0).1;
        assert_eq!(tos(&net), to.into_iter().collect::<Vec<_>>(), "{host}");
        assert!(to.is_some() || failed(state).contains("at home"), "{host}");
    }
}

#[test]
fn everything_has_a_limit() {
    let (mut net, mut door, mut calls) = (Fake { names: Some(vec![[93, 184, 216, 34]]), page: vec![7; 3 * PIECE], ..Fake::default() }, door(Some(true)), Calls::default());
    calls.poll(&mut net, &mut door, &app("weather"), 0);
    for (host, port) in [("", 80), ("a b", 80), ("a..b", 80), (&"x".repeat(300), 80), ("far.example", 25), ("far.example", 0)] {
        assert!(calls.call(host, port, false, 0).is_err(), "{host}:{port}");
    }
    let ids: Vec<_> = (0..MOST_CALLS).map(|_| calls.call("far.example", 80, false, 0).unwrap()).collect();
    assert!(calls.call("far.example", 80, false, 0).is_err());
    assert_eq!(calls.send(&mut net, ids[0], b"too early", 0), 0);
    (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 0));
    assert_eq!(calls.send(&mut net, ids[0], &vec![0; 2 * PIECE], 0), PIECE);
    // In pieces, and the end only behind the last one.
    net.open.values_mut().for_each(|c| c.2 = Stage::Ended(None));
    let got: Vec<_> = (0..5).map(|_| calls.take(&mut net, ids[0], usize::MAX, 0)).map(|(d, s)| (d.len(), s)).collect();
    assert_eq!(got, [(PIECE, Calling::Open), (PIECE, Calling::Open), (PIECE, Calling::Open), (0, Calling::Ended), (0, Calling::Ended)]);
    // Those that nobody asks for any more go by themselves.
    calls.take(&mut net, ids[1], 1, 50 * S);
    calls.poll(&mut net, &mut door, &app("weather"), 70 * S);
    assert_eq!(net.open.len(), 1);
    calls.hang_up(&mut net, ids[1]);
    calls.hang_up(&mut net, ids[1]);
    assert!(net.open.is_empty());
    // Not one after the other without an end.
    let made = (0..100).filter(|_| calls.call("far.example", 80, false, 100 * S).inspect(|id| calls.hang_up(&mut net, *id)).is_ok()).count();
    assert!((40..=60).contains(&made), "{made}");
    assert!(calls.call("far.example", 80, false, 200 * S).is_ok());
}

#[test]
fn a_silent_server_for_names_is_no_wait_for_ever() {
    let (mut net, mut door, mut calls) = (Fake::default(), door(Some(true)), Calls::default());
    calls.poll(&mut net, &mut door, &app("weather"), 0);
    let id = calls.call("far.example", 80, false, 0).unwrap();
    let end = (0..200).find(|t| {
        calls.poll(&mut net, &mut door, &app("weather"), t * S / 10);
        matches!(calls.take(&mut net, id, 1, t * S / 10).1, Calling::Failed(_))
    });
    assert!(end.is_some_and(|t| (70..100).contains(&t)) && net.open.is_empty(), "{end:?}");
}

#[test]
fn a_line_that_never_opens_says_why() {
    let (mut net, mut door, mut calls) = (Fake::default(), door(Some(true)), Calls::default());
    calls.poll(&mut net, &mut door, &app("weather"), 0);
    let id = calls.call("93.184.216.34", 80, false, 0).unwrap();
    (1..4).for_each(|i| calls.poll(&mut net, &mut door, &app("weather"), i));
    net.open.values_mut().for_each(|c| (c.1, c.2) = (Vec::new(), Stage::Failed(Fault::NotFound)));
    // Also for whoever only looks.
    assert_eq!(calls.take(&mut net, id, 0, 5).1, Calling::Failed(Fault::NotFound.to_string()));
}

#[test]
fn with_tls_the_rules_are_the_same() {
    for (host, names, to) in [("far.example", vec![[93, 184, 216, 34]], Some("93.184.216.34:443")), ("evil.example", vec![[192, 168, 7, 1]], None), ("10.0.0.1", vec![], None)] {
        let (mut net, mut door, mut calls) = (Fake { names: Some(names), ..Fake::default() }, door(None), Calls::default());
        calls.poll(&mut net, &mut door, &app("weather"), 0);
        assert!(calls.call(host, 25, true, 0).is_err());
        let id = calls.call(host, 443, true, 0).unwrap();
        (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 0));
        // Not before a person has said yes.
        assert!(net.open.is_empty() && calls.take(&mut net, id, 9, 0).1 == Calling::Asks);
        door.passes.told = Some(Some(true));
        (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), 0));
        let lines: Vec<_> = net.open.values().filter_map(|c| if let Way::Tls { to, host } = &c.0 { Some((to.to_string(), &host[..])) } else { None }).collect();
        assert_eq!(lines, to.map(|to| (to.to_string(), host)).into_iter().collect::<Vec<_>>());
        assert!(tos(&net).is_empty() && (to.is_some() || failed(calls.take(&mut net, id, 9, 0).1).contains("at home")), "{host}");
    }
}

#[test]
fn only_a_list_leads_home() {
    let mut door = door(None);
    door.passes.read("c64/term yes");
    assert_eq!(door.passes.rows().last(), Some(("c64/term", Use::Internet, Some(true))));
    let mut state = |net: &mut Fake, host, port, listed| {
        let mut calls = Calls::default();
        calls.poll(net, &mut door, &app("c64/term"), 0);
        let id = calls.dial(host, port, listed, 0)?;
        (0..4).for_each(|_| calls.poll(net, &mut door, &app("c64/term"), 1));
        Ok::<_, String>(calls.take(net, id, 9, 1).1)
    };
    let mut net = Fake { names: Some(vec![[192, 168, 7, 9]]), ..Fake::default() };
    for host in ["192.168.7.9", "bbs.example"] {
        assert!(failed(state(&mut net, host, 23, false).unwrap()).contains("at home"));
        assert_eq!(state(&mut net, host, 23, true), Ok(Calling::Open));
        assert_eq!(state(&mut net, host, 25, true), Ok(Calling::Open));
        // Nobody's modem sends mail, unless somebody has written it down.
        assert!(state(&mut net, host, 25, false).unwrap_err().contains("port 25"));
    }
    net.names = Some(vec![[93, 184, 216, 34]]);
    assert_eq!(state(&mut net, "bbs.example", 23, false), Ok(Calling::Open));
    assert!(tos(&net).contains(&"93.184.216.34:23".to_string()));
}

#[test]
fn the_log_says_why_a_call_is_over() {
    let (mut net, mut door, mut calls) = (Fake { names: Some(vec![[93, 184, 216, 34]]), ..Fake::default() }, door(None), Calls::default());
    calls.poll(&mut net, &mut door, &app("weather"), 0);
    calls.call("far.example", 80, false, 0).unwrap();
    calls.poll(&mut net, &mut door, &app("weather"), 1);
    door.passes.told = Some(Some(true));
    (0..4).for_each(|_| calls.poll(&mut net, &mut door, &app("weather"), S));
    calls.poll(&mut net, &mut door, &app("weather"), 60 * S);
    assert_eq!(net.open.len(), 1);
    calls.poll(&mut net, &mut door, &app("weather"), 62 * S);
    assert!(net.open.is_empty());
    let notes = core::mem::take(&mut calls.notes);
    assert_eq!((notes.first().map(|n| &n[..]), notes.last().map(|n| &n[..])), (Some("call 1: somebody is asked"), Some("call 1: its app has forgotten it")), "{notes:?}");
    // Each only once, and nobody reads there whom it was to.
    assert!(notes.iter().enumerate().all(|(i, n)| !notes[..i].contains(n) && !n.contains("example")), "{notes:?}");
}
