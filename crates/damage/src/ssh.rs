//! The other end of an SSH connection that says what it is told: it does the key exchange, so that whatever comes behind it arrives, and
//! signs what has to be signed. It checks nothing, and its random numbers are always the same.

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

pub const KEXINIT: u8 = 20;
const NEWKEYS: u8 = 21;
const INIT: u8 = 30;
const REPLY: u8 = 31;
const SECRET: [u8; 32] = [0x41; 32];
const TAG: usize = 16;

/// A string of SSH.
pub fn string(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_be_bytes(), bytes].concat()
}

/// A secret as a number that isn't negative.
fn number(bytes: &[u8]) -> Vec<u8> {
    let some = &bytes[bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len())..];
    string(&[if some.first().is_some_and(|b| *b > 127) { &[0][..] } else { &[] }, some].concat())
}

pub fn kexinit(kex: &str, cipher: &str) -> Vec<u8> {
    let lists = [kex, "ssh-ed25519", cipher, cipher, "hmac-sha2-256", "hmac-sha2-256", "none", "none", "", ""];
    [vec![KEXINIT], vec![7; 16], lists.iter().flat_map(|l| string(l.as_bytes())).collect(), vec![0; 5]].concat()
}

pub fn public(key: &SigningKey) -> Vec<u8> {
    [string(b"ssh-ed25519"), string(key.verifying_key().as_bytes())].concat()
}

fn signature(key: &SigningKey, what: &[u8]) -> Vec<u8> {
    string(&[string(b"ssh-ed25519"), string(&key.sign(what).to_bytes())].concat())
}

/// The keys of one direction: of the packets and of their lengths.
#[derive(Clone, Copy)]
struct Keys([u8; 32], [u8; 32]);

fn cha(key: &[u8; 32], seq: u32, block: u32, data: &mut [u8]) {
    let mut nonce = [0; 12];
    nonce[8..].copy_from_slice(&seq.to_be_bytes());
    sunset_chacha::apply(key, &nonce, block, data);
}

/// How a packet is sent that isn't as it should be.
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub padding: Option<u8>,
    pub length: Option<u32>,
}

/// What it says in place of the usual during the key exchange, if there is something.
#[derive(Clone, Default)]
pub struct Said {
    pub version: Vec<u8>,
    pub init: Vec<u8>,
    pub exchange: Vec<u8>,
    pub newkeys: Vec<u8>,
}

pub struct Peer {
    /// It called, or it was called.
    calls: bool,
    key: SigningKey,
    said: Said,
    came: Vec<u8>,
    pub out: Vec<u8>,
    versions: [Vec<u8>; 2],
    inits: [Vec<u8>; 2],
    keys: [Option<Keys>; 2],
    /// Those that begin with the next change.
    next: Option<[Keys; 2]>,
    seqs: [u32; 2],
    pub session: Vec<u8>,
    /// Both sides have the new keys.
    pub ready: bool,
    changed: [bool; 2],
    /// Kinds of the packets that came.
    pub heard: Vec<u8>,
}

const MINE: usize = 0;
const THEIRS: usize = 1;

impl Peer {
    pub fn new(calls: bool, key: [u8; 32], said: Said) -> Self {
        let mut version = said.version.clone();
        if version.is_empty() {
            version = b"SSH-2.0-test\r\n".to_vec();
        }
        let mut peer = Self {
            calls, key: SigningKey::from_bytes(&key), said, came: Vec::new(), out: version.clone(), versions: [version.trim_ascii_end().to_vec(), Vec::new()], inits: Default::default(),
            keys: [None; 2], next: None, seqs: [0; 2], session: Vec::new(), ready: false, changed: [false; 2], heard: Vec::new(),
        };
        peer.exchange();
        peer
    }

    /// Begins with new keys.
    pub fn exchange(&mut self) {
        let init = std::mem::take(&mut self.said.init);
        let init = if init.is_empty() { kexinit("curve25519-sha256", "chacha20-poly1305@openssh.com") } else { init };
        self.inits[MINE] = init.clone();
        (self.ready, self.changed) = (false, [false; 2]);
        self.send(&init, Frame::default());
    }

    pub fn send(&mut self, payload: &[u8], frame: Frame) {
        let seq = self.seqs[MINE];
        self.seqs[MINE] = seq.wrapping_add(1);
        let keys = self.keys[MINE];
        // The length counts for the blocks only as long as it is sent as it is.
        let more = if keys.is_some() { 1 } else { 5 };
        let padding = 8 - (payload.len() + more) % 8;
        let padding = frame.padding.unwrap_or(if padding < 4 { padding + 8 } else { padding } as u8);
        let len = frame.length.unwrap_or((payload.len() + 1 + padding as usize) as u32);
        let mut packet = [&len.to_be_bytes()[..], &[padding], payload, &vec![0; padding as usize]].concat();
        if let Some(Keys(main, lengths)) = keys {
            cha(&lengths, seq, 0, &mut packet[..4]);
            cha(&main, seq, 1, &mut packet[4..]);
            let mut once = [0; 32];
            cha(&main, seq, 0, &mut once);
            let tag = <poly1305::Poly1305 as digest::KeyInit>::new(&once.into()).compute_unpadded(&packet);
            packet.extend(tag);
        }
        self.out.extend(packet);
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.came.extend(bytes);
        if self.versions[THEIRS].is_empty() {
            let Some(end) = self.came.iter().position(|b| *b == b'\n') else { return };
            let line: Vec<u8> = self.came.drain(..=end).collect();
            self.versions[THEIRS] = line.trim_ascii_end().to_vec();
        }
        while let Some(payload) = self.packet() {
            self.heard.extend(payload.first());
            self.answer(&payload);
        }
    }

