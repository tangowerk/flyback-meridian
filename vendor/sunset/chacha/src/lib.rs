//! ChaCha20 (RFC 8439), four blocks at a time.
//!
//! Every word of the state is a vector of four, one for each block: NEON on
//! aarch64, elsewhere plain arrays, which some compilers turn into vectors. It is
//! a crate of its own so that it can be optimised for speed in a build that is
//! otherwise optimised for size.
//!
//! No secret decides about a branch or an index, as in every ChaCha20.
#![no_std]
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

use zeroize::Zeroize;

const BLOCK: usize = 64;
/// Blocks at a time.
const WIDE: usize = 4;

#[cfg(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little"))]
mod neon;
#[cfg(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little"))]
use neon::Word;

#[cfg(not(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little")))]
mod plain;
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon", target_endian = "little")))]
use plain::Word;

/// `to += with; turned = (turned ^ to) <<< BY`
#[inline(always)]
fn step<const BY: i32>(s: &mut [Word; 16], to: usize, with: usize, turned: usize) {
    s[to] = s[to].add(s[with]);
    s[turned] = s[turned].xor(s[to]).turn::<BY>();
}

#[inline(always)]
fn quarters(s: &mut [Word; 16], of: [[usize; 4]; 4]) {
    // All four together: they don't wait for each other.
    of.iter().for_each(|&[a, b, _, d]| step::<16>(s, a, b, d));
    of.iter().for_each(|&[_, b, c, d]| step::<12>(s, c, d, b));
    of.iter().for_each(|&[a, b, _, d]| step::<8>(s, a, b, d));
    of.iter().for_each(|&[_, b, c, d]| step::<7>(s, c, d, b));
}

/// XORs the key stream from block `counter` on over `data`.
///
/// The stream starts with the beginning of a block and may end anywhere. The
/// counter wraps after 256 GB.
#[inline(never)]
pub fn apply(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    let mut start = [0u32; 16];
    let words = b"expand 32-byte k".chunks_exact(4).chain(key.chunks_exact(4));
    for (w, b) in start.iter_mut().zip(words) {
        *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }
    start[12] = counter;
    for (w, b) in start[13..].iter_mut().zip(nonce.chunks_exact(4)) {
        *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }

    let (chunks, rest) = data.as_chunks_mut::<{ WIDE * BLOCK }>();
    for chunk in chunks {
        blocks(&start, chunk);
        start[12] = start[12].wrapping_add(WIDE as u32);
    }
    if !rest.is_empty() {
        let mut last = [0; WIDE * BLOCK];
        blocks(&start, &mut last);
        rest.iter_mut().zip(&last).for_each(|(d, k)| *d ^= k);
        last.zeroize();
    }
    start.zeroize();
}

/// XORs four blocks of key stream over `data`.
#[inline(always)]
fn blocks(start: &[u32; 16], data: &mut [u8; WIDE * BLOCK]) {
    let mut first = start.map(Word::all);
    first[12] = first[12].add(Word::COUNT);
    let mut s = first;
    for _ in 0..10 {
        quarters(&mut s, [[0, 4, 8, 12], [1, 5, 9, 13], [2, 6, 10, 14], [3, 7, 11, 15]]);
        quarters(&mut s, [[0, 5, 10, 15], [1, 6, 11, 12], [2, 7, 8, 13], [3, 4, 9, 14]]);
    }
    // From one vector per word to one per block, for each quarter of them.
    let of = [0, 4, 8, 12].map(|at| Word::across([0, 1, 2, 3].map(|i| s[at + i].add(first[at + i]))));
    for (block, data) in data.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
        Word::over([of[0][block], of[1][block], of[2][block], of[3][block]], data);
    }
}
