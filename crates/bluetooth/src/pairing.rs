//! Two devices that have never met agree on keys (Security Manager, Core Specification, volume 3, part H): the way that needs nothing but AES
//! ("LE legacy pairing, just works"). The chip then does all the encryption.
//!
//! Whoever records the radio during these few seconds can compute the keys. For a game controller that will do; a keyboard should wait for the
//! newer way.

use alloc::string::String;
use core::fmt::Write;
use crate::{attributes::Input, link::{PAIRING, Peer}, radio::{Error, Radio}};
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
pub(crate) const WRONG_CODE: &str = "the code wasn't the right one";

/// A device that we know.
#[derive(Clone, PartialEq, Eq)]
pub struct Bond {
    pub peer: Peer,
    /// The key and its name.
    pub key: [u8; 16],
    pub name: [u8; 10],
    /// Finds out whether a changing address is this device.
    pub identity: [u8; 16],
    pub title: String,
    /// It was paired by typing a code there: it is the device that the person had in hand, and may type.
    pub with_code: bool,
    /// What a classic device is like: it was asked when it was paired.
    pub classic: Option<Input>,
}

impl Bond {
    pub(crate) fn new(peer: Peer) -> Self {
        Self { peer, key: [0; 16], name: [0; 10], identity: [0; 16], title: String::new(), with_code: false, classic: None }
    }

    /// Something to know it by, that isn't its address.
    pub fn who(&self) -> u32 {
        Self::who_is(self.peer)
    }

    pub(crate) fn who_is(peer: Peer) -> u32 {
        let [a, b, c, ..] = peer.address;
        u32::from_le_bytes([a, b, c, if peer.classic { 0xFE } else { 0xFF }])
    }

    /// A line for a file: address, key, the key's name, identity, and what the device calls itself. Of a classic one maker and product, and the description of its reports in
    /// place of the third and fourth. The first letter says which kind, large with a code. Older versions leave out lines that they don't know.
    pub fn write(&self) -> String {
        let letter = if self.peer.classic { 'c' } else if self.peer.random { 'r' } else { 'p' };
        let mut line = String::from(if self.with_code { letter.to_ascii_uppercase() } else { letter });
        let ids = self.classic.as_ref().map(|i| [i.vendor.to_be_bytes(), i.product.to_be_bytes()]);
        let [third, fourth] = match (&self.classic, &ids) {
            (Some(input), Some(ids)) => [ids.as_flattened(), &input.description],
            _ => [&self.name[..], &self.identity],
        };
        for part in [&self.peer.address[..], &self.key, third, fourth] {
            part.iter().for_each(|b| _ = write!(line, "{b:02x}"));
            line.push(' ');
        }
        line + &self.title
    }

    pub fn read(line: &str) -> Option<Self> {
        fn bytes(text: &str) -> Option<Vec<u8>> {
            // `from_str_radix` would take a sign, too.
            let is_hex = text.len().is_multiple_of(2) && text.bytes().all(|b| b.is_ascii_hexdigit());
            is_hex.then(|| (0..text.len() / 2).filter_map(|i| u8::from_str_radix(&text[2 * i..][..2], 16).ok()).collect())
        }
        fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
            bytes(text)?.try_into().ok()
        }
        let mut words = line.splitn(5, ' ');
        let address = words.next()?;
        let letter = address.chars().next()?;
        let (random, classic) = match letter.to_ascii_lowercase() {
            'p' => (false, false),
            'r' => (true, false),
            'c' => (false, true),
            _ => return None,
        };
        let mut bond = Self::new(Peer { random, classic, address: hex(&address[1..])? });
        bond.key = hex(words.next()?)?;
        let (third, fourth) = (words.next()?, words.next()?);
        if classic {
            let [a, b, c, d] = hex(third)?;
            let description = bytes(fourth).filter(|d| d.len() <= crate::attributes::MOST)?;
            bond.classic = Some(Input { vendor: u16::from_be_bytes([a, b]), product: u16::from_be_bytes([c, d]), description, ..Input::default() });
        } else {
            (bond.name, bond.identity) = (hex(third)?, hex(fourth)?);
        }
        (bond.with_code, bond.title) = (letter.is_ascii_uppercase(), words.next()?.into());
        Some(bond)
    }

    /// Whether it is this device that calls.
    pub(crate) fn is(&self, who: Peer) -> bool {
        // The two highest bits of a random address: 01 if it can be recognised by a key.
        if self.peer == who || !who.random || who.address[5] >> 6 != 1 || self.identity == [0; 16] {
            return self.peer == who;
        }
        let [hash @ .., r0, r1, r2] = who.address;
        let mut block = [0; 16];
        block[..3].copy_from_slice(&[r0, r1, r2]);
        cipher(self.identity, block)[..3] == hash
    }
}

