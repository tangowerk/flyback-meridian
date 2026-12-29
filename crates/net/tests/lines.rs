//! Lines to another computer that is smoltcp, too, over a cable made of two queues; what routers say is made by hand.

use luneo_beam_home::{Fault, Ipv4Addr, LineId, Link, MOST_LINES, Net, News, PACKET, SocketAddrV4, Stage, Way, Why};
use luneo_beam_net::Lines;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{raw, tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, IpEndpoint, IpProtocol, IpVersion};
use std::{cell::{Cell, RefCell}, collections::VecDeque, rc::Rc};

const HERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 17);
const THERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
const FAR: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 9);

type Queue = Rc<RefCell<VecDeque<Vec<u8>>>>;

struct Card {
    from: Queue,
    to: Queue,
}

struct Taken(Vec<u8>);
struct Given(Queue);

impl RxToken for Taken {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Given {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut frame = vec![0; len];
        let r = f(&mut frame);
        self.0.borrow_mut().push_back(frame);
        r
    }
}

impl Device for Card {
    type RxToken<'a> = Taken;
    type TxToken<'a> = Given;

    fn receive(&mut self, _: Instant) -> Option<(Taken, Given)> {
        let frame = self.from.borrow_mut().pop_front()?;
        Some((Taken(frame), Given(self.to.clone())))
    }

    fn transmit(&mut self, _: Instant) -> Option<Given> {
        Some(Given(self.to.clone()))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c
    }
}

struct Side {
    card: Card,
    interface: Interface,
    sockets: SocketSet<'static>,
}

impl Side {
    fn new(card: Card, address: Ipv4Addr, router: Option<Ipv4Addr>) -> Self {
        let mut card = card;
        let mac = EthernetAddress([2, 0, 0, 0, 0, address.octets()[3]]);
        let mut interface = Interface::new(Config::new(mac.into()), &mut card, Instant::ZERO);
        interface.update_ip_addrs(|a| a.push(IpCidr::new(IpAddress::Ipv4(address), 24)).unwrap());
        if let Some(router) = router {
            interface.routes_mut().add_default_ipv4_route(router).unwrap();
        }
        Self { card, interface, sockets: SocketSet::new(vec![]) }
    }
}

thread_local!(static NOW: Cell<u64> = const { Cell::new(1_000_000) });

fn now() -> u64 {
    NOW.get()
}

/// This device, and one other that is the router as well.
struct Both {
    lines: Lines,
    here: Side,
    there: Side,
}

impl Both {
    fn new() -> Self {
        let (a, b) = (Queue::default(), Queue::default());
        let here = Side::new(Card { from: a.clone(), to: b.clone() }, HERE, Some(THERE));
        let mut there = Side::new(Card { from: b, to: a }, THERE, None);
        // It is also the computer far away.
        there.interface.update_ip_addrs(|a| a.push(IpCidr::new(IpAddress::Ipv4(FAR), 32)).unwrap());
        let mut lines = Lines::new(now, &[22, 24198]);
        lines.set_link(Some(Link { address: HERE, prefix: 24, router: Some(THERE), names: vec![THERE], mac: [2, 0, 0, 0, 0, 17] }));
        Self { lines, here, there }
    }

    /// As the main loop does it, a millisecond each.
    fn turns(&mut self, n: usize) {
        for _ in 0..n {
            NOW.set(now() + 1000);
            let at = Instant::from_micros(now() as i64);
            let Self { lines, here, there } = self;
            here.interface.poll(at, &mut here.card, &mut here.sockets);
            lines.poll(&mut here.interface, &mut here.sockets);
            lines.poll(&mut here.interface, &mut here.sockets);
            here.interface.poll(at, &mut here.card, &mut here.sockets);
            there.interface.poll(at, &mut there.card, &mut there.sockets);
        }
    }

    fn listener(&mut self, port: u16) -> SocketHandle {
        let buffer = || tcp::SocketBuffer::new(vec![0; 4096]);
        let mut socket = tcp::Socket::new(buffer(), buffer());
        socket.listen(port).unwrap();
        self.there.sockets.add(socket)
    }

