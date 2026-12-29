//! Against the `chacha20` crate, and the numbers of RFC 8439.

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};

#[test]
fn rfc8439() {
    // 2.3.2
    let key = std::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let mut block = [0; 64];
    sunset_chacha::apply(&key, &nonce, 1, &mut block);
    let first = [0x10, 0xf1, 0xe7, 0xe4, 0xd1, 0x3b, 0x59, 0x15];
    let last = [0xa2, 0x50, 0x3c, 0x4e];
    assert_eq!((&block[..8], &block[60..]), (&first[..], &last[..]));
}

/// All lengths around the limits of blocks, and counters from the first to where they wrap.
#[test]
fn as_the_other() {
    let mut seed = 1u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    for len in (0..1100).chain([4095, 4096, 4097, 32768, 35000]) {
        let key = std::array::from_fn(|_| random());
        let nonce = std::array::from_fn(|_| random());
        let counter = [0, 1, 2, 77, 0x7FFF_FFFF, 0xFFFF_0000][len % 6];
        let mut data: Vec<u8> = (0..len).map(|_| random()).collect();
        let mut other = data.clone();
        sunset_chacha::apply(&key, &nonce, counter, &mut data);
        let mut c = ChaCha20::new((&key).into(), (&nonce).into());
        c.seek(counter as u64 * 64);
        c.apply_keystream(&mut other);
        assert!(data == other, "{len} bytes from block {counter}");
    }
}

#[test]
fn wraps() {
    let (key, nonce) = ([1; 32], [2; 12]);
    let mut all = [0; 64 * 8];
    sunset_chacha::apply(&key, &nonce, u32::MAX - 2, &mut all);
    for (i, part) in all.chunks(64).enumerate() {
        let mut one = [0; 64];
        sunset_chacha::apply(&key, &nonce, (u32::MAX - 2).wrapping_add(i as u32), &mut one);
        assert_eq!(part, one, "block {i}");
    }
}