/// The specification's "e": AES with all bytes backwards. The chip has it, too, but its first firmware breaks down over it.
fn cipher(mut key: [u8; 16], mut block: [u8; 16]) -> [u8; 16] {
    key.reverse();
    block.reverse();
    let mut block = block.into();
    Aes128Enc::new(&key.into()).encrypt_block(&mut block);
    let mut out: [u8; 16] = block.into();
    out.reverse();
    out
}

fn mix(mut a: [u8; 16], b: [u8; 16]) -> [u8; 16] {
    a.iter_mut().zip(b).for_each(|(a, b)| *a ^= b);
    a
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
    cipher([0; 16], mix(cipher([0; 16], mix(random, first)), second))
}

/// Six digits to be typed there.
pub(crate) fn code() -> Result<u32, Error> {
    let [a, b, c, d, ..] = random()?;
    Ok(u32::from_le_bytes([a, b, c, d]) % 1_000_000)
}

fn random() -> Result<[u8; 16], Error> {
    let mut out = [0; 16];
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
        // Why not, its handle, and whether it is on; the second event has no such thing.
        let is = |code, data: &[u8]| matches!(code, ENCRYPTED | KEY_CHANGED) && data.get(1..3) == Some(&handle.to_le_bytes());
        let is_on = self.await_event(PATIENCE_US, &is).await.is_some_and(|e| e[0] == 0 && e.get(3) != Some(&0));
        self.links.iter_mut().filter(|l| l.handle == handle).for_each(|l| l.is_private = is_on);
        Ok(is_on)
    }

    /// The next message, which has to be of this kind: always 16 bytes, whatever is meant to be in it.
    async fn next_key(&mut self, handle: u16, kind: u8, len: usize) -> Result<[u8; 16], Error> {
        loop {
            let message = self.told(handle, PAIRING, PATIENCE_US).await.ok_or(Error::Pairing("it doesn't go on"))?;
            match message[..] {
                [FAILED, ..] => return Err(Error::Pairing("it says no")),
                // "Please pair": we are at it.
                [0x0B, ..] => {}
                [k, ref rest @ ..] if k == kind && rest.len() == len => {
                    let mut key = [0; 16];
                    key[..len].copy_from_slice(rest);
                    return Ok(key);
                }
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
        let theirs = self.next_key(handle, RESPONSE, 6).await?;
        let mut response = [RESPONSE; 7];
        response[1..].copy_from_slice(&theirs[..6]);
        let [_, _, _, longest, ours, its, ..] = theirs;
        if longest < WHOLE || its & 1 == 0 {
            return Err(Error::Pairing("it doesn't keep whole keys"));
        }

        let random_of_ours = random()?;
        let promised = promise(random_of_ours, &request, &response, us, them);
        self.give(handle, CONFIRM, &promised).await;
        let promised = self.next_key(handle, CONFIRM, 16).await?;
        self.give(handle, RANDOM, &random_of_ours).await;
        let random_of_its = self.next_key(handle, RANDOM, 16).await?;
        if promise(random_of_its, &request, &response, us, them) != promised {
            self.give(handle, FAILED, &[4]).await;
            return Err(Error::Pairing("it broke its promise"));
        }
        // "s1" with a key of zeros: the key for now.
        let mut both = random_of_ours;
        both[8..].copy_from_slice(&random_of_its[..8]);
        let key = cipher([0; 16], both);
        if !self.encrypt(handle, &key, &[0; 10]).await? {
            return Err(Error::Pairing("no encryption"));
        }

        // First it, then we. Some only count themselves as paired when they have ours (xpadneo, issue 449), although nobody needs them.
        let mut bond = Bond { key: self.next_key(handle, KEY, 16).await?, ..Bond::new(them) };
        bond.name.copy_from_slice(&self.next_key(handle, KEY_NAME, 10).await?[..10]);
        if its & 2 != 0 {
            bond.identity = self.next_key(handle, IDENTITY, 16).await?;
            let [random, a, b, c, d, e, f, ..] = self.next_key(handle, ADDRESS, 7).await?;
            bond.peer = Peer { random: random & 1 != 0, classic: false, address: [a, b, c, d, e, f] };
        }
        let [a, b, c, d, e, f] = us.address;
        let own: [(u8, u8, &[u8]); 4] = [(1, KEY, &random()?), (1, KEY_NAME, &random()?[..10]), (2, IDENTITY, &random()?), (2, ADDRESS, &[us.random.into(), a, b, c, d, e, f])];
        for (_, kind, key) in own.into_iter().filter(|(wanted, ..)| ours & wanted != 0) {
            self.give(handle, kind, key).await;
        }
        Ok(bond)
    }
}
