//! `Net` over smoltcp. The shell only touches boxes for what goes out and what came in; `Lines::poll`, called by the main loop,
//! carries it between them and the sockets. So nobody needs the network card in the middle of a command, and all of it can be
//! tested on a PC.
//!
//! SSH is a line of TCP with a `Caller` on it (crates/remote), https one with a helper that is a guest (secure.rs).
//!
//! ICMP goes past smoltcp's own socket for it: that one hides how many routers an answer came over, and throws away what
//! routers say about lost packets if they quote only the 8 bytes they have to.
#![no_std]
extern crate alloc;

mod address;
mod calls;
mod secure;

pub use address::*;
pub use calls::*;

use alloc::{boxed::Box, collections::VecDeque, format, string::{String, ToString}, vec, vec::Vec};
use core::mem;
use flyback_home::{Ask, Door, Fault, Host, Ipv4Addr, LineId, Link, MOST_LINES, NO_ANSWER, Net, News, PACKET, REFUSED, Reply, SocketAddrV4, Stage, Way, Why};
use flyback_remote::{Caller, State};
use flyback_usb::{Serial, Stands};
use smoltcp::iface::{Interface, SocketHandle, SocketSet};
use smoltcp::phy::ChecksumCapabilities;
use smoltcp::socket::{raw, tcp, udp};
use smoltcp::time::Duration;
use smoltcp::wire::{IpAddress, IpEndpoint, IpProtocol, IpVersion, Ipv4Cidr, Ipv4Packet, Ipv4Repr};

const RECEIVE: usize = 32 << 10;
const SEND: usize = 16 << 10;
/// Bytes and packets that wait for somebody to read them; TCP then lets the other side wait, packets are lost.
const UNREAD: usize = 64 << 10;
const UNREAD_PACKETS: usize = 64;
/// Packets that wait to go out. The socket itself takes one at a time: how far packets may go belongs to it, not to them.
const WAITING: usize = 8;
const PATIENCE_US: u64 = 20_000_000;
/// Whoever is silent gets asked, and is gone without an answer.
const ASK: Duration = Duration::from_secs(30);
const GONE: Duration = Duration::from_secs(90);
/// How long a line that is closed may still bring its bytes to the other side.
const GOODBYE_US: u64 = 10_000_000;
/// Calls of `poll` until a socket had its turn to send.
const SENT: u8 = 3;
/// Longer than smoltcp keeps an acknowledgement back.
const LAST_WORD_US: u64 = 20_000;
/// So many ports of our own aren't taken again: the other side may still be busy with the line that had one, and then answers a call from there with
/// that line's end.
const USED_PORTS: usize = 256;
/// Ports of our own choice begin here.
const OWN_PORTS: u16 = 49152;
const HOPS: u8 = 64;
/// SSH calculates no longer than this in one turn, and one step more.
const SSH_US: u64 = 700;
const SSH_PORT: u16 = 22;
const ICMP_HEAD: usize = 8;

fn fault(why: &str) -> Fault {
    Fault::Other(why.to_string())
}

enum Kind {
    Tcp { to: Option<SocketAddrV4>, finished: bool },
    Udp,
    /// Marks our echoes among those of others.
    Echo { ident: u16 },
}

struct Ssh {
    caller: Caller,
    /// As the list of hosts has it.
    name: String,
    /// The person said that the host is the right one.
    trusts: bool,
    /// From the network, not looked at yet.
    raw: Vec<u8>,
}

struct Cable {
    line: LineId,
    kind: Kind,
    /// Ours; none for echoes.
    port: u16,
    stage: Stage,
    socket: Option<SocketHandle>,
    began: u64,
    news: VecDeque<News>,
    /// Bytes in `news`.
    unread: usize,
    /// TCP: bytes on their way out.
    out: VecDeque<u8>,
    /// Others: whole packets, for echoes with their IP header.
    packets: VecDeque<(SocketAddrV4, Vec<u8>, Option<u8>)>,
    /// Of a line that was closed.
    polls: u8,
    ssh: Option<Box<Ssh>>,
    secure: Option<Box<secure::Secure>>,
}

