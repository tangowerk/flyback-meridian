//! Two devices that have never met agree on keys (Security Manager, Core Specification, volume 3, part H). The chip then does all the encryption.
//!
//! There are two ways. The old one ("LE legacy pairing") needs nothing but AES, and whoever records the radio during these few seconds can compute the keys,
//! also with a code of six digits. For a game controller that will do. The newer one ("LE Secure Connections") is as good as SSH's; whatever isn't a
//! controller gets it if it knows it. With both, what can type has to type a code that we show: then it is the device in front of us, and no other.

use crate::{attributes::Input, curve, desk::News, link::{PAIRING, Peer}, radio::{Error, Radio}, scan::LE_EVENT, secret::{self, Block, cipher}};
use alloc::{string::String, vec::Vec};
use core::fmt::Write;

const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;
const CONFIRM: u8 = 3;
const RANDOM: u8 = 4;
const FAILED: u8 = 5;
const KEY: u8 = 6;
const KEY_NAME: u8 = 7;
const IDENTITY: u8 = 8;
const ADDRESS: u8 = 9;
const POINT: u8 = 0x0C;
const PROOF: u8 = 0x0D;
/// How far the person is with the code.
const TYPED: u8 = 0x0E;

const LE_ENCRYPT_LINK: u16 = 0x2019;
const ENCRYPTED: u8 = 0x08;
const KEY_CHANGED: u8 = 0x30;
/// The chip makes a new secret and tells the point that belongs to it.
const LE_OUR_POINT: u16 = 0x2025;
const LE_SHARED: u16 = 0x2026;
const OUR_POINT: u8 = 8;
const SHARED: u8 = 9;

/// What a device has: a screen, keys, both, or nothing.
const SHOWS: u8 = 0;
const TYPES: u8 = 2;
const SHOWS_AND_TYPES: u8 = 4;
const NOTHING: u8 = 3;
/// We keep the keys, want a code if it can be typed, and know the newer way.
const KEEP: u8 = 1;
const WITH_CODE: u8 = 1 << 2;
const NEWER: u8 = 1 << 3;
/// And have the keys whole.
const WHOLE: u8 = 16;
/// Which keys go over: the one for next time, and who somebody is behind changing addresses.
const KEYS: u8 = 1 | 2;

const PATIENCE_US: u64 = 5_000_000;
/// For typing the code. The specification gives up after so long, too.
const TYPING_US: u64 = 30_000_000;
/// So long nobody else is attended to, while somebody types.
const PIECE_US: u64 = 20_000;
/// Of a code: 20 bits.
const DIGITS: u32 = 1_000_000;

/// It takes the link, but says nothing to our first message. An Xbox controller did that until it was without power for a while.
const NO_ANSWER: &str = "it doesn't answer. Take the power from it for 10 seconds (battery out, cable off), hold its pairing button until the light blinks fast, and try again";
pub(crate) const WRONG_CODE: &str = "the code wasn't the right one";

/// How a device has shown that it is the one that the person has in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// Not at all: it can play and point, but not type.
    None,
    /// Digits that both sides made their key from, or checked it with. Nobody can have been in between.
    Code,
    /// Digits that came as keys, over a link whose key nobody had checked. Somebody in between at that moment may have passed them on.
    Keys,
}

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
    pub proof: Proof,
    /// What a classic device is like: it was asked when it was paired.
    pub classic: Option<Input>,
}

impl Bond {
    pub(crate) fn new(peer: Peer) -> Self {
        Self { peer, key: [0; 16], name: [0; 10], identity: [0; 16], title: String::new(), proof: Proof::None, classic: None }
    }

    /// Whether its keys count.
    pub fn types(&self) -> bool {
        self.proof != Proof::None
    }

    /// Something to know it by, that isn't its address.
    pub fn who(&self) -> u32 {
        Self::who_is(self.peer)
    }

