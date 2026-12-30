//! A connection to an LE device: what is sent is cut into packets, what comes is put together (L2CAP), and questions about another rhythm are
//! answered. Numbers: Core Specification, volume 3, part A.

use crate::{attributes::{self, Use}, channels::{self, Channels}, desk::{News, first}, radio::{Error, Radio}};
use alloc::{collections::VecDeque, vec::Vec};
use core::fmt;

pub const ATTRIBUTES: u16 = 4;
const SIGNALS: u16 = 5;
pub const PAIRING: u16 = 6;

const LE_CONNECT: u16 = 0x200D;
const LE_CANCEL: u16 = 0x200E;
const LE_UPDATE: u16 = 0x2013;
pub(crate) const DISCONNECT: u16 = 0x0406;

const DISCONNECTED: u8 = 0x05;
const SENT: u8 = 0x13;
const LE_EVENT: u8 = 0x3E;
const LE_CONNECTED: u8 = 1;
/// "The user has ended it."
pub(crate) const BY_US: u8 = 0x13;

/// 1.25 ms each. An Xbox controller has something new every 10 ms (xpadneo); BlueZ' slower rhythm loses what happens in between.
const FASTEST: u16 = 7;
const SLOWEST: u16 = 9;
/// 10 ms each: without any sign of life for so long the device is gone.
const GONE: u16 = 200;
/// The most that one message may have; ours are short.
const MOST: usize = 1024;
/// Messages that nobody has fetched.
const WAITING: usize = 16;
/// Reports of a device that is known and types already, before we have learnt how to read them.
const EARLY: usize = 32;
/// Answers on their way to a classic device; nobody who means well needs more than a few.
const OUT: usize = 32;
const PATIENCE_US: u64 = 1_000_000;

/// An address as the wire has it, lowest byte first, and whether it is a random one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub random: bool,
    pub classic: bool,
    pub address: [u8; 6],
}

impl Peer {
    pub fn classic(address: [u8; 6]) -> Self {
        Self { random: false, classic: true, address }
    }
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
    /// Its reports from before it was in use: channel or handle, number, and what it said.
    pub(crate) early: Vec<(u16, Vec<u8>)>,
    /// The chip says that everything is encrypted now.
    pub is_encrypted: bool,
    /// And we have found that good enough.
    pub is_private: bool,
    /// Of a classic device.
    pub classic: Option<Channels>,
    /// For its channel of signals.
    pub out: VecDeque<Vec<u8>>,
    /// How many of its reports the log has.
    shown: u8,
}

/// Channel, message, and whether the device is a classic one, for the log. Of pairing only what is agreed on: the rest are keys, and what they are made of. Of
/// reports and values not what is in them: they may be a password, or a name.
struct Shown<'a>(u16, &'a [u8], bool);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const MOST: usize = 20;
        let Self(channel, message, classic) = *self;
        let most = match (channel, message.first()) {
            (channels::SIGNALS, _) if classic => MOST,
            (PAIRING, Some(1 | 2 | 5 | 0x0B)) => MOST,
            (PAIRING, _) => 1,
            _ if classic => 1,
            (ATTRIBUTES, Some(9 | 0xB | 0xD | 0x1B)) => 3,
            _ => MOST,
        };
        write!(f, "{channel}, {} bytes: {:02x?}", message.len(), &message[..message.len().min(most)])
    }
}

