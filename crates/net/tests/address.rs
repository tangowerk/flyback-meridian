//! The address of this device, with a made-up network that gives some: from there, fixed, on trial, and back.
mod common;

use common::{HERE, Side, THERE, Card, Queue};
use flyback_home::{Door, Fixed, Ipv4Addr, Kept, Link, Move};
use flyback_net::{Addresses, Moved};
use smoltcp::iface::{PollIngressSingleResult, PollResult, SocketHandle};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, IpAddress, IpEndpoint};

const MAC: [u8; 6] = [2, 0, 0, 0, 0, 17];
const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 99);
const SECOND: u64 = 1_000_000;

struct Net {
    addresses: Addresses,
    door: Door,
    here: Side,
    there: Side,
    server: SocketHandle,
    /// What the network gives. `None`: it is silent.
    gives: Option<Ipv4Addr>,
    /// The name it was told, and how often it was asked.
    told: String,
    asked: usize,
    now: u64,
    moved: Vec<Option<Link>>,
    said: Vec<String>,
}

fn fixed(address: Ipv4Addr) -> Fixed {
    Fixed { address, prefix: 24, router: Some(THERE), names: vec![THERE] }
}

impl Net {
    fn new(kept: Kept) -> Self {
        let (a, b) = (Queue::default(), Queue::default());
        let mut here = Side::new(Card { from: a.clone(), to: b.clone() }, HERE, None);
        here.interface.update_ip_addrs(|a| a.clear());
        let mut there = Side::new(Card { from: b, to: a }, THERE, None);
        let buffer = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0; 4096]);
        let mut server = udp::Socket::new(buffer(), buffer());
        server.bind(67).unwrap();
        let server = there.sockets.add(server);
        let mut door = Door::default();
        let addresses = Addresses::new(MAC, "beam".into(), kept, &mut door);
        let mut net = Self { addresses, door, here, there, server, gives: Some(HERE), told: String::new(), asked: 0, now: SECOND, moved: vec![], said: vec![] };
        net.plug(true);
        net
    }

    fn plug(&mut self, on: bool) {
        self.addresses.plugged(on.then_some((1000, true)), MAC, &mut self.here.interface, &mut self.here.sockets, &mut self.door);
    }

    fn serve(&mut self) {
        let socket = self.there.sockets.get_mut::<udp::Socket>(self.server);
        while let Ok((data, _)) = socket.recv() {
            let packet = DhcpPacket::new_checked(data).unwrap();
            let asks = DhcpRepr::parse(&packet).unwrap();
            self.asked += 1;
            self.told = packet.options().find(|o| o.kind == 12).map(|o| String::from_utf8_lossy(o.data).into_owned()).unwrap_or_default();
            let Some(address) = self.gives else { continue };
            let message_type = match asks.message_type {
                DhcpMessageType::Discover => DhcpMessageType::Offer,
                DhcpMessageType::Request => DhcpMessageType::Ack,
                other => panic!("{other:?}"),
            };
            let says = DhcpRepr {
                message_type, transaction_id: asks.transaction_id, secs: 0, client_hardware_address: asks.client_hardware_address, client_ip: Ipv4Addr::UNSPECIFIED, your_ip: address, server_ip: THERE, router: Some(THERE),
                subnet_mask: Some([255, 255, 255, 0].into()), relay_agent_ip: Ipv4Addr::UNSPECIFIED, broadcast: true, requested_ip: None, client_identifier: None, server_identifier: Some(THERE), parameter_request_list: None,
                dns_servers: None, max_size: None, lease_duration: Some(3600), renew_duration: None, rebind_duration: None, additional_options: &[],
            };
            let mut data = vec![0; says.buffer_len()];
            says.emit(&mut DhcpPacket::new_unchecked(&mut data[..])).unwrap();
            socket.send_slice(&data, IpEndpoint::new(IpAddress::Ipv4(Ipv4Addr::BROADCAST), 68)).unwrap();
        }
    }

    /// Ten milliseconds each.
    fn run(&mut self, us: u64) {
        for _ in 0..us / 10_000 {
            self.now += 10_000;
            let at = Instant::from_micros(self.now as i64);
            let here = &mut self.here;
            while !matches!(here.interface.poll_ingress_single(at, &mut here.card, &mut here.sockets), PollIngressSingleResult::None) {}
            match self.addresses.poll(self.now, &mut here.interface, &mut here.sockets, &mut self.door) {
                Some(Moved::To(link)) => self.moved.push(link),
                Some(Moved::Said(said)) => self.said.push(said),
                None => (),
            }
            while here.interface.poll_egress(at, &mut here.card, &mut here.sockets) != PollResult::None {}
            self.there.interface.poll(at, &mut self.there.card, &mut self.there.sockets);
            self.serve();
        }
    }

    fn wish(&mut self, wish: Move) {
        self.door.wired.wish = Some(wish);
        self.run(1_100_000);
        assert_eq!(self.door.wired.wish, None);
    }

    fn address(&self) -> Option<Ipv4Addr> {
        let address = self.here.interface.ipv4_addr();
        assert_eq!(address.map(|a| a.to_string()), self.door.address);
        address
    }

    /// A line from here to the other one, as SSH or a share has it.
    fn call(&mut self) -> SocketHandle {
        let buffer = || tcp::SocketBuffer::new(vec![0; 1024]);
        let mut listens = tcp::Socket::new(buffer(), buffer());
        listens.listen(23).unwrap();
        self.there.sockets.add(listens);
        let mut calls = tcp::Socket::new(buffer(), buffer());
        calls.connect(self.here.interface.context(), (IpAddress::Ipv4(THERE), 23), 50_000 + self.here.sockets.iter().count() as u16).unwrap();
        let calls = self.here.sockets.add(calls);
        self.run(100_000);
        assert!(self.is_open(calls));
        calls
    }

    fn is_open(&self, line: SocketHandle) -> bool {
        self.here.sockets.get::<tcp::Socket>(line).may_send()
    }
}

