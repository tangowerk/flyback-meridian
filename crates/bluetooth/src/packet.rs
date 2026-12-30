//! Packets on the serial line: a byte that says what it is, a head with the length, and the rest.

use alloc::vec::Vec;

const DATA: u8 = 2;
const EVENT: u8 = 4;
/// The most that we take of data. The chip's packets have up to 1021 bytes.
const MOST: usize = 1024;

#[derive(Clone, PartialEq, Eq)]
pub enum Packet {
    Event { code: u8, data: Vec<u8> },
    /// Of a connection. The upper 4 bits of `handle` say whether it is the beginning of something.
    Data { handle: u16, data: Vec<u8> },
}

/// Puts packets together from single bytes.
#[derive(Default)]
pub struct Packets {
    bytes: Vec<u8>,
    /// Bytes that belong to nothing.
    pub strange: u32,
}

impl Packets {
    pub fn take(&mut self, byte: u8) -> Option<Packet> {
        if self.bytes.is_empty() && byte != DATA && byte != EVENT {
            self.strange += 1;
            return None;
        }
        self.bytes.push(byte);
        let (head, len): (_, usize) = match self.bytes[..] {
            [EVENT, _, len, ..] => (3, len.into()),
            [DATA, _, _, low, high, ..] => (5, u16::from_le_bytes([low, high]).into()),
            _ => return None,
        };
        if len > MOST {
            // The line has lost something: from here on nothing fits.
            self.strange += self.bytes.len() as u32;
            self.bytes.clear();
            return None;
        }
        if self.bytes.len() < head + len {
            return None;
        }
        let data = self.bytes[head..].to_vec();
        let packet = match self.bytes[..] {
            [EVENT, code, ..] => Packet::Event { code, data },
            _ => Packet::Data { handle: u16::from_le_bytes([self.bytes[1], self.bytes[2]]), data },
        };
        self.bytes.clear();
        Some(packet)
    }

    pub fn clear(&mut self) {
        self.bytes.clear();
    }
}