    fn packet(&mut self) -> Option<Vec<u8>> {
        let seq = self.seqs[THEIRS];
        let mut len = *self.came.first_chunk::<4>()?;
        let keys = self.keys[THEIRS];
        if let Some(k) = keys {
            cha(&k.1, seq, 0, &mut len);
        }
        let len = u32::from_be_bytes(len) as usize;
        let tag = if keys.is_some() { TAG } else { 0 };
        if self.came.len() < 4 + len + tag {
            return None;
        }
        let mut packet: Vec<u8> = self.came.drain(..4 + len + tag).skip(4).take(len).collect();
        if let Some(k) = keys {
            cha(&k.0, seq, 1, &mut packet);
        }
        self.seqs[THEIRS] = seq.wrapping_add(1);
        let padding = *packet.first()? as usize;
        packet.get(1..len.checked_sub(padding)?).map(<[u8]>::to_vec)
    }

    fn answer(&mut self, payload: &[u8]) {
        let basepoint = x25519_dalek::x25519(SECRET, x25519_dalek::X25519_BASEPOINT_BYTES);
        match payload.first() {
            Some(&KEXINIT) => {
                self.inits[THEIRS] = payload.to_vec();
                if self.calls {
                    let mut init = std::mem::take(&mut self.said.exchange);
                    if init.is_empty() {
                        init = [vec![INIT], string(&basepoint)].concat();
                    }
                    self.send(&init, Frame::default());
                }
            }
            Some(&INIT) if !self.calls => {
                let Some(theirs) = payload.get(5..37) else { return };
                let host = public(&self.key);
                let (secret, hash) = self.agree(&host, theirs, &basepoint, theirs);
                let mut reply = std::mem::take(&mut self.said.exchange);
                if reply.is_empty() {
                    reply = [vec![REPLY], string(&host), string(&basepoint), signature(&self.key, &hash)].concat();
                }
                self.send(&reply, Frame::default());
                self.renew(&secret, &hash);
            }
            Some(&REPLY) if self.calls => {
                let mut rest = &payload[1..];
                let mut take = || {
                    let n = u32::from_be_bytes(*rest.split_off(..4)?.first_chunk()?) as usize;
                    rest.split_off(..n)
                };
                let (Some(host), Some(theirs)) = (take(), take()) else { return };
                if theirs.len() == 32 {
                    let (secret, hash) = self.agree(host, &basepoint, theirs, theirs);
                    self.renew(&secret, &hash);
                }
            }
            Some(&NEWKEYS) => {
                self.keys[THEIRS] = self.next.map(|n| n[THEIRS]);
                self.changed[THEIRS] = true;
                self.ready = self.changed == [true; 2];
            }
            _ => (),
        }
    }

    /// The secret and the hash over everything that was said. `client`, `server`: their halves; `theirs`: the one from the other side.
    fn agree(&self, host: &[u8], client: &[u8], server: &[u8], theirs: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let secret = number(&x25519_dalek::x25519(SECRET, theirs.try_into().unwrap()));
        let order = if self.calls { [MINE, THEIRS] } else { [THEIRS, MINE] };
        let mut h = Sha256::new();
        order.iter().for_each(|i| h.update(string(&self.versions[*i])));
        order.iter().for_each(|i| h.update(string(&self.inits[*i])));
        [string(host), string(client), string(server), secret.clone()].iter().for_each(|s| h.update(s));
        (secret, h.finalize().to_vec())
    }

    fn renew(&mut self, secret: &[u8], hash: &[u8]) {
        if self.session.is_empty() {
            self.session = hash.to_vec();
        }
        let derive = |letter: u8| {
            let one = Sha256::digest([secret, hash, &[letter], &self.session].concat());
            let two = Sha256::digest([secret, hash, &one].concat());
            Keys(one.into(), two.into())
        };
        // C: from the one who called.
        let (mine, theirs) = if self.calls { (b'C', b'D') } else { (b'D', b'C') };
        self.next = Some([derive(mine), derive(theirs)]);
        let mut newkeys = std::mem::take(&mut self.said.newkeys);
        if newkeys.is_empty() {
            newkeys = vec![NEWKEYS];
        }
        self.send(&newkeys, Frame::default());
        self.keys[MINE] = self.next.map(|n| n[MINE]);
        self.changed[MINE] = true;
        self.ready = self.changed == [true; 2];
    }

    /// A wish to come in, without its signature, gets the right one.
    pub fn sign(&self, wish: &[u8]) -> Vec<u8> {
        [wish, &signature(&self.key, &[string(&self.session), wish.to_vec()].concat())].concat()
    }
}
