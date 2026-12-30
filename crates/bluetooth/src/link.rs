//! A connection to an LE device: what is sent is cut into packets, what comes is put together (L2CAP), and questions about another rhythm are
//! answered. Numbers: Core Specification, volume 3, part A.

use crate::{attributes::{self, Use}, desk::News, radio::{Error, Radio}};
use alloc::vec::Vec;
use core::fmt;

pub const ATTRIBUTES: u16 = 4;
const SIGNALS: u16 = 5;
pub const PAIRING: u16 = 6;

const LE_CONNECT: u16 = 0x200D;
const LE_CANCEL: u16 = 0x200E;
const LE_UPDATE: u16 = 0x2013;
const DISCONNECT: u16 = 0x0406;

const DISCONNECTED: u8 = 0x05;
const SENT: u8 = 0x13;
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
    pub came: Vec<(u16, Vec<u8>)>,
    /// Packets that the chip has still to send.
    on_way: u16,
    pub is_gone: bool,
    /// Once it is in use: who it is by the name we know it by, and its reports.
    pub peer: Option<Peer>,
    pub reports: Vec<(u16, u8, Use)>,
    /// How many of its reports the log has.
    shown: u8,
}

/// Channel and message for the log. Of pairing only what is agreed on: the rest are keys, and what they are made of.
struct Shown<'a>(u16, &'a [u8]);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const MOST: usize = 20;
        let Self(channel, message) = *self;
        let is_open = channel != PAIRING || matches!(message.first(), Some(1 | 2 | 5 | 0x0B));
        let most = if is_open { MOST } else { 1 };
        write!(f, "{channel}, {} bytes: {:02x?}", message.len(), &message[..message.len().min(most)])
    }
}

impl Link {
    pub fn new(handle: u16) -> Self {
        Self { handle, bytes: Vec::new(), came: Vec::new(), on_way: 0, is_gone: false, peer: None, reports: Vec::new(), shown: 0 }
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
                self.came.push(message);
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
        let connected = |code: u8, data: &[u8]| code == LE_EVENT && data.len() > 3 && data[0] == LE_CONNECTED;
        let mut event = self.await_event(patience_us, &connected).await;
        if event.is_none() {
            // It may just have succeeded; either way there is one more event.
            self.or_refused(LE_CANCEL, &[]).await?;
            event = self.await_event(PATIENCE_US, &connected).await;
        }
        let event = event.ok_or(Error::Silent(LE_CANCEL))?;
        let handle = u16::from_le_bytes([event[2], event[3]]);
        if event[1] != 0 {
            return Ok(None);
        }
        self.links.push(Link::new(handle));
        Ok(Some(handle))
    }

    /// A command that may come too late.
    async fn or_refused(&mut self, command: u16, with: &[u8]) -> Result<(), Error> {
        match self.command(command, with).await {
            Ok(_) | Err(Error::Refused(..)) => Ok(()),
            Err(why) => Err(why),
        }
    }

    pub async fn disconnect(&mut self, handle: u16) -> Result<(), Error> {
        let [low, high] = handle.to_le_bytes();
        self.or_refused(DISCONNECT, &[low, high, BY_US]).await?;
        self.links.retain(|l| l.handle != handle);
        Ok(())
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
        self.wait(PATIENCE_US, &mut |r| r.links.iter().map(|l| l.on_way).sum::<u16>() < r.room).await;
        self.say(format_args!("to it: {}", Shown(channel, message)));
        if let Some(link) = self.links.iter_mut().find(|l| l.handle == handle && !l.is_gone) {
            link.on_way += 1;
            self.send(&packet).await;
        }
    }

    /// A message that has come on a channel, of any link.
    pub(crate) fn pick(&mut self, handle: Option<u16>, channel: u16) -> Option<(u16, Vec<u8>)> {
        self.links.iter_mut().filter(|l| handle.is_none_or(|h| h == l.handle)).find_map(|l| {
            let at = l.came.iter().position(|m| m.0 == channel)?;
            Some((l.handle, l.came.remove(at).1))
        })
    }

