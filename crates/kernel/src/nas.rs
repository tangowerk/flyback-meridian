//! Storage of other computers as folders in /net. What is said to them is in crates/smb; here are its sockets, and a `Tree` for whoever doesn't
//! care where a file is.

use crate::{card::Tree, println, sticks::Trouble, time};
use alloc::{collections::{BTreeMap, BTreeSet}, format, string::{String, ToString}, vec, vec::Vec};
use core::task::{Poll, ready};
use luneo_beam_emu::{self as emu, System};
use luneo_beam_files::{Answer, Error, Found};
use luneo_beam_home::{Door, Fault, Kind, Mount, Mounted, Room};
use luneo_beam_home::Event;
use luneo_beam_smb::{Goal, Link, Share, State, Who, Wire, hash};
use smoltcp::iface::{Interface, SocketHandle, SocketSet};
use smoltcp::socket::{dns, tcp};
use smoltcp::time::Duration;
use smoltcp::wire::{DnsQueryType, IpAddress, Ipv4Address};

/// Its folder in the root.
pub const NET: &str = "net";

const PORT: u16 = 445;
/// What may be on its way: on a gigabit a server fills this in 4 ms.
const RECEIVE: usize = 512 << 10;
const SEND: usize = 256 << 10;
/// So many packets go in one turn while more than one waits.
const PACKETS: usize = 16;
/// So long one turn works on all of them, and beside a game with sound.
const TURN_US: u64 = 1000;
const CAREFUL_US: u64 = 300;
/// One that somebody wanted to have, and nobody asks for any more.
const LEFT_US: u64 = 2_000_000;
/// Those that come back after a start are called again until they are there: the server may have been started just now, too.
const AGAIN_US: u64 = 20_000_000;
const TRIES: u32 = 15;
/// Goodbye takes no longer.
const LEAVE_US: u64 = 30_000_000;
/// The same before the power goes, when somebody waits in front of it.
const STORE_US: u64 = 10_000_000;
/// Who asks for that.
const OFF: u32 = u32::MAX - 1;
/// Volumes on sticks have small numbers.
const NUMBERS: u32 = 0x8000_0000;
/// Of so many files with games it knows where they are.
const MOST_PATHS: usize = 50_000;
const MOST: usize = 16;

/// Of a path that begins with /net: the name of the share, if there is one, and the rest without a slash at its start or end.
pub fn split(path: &str) -> Option<(&str, &str)> {
    let path = path.trim_matches('/');
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    first.eq_ignore_ascii_case(NET).then(|| rest.trim_start_matches('/').split_once('/').unwrap_or((rest, "")))
}

/// The same for all storage that isn't the card.
pub fn outside(path: &str) -> Option<(&str, &str)> {
    crate::sticks::split(path).or_else(|| split(path))
}

