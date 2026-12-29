//! NTLMv2: how somebody proves that they know a password without telling it (MS-NLMP). The older ways are never used.

use crate::crypt::{Key, hmac_md5, md4, rc4};
use crate::wire::{Reader, Writer, at, part, utf16};
use alloc::{string::String, vec::Vec};

const NAME: &[u8] = b"NTLMSSP\0";
/// Unicode, target, sign, NTLM, always sign, extended security, target info, 128 bits, a key of our own, 56 bits.
const FLAGS: u32 = 0xE088_8215;
const EXCHANGE: u32 = 0x4000_0000;
const EXTENDED: u32 = 0x0008_0000;
const HEAD: usize = 88;
/// Entries in what the server says about itself.
const END: u16 = 0;
const STAMP: u16 = 7;
const NOTES: u16 = 6;

/// As the server keeps it, and as good as the password there; but nobody can read the password itself from it.
pub fn hash(password: &str) -> Key {
    md4(&utf16(password))
}

pub fn hello() -> Vec<u8> {
    Writer::default().bytes(NAME).u32(1).u32(FLAGS).zeros(16).0
}

struct Challenge<'a> {
    flags: u32,
    number: [u8; 8],
    about: &'a [u8],
}

fn read(packet: &[u8]) -> Option<Challenge<'_>> {
    let mut r = Reader(packet);
    if r.bytes(8)? != NAME || r.u32()? != 2 {
        return None;
    }
    let mut r = at(packet, 20)?;
    let (flags, number) = (r.u32()?, r.array()?);
    let mut r = at(packet, 40)?;
    let (len, _, from) = (r.u16()?, r.u16()?, r.u32()?);
    Some(Challenge { flags, number, about: part(packet, from as usize, len as usize)? })
}

/// What the server says about itself, with the note that the answer has a sum over all three packets, and its clock.
fn noted(about: &[u8]) -> Option<(Vec<u8>, Option<u64>)> {
    let (mut r, mut out, mut stamp) = (Reader(about), Writer::default(), None);
    loop {
        let (kind, len) = (r.u16()?, r.u16()?);
        let value = r.bytes(len as usize)?;
        match kind {
            END => break,
            NOTES => continue,
            STAMP => stamp = Some(u64::from_le_bytes(value.try_into().ok()?)),
            _ => {}
        }
        out = out.u16(kind).u16(len).bytes(value);
    }
    Some((out.u16(NOTES).u16(4).u32(2).u32(0).0, stamp))
}

/// Who wants to come in. Without a name: nobody in particular.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    /// `name` or `DOMAIN\name`.
    pub user: String,
    /// See `hash`.
    pub secret: Key,
}

