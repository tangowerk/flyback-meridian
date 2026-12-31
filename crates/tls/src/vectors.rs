//! What ring calculates for us is what OpenSSL calculates: tests/vectors/make.sh. scripts/arm-test.sh runs this with the code that the Pi takes.
#![allow(deprecated)]

use crate::{noise, provider::provider};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::digest::{self, digest};
use rustls::{NamedGroup, SignatureScheme};
use std::{format, string::String, vec, vec::Vec};

const KNOWN: &str = include_str!("../tests/vectors/known.txt");

fn known(kind: &str) -> impl Iterator<Item = (&'static str, Vec<Vec<u8>>)> {
    let bytes = |hex: &str| hex.as_bytes().chunks(2).map(|two| u8::from_str_radix(str::from_utf8(two).unwrap(), 16).unwrap()).collect();
    KNOWN.lines().filter_map(move |line| {
        let mut words = line.strip_prefix(kind)?.split_whitespace();
        Some((words.next()?, words.map(bytes).collect()))
    })
}

fn sum(name: &str) -> Vec<u8> {
    known("sum ").find(|(n, _)| *n == name).unwrap().1.remove(0)
}

/// As in sums.py.
fn lengths() -> impl Iterator<Item = usize> {
    (0..1100).chain([4096, 16383, 16384, 16401])
}

fn data() -> Vec<u8> {
    (0..1usize << 16).map(|i| (i * 7 + (i >> 8)) as u8).collect()
}

#[test]
fn ciphers() {
    let data = data();
    for (name, algorithm) in [("CHACHA20_POLY1305", &aead::CHACHA20_POLY1305), ("AES_128_GCM", &aead::AES_128_GCM), ("AES_256_GCM", &aead::AES_256_GCM)] {
        let key = LessSafeKey::new(UnboundKey::new(algorithm, &data[1..1 + algorithm.key_len()]).unwrap());
        let mut all = digest::Context::new(&digest::SHA256);
        for n in lengths() {
            let nonce = || Nonce::assume_unique_for_key(core::array::from_fn(|i| n.to_le_bytes().get(i).copied().unwrap_or(0)));
            let (aad, plain) = (Aad::from(&data[..n % 40]), &data[n % 9..n % 9 + n]);
            let mut text = plain.to_vec();
            key.seal_in_place_append_tag(nonce(), aad, &mut text).unwrap();
            all.update(&text);
            let mut bent = text.clone();
            bent[n * 31 % (n + 16)] ^= 0x40;
            assert!(key.open_in_place(nonce(), aad, &mut bent).is_err(), "{name}, {n}");
            assert!(key.open_in_place(nonce(), aad, &mut text.clone()[..n + 15]).is_err(), "{name}, {n}");
            assert!(key.open_in_place(nonce(), Aad::from(b"another"), &mut text.clone()).is_err(), "{name}, {n}");
            assert!(key.open_in_place(nonce(), aad, &mut text).unwrap() == plain, "{name}, {n}");
        }
        assert_eq!(all.finish().as_ref(), sum(name), "{name}");
    }
}

#[test]
fn hashes() {
    let data = data();
    for (name, algorithm) in [("SHA256", &digest::SHA256), ("SHA384", &digest::SHA384), ("SHA512", &digest::SHA512)] {
        let mut all = digest::Context::new(&digest::SHA256);
        lengths().for_each(|n| all.update(digest(algorithm, &data[n % 9..n % 9 + n]).as_ref()));
        assert_eq!(all.finish().as_ref(), sum(name), "{name}");
    }
}

/// Through the list that judges certificates and greetings.
#[test]
fn signatures() {
    let all = provider().signature_verification_algorithms;
    let mut seen = Vec::new();
    for (name, parts) in known("sign ") {
        let [key, signature] = &parts[..] else { panic!("{name}") };
        let (scheme, algorithms) = all.mapping.iter().find(|(scheme, _)| format!("{scheme:?}") == name).unwrap();
        let good = |key: &[u8], message: &[u8], signature: &[u8]| algorithms[0].verify_signature(key, message, signature).is_ok();
        let short = name.starts_with("RSA") && signature.len() < 256;
        assert_eq!(good(key, b"luneo-beam", signature), !short, "{name}, {} bytes", signature.len());
        assert!(!good(key, b"luneo-beaM", signature) && !good(key, b"luneo-beam", &signature[1..]) && !good(&key[1..], b"luneo-beam", signature));
        for at in [0, signature.len() / 2, signature.len() - 1] {
            let mut bent = signature.clone();
            bent[at] ^= 1;
            assert!(!good(key, b"luneo-beam", &bent), "{name}, byte {at}");
        }
        seen.push(*scheme);
    }
    // Every one that we offer has been here, and none with SHA-1 is offered.
    assert!(all.supported_schemes().iter().all(|s| seen.contains(s) && !matches!(s, SignatureScheme::RSA_PKCS1_SHA1 | SignatureScheme::ECDSA_SHA1_Legacy)));
}

#[test]
fn shared_secrets() {
    for ((name, parts), algorithm) in known("agree ").zip([&agreement::X25519, &agreement::ECDH_P256, &agreement::ECDH_P384]) {
        let [ours, theirs, secret] = &parts[..] else { panic!("{name}") };
        let key = EphemeralPrivateKey::generate(algorithm, &ring::test::rand::FixedSliceRandom { bytes: ours }).unwrap();
        assert!(agree_ephemeral(key, &UnparsedPublicKey::new(algorithm, theirs), |s| s == secret).unwrap(), "{name}");
    }
}

/// Points that aren't on the curve, or that make a secret that everybody knows.
#[test]
fn made_up_points() {
    noise::stir(&[3; 32]);
    let provider = provider();
    assert_eq!(provider.kx_groups.iter().map(|g| g.name()).collect::<Vec<_>>(), [NamedGroup::X25519, NamedGroup::secp256r1, NamedGroup::secp384r1]);
    for group in provider.kx_groups {
        let start = || group.start().unwrap();
        let (a, b) = (start(), start());
        let (ours, theirs) = (b.pub_key().to_vec(), a.pub_key().to_vec());
        assert_ne!(ours, theirs);
        assert_eq!(a.complete(&ours).unwrap().secret_bytes(), b.complete(&theirs).unwrap().secret_bytes());
        let mut wrong = vec![vec![0; ours.len()], ours[1..].to_vec(), vec![]];
        if group.name() == NamedGroup::X25519 {
            // The points of small order.
            wrong.push([&[1][..], &[0; 31]].concat());
            wrong.push([&[0xEC][..], &[0xFF; 30], &[0x7F]].concat());
        } else {
            let mut bent = ours.clone();
            *bent.last_mut().unwrap() ^= 1;
            let infinity = vec![0];
            wrong.extend([bent, infinity, [&[4][..], &vec![0; ours.len() - 1]].concat()]);
        }
        for point in wrong {
            assert!(start().complete(&point).is_err(), "{:?}: {point:?}", group.name());
        }
    }
}

/// ChaCha20 comes first, and everything on offer has keys that nobody can find out later (ECDHE).
#[test]
fn the_offer() {
    let names: Vec<String> = provider().cipher_suites.iter().map(|s| format!("{:?}", s.suite())).collect();
    assert_eq!(names.len(), 9);
    assert!(names[0] == "TLS13_CHACHA20_POLY1305_SHA256" && names.iter().all(|n| n.starts_with("TLS13_") || n.starts_with("TLS_ECDHE_")), "{names:?}");
}