/// Files, wherever they are.
pub enum At<'a> {
    Disk(&'a mut Tree),
    Net(&'a mut Net, u32),
}

macro_rules! either {
    ($self:ident, $t:ident => $disk:expr, $s:ident, $user:ident => $net:expr) => {
        match $self {
            At::Disk($t) => $disk,
            At::Net(Net { share: $s, .. }, $user) => {
                let $user = *$user;
                $net.map_err(Error::Fault)
            }
        }
    };
}

impl At<'_> {
    pub fn list(&mut self, path: &str) -> Answer<Vec<Found>, Trouble> {
        match self {
            At::Disk(t) => t.list(path),
            At::Net(net, user) => {
                let list = ready!(net.share.list(*user, path)).map_err(Error::Fault)?;
                Poll::Ready(Ok(list.into_iter().map(|f| net.found(path, f)).collect()))
            }
        }
    }

    pub fn find(&mut self, path: &str) -> Answer<Found, Trouble> {
        match self {
            At::Disk(t) => t.find(path),
            At::Net(net, user) => {
                let found = ready!(net.share.find(*user, path)).map_err(Error::Fault)?;
                Poll::Ready(Ok(net.found(path.trim_end_matches('/').rsplit_once('/').map_or("", |p| p.0), found)))
            }
        }
    }

    pub fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize, Trouble> {
        either!(self, t => t.read(path, from, buffer), s, user => s.read(user, path, from, buffer))
    }

    pub fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<(), Trouble> {
        either!(self, t => t.write(path, from, data), s, user => s.write(user, path, from, data))
    }

    pub fn patch(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<(), Trouble> {
        either!(self, t => t.patch(path, from, data), s, user => s.patch(user, path, from, data))
    }

    pub fn make_folder(&mut self, path: &str) -> Answer<(), Trouble> {
        either!(self, t => t.make_folder(path), s, user => s.make_folder(user, path))
    }

    pub fn remove(&mut self, path: &str) -> Answer<(), Trouble> {
        either!(self, t => t.remove(path), s, user => s.remove(user, path))
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Answer<(), Trouble> {
        either!(self, t => t.rename(from, to), s, user => s.rename(user, from, to, false))
    }

    pub fn replace(&mut self, from: &str, to: &str) -> Answer<(), Trouble> {
        either!(self, t => t.replace(from, to), s, user => s.rename(user, from, to, true))
    }

    /// As it is noted there, if counting would mean to read a lot: 256 MB on a disk of 2 TB with FAT32.
    pub fn room(&mut self) -> Answer<Room, Trouble> {
        either!(self, t => t.room_noted(), s, user => s.room(user))
    }

    pub fn settle(&mut self, path: &str) -> Answer<(), Trouble> {
        either!(self, t => t.settle(), s, user => s.settle(user, path))
    }
}

enum Stage {
    /// Somebody wants to call.
    Wanted,
    Asks(dns::QueryHandle),
    Calls,
    Open,
    Closed(&'static str),
}

/// A connection, or none.
struct Cable {
    port: u16,
    stage: Stage,
    socket: Option<SocketHandle>,
    /// The socket is of no use any more.
    ends: bool,
}

/// The cable with its socket, for a moment.
struct Line<'a, 'b> {
    cable: &'a mut Cable,
    socket: Option<&'a mut tcp::Socket<'b>>,
}

impl Wire for Line<'_, '_> {
    fn call(&mut self) {
        (self.cable.stage, self.cable.ends) = (Stage::Wanted, true);
    }

    fn state(&self) -> Link {
        match self.cable.stage {
            Stage::Wanted | Stage::Asks(_) | Stage::Calls => Link::Calling,
            Stage::Open => Link::Open,
            Stage::Closed(why) => Link::Closed(why),
        }
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        // The buffer is a ring: its end and its beginning are two pieces, for two turns.
        if let Some(s) = self.socket.as_mut().filter(|s| s.can_recv()) {
            let _ = s.recv(|bytes| (take(bytes), ()));
        }
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.socket.as_mut().map_or(0, |s| s.send_slice(bytes).unwrap_or(0))
    }

    fn hang_up(&mut self) {
        (self.cable.stage, self.cable.ends) = (Stage::Closed("hung up"), true);
    }
}

/// One share with its folder.
pub struct Net {
    number: u32,
    name: String,
    share: Share,
    cable: Cable,
    /// It isn't there yet for others: when somebody asked last what became of it.
    waits: Option<u64>,
    /// Since when it says goodbye.
    leaves: Option<u64>,
    /// When it is called again, and how often it was.
    calls: Option<(u64, u32)>,
    /// Where files with games are, by their numbers: the list of games has no more of them.
    paths: BTreeMap<u32, String>,
}

impl Net {
    /// As others know files.
    fn found(&mut self, folder: &str, f: luneo_beam_smb::Found) -> Found {
        if f.entry.kind == Kind::File && System::is_known_in(System::of_folder(folder), &f.entry.name) && self.paths.len() < MOST_PATHS {
            self.paths.entry(f.place).or_insert_with(|| format!("{}/{}", folder.trim_end_matches('/'), f.entry.name));
        }
        Found { entry: f.entry, cluster: f.place, stamp: f.stamp }
    }

    fn is_up(&self) -> bool {
        matches!(self.share.state(), State::Up(_))
    }

    fn says(&self) -> String {
        match self.share.state() {
            State::Up(about) => {
                let (d, how) = (about.dialect, if about.encrypted { "encrypted" } else if about.signed { "signed" } else { "not signed" });
                // 3.0.0 is called 3.0.
                let last = if d & 15 == 0 { String::new() } else { format!(".{}", d & 15) };
                format!("SMB {}.{}{last}, {how}", d >> 8, d >> 4 & 15)
            }
            State::Asleep => "asleep until somebody wants something".into(),
            State::Calls => "calling".into(),
            State::Failed(why) | State::Refused(why) => why,
        }
    }
}

#[derive(Default)]
pub struct Nets {
    all: Vec<Net>,
    /// Sockets that still say that it is over, and for how many turns.
    leaving: Vec<(SocketHandle, u8)>,
    dns: Option<SocketHandle>,
    last: u32,
    /// Our own port of the last call.
    own: u16,
    first: usize,
    /// Those from the card are there.
    restored: bool,
    /// Since when `store` waits.
    stores: Option<u64>,
    kept: BTreeSet<String>,
}

impl Nets {
    pub fn is_empty(&self) -> bool {
        self.names().next().is_none()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.there().map(|n| n.name.as_str())
    }

    fn there(&self) -> impl Iterator<Item = &Net> {
        self.all.iter().filter(|n| n.waits.is_none() && n.leaves.is_none())
    }

    /// As its folder is called.
    pub fn name(&self, name: &str) -> Option<&str> {
        self.by_name(name).map(|n| n.name.as_str())
    }

    fn by_name(&self, name: &str) -> Option<&Net> {
        self.there().find(|n| n.name.to_lowercase() == name.to_lowercase())
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        self.by_name(name).map(|n| n.number)
    }

    /// What it is known by at any time.
    pub fn identity(&self, name: &str) -> Option<u64> {
        self.by_name(name).map(|n| {
            let goal = n.share.goal();
            emu::sum(format!("{}:{}/{}", goal.server, n.cable.port, goal.share).to_lowercase().as_bytes()) | 1
        })
    }

    pub fn root(&self, number: u32) -> Option<String> {
        self.there().find(|n| n.number == number).map(|n| format!("/{NET}/{}", n.name))
    }

    /// Those that can be read, with their numbers; or all.
    pub fn numbers(&self, up: bool) -> impl Iterator<Item = (u32, String)> {
        self.there().filter(move |n| !up || n.is_up()).map(|n| (n.number, format!("/{NET}/{}", n.name)))
    }

    /// `ask` gets the path that it has there. It never keeps the turn waiting.
    pub fn at<T>(&mut self, user: u32, name: &str, rest: &str, ask: &mut dyn FnMut(&mut At, &str) -> Answer<T, Trouble>) -> luneo_beam_home::Answer<T> {
        let Some(number) = self.number(name) else { return Poll::Ready(Err(Fault::NotFound)) };
        let Some(net) = self.all.iter_mut().find(|n| n.number == number) else { return Poll::Ready(Err(Fault::NotFound)) };
        ask(&mut At::Net(net, user), &format!("/{rest}")).map_err(|e| match e {
            Error::Fault(why) => why,
            Error::Card(why) => Fault::Other(why.to_string()),
        })
    }

    /// Of a file with a game that was found: see `Stored`.
    pub fn contents(&mut self, user: u32, number: u32, place: u32, from: u64, buffer: &mut [u8]) -> luneo_beam_home::Answer<usize> {
        let Some(net) = self.all.iter_mut().find(|n| n.number == number && n.leaves.is_none()) else { return Poll::Ready(Err(Fault::Other("this share isn't mounted any more".into()))) };
        let Some(path) = net.paths.get(&place) else { return Poll::Ready(Err(Fault::NotFound)) };
        net.share.read(user, path, from, buffer)
    }

    fn add(&mut self, name: String, port: Option<u16>, goal: Goal) -> &mut Net {
        self.last += 1;
        let cable = Cable { port: port.unwrap_or(PORT), stage: Stage::Closed(""), socket: None, ends: false };
        self.all.push(Net { number: NUMBERS | self.last, name, share: Share::new(goal), cable, waits: None, leaves: None, calls: None, paths: BTreeMap::new() });
        self.all.last_mut().expect("just added")
    }

    pub fn list(&self) -> Vec<Mounted> {
        self.there().map(|n| {
            let goal = n.share.goal();
            let port = if n.cable.port == PORT { String::new() } else { format!(":{}", n.cable.port) };
            Mounted { name: n.name.clone(), from: format!("//{}{port}/{}", goal.server, goal.share), user: goal.who.as_ref().map(|w| w.user.clone()), kept: self.kept.contains(&n.name), state: n.says() }
        }).collect()
    }

    pub fn mount(&mut self, m: &Mount) -> luneo_beam_home::Answer<()> {
        let now = time::micros();
        if self.name(&m.name).is_some() {
            return Poll::Ready(Err(Fault::Exists));
        }
        let goal = Goal { server: m.server.clone(), share: m.share.clone(), who: m.user.as_ref().map(|(user, password)| Who { user: user.clone(), secret: hash(password) }) };
        let same = |n: &Net| n.waits.is_some() && n.name == m.name && *n.share.goal() == goal;
        if !self.all.iter().any(same) {
            if self.all.len() >= MOST {
                return Poll::Ready(Err(Fault::Other(format!("not more than {MOST}"))));
            }
            self.add(m.name.clone(), m.port, goal.clone()).waits = Some(now);
        }
        let Some(net) = self.all.iter_mut().find(|n| same(n)) else { return Poll::Pending };
        net.waits = Some(now);
        let done = ready!(net.share.ready(0));
        match done {
            Ok(()) => net.waits = None,
            // It goes with the next turn.
            Err(_) => net.waits = Some(0),
        }
        Poll::Ready(done)
    }

    /// Those that come back after a start.
    pub fn keep(&mut self, name: &str, keep: bool, door: &mut Door) -> Result<(), Fault> {
        let net = self.by_name(name).ok_or(Fault::NotFound)?;
        if !door.shares_known {
            return Err(Fault::NoCard);
        }
        let (name, goal, port) = (net.name.clone(), net.share.goal().clone(), net.cable.port);
        let before = door.shares.len();
        door.shares.retain(|s| s.name != name);
        if keep {
            door.shares.push(luneo_beam_home::Share { name: name.clone(), server: goal.server, port: (port != PORT).then_some(port), share: goal.share, user: goal.who.map(|w| (w.user, w.secret)) });
            self.kept.insert(name);
        } else {
            self.kept.remove(&name);
        }
        door.shares_changed |= keep || door.shares.len() != before;
        Ok(())
    }

    pub fn unmount(&mut self, name: &str) -> luneo_beam_home::Answer<()> {
        let now = time::micros();
        let Some(net) = self.all.iter_mut().find(|n| n.waits.is_none() && n.name == name) else { return Poll::Ready(Err(Fault::NotFound)) };
        let since = *net.leaves.get_or_insert(now);
        let done = match net.share.leave() {
            Poll::Pending if now < since + LEAVE_US => return Poll::Pending,
            Poll::Pending => Err(Fault::Other("the server doesn't answer any more".into())),
            // Also what went wrong before.
            Poll::Ready(done) => match net.share.settle(0, "/") {
                Poll::Ready(settled) => done.and(settled),
                Poll::Pending => done,
            },
        };
        (net.leaves, net.waits) = (None, Some(0));
        Poll::Ready(done)
    }

    /// Before the power goes: all that was written gets to the servers. Ask until there is an answer, or why it didn't.
    pub fn store(&mut self) -> Poll<Result<(), String>> {
        let now = time::micros();
        let is_late = now > *self.stores.get_or_insert(now) + STORE_US;
        let (mut waits, mut failed) = (false, None);
        for net in self.all.iter_mut().filter(|n| n.waits.is_none() && n.leaves.is_none() && !n.share.is_quiet()) {
            match net.share.settle(OFF, "/") {
                Poll::Ready(Err(why)) => failed = Some(format!("/{NET}/{} hasn't stored everything: {why}", net.name)),
                _ if is_late => failed = Some(format!("/{NET}/{} hasn't stored everything yet", net.name)),
                _ => waits = true,
            }
        }
        if waits && failed.is_none() {
            return Poll::Pending;
        }
        self.stores = None;
        Poll::Ready(failed.map_or(Ok(()), Err))
    }

    /// Says goodbye to all servers: true when they have heard it. The folders stay.
    pub fn leave(&mut self) -> bool {
        self.all.iter_mut().map(|n| n.share.leave().is_pending()).filter(|p| *p).count() == 0
    }

    /// How many packets may go in this turn: usually a socket sends one.
    pub fn packets(&self, sockets: &SocketSet) -> usize {
        let waits = |s| sockets.get::<tcp::Socket>(s).send_queue() > 1460;
        if self.all.iter().filter_map(|n| n.cable.socket).any(waits) { PACKETS } else { 1 }
    }

    /// Call in every turn of the main loop.
    pub fn poll(&mut self, interface: &mut Interface, sockets: &mut SocketSet, names: &[Ipv4Address], door: &mut Door, careful: bool, clock: u64) {
        if door.shares_known && !self.restored {
            self.restored = true;
            for s in door.shares.clone() {
                if self.name(&s.name).is_none() && self.all.len() < MOST {
                    let goal = Goal { server: s.server, share: s.share, who: s.user.map(|(user, secret)| Who { user, secret }) };
                    self.kept.insert(s.name.clone());
                    self.add(s.name, s.port, goal).calls = Some((0, 0));
                }
            }
        }
        self.leaving.retain_mut(|(handle, turns)| {
            *turns -= 1;
            if *turns == 0 {
                sockets.remove(*handle);
            }
            *turns > 0
        });
        if self.all.is_empty() {
            return;
        }
        let now = time::micros();
        for i in (0..self.all.len()).rev() {
            let net = &mut self.all[i];
            if net.waits.is_some_and(|asked| now > asked + LEFT_US) || net.leaves.is_some_and(|since| now > since + LEAVE_US + LEFT_US) {
                let net = self.all.remove(i);
                if let Stage::Asks(query) = net.cable.stage
                    && let Some(dns) = self.dns
                {
                    sockets.get_mut::<dns::Socket>(dns).cancel_query(query);
                }
                net.cable.socket.into_iter().for_each(|s| self.hang_up(sockets, s));
            }
        }
        let has_network = interface.ipv4_addr().is_some();
        let end = now + if careful { CAREFUL_US } else { TURN_US };
        let count = self.all.len();
        let first = (self.first + 1) % count.max(1);
        self.first = first;
        for i in (0..count).map(|n| (first + n) % count) {
            if let Some((at, tries)) = self.all[i].calls
                && has_network
                && now >= at
            {
                let net = &mut self.all[i];
                net.calls = match net.share.state() {
                    State::Calls => Some((at, tries)),
                    State::Up(_) | State::Refused(_) => None,
                    _ if tries >= TRIES => None,
                    _ => {
                        net.share.wake();
                        Some((now + AGAIN_US, tries + 1))
                    }
                };
            }
            self.connect(i, interface, sockets, names);
            let net = &mut self.all[i];
            let socket = net.cable.socket.map(|s| sockets.get_mut::<tcp::Socket>(s));
            net.share.poll(&mut Line { cable: &mut net.cable, socket }, &time::micros, end, clock);
            for line in net.share.take_log() {
                println!("/{NET}/{}: {line}", net.name);
            }
        }
    }

    fn hang_up(&mut self, sockets: &mut SocketSet, socket: SocketHandle) {
        sockets.get_mut::<tcp::Socket>(socket).abort();
        // Until it had its turn to send.
        self.leaving.push((socket, 3));
    }

    /// Looks up the name, calls, and sees what became of it.
    fn connect(&mut self, i: usize, interface: &mut Interface, sockets: &mut SocketSet, names: &[Ipv4Address]) {
        if core::mem::take(&mut self.all[i].cable.ends)
            && let Some(old) = self.all[i].cable.socket.take()
        {
            self.hang_up(sockets, old);
        }
        let net = &mut self.all[i];
        let (cable, server) = (&mut net.cable, net.share.goal().server.as_str());
        let to = match cable.stage {
            Stage::Wanted if interface.ipv4_addr().is_none() => {
                cable.stage = Stage::Closed("there is no network");
                return;
            }
            Stage::Wanted => match server.parse::<Ipv4Address>() {
                Ok(address) => address,
                Err(_) => {
                    let dns = *self.dns.get_or_insert_with(|| sockets.add(dns::Socket::new(&[], Vec::new())));
                    let dns = sockets.get_mut::<dns::Socket>(dns);
                    let servers: Vec<IpAddress> = names.iter().take(smoltcp::config::DNS_MAX_SERVER_COUNT).map(|a| IpAddress::Ipv4(*a)).collect();
                    dns.update_servers(&servers);
                    cable.stage = match dns.start_query(interface.context(), server, DnsQueryType::A) {
                        Ok(query) if !servers.is_empty() => Stage::Asks(query),
                        _ => Stage::Closed("nobody here knows names, only addresses go"),
                    };
                    return;
                }
            },
            Stage::Asks(query) => {
                let Some(dns) = self.dns else { return };
                match sockets.get_mut::<dns::Socket>(dns).get_query_result(query) {
                    Err(dns::GetQueryResultError::Pending) => return,
                    Err(dns::GetQueryResultError::Failed) => {
                        cable.stage = Stage::Closed("nobody knows this name");
                        return;
                    }
                    Ok(all) => match all.first() {
                        Some(IpAddress::Ipv4(address)) => *address,
                        None => {
                            cable.stage = Stage::Closed("nobody knows this name");
                            return;
                        }
                    },
                }
            }
            Stage::Calls | Stage::Open => {
                let Some(socket) = cable.socket.map(|s| sockets.get::<tcp::Socket>(s)) else { return };
                if matches!(cable.stage, Stage::Calls) {
                    if socket.may_send() {
                        cable.stage = Stage::Open;
                    } else if !socket.is_open() {
                        cable.stage = Stage::Closed("nobody answers at this address and port");
                    }
                } else if !socket.may_recv() && !socket.can_recv() {
                    if !socket.is_open() {
                        // One that only hangs up will be called again when somebody wants something.
                        crate::audio::tell(Event::Lost);
                    }
                    cable.stage = Stage::Closed(if socket.is_open() { "the server hung up" } else { "the connection is broken" });
                }
                return;
            }
            Stage::Closed(_) => return,
        };
        let buffer = |n| tcp::SocketBuffer::new(vec![0; n]);
        let mut socket = tcp::Socket::new(buffer(RECEIVE), buffer(SEND));
        socket.set_nagle_enabled(false);
        socket.set_timeout(Some(Duration::from_secs(40)));
        socket.set_keep_alive(Some(Duration::from_secs(20)));
        // Below those of the shell's lines, and another one after each start.
        self.own = if self.own == 0 { 42_000 + (time::micros() % 6000) as u16 } else { 42_000 + (self.own - 41_999) % 6000 };
        cable.stage = match socket.connect(interface.context(), (IpAddress::Ipv4(to), cable.port), self.own) {
            Ok(()) => Stage::Calls,
            Err(_) => Stage::Closed("there is no way to this address"),
        };
        cable.socket = Some(sockets.add(socket));
    }
}