impl Cable {
    fn tell(&mut self, news: News) {
        if self.news.len() < UNREAD_PACKETS {
            self.news.push_back(news);
        }
    }

    /// The connection of a call that ends, without the call.
    fn rest(&mut self, handle: SocketHandle) -> Cable {
        let rest = Cable {
            line: self.line, kind: Kind::Tcp { to: None, finished: true }, port: self.port, stage: Stage::Ended(None), socket: Some(handle), began: self.began, news: VecDeque::new(), unread: 0, out: mem::take(&mut self.out), packets: VecDeque::new(),
            polls: 0, ssh: None, secure: None,
        };
        self.news.clear();
        self.unread = 0;
        self.stage = Stage::Ended(None);
        rest
    }

    fn is_over(&self) -> bool {
        matches!(self.stage, Stage::Ended(_) | Stage::Failed(_))
    }

    fn poll_tcp(&mut self, socket: &mut tcp::Socket, now: u64) {
        let state = socket.state();
        if self.stage == Stage::Opening {
            if socket.may_send() {
                let peer = socket.remote_endpoint().map(|e| {
                    let IpAddress::Ipv4(ip) = e.addr;
                    SocketAddrV4::new(ip, e.port)
                });
                socket.set_timeout(Some(GONE));
                self.stage = Stage::Open(peer);
            } else if state == tcp::State::Closed {
                let late = now >= self.began + PATIENCE_US;
                self.stage = Stage::Failed(fault(if late { NO_ANSWER } else { REFUSED }));
            }
        }
        while self.unread < UNREAD && socket.can_recv() {
            let Ok(bytes) = socket.recv(|bytes| (bytes.len(), bytes.to_vec())) else { break };
            self.unread += bytes.len();
            match self.news.back_mut() {
                Some(News::Bytes(last, _)) => last.extend(bytes),
                _ => self.news.push_back(News::Bytes(bytes, false)),
            }
        }
        if matches!(self.stage, Stage::Open(_)) && !socket.may_recv() {
            self.stage = match state {
                tcp::State::Closed => Stage::Failed(fault("the connection is broken")),
                _ => Stage::Ended(None),
            };
        }
        while !self.out.is_empty() && socket.can_send() {
            let sent = socket.send_slice(self.out.as_slices().0).unwrap_or(0);
            if sent == 0 {
                break;
            }
            self.out.drain(..sent);
        }
        if matches!(self.kind, Kind::Tcp { finished: true, .. }) && self.out.is_empty() && !matches!(self.stage, Stage::Opening) {
            socket.close();
        }
    }

    /// Between the connection and SSH on it. True: that connection is of no use any more.
    fn poll_ssh(&mut self, door: &mut Door, login: Option<[u8; 32]>, clock: fn() -> u64) -> bool {
        let Some(ssh) = &mut self.ssh else { return false };
        let caller = &mut ssh.caller;
        if core::mem::take(&mut ssh.trusts)
            && let Some(key) = caller.met
        {
            door.hosts.retain(|h| h.name != ssh.name);
            door.hosts.push(Host { name: ssh.name.clone(), key, print: flyback_remote::print(&key) });
            door.hosts_changed = true;
        }
        if *caller.state() == State::Calls {
            if !matches!(self.stage, Stage::Open(_)) {
                if let Stage::Failed(Fault::Other(why)) = &self.stage {
                    caller.lost(why);
                }
                return false;
            }
            // Right after the start it isn't known yet whom we trust.
            if door.looking {
                return false;
            }
            ssh.raw.clear();
            caller.begin(door.hosts.iter().find(|h| h.name == ssh.name).map(|h| h.key), login);
        }
        while ssh.raw.len() < UNREAD
            && let Some(News::Bytes(bytes, _)) = self.news.pop_front()
        {
            self.unread -= bytes.len();
            ssh.raw.extend(bytes);
        }
        // What came is looked at in pieces: it holds as much as its window.
        let begin = clock();
        loop {
            let used = caller.feed(&ssh.raw);
            ssh.raw.drain(..used);
            caller.turn(&clock);
            let room = SEND.saturating_sub(self.out.len());
            let n = caller.output().len().min(room);
            self.out.extend(&caller.output()[..n]);
            caller.sent(n);
            if used == 0 && n == 0 || clock() - begin > SSH_US {
                break;
            }
        }
        if ssh.raw.is_empty() && self.news.is_empty() {
            match &self.stage {
                Stage::Failed(Fault::Other(why)) => caller.hung_up(why),
                Stage::Ended(_) => caller.hung_up("the other side hung up"),
                _ => {}
            }
        }
        !matches!(caller.state(), State::Greets | State::Open)
    }

