//! Two devices that have never met agree on keys (Security Manager, Core Specification, volume 3, part H): the way that needs nothing but AES
//! ("LE legacy pairing, just works"). The chip then does all the encryption.
//!
//! Whoever records the radio during these few seconds can compute the keys. For a game controller that will do; a keyboard should wait for the
//! newer way.

use crate::{link::{PAIRING, Peer}, radio::{Error, Radio}};
use aes::{Aes128Enc, cipher::{BlockCipherEncrypt, KeyInit}};
use alloc::vec::Vec;

const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;
const CONFIRM: u8 = 3;
const RANDOM: u8 = 4;
const FAILED: u8 = 5;
const KEY: u8 = 6;
const KEY_NAME: u8 = 7;
const IDENTITY: u8 = 8;
const ADDRESS: u8 = 9;

const LE_ENCRYPT_LINK: u16 = 0x2019;
const ENCRYPTED: u8 = 0x08;
const KEY_CHANGED: u8 = 0x30;

/// We can neither show nor ask anything, keep the keys, and have them whole.
const NO_SCREEN: u8 = 3;
const KEEP: u8 = 1;
const WHOLE: u8 = 16;
/// Which keys go over: the one for next time, and who somebody is behind changing addresses.
const KEYS: u8 = 1 | 2;

const PATIENCE_US: u64 = 5_000_000;

/// A device that we know.
#[derive(Clone, PartialEq, Eq)]
pub struct Bond {
    pub peer: Peer,
    /// The key and its name.
    pub key: [u8; 16],
    pub name: [u8; 10],
    /// Finds out whether a changing address is this device.
    pub identity: [u8; 16],
}

impl Bond {
    /// Whether it is this device that calls.
    pub fn is(&self, who: Peer) -> bool {
        // The two highest bits of a random address: 01 if it can be recognised by a key.
        self.peer == who || who.random && who.address[5] >> 6 == 1 && self.identity != [0; 16] && {
            let [hash @ .., r0, r1, r2] = who.address;
            let mut block = [0; 16];
            block[..3].copy_from_slice(&[r0, r1, r2]);
            encrypt(&self.identity, block)[..3] == hash
        }
    }
}

/// The specification's "e": AES with all bytes backwards.
fn encrypt(key: &[u8; 16], mut block: [u8; 16]) -> [u8; 16] {
    let mut key = *key;
    key.reverse();
    block.reverse();
    let mut block = block.into();
    Aes128Enc::new(&key.into()).encrypt_block(&mut block);
    let mut block: [u8; 16] = block.into();
    block.reverse();
    block
}

/// "c1" with a key of zeros: a promise of a random number that can't be changed afterwards.
fn promise(random: [u8; 16], request: &[u8; 7], response: &[u8; 7], us: Peer, them: Peer) -> [u8; 16] {
    let mut first = [us.random as u8; 16];
    first[1] = them.random as u8;
    first[2..9].copy_from_slice(request);
    first[9..].copy_from_slice(response);
    let mut second = [0; 16];
    second[..6].copy_from_slice(&them.address);
    second[6..12].copy_from_slice(&us.address);
    let with = |a: [u8; 16], b: [u8; 16]| encrypt(&[0; 16], core::array::from_fn(|i| a[i] ^ b[i]));
    with(with(random, first), second)
}

/// "s1" with a key of zeros: the key for now.
fn first_key(theirs: [u8; 16], ours: [u8; 16]) -> [u8; 16] {
    let mut both = ours;
    both[8..].copy_from_slice(&theirs[..8]);
    encrypt(&[0; 16], both)
}

fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|_| Error::Pairing("no random numbers"))?;
    Ok(out)
}

impl Radio {
    /// From here on everything on this link is encrypted. False: the device doesn't know the key any more.
    pub async fn encrypt(&mut self, handle: u16, key: &[u8; 16], name: &[u8; 10]) -> Result<bool, Error> {
        let mut with = Vec::from(handle.to_le_bytes());
        with.extend(name);
        with.extend(key);
        self.command(LE_ENCRYPT_LINK, &with).await?;
        let done = self.event(PATIENCE_US, |code, data| match (code, data) {
            (ENCRYPTED, [why, low, high, on]) if u16::from_le_bytes([*low, *high]) == handle => Some(*why == 0 && *on != 0),
            (KEY_CHANGED, [why, low, high]) if u16::from_le_bytes([*low, *high]) == handle => Some(*why == 0),
            _ => None,
        });
        Ok(done.await == Some(true))
    }

    async fn next_key<const N: usize>(&mut self, handle: u16, kind: u8) -> Result<[u8; N], Error> {
        loop {
            let message = self.told(handle, PAIRING, PATIENCE_US).await.ok_or(Error::Pairing("it doesn't go on"))?;
            match message[..] {
                [FAILED, ..] => return Err(Error::Pairing("it says no")),
                // "Please pair": we are at it.
                [0x0B, ..] => {}
                [k, ref rest @ ..] if k == kind => return rest.try_into().map_err(|_| Error::Pairing("a message of the wrong length")),
                _ => return Err(Error::Pairing("a message out of turn")),
            }
        }
    }