#[test]
fn from_the_network() {
    let mut net = Net::new(Kept::default());
    assert_eq!((net.address(), net.door.name.as_str()), (None, "beam"));
    net.run(SECOND);
    assert_eq!((net.address(), net.door.wired.server, net.told.as_str()), (Some(HERE), Some(THERE), "beam"));
    assert_eq!(net.moved, [Some(Link { address: HERE, prefix: 24, router: Some(THERE), names: vec![], mac: MAC })]);
    // Without a cable there is none, and with it again.
    net.gives = None;
    net.plug(false);
    net.run(SECOND / 10);
    assert_eq!(net.address(), None);
    net.gives = Some(OTHER);
    net.plug(true);
    net.run(12 * SECOND);
    assert_eq!(net.address(), Some(OTHER));
}

#[test]
fn asked_again() {
    let mut net = Net::new(Kept::default());
    net.run(SECOND);
    let line = net.call();
    let asked = net.asked;
    net.wish(Move::Renew);
    net.run(SECOND);
    // The same address: nothing has moved, and what was open is open.
    assert!(net.asked > asked && net.is_open(line));
    assert_eq!((net.address(), net.moved.len()), (Some(HERE), 1));
    // Another one: what was open can't go on.
    net.gives = Some(OTHER);
    net.wish(Move::Renew);
    net.run(SECOND);
    assert_eq!((net.address(), net.is_open(line)), (Some(OTHER), false));
    // Nobody answers: it isn't ours any more after a while.
    net.gives = None;
    net.wish(Move::Renew);
    net.run(5 * SECOND);
    assert_eq!(net.address(), Some(OTHER));
    net.run(12 * SECOND);
    assert_eq!((net.address(), net.door.wired.server), (None, None));
    net.gives = Some(HERE);
    net.run(30 * SECOND);
    assert_eq!(net.address(), Some(HERE));
}