    /// The next message on a channel. `None`: nothing came for so long, or the device is gone.
    pub async fn told(&mut self, handle: u16, channel: u16, us: u64) -> Option<Vec<u8>> {
        let mut found = None;
        self.wait(us, &mut |r| {
            found = r.pick(Some(handle), channel);
            found.is_some() || !r.is_linked(handle)
        })
        .await;
        found.map(|f| f.1)
    }

    /// Takes a packet of a link. `head`: its handle, with flags.
    pub(crate) fn take(&mut self, head: u16, data: &[u8]) {
        let Some(link) = self.links.iter_mut().find(|l| l.handle == head & 0xFFF) else { return };
        let before = link.came.len();
        link.take(head, data);
        if link.came.len() > before
            && let Some((channel, message)) = link.came.last()
        {
            let (channel, message) = (*channel, message.clone());
            // Of reports only the first ones.
            let is_report = channel == ATTRIBUTES && attributes::report(&message).is_some();
            if !is_report || link.shown < 5 {
                link.shown += is_report as u8;
                self.say(format_args!("from it: {}", Shown(channel, &message)));
            }
        }
        let Some(link) = self.links.iter_mut().find(|l| l.handle == head & 0xFFF) else { return };
        // Reports go on at once, whatever else the radio is at.
        if let Some((ATTRIBUTES, message)) = link.came.last()
            && let Some((at, data)) = attributes::report(message)
        {
            if let Some((_, number, _)) = link.reports.iter().find(|r| r.0 == at) {
                self.desk.borrow_mut().tell(News::Report { link: link.handle, number: *number, data: data.to_vec() });
            }
            link.came.pop();
        }
    }

    /// Whether somebody may wait for this event. What only is about links is done here.
    pub(crate) fn is_of_use(&mut self, code: u8, data: &[u8]) -> bool {
        match (code, data) {
            // Behind the first bytes comes its address, then the rhythm.
            (LE_EVENT, [LE_CONNECTED, why, ..]) => self.say(format_args!("connected: {why:#x}, rhythm {:02x?}", data.get(12..18))),
            (LE_EVENT, [3, why, ..]) => self.say(format_args!("rhythm: {why:#x}, {:02x?}", data.get(4..10))),
            (DISCONNECTED | 0x08 | 0x30, _) => self.say(format_args!("event {code:02x}: {data:02x?}")),
            _ => {}
        }
        match (code, data) {
            (DISCONNECTED, [0, a, b, ..]) => {
                self.links.iter_mut().filter(|l| l.handle == u16::from_le_bytes([*a, *b])).for_each(|l| (l.is_gone, l.on_way) = (true, 0));
                false
            }
            // The chips tell of one link at a time.
            (SENT, [1, a, b, c, d]) => {
                let count = u16::from_le_bytes([*c, *d]);
                self.links.iter_mut().filter(|l| l.handle == u16::from_le_bytes([*a, *b])).for_each(|l| l.on_way = l.on_way.saturating_sub(count));
                false
            }
            (DISCONNECTED | SENT, _) => false,
            (LE_EVENT, _) => matches!(data.first(), Some(1 | 2)),
            _ => true,
        }
    }

    /// Devices ask for the rhythm that suits them. They know best: one with a small battery sleeps in between.
    pub async fn answer_signals(&mut self) -> Result<(), Error> {
        let Some((handle, message)) = self.pick(None, SIGNALS) else { return Ok(()) };
        let [0x12, id, 8, 0, ref how @ ..] = message[..] else { return Ok(()) };
        let Some(&[a, b, c, d, e, f, g, h]) = how.first_chunk() else { return Ok(()) };
        let [min, max, skips, gone] = [[a, b], [c, d], [e, f], [g, h]].map(u16::from_le_bytes);
        // The limits of the specification.
        let good = 6 <= min && min <= max && max <= 3200 && skips < 500 && (10..=3200).contains(&gone) && u32::from(gone) * 4 > (u32::from(skips) + 1) * u32::from(max);
        self.tell(handle, SIGNALS, &[0x13, id, 2, 0, !good as u8, 0]).await;
        if good {
            let [low, high] = handle.to_le_bytes();
            self.or_refused(LE_UPDATE, &[low, high, a, b, c, d, e, f, g, h, 0, 0, 0, 0]).await?;
        }
        Ok(())
    }
}
