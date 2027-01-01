//! The network, as the shell sees it: lines that carry bytes or packets. Names, protocols and terminals are made above it.

use crate::Fault;
use alloc::{string::String, vec::Vec};
pub use core::net::{Ipv4Addr, SocketAddrV4};

/// How many lines can be open at once.
pub const MOST_LINES: usize = 12;
/// The most data one packet carries, of UDP and of an echo.
pub const PACKET: usize = 1472;

/// Why a line failed that never came about: the same call may get through later.
pub const NO_ANSWER: &str = "no answer";
pub const REFUSED: &str = "refused";
/// What a fault of `Way::Tls` begins with when it is Flyback itself that can't, whoever is called.
pub const NO_HTTPS: &str = "no https: ";

/// What the network has told this device about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub address: Ipv4Addr,
    /// Bits of the address that all in this network have in common.
    pub prefix: u8,
    pub router: Option<Ipv4Addr>,
    /// Who knows names (DNS).
    pub names: Vec<Ipv4Addr>,
    pub mac: [u8; 6],
}

/// A line that is open. The same number never comes twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    Tcp(SocketAddrV4),
    /// Waits for one caller.
    Listen(u16),
    /// From any port, or from this one.
    Udp(Option<u16>),
    /// ICMP echo.
    Echo,
    /// TCP with TLS on it, as for https, to the computer that has a certificate for `host` (a name, or an address as text). It is `Open` only when
    /// that was checked, `Ended` only when the other side has said that this was all; cut off it has `Failed`. `Net::close` ends it at once.
    Tls { to: SocketAddrV4, host: String },
    /// The same for what isn't the web, such as news and IRC.
    Private { to: SocketAddrV4, host: String },
    /// TLS with somebody whose certificate nobody vouches for (Gemini). The first 32 bytes that come are its fingerprint (SHA-256): whoever has the line
    /// compares them with those of the last time, before anything is sent.
    Trust { to: SocketAddrV4, host: String },
    Ssh { to: SocketAddrV4, host: String, user: String, command: Option<String>, term: String, size: (u16, u16) },
    /// The files there, by SFTP, over SSH.
    Files { to: SocketAddrV4, host: String, user: String },
    /// No network at all: to the device at USB that has floppy drives. Whenever it is opened or closed the device forgets what it was at.
    Floppy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Opening,
    /// With whom (TCP, SSH). UDP and echo are open at once.
    Open(Option<SocketAddrV4>),
    /// SSH only: goes on after `Net::answer`.
    Asks(Ask),
    /// The other side sends no more; what came is still to be read. SSH: the exit code.
    Ended(Option<u32>),
    /// What came before is still to be read.
    Failed(Fault),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether this is the right computer; `changed`: it had another key before.
    Host { fingerprint: String, changed: bool },
    Password,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Yes,
    No,
    Word(String),
}

/// `at` is when it came, in microseconds as in `send_to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// TCP, SSH; `true`: of the other side's stderr.
    Bytes(Vec<u8>, bool),
    /// UDP.
    Packet { from: SocketAddrV4, data: Vec<u8>, at: u64 },
    Echo { from: Ipv4Addr, number: u16, bytes: usize, ttl: u8, at: u64 },
    /// A packet of ours came to an end on its way: `number` is that of the echo, or the port a UDP packet went to.
    Lost { from: Ipv4Addr, number: u16, why: Why, at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It went over as many routers as it was allowed to.
    Hops,
    NoHost,
    NoPort,
    /// Type and code of the ICMP message.
    Other(u8, u8),
}

/// How a call stands that an app has made: apps don't have `Net` itself, see `Calls` in crates/net.
pub use flyback_app::Calling;

/// Nothing here waits: whoever wants to know more asks again in the next turn. A line that doesn't exist (any more) has `Failed`.
pub trait Net {
    /// `None` without a cable or an address.
    fn link(&self) -> Option<Link>;
    /// The same for whoever may have to ask somebody first.
    fn link_now(&mut self) -> Option<Link> {
        self.link()
    }
    /// Fails at once for what can never work: no network, no route, a port that is taken, too many lines.
    fn open(&mut self, way: Way) -> Result<LineId, Fault>;
    fn stage(&mut self, line: LineId) -> Stage;
    /// TCP, SSH: how many of the bytes were taken. 0: ask again later, or look at the stage.
    fn send(&mut self, line: LineId, data: &[u8]) -> usize;
    /// UDP, `PACKET` bytes at most. `hops`: over so many routers at most. When it went out; `None`: ask again later, or look at the stage.
    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], hops: Option<u8>) -> Option<u64>;
    /// Asks for an echo of so many bytes, `PACKET` at most. The answer has the same number.
    fn echo(&mut self, line: LineId, to: Ipv4Addr, number: u16, bytes: usize, hops: Option<u8>) -> Option<u64>;
    fn news(&mut self, line: LineId) -> Option<News>;
    /// All of it in one: `send`, so much of the `news`, and the `stage` after that.
    fn turn(&mut self, line: LineId, out: &[u8], most: usize) -> (usize, Vec<News>, Stage) {
        let sent = if out.is_empty() { 0 } else { self.send(line, out) };
        let news = core::iter::from_fn(|| self.news(line)).take(most).collect();
        (sent, news, self.stage(line))
    }
    /// No more from here, once all that was sent is out; the other side may go on.
    fn finish(&mut self, line: LineId);
    fn answer(&mut self, line: LineId, reply: Reply);
    fn resize(&mut self, line: LineId, size: (u16, u16));
    /// Forgets the line. After `finish`, or if the other side has ended, what was sent still gets there; else, and always with SSH, it
    /// breaks off at once.
    fn close(&mut self, line: LineId);
}

/// Whether this address is somewhere out there. The devices at home trust whoever is in their network: apps may not call them, and a server out
/// there may not lead to them.
pub fn is_outside(to: Ipv4Addr, link: Option<&Link>) -> bool {
    let [a, b, c, _] = to.octets();
    let special = match a {
        0 | 10 | 127 | 224.. => true,
        100 => (64..128).contains(&b),
        169 => b == 254,
        172 => (16..32).contains(&b),
        192 => b == 168 || b == 0 && (c == 0 || c == 2) || b == 88 && c == 99,
        198 => (18..20).contains(&b) || b == 51 && c == 100,
        203 => b == 0 && c == 113,
        _ => false,
    };
    // At home others may be in use, too.
    let near = link.is_some_and(|l| {
        let mask = u32::MAX.checked_shl(32 - (l.prefix as u32).min(32)).unwrap_or(0);
        l.address.to_bits() & mask == to.to_bits() & mask || l.router == Some(to) || l.names.contains(&to)
    });
    !special && !near
}

/// A world without a network.
#[derive(Default)]
pub struct NoNet;

impl Net for NoNet {
    fn link(&self) -> Option<Link> {
        None
    }

    fn open(&mut self, _: Way) -> Result<LineId, Fault> {
        Err(Fault::Other("no network".into()))
    }

    fn stage(&mut self, _: LineId) -> Stage {
        Stage::Failed(Fault::NotFound)
    }

    fn send(&mut self, _: LineId, _: &[u8]) -> usize {
        0
    }

    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn news(&mut self, _: LineId) -> Option<News> {
        None
    }

    fn finish(&mut self, _: LineId) {}
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn close(&mut self, _: LineId) {}
}
