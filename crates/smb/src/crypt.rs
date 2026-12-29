//! What SMB signs and encrypts with. MD4, MD5 and RC4 are what NTLM is made of; they are weak, and nothing else here uses them.
//!
//! Long packets are signed and encrypted in pieces, because no turn of the main loop may take long and the Pi 4 has no instructions for AES.

use aes::{Aes128Enc, cipher::{BlockCipherEncrypt, KeyInit, KeyIvInit, StreamCipher}};
use alloc::vec::Vec;
use ghash::{GHash, universal_hash::UniversalHash};
use hmac::{Hmac, Mac as _};
use sha2::{Digest, Sha256, Sha512};

pub type Key = [u8; 16];
type Ctr = ctr::Ctr32BE<Aes128Enc>;

/// All pieces but the last one have to be a multiple of this.
pub const BLOCK: usize = 64;

/// The parts that MD4 and MD5 have in common.
fn digest(parts: &[&[u8]], round: fn(&mut [u32; 4], &[u32; 16])) -> Key {
    let mut all = parts.concat();
    let bits = (all.len() as u64) * 8;
    all.push(0x80);
    all.resize((all.len() + 8).next_multiple_of(64) - 8, 0);
    all.extend(bits.to_le_bytes());
    let mut state = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476];
    for block in all.as_chunks::<64>().0 {
        let words: [u32; 16] = core::array::from_fn(|i| u32::from_le_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]));
        let before = state;
        round(&mut state, &words);
        state.iter_mut().zip(before).for_each(|(s, b)| *s = s.wrapping_add(b));
    }
    let mut out = [0; 16];
    out.as_chunks_mut().0.iter_mut().zip(state).for_each(|(o, s)| *o = s.to_le_bytes());
    out
}

pub fn md4(data: &[u8]) -> Key {
    digest(&[data], |s, x| {
        const ORDER: [[usize; 16]; 3] = [[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15], [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15], [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15]];
        const TURNS: [[u32; 4]; 3] = [[3, 7, 11, 19], [3, 5, 9, 13], [3, 9, 11, 15]];
        for (round, order) in ORDER.iter().enumerate() {
            for (i, k) in order.iter().enumerate() {
                let [a, b, c, d] = *s;
                let (f, plus) = match round {
                    0 => (b & c | !b & d, 0),
                    1 => (b & c | b & d | c & d, 0x5A82_7999),
                    _ => (b ^ c ^ d, 0x6ED9_EBA1),
                };
                *s = [d, a.wrapping_add(f).wrapping_add(x[*k]).wrapping_add(plus).rotate_left(TURNS[round][i % 4]), b, c];
            }
        }
    })
}

/// The whole part of 2^32 |sin(i + 1)|.
const SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn md5(parts: &[&[u8]]) -> Key {
    digest(parts, |s, x| {
        const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
        for i in 0..64 {
            let [a, b, c, d] = *s;
            let (f, k) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, 5 * i + 1),
                2 => (b ^ c ^ d, 3 * i + 5),
                _ => (c ^ (b | !d), 7 * i),
            };
            *s = [d, b.wrapping_add(a.wrapping_add(f).wrapping_add(SINES[i]).wrapping_add(x[k % 16]).rotate_left(TURNS[i / 16][i % 4])), b, c];
        }
    })
}

pub fn hmac_md5(key: &Key, parts: &[&[u8]]) -> Key {
    let pad = |with: u8| {
        let mut pad = [with; 64];
        pad.iter_mut().zip(key).for_each(|(p, k)| *p ^= k);
        pad
    };
    let (inner, outer) = (pad(0x36), pad(0x5C));
    let all: Vec<&[u8]> = core::iter::once(&inner[..]).chain(parts.iter().copied()).collect();
    md5(&[&outer, &md5(&all)])
}

pub fn rc4(key: &Key, data: &mut [u8]) {
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % 16]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    for b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        *b ^= s[s[i as usize].wrapping_add(s[j as usize]) as usize];
    }
}

/// The hash of all packets until the session is there goes into its keys: whoever has changed one of them doesn't get any further.
pub fn chain(hash: &mut [u8; 64], packet: &[u8]) {
    *hash = Sha512::new().chain_update(&hash[..]).chain_update(packet).finalize().into();
}

/// A key for one purpose out of that of the session (SP 800-108, counter mode).
pub fn derive(key: &Key, label: &[u8], context: &[u8]) -> Key {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any length will do");
    for part in [&[0, 0, 0, 1], label, &[0], context, &[0, 0, 0, 128]] {
        mac.update(part);
    }
    let out = mac.finalize().into_bytes();
    core::array::from_fn(|i| out[i])
}