/// The answer to the server's packet and the key of the session. `random`: 8 bytes for the answer, 16 for the key. `time`: as in SMB, if the
/// server doesn't say what time it is.
pub fn answer(who: &Who, hello: &[u8], packet: &[u8], random: &[u8; 24], time: u64) -> Option<(Vec<u8>, Key)> {
    let c = read(packet)?;
    if c.flags & EXTENDED == 0 {
        return None;
    }
    let (domain, user) = who.user.split_once('\\').unwrap_or(("", &who.user));
    let (domain, name) = (utf16(domain), utf16(user));
    let (response, base) = if user.is_empty() {
        (Vec::new(), [0; 16])
    } else {
        let (about, stamp) = noted(c.about)?;
        let own = hmac_md5(&who.secret, &[&utf16(&user.to_uppercase()), &domain]);
        let rest = Writer::default().u16(0x0101).zeros(6).u64(stamp.unwrap_or(time)).bytes(&random[..8]).zeros(4).bytes(&about).zeros(4).0;
        let proof = hmac_md5(&own, &[&c.number, &rest]);
        ([&proof[..], &rest].concat(), hmac_md5(&own, &[&proof]))
    };
    let mut key = base;
    let mut sent = Vec::new();
    if c.flags & EXCHANGE != 0 && !user.is_empty() {
        key.copy_from_slice(&random[8..]);
        sent = key.to_vec();
        rc4(&base, &mut sent);
    }
    // One byte: nobody. Else nothing that an old server could take for an older kind of answer.
    let old = if user.is_empty() { Vec::from([0; 1]) } else { Vec::from([0; 24]) };
    let parts = [&old, &response, &domain, &name, &Vec::new(), &sent];
    let mut head = Writer::default().bytes(NAME).u32(3);
    let mut from = HEAD;
    for p in parts {
        let len = u16::try_from(p.len()).ok()?;
        head = head.u16(len).u16(len).u32(from as u32);
        from += p.len();
    }
    // No version, and room for the sum.
    let mut all = head.u32(c.flags & FLAGS).zeros(24).0;
    parts.iter().for_each(|p| all.extend_from_slice(p));
    if !user.is_empty() {
        let sum = hmac_md5(&key, &[hello, packet, &all]);
        all[HEAD - 16..HEAD].copy_from_slice(&sum);
    }
    Some((all, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of MS-NLMP 4.2.4: "User" of "Domain" with "Password".
    #[test]
    fn as_documented() {
        let secret = hash("Password");
        assert_eq!(secret, [0xa4, 0xf4, 0x9c, 0x40, 0x65, 0x10, 0xbd, 0xca, 0xb6, 0x82, 0x4e, 0xe7, 0xc3, 0x0f, 0xd8, 0x52]);
        let own = hmac_md5(&secret, &[&utf16("USER"), &utf16("Domain")]);
        assert_eq!(own, [0x0c, 0x86, 0x8a, 0x40, 0x3b, 0xfd, 0x7a, 0x93, 0xa3, 0x00, 0x1e, 0xf2, 0x2e, 0xf0, 0x2e, 0x3f]);
        let about = Writer::default().u16(2).u16(12).bytes(&utf16("Domain")).u16(1).u16(12).bytes(&utf16("Server")).zeros(4).0;
        let rest = Writer::default().u16(0x0101).zeros(6).u64(0).bytes(&[0xAA; 8]).zeros(4).bytes(&about).zeros(4).0;
        let proof = hmac_md5(&own, &[&[1, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef], &rest]);
        assert_eq!(proof, [0x68, 0xcd, 0x0a, 0xb8, 0x51, 0xe5, 0x1c, 0x96, 0xaa, 0xbc, 0x92, 0x7b, 0xeb, 0xef, 0x6a, 0x1c]);
        assert_eq!(hmac_md5(&own, &[&proof]), [0x8d, 0xe4, 0x0c, 0xca, 0xdb, 0xc1, 0x4a, 0x82, 0xf1, 0x5c, 0xb0, 0xad, 0x0d, 0xe9, 0x5c, 0xa3]);
    }

    fn challenge() -> Vec<u8> {
        let about = Writer::default().u16(1).u16(6).bytes(&utf16("NAS")).u16(STAMP).u16(8).u64(77).u16(NOTES).u16(4).u32(1).zeros(4).0;
        Writer::default().bytes(NAME).u32(2).zeros(8).u32(FLAGS).bytes(&[7; 8]).zeros(8).u16(about.len() as u16).u16(about.len() as u16).u32(48).bytes(&about).0
    }

    #[test]
    fn answers() {
        let packet = challenge();
        let who = Who { user: "WORK\\me".into(), secret: hash("x") };
        let (all, key) = answer(&who, &hello(), &packet, &core::array::from_fn(|i| i as u8), 5).unwrap();
        assert_eq!(key, core::array::from_fn(|i| 8 + i as u8));
        let (domain, name) = (utf16("WORK"), utf16("me"));
        assert!(all.windows(12).any(|w| *w == [domain.clone(), name.clone()].concat()) && all.len() > HEAD);
        // Nobody has neither a name nor a key.
        assert_eq!(answer(&Who::default(), &hello(), &packet, &[1; 24], 5).unwrap().1, [0; 16]);
    }

    #[test]
    fn nothing_makes_it_fall() {
        let (good, who) = (challenge(), Who { user: "me".into(), secret: [0; 16] });
        for i in 0..good.len() {
            let _ = answer(&who, &[], &good[..i], &[0; 24], 0);
            for b in 0..=255 {
                let mut bad = good.clone();
                bad[i] = b;
                let _ = answer(&who, &[], &bad, &[0; 24], 0);
            }
        }
    }
}