    fn poll_udp(&mut self, socket: &mut udp::Socket, now: u64) {
        while self.news.len() < UNREAD_PACKETS && let Ok((data, meta)) = socket.recv() {
            let IpAddress::Ipv4(ip) = meta.endpoint.addr;
            self.news.push_back(News::Packet { from: SocketAddrV4::new(ip, meta.endpoint.port), data: data.to_vec(), at: now });
        }
        // Full with one: the last is gone.
        if socket.can_send()
            && let Some((to, data, hops)) = self.packets.pop_front()
        {
            socket.set_hop_limit(hops);
            if socket.send_slice(&data, IpEndpoint::new(IpAddress::Ipv4(*to.ip()), to.port())).is_err() {
                self.stage = Stage::Failed(fault("nothing can be sent there"));
            }
        }
    }

    fn poll_echo(&mut self, socket: &mut raw::Socket) {
        if socket.can_send()
            && let Some((_, packet, _)) = self.packets.pop_front()
        {
            let _ = socket.send_slice(&packet);
        }
    }
}

pub struct Lines {
    clock: fn() -> u64,
    /// Ports of the device itself.
    taken: &'static [u16],
    /// Our own ports of the last lines.
    used: VecDeque<u16>,
    link: Option<Link>,
    cables: Vec<Cable>,
    /// Those that were closed, and until when they may bring to an end what they have.
    leaving: Vec<(Cable, u64)>,
    /// Hears every ICMP packet, once there was a line.
    ears: Option<SocketHandle>,
    last: u32,
    /// The secret half of the key that is shown to others.
    pub login: Option<[u8; 32]>,
    /// Somebody goes to another computer: they may want a key for it.
    wants_login: bool,
    desk: secure::Desk,
    /// The device with floppy drives, and who has the line to it.
    serial: Option<&'static Serial>,
    floppy: Option<LineId>,
    /// For tests: a program that plays that device.
    pub made_up: Option<SocketAddrV4>,
}

impl Lines {
    /// `clock`: microseconds. `taken`: ports nobody gets.
    pub fn new(clock: fn() -> u64, taken: &'static [u16]) -> Self {
        Self { clock, taken, used: VecDeque::new(), link: None, cables: Vec::new(), leaving: Vec::new(), ears: None, last: 0, login: None, wants_login: false, desk: secure::Desk::default(), serial: None, floppy: None, made_up: None }
    }

    /// And this line to a device with floppy drives.
    pub fn with(self, serial: &'static Serial) -> Self {
        Self { serial: Some(serial), ..self }
    }

    /// Another address, or none: what is open can't go on.
    pub fn set_link(&mut self, link: Option<Link>) {
        if self.link.as_ref().map(|l| l.address) != link.as_ref().map(|l| l.address) {
            for c in self.cables.iter_mut().filter(|c| !c.is_over()) {
                c.stage = Stage::Failed(fault("the network is gone"));
            }
        }
        self.link = link;
    }

