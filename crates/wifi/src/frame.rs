//! What goes through the chip's queue: a header that says how long it is and how much more may be sent (SDPCM), and in it an answer to a command (CDC), an event, or a
//! frame of the network (BDC). Numbers of events and commands are as brcmfmac names them.

use crate::bus::BLOCK;
use alloc::vec::Vec;

/// Two lengths, and eight bytes more.
pub const HEAD: usize = 12;
/// In front of a frame of the network: the chip wants two bytes before its four.
const BEFORE: usize = 2 + 4;
const COMMAND: usize = 16;
const VERSION: u8 = 2 << 4;
/// No frame is longer: one of the network has 1514 bytes, an answer of ours at most 1500 or so.
pub const LONGEST: usize = 2048;
/// Of the network, with its header.
pub const MOST: usize = 1514;

const CONTROL: u8 = 0;
const EVENT: u8 = 1;
const NETWORK: u8 = 2;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|b| u32::from_le_bytes(*b))
}

fn big(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|b| u32::from_be_bytes(*b))
}

/// The length that stands at the start, if there is a frame: nothing is all zeros.
pub fn length(head: &[u8]) -> Result<Option<usize>, ()> {
    let [a, b, c, d, ..] = *head else { return Err(()) };
    let (len, not) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
    match len {
        0 if not == 0 => Ok(None),
        _ if len != !not || usize::from(len) < HEAD || usize::from(len) > LONGEST => Err(()),
        _ => Ok(Some(len.into())),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum What<'a> {
    /// To the command with this number: 0 is good.
    Answer { id: u16, status: i32, data: &'a [u8] },
    Event(Event<'a>),
    /// A whole frame of the network.
    Network(&'a [u8]),
    /// Only its header is of use.
    Nothing,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Event<'a> {
    pub kind: u32,
    pub flags: u16,
    pub status: u32,
    pub reason: u32,
    pub data: &'a [u8],
}

pub const SET_NAME: u32 = 0;
pub const DEAUTH: u32 = 5;
pub const DEAUTH_BY: u32 = 6;
pub const LEFT: u32 = 11;
pub const LEFT_BY: u32 = 12;
pub const LINK: u32 = 16;
pub const KEYS: u32 = 46;
pub const SCANNED: u32 = 69;

/// What a frame is, and until which number we may send.
pub fn read(frame: &[u8]) -> Option<(u8, What<'_>)> {
    let head = frame.first_chunk::<HEAD>()?;
    let (channel, offset, until) = (head[5] & 15, usize::from(head[7]), head[9]);
    let body = frame.get(offset.max(HEAD)..)?;
    let what = match channel {
        _ if offset < HEAD || body.is_empty() => What::Nothing,
        CONTROL => answer(body).unwrap_or(What::Nothing),
        EVENT => behind(body).and_then(event).map_or(What::Nothing, What::Event),
        NETWORK => behind(body).filter(|f| (14..=MOST).contains(&f.len())).map_or(What::Nothing, What::Network),
        _ => What::Nothing,
    };
    Some((until, what))
}

fn answer(body: &[u8]) -> Option<What<'_>> {
    let len = word(body, 4)? as usize;
    let id = (word(body, 8)? >> 16) as u16;
    let status = word(body, 12)? as i32;
    let data = &body[COMMAND..];
    Some(What::Answer { id, status, data: &data[..data.len().min(len)] })
}

fn behind(body: &[u8]) -> Option<&[u8]> {
    body.get(4 + 4 * usize::from(*body.get(3)?)..)
}

/// In a frame of a kind of its own, with the maker's mark.
fn event(frame: &[u8]) -> Option<Event<'_>> {
    const KIND: [u8; 2] = [0x88, 0x6C];
    const MAKER: [u8; 3] = [0, 0x10, 0x18];
    const BEFORE: usize = 14 + 10;
    const MESSAGE: usize = 48;
    if frame.get(12..14)? != KIND || frame.get(19..22)? != MAKER || frame.get(22..24)? != [0, 1] {
        return None;
    }
    let m = frame.get(BEFORE..)?;
    let len = big(m, 20)? as usize;
    Some(Event { flags: big(m, 0)? as u16, kind: big(m, 4)?, status: big(m, 8)?, reason: big(m, 12)?, data: m.get(MESSAGE..)?.get(..len)? })
}

fn head(out: &mut Vec<u8>, number: u8, channel: u8, offset: usize) {
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out[2..4].copy_from_slice(&(!len).to_le_bytes());
    (out[4], out[5], out[7]) = (number, channel, offset as u8);
    // As the bus wants it. The chip goes by the length in the header.
    out.resize(out.len().next_multiple_of(if out.len() < BLOCK { 4 } else { BLOCK }), 0);
}

/// A command. Its answer has the same `id`, and no more data than this.
pub fn command(number: u8, id: u16, command: u32, sets: bool, data: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![0; HEAD];
    out.extend_from_slice(&command.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(u32::from(id) << 16 | u32::from(sets) << 1).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(data);
    head(&mut out, number, CONTROL, HEAD);
    out
}

/// A frame for the network.
pub fn network(number: u8, frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((HEAD + BEFORE + frame.len()).next_multiple_of(BLOCK));
    out.resize(HEAD + BEFORE, 0);
    out[HEAD + 2] = VERSION;
    out.extend_from_slice(frame);
    head(&mut out, number, NETWORK, HEAD + 2);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn coming(channel: u8, offset: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0; HEAD];
        out.extend_from_slice(body);
        let len = out.len() as u16;
        out[..2].copy_from_slice(&len.to_le_bytes());
        out[2..4].copy_from_slice(&(!len).to_le_bytes());
        (out[5], out[7], out[9]) = (channel, offset, 77);
        out
    }

    #[test]
    fn lengths() {
        assert_eq!(length(&[0; 64]), Ok(None));
        assert_eq!(length(&[20, 0, !20, 0xFF]), Ok(Some(20)));
        for wrong in [&[20, 0, 20, 0][..], &[5, 0, !5, 0xFF], &[1, 9, 0xFE, 0xF6], &[0, 0, 1, 0], &[0xFF, 0xFF, 0, 0], &[1, 2]] {
            assert!(length(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn answers() {
        let body = [&7u32.to_le_bytes()[..], &3u32.to_le_bytes(), &[2, 0, 9, 1], &(-23i32).to_le_bytes(), &[1, 2, 3, 4]].concat();
        let frame = coming(0, 12, &body);
        assert_eq!(read(&frame), Some((77, What::Answer { id: 0x109, status: -23, data: &[1, 2, 3] })));
        // More than there is.
        let mut long = frame.clone();
        long[16..20].fill(0xFF);
        assert_eq!(read(&long), Some((77, What::Answer { id: 0x109, status: -23, data: &[1, 2, 3, 4] })));
        for cut in 0..28 {
            assert!(!matches!(read(&frame[..cut]), Some((_, What::Answer { .. }))), "{cut}");
        }
    }

    #[test]
    fn frames_of_the_network() {
        let inside: Vec<u8> = (0..60).collect();
        let body = [&[0x20, 0, 0, 1, 9, 9, 9, 9][..], &inside].concat();
        assert_eq!(read(&coming(2, 12, &body)), Some((77, What::Network(&inside))));
        assert_eq!(read(&coming(2, 12, &[0x20, 0, 0, 200, 1, 2])), Some((77, What::Nothing)));
        assert_eq!(read(&coming(2, 12, &[0x20, 0, 0])), Some((77, What::Nothing)));
        assert_eq!(read(&coming(2, 3, &body)), Some((77, What::Nothing)));
        assert_eq!(read(&coming(2, 12, &[0x20; 1900])), Some((77, What::Nothing)));
        assert_eq!(read(&coming(2, 250, &body)), None);
        let sent = network(5, &inside);
        assert_eq!((sent.len(), length(&sent)), (128, Ok(Some(78))));
        assert_eq!(sent[18..78], inside);
    }

    #[test]
    fn events() {
        let mut body = vec![0x20, 0, 0, 0];
        body.extend([&[0; 12][..], &[0x88, 0x6C, 0x80, 1, 0, 60, 0, 0, 0x10, 0x18, 0, 1]].concat());
        for part in [&[0u8, 2, 0, 1][..], &69u32.to_be_bytes(), &8u32.to_be_bytes(), &3u32.to_be_bytes(), &[0; 4], &4u32.to_be_bytes(), &[0; 24], &[1, 2, 3, 4, 5]] {
            body.extend_from_slice(part);
        }
        let frame = coming(1, 12, &body);
        let event = Event { kind: 69, flags: 1, status: 8, reason: 3, data: &[1, 2, 3, 4] };
        assert_eq!(read(&frame), Some((77, What::Event(event))));
        for cut in 0..frame.len() - 1 {
            assert!(!matches!(read(&frame[..cut]), Some((_, What::Event(_)))), "{cut}");
        }
    }

    #[test]
    fn commands() {
        let sent = command(3, 0x1234, 263, true, b"mpc\0\0\0\0\0");
        assert_eq!(length(&sent), Ok(Some(36)));
        assert_eq!(sent[..12], [36, 0, !36, 0xFF, 3, 0, 0, 12, 0, 0, 0, 0]);
        assert_eq!(sent[12..28], [7, 1, 0, 0, 8, 0, 0, 0, 2, 0, 0x34, 0x12, 0, 0, 0, 0]);
        assert_eq!(command(3, 1, 2, true, &[0; 100]).len(), 128);
    }
}