    fn tcp(&mut self, handle: SocketHandle) -> &mut tcp::Socket<'static> {
        self.there.sockets.get_mut(handle)
    }

    fn connected(&mut self) -> (LineId, SocketHandle) {
        let other = self.listener(23);
        let line = self.lines.open(Way::Tcp(SocketAddrV4::new(THERE, 23))).unwrap();
        assert_eq!(self.lines.stage(line), Stage::Opening);
        self.turns(10);
        assert_eq!(self.lines.stage(line), Stage::Open(Some(SocketAddrV4::new(THERE, 23))));
        (line, other)
    }

    fn bytes(&mut self, line: LineId) -> Vec<u8> {
        let mut all = vec![];
        while let Some(News::Bytes(b, false)) = self.lines.news(line) {
            all.extend(b);
        }
        all
    }

    /// An ICMP message from a router, about the last packet that `spy` saw.
    fn complain(&mut self, spy: SocketHandle, from: Ipv4Addr, kind: u8, code: u8, quoted: usize) {
        let packet = self.there.sockets.get_mut::<raw::Socket>(spy).recv().unwrap().to_vec();
        let mut icmp = vec![kind, code, 0, 0, 0, 0, 0, 0];
        icmp.extend(&packet[..packet.len().min(20 + quoted)]);
        let mut sum: u32 = icmp.chunks(2).map(|b| u32::from(b[0]) << 8 | u32::from(*b.get(1).unwrap_or(&0))).sum();
        sum = (sum & 0xFFFF) + (sum >> 16);
        sum = (sum & 0xFFFF) + (sum >> 16);
        icmp[2..4].copy_from_slice(&(!(sum as u16)).to_be_bytes());
        let mut ip = vec![0x45, 0, 0, (20 + icmp.len()) as u8, 0, 0, 0, 0, 60, 1, 0, 0];
        ip.extend(from.octets());
        ip.extend(HERE.octets());
        ip.extend(icmp);
        let mouth = self.there.sockets.add(raw_socket(IpProtocol::Icmp));
        self.there.sockets.get_mut::<raw::Socket>(mouth).send_slice(&ip).unwrap();
        self.turns(3);
        self.there.sockets.remove(mouth);
    }
}

fn raw_socket(protocol: IpProtocol) -> raw::Socket<'static> {
    let buffer = || raw::PacketBuffer::new(vec![raw::PacketMetadata::EMPTY; 8], vec![0; 16384]);
    raw::Socket::new(Some(IpVersion::Ipv4), Some(protocol), buffer(), buffer())
}

fn failed(why: &str) -> Stage {
    Stage::Failed(Fault::Other(why.into()))
}

#[test]
fn bytes_go_both_ways_and_both_ends_are_seen() {
    let mut b = Both::new();
    let (line, other) = b.connected();
    assert_eq!(b.lines.send(line, b"GET /\r\n"), 7);
    b.turns(5);
    let mut got = [0; 100];
    assert_eq!(b.tcp(other).recv_slice(&mut got), Ok(7));
    b.tcp(other).send_slice(&[0, 255, 13, 10]).unwrap();
    b.turns(5);
    assert_eq!(b.bytes(line), [0, 255, 13, 10]);
    // What is still to be read outlives the end.
    b.tcp(other).send_slice(b"bye").unwrap();
    b.tcp(other).close();
    b.turns(5);
    assert_eq!(b.lines.stage(line), Stage::Ended(None));
    assert_eq!(b.bytes(line), b"bye");
    // The other half still works.
    assert_eq!(b.lines.send(line, b"late"), 4);
    b.lines.close(line);
    assert_eq!(b.lines.stage(line), Stage::Failed(Fault::NotFound));
    b.turns(5);
    assert_eq!(b.tcp(other).recv_slice(&mut got), Ok(4));
    b.turns(30);
    assert!(!b.tcp(other).is_open());
}

#[test]
fn much_arrives_whole_while_nobody_reads_for_a_while() {
    let mut b = Both::new();
    let (line, other) = b.connected();
    let all: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
    let (mut sent, mut got, mut back) = (0, vec![], Vec::<u8>::new());
    for turn in 0..4000 {
        sent += b.tcp(other).send_slice(&all[sent..]).unwrap();
        if turn > 300 {
            got.extend(b.bytes(line));
            // And all of it back.
            back.extend(&got[back.len()..][..b.lines.send(line, &got[back.len()..])]);
        }
        b.turns(1);
        let socket = b.tcp(other);
        if socket.can_recv() {
            socket.recv(|b| (b.len(), ())).unwrap();
        }
    }
    assert!(got == all && back == all, "{} there, {} here, {} back", sent, got.len(), back.len());
}

#[test]
fn what_was_sent_still_arrives_after_finish_and_close() {
    let mut b = Both::new();
    let (line, other) = b.connected();
    assert_eq!(b.lines.send(line, &[7; 10_000]), 10_000);
    b.lines.finish(line);
    assert_eq!(b.lines.send(line, b"more"), 0);
    b.lines.close(line);
    let mut n = 0;
    for _ in 0..50 {
        b.turns(1);
        n += b.tcp(other).recv(|b| (b.len(), b.len())).unwrap_or(0);
    }
    assert_eq!((n, b.tcp(other).state()), (10_000, tcp::State::CloseWait));
}

