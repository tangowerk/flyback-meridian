//! TFTP (RFC 1350, 2347 to 2349): files in packets, one after the other, each with its answer.

use crate::text::line as shown;
use alloc::{format, string::String, vec::Vec};

pub const PORT: u16 = 69;
/// Letters of a file in a packet: what every server knows, and what is asked for. It has to fit into one packet of any network.
pub const USUAL: usize = 512;
pub const WANTED: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet<'a> {
    Data(u16, &'a [u8]),
    Got(u16),
    /// What the server agrees to: bytes in a packet, and how large the file is.
    Agreed(usize, Option<u64>),
    Fault(String),
}

/// The question for a file (`puts`: that one is brought) with this name. `size`: how large it is, if that is known.
pub fn question(puts: bool, name: &str, size: u64) -> Option<Vec<u8>> {
    if name.is_empty() || name.len() > 400 || name.contains('\0') {
        return None;
    }
    let mut out = Vec::from([0, if puts { 2 } else { 1 }]);
    out.extend(format!("{name}\0octet\0blksize\0{WANTED}\0tsize\0{size}\0").bytes());
    Some(out)
}

pub fn data(block: u16, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::from([0, 3]);
    out.extend(block.to_be_bytes());
    out.extend(bytes);
    out
}

pub fn got(block: u16) -> Vec<u8> {
    let [a, b] = block.to_be_bytes();
    Vec::from([0, 4, a, b])
}

/// Nothing for what is no packet of a server.
pub fn parse(packet: &[u8]) -> Option<Packet<'_>> {
    let (head, rest) = packet.split_at_checked(2)?;
    let number = || rest.first_chunk().map(|n| u16::from_be_bytes(*n));
    Some(match head {
        [0, 3] => Packet::Data(number()?, &rest[2..]),
        [0, 4] => Packet::Got(number()?),
        [0, 5] => {
            const USUAL: [&str; 8] = ["it doesn't work", "no such file", "that isn't allowed", "its disk is full", "it doesn't understand", "it knows nothing of this", "the file is there already", "no such user"];
            let words = shown(rest.get(2..)?.split(|b| *b == 0).next().unwrap_or_default());
            let usual = USUAL.get(usize::from(number()?)).copied().unwrap_or(USUAL[0]);
            Packet::Fault(if words.trim().is_empty() { usual.into() } else { words })
        }
        [0, 6] => {
            let (mut each, mut size) = (self::USUAL, None);
            let mut words = rest.split(|b| *b == 0);
            while let (Some(name), Some(value)) = (words.next(), words.next()) {
                let value = crate::text::number(value);
                if name.eq_ignore_ascii_case(b"blksize") {
                    // It may take less than was asked for, never more.
                    each = value.and_then(|v| usize::try_from(v).ok()).filter(|v| (8..=WANTED).contains(v))?;
                } else if name.eq_ignore_ascii_case(b"tsize") {
                    size = value;
                }
            }
            Packet::Agreed(each, size)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        assert_eq!(question(false, "a.bin", 0).unwrap(), b"\0\x01a.bin\0octet\0blksize\x001024\0tsize\x000\0");
        assert!(question(true, "a\0b", 0).is_none() && question(true, "", 0).is_none());
        assert_eq!((parse(&data(258, b"xy")), parse(&got(7))), (Some(Packet::Data(258, b"xy")), Some(Packet::Got(7))));
        assert_eq!(parse(b"\0\x06blksize\x00512\0TSIZE\099\0"), Some(Packet::Agreed(512, Some(99))));
        assert_eq!(parse(b"\0\x06"), Some(Packet::Agreed(512, None)));
        assert_eq!((parse(b"\0\x05\0\x01\0"), parse(b"\0\x05\0\0\x1b[31mgone\0")), (Some(Packet::Fault("no such file".into())), Some(Packet::Fault("gone".into()))));
        for bad in [&b""[..], b"\0", b"\0\x03\0", b"\0\x01x", b"\0\x05", b"\0\x06blksize\x0065000\0", b"\0\x06blksize\x000\0", b"HTTP"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
