//! The frame of a state: whose it is, and whether it is whole.
//!
//! Four letters for system and version, sum of the game, sum of the rest, the rest.

use core::cmp::Ordering;

use alloc::vec::Vec;

use crate::{Error, sum};

const HEADER: usize = 20;

/// Begins one; what is in it is to be added.
pub fn begin(magic: &[u8; 4], game: u64) -> Vec<u8> {
    let mut out = Vec::from(magic);
    out.extend(game.to_le_bytes());
    out.extend([0; 8]);
    out
}

/// It is complete.
pub fn finish(mut out: Vec<u8>) -> Vec<u8> {
    let check = sum(&out[HEADER..]);
    out[HEADER - 8..HEADER].copy_from_slice(&check.to_le_bytes());
    out
}

/// What is in it, if it is one of this game and whole.
pub fn open<'a>(state: &'a [u8], magic: &[u8; 4], game: u64) -> Result<&'a [u8], Error> {
    let (header, rest) = state.split_at_checked(HEADER).ok_or(Error::State)?;
    if header[..3] != magic[..3] || header[4..12] != game.to_le_bytes() || header[12..] != sum(rest).to_le_bytes() {
        return Err(Error::State);
    }
    // The last letter is the version, a digit. The sum doesn't cover it.
    match header[3].cmp(&magic[3]) {
        Ordering::Equal => Ok(rest),
        _ if !header[3].is_ascii_digit() => Err(Error::State),
        Ordering::Less => Err(Error::OlderState),
        Ordering::Greater => Err(Error::NewerState),
    }
}

/// The same without a look at the game and the sum.
pub fn peek<'a>(state: &'a [u8], magic: &[u8; 4]) -> Option<&'a [u8]> {
    state.split_at_checked(HEADER).filter(|(header, _)| header[..4] == *magic).map(|(_, rest)| rest)
}

/// Goes through what is in a state.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let (taken, left) = self.0.split_at_checked(n).ok_or(Error::State)?;
        self.0 = left;
        Ok(taken)
    }

    pub fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    pub fn number(&mut self) -> Result<u32, Error> {
        self.take(4)?.try_into().map(u32::from_le_bytes).map_err(|_| Error::State)
    }
}
