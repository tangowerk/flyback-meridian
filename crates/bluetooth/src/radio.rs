//! Commands to the chip and what comes back.

use crate::{desk::Desk, link::Link, packet::{Packet, Packets}};
use alloc::{boxed::Box, collections::VecDeque, rc::Rc, vec::Vec};
use core::{cell::RefCell, fmt, future::poll_fn, task::Poll};

const COMMAND: u8 = 1;
const COMPLETE: u8 = 0x0E;
const STATUS: u8 = 0x0F;
const HARDWARE_ERROR: u8 = 0x10;
/// How long the chip may take for an answer. It needs a few ms.
const PATIENCE_US: u64 = 1_000_000;
/// Taken from the wire in one turn.
const PIECE: usize = 256;
/// Events that nobody has asked for yet; the oldest go first.
const NEWS: usize = 32;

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

/// Not made for a kind of wire: its code would be in the kernel's own crate then, which is compiled for speed.
pub struct Radio {
    pub wire: Box<dyn Wire>,
    packets: Packets,
    news: VecDeque<Packet>,
    pub(crate) links: Vec<Link>,
    pub(crate) desk: Rc<RefCell<Desk>>,
}

impl Radio {
    pub fn new(wire: impl Wire + 'static) -> Self {
        Self { wire: Box::new(wire), packets: Packets::default(), news: VecDeque::new(), links: Vec::new(), desk: Rc::default() }
    }

    /// Bytes from the wire that belonged to nothing.
    pub fn strange(&self) -> u32 {
        self.packets.strange
    }

    pub(crate) fn hear(&mut self) -> Option<Packet> {
        (0..PIECE).map_while(|_| self.wire.receive()).find_map(|byte| self.packets.take(byte)).and_then(|p| self.sort(p))
    }

    /// Asks once per turn until there is an answer; `None` after `us`.
    pub(crate) async fn wait<T>(&mut self, us: u64, mut answer: impl FnMut(&mut Self) -> Option<T>) -> Option<T> {
        let end = self.wire.now() + us;
        poll_fn(|_| match answer(self) {
            None if self.wire.now() < end => Poll::Pending,
            answer => Poll::Ready(answer),
        })
        .await
    }

    pub async fn pause(&mut self, us: u64) {
        self.wait::<()>(us, |_| None).await;
    }

    /// Until the next turn of the main loop.
    pub(crate) async fn turn(&mut self) {
        let mut done = false;
        poll_fn(|_| if core::mem::replace(&mut done, true) { Poll::Ready(()) } else { Poll::Pending }).await;
    }

    /// Waits for an event that `answer` knows; the others stay for later.
    pub(crate) async fn event<T>(&mut self, us: u64, answer: impl Fn(u8, &[u8]) -> Option<T>) -> Option<T> {
        self.wait(us, |r| {
            if let Some(packet) = r.hear() {
                r.keep(packet);
            }
            let (at, found) = r.news.iter().enumerate().find_map(|(i, p)| match p {
                Packet::Event { code, data } => Some((i, answer(*code, data)?)),
                Packet::Data { .. } => None,
            })?;
            r.news.remove(at);
            Some(found)
        })
        .await
    }

    pub(crate) async fn send(&mut self, packet: &[u8]) {
        let mut sent = 0;
        self.wait(PATIENCE_US, |r| {
            sent += r.wire.send(&packet[sent..]);
            if let Some(packet) = r.hear() {
                r.keep(packet);
            }
            (sent == packet.len()).then_some(())
        })
        .await;
    }

    /// Forgets what is on its way.
    pub fn clear(&mut self) {
        while self.wire.receive().is_some() {}
        self.packets.clear();
        self.news.clear();
        self.links.clear();
    }

    /// The next packet that isn't an answer, for so long.
    pub async fn next(&mut self, us: u64) -> Option<Packet> {
        self.wait(us, |r| r.news.pop_front().or_else(|| r.hear())).await
    }

    /// Changes the speed at our end, once everything has left.
    pub async fn set_speed(&mut self, speed: u32) {
        self.wait(PATIENCE_US, |r| r.wire.is_sent().then_some(())).await;
        self.wire.set_speed(speed);
    }

    /// Sends a command and waits for its answer, which comes without the number that says that all is well.
    pub async fn command(&mut self, command: u16, with: &[u8]) -> Result<Vec<u8>, Error> {
        let [low, high] = command.to_le_bytes();
        let mut message = Vec::with_capacity(4 + with.len());
        message.extend([COMMAND, low, high, with.len() as u8]);
        message.extend(with);
        let mut sent = 0;
        let answer = self.wait(PATIENCE_US, |r| {
            sent += r.wire.send(&message[sent..]);
            let packet = r.hear()?;
            let Packet::Event { code, data } = &packet else {
                r.keep(packet);
                return None;
            };
            match (*code, &data[..]) {
                (COMPLETE, [_, a, b, why, rest @ ..]) if [*a, *b] == [low, high] => Some(if *why == 0 { Ok(rest.to_vec()) } else { Err(Error::Refused(command, *why)) }),
                (STATUS, [why, _, a, b, ..]) if [*a, *b] == [low, high] => Some(if *why == 0 { Ok(Vec::new()) } else { Err(Error::Refused(command, *why)) }),
                (HARDWARE_ERROR, [why, ..]) => Some(Err(Error::Broken(*why))),
                // Of a question that was given up.
                (COMPLETE | STATUS, _) => None,
                _ => {
                    r.keep(packet);
                    None
                }
            }
        });
        answer.await.unwrap_or(Err(Error::Silent(command)))
    }

    /// The first `N` bytes of an answer.
    pub async fn ask<const N: usize>(&mut self, command: u16, with: &[u8]) -> Result<[u8; N], Error> {
        self.command(command, with).await?.first_chunk().copied().ok_or(Error::Short(command))
    }

    pub(crate) fn keep(&mut self, packet: Packet) {
        if self.news.len() == NEWS {
            self.news.pop_front();
        }
        self.news.push_back(packet);
    }
}
