//! Commands to the chip and what comes back.

use crate::{classic::Stranger, desk::{Desk, News}, link::Link, packet::{Packet, Packets}};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use core::{cell::RefCell, fmt, future::poll_fn, task::Poll};

const COMMAND: u8 = 1;
const COMPLETE: u8 = 0x0E;
const STATUS: u8 = 0x0F;
const HARDWARE_ERROR: u8 = 0x10;
/// How long the chip may take for an answer. It needs a few ms.
const PATIENCE_US: u64 = 1_000_000;
/// Taken from the wire in one turn.
const PIECE: usize = 256;
/// Events that are kept; the oldest go first.
const NEWS: usize = 32;

/// Lines for the log from one wish to the next: pairing and a first look at a device take about 120.
pub(crate) const LINES: u16 = 250;

/// The serial line to the chip. Nothing in it waits.
pub trait Wire {
    /// Microseconds.
    fn now(&self) -> u64;
    fn receive(&mut self) -> Option<u8>;
    /// How many of the bytes have found room.
    fn send(&mut self, data: &[u8]) -> usize;
    /// Everything given to `send` has left.
    fn is_sent(&self) -> bool;
    /// Bits per second.
    fn set_speed(&mut self, speed: u32);
    fn power(&mut self, on: bool);
    /// Our line that says "you may send" stays off, whatever there is room for.
    fn hold(&mut self, held: bool);
    /// Bytes that arrived wrong, or behind lost ones.
    fn damaged(&self) -> u32 {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No answer to this command.
    Silent(u16),
    /// The chip says no to this command, with this number.
    Refused(u16, u8),
    /// An answer that is too short.
    Short(u16),
    /// The patch file isn't one.
    Patch,
    /// The chip gave up.
    Broken(u8),
    /// With a device that is new.
    Pairing(&'static str),
    /// The device went away.
    Gone,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Silent(command) => write!(f, "the radio doesn't answer ({command:04x})"),
            Self::Refused(command, why) => write!(f, "the radio refuses {command:04x}, error {why:#x}"),
            Self::Short(command) => write!(f, "the radio's answer to {command:04x} is too short"),
            Self::Patch => write!(f, "the radio's firmware file is damaged"),
            Self::Broken(why) => write!(f, "the radio has stopped, error {why:#x}"),
            Self::Pairing(why) => write!(f, "pairing: {why}"),
            Self::Gone => write!(f, "the device is gone"),
        }
    }
}

pub struct Radio {
    pub wire: Box<dyn Wire>,
    packets: Packets,
    /// Events that nobody has asked for yet: codes and contents.
    news: Vec<(u8, Vec<u8>)>,
    pub(crate) links: Vec<Link>,
    /// Packets that the chip has room for: of LE, and of classic links.
    pub(crate) room: [u16; 2],
    /// Who is being paired.
    pub(crate) stranger: Option<Stranger>,
    /// Lines that may still go to the log, which keeps the last 32 KB: a device that comes and goes mustn't push out what matters.
    pub(crate) lines: u16,
    pub(crate) desk: Rc<RefCell<Desk>>,
}

// Whatever waits is compiled once, not for each kind of answer: it counts in the kernel's size.
impl Radio {
    pub fn new(wire: Box<dyn Wire>, desk: Rc<RefCell<Desk>>) -> Self {
        Self { wire, packets: Packets::default(), news: Vec::new(), links: Vec::new(), room: [1; 2], stranger: None, lines: 0, desk }
    }

    /// A line for the log, with the time in ms.
    #[inline(never)]
    pub(crate) fn say(&mut self, what: fmt::Arguments) {
        if self.lines > 0 {
            self.lines -= 1;
            let ms = self.wire.now() / 1000;
            self.desk.borrow_mut().tell(News::Step(alloc::format!("{ms}: {what}")));
        }
    }

    /// Takes what has come. True: something has.
    fn hear(&mut self) -> bool {
        let packet = (0..PIECE).map_while(|_| self.wire.receive()).find_map(|byte| self.packets.take(byte));
        match packet {
            Some(Packet::Event { code, data }) => {
                if self.is_of_use(code, &data) {
                    if self.news.len() == NEWS {
                        self.news.remove(0);
                    }
                    self.news.push((code, data));
                }
                true
            }
            Some(Packet::Data { handle, data }) => {
                self.take(handle, &data);
                true
            }
            None => false,
        }
    }

