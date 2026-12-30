//! Commands to the chip and what comes back.

use crate::packet::{Packet, Packets};
use alloc::{collections::VecDeque, vec::Vec};
use core::{fmt, future::poll_fn, task::Poll};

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
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Silent(command) => write!(f, "the radio doesn't answer ({command:04x})"),
            Self::Refused(command, why) => write!(f, "the radio refuses {command:04x}, error {why:#x}"),
            Self::Short(command) => write!(f, "the radio's answer to {command:04x} is too short"),
            Self::Patch => write!(f, "the radio's firmware file is damaged"),
            Self::Broken(why) => write!(f, "the radio has stopped, error {why:#x}"),
        }
    }
}

pub struct Radio<W> {
    pub wire: W,
    packets: Packets,
    news: VecDeque<Packet>,
}

impl<W: Wire> Radio<W> {
    pub fn new(wire: W) -> Self {
        Self { wire, packets: Packets::default(), news: VecDeque::new() }
    }

    /// Bytes from the wire that belonged to nothing.
    pub fn strange(&self) -> u32 {
        self.packets.strange
    }

    fn hear(&mut self) -> Option<Packet> {
        (0..PIECE).map_while(|_| self.wire.receive()).find_map(|byte| self.packets.take(byte))
    }

    /// Asks once per turn until there is an answer; `None` after `us`.
    async fn until<T>(&mut self, us: u64, mut answer: impl FnMut(&mut Self) -> Option<T>) -> Option<T> {
        let end = self.wire.now() + us;
        poll_fn(|_| match answer(self) {
            None if self.wire.now() < end => Poll::Pending,
            answer => Poll::Ready(answer),
        })
        .await
    }

    pub async fn pause(&mut self, us: u64) {
        self.until::<()>(us, |_| None).await;
    }

    /// Forgets what is on its way.
    pub fn clear(&mut self) {
        while self.wire.receive().is_some() {}
        self.packets.clear();
        self.news.clear();
    }

    /// The next packet that isn't an answer, for so long.
    pub async fn next(&mut self, us: u64) -> Option<Packet> {
        self.until(us, |r| r.news.pop_front().or_else(|| r.hear())).await
    }

    /// Changes the speed at our end, once everything has left.
    pub async fn set_speed(&mut self, speed: u32) {
        self.until(PATIENCE_US, |r| r.wire.is_sent().then_some(())).await;
        self.wire.set_speed(speed);
    }

    /// Sends a command and waits for its answer, which comes without the number that says that all is well.
    pub async fn command(&mut self, command: u16, with: &[u8]) -> Result<Vec<u8>, Error> {
        let [low, high] = command.to_le_bytes();
        let mut message = Vec::with_capacity(4 + with.len());
        message.extend([COMMAND, low, high, with.len() as u8]);
        message.extend(with);
        let mut sent = 0;
        let answer = self.until(PATIENCE_US, |r| {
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

    fn keep(&mut self, packet: Packet) {
        if self.news.len() == NEWS {
            self.news.pop_front();
        }
        self.news.push_back(packet);
    }
}
