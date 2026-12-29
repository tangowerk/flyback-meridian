//! Storage of another computer in the network: a client for SMB 2.1 to 3.1.1 (Samba, Windows, a NAS), for reading and writing. The first
//! version of SMB isn't safe and isn't spoken.
//!
//! No sockets here: `Share::poll` gets a `Wire`. The questions are those of the shell's world: ask the same again until the answer is there.
//! A connection that was lost is made anew when somebody wants something. What only reads is then asked again; what was being written isn't,
//! because nobody knows how much of it the server still has: that is an error, and the file has to be written from its beginning.
//!
//! With a password every answer has to be signed (or encrypted, if the server wants that). Without one, as a guest, there is no key for it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod crypt;
mod enter;
#[cfg(test)]
mod hostile;
mod line;
mod msg;
mod ntlm;
mod ops;
mod wire;

pub use ntlm::{Who, hash};
pub use ops::Found;

use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::cell::{Cell, RefCell};
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use line::Line;
use luneo_beam_home::{Answer, Fault, Room};
use ops::{Done, Request};

/// Bytes of a file in one request.
pub(crate) const PIECE: usize = 128 << 10;
/// Bytes that are signed or encrypted before somebody looks at the clock: less than half a millisecond, whatever the way.
const STEP: usize = 4 << 10;
/// Whoever failed to reach the server needn't try again for each question.
const AGAIN_US: u64 = 4_000_000;
/// A connection has to come about in this time.
const CALL_US: u64 = 8_000_000;
/// Without anything to do the server is asked now and then whether it is still there.
const ECHO_US: u64 = 60_000_000;
/// A question that nobody came back for.
const LEFT_US: u64 = 5_000_000;

/// The network's side of a connection.
pub trait Wire {
    /// Begins a new connection; the old one, if there is one, is of no use any more.
    fn call(&mut self);
    fn state(&self) -> Link;
    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize);
    /// How much of it was taken.
    fn send(&mut self, bytes: &[u8]) -> usize;
    fn hang_up(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Calling,
    Open,
    /// Nothing comes any more: why.
    Closed(&'static str),
}

/// Where to, and as who.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub server: String,
    pub share: String,
    /// `None`: as a guest.
    pub who: Option<Who>,
}

/// What came out of the login.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// 0x0311: 3.1.1
    pub dialect: u16,
    pub signed: bool,
    pub encrypted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Not connected, and that is no fault: nobody wants anything.
    Asleep,
    Calls,
    Up(About),
    Failed(String),
    /// The server doesn't let us in. It isn't tried again: some lock the account after a few wrong passwords.
    Refused(String),
}

pub(crate) type Work<T> = Pin<Box<dyn Future<Output = T>>>;

pub(crate) struct Core {
    pub goal: Goal,
    pub line: RefCell<Line>,
    pub now: Cell<u64>,
    /// Seconds since 1970.
    pub clock: Cell<u64>,
    pub state: RefCell<State>,
    pub link: Cell<Link>,
    /// Somebody wants a connection.
    pub wanted: Cell<bool>,
    pub calls: Cell<bool>,
    /// Logins that came to an end, and when the last one did.
    pub tries: Cell<u32>,
    pub tried: Cell<u64>,
    /// What the server takes at once.
    pub most_read: Cell<usize>,
    pub most_write: Cell<usize>,
    pub opens: RefCell<Vec<Rc<ops::Open>>>,
    /// Those that are just being put away.
    pub closing: RefCell<Vec<Rc<ops::Open>>>,
    /// Files that were being written when the connection was lost, or couldn't be stored: until somebody hears of it.
    pub broken: RefCell<Vec<(String, String)>>,
    pub log: RefCell<Vec<String>>,
}

impl Core {
    pub fn say(&self, line: String) {
        let log = &mut *self.log.borrow_mut();
        if log.len() < 32 {
            log.push(line);
        }
    }
}

struct Job {
    user: u32,
    request: Request,
    work: Work<Result<Done, Fault>>,
    asked: u64,
}

/// One share of a server.
pub struct Share {
    core: Rc<Core>,
    jobs: Vec<Job>,
    enters: Option<Work<Result<About, enter::Why>>>,
    /// Puts away what nobody uses any more.
    tends: Option<Work<()>>,
}

