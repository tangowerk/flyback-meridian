//! What a device has to offer: tables of attributes with numbers ("handles") and types (GATT, Core Specification, volume 3, parts F and G), and in
//! them what the "HID over GATT" profile puts there: a description of the reports as with USB, and the reports.

use crate::{link::ATTRIBUTES, radio::{Error, Radio}};
use alloc::{string::String, vec::Vec};

const ERROR: u8 = 0x01;
const ASK_LENGTH: u8 = 0x02;
const FIND_TYPES: u8 = 0x04;
const FIND_VALUE: u8 = 0x06;
const READ_TYPE: u8 = 0x08;
const READ: u8 = 0x0A;
const READ_ON: u8 = 0x0C;
const WRITE: u8 = 0x12;
const REPORT: u8 = 0x1B;
const WRITE_ONLY: u8 = 0x52;

const SERVICE: u16 = 0x2800;
const CHARACTERISTIC: u16 = 0x2803;
const SWITCH: u16 = 0x2902;
const REFERENCE: u16 = 0x2908;
const NAME: u16 = 0x2A00;
const INPUT: u16 = 0x1812;
const DESCRIPTION: u16 = 0x2A4B;
const REPORTS: u16 = 0x2A4D;
const PRODUCT: u16 = 0x2A50;
const BATTERY: u16 = 0x180F;
const LEVEL: u16 = 0x2A19;

/// Bytes in a message: what fits into one packet of the radio.
const LENGTH: u16 = 247;
/// A description of reports: an Xbox controller's has about 300 bytes.
pub(crate) const MOST: usize = 2048;
/// Attributes that are looked at in one device, so that none can keep us busy.
const MOST_ROUNDS: usize = 64;
/// The specification allows 30 s; then the link is dead.
const PATIENCE_US: u64 = 3_000_000;

/// What a report is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Input,
    Output,
    /// One byte: how full its battery is, in percent. That isn't one of its reports.
    Battery,
}

/// How to understand a device, and how to speak to it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    /// Which form a keyboard has, as with USB; 0: it doesn't say.
    pub country: u8,
    /// As with USB.
    pub description: Vec<u8>,
    /// Handle, number of the report, and what for.
    pub reports: Vec<(u16, u8, Use)>,
    /// In percent. More than 100: whatever it means.
    pub battery: Option<u8>,
}

const fn word(a: u8, b: u8) -> u16 {
    u16::from_le_bytes([a, b])
}

impl Radio {
    /// A question and its answer without the first byte, or `None` if the device says no.
    async fn question(&mut self, handle: u16, message: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        self.tell(handle, ATTRIBUTES, message).await;
        loop {
            let Some(mut answer) = self.told(handle, ATTRIBUTES, PATIENCE_US).await else { return Err(Error::Gone) };
            match answer[..] {
                [ERROR, what, ..] if what == message[0] => return Ok(None),
                [kind, ..] if kind == message[0] + 1 => {
                    answer.remove(0);
                    return Ok(Some(answer));
                }
                _ => self.refuse(handle, &answer).await,
            }
        }
    }

    /// Devices may ask us, too; we have nothing.
    pub(crate) async fn refuse(&mut self, handle: u16, question: &[u8]) {
        const NOT_THERE: u8 = 0x0A;
        match *question {
            [ASK_LENGTH, ..] => {
                let [a, b] = LENGTH.to_le_bytes();
                self.tell(handle, ATTRIBUTES, &[ASK_LENGTH + 1, a, b]).await;
            }
            // Questions have even numbers.
            [what, ref rest @ ..] if what < WRITE_ONLY && what & 1 == 0 && what != 0x1E => {
                let (a, b) = (rest.first().copied().unwrap_or(0), rest.get(1).copied().unwrap_or(0));
                self.tell(handle, ATTRIBUTES, &[ERROR, what, a, b, NOT_THERE]).await;
            }
            _ => {}
        }
    }

    /// All attributes of a type in a range: handle and value, which may be cut off.
    async fn all(&mut self, handle: u16, kind: u16, (mut from, to): (u16, u16)) -> Result<Vec<(u16, Vec<u8>)>, Error> {
        let mut found = Vec::new();
        while from <= to && from > 0 && found.len() < MOST_ROUNDS {
            let ([a, b], [c, d], [e, f]) = (from.to_le_bytes(), to.to_le_bytes(), kind.to_le_bytes());
            let Some(answer) = self.question(handle, &[READ_TYPE, a, b, c, d, e, f]).await? else { break };
            let Some((len, rest)) = answer.split_first().filter(|(len, _)| **len > 2) else { break };
            let before = from;
            for one in rest.chunks_exact((*len).into()) {
                let at = word(one[0], one[1]);
                if at < from {
                    return Ok(found);
                }
                found.push((at, one[2..].to_vec()));
                from = at.wrapping_add(1);
            }
            if from == before {
                break;
            }
        }
        Ok(found)
    }

    async fn whole(&mut self, handle: u16, at: u16) -> Result<Vec<u8>, Error> {
        let [a, b] = at.to_le_bytes();
        let mut value = self.question(handle, &[READ, a, b]).await?.unwrap_or_default();
        let piece = value.len();
        // A short piece is the last one.
        while piece >= 22 && value.len().is_multiple_of(piece) && value.len() < MOST {
            let [c, d] = (value.len() as u16).to_le_bytes();
            match self.question(handle, &[READ_ON, a, b, c, d]).await? {
                Some(more) if !more.is_empty() => value.extend(more),
                _ => break,
            }
        }
        value.truncate(MOST);
        Ok(value)
    }