    /// Asks once per turn until `done` says yes. False: it didn't in so many microseconds.
    pub(crate) async fn wait(&mut self, us: u64, done: &mut dyn FnMut(&mut Self) -> bool) -> bool {
        let end = self.wire.now() + us;
        poll_fn(|_| {
            self.hear();
            if done(self) {
                Poll::Ready(true)
            } else if self.wire.now() < end {
                Poll::Pending
            } else {
                Poll::Ready(false)
            }
        })
        .await
    }

    pub async fn pause(&mut self, us: u64) {
        self.wait(us, &mut |_| false).await;
    }

    /// Until the next turn of the main loop.
    pub(crate) async fn turn(&mut self) {
        let mut turns = 0;
        self.wait(u64::MAX / 2, &mut |_| {
            turns += 1;
            turns == 2
        })
        .await;
    }

    /// Takes the first event out that `is` knows.
    pub(crate) fn event(&mut self, is: &dyn Fn(u8, &[u8]) -> bool) -> Option<Vec<u8>> {
        let at = self.news.iter().position(|(code, data)| is(*code, data))?;
        Some(self.news.remove(at).1)
    }

    /// Waits for it.
    pub(crate) async fn await_event(&mut self, us: u64, is: &dyn Fn(u8, &[u8]) -> bool) -> Option<Vec<u8>> {
        let mut found = None;
        self.wait(us, &mut |r| {
            found = r.event(is);
            found.is_some()
        })
        .await;
        found
    }

    pub(crate) async fn send(&mut self, packet: &[u8]) {
        let mut sent = 0;
        self.wait(PATIENCE_US, &mut |r| {
            sent += r.wire.send(&packet[sent..]);
            sent == packet.len()
        })
        .await;
    }

    /// Forgets what is on its way.
    pub fn clear(&mut self) {
        while self.wire.receive().is_some() {}
        self.packets.clear();
        self.news.clear();
        self.links.clear();
        self.stranger = None;
    }

    /// Changes the speed at our end, once everything has left.
    pub async fn set_speed(&mut self, speed: u32) {
        self.wait(PATIENCE_US, &mut |r| r.wire.is_sent()).await;
        self.wire.set_speed(speed);
    }

    /// Sends a command and waits for its answer, which comes without the number that says that all is well.
    pub async fn command(&mut self, command: u16, with: &[u8]) -> Result<Vec<u8>, Error> {
        let [low, high] = command.to_le_bytes();
        let mut message = Vec::from([COMMAND, low, high, with.len() as u8]);
        message.extend_from_slice(with);
        // Of a question that was given up.
        while self.event(&|code, _| matches!(code, COMPLETE | STATUS)).is_some() {}
        self.send(&message).await;
        let is = |code, data: &[u8]| match (code, data) {
            (COMPLETE, [_, a, b, ..]) | (STATUS, [_, _, a, b, ..]) => (*a, *b) == (low, high),
            (code, _) => code == HARDWARE_ERROR,
        };
        let answer = self.await_event(PATIENCE_US, &is).await;
        // Without the rest of it: answers may be anything.
        self.say(format_args!("command {command:04x}: {:02x?}", answer.as_deref().map(|a| &a[..a.len().min(4)])));
        let mut answer = answer.ok_or(Error::Silent(command))?;
        // The status alone comes as status, room, command; an answer as room, command, status, answer.
        let why = match answer[..] {
            [_, a, b, why, ..] if (a, b) == (low, high) => {
                answer.drain(..4);
                why
            }
            [why, _, a, b, ..] if (a, b) == (low, high) => {
                answer.clear();
                why
            }
            _ => return Err(Error::Broken(answer.first().copied().unwrap_or(0))),
        };
        if why == 0 { Ok(answer) } else { Err(Error::Refused(command, why)) }
    }

    /// Several commands whose answers say nothing.
    pub(crate) async fn commands(&mut self, all: &[(u16, &[u8])]) -> Result<(), Error> {
        for (command, with) in all {
            self.command(*command, with).await?;
        }
        Ok(())
    }
}
