//! This device and another computer that is smoltcp, too, over a cable made of two queues.
#![allow(dead_code)]

use luneo_beam_home::{Door, Ipv4Addr, LineId, Link, Net, News, SocketAddrV4, Stage, Way};
use luneo_beam_net::Lines;
use smoltcp::iface::{Config, Interface, PollIngressSingleResult, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{raw, tcp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, IpProtocol, IpVersion};
use std::{cell::{Cell, RefCell}, collections::VecDeque, rc::Rc};

pub const HERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 17);
pub const THERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
pub const FAR: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 9);

pub type Queue = Rc<RefCell<VecDeque<Vec<u8>>>>;

pub struct Card {
    pub from: Queue,
    pub to: Queue,
}

pub struct Taken(Vec<u8>);
pub struct Given(Queue);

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

pub struct Side {
    pub card: Card,
    pub interface: Interface,
    pub sockets: SocketSet<'static>,
}

impl Side {
    pub fn new(card: Card, address: Ipv4Addr, router: Option<Ipv4Addr>) -> Self {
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

pub fn now() -> u64 {
    NOW.get()
}

/// This device, and one other that is the router as well.
pub struct Both {
    pub lines: Lines,
    pub here: Side,
    pub there: Side,
    pub door: Door,
}

impl Both {
    pub fn new() -> Self {
        let (a, b) = (Queue::default(), Queue::default());
        let here = Side::new(Card { from: a.clone(), to: b.clone() }, HERE, Some(THERE));
        let mut there = Side::new(Card { from: b, to: a }, THERE, None);
        // It is also the computer far away.
        there.interface.update_ip_addrs(|a| a.push(IpCidr::new(IpAddress::Ipv4(FAR), 32)).unwrap());
        let mut lines = Lines::new(now, &[22, 24198]);
        lines.set_link(Some(Link { address: HERE, prefix: 24, router: Some(THERE), names: vec![THERE], mac: [2, 0, 0, 0, 0, 17] }));
        Self { lines, here, there, door: Door::default() }
    }

    /// As the main loop does it, a millisecond each.
    pub fn turns(&mut self, n: usize) {
        for _ in 0..n {
            NOW.set(now() + 1000);
            let at = Instant::from_micros(now() as i64);
            let Self { lines, here, there, door } = self;
            // What came in is only answered after the lines had their turn.
            while !matches!(here.interface.poll_ingress_single(at, &mut here.card, &mut here.sockets), PollIngressSingleResult::None) {}
            lines.poll(&mut here.interface, &mut here.sockets, door);
            lines.poll(&mut here.interface, &mut here.sockets, door);
            here.interface.poll_maintenance(at);
            while here.interface.poll_egress(at, &mut here.card, &mut here.sockets) != PollResult::None {}
            there.interface.poll(at, &mut there.card, &mut there.sockets);
        }
    }

    pub fn listener(&mut self, port: u16) -> SocketHandle {
        let buffer = || tcp::SocketBuffer::new(vec![0; 4096]);
        let mut socket = tcp::Socket::new(buffer(), buffer());
        socket.listen(port).unwrap();
        self.there.sockets.add(socket)
    }

    pub fn tcp(&mut self, handle: SocketHandle) -> &mut tcp::Socket<'static> {
        self.there.sockets.get_mut(handle)
    }

    pub fn connected(&mut self) -> (LineId, SocketHandle) {
        let other = self.listener(23);
        let line = self.lines.open(Way::Tcp(SocketAddrV4::new(THERE, 23))).unwrap();
        assert_eq!(self.lines.stage(line), Stage::Opening);
        self.turns(10);
        assert_eq!(self.lines.stage(line), Stage::Open(Some(SocketAddrV4::new(THERE, 23))));
        (line, other)
    }

    pub fn bytes(&mut self, line: LineId) -> Vec<u8> {
        let mut all = vec![];
        while let Some(News::Bytes(b, false)) = self.lines.news(line) {
            all.extend(b);
        }
        all
    }

    /// An ICMP message from a router, about the last packet that `spy` saw.
    pub fn complain(&mut self, spy: SocketHandle, from: Ipv4Addr, kind: u8, code: u8, quoted: usize) {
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

pub fn raw_socket(protocol: IpProtocol) -> raw::Socket<'static> {
    let buffer = || raw::PacketBuffer::new(vec![raw::PacketMetadata::EMPTY; 8], vec![0; 16384]);
    raw::Socket::new(Some(IpVersion::Ipv4), Some(protocol), buffer(), buffer())
}
