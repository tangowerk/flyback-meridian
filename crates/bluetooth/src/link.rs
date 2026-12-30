//! A connection to an LE device: what is sent is cut into packets, what comes is put together (L2CAP), and questions about another rhythm are
//! answered. Numbers: Core Specification, volume 3, part A.

use crate::{attributes::{self, Use}, desk::News, packet::Packet, radio::{Error, Radio}};
use alloc::{collections::VecDeque, vec::Vec};

pub const ATTRIBUTES: u16 = 4;
const SIGNALS: u16 = 5;
pub const PAIRING: u16 = 6;

const LE_CONNECT: u16 = 0x200D;
const LE_CANCEL: u16 = 0x200E;
const LE_UPDATE: u16 = 0x2013;
const DISCONNECT: u16 = 0x0406;

const DISCONNECTED: u8 = 0x05;
const LE_EVENT: u8 = 0x3E;
const LE_CONNECTED: u8 = 1;
/// "The user has ended it."
const BY_US: u8 = 0x13;

/// 1.25 ms each. An Xbox controller has something new every 10 ms (xpadneo); BlueZ' slower rhythm loses what happens in between.
const FASTEST: u16 = 7;
const SLOWEST: u16 = 9;
/// 10 ms each: without any sign of life for so long the device is gone.
const GONE: u16 = 200;
/// The most that one message may have; ours are short.
const MOST: usize = 1024;
/// Messages that nobody has fetched.
const WAITING: usize = 16;
const PATIENCE_US: u64 = 1_000_000;

/// An address as the wire has it, lowest byte first, and whether it is a random one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub random: bool,
    pub address: [u8; 6],
}

pub struct Link {
    pub handle: u16,
    /// Of the message that comes.
    bytes: Vec<u8>,
    /// Channel and message.
    pub came: VecDeque<(u16, Vec<u8>)>,
    pub is_gone: bool,
    /// Once it is in use: who it is by the name we know it by, and its reports.
    pub peer: Option<Peer>,
    pub reports: Vec<(u16, u8, Use)>,
}

impl Link {
    pub fn new(handle: u16) -> Self {
        Self { handle, bytes: Vec::new(), came: VecDeque::new(), is_gone: false, peer: None, reports: Vec::new() }
    }

    /// `head`: the handle with its flags.
    pub fn take(&mut self, head: u16, data: &[u8]) {
        const MORE: u16 = 1;
        if head >> 12 & 3 != MORE {
            self.bytes.clear();
        } else if self.bytes.is_empty() {
            return;
        }
        self.bytes.extend_from_slice(data);
        let Some(([a, b, c, d], rest)) = self.bytes.split_first_chunk() else { return };
        let len = usize::from(u16::from_le_bytes([*a, *b]));
        if len > MOST {
            self.bytes.clear();
        } else if rest.len() >= len {
            let message = (u16::from_le_bytes([*c, *d]), rest[..len].to_vec());
            self.bytes.clear();
            if self.came.len() < WAITING && (ATTRIBUTES..=PAIRING).contains(&message.0) {
                self.came.push_back(message);
            }
        }
    }
}

impl Radio {
    /// Connects to a device that has just called.
    pub async fn connect(&mut self, peer: Peer, patience_us: u64) -> Result<Option<u16>, Error> {
        let [a, b, c, d, e, f] = peer.address;
        let (min, max, gone) = (FASTEST.to_le_bytes(), SLOWEST.to_le_bytes(), GONE.to_le_bytes());
        self.command(LE_CONNECT, &[0x60, 0, 0x60, 0, 0, peer.random.into(), a, b, c, d, e, f, 0, min[0], min[1], max[0], max[1], 0, 0, gone[0], gone[1], 0, 0, 0, 0]).await?;
        let end = self.wire.now() + patience_us;
        let mut cancelled = false;
        loop {
            let left = if cancelled { PATIENCE_US } else { end.saturating_sub(self.wire.now()) };
            match self.event(left, |code, data| match (code, data) {
                (LE_EVENT, [LE_CONNECTED, why, low, high, ..]) => Some((*why, u16::from_le_bytes([*low, *high]))),
                _ => None,
            }).await {
                Some((0, handle)) => {
                    self.links.push(Link::new(handle));
                    return Ok(Some(handle));
                }
                Some(_) => return Ok(None),
                None if cancelled => return Err(Error::Silent(LE_CANCEL)),
                None => {
                    // It may just have succeeded; either way there is one more event.
                    match self.command(LE_CANCEL, &[]).await {
                        Ok(_) | Err(Error::Refused(..)) => {}
                        Err(why) => return Err(why),
                    }
                    cancelled = true;
                }
            }
        }
    }