    async fn give(&mut self, handle: u16, kind: u8, what: &[u8]) {
        let mut message = Vec::from([kind]);
        message.extend_from_slice(what);
        self.tell(handle, PAIRING, &message).await;
    }

    /// `us`: our own address. The link is encrypted afterwards.
    pub async fn pair(&mut self, handle: u16, us: Peer, them: Peer) -> Result<Bond, Error> {
        let how = [NO_SCREEN, 0, KEEP, WHOLE, KEYS, KEYS];
        let mut request = [REQUEST; 7];
        request[1..].copy_from_slice(&how);
        self.give(handle, REQUEST, &how).await;
        let theirs: [u8; 6] = self.next_key(handle, RESPONSE).await?;
        let mut response = [RESPONSE; 7];
        response[1..].copy_from_slice(&theirs);
        let [_, _, _, longest, ours, its] = theirs;
        if longest < WHOLE || its & 1 == 0 {
            return Err(Error::Pairing("it doesn't keep whole keys"));
        }

        let random_of_ours = random::<16>()?;
        self.give(handle, CONFIRM, &promise(random_of_ours, &request, &response, us, them)).await;
        let promised: [u8; 16] = self.next_key(handle, CONFIRM).await?;
        self.give(handle, RANDOM, &random_of_ours).await;
        let random_of_its: [u8; 16] = self.next_key(handle, RANDOM).await?;
        if promise(random_of_its, &request, &response, us, them) != promised {
            self.give(handle, FAILED, &[4]).await;
            return Err(Error::Pairing("it broke its promise"));
        }
        if !self.encrypt(handle, &first_key(random_of_its, random_of_ours), &[0; 10]).await? {
            return Err(Error::Pairing("no encryption"));
        }

        // First it, then we. Some only count themselves as paired when they have ours (xpadneo, issue 449), although nobody needs them.
        let mut bond = Bond { peer: them, key: self.next_key(handle, KEY).await?, name: self.next_key(handle, KEY_NAME).await?, identity: [0; 16] };
        if its & 2 != 0 {
            bond.identity = self.next_key(handle, IDENTITY).await?;
            let [random, address @ ..] = self.next_key::<7>(handle, ADDRESS).await?;
            bond.peer = Peer { random: random & 1 != 0, address };
        }
        if ours & 1 != 0 {
            self.give(handle, KEY, &random::<16>()?).await;
            self.give(handle, KEY_NAME, &random::<10>()?).await;
        }
        if ours & 2 != 0 {
            self.give(handle, IDENTITY, &random::<16>()?).await;
            let [a, b, c, d, e, f] = us.address;
            self.give(handle, ADDRESS, &[us.random.into(), a, b, c, d, e, f]).await;
        }
        Ok(bond)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The examples of the specification (2.2.3, 2.2.4, D.7), as Linux has them in net/bluetooth/smp.c.
    #[test]
    fn computes_as_the_specification_does() {
        let r = [0xe0, 0x2e, 0x70, 0xc6, 0x4e, 0x27, 0x88, 0x63, 0x0e, 0x6f, 0xad, 0x56, 0x21, 0xd5, 0x83, 0x57];
        let us = Peer { random: true, address: [0xa6, 0xa5, 0xa4, 0xa3, 0xa2, 0xa1] };
        let them = Peer { random: false, address: [0xb6, 0xb5, 0xb4, 0xb3, 0xb2, 0xb1] };
        let promised = promise(r, &[1, 1, 0, 0, 0x10, 7, 7], &[2, 3, 0, 0, 8, 0, 5], us, them);
        assert_eq!(promised, [0x86, 0x3b, 0xf1, 0xbe, 0xc5, 0x4d, 0xa7, 0xd2, 0xea, 0x88, 0x89, 0x87, 0xef, 0x3f, 0x1e, 0x1e]);
        let half = |b: [u8; 8]| core::array::from_fn(|i| if i < 8 { b[i] } else { 0xEE });
        let key = first_key(half([0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]), half([0, 0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0x99]));
        assert_eq!(key, [0x62, 0xa0, 0x6d, 0x79, 0xae, 0x16, 0x42, 0x5b, 0x9b, 0xf4, 0xb0, 0xe8, 0xf0, 0xe1, 0x1f, 0x9a]);
    }

    #[test]
    fn knows_a_changing_address() {
        let identity = [0x9b, 0x7d, 0x39, 0x0a, 0xa6, 0x10, 0x10, 0x34, 0x05, 0xad, 0xc8, 0x57, 0xa3, 0x34, 0x02, 0xec];
        let bond = Bond { peer: Peer { random: false, address: [1; 6] }, key: [0; 16], name: [0; 10], identity };
        let who = |address| Peer { random: true, address };
        assert!(bond.is(who([0xaa, 0xfb, 0x0d, 0x94, 0x81, 0x70])));
        assert!(!bond.is(who([0xaa, 0xfb, 0x0e, 0x94, 0x81, 0x70])) && !bond.is(who([1; 6])) && bond.is(bond.peer));
    }
}
