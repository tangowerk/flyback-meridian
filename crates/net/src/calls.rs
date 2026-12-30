//! Calls that an app makes. It names a computer and gets a number; it sees no address and no socket, and only a person decides whether it may call
//! at all. What it says is not believed: names are looked up here, and nothing leads into the network at home.

use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_home::{Calling, Door, Ipv4Addr, LineId, Link, Net, News, SocketAddrV4, Stage, Way, Why, dns::{self, Message}};

/// At a time. The shell has some for itself.
pub const MOST_CALLS: usize = 3;
/// Bytes of one answer, and of one thing said.
pub const PIECE: usize = 16 << 10;
/// Calls in this time, more have to wait: nobody is to be flooded.
const OFTEN: usize = 20;
const OFTEN_US: u64 = 60_000_000;
/// Nobody took anything for so long, or said anything: the app has forgotten it.
const FORGOTTEN_US: u64 = 60_000_000;
const NAME_US: u64 = 2_000_000;
const NAME_TRIES: usize = 4;
const DNS: u16 = 53;
/// So long the card may take to tell what a person has said before.
const CARD_US: u64 = 8_000_000;

#[derive(Default)]
pub struct Calls {
    calls: Vec<Call>,
    last: u32,
    /// When the last ones were made.
    times: Vec<u64>,
    /// The app whose calls these are.
    app: String,
    /// It asked, and a person said neither yes nor no.
    later: bool,
    /// All calls are of an app that has gone back to an older state.
    gone: bool,
    /// For tests: all calls go there, whatever they name. Those with TLS want the certificate of this name there; without one they go without TLS.
    pub detour: Option<(SocketAddrV4, Option<String>)>,
}

struct Call {
    id: u32,
    host: String,
    port: u16,
    /// With TLS.
    secure: bool,
    step: Step,
    /// When the app last did something with it.
    used: u64,
    /// Came, but not taken yet.
    rest: Vec<u8>,
}

enum Step {
    /// Until a person says something; since when.
    Asks(u64),
    /// To be looked up: how many tries there were.
    Finds(usize),
    /// Asked this server; the question's number, and until when.
    Asked { line: LineId, server: Ipv4Addr, id: u16, until: u64, tries: usize },
    Line(LineId),
    Failed(String),
}

/// Whether an app may call this address: only those that are somewhere out there. The devices at home trust whoever is in their network.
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

/// The usual ones for pages and for radio. Mail, for one, is not a thing for apps.
fn is_port(port: u16) -> bool {
    matches!(port, 80..=90 | 443 | 1024..)
}

impl Calls {
    /// A number for `state`, `send`, `take` and `hang_up`.
    pub fn call(&mut self, host: &str, port: u16, secure: bool, now: u64) -> Result<u32, String> {
        if !is_port(port) {
            return Err(format!("apps can't call port {port}"));
        }
        if host.parse::<Ipv4Addr>().is_err() && dns::ask(0, host, dns::A).is_none() || host.is_empty() {
            return Err("no name can be like this".to_string());
        }
        self.times.retain(|t| now < t + OFTEN_US);
        if self.calls.len() >= MOST_CALLS || self.times.len() >= OFTEN {
            return Err("too many calls".to_string());
        }
        self.times.push(now);
        self.last += 1;
        self.calls.push(Call { id: self.last, host: host.to_string(), port, secure, step: Step::Asks(now), used: now, rest: Vec::new() });
        Ok(self.last)
    }

    fn find(&mut self, id: u32, now: u64) -> Option<&mut Call> {
        let call = self.calls.iter_mut().find(|c| c.id == id)?;
        call.used = now;
        Some(call)
    }

    /// How many of the bytes were taken. 0: ask again later, or look how it stands.
    pub fn send(&mut self, net: &mut dyn Net, id: u32, data: &[u8], now: u64) -> usize {
        match self.find(id, now) {
            Some(Call { step: Step::Line(line), .. }) if matches!(net.stage(*line), Stage::Open(_)) => net.send(*line, &data[..data.len().min(PIECE)]),
            _ => 0,
        }
    }

    /// What there is, `most` bytes at most, and how it stands. `Ended` and `Failed` come only when all was taken.
    pub fn take(&mut self, net: &mut dyn Net, id: u32, most: usize, now: u64) -> (Vec<u8>, Calling) {
        let Some(call) = self.find(id, now) else { return (Vec::new(), Calling::Failed("the call is over".to_string())) };
        let line = match &call.step {
            Step::Asks(_) => return (Vec::new(), Calling::Asks),
            Step::Finds(_) | Step::Asked { .. } => return (Vec::new(), Calling::Opening),
            Step::Failed(why) => return (Vec::new(), Calling::Failed(why.clone())),
            Step::Line(line) => *line,
        };
        let most = most.min(PIECE);
        while call.rest.len() < most
            && let Some(news) = net.news(line)
        {
            if let News::Bytes(bytes, _) = news {
                call.rest.extend(bytes);
            }
        }
        let taken = call.rest.len().min(most);
        let data = call.rest.drain(..taken).collect();
        let state = match net.stage(line) {
            Stage::Opening => Calling::Opening,
            // There may be more: how it ended is said once all of it was taken.
            _ if !call.rest.is_empty() || taken == most && most > 0 => Calling::Open,
            Stage::Open(_) | Stage::Asks(_) => Calling::Open,
            Stage::Ended(_) => Calling::Ended,
            Stage::Failed(why) => Calling::Failed(why.to_string()),
        };
        (data, state)
    }

    pub fn hang_up(&mut self, net: &mut dyn Net, id: u32) {
        self.calls.extract_if(.., |c| c.id == id).for_each(|c| c.close(net));
    }