    pub async fn disconnect(&mut self, handle: u16) -> Result<(), Error> {
        let [low, high] = handle.to_le_bytes();
        match self.command(DISCONNECT, &[low, high, BY_US]).await {
            Err(Error::Refused(..)) | Ok(_) => {
                self.links.retain(|l| l.handle != handle);
                Ok(())
            }
            Err(why) => Err(why),
        }
    }

    pub fn is_linked(&self, handle: u16) -> bool {
        self.links.iter().any(|l| l.handle == handle && !l.is_gone)
    }

    /// Sends a message; all of ours fit into one packet.
    pub async fn tell(&mut self, handle: u16, channel: u16, message: &[u8]) {
        let [low, high] = handle.to_le_bytes();
        let ([c, d], [e, f]) = ((message.len() as u16).to_le_bytes(), channel.to_le_bytes());
        let [a, b] = (message.len() as u16 + 4).to_le_bytes();
        let mut packet = Vec::from([2, low, high, a, b, c, d, e, f]);
        packet.extend_from_slice(message);
        self.send(&packet).await;
    }

    /// The next message on one of two channels. `None`: nothing came for so long, or the device is gone.
    pub async fn told(&mut self, handle: u16, channel: u16, us: u64) -> Option<Vec<u8>> {
        self.wait(us, |r| {
            if let Some(packet) = r.hear() {
                r.keep(packet);
            }
            let Some(link) = r.links.iter_mut().find(|l| l.handle == handle && !l.is_gone) else { return Some(None) };
            let at = link.came.iter().position(|m| m.0 == channel)?;
            link.came.remove(at).map(|m| Some(m.1))
        })
        .await
        .flatten()
    }

    /// Takes what belongs to a link. The rest is for whoever waits for events.
    pub(crate) fn sort(&mut self, packet: Packet) -> Option<Packet> {
        match &packet {
            Packet::Data { handle, data } => {
                if let Some(link) = self.links.iter_mut().find(|l| l.handle == handle & 0xFFF) {
                    link.take(*handle, data);
                    // Reports go on at once, whatever else the radio is at.
                    if let Some((ATTRIBUTES, message)) = link.came.back()
                        && let Some((at, data)) = attributes::report(message)
                    {
                        if let Some((_, number, _)) = link.reports.iter().find(|r| r.0 == at) {
                            self.desk.borrow_mut().tell(News::Report { link: link.handle, number: *number, data: data.to_vec() });
                        }
                        link.came.pop_back();
                    }
                }
                None
            }
            Packet::Event { code: DISCONNECTED, data } => {
                if let [0, low, high, ..] = data[..]
                    && let Some(link) = self.links.iter_mut().find(|l| l.handle == u16::from_le_bytes([low, high]) & 0xFFF)
                {
                    link.is_gone = true;
                }
                None
            }
            Packet::Event { .. } => Some(packet),
        }
    }

    /// Devices ask for the rhythm that suits them. They know best: one with a small battery sleeps in between.
    pub async fn answer_signals(&mut self) -> Result<(), Error> {
        let asked = self.links.iter_mut().find_map(|l| {
            let at = l.came.iter().position(|m| m.0 == SIGNALS)?;
            Some((l.handle, l.came.remove(at)?.1))
        });
        let Some((handle, message)) = asked else { return Ok(()) };
        let [0x12, id, 8, 0, ref how @ ..] = message[..] else { return Ok(()) };
        let Some(&[a, b, c, d, e, f, g, h]) = how.first_chunk() else { return Ok(()) };
        let [min, max, skips, gone] = [[a, b], [c, d], [e, f], [g, h]].map(u16::from_le_bytes);
        // The limits of the specification.
        let good = 6 <= min && min <= max && max <= 3200 && skips < 500 && (10..=3200).contains(&gone) && u32::from(gone) * 4 > (u32::from(skips) + 1) * u32::from(max);
        self.tell(handle, SIGNALS, &[0x13, id, 2, 0, !good as u8, 0]).await;
        if good {
            let [low, high] = handle.to_le_bytes();
            match self.command(LE_UPDATE, &[low, high, a, b, c, d, e, f, g, h, 0, 0, 0, 0]).await {
                Ok(_) | Err(Error::Refused(..)) => {}
                Err(why) => return Err(why),
            }
        }
        Ok(())
    }
}
