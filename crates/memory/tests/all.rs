//! Every length up to 300 with every place of both sides within 32 bytes, against what single bytes give, and nothing beside it touched. Only on
//! ARM: scripts/arm-test.sh.
#![cfg(target_arch = "aarch64")]

use std::cmp::Ordering;

// So that they are linked.
use flyback_memory as _;

unsafe extern "C" {
    fn flyback_memcpy(to: *mut u8, from: *const u8, len: usize) -> *mut u8;
    fn flyback_memmove(to: *mut u8, from: *const u8, len: usize) -> *mut u8;
    fn flyback_memset(to: *mut u8, byte: i32, len: usize) -> *mut u8;
    fn flyback_memcmp(a: *const u8, b: *const u8, len: usize) -> i32;
}

const LENGTHS: usize = 300;
const PLACES: usize = 32;
/// With room before and behind what is tried.
const GUARD: usize = 160;
const SIZE: usize = GUARD + PLACES + LENGTHS + GUARD;

#[repr(align(64))]
struct Room([u8; SIZE]);

fn number(i: usize) -> u8 {
    (i * 7 + i / 251) as u8
}

fn filled(plus: usize) -> Room {
    Room(std::array::from_fn(|i| number(i + plus)))
}

fn all(mut each: impl FnMut(usize, usize, usize)) {
    for len in 0..=LENGTHS {
        for a in GUARD..GUARD + PLACES {
            (GUARD..GUARD + PLACES).for_each(|b| each(len, a, b));
        }
    }
}

#[test]
fn copies() {
    let (from, clean) = (filled(0), filled(1000));
    all(|len, a, b| {
        for copy in [flyback_memcpy, flyback_memmove] {
            let mut to = Room(clean.0);
            // SAFETY: both are inside, and they are two.
            let back = unsafe { copy(to.0.as_mut_ptr().add(b), from.0.as_ptr().add(a), len) };
            assert_eq!(back, to.0[b..].as_mut_ptr());
            let right = to.0[..b] == clean.0[..b] && to.0[b..b + len] == from.0[a..a + len] && to.0[b + len..] == clean.0[b + len..];
            assert!(right, "{len} bytes from {a} to {b}");
        }
    });
}

/// Both ways, by up to 31 bytes and by more: around the 64 bytes of a round and the 128 from where on there are rounds.
#[test]
fn moves_that_overlap() {
    let clean = filled(0);
    all(|len, a, b| {
        for far in [0, 33, 64, 97, 128] {
            for (from, to) in [(a, b + far), (a + far, b)] {
                if from.max(to) + len > SIZE {
                    continue;
                }
                let mut room = Room(clean.0);
                let start = room.0.as_mut_ptr();
                // SAFETY: both are inside.
                let back = unsafe { flyback_memmove(start.add(to), start.add(from), len) };
                assert_eq!(back, room.0[to..].as_mut_ptr());
                let right = room.0[..to] == clean.0[..to] && room.0[to..to + len] == clean.0[from..from + len] && room.0[to + len..] == clean.0[to + len..];
                assert!(right, "{len} bytes from {from} to {to}");
            }
        }
    });
}

#[test]
fn fills() {
    let clean = filled(0);
    for len in 0..=LENGTHS {
        for at in GUARD..GUARD + PLACES {
            // Only the lowest byte of the number counts.
            for byte in [0, 0xA5, 0x1FF, -1] {
                let mut to = Room(clean.0);
                // SAFETY: inside.
                let back = unsafe { flyback_memset(to.0.as_mut_ptr().add(at), byte, len) };
                assert_eq!(back, to.0[at..].as_mut_ptr());
                let right = to.0[..at] == clean.0[..at] && to.0[at..at + len].iter().all(|b| *b == byte as u8) && to.0[at + len..] == clean.0[at + len..];
                assert!(right, "{len} bytes at {at}");
            }
        }
    }
}

/// Equal ones between others, and the sign for one other byte, the upper half counted as large, with the opposite behind it.
#[test]
fn compares() {
    all(|len, a, b| {
        let (mut left, mut right) = (Room([1; SIZE]), Room([2; SIZE]));
        (0..len).for_each(|i| (left.0[a + i], right.0[b + i]) = (number(i), number(i)));
        // SAFETY: both are inside.
        let compare = |left: &Room, right: &Room| unsafe { flyback_memcmp(left.0.as_ptr().add(a), right.0.as_ptr().add(b), len) }.cmp(&0);
        assert_eq!(compare(&left, &right), Ordering::Equal, "{len} bytes at {a} and {b}");
        for at in [0, 7, 8, 15, 16, 23, 31, 32, len / 2, len.wrapping_sub(9), len.wrapping_sub(1)].into_iter().filter(|at| *at < len) {
            let old = (left.0[a + at..a + len].to_vec(), right.0[b + at..b + len].to_vec());
            for (x, y) in [(0x7F, 0x80), (0xFF, 0x01), (0, 1)] {
                (left.0[a + at], right.0[b + at]) = (x, y);
                if at + 1 < len {
                    (left.0[a + at + 1], right.0[b + at + 1]) = (y, x);
                }
                assert_eq!(compare(&left, &right), x.cmp(&y), "{len} bytes at {a} and {b}, other at {at}");
            }
            left.0[a + at..a + len].copy_from_slice(&old.0);
            right.0[b + at..b + len].copy_from_slice(&old.1);
        }
    });
}