    pub(crate) fn who_is(peer: Peer) -> u32 {
        let [a, b, c, ..] = peer.address;
        u32::from_le_bytes([a, b, c, if peer.classic { 0xFE } else { 0xFF }])
    }

    /// A line for a file: address, key, the key's name, identity, and what the device calls itself. Of a classic one maker, product and the country of its keys, and the description of its reports in
    /// place of the third and fourth. The first letter says which kind, large with a code, and `k` is a classic one that typed ours. Older versions leave out lines that they don't know.
    pub fn write(&self) -> String {
        let letter = if self.peer.classic { 'c' } else if self.peer.random { 'r' } else { 'p' };
        let mut line = String::from(match self.proof {
            Proof::None => letter,
            Proof::Code => letter.to_ascii_uppercase(),
            // Only classic ones.
            Proof::Keys => 'k',
        });
        // The country only if there is one: kernels from before it read the others.
        let ids = self.classic.as_ref().map(|i| [&i.vendor.to_be_bytes()[..], &i.product.to_be_bytes(), &[i.country][..(i.country != 0) as usize]].concat());
        let [third, fourth] = match (&self.classic, &ids) {
            (Some(input), Some(ids)) => [&ids[..], &input.description],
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
            _ if letter == 'k' => (false, true),
            _ => return None,
        };
        let proof = match letter {
            'k' => Proof::Keys,
            _ if letter.is_ascii_uppercase() => Proof::Code,
            _ => Proof::None,
        };
        let mut bond = Self::new(Peer { random, classic, address: hex(&address[1..])? });
        bond.key = hex(words.next()?)?;
        let (third, fourth) = (words.next()?, words.next()?);
        if classic {
            let ids = bytes(third)?;
            let (&[a, b, c, d], country @ ([] | [_])) = ids.split_first_chunk()? else { return None };
            let description = bytes(fourth).filter(|d| d.len() <= crate::attributes::MOST)?;
            bond.classic = Some(Input { vendor: u16::from_be_bytes([a, b]), product: u16::from_be_bytes([c, d]), country: country.first().copied().unwrap_or(0), description, ..Input::default() });
        } else {
            (bond.name, bond.identity) = (hex(third)?, hex(fourth)?);
        }
        (bond.proof, bond.title) = (proof, words.next()?.into());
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

fn mix(mut a: Block, b: Block) -> Block {
    a.iter_mut().zip(b).for_each(|(a, b)| *a ^= b);
    a
}

/// "c1": a promise of a random number that can't be changed afterwards. `code`: zeros, or what was typed.
fn promise(code: Block, random: Block, request: &[u8; 7], response: &[u8; 7], us: Peer, them: Peer) -> Block {
    let mut first = [us.random as u8; 16];
    first[1] = them.random as u8;
    first[2..9].copy_from_slice(request);
    first[9..].copy_from_slice(response);
    let mut second = [0; 16];
    second[..6].copy_from_slice(&them.address);
    second[6..12].copy_from_slice(&us.address);
    cipher(code, mix(cipher(code, mix(random, first)), second))
}

/// Six digits to be typed there.
pub(crate) fn code() -> Result<u32, Error> {
    let [a, b, c, d, ..] = random()?;
    Ok(u32::from_le_bytes([a, b, c, d]) % DIGITS)
}

fn random() -> Result<Block, Error> {
    let mut out = [0; 16];
    getrandom::fill(&mut out).map_err(|_| Error::Pairing("no random numbers"))?;
    Ok(out)
}

/// Shorter ones with zeros behind.
fn block(from: &[u8]) -> Block {
    let mut out = [0; 16];
    out.iter_mut().zip(from).for_each(|(o, f)| *o = *f);
    out
}

fn address(peer: Peer) -> secret::Address {
    let [a, b, c, d, e, f] = peer.address;
    [a, b, c, d, e, f, peer.random.into()]
}

/// One pairing.
struct Meeting {
    handle: u16,
    us: Peer,
    them: Peer,
    request: [u8; 7],
    response: [u8; 7],
    /// What has to be typed there.
    code: Option<u32>,
}

impl Radio {
    /// From here on everything on this link is encrypted. False: the device doesn't know the key any more.
    pub async fn encrypt(&mut self, handle: u16, key: &Block, name: &[u8; 10]) -> Result<bool, Error> {
        let mut with = Vec::from(handle.to_le_bytes());
        with.extend(name);
        with.extend(key);
        self.command(LE_ENCRYPT_LINK, &with).await?;
        // Why not, its handle, and whether it is on; the second event has no such thing.
        let is = |code, data: &[u8]| matches!(code, ENCRYPTED | KEY_CHANGED) && data.get(1..3) == Some(&handle.to_le_bytes());
        let mut event = None;
        self.wait(PATIENCE_US, &mut |r| {
            event = r.event(&is);
            event.is_some() || !r.is_linked(handle)
        })
        .await;
        if event.is_none() && !self.is_linked(handle) {
            return Err(Error::Gone);
        }
        let is_on = event.is_some_and(|e| e[0] == 0 && e.get(3) != Some(&0));
        self.links.iter_mut().filter(|l| l.handle == handle).for_each(|l| l.is_private = is_on);
        Ok(is_on)
    }

    /// The next message, which has to be of this kind and length. `types`: a person has to type the code first.
    async fn next(&mut self, m: &Meeting, kind: u8, len: usize, types: bool) -> Result<Vec<u8>, Error> {
        let mut end = self.wire.now() + if types { TYPING_US } else { PATIENCE_US };
        loop {
            let Some(mut message) = self.told(m.handle, PAIRING, if types { PIECE_US } else { PATIENCE_US }).await else {
                if types && self.is_linked(m.handle) && self.wire.now() < end {
                    if self.desk.borrow().wish.is_some() {
                        self.give(m, FAILED, &[8]).await;
                        return Err(Error::Pairing("given up"));
                    }
                    self.attend().await?;
                    continue;
                }
                return Err(Error::Pairing(match kind {
                    RESPONSE => NO_ANSWER,
                    _ if types && self.is_linked(m.handle) => "nobody typed the code",
                    _ => "it doesn't go on",
                }));
            };
            match message[..] {
                // Whoever types something wrong hears of it here.
                [FAILED, 1 | 4 | 0x0B, ..] if m.code.is_some() => return Err(Error::Pairing(WRONG_CODE)),
                [FAILED, ..] => return Err(Error::Pairing("it says no")),
                // "Please pair": we are at it.
                [0x0B, ..] => {}
                [TYPED, ..] => end = end.max(self.wire.now() + PATIENCE_US),
                [k, ref rest @ ..] if k == kind && rest.len() == len => {
                    message.remove(0);
                    return Ok(message);
                }
                _ => return Err(Error::Pairing("a message out of turn")),
            }
        }
    }

    async fn next_block(&mut self, m: &Meeting, kind: u8, types: bool) -> Result<Block, Error> {
        Ok(block(&self.next(m, kind, 16, types).await?))
    }

    async fn give(&mut self, m: &Meeting, kind: u8, what: &[u8]) {
        let mut message = Vec::from([kind]);
        message.extend_from_slice(what);
        self.tell(m.handle, PAIRING, &message).await;
    }

    async fn broken(&mut self, m: &Meeting) -> Error {
        self.give(m, FAILED, &[4]).await;
        Error::Pairing(if m.code.is_some() { WRONG_CODE } else { "it broke its promise" })
    }

    /// `us`: our own address. `simply`: as controllers want it, without a code and the old way. The link is encrypted afterwards.
    pub async fn pair(&mut self, handle: u16, us: Peer, them: Peer, simply: bool) -> Result<Bond, Error> {
        let ours = if simply { None } else { self.our_point().await? };
        let how = if simply { [NOTHING, 0, KEEP] } else { [SHOWS, 0, KEEP | WITH_CODE | if ours.is_some() { NEWER } else { 0 }] };
        let mut m = Meeting { handle, us, them, request: [REQUEST, how[0], how[1], how[2], WHOLE, KEYS, KEYS], response: [RESPONSE; 7], code: None };
        let request = m.request;
        self.give(&m, REQUEST, &request[1..]).await;
        let response = self.next(&m, RESPONSE, 6, false).await?;
        m.response[1..].copy_from_slice(&response);
        let [_, has, _, wants, longest, ..] = m.response;
        if longest < WHOLE {
            return Err(Error::Pairing("it doesn't keep whole keys"));
        }
        if !simply && [TYPES, SHOWS_AND_TYPES].contains(&has) {
            m.code = Some(code()?);
            self.desk.borrow_mut().tell(News::Code(m.code));
        }
        let ours = ours.filter(|_| wants & NEWER != 0);
        let agreed = match &ours {
            Some(ours) => self.agree(&m, ours).await,
            None => self.agree_simply(&m).await,
        };
        if m.code.is_some() {
            self.desk.borrow_mut().tell(News::Code(None));
        }
        let mut bond = agreed?;
        bond.proof = if m.code.is_some() { Proof::Code } else { Proof::None };
        self.introduce(&m, &mut bond, ours.is_some()).await?;
        Ok(bond)
    }

    /// The old way. The key that is kept comes from the device.
    async fn agree_simply(&mut self, m: &Meeting) -> Result<Bond, Error> {
        if m.response[6] & 1 == 0 {
            return Err(Error::Pairing("it doesn't keep whole keys"));
        }
        let code = block(&m.code.unwrap_or(0).to_le_bytes());
        let promise = |random| promise(code, random, &m.request, &m.response, m.us, m.them);
        let ours = random()?;
        self.give(m, CONFIRM, &promise(ours)).await;
        let promised = self.next_block(m, CONFIRM, m.code.is_some()).await?;
        self.give(m, RANDOM, &ours).await;
        let its = self.next_block(m, RANDOM, false).await?;
        if promise(its) != promised {
            return Err(self.broken(m).await);
        }
        // "s1": the key for now.
        let mut both = ours;
        both[8..].copy_from_slice(&its[..8]);
        if !self.encrypt(m.handle, &cipher(code, both), &[0; 10]).await? {
            return Err(Error::Pairing("no encryption"));
        }
        let mut bond = Bond { key: self.next_block(m, KEY, false).await?, ..Bond::new(m.them) };
        bond.name.copy_from_slice(&self.next(m, KEY_NAME, 10, false).await?);
        Ok(bond)
    }

    /// For tests: both things that the newer way wants of the chip.
    #[cfg(feature = "count")]
    pub(crate) async fn computes(&mut self) -> Result<(), Error> {
        let begun = self.wire.now();
        let point = self.our_point().await?.ok_or(Error::Pairing("no point"))?;
        if !curve::is_point(curve::number(&point[..32]), curve::number(&point[32..])) {
            return Err(Error::Pairing("not a point"));
        }
        let half = self.wire.now();
        self.computed(LE_SHARED, &point, SHARED, 32).await?.ok_or(Error::Pairing("no secret"))?;
        self.say(format_args!("a point in {} us, a secret in {} us", half - begun, self.wire.now() - half));
        Ok(())
    }

    /// `None`: this chip can't.
    async fn our_point(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.computed(LE_OUR_POINT, &[], OUR_POINT, 64).await
    }

    /// What the chip computes takes a while.
    async fn computed(&mut self, command: u16, with: &[u8], event: u8, len: usize) -> Result<Option<Vec<u8>>, Error> {
        match self.command(command, with).await {
            Err(Error::Refused(..)) => return Ok(None),
            other => other?,
        };
        let is = |code, data: &[u8]| code == LE_EVENT && data.first() == Some(&event);
        let mut answer = self.await_event(PATIENCE_US, &is).await.ok_or(Error::Silent(command))?;
        if answer.get(1) != Some(&0) || answer.len() != 2 + len {
            return Ok(None);
        }
        answer.drain(..2);
        Ok(Some(answer))
    }

    /// The newer way. Nobody sends the key: both compute it.
    async fn agree(&mut self, m: &Meeting, ours: &[u8]) -> Result<Bond, Error> {
        self.give(m, POINT, ours).await;
        let theirs = self.next(m, POINT, 64, false).await?;
        let ((x, _), (its_x, its_y)) = (ours.split_at(32), theirs.split_at(32));
        // Ours, sent back, is no device's.
        if x == its_x || !curve::is_point(curve::number(its_x), curve::number(its_y)) {
            return Err(Error::Pairing("it sent no good key"));
        }
        let shared = self.computed(LE_SHARED, &theirs, SHARED, 32).await?.ok_or(Error::Pairing("the chip computes no key"))?;
        let mut randoms = [[0; 16]; 2];
        // Bit after bit of the code, so that a wrong guess gives only one of them away. Without a code one round, in which only the device promises.
        for at in 0..if m.code.is_some() { DIGITS.ilog2() + 1 } else { 1 } {
            let bit = m.code.map_or(0, |code| 0x80 | (code >> at & 1) as u8);
            randoms[0] = random()?;
            if m.code.is_some() {
                self.give(m, CONFIRM, &secret::promise(x, its_x, randoms[0], bit)).await;
            }
            let promised = self.next_block(m, CONFIRM, m.code.is_some() && at == 0).await?;
            self.give(m, RANDOM, &randoms[0]).await;
            randoms[1] = self.next_block(m, RANDOM, false).await?;
            if secret::promise(its_x, x, randoms[1], bit) != promised {
                return Err(self.broken(m).await);
            }
        }
        let who = [address(m.us), address(m.them)];
        let [proves, key] = secret::keys(&shared, randoms, who);
        let code = block(&m.code.unwrap_or(0).to_le_bytes());
        let how = |of: &[u8; 7]| [of[1], of[2], of[3]];
        self.give(m, PROOF, &secret::proof(proves, randoms, code, how(&m.request), who)).await;
        let proof = self.next_block(m, PROOF, false).await?;
        if proof != secret::proof(proves, [randoms[1], randoms[0]], code, how(&m.response), [who[1], who[0]]) {
            return Err(self.broken(m).await);
        }
        if !self.encrypt(m.handle, &key, &[0; 10]).await? {
            return Err(Error::Pairing("no encryption"));
        }
        Ok(Bond { key, ..Bond::new(m.them) })
    }

    /// Who both are behind changing addresses: first it, then we. Some only count themselves as paired when they have our keys (xpadneo, issue 449), although nobody
    /// needs them.
    async fn introduce(&mut self, m: &Meeting, bond: &mut Bond, newer: bool) -> Result<(), Error> {
        let [.., ours, its] = m.response;
        if its & 2 != 0 {
            bond.identity = self.next_block(m, IDENTITY, false).await?;
            let its = self.next(m, ADDRESS, 7, false).await?;
            bond.peer.random = its[0] & 1 != 0;
            bond.peer.address.copy_from_slice(&its[1..]);
        }
        let us = address(m.us);
        let own: [(u8, u8, &[u8]); 4] = [(1, KEY, &random()?), (1, KEY_NAME, &random()?[..10]), (2, IDENTITY, &random()?), (2, ADDRESS, &[us[6], us[0], us[1], us[2], us[3], us[4], us[5]])];
        // The newer way has no key to send.
        let ours = if newer { ours & !1 } else { ours };
        for (_, kind, key) in own.into_iter().filter(|(wanted, ..)| ours & wanted != 0) {
            self.give(m, kind, key).await;
        }
        Ok(())
    }
}
