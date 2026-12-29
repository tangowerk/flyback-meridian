//! ChaCha20 of vendor/sunset/chacha, whose NEON half only exists on this processor: against RFC 8439 and the crate `chacha20`.

use alloc::vec::Vec;
use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use core::array::from_fn;

/// Ends the program if they differ; the hash is that of the text by the other crate.
pub fn run() -> u64 {
    rfc();
    let mut seed = 1u64;
    let mut random = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as usize
    };
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for i in 0..3000 {
        // All short lengths, then any, from any address.
        let (len, from) = (if i < 1100 { i } else { random() % 20_000 }, random() % 64);
        let (key, nonce): ([u8; 32], [u8; 12]) = (from_fn(|_| random() as u8), from_fn(|_| random() as u8));
        let counter = if i % 3 == 0 { 0 } else { random() as u32 >> 1 };
        let mut ours: Vec<u8> = (0..from + len).map(|_| random() as u8).collect();
        let mut theirs = ours.clone();
        sunset_chacha::apply(&key, &nonce, counter, &mut ours[from..]);
        let mut c = ChaCha20::new((&key).into(), (&nonce).into());
        c.seek(counter as u64 * 64);
        c.apply_keystream(&mut theirs[from..]);
        assert!(ours == theirs, "{len} bytes at {from} from block {counter}");
        theirs.iter().for_each(|b| hash = (hash ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    }
    hash
}

fn rfc() {
    let key = from_fn(|i| i as u8);
    // 2.3.2: one block of the stream.
    let mut block = [0; 64];
    sunset_chacha::apply(&key, &[0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0], 1, &mut block);
    assert_eq!(block, [
        0x10, 0xf1, 0xe7, 0xe4, 0xd1, 0x3b, 0x59, 0x15, 0x50, 0x0f, 0xdd, 0x1f, 0xa3, 0x20, 0x71, 0xc4, 0xc7, 0xd1, 0xf4, 0xc7, 0x33, 0xc0, 0x68, 0x03, 0x04, 0x22, 0xaa, 0x9a, 0xc3, 0xd4, 0x6c, 0x4e,
        0xd2, 0x82, 0x64, 0x46, 0x07, 0x9f, 0xaa, 0x09, 0x14, 0xc2, 0xd7, 0x05, 0xd9, 0x8b, 0x02, 0xa2, 0xb5, 0x12, 0x9c, 0xd1, 0xde, 0x16, 0x4e, 0xb9, 0xcb, 0xd0, 0x83, 0xe8, 0xa2, 0x50, 0x3c, 0x4e,
    ]);
    // 2.4.2: a text of 114 bytes.
    let mut text = *b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    sunset_chacha::apply(&key, &[0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0], 1, &mut text);
    assert_eq!(text[..16], [0x6e, 0x2e, 0x35, 0x9a, 0x25, 0x68, 0xf9, 0x80, 0x41, 0xba, 0x07, 0x28, 0xdd, 0x0d, 0x69, 0x81]);
    assert_eq!(text[112..], [0x87, 0x4d]);
}
