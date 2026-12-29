//! Numbers and names in packets. Nothing that comes from the network is believed: every place in a packet is looked up with a limit.

use alloc::{string::String, vec::Vec};

/// Goes through a part of a packet.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
}

/// From byte `at` on.
pub fn at(all: &[u8], at: usize) -> Option<Reader<'_>> {
    all.get(at..).map(Reader)
}

/// A part whose place the packet itself names.
pub fn part(all: &[u8], from: usize, len: usize) -> Option<&[u8]> {
    all.get(from..from.checked_add(len)?)
}

/// Collects a packet.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn u8(self, n: u8) -> Self {
        self.bytes(&[n])
    }

    pub fn u16(self, n: u16) -> Self {
        self.bytes(&n.to_le_bytes())
    }

    pub fn u32(self, n: u32) -> Self {
        self.bytes(&n.to_le_bytes())
    }

    pub fn u64(self, n: u64) -> Self {
        self.bytes(&n.to_le_bytes())
    }

    pub fn zeros(mut self, n: usize) -> Self {
        self.0.resize(self.0.len() + n, 0);
        self
    }

    /// Zeros up to a multiple of 8.
    pub fn even(self) -> Self {
        let n = self.0.len().next_multiple_of(8) - self.0.len();
        self.zeros(n)
    }
}

pub fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

pub fn text(bytes: &[u8]) -> String {
    char::decode_utf16(bytes.as_chunks().0.iter().map(|two| u16::from_le_bytes(*two))).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}