#[test]
fn nobody_keeps_it() {
    let mut net = Net::new(Kept::default());
    net.run(SECOND);
    let line = net.call();
    net.door.wired.wish = Some(Move::To(Some(fixed(OTHER)), false));
    // The answer to whoever has said it still gets out.
    net.run(SECOND / 2);
    assert_eq!((net.address(), net.is_open(line)), (Some(HERE), true));
    net.run(SECOND);
    assert_eq!((net.address(), net.is_open(line)), (Some(OTHER), false));
    assert!(net.door.wired.trial.is_some() && !net.door.wired.changed && net.door.wired.kept == Kept::default());
    // With the new one it works.
    net.call();
    let asked = net.asked;
    net.run(118 * SECOND);
    assert_eq!((net.address(), net.asked), (Some(OTHER), asked));
    net.run(4 * SECOND);
    assert_eq!((net.address(), &net.door.wired.trial, net.said.len()), (Some(HERE), &None, 1));
    assert!(!net.door.wired.changed);
}

#[test]
fn somebody_keeps_it() {
    let mut net = Net::new(Kept::default());
    net.run(SECOND);
    net.wish(Move::To(Some(fixed(OTHER)), false));
    // Another one in the middle of it: what comes back is still what was kept.
    let third = Ipv4Addr::new(192, 0, 2, 50);
    net.wish(Move::To(Some(fixed(third)), false));
    assert_eq!((net.address(), &net.door.wired.trial.as_ref().unwrap().back), (Some(third), &None));
    net.wish(Move::Keep);
    assert!(net.door.wired.changed && net.door.wired.trial.is_none());
    assert_eq!(net.door.wired.kept.fixed, Some(fixed(third)));
    net.run(200 * SECOND);
    assert_eq!((net.address(), net.said.len()), (Some(third), 0));
    // Back to the network's, also on trial: it may be silent.
    net.gives = None;
    net.wish(Move::To(None, false));
    net.run(100 * SECOND);
    assert_eq!(net.address(), None);
    net.run(30 * SECOND);
    assert_eq!((net.address(), net.said.len()), (Some(third), 1));
    // A person takes it back.
    net.wish(Move::To(Some(fixed(OTHER)), false));
    net.wish(Move::Back);
    assert_eq!((net.address(), &net.door.wired.trial), (Some(third), &None));
    // By hand to what was there is the same.
    net.wish(Move::To(Some(fixed(OTHER)), false));
    net.wish(Move::To(Some(fixed(third)), false));
    assert_eq!((net.address(), &net.door.wired.trial), (Some(third), &None));
    // Nothing is on trial, so there is nothing to keep.
    net.door.wired.changed = false;
    net.wish(Move::Keep);
    assert!(!net.door.wired.changed);
    net.gives = Some(HERE);
    net.wish(Move::To(None, true));
    net.run(3 * SECOND);
    assert_eq!((net.address(), &net.door.wired.kept.fixed, net.door.wired.changed), (Some(HERE), &None, true));
}

#[test]
fn from_the_card() {
    let mut net = Net::new(Kept { fixed: Some(fixed(OTHER)), name: Some("beam-9".into()) });
    net.run(SECOND);
    assert_eq!((net.address(), net.asked, net.door.name.as_str()), (Some(OTHER), 0, "beam-9"));
    let line = net.call();
    // The cable is loose for a moment.
    net.plug(false);
    net.run(SECOND);
    assert_eq!(net.address(), None);
    net.plug(true);
    net.run(SECOND);
    assert_eq!((net.address(), net.is_open(line), net.moved.len()), (Some(OTHER), false, 3));
    net.call();
    assert!(net.door.wired.trial.is_none() && !net.door.wired.changed);
}

#[test]
fn a_name() {
    let mut net = Net::new(Kept::default());
    net.run(SECOND);
    let line = net.call();
    net.wish(Move::Name(Some("tv".into())));
    net.run(SECOND);
    assert_eq!((net.door.name.as_str(), net.told.as_str(), net.is_open(line), net.moved.len()), ("tv", "tv", true, 1));
    assert_eq!((net.door.wired.kept.name.as_deref(), net.door.wired.changed), (Some("tv"), true));
    net.wish(Move::Name(None));
    net.run(SECOND);
    assert_eq!((net.door.name.as_str(), net.told.as_str(), &net.door.wired.kept.name), ("beam", "beam", &None));
}
