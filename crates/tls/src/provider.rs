//! The cryptography behind rustls: ring. What it may do is said here and not left to rustls, whose own order changes with its versions (0.23.48 put
//! P-384 first: slow, and most servers then ask for another curve, which costs one more way there and back).
//!
//! What was closed here by hand before ring does by itself: no RSA under 2048 bits, and no shared secret of zeros (RFC 8446, 7.4.2).

use alloc::vec;
use rustls::crypto::ring::{self, cipher_suite::*, kx_group::*};
use rustls::crypto::{CryptoProvider, GetRandomFailed, SecureRandom};

use crate::noise;

pub fn provider() -> CryptoProvider {
    // Only as it has no curves against computers of the future, says rustls: ring has none.
    #[allow(deprecated)]
    let usual = ring::default_provider();
    CryptoProvider {
        // The Pi 4 has no instructions for AES: there ChaCha20 needs less than half the time.
        cipher_suites: vec![
            TLS13_CHACHA20_POLY1305_SHA256,
            TLS13_AES_128_GCM_SHA256,
            TLS13_AES_256_GCM_SHA384,
            TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
            TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        ],
        // The first one goes out with the greeting.
        kx_groups: vec![X25519, SECP256R1, SECP384R1],
        secure_random: &Noise,
        ..usual
    }
}

#[derive(Debug)]
struct Noise;

impl SecureRandom for Noise {
    fn fill(&self, out: &mut [u8]) -> Result<(), GetRandomFailed> {
        if noise::fill(out) { Ok(()) } else { Err(GetRandomFailed) }
    }
}