    /// Twice in every turn of the main loop: after packets came in, and before they go out.
    pub fn poll(&mut self, interface: &mut Interface, sockets: &mut SocketSet, door: &mut Door) {
        door.wants_login |= mem::take(&mut self.wants_login) && self.login.is_none();
        if self.cables.is_empty() && self.leaving.is_empty() && self.ears.is_none() {
            return;
        }
        let now = (self.clock)();
        self.hear(sockets, now);
        for c in &mut self.cables {
            if let Some(ssh) = &c.ssh
                && *ssh.caller.state() == State::Calls
                && c.socket.is_none()
                && c.is_over()
            {
                // Another one, after a question.
                (c.stage, c.began) = (Stage::Opening, now);
                c.port = c.port.checked_add(1).unwrap_or(OWN_PORTS);
            }
            if c.socket.is_none() && !c.is_over() {
                c.socket = plug(c, interface, sockets);
            }
            work(c, sockets, now);
            self.desk.poll(c, now);
            if c.poll_ssh(door, self.login, self.clock) && let Some(handle) = c.socket.take() {
                // What it still has to say goes out: a goodbye. The next call is another connection.
                self.leaving.push((c.rest(handle), now + GOODBYE_US));
            }
        }
        self.leaving.retain_mut(|(c, until)| {
            let Some(handle) = c.socket else { return false };
            c.polls = c.polls.saturating_add(1);
            work(c, sockets, now);
            c.news.clear();
            c.unread = 0;
            let stays = match c.kind {
                Kind::Tcp { finished, .. } => {
                    let socket = sockets.get_mut::<tcp::Socket>(handle);
                    if (!finished || now >= *until) && socket.is_open() {
                        socket.abort();
                        c.polls = 0;
                    }
                    // Its goodbye still has to be acknowledged, or the other side goes on waiting for that.
                    if socket.state() == tcp::State::TimeWait {
                        *until = (*until).min(now + LAST_WORD_US);
                    }
                    if socket.is_open() || socket.state() == tcp::State::TimeWait && now < *until {
                        c.polls = 0;
                    }
                    c.polls < SENT
                }
                _ if !c.packets.is_empty() && now < *until => {
                    c.polls = 0;
                    true
                }
                _ => c.polls < SENT,
            };
            if !stays {
                sockets.remove(handle);
            }
            stays
        });
    }

