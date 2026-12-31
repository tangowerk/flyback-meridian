//! The frame of a state: whose it is, and whether it is whole.
//!
//! Four letters for system and version, sum of the game, sum of the rest, the rest.

use core::cmp::Ordering;

use alloc::vec::Vec;

use crate::Error;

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

/// The sum of a state that somebody has made without one, bit by bit.
#[derive(Default)]
pub struct Sealing {
    done: usize,
    sum: u64,
}

impl Sealing {
    /// Looks at so many bytes more, a multiple of 8. True: that was all, and the state is complete.
    pub fn step(&mut self, state: &mut [u8], bytes: usize) -> bool {
        let Some((header, rest)) = state.split_at_mut_checked(HEADER) else { return true };
        if self.done == 0 {
            self.sum = rest.len() as u64;
        }
        let end = self.done.saturating_add(bytes).min(rest.len());
        self.sum = sum_on(self.sum, &rest[self.done..end]);
        self.done = end;
        if end == rest.len() {
            header[HEADER - 8..].copy_from_slice(&self.sum.to_le_bytes());
        }
        end == rest.len()
    }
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

/// A sum that tells contents apart and finds damage. Not against people who mean it.
pub fn sum(data: &[u8]) -> u64 {
    sum_on(data.len() as u64, data)
}

/// The sum of more, which begins with the length of all. Every piece but the last one is a multiple of 8 long.
fn sum_on(before: u64, data: &[u8]) -> u64 {
    let step = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(before, |h, w| step(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| step(h, *b as u64))
}