impl Share {
    pub fn new(goal: Goal) -> Self {
        let core = Core {
            goal, line: RefCell::new(Line::new()), now: Cell::new(0), clock: Cell::new(0), state: RefCell::new(State::Asleep), link: Cell::new(Link::Closed("")), wanted: Cell::new(false), calls: Cell::new(false), tries: Cell::new(0), tried: Cell::new(0),
            most_read: Cell::new(PIECE), most_write: Cell::new(PIECE), opens: RefCell::default(), closing: RefCell::default(), broken: RefCell::default(), log: RefCell::default(),
        };
        Self { core: Rc::new(core), jobs: Vec::new(), enters: None, tends: None }
    }

    pub fn goal(&self) -> &Goal {
        &self.core.goal
    }

    pub fn state(&self) -> State {
        self.core.state.borrow().clone()
    }

    pub fn take_log(&self) -> Vec<String> {
        core::mem::take(&mut self.core.log.borrow_mut())
    }

    /// In every turn of the main loop. `clock`: microseconds; `time`: seconds since 1970, 0: unknown. It stops soon after `until`.
    pub fn poll(&mut self, wire: &mut dyn Wire, clock: &dyn Fn() -> u64, until: u64, time: u64) {
        self.core.now.set(clock());
        self.core.clock.set(time);
        self.carry(wire, clock, until);
        self.enter(wire);
        self.tend();
        let now = self.core.now.get();
        self.jobs.retain(|j| now < j.asked + LEFT_US);
    }

    /// Between the network and the line.
    fn carry(&self, wire: &mut dyn Wire, clock: &dyn Fn() -> u64, until: u64) {
        let core = &*self.core;
        let now = core.now.get();
        if core.calls.take() {
            wire.call();
        }
        core.link.set(wire.state());
        let line = &mut *core.line.borrow_mut();
        let is_up = matches!(*core.state.borrow(), State::Up(_));
        let mut brought = false;
        if core.link.get() != Link::Calling {
            wire.receive(&mut |bytes| {
                brought = !bytes.is_empty();
                line.feed(bytes)
            });
        }
        while line.work(STEP, now) && clock() < until {}
        if let Link::Closed(why) = core.link.get()
            && !brought
            && (is_up || self.enters.is_some() && !core.calls.get() && !line.is_idle())
            && !line.has_more()
        {
            line.kill(why);
        }
        line.watch(now);
        if core.link.get() == Link::Open && !line.output().is_empty() {
            let n = wire.send(line.output());
            line.sent(n);
        }
        let dead = line.dead().filter(|_| is_up);
        if is_up && dead.is_none() && line.is_idle() && now > line.heard + ECHO_US {
            line.heard = now;
            line.post(msg::echo(), now);
        }
        if let Some(why) = dead {
            wire.hang_up();
            core.lost(why);
        }
    }