    /// Hands out what came by ICMP.
    fn hear(&mut self, sockets: &mut SocketSet, now: u64) {
        let ears = *self.ears.get_or_insert_with(|| sockets.add(icmp(32, 1)));
        let socket = sockets.get_mut::<raw::Socket>(ears);
        while let Ok(packet) = socket.recv() {
            if let Some((sign, news)) = read(packet, now) {
                for c in &mut self.cables {
                    match (&sign, &c.kind) {
                        (Sign::Echo(i), Kind::Echo { ident }) if i == ident => c.tell(news.clone()),
                        (Sign::Udp(p), Kind::Udp) if *p == c.port => c.tell(news.clone()),
                        (Sign::Tcp(p), Kind::Tcp { to: Some(_), .. }) if *p == c.port && c.stage == Stage::Opening => {
                            c.stage = Stage::Failed(fault("no way to it"));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// If it is that line.
    fn serial(&self, line: LineId) -> Option<&'static Serial> {
        self.serial.filter(|_| self.floppy == Some(line))
    }

    fn cable(&mut self, line: LineId) -> Option<&mut Cable> {
        self.cables.iter_mut().find(|c| c.line == line)
    }

    fn is_free(&self, port: u16, tcp: bool) -> bool {
        let same = |c: &Cable| c.port == port && matches!(c.kind, Kind::Tcp { .. }) == tcp;
        port != 0 && !self.taken.contains(&port) && !self.cables.iter().any(same) && !self.leaving.iter().any(|(c, _)| same(c))
    }

    /// Not to be guessed: whoever knows the port can send wrong answers.
    fn random(&self) -> u16 {
        let mut bytes = [0; 2];
        if getrandom::fill(&mut bytes).is_err() {
            bytes = ((self.clock)() as u16).to_le_bytes();
        }
        u16::from_le_bytes(bytes)
    }

    fn own_port(&mut self, tcp: bool) -> u16 {
        loop {
            let port = OWN_PORTS | self.random();
            if self.is_free(port, tcp) && !self.used.contains(&port) {
                if self.used.len() == USED_PORTS {
                    self.used.pop_front();
                }
                self.used.push_back(port);
                return port;
            }
        }
    }

    fn is_own(&self, to: Ipv4Addr) -> bool {
        to.is_loopback() || self.link.as_ref().is_some_and(|l| l.address == to)
    }

    fn check(&self, to: Ipv4Addr) -> Result<(), Fault> {
        let link = self.link.as_ref().ok_or_else(|| fault("no network"))?;
        if to.is_unspecified() || to.is_multicast() {
            return Err(fault("nothing can be sent there"));
        }
        if self.is_own(to) {
            return Err(fault("this device can't call itself"));
        }
        let near = to.is_broadcast() || Ipv4Cidr::new(link.address, link.prefix).contains_addr(&to);
        if near || link.router.is_some() { Ok(()) } else { Err(fault("no way to it")) }
    }
}

fn icmp(receive: usize, send: usize) -> raw::Socket<'static> {
    let buffer = |n: usize| raw::PacketBuffer::new(vec![raw::PacketMetadata::EMPTY; n], vec![0; n * 1500]);
    raw::Socket::new(Some(IpVersion::Ipv4), Some(IpProtocol::Icmp), buffer(receive), buffer(send))
}

fn plug(c: &mut Cable, interface: &mut Interface, sockets: &mut SocketSet) -> Option<SocketHandle> {
    match c.kind {
        Kind::Tcp { to, .. } => {
            let mut socket = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; RECEIVE]), tcp::SocketBuffer::new(vec![0; SEND]));
            socket.set_nagle_enabled(false);
            // Not once it is open: smoltcp then asks at once, with an old number and a byte of rubbish. As the first packet after the greeting
            // that is the end: servers that remember nothing of a greeting (SYN cookies) take it for a stranger, and hang up or stay silent.
            socket.set_keep_alive(Some(ASK));
            let done = match to {
                Some(to) => {
                    socket.set_timeout(Some(Duration::from_micros(PATIENCE_US)));
                    socket.connect(interface.context(), IpEndpoint::new(IpAddress::Ipv4(*to.ip()), to.port()), c.port).is_ok()
                }
                None => socket.listen(c.port).is_ok(),
            };
            if !done {
                c.stage = Stage::Failed(fault("nothing can be sent there"));
                return None;
            }
            Some(sockets.add(socket))
        }
        Kind::Udp => {
            let buffer = |n: usize| udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; n], vec![0; n * PACKET]);
            let mut socket = udp::Socket::new(buffer(32), buffer(1));
            if socket.bind(c.port).is_err() {
                c.stage = Stage::Failed(fault("the port is taken"));
                return None;
            }
            Some(sockets.add(socket))
        }
        // It hears everything, too, but `ears` does that for all: room for nothing.
        Kind::Echo { .. } => Some(sockets.add(icmp(0, 1))),
    }
}

fn work(c: &mut Cable, sockets: &mut SocketSet, now: u64) {
    let Some(handle) = c.socket else { return };
    match c.kind {
        Kind::Tcp { .. } => c.poll_tcp(sockets.get_mut(handle), now),
        Kind::Udp => c.poll_udp(sockets.get_mut(handle), now),
        Kind::Echo { .. } => c.poll_echo(sockets.get_mut(handle)),
    }
}

/// Whose packet it is about: the mark of an echo, or our port.
enum Sign {
    Echo(u16),
    Udp(u16),
    Tcp(u16),
}