    /// The app is gone, or another one is in front.
    pub fn end(&mut self, net: &mut dyn Net, door: &mut Door) {
        self.calls.drain(..).for_each(|c| c.close(net));
        self.later = false;
        (door.app_asks, door.app_told) = (None, None);
    }

    /// Nobody knows these calls any more: they end at the next turn.
    pub fn let_go(&mut self) {
        self.gone |= !self.calls.is_empty();
    }

    /// Call in every turn, with the app in front.
    pub fn poll(&mut self, net: &mut dyn Net, door: &mut Door, app: &str, now: u64) {
        if self.app != app {
            self.end(net, door);
            self.app = app.to_string();
        }
        if core::mem::take(&mut self.gone) {
            self.calls.drain(..).for_each(|c| c.close(net));
        }
        self.calls.extract_if(.., |c| now > c.used + FORGOTTEN_US && !matches!(c.step, Step::Asks(_))).for_each(|c| c.close(net));
        self.ask_person(door, now);
        let detour = &self.detour;
        for call in &mut self.calls {
            call.poll(net, detour, now);
        }
    }

    fn ask_person(&mut self, door: &mut Door, now: u64) {
        let oldest = self.calls.iter().filter_map(|c| if let Step::Asks(since) = c.step { Some(since) } else { None }).min();
        let Some(oldest) = oldest else {
            (door.app_asks, door.app_told) = (None, None);
            return;
        };
        if let Some(told) = door.app_told.take().filter(|_| door.app_asks.is_some()) {
            match told {
                Some(may) => door.set_pass(&self.app, Some(may)),
                None => self.later = true,
            }
        }
        let may = match door.may_call(&self.app) {
            // The card may still say it.
            None if !door.ready && now < oldest + CARD_US => return,
            None if self.later => false,
            None => {
                door.app_asks.get_or_insert_with(|| self.app.clone());
                return;
            }
            Some(may) => may,
        };
        door.app_asks = None;
        for call in self.calls.iter_mut().filter(|c| matches!(c.step, Step::Asks(_))) {
            // The time that a person took isn't the app's.
            call.used = now;
            call.step = if may { Step::Finds(0) } else { Step::Failed("this app may not use the network".to_string()) };
        }
    }
}

impl Call {
    fn close(self, net: &mut dyn Net) {
        if let Step::Line(line) | Step::Asked { line, .. } = self.step {
            net.close(line);
        }
    }

    fn fail(&mut self, why: impl Into<String>) {
        self.step = Step::Failed(why.into());
    }

    fn poll(&mut self, net: &mut dyn Net, detour: &Option<(SocketAddrV4, Option<String>)>, now: u64) {
        match &mut self.step {
            Step::Finds(tries) => {
                let tries = *tries;
                if let Some((to, name)) = detour {
                    let name = name.clone().filter(|_| self.secure);
                    return self.go(net, name.map_or(Way::Tcp(*to), |host| Way::Tls { to: *to, host }));
                }
                if let Ok(address) = self.host.parse() {
                    return self.reach(net, &[address]);
                }
                let Some(link) = net.link() else { return self.fail("no network") };
                if link.names.is_empty() {
                    return self.fail("the network has named no server for names");
                }
                if tries == NAME_TRIES {
                    return self.fail("no answer from the server for names");
                }
                let server = link.names[tries % link.names.len()];
                let id = (now.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as u16;
                let Some(question) = dns::ask(id, &self.host, dns::A) else { return self.fail("no name can be like this") };
                match net.open(Way::Udp(None)) {
                    Ok(line) => {
                        // The first packet always finds room.
                        net.send_to(line, SocketAddrV4::new(server, DNS), &question, None);
                        self.step = Step::Asked { line, server, id, until: now + NAME_US, tries: tries + 1 };
                    }
                    Err(why) => self.fail(why.to_string()),
                }
            }
            Step::Asked { line, server, id, until, tries } => {
                let (line, id) = (*line, *id);
                let from = SocketAddrV4::new(*server, DNS);
                let mut next = (now >= *until).then_some(Step::Finds(*tries));
                while let Some(news) = net.news(line) {
                    match news {
                        News::Packet { from: who, data, .. } if who == from => {
                            let Some(m) = Message::read(&data).filter(|m| m.answers(id, &self.host, dns::A)) else { continue };
                            let all: Vec<_> = m.answers.iter().filter_map(|a| a.address).collect();
                            net.close(line);
                            if m.is_unknown() {
                                return self.fail(format!("there is no {}", self.host));
                            }
                            if all.is_empty() {
                                return self.fail(format!("{} has no address", self.host));
                            }
                            return self.reach(net, &all);
                        }
                        News::Lost { why: Why::NoPort | Why::NoHost, .. } => next = Some(Step::Finds(*tries)),
                        _ => {}
                    }
                }
                if matches!(net.stage(line), Stage::Failed(_)) {
                    next = Some(Step::Finds(*tries));
                }
                if let Some(next) = next {
                    net.close(line);
                    self.step = next;
                }
            }
            _ => {}
        }
    }

    fn reach(&mut self, net: &mut dyn Net, all: &[Ipv4Addr]) {
        let link = net.link();
        match all.iter().find(|a| is_outside(**a, link.as_ref())) {
            Some(address) => self.open(net, SocketAddrV4::new(*address, self.port)),
            None => self.fail("apps can't call devices at home"),
        }
    }

    fn open(&mut self, net: &mut dyn Net, to: SocketAddrV4) {
        self.go(net, if self.secure { Way::Tls { to, host: self.host.clone() } } else { Way::Tcp(to) });
    }

    fn go(&mut self, net: &mut dyn Net, way: Way) {
        match net.open(way) {
            Ok(line) => self.step = Step::Line(line),
            Err(why) => self.fail(why.to_string()),
        }
    }
}