    /// The login, if somebody wants one.
    fn enter(&mut self, wire: &mut dyn Wire) {
        let core = &self.core;
        if self.enters.is_none() && core.wanted.take() && matches!(*core.state.borrow(), State::Asleep | State::Failed(_)) {
            *core.state.borrow_mut() = State::Calls;
            self.enters = Some(Box::pin(enter::enter(core.clone())));
        }
        let Some(work) = &mut self.enters else { return };
        let Poll::Ready(done) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) else { return };
        self.enters = None;
        let state = match done {
            Ok(about) => {
                core.say(alloc::format!("SMB {:x}.{:x}.{:x}, {}", about.dialect >> 8, about.dialect >> 4 & 15, about.dialect & 15, if about.encrypted { "encrypted" } else if about.signed { "signed" } else { "as a guest, not signed" }));
                State::Up(about)
            }
            Err(why) => {
                core.line.borrow_mut().kill("");
                wire.hang_up();
                core.say(why.words.clone());
                if why.refused { State::Refused(why.words) } else { State::Failed(why.words) }
            }
        };
        *core.state.borrow_mut() = state;
        core.tries.set(core.tries.get().wrapping_add(1));
        core.tried.set(core.now.get());
    }

    fn tend(&mut self) {
        if self.tends.is_none() {
            self.tends = ops::idle(&self.core).map(|open| {
                let core = self.core.clone();
                Box::pin(async move { ops::retire(&core, open).await }) as Work<()>
            });
        }
        if let Some(work) = &mut self.tends
            && work.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_ready()
        {
            self.tends = None;
        }
    }

    /// Stores what was written and says goodbye. Ask again until it is ready; whoever has no time just drops it.
    pub fn leave(&mut self) -> Answer<()> {
        if !matches!(*self.core.state.borrow(), State::Up(_)) {
            return Poll::Ready(Ok(()));
        }
        self.ask(u32::MAX, |r| *r == Request::Leave, || Request::Leave).map_ok(|_| ())
    }

    /// Calls the server, if nobody has yet.
    pub fn wake(&self) {
        self.core.wanted.set(true);
    }

    /// Whether nothing is being written: a restart should wait for that.
    pub fn is_quiet(&self) -> bool {
        self.core.closing.borrow().is_empty() && !self.core.opens.borrow().iter().any(|o| o.is_dirty()) && !self.jobs.iter().any(|j| !j.request.only_reads())
    }

    /// Whether it can be used, and if it can't be, why. Somebody has to ask again.
    pub fn ready(&mut self, user: u32) -> Answer<()> {
        self.ask(user, |r| *r == Request::Ready, || Request::Ready).map_ok(|_| ())
    }

    /// In the order they are to be shown in: folders first, then by name.
    pub fn list(&mut self, user: u32, path: &str) -> Answer<Vec<Found>> {
        self.ask(user, |r| matches!(r, Request::List(p) if p == path), || Request::List(path.into())).map_ok(|done| if let Done::List(list) = done { list } else { Vec::new() })
    }

    pub fn find(&mut self, user: u32, path: &str) -> Answer<Found> {
        self.ask(user, |r| matches!(r, Request::Find(p) if p == path), || Request::Find(path.into())).map(|done| if let Done::List(mut list) = done? { list.pop().ok_or(Fault::NotFound) } else { Err(Fault::NotFound) })
    }

    /// How many bytes there were at `from`: as many as fit, or up to the end. 0: that is the end.
    pub fn read(&mut self, user: u32, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        let len = buffer.len();
        self.ask(user, |r| matches!(r, Request::Read(p, f, l) if p == path && *f == from && *l == len), || Request::Read(path.into(), from, len)).map_ok(|done| {
            let Done::Data(data) = done else { return 0 };
            buffer[..data.len()].copy_from_slice(&data);
            data.len()
        })
    }

    /// Makes the file if there is none. `from` is 0 (a new file, whatever was there), or the end of the file. When the answer is there the
    /// server has it, but perhaps only in its memory: see `settle`.
    pub fn write(&mut self, user: u32, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::Write(p, f, d, false) if p == path && *f == from && **d == *data), || Request::Write(path.into(), from, data.into(), false)).map_ok(|_| ())
    }

    /// Into a file that is there, whose length stays: a hard disk.
    pub fn patch(&mut self, user: u32, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::Write(p, f, d, true) if p == path && *f == from && **d == *data), || Request::Write(path.into(), from, data.into(), true)).map_ok(|_| ())
    }

    /// Everything that was written in this file or folder is on the server's disk, or why not.
    pub fn settle(&mut self, user: u32, path: &str) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::Settle(p) if p == path), || Request::Settle(path.into())).map_ok(|_| ())
    }

    pub fn make_folder(&mut self, user: u32, path: &str) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::MakeFolder(p) if p == path), || Request::MakeFolder(path.into())).map_ok(|_| ())
    }

    /// A file, or an empty folder.
    pub fn remove(&mut self, user: u32, path: &str) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::Remove(p) if p == path), || Request::Remove(path.into())).map_ok(|_| ())
    }

    /// `over`: a file that is at `to` makes way, in one step of the server. What was written before is stored first.
    pub fn rename(&mut self, user: u32, from: &str, to: &str, over: bool) -> Answer<()> {
        self.ask(user, |r| matches!(r, Request::Rename(a, b, o) if a == from && b == to && *o == over), || Request::Rename(from.into(), to.into(), over)).map_ok(|_| ())
    }

    pub fn room(&mut self, user: u32) -> Answer<Room> {
        self.ask(user, |r| *r == Request::Room, || Request::Room).map_ok(|done| if let Done::Room(room) = done { room } else { Room::default() })
    }

    /// Each user has one question at a time. Whoever asks something else gives up what was before.
    fn ask(&mut self, user: u32, same: impl Fn(&Request) -> bool, make: impl FnOnce() -> Request) -> Answer<Done> {
        let i = self.jobs.iter().position(|j| j.user == user).filter(|i| {
            let stays = same(&self.jobs[*i].request);
            if !stays {
                self.jobs.swap_remove(*i);
            }
            stays
        });
        let i = i.unwrap_or_else(|| {
            let request = make();
            let work = Box::pin(ops::run(self.core.clone(), user, request.clone()));
            self.jobs.push(Job { user, request, work, asked: 0 });
            self.jobs.len() - 1
        });
        let job = &mut self.jobs[i];
        job.asked = self.core.now.get();
        let done = job.work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        if done.is_ready() {
            self.jobs.swap_remove(i);
        }
        done
    }
}