    /// Finds out what an encrypted device is, and has it send its reports.
    pub async fn learn(&mut self, handle: u16) -> Result<Input, Error> {
        let mut input = Input::default();
        let [a, b] = LENGTH.to_le_bytes();
        self.question(handle, &[ASK_LENGTH, a, b]).await?;
        const EVERYTHING: (u16, u16) = (1, 0xFFFF);
        if let Some((_, name)) = self.all(handle, NAME, EVERYTHING).await?.first() {
            input.name = String::from_utf8_lossy(name).chars().filter(|c| !c.is_control()).take(40).collect();
        }
        // First a byte that says whose list the maker's number is from.
        if let Some([_, a, b, c, d, ..]) = self.all(handle, PRODUCT, EVERYTHING).await?.first().map(|p| &p.1[..]) {
            (input.vendor, input.product) = (word(*a, *b), word(*c, *d));
        }

        self.service(handle, INPUT, &mut input).await?;
        // Whoever sends nothing is of no use, however full it is. And who has no answer to this can be used all the same, if it is still there.
        if !input.reports.is_empty()
            && let Err(why) = self.service(handle, BATTERY, &mut input).await
            && !self.is_linked(handle)
        {
            return Err(why);
        }
        Ok(input)
    }

    /// The first one of this kind.
    async fn service(&mut self, handle: u16, kind: u16, input: &mut Input) -> Result<(), Error> {
        let ([a, b], [c, d]) = (SERVICE.to_le_bytes(), kind.to_le_bytes());
        let answer = self.question(handle, &[FIND_VALUE, 1, 0, 0xFF, 0xFF, a, b, c, d]).await?;
        let Some([a, b, c, d]) = answer.as_deref().and_then(|a| a.first_chunk()) else { return Ok(()) };
        let (first, last) = (word(*a, *b), word(*c, *d));
        let parts = self.all(handle, CHARACTERISTIC, (first, last)).await?;
        for (i, (_, part)) in parts.iter().enumerate() {
            // What can be done with it, where its value is, and its type.
            let [can, a, b, c, d] = part[..] else { continue };
            let (value, kind) = (word(a, b), word(c, d));
            // Its own attributes end where the next begins.
            let end = parts.get(i + 1).map_or(last, |next| next.0.saturating_sub(1));
            match kind {
                DESCRIPTION => input.description = self.whole(handle, value).await?,
                REPORTS if value < end => self.report(handle, can, value, end, input).await?,
                LEVEL => {
                    input.battery = self.whole(handle, value).await?.first().copied();
                    if value < end {
                        self.report(handle, can, value, end, input).await?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    async fn report(&mut self, handle: u16, can: u8, value: u16, end: u16, input: &mut Input) -> Result<(), Error> {
        const SENDS: u8 = 0x10;
        let is_level = input.battery.is_some();
        let (mut switch, mut number, mut kind) = (None, 0, 0);
        let mut from = value + 1;
        while from <= end {
            let ([a, b], [c, d]) = (from.to_le_bytes(), end.to_le_bytes());
            let Some(answer) = self.question(handle, &[FIND_TYPES, a, b, c, d]).await? else { break };
            // Types of two bytes; others are of no use here.
            let Some((1, list)) = answer.split_first() else { break };
            let before = from;
            for one in list.as_chunks().0 {
                let [a, b, c, d] = *one;
                let at = word(a, b);
                if !(from..=end).contains(&at) {
                    break;
                }
                match word(c, d) {
                    SWITCH => switch = Some(at),
                    REFERENCE => {
                        if let [n, k, ..] = self.whole(handle, at).await?[..] {
                            (number, kind) = (n, k);
                        }
                    }
                    _ => {}
                }
                from = at + 1;
            }
            if from == before || end == 0xFFFF && from == 0 {
                break;
            }
        }
        match (kind, switch) {
            (_, Some(switch)) if is_level && can & SENDS != 0 => {
                let [a, b] = switch.to_le_bytes();
                self.question(handle, &[WRITE, a, b, 1, 0]).await?;
                input.reports.push((value, 0, Use::Battery));
            }
            _ if is_level => {}
            (1, Some(switch)) if can & SENDS != 0 => {
                // Some only begin once somebody has read it.
                self.whole(handle, value).await?;
                let [a, b] = switch.to_le_bytes();
                self.question(handle, &[WRITE, a, b, 1, 0]).await?;
                input.reports.push((value, number, Use::Input));
            }
            (2, _) => input.reports.push((value, number, Use::Output)),
            _ => {}
        }
        Ok(())
    }

    /// A report for the device, without the byte for its number: rumble, lights.
    pub async fn write(&mut self, handle: u16, at: u16, report: &[u8]) {
        let mut message = Vec::from([WRITE_ONLY]);
        message.extend(at.to_le_bytes());
        message.extend_from_slice(report);
        self.tell(handle, ATTRIBUTES, &message).await;
    }
}

/// Handle and report, if that is one.
pub(crate) fn report(message: &[u8]) -> Option<(u16, &[u8])> {
    match message {
        [REPORT, a, b, report @ ..] => Some((word(*a, *b), report)),
        _ => None,
    }
}
