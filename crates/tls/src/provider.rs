//! The cryptography behind rustls: RustCrypto's, in pure Rust, whose parts SSH has in the kernel already. `rustls_rustcrypto` puts them together;
//! it is a pre-release that nobody has audited. What it leaves open is closed here:
//!
//! - keys of RSA under 2048 bits are no keys any more,
//! - a shared secret of zeros (X25519 with a made-up point) ends the greeting, as RFC 8446, 7.4.2 wants it,
//! - ChaCha20 for TLS 1.2 is left out: it calculates with the length of a record that may be shorter than its seal. Whoever has it has AES as well.
//!
//! To take another provider: `base`.

use alloc::{boxed::Box, vec::Vec};
use rustls::crypto::{ActiveKeyExchange, CryptoProvider, GetRandomFailed, SecureRandom, SharedSecret, SupportedKxGroup, WebPkiSupportedAlgorithms};
use rustls::pki_types::{AlgorithmIdentifier, InvalidSignature, SignatureVerificationAlgorithm, alg_id};
use rustls::{CipherSuite, Error, NamedGroup, PeerMisbehaved, SignatureScheme};

use crate::noise;

fn base() -> CryptoProvider {
    rustls_rustcrypto::provider()
}

const LEAST_RSA_BITS: usize = 2048;

pub fn provider() -> CryptoProvider {
    let mut provider = base();
    provider.cipher_suites.retain(|s| !matches!(s.suite(), CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256));
    let checked: Vec<_> = provider.kx_groups.iter().map(|group| &*Box::leak(Box::new(Checked(*group))) as &dyn SupportedKxGroup).collect();
    CryptoProvider { kx_groups: checked, signature_verification_algorithms: algorithms(provider.signature_verification_algorithms), secure_random: &Noise, ..provider }
}

#[derive(Debug)]
struct Noise;

impl SecureRandom for Noise {
    fn fill(&self, out: &mut [u8]) -> Result<(), GetRandomFailed> {
        if noise::fill(out) { Ok(()) } else { Err(GetRandomFailed) }
    }
}

#[derive(Debug)]
struct Checked(&'static dyn SupportedKxGroup);

struct Exchange(Box<dyn ActiveKeyExchange>);

impl SupportedKxGroup for Checked {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        Ok(Box::new(Exchange(self.0.start()?)))
    }

    fn name(&self) -> NamedGroup {
        self.0.name()
    }
}

impl ActiveKeyExchange for Exchange {
    fn complete(self: Box<Self>, theirs: &[u8]) -> Result<SharedSecret, Error> {
        let secret = self.0.complete(theirs)?;
        if secret.secret_bytes().iter().fold(0, |all, b| all | b) == 0 {
            return Err(PeerMisbehaved::InvalidKeyShare.into());
        }
        Ok(secret)
    }

    fn pub_key(&self) -> &[u8] {
        self.0.pub_key()
    }

    fn group(&self) -> NamedGroup {
        self.0.group()
    }
}

/// The same algorithm, but not for keys of RSA that are too short.
#[derive(Debug)]
struct Long(&'static dyn SignatureVerificationAlgorithm);

impl SignatureVerificationAlgorithm for Long {
    fn verify_signature(&self, key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
        if rsa_bits(key).is_none_or(|bits| bits < LEAST_RSA_BITS) {
            return Err(InvalidSignature);
        }
        self.0.verify_signature(key, message, signature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.0.public_key_alg_id()
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.0.signature_alg_id()
    }
}

/// Of the modulus in a PKCS #1 key: SEQUENCE { INTEGER modulus, INTEGER exponent }.
fn rsa_bits(key: &[u8]) -> Option<usize> {
    fn open(der: &[u8], kind: u8) -> Option<&[u8]> {
        let (&[tag, short], rest) = der.split_first_chunk()?;
        let (len, rest) = match short {
            0..=0x7F => (short as usize, rest),
            0x81 | 0x82 => {
                let (len, rest) = rest.split_at_checked(short as usize & 3)?;
                (len.iter().fold(0, |n, b| n << 8 | *b as usize), rest)
            }
            _ => return None,
        };
        if tag == kind { rest.get(..len) } else { None }
    }
    let number = open(open(key, 0x30)?, 2)?;
    let first = number.iter().position(|b| *b != 0)?;
    Some((number.len() - first) * 8 - number[first].leading_zeros() as usize)
}

/// They live as long as the program, like those they are made of.
fn algorithms(all: WebPkiSupportedAlgorithms) -> WebPkiSupportedAlgorithms {
    type One = &'static dyn SignatureVerificationAlgorithm;
    let long = |one: &One| -> One { if one.public_key_alg_id() == alg_id::RSA_ENCRYPTION { Box::leak(Box::new(Long(*one))) } else { *one } };
    let mapping: Vec<(SignatureScheme, &'static [One])> = all.mapping.iter().map(|(scheme, some)| (*scheme, &*some.iter().map(long).collect::<Vec<_>>().leak())).collect();
    WebPkiSupportedAlgorithms { all: all.all.iter().map(long).collect::<Vec<_>>().leak(), mapping: mapping.leak() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn key(bits: usize) -> Vec<u8> {
        let mut number = vec![0xFF; bits.div_ceil(8)];
        number[0] >>= (8 - bits % 8) % 8;
        if number[0] >= 0x80 {
            number.insert(0, 0);
        }
        let inside = [&[2, 0x82, (number.len() >> 8) as u8, number.len() as u8][..], &number, &[2, 3, 1, 0, 1]].concat();
        [&[0x30, 0x82, (inside.len() >> 8) as u8, inside.len() as u8][..], &inside].concat()
    }

    #[test]
    fn counts_the_bits_of_a_key() {
        for bits in [1024, 1025, 2047, 2048, 3072, 4096] {
            let key = key(bits);
            assert_eq!(rsa_bits(&key), Some(bits));
            (0..key.len() - 5).for_each(|n| _ = rsa_bits(&key[..n]));
        }
        assert_eq!((rsa_bits(&[]), rsa_bits(&[0x30, 2, 2, 0])), (None, None));
    }

    #[test]
    fn a_secret_of_zeros_is_none() {
        noise::stir(&[3; 32]);
        for group in provider().kx_groups {
            let zeros = vec![0; group.start().unwrap().pub_key().len()];
            assert!(group.start().unwrap().complete(&zeros).is_err(), "{:?}", group.name());
            let (a, b) = (group.start().unwrap(), group.start().unwrap());
            let theirs = a.pub_key().to_vec();
            let ours = b.pub_key().to_vec();
            assert_eq!(a.complete(&ours).unwrap().secret_bytes(), b.complete(&theirs).unwrap().secret_bytes());
        }
    }
}