#[test]
fn closing_in_the_middle_breaks_off() {
    let mut b = Both::new();
    let (line, other) = b.connected();
    b.lines.close(line);
    b.turns(5);
    assert_eq!(b.tcp(other).state(), tcp::State::Closed);
    // And the other way round.
    let (line, other) = b.connected();
    b.tcp(other).abort();
    b.turns(5);
    assert_eq!(b.lines.stage(line), failed("the connection is broken"));
}

#[test]
fn nobody_there() {
    let mut b = Both::new();
    let to = |ip| Way::Tcp(SocketAddrV4::new(ip, 81));
    let refused = b.lines.open(to(THERE)).unwrap();
    b.turns(5);
    assert_eq!(b.lines.stage(refused), failed("refused"));
    let silent = b.lines.open(to(Ipv4Addr::new(192, 0, 2, 99))).unwrap();
    b.turns(19_000);
    assert_eq!(b.lines.stage(silent), Stage::Opening);
    b.turns(2_500);
    assert_eq!(b.lines.stage(silent), failed("no answer"));
    // A router that knows better doesn't let anybody wait.
    let spy = b.there.sockets.add(raw_socket(IpProtocol::Tcp));
    b.there.interface.update_ip_addrs(|a| a.retain(|a| a.address() != IpAddress::Ipv4(FAR)));
    let far = b.lines.open(to(FAR)).unwrap();
    b.turns(2);
    b.complain(spy, THERE, 3, 1, 8);
    assert_eq!(b.lines.stage(far), failed("no way to it"));
    for (way, why) in [(to(HERE), "this device can't call itself"), (to(Ipv4Addr::LOCALHOST), "this device can't call itself"), (to(Ipv4Addr::UNSPECIFIED), "nothing can be sent there")] {
        assert_eq!(b.lines.open(way), Err(Fault::Other(why.into())));
    }
}

#[test]
fn one_caller_comes_in() {
    let mut b = Both::new();
    let line = b.lines.open(Way::Listen(4000)).unwrap();
    for port in [4000, 22, 24198, 0] {
        assert_eq!(b.lines.open(Way::Listen(port)), Err(Fault::Other("the port is taken".into())), "{port}");
    }
    b.turns(30_000);
    assert_eq!(b.lines.stage(line), Stage::Opening);
    let buffer = || tcp::SocketBuffer::new(vec![0; 4096]);
    let caller = b.there.sockets.add(tcp::Socket::new(buffer(), buffer()));
    let Side { interface, sockets, .. } = &mut b.there;
    sockets.get_mut::<tcp::Socket>(caller).connect(interface.context(), (IpAddress::Ipv4(HERE), 4000), 5000).unwrap();
    b.turns(5);
    assert_eq!(b.lines.stage(line), Stage::Open(Some(SocketAddrV4::new(THERE, 5000))));
    b.tcp(caller).send_slice(b"hello").unwrap();
    b.turns(5);
    assert_eq!(b.bytes(line), b"hello");
    b.lines.close(line);
    b.turns(10);
    assert!(b.lines.open(Way::Listen(4000)).is_ok(), "the port isn't free again");
}

#[test]
fn packets() {
    let mut b = Both::new();
    let buffer = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 32768]);
    let other = b.there.sockets.add(udp::Socket::new(buffer(), buffer()));
    b.there.sockets.get_mut::<udp::Socket>(other).bind(53).unwrap();
    let line = b.lines.open(Way::Udp(None)).unwrap();
    assert_eq!(b.lines.stage(line), Stage::Open(None));
    let to = SocketAddrV4::new(THERE, 53);
    let full = vec![1; PACKET];
    for data in [&b"who is it"[..], &full, b""] {
        assert!(b.lines.send_to(line, to, data, None).is_some());
    }
    b.turns(10);
    let mut from = None;
    for want in [&b"who is it"[..], &full, b""] {
        let (data, meta) = b.there.sockets.get_mut::<udp::Socket>(other).recv().unwrap();
        assert_eq!(data, want);
        from = Some(meta.endpoint);
    }
    b.there.sockets.get_mut::<udp::Socket>(other).send_slice(b"me", from.unwrap()).unwrap();
    let sent = now();
    b.turns(5);
    let Some(News::Packet { from, data, at }) = b.lines.news(line) else { panic!() };
    assert_eq!((from, &data[..]), (to, &b"me"[..]));
    assert!((sent..sent + 5000).contains(&at));
    // Too many at once wait for the next turn.
    assert_eq!((0..100).filter(|_| b.lines.send_to(line, to, b"x", None).is_some()).count(), 8);
    b.turns(1);
    assert!(b.lines.send_to(line, to, b"x", None).is_some());
    assert_eq!(b.lines.send_to(line, to, &[0; PACKET + 1], None), None);
    assert_eq!(b.lines.stage(line), failed("too much for one packet"));
    // The last one before the line is closed still goes out.
    let line = b.lines.open(Way::Udp(Some(68))).unwrap();
    b.turns(20);
    while b.there.sockets.get_mut::<udp::Socket>(other).recv().is_ok() {}
    b.lines.send_to(line, to, b"bye", None).unwrap();
    b.lines.close(line);
    b.turns(5);
    let (data, meta) = b.there.sockets.get_mut::<udp::Socket>(other).recv().unwrap();
    assert_eq!((data, meta.endpoint), (&b"bye"[..], IpEndpoint::new(IpAddress::Ipv4(HERE), 68)));
}