fn sum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes.chunks(2).map(|b| (b[0] as u32) << 8 | *b.get(1).unwrap_or(&0) as u32).sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// A whole IP packet with an ICMP message in it.
fn read(packet: &[u8], at: u64) -> Option<(Sign, News)> {
    let ip = Ipv4Packet::new_checked(packet).ok()?;
    let (from, ttl, icmp) = (ip.src_addr(), ip.hop_limit(), ip.payload());
    if icmp.len() < ICMP_HEAD || sum(icmp) != 0 {
        return None;
    }
    let word = |b: &[u8], i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]));
    let why = match (icmp[0], icmp[1]) {
        (0, 0) => {
            let echo = News::Echo { from, number: word(icmp, 6)?, bytes: icmp.len() - ICMP_HEAD, ttl, at };
            return Some((Sign::Echo(word(icmp, 4)?), echo));
        }
        (11, 0) => Why::Hops,
        (3, 3) => Why::NoPort,
        (3, 0 | 1) => Why::NoHost,
        (kind @ (3 | 11 | 12), code) => Why::Other(kind, code),
        _ => return None,
    };
    // Quoted: the IP header of our packet and at least 8 bytes after it.
    let quoted = &icmp[ICMP_HEAD..];
    let inner = quoted.get(4 * (*quoted.first()? & 15) as usize..)?;
    let (sign, number) = match *quoted.get(9)? {
        1 if *inner.first()? == 8 => (Sign::Echo(word(inner, 4)?), word(inner, 6)?),
        17 => (Sign::Udp(word(inner, 0)?), word(inner, 2)?),
        6 => (Sign::Tcp(word(inner, 0)?), word(inner, 2)?),
        _ => return None,
    };
    Some((sign, News::Lost { from, number, why, at }))
}

fn echo_packet(from: Ipv4Addr, to: Ipv4Addr, ident: u16, number: u16, bytes: usize, hops: u8) -> Vec<u8> {
    let head = Ipv4Repr { src_addr: from, dst_addr: to, next_header: IpProtocol::Icmp, payload_len: ICMP_HEAD + bytes, hop_limit: hops };
    let start = head.buffer_len();
    let mut packet = vec![0; start + ICMP_HEAD + bytes];
    head.emit(&mut Ipv4Packet::new_unchecked(&mut packet[..]), &ChecksumCapabilities::default());
    let icmp = &mut packet[start..];
    icmp[0] = 8;
    icmp[4..6].copy_from_slice(&ident.to_be_bytes());
    icmp[6..8].copy_from_slice(&number.to_be_bytes());
    icmp[ICMP_HEAD..].iter_mut().zip(b'a'..=b'w').for_each(|(b, letter)| *b = letter);
    let sum = sum(icmp);
    icmp[2..4].copy_from_slice(&sum.to_be_bytes());
    packet
}

