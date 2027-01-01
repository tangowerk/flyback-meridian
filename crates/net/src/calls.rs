//! Calls that an app makes. It names a computer and gets a number; it sees no address and no socket, and only a person decides whether it may call
//! at all. What it says is not believed: names are looked up here, and nothing leads into the network at home.

use alloc::{format, string::{String, ToString}, vec::Vec};
use flyback_home::{Calling, Caller, Door, Ipv4Addr, LineId, May, Net, News, SocketAddrV4, Stage, Use, Way, Why, dns::{self, Message}};
pub use flyback_home::is_outside;

/// At a time. The shell has some for itself.
pub const MOST_CALLS: usize = 6;
/// Bytes of one answer, and of one thing said.
pub const PIECE: usize = 16 << 10;
/// Calls in this time, more have to wait: nobody is to be flooded.
const OFTEN: usize = 60;
const OFTEN_US: u64 = 60_000_000;
/// Nobody took anything for so long, or said anything: the app has forgotten it.
const FORGOTTEN_US: u64 = 60_000_000;
const FAILED: &str = "failed: ";
const NAME_US: u64 = 2_000_000;
const NAME_TRIES: usize = 4;
const DNS: u16 = 53;
const TELNET: u16 = 23;

#[derive(Default)]
pub struct Calls {
    calls: Vec<Call>,
    last: u32,
    /// When the last ones were made.
    times: Vec<u64>,
    /// All calls are of an app that has gone back to an older state.
    gone: bool,
    /// For tests: all calls go there, whatever they name. Those with TLS want the certificate of this name there; without one they go without TLS.
    pub detour: Option<(SocketAddrV4, Option<String>)>,
    /// For the log: how a call stands now, or why it is over. Never whom it is to.
    pub notes: Vec<String>,
}

struct Call {
    id: u32,
    host: String,
    port: u16,
    /// With TLS.
    secure: bool,
    /// A person has written this address down: it may be at home.
    listed: bool,
    step: Step,
    /// When the app last did something with it.
    used: u64,
    /// What the log knows of it.
    noted: &'static str,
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
        self.add(host, port, secure, false, now)
    }

    /// The same for the modem of a machine: also telnet, and with `listed`, an address that a person has written down, any computer.
    pub fn dial(&mut self, host: &str, port: u16, listed: bool, now: u64) -> Result<u32, String> {
        if !listed && port != TELNET && !is_port(port) {
            return Err(format!("only the list of dial can name port {port}"));
        }
        self.add(host, port, false, listed, now)
    }

    fn add(&mut self, host: &str, port: u16, secure: bool, listed: bool, now: u64) -> Result<u32, String> {
        if host.parse::<Ipv4Addr>().is_err() && dns::ask(0, host, dns::A).is_none() || host.is_empty() {
            return Err("no name can be like this".to_string());
        }
        self.times.retain(|t| now < t + OFTEN_US);
        if self.calls.len() >= MOST_CALLS || self.times.len() >= OFTEN {
            return Err("too many calls".to_string());
        }
        self.times.push(now);
        self.last += 1;
        self.calls.push(Call { id: self.last, host: host.to_string(), port, secure, listed, step: Step::Asks(now), used: now, noted: "", rest: Vec::new() });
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
        self.close(net, "hung up", |c| c.id == id);
    }

    fn close(&mut self, net: &mut dyn Net, why: &str, which: impl Fn(&Call) -> bool) {
        for call in self.calls.extract_if(.., |c| which(c)) {
            self.notes.push(format!("call {}: {why}", call.id));
            call.close(net);
        }
    }

    /// The app is gone, or another one is in front.
    pub fn end(&mut self, net: &mut dyn Net, door: &mut Door) {
        self.close(net, "its app isn't in front any more", |_| true);
        door.passes.leave();
    }

    /// Nobody knows these calls any more: they end at the next turn.
    pub fn let_go(&mut self) {
        self.gone |= !self.calls.is_empty();
    }

    /// Call in every turn, with the app in front.
    pub fn poll(&mut self, net: &mut dyn Net, door: &mut Door, app: &Caller, now: u64) {
        if door.passes.enter(app) {
            self.close(net, "another app is in front", |_| true);
        }
        if core::mem::take(&mut self.gone) {
            self.close(net, "its app went back to an older state", |_| true);
        }
        self.close(net, "its app has forgotten it", |c| now > c.used + FORGOTTEN_US && !matches!(c.step, Step::Asks(_)));
        self.ask_person(door, now);
        let detour = &self.detour;
        for call in &mut self.calls {
            call.poll(net, detour, now);
            if call.noted == FAILED {
                continue;
            }
            let (stands, why) = call.stands(net);
            if stands != call.noted {
                call.noted = stands;
                self.notes.push(format!("call {}: {stands}{why}", call.id));
            }
        }
    }

    fn ask_person(&mut self, door: &mut Door, now: u64) {
        let oldest = self.calls.iter().filter_map(|c| if let Step::Asks(since) = c.step { Some(since) } else { None }).min();
        let Some(oldest) = oldest else { return door.passes.forget(Use::Internet) };
        let may = match door.passes.ask(Use::Internet, door.ready, oldest, now) {
            May::Waits => return,
            may => may == May::Yes,
        };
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

    /// For the log: a word for it, and what is to be said behind it the first time.
    fn stands(&self, net: &mut dyn Net) -> (&'static str, String) {
        let word = match &self.step {
            Step::Asks(_) => "somebody is asked",
            Step::Finds(_) | Step::Asked { .. } => "its name is looked up",
            Step::Failed(why) => return (FAILED, why.clone()),
            Step::Line(line) => match net.stage(*line) {
                Stage::Opening => "opens",
                Stage::Open(_) | Stage::Asks(_) => "open",
                Stage::Ended(_) => "the other side has hung up",
                Stage::Failed(why) => return (FAILED, why.to_string()),
            },
        };
        (word, String::new())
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
        match all.iter().find(|a| self.listed || is_outside(**a, link.as_ref())) {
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