impl Link {
    pub fn new(handle: u16) -> Self {
        Self { handle, bytes: Vec::new(), came: Vec::new(), on_way: 0, is_gone: false, peer: None, reports: Vec::new(), early: Vec::new(), is_encrypted: false, is_private: false, classic: None, out: VecDeque::new(), shown: 0 }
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
            let is_ours = match &self.classic {
                Some(c) => message.0 == channels::SIGNALS || c.what(message.0).is_some(),
                None => (ATTRIBUTES..=PAIRING).contains(&message.0),
            };
            if self.came.len() < WAITING && is_ours {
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
    pub(crate) async fn or_refused(&mut self, command: u16, with: &[u8]) -> Result<(), Error> {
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
        let classic = self.links.iter().any(|l| l.handle == handle && l.classic.is_some());
        // The chip has room for both kinds, apart from each other.
        self.wait(PATIENCE_US, &mut |r| r.links.iter().filter(|l| l.classic.is_some() == classic).map(|l| l.on_way).sum::<u16>() < r.room[classic as usize]).await;
        self.say(format_args!("to it: {}", Shown(channel, message, classic)));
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
        let Some(at) = self.links.iter().position(|l| l.handle == head & 0xFFF) else { return };
        let link = &mut self.links[at];
        let before = link.came.len();
        link.take(head, data);
        if link.came.len() == before {
            return;
        }
        let Some((channel, message)) = link.came.pop() else { return };
        let what = link.classic.as_ref().map(|c| if channel == channels::SIGNALS { 0 } else { c.what(channel).unwrap_or(0) });
        let is_report = what == Some(channels::INTERRUPT) || what.is_none() && channel == ATTRIBUTES && attributes::report(&message).is_some();
        // Of reports only the first ones.
        if !is_report || link.shown < 5 {
            link.shown += is_report as u8;
            self.say(format_args!("from it: {}", Shown(channel, &message, what.is_some())));
        }
        let link = &mut self.links[at];
        match (what, &message[..]) {
            // Reports go on at once, whatever else the radio is at.
            (None, _) if is_report => {
                if let Some((at, data)) = attributes::report(&message) {
                    self.pass_on(at, head, data);
                }
            }
            (Some(channels::INTERRUPT), [0xA1, data @ ..]) => self.pass_on(0, head, data),
            (Some(0), _) => {
                let is_private = link.is_private;
                let out = link.classic.as_mut().map(|c| c.take(&message, is_private));
                link.out.extend(out.into_iter().flatten());
                // Whoever asks and asks, but takes no answers, gets only the first ones.
                link.out.truncate(OUT);
            }
            // It doesn't want to be connected any more.
            (Some(channels::CONTROL), [0x15, ..]) => link.classic = Some(Channels::new()),
            (Some(channels::CONTROL | channels::INTERRUPT), _) => {}
            _ => link.came.push((channel, message)),
        }
    }

    /// `at`: its handle, of a classic device 0, whose reports have their number in front.
    fn pass_on(&mut self, at: u16, head: u16, data: &[u8]) {
        let Some(link) = self.links.iter_mut().find(|l| l.handle == head & 0xFFF && l.is_private) else { return };
        if link.peer.is_none() {
            if link.early.len() < EARLY {
                link.early.push((at, data.to_vec()));
            }
            return;
        }
        let report = if link.classic.is_some() { Some((0, Use::Input)) } else { link.reports.iter().find(|r| r.0 == at).map(|r| (r.1, r.2)) };
        let news = match (report, data) {
            (Some((_, Use::Battery)), &[percent, ..]) => News::Battery { link: link.handle, percent },
            (None | Some((_, Use::Battery)), _) => return,
            (Some((number, _)), _) => News::Report { link: link.handle, number, data: data.to_vec() },
        };
        self.desk.borrow_mut().tell(news);
    }

    /// From now on its reports are of use, and so are those that it has sent already.
    pub(crate) fn begin(&mut self, handle: u16, peer: Peer, reports: Vec<(u16, u8, Use)>) {
        let Some(link) = self.links.iter_mut().find(|l| l.handle == handle) else { return };
        (link.peer, link.reports) = (Some(peer), reports);
        for (at, data) in core::mem::take(&mut link.early) {
            self.pass_on(at, handle, &data);
        }
    }

    pub(crate) async fn send_messages(&mut self) {
        let message = first(&mut self.desk.borrow_mut().messages);
        if let Some((link, at, report)) = message
            && self.is_linked(link)
        {
            self.write(link, at, &report).await;
        }
    }

    /// Whether somebody may wait for this event. What only is about links is done here.
    pub(crate) fn is_of_use(&mut self, code: u8, data: &[u8]) -> bool {
        match (code, data) {
            // Behind the first bytes comes its address, then the rhythm.
            (LE_EVENT, [LE_CONNECTED, why, ..]) => self.say(format_args!("connected: {why:#x}, rhythm {:02x?}", data.get(12..18))),
            (LE_EVENT, [3, why, ..]) => self.say(format_args!("rhythm: {why:#x}, {:02x?}", data.get(4..10))),
            // Its address is in the rest.
            (0x03, [why, ..]) => self.say(format_args!("connected: {why:#x}")),
            // Behind its address.
            (0x32, [_, _, _, _, _, _, has, other_way, wants]) => self.say(format_args!("it says it has {has} (0, 1: a screen, 2: keys, 3: neither), {other_way}, wants {wants}")),
            (DISCONNECTED | 0x06 | 0x08 | 0x30, _) => self.say(format_args!("event {code:02x}: {data:02x?}")),
            _ => {}
        }
        match (code, data) {
            (0x08, [0, a, b, on, ..]) => {
                let Some(link) = self.links.iter_mut().find(|l| l.handle == u16::from_le_bytes([*a, *b])) else { return false };
                link.is_encrypted = *on != 0;
                // Nobody has a reason to end that.
                link.is_private &= link.is_encrypted;
                link.classic.is_none()
            }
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
            (LE_EVENT, _) => matches!(data.first(), Some(1 | 2 | 8 | 9)),
            // What somebody waits for; there are many more, and only so many are kept.
            _ => matches!(code, 0x01..=0x04 | 0x06 | 0x08 | 0x0E..=0x10 | 0x16..=0x18 | 0x22 | 0x2F..=0x34 | 0x3B),
        }
    }

    /// Devices ask for the rhythm that suits them. They know best: one with a small battery sleeps in between.
    pub(crate) async fn answer_signals(&mut self) -> Result<(), Error> {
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