impl Net for Lines {
    fn link(&self) -> Option<Link> {
        self.link.clone()
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        let way = match (way, self.made_up) {
            (Way::Floppy, Some(to)) => Way::Tcp(to),
            (Way::Floppy, None) => {
                self.serial.ok_or("no Greaseweazle is plugged in").and_then(|s| s.open((self.clock)())).map_err(fault)?;
                self.last += 1;
                self.floppy = Some(LineId(self.last));
                return Ok(LineId(self.last));
            }
            (way, _) => way,
        };
        if self.link.is_none() {
            return Err(fault("no network"));
        }
        if self.cables.len() >= MOST_LINES {
            return Err(fault("too many lines"));
        }
        let (kind, port, stage) = match way {
            Way::Tcp(to) => {
                self.check(*to.ip())?;
                if to.port() == 0 || to.ip().is_broadcast() {
                    return Err(fault("nothing can be sent there"));
                }
                (Kind::Tcp { to: Some(to), finished: false }, self.own_port(true), Stage::Opening)
            }
            Way::Listen(port) if self.is_free(port, true) => (Kind::Tcp { to: None, finished: false }, port, Stage::Opening),
            Way::Udp(Some(port)) if self.is_free(port, false) => (Kind::Udp, port, Stage::Open(None)),
            Way::Listen(_) | Way::Udp(Some(_)) => return Err(fault("the port is taken")),
            Way::Udp(None) => (Kind::Udp, self.own_port(false), Stage::Open(None)),
            Way::Echo => (Kind::Echo { ident: self.random() }, 0, Stage::Open(None)),
            Way::Floppy => return Err(Fault::NotFound),
            Way::Ssh { to, .. } | Way::Files { to, .. } | Way::Tls { to, .. } | Way::Private { to, .. } | Way::Trust { to, .. } => {
                self.check(*to.ip())?;
                if to.port() == 0 || to.ip().is_broadcast() {
                    return Err(fault("nothing can be sent there"));
                }
                self.wants_login |= matches!(way, Way::Ssh { .. });
                (Kind::Tcp { to: Some(to), finished: false }, self.own_port(true), Stage::Opening)
            }
        };
        let mut secure = None;
        let how = match way {
            Way::Private { .. } => secure::How::Call,
            Way::Trust { .. } => secure::How::Trust,
            _ => secure::How::Web,
        };
        let ssh = match way {
            Way::Tls { host, .. } | Way::Private { host, .. } | Way::Trust { host, .. } => {
                secure = Some(Box::new(secure::Secure::new(host, how)));
                None
            }
            Way::Ssh { to, host, user, command, term, size } => Some((to, host, Caller::new(user, command, term, size))),
            Way::Files { to, host, user } => Some((to, host, Caller::files(user))),
            _ => None,
        };
        let ssh = ssh.map(|(to, host, caller)| {
            let name = if to.port() == SSH_PORT { host } else { format!("[{host}]:{}", to.port()) };
            // One word in a file.
            let name = name.chars().filter(char::is_ascii_graphic).collect();
            Box::new(Ssh { caller, name, trusts: false, raw: Vec::new() })
        });
        self.last += 1;
        let line = LineId(self.last);
        self.cables.push(Cable {
            line, kind, port, stage, socket: None, began: (self.clock)(), news: VecDeque::new(), unread: 0, out: VecDeque::new(), packets: VecDeque::new(), polls: 0, ssh, secure,
        });
        Ok(line)
    }