#[test]
fn echoes_say_how_far_they_came() {
    let mut b = Both::new();
    let (line, stranger) = (b.lines.open(Way::Echo).unwrap(), b.lines.open(Way::Echo).unwrap());
    for (number, bytes) in [(1, 56), (2, 0), (3, PACKET), (0xFFFF, 1)] {
        let sent = b.lines.echo(line, THERE, number, bytes, None).unwrap();
        b.turns(6);
        let Some(News::Echo { from, number: n, bytes: size, ttl: 64, at }) = b.lines.news(line) else { panic!("{number}") };
        assert_eq!((from, n, size), (THERE, number, bytes));
        assert!((sent + 1..sent + 6000).contains(&at));
    }
    assert_eq!((b.lines.news(line), b.lines.news(stranger)), (None, None));
    // Itself.
    b.lines.echo(line, HERE, 9, 10, None).unwrap();
    assert!(matches!(b.lines.news(line), Some(News::Echo { number: 9, bytes: 10, .. })));
    // Others go on while one waits for a computer that isn't there.
    b.lines.echo(stranger, Ipv4Addr::new(192, 0, 2, 99), 1, 8, None).unwrap();
    b.turns(5);
    b.lines.echo(line, FAR, 4, 8, None).unwrap();
    b.turns(6);
    assert!(matches!(b.lines.news(line), Some(News::Echo { from: FAR, number: 4, .. })), "{:?}", b.lines.stage(line));
}

#[test]
fn routers_say_what_got_lost() {
    let mut b = Both::new();
    let udp = b.lines.open(Way::Udp(None)).unwrap();
    let echo = b.lines.open(Way::Echo).unwrap();
    let other = b.lines.open(Way::Udp(None)).unwrap();
    let router = Ipv4Addr::new(203, 0, 113, 5);
    // Nobody listens there: it says so itself.
    b.lines.send_to(udp, SocketAddrV4::new(THERE, 33434), b"", None).unwrap();
    b.turns(5);
    assert!(matches!(b.lines.news(udp), Some(News::Lost { from: THERE, number: 33434, why: Why::NoPort, .. })));
    let spy = b.there.sockets.add(raw_socket(IpProtocol::Udp));
    for hops in 1..=3 {
        // Without waiting for the one before: each keeps its own number of hops.
        b.lines.send_to(udp, SocketAddrV4::new(FAR, 33434 + hops), b"", Some(hops as u8)).unwrap();
    }
    b.turns(6);
    while b.lines.news(udp).is_some() {}
    for hops in 1..=3 {
        assert_eq!(b.there.sockets.get_mut::<raw::Socket>(spy).peek().unwrap()[8], hops as u8, "hops in the packet");
        b.complain(spy, router, 11, 0, 8);
        assert!(matches!(b.lines.news(udp), Some(News::Lost { from, number, why: Why::Hops, .. }) if from == router && number == 33434 + hops));
    }
    let spy = b.there.sockets.add(raw_socket(IpProtocol::Icmp));
    b.lines.echo(echo, FAR, 77, 56, Some(2)).unwrap();
    b.turns(5);
    while b.lines.news(echo).is_some() {}
    b.complain(spy, router, 3, 13, 8);
    assert!(matches!(b.lines.news(echo), Some(News::Lost { number: 77, why: Why::Other(3, 13), .. })));
    assert_eq!(b.lines.news(other), None);
}

#[test]
fn lines_and_their_memory_come_to_an_end() {
    let mut b = Both::new();
    for _ in 0..50 {
        let all: Vec<_> = (0..MOST_LINES).map(|i| b.lines.open([Way::Echo, Way::Udp(None), Way::Listen(5000 + i as u16)][i % 3].clone()).unwrap()).collect();
        assert_eq!(b.lines.open(Way::Echo), Err(Fault::Other("too many lines".into())));
        b.turns(2);
        all.into_iter().for_each(|l| b.lines.close(l));
        b.turns(5);
    }
    assert_eq!(b.here.sockets.iter().count(), 1, "only the ears stay");
    // Another address: nothing goes on.
    let (line, _) = b.connected();
    b.lines.set_link(None);
    assert_eq!((b.lines.stage(line), b.lines.link()), (failed("the network is gone"), None));
    assert!(b.lines.open(Way::Echo).is_err());
}