fn block(aes: &Aes128Enc, data: Key) -> Key {
    let mut b = data.into();
    aes.encrypt_block(&mut b);
    b.into()
}

/// AES in CBC mode, of which only the last block counts.
#[derive(Clone)]
struct Cbc {
    aes: Aes128Enc,
    state: Key,
}

impl Cbc {
    fn add(&mut self, piece: &[u8]) {
        for b in piece.chunks(16) {
            self.state.iter_mut().zip(b).for_each(|(s, b)| *s ^= b);
            self.state = block(&self.aes, self.state);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signing {
    Sha256,
    Cmac,
}

/// A signature that is being made, over pieces.
pub enum Mac {
    Sha256(Hmac<Sha256>),
    /// The last piece is another kind of block, so it waits.
    Cmac(Cbc16),
}

pub struct Cbc16 {
    cbc: Cbc,
    last: Vec<u8>,
}

impl Mac {
    pub fn new(how: Signing, key: &Key) -> Self {
        match how {
            Signing::Sha256 => Self::Sha256(Hmac::new_from_slice(key).expect("any length will do")),
            Signing::Cmac => Self::Cmac(Cbc16 { cbc: Cbc { aes: Aes128Enc::new(key.into()), state: [0; 16] }, last: Vec::new() }),
        }
    }

    pub fn add(&mut self, piece: &[u8]) {
        match self {
            Self::Sha256(mac) => mac.update(piece),
            Self::Cmac(mac) => {
                mac.last.extend_from_slice(piece);
                let whole = mac.last.len().saturating_sub(1) / 16 * 16;
                mac.cbc.add(&mac.last[..whole]);
                mac.last.drain(..whole);
            }
        }
    }

    pub fn end(self) -> Key {
        match self {
            Self::Sha256(mac) => {
                let out = mac.finalize().into_bytes();
                core::array::from_fn(|i| out[i])
            }
            Self::Cmac(Cbc16 { mut cbc, mut last }) => {
                let double = |k: Key| {
                    let n = u128::from_be_bytes(k);
                    (n << 1 ^ if n >> 127 == 1 { 0x87 } else { 0 }).to_be_bytes()
                };
                let mut key = double(block(&cbc.aes, [0; 16]));
                if last.len() < 16 {
                    key = double(key);
                    last.push(0x80);
                    last.resize(16, 0);
                }
                last.iter_mut().zip(key).for_each(|(l, k)| *l ^= k);
                cbc.add(&last);
                cbc.state
            }
        }
    }
}

/// Whether two signatures are the same, in a time that doesn't tell where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && core::hint::black_box(a.iter().zip(b).fold(0, |d, (a, b)| d | (a ^ b))) == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Ccm,
    Gcm,
}

impl Cipher {
    pub fn nonce(self) -> usize {
        if self == Cipher::Gcm { 12 } else { 11 }
    }
}

enum Seal {
    Gcm(GHash),
    Ccm(Cbc),
}

/// A packet that is being encrypted or decrypted, in pieces.
pub struct Crypt {
    ctr: Ctr,
    seal: Seal,
    /// The tag is encrypted with this.
    mask: Key,
    more: usize,
    len: usize,
}

impl Crypt {
    /// `more`: what isn't encrypted but belongs to it, less than 64 KB. `len`: how long the packet is.
    pub fn new(cipher: Cipher, key: &Key, nonce: &[u8], more: &[u8], len: usize) -> Self {
        let aes = Aes128Enc::new(key.into());
        let mut first = [0; 16];
        let seal = match cipher {
            Cipher::Gcm => {
                first[..12].copy_from_slice(&nonce[..12]);
                first[15] = 1;
                let mut hash = GHash::new(&block(&aes, [0; 16]).into());
                hash.update_padded(more);
                Seal::Gcm(hash)
            }
            Cipher::Ccm => {
                // The tag has 16 bytes, the length 4.
                first[0] = 3;
                first[1..12].copy_from_slice(&nonce[..11]);
                let mut head = first;
                head[0] = 0x7B;
                head[12..].copy_from_slice(&(len as u32).to_be_bytes());
                let mut cbc = Cbc { aes: aes.clone(), state: [0; 16] };
                cbc.add(&head);
                cbc.add(&[&(more.len() as u16).to_be_bytes(), more].concat());
                Seal::Ccm(cbc)
            }
        };
        let mask = block(&aes, first);
        let n = u128::from_be_bytes(first) + 1;
        Self { ctr: Ctr::new(key.into(), &n.to_be_bytes().into()), seal, mask, more: more.len(), len }
    }

    fn look(&mut self, encrypted: bool, piece: &[u8]) {
        match &mut self.seal {
            Seal::Gcm(hash) if encrypted => hash.update_padded(piece),
            Seal::Ccm(cbc) if !encrypted => cbc.add(piece),
            _ => {}
        }
    }

    pub fn encrypt(&mut self, piece: &mut [u8]) {
        self.look(false, piece);
        self.ctr.apply_keystream(piece);
        self.look(true, piece);
    }

    /// What comes out may not be used before `tag` was compared.
    pub fn decrypt(&mut self, piece: &mut [u8]) {
        self.look(true, piece);
        self.ctr.apply_keystream(piece);
        self.look(false, piece);
    }

    pub fn tag(self) -> Key {
        let sum: Key = match self.seal {
            Seal::Gcm(mut hash) => {
                let sizes = ((self.more as u128 * 8) << 64) | (self.len as u128 * 8);
                hash.update(&[sizes.to_be_bytes().into()]);
                hash.finalize().into()
            }
            Seal::Ccm(cbc) => cbc.state,
        };
        core::array::from_fn(|i| sum[i] ^ self.mask[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
        digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect()
    }

    fn key(text: &str) -> Key {
        hex(text).try_into().unwrap()
    }

    /// RFC 1320, 1321, 2202, 6229.
    #[test]
    fn old_ones() {
        assert_eq!(md4(b""), key("31d6cfe0d16ae931b73c59d7e0c089c0"));
        assert_eq!(md4(b"message digest"), key("d9130a8164549fe818874806e1c7014b"));
        assert_eq!(md4(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"), key("e33b4ddc9c38f2199c3e7b164fcc0536"));
        assert_eq!(md5(&[b""]), key("d41d8cd98f00b204e9800998ecf8427e"));
        assert_eq!(md5(&[b"abcdefghijklm", b"nopqrstuvwxyz"]), key("c3fcd3d76192e4007dfb496cca67e13b"));
        assert_eq!(md5(&[b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"]), key("57edf4a22be3c955ac49da2e2107b67a"));
        assert_eq!(hmac_md5(&[0x0b; 16], &[b"Hi ", b"There"]), key("9294727a3638bb1c13f48ef8158bfc9d"));
        let mut data = [0; 16];
        rc4(&key("0102030405060708090a0b0c0d0e0f10"), &mut data);
        assert_eq!(data, key("9ac7cc9a609d1ef7b2932899cde41b97"));
    }

    /// RFC 4493, with all ways to cut it.
    #[test]
    fn cmac() {
        let k = key("2b7e151628aed2a6abf7158809cf4f3c");
        let data = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710");
        for (n, want) in [(0, "bb1d6929e95937287fa37d129b756746"), (16, "070a16b46b4d4144f79bdd9dd04a287c"), (40, "dfa66747de9ae63030ca32611497c827"), (64, "51f0bebf7e3b9d92fc49741779363cfe")] {
            for cut in 0..=n {
                let mut mac = Mac::new(Signing::Cmac, &k);
                mac.add(&data[..cut]);
                mac.add(&data[cut..n]);
                assert_eq!(mac.end(), key(want), "{n} at {cut}");
            }
        }
    }

    /// GCM: test case 4 of its authors. Of CCM only the way there and back; scripts/smb_test.py proves it with Samba.
    #[test]
    fn both_ciphers() {
        let more = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let plain = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        let k = key("feffe9928665731c6d6a8f9467308308");
        let sealed = hex("42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091");
        let nonce = hex("cafebabefacedbaddecaf888");
        for cipher in [Cipher::Gcm, Cipher::Ccm] {
            let mut data = plain.clone();
            let mut c = Crypt::new(cipher, &k, &nonce, &more, data.len());
            let (a, b) = data.split_at_mut(16);
            c.encrypt(a);
            c.encrypt(b);
            let tag = c.tag();
            if cipher == Cipher::Gcm {
                assert_eq!((&data, tag), (&sealed, key("5bc94fbc3221a5db94fae95ae7121a47")));
            }
            let mut c = Crypt::new(cipher, &k, &nonce, &more, data.len());
            c.decrypt(&mut data);
            assert_eq!((&data, c.tag()), (&plain, tag));
        }
    }

    #[test]
    fn compared() {
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }
}