    fn stage(&mut self, line: LineId) -> Stage {
        if let Some(serial) = self.serial(line) {
            return match serial.stands() {
                Stands::Opening => Stage::Opening,
                Stands::Open => Stage::Open(None),
                Stands::Failed => Stage::Failed(fault("the Greaseweazle is gone")),
            };
        }
        let Some(c) = self.cable(line) else { return Stage::Failed(Fault::NotFound) };
        if let Some(secure) = &c.secure {
            return secure.stage.clone();
        }
        let Some(ssh) = &c.ssh else { return c.stage.clone() };
        match ssh.caller.state() {
            State::Calls | State::Greets => Stage::Opening,
            State::Asks(ask) => Stage::Asks(ask.clone()),
            State::Open => Stage::Open(if let Kind::Tcp { to, .. } = c.kind { to } else { None }),
            State::Ended(code) => Stage::Ended(*code),
            State::Failed(why) => Stage::Failed(fault(why)),
        }
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        if let Some(serial) = self.serial(line) {
            return serial.send(data);
        }
        let Some(c) = self.cable(line) else { return 0 };
        if let Some(ssh) = &mut c.ssh {
            return ssh.caller.send(data);
        }
        if let Some(secure) = &mut c.secure {
            return secure.send(data);
        }
        if !matches!(c.kind, Kind::Tcp { finished: false, .. }) || !matches!(c.stage, Stage::Open(_) | Stage::Ended(_)) {
            return 0;
        }
        let n = data.len().min(SEND - c.out.len().min(SEND));
        c.out.extend(&data[..n]);
        n
    }

    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], hops: Option<u8>) -> Option<u64> {
        let good = match self.check(*to.ip()) {
            Ok(()) if to.port() == 0 => Err(fault("nothing can be sent there")),
            Ok(()) if data.len() > PACKET => Err(fault("too much for one packet")),
            good => good,
        };
        let now = (self.clock)();
        let c = self.cable(line).filter(|c| !c.is_over())?;
        if !matches!(c.kind, Kind::Udp) {
            return None;
        }
        if let Err(why) = good {
            c.stage = Stage::Failed(why);
            return None;
        }
        if c.packets.len() >= WAITING {
            return None;
        }
        // 0 would never leave this device.
        c.packets.push_back((to, data.to_vec(), hops.map(|h| h.max(1))));
        Some(now)
    }

    fn echo(&mut self, line: LineId, to: Ipv4Addr, number: u16, bytes: usize, hops: Option<u8>) -> Option<u64> {
        let (own, good, now) = (self.is_own(to), self.check(to), (self.clock)());
        let from = self.link.as_ref().map(|l| l.address);
        let c = self.cable(line).filter(|c| !c.is_over())?;
        let Kind::Echo { ident } = c.kind else { return None };
        if own {
            c.tell(News::Echo { from: to, number, bytes, ttl: HOPS, at: now });
            return Some(now);
        }
        if let Err(why) = good {
            c.stage = Stage::Failed(why);
            return None;
        }
        if bytes > PACKET {
            c.stage = Stage::Failed(fault("too much for one packet"));
            return None;
        }
        if c.packets.len() >= WAITING {
            return None;
        }
        let packet = echo_packet(from?, to, ident, number, bytes, hops.unwrap_or(HOPS).max(1));
        c.packets.push_back((SocketAddrV4::new(to, 0), packet, None));
        Some(now)
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        if let Some(serial) = self.serial(line) {
            return serial.news().map(|bytes| News::Bytes(bytes, false));
        }
        let c = self.cable(line)?;
        if let Some(ssh) = &mut c.ssh {
            return ssh.caller.news();
        }
        if let Some(secure) = &mut c.secure {
            return secure.news();
        }
        let news = c.news.pop_front()?;
        if let News::Bytes(bytes, _) = &news {
            c.unread -= bytes.len();
        }
        Some(news)
    }

    fn finish(&mut self, line: LineId) {
        match self.cable(line) {
            Some(Cable { ssh: Some(ssh), .. }) => ssh.caller.finish(),
            Some(Cable { secure: Some(secure), .. }) => secure.finish(),
            Some(Cable { kind: Kind::Tcp { finished, .. }, .. }) => *finished = true,
            _ => {}
        }
    }

    fn answer(&mut self, line: LineId, reply: Reply) {
        let Some(ssh) = self.cable(line).and_then(|c| c.ssh.as_mut()) else { return };
        match (ssh.caller.state(), reply) {
            (State::Asks(Ask::Host { .. }), reply) => {
                ssh.trusts = reply == Reply::Yes;
                ssh.caller.trust(ssh.trusts);
            }
            (State::Asks(Ask::Password), Reply::Word(word)) => ssh.caller.password(Some(word)),
            (State::Asks(Ask::Password), _) => ssh.caller.password(None),
            _ => {}
        }
    }

    fn resize(&mut self, line: LineId, size: (u16, u16)) {
        if let Some(ssh) = self.cable(line).and_then(|c| c.ssh.as_mut()) {
            ssh.caller.resize(size);
        }
    }

    fn close(&mut self, line: LineId) {
        if let Some(serial) = self.serial(line) {
            self.floppy = None;
            return serial.close((self.clock)());
        }
        let Some(i) = self.cables.iter().position(|c| c.line == line) else { return };
        let mut c = self.cables.remove(i);
        if let Some(secure) = &c.secure {
            self.desk.close(line, secure);
        }
        if let Kind::Tcp { finished, .. } = &mut c.kind {
            *finished = (*finished || matches!(c.stage, Stage::Ended(_))) && c.stage != Stage::Opening;
        }
        let until = (self.clock)() + GOODBYE_US;
        // One that never had a socket sends nothing any more, except packets that were promised.
        if c.socket.is_some() {
            self.leaving.push((c, until));
        }
    }
}

// The buffers of every line together stay small beside the 112 MB of the kernel's heap.
const _: () = assert!(MOST_LINES * (RECEIVE + SEND + 2 * UNREAD + flyback_secure::MOST_PART) < 4 << 20 && MOST_LINES <= flyback_secure::MOST_CALLS && mem::size_of::<Cable>() < 512);
