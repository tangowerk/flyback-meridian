//! Nobody else in the network can begin a recording, read it, or put something into it: ChaCha20-Poly1305 (RFC 8439), with keys that came
//! over SSH and are good for one connection.
//!
//! The device begins with random bytes, and the PC shows with them that it has the key. Then there are only pieces from the device: a length
//! (u16, of the contents less one), the contents, and a tag. The nonce is the piece's number, so that none can be left out, repeated or
//! exchanged. The last event of the stream says that it is over: whoever only cuts the connection can't pretend that.

use alloc::vec::Vec;
use chacha20poly1305::{AeadInOut, ChaCha20Poly1305, Key, KeyInit, Nonce, Tag};

/// Bytes of the secret: one key for each direction.
pub const SECRET: usize = 64;
/// Largest contents of a piece.
pub const PIECE: usize = 16 << 10;
/// What the device says first, and what it wants to hear.
pub const CHALLENGE: usize = 12;
pub const HELLO: usize = 16;
const TAG: usize = 16;
const HEAD: usize = 2;
const PURPOSE: &[u8] = b"luneo-beam record 1";

fn cipher(key: &[u8]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(&Key::try_from(key).expect("32 bytes"))
}

fn nonce(number: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&number.to_le_bytes());
    bytes.into()
}

/// The half of the secret that the PC shows it has.
pub type HelloKey = [u8; SECRET];

/// What the PC answers to these random bytes.
pub fn hello(secret: &HelloKey, challenge: &[u8; CHALLENGE]) -> [u8; HELLO] {
    let tag = cipher(&secret[32..]).encrypt_inout_detached(&(*challenge).into(), PURPOSE, (&mut [][..]).into());
    tag.expect("nothing is not too long").into()
}

/// Whether that is the answer. Takes as long for every wrong one.
pub fn is_hello(secret: &HelloKey, challenge: &[u8; CHALLENGE], answer: &[u8; HELLO]) -> bool {
    cipher(&secret[32..]).decrypt_inout_detached(&(*challenge).into(), PURPOSE, (&mut [][..]).into(), &Tag::from(*answer)).is_ok()
}

pub struct Sealer {
    cipher: ChaCha20Poly1305,
    number: u64,
}

impl Sealer {
    pub fn new(secret: &[u8; SECRET]) -> Self {
        Self { cipher: cipher(&secret[..32]), number: 0 }
    }

    /// Appends a piece with these contents, 1 to PIECE bytes.
    pub fn seal(&mut self, contents: &[u8], out: &mut Vec<u8>) {
        assert!((1..=PIECE).contains(&contents.len()));
        let head = (contents.len() as u16 - 1).to_le_bytes();
        out.extend(head);
        let at = out.len();
        out.extend(contents);
        let tag = self.cipher.encrypt_inout_detached(&nonce(self.number), &head, (&mut out[at..]).into());
        out.extend(tag.expect("a piece is not too long").iter());
        self.number += 1;
    }
}

pub struct Opener {
    cipher: ChaCha20Poly1305,
    number: u64,
}

/// Not from the device, or not whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forged;

impl Opener {
    pub fn new(secret: &[u8; SECRET]) -> Self {
        Self { cipher: cipher(&secret[..32]), number: 0 }
    }

    /// Opens the first piece of what came and appends its contents. Returns how much of `input` that was, 0: more has to come.
    pub fn open(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<usize, Forged> {
        let Some((head, rest)) = input.split_first_chunk::<HEAD>() else { return Ok(0) };
        let len = u16::from_le_bytes(*head) as usize + 1;
        if len > PIECE {
            return Err(Forged);
        }
        let Some((contents, tag)) = rest.get(..len + TAG).and_then(|r| r.split_last_chunk::<TAG>()) else { return Ok(0) };
        let at = out.len();
        out.extend(contents);
        let opened = self.cipher.decrypt_inout_detached(&nonce(self.number), head, (&mut out[at..]).into(), &Tag::from(*tag));
        if opened.is_err() {
            out.truncate(at);
            return Err(Forged);
        }
        self.number += 1;
        Ok(HEAD + len + TAG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> [u8; SECRET] {
        core::array::from_fn(|i| i as u8 * 3 + 1)
    }

    #[test]
    fn only_who_has_the_key_gets_in() {
        let (secret, challenge) = (secret(), [5; CHALLENGE]);
        let answer = hello(&secret, &challenge);
        assert!(is_hello(&secret, &challenge, &answer));
        assert!(!is_hello(&secret, &[6; CHALLENGE], &answer));
        assert!(!is_hello(&[0; SECRET], &challenge, &answer));
        for i in 0..HELLO * 8 {
            let mut bad = answer;
            bad[i / 8] ^= 1 << (i % 8);
            assert!(!is_hello(&secret, &challenge, &bad));
        }
    }

    #[test]
    fn pieces_come_whole_and_in_their_order_or_not_at_all() {
        let contents: [&[u8]; 4] = [b"x", &[7; PIECE], b"another", &[0; 1000]];
        let (mut sealer, mut all, mut ends) = (Sealer::new(&secret()), Vec::new(), alloc::vec![0]);
        for c in contents {
            sealer.seal(c, &mut all);
            ends.push(all.len());
        }
        assert_eq!(all.len(), contents.concat().len() + 4 * (HEAD + TAG));
        // In any parts.
        for step in [1, 17, 5000, all.len()] {
            let (mut opener, mut got, mut input) = (Opener::new(&secret()), Vec::new(), Vec::new());
            for part in all.chunks(step) {
                input.extend(part);
                while let n @ 1.. = opener.open(&input, &mut got).unwrap() {
                    input.drain(..n);
                }
            }
            assert!(got == contents.concat() && input.is_empty());
        }
        let open = |data: &[u8]| Opener::new(&secret()).open(data, &mut Vec::new());
        // The second one first, the first one twice, another key, longer than any.
        assert_eq!(open(&all[ends[1]..]), Err(Forged));
        let mut opener = Opener::new(&secret());
        assert_eq!(opener.open(&all, &mut Vec::new()), Ok(ends[1]));
        assert_eq!(opener.open(&all, &mut Vec::new()), Err(Forged));
        assert_eq!(Opener::new(&[1; SECRET]).open(&all, &mut Vec::new()), Err(Forged));
        assert_eq!(open(&[0xFF; 8]), Err(Forged));
        // Every bit counts.
        for i in 0..ends[1] * 8 {
            let mut bad = all[..ends[1]].to_vec();
            bad[i / 8] ^= 1 << (i % 8);
            let mut out = Vec::new();
            assert_ne!(Opener::new(&secret()).open(&bad, &mut out), Ok(ends[1]), "bit {i}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn a_program_of_0_2_0_answers_the_same() {
        let secret = core::array::from_fn(|i| i as u8);
        assert_eq!(hello(&secret, &[7; CHALLENGE]), [0x8F, 0x8C, 0x63, 0x6A, 0x4C, 0x97, 0x92, 0x78, 0x03, 0xDC, 0x20, 0xF2, 0x3F, 0xE6, 0x58, 0x97]);
    }
}
