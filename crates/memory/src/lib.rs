//! `memcpy`, `memmove`, `memset` and `memcmp` for the Pi's processor. Those that come with Rust for a target without an operating system go by
//! 8 bytes, and by single ones where the two places don't lie alike: 1.4 GB/s instead of 3 to 9.
//!
//! The compiler calls them by their names, so a program only has to have this crate in it: `use flyback_memory as _;`. On a PC there is nothing here.
//!
//! They read and write at any address, so only memory will do that is mapped as such, not as a device, and not before the MMU is on: up to there
//! main.rs has nothing to copy.
#![no_std]

// Up to 128 bytes everything is read before anything is written, from the front and from the back, where both may overlap: that also does for
// `memmove`. Beyond that 64 bytes at a time to places that are multiples of 16, and what is left once more from the back.
#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(
    r#"
.section .text.memory, "ax"
.balign 64
.global flyback_memmove
flyback_memmove:
    sub     x6, x0, x1
    cmp     x2, #128
    ccmp    x6, x2, #2, hi              // far enough behind it, or before it, which is a large number here
    b.lo    10f
    sub     x6, x1, x0
    cmp     x2, #128
    ccmp    x6, x2, #2, hi
    b.lo    20f

.global flyback_memcpy
flyback_memcpy:
    add     x4, x1, x2
    add     x5, x0, x2
    cmp     x2, #16
    b.lo    4f
    cmp     x2, #128
    b.hi    8f
    ldr     q0, [x1]
    ldr     q1, [x4, #-16]
    cmp     x2, #32
    b.hi    1f
    str     q0, [x0]
    str     q1, [x5, #-16]
    ret
1:  ldr     q2, [x1, #16]
    ldr     q3, [x4, #-32]
    cmp     x2, #64
    b.hi    2f
    str     q0, [x0]
    str     q2, [x0, #16]
    str     q3, [x5, #-32]
    str     q1, [x5, #-16]
    ret
2:  ldp     q4, q5, [x1, #32]
    ldp     q6, q7, [x4, #-64]
    stp     q0, q2, [x0]
    stp     q4, q5, [x0, #32]
    stp     q6, q7, [x5, #-64]
    stp     q3, q1, [x5, #-32]
    ret

4:  tbz     x2, #3, 5f
    ldr     x6, [x1]
    ldr     x7, [x4, #-8]
    str     x6, [x0]
    str     x7, [x5, #-8]
    ret
5:  tbz     x2, #2, 6f
    ldr     w6, [x1]
    ldr     w7, [x4, #-4]
    str     w6, [x0]
    str     w7, [x5, #-4]
    ret
6:  cbz     x2, 7f
    ldrb    w6, [x1]                    // 1 to 3: the first, the middle one, the last
    lsr     x3, x2, #1
    ldrb    w7, [x1, x3]
    ldrb    w8, [x4, #-1]
    strb    w6, [x0]
    strb    w7, [x0, x3]
    strb    w8, [x5, #-1]
7:  ret

    .balign 16
8:  ldr     q0, [x1]
    str     q0, [x0]
    and     x6, x0, #15
    mov     x7, #16
    sub     x6, x7, x6
    add     x1, x1, x6
    add     x3, x0, x6
    sub     x2, x2, x6
    subs    x2, x2, #64
    .balign 16
9:  ldp     q0, q1, [x1]
    ldp     q2, q3, [x1, #32]
    add     x1, x1, #64
    stp     q0, q1, [x3]
    stp     q2, q3, [x3, #32]
    add     x3, x3, #64
    subs    x2, x2, #64
    b.hs    9b
    ldp     q0, q1, [x4, #-64]
    ldp     q2, q3, [x4, #-32]
    stp     q0, q1, [x5, #-64]
    stp     q2, q3, [x5, #-32]
    ret

// They overlap, and the target lies behind: from the back. The first 64 bytes are read before anything is written.
10: ldp     q4, q5, [x1]
    ldp     q6, q7, [x1, #32]
    add     x4, x1, x2
    add     x5, x0, x2
    sub     x2, x2, #64
11: ldp     q0, q1, [x4, #-32]
    ldp     q2, q3, [x4, #-64]
    sub     x4, x4, #64
    stp     q0, q1, [x5, #-32]
    stp     q2, q3, [x5, #-64]
    sub     x5, x5, #64
    subs    x2, x2, #64
    b.hi    11b
    stp     q4, q5, [x0]
    stp     q6, q7, [x0, #32]
    ret

// The target lies before it: from the front, and the last 64 bytes are read first.
20: add     x4, x1, x2
    add     x5, x0, x2
    ldp     q4, q5, [x4, #-64]
    ldp     q6, q7, [x4, #-32]
    mov     x3, x0
    sub     x2, x2, #64
21: ldp     q0, q1, [x1]
    ldp     q2, q3, [x1, #32]
    add     x1, x1, #64
    stp     q0, q1, [x3]
    stp     q2, q3, [x3, #32]
    add     x3, x3, #64
    subs    x2, x2, #64
    b.hi    21b
    stp     q4, q5, [x5, #-64]
    stp     q6, q7, [x5, #-32]
    ret

.balign 64
.global flyback_memset
flyback_memset:
    dup     v0.16b, w1
    add     x5, x0, x2
    cmp     x2, #16
    b.lo    3f
    str     q0, [x0]
    str     q0, [x5, #-16]
    cmp     x2, #32
    b.ls    2f
    and     x3, x0, #-16
    add     x3, x3, #16
    sub     x2, x5, x3                  // from a multiple of 16 on
    subs    x2, x2, #64
    b.lo    4f
1:  stp     q0, q0, [x3]
    stp     q0, q0, [x3, #32]
    add     x3, x3, #64
    subs    x2, x2, #64
    b.hs    1b
4:  tbz     x2, #5, 5f
    stp     q0, q0, [x3], #32
5:  tbz     x2, #4, 2f
    str     q0, [x3]
2:  ret
3:  tbz     x2, #3, 6f
    str     d0, [x0]
    str     d0, [x5, #-8]
    ret
6:  tbz     x2, #2, 7f
    str     s0, [x0]
    str     s0, [x5, #-4]
    ret
7:  cbz     x2, 2b
    strb    w1, [x0]
    strb    w1, [x5, #-1]
    tbz     x2, #1, 2b
    strb    w1, [x0, #1]
    ret

.balign 64
.global flyback_memcmp
flyback_memcmp:
    subs    x2, x2, #32
    b.lo    2f
1:  ldp     x3, x4, [x0], #16
    ldp     x5, x6, [x1], #16
    cmp     x3, x5
    ccmp    x4, x6, #0, eq
    b.ne    8f
    ldp     x3, x4, [x0], #16
    ldp     x5, x6, [x1], #16
    cmp     x3, x5
    ccmp    x4, x6, #0, eq
    b.ne    8f
    subs    x2, x2, #32
    b.hs    1b
2:  add     x2, x2, #32
3:  subs    x2, x2, #8
    b.lo    4f
    ldr     x3, [x0], #8
    ldr     x5, [x1], #8
    cmp     x3, x5
    b.eq    3b
    b       9f
4:  adds    x2, x2, #8
    b.eq    6f
5:  ldrb    w3, [x0], #1
    ldrb    w5, [x1], #1
    subs    w3, w3, w5
    b.ne    7f
    subs    x2, x2, #1
    b.ne    5b
6:  mov     w0, #0
    ret
7:  mov     w0, w3
    ret
8:  cmp     x3, x5                      // which of the two words it is
    csel    x3, x3, x4, ne
    csel    x5, x5, x6, ne
9:  rev     x3, x3                      // the first byte counts most
    rev     x5, x5
    cmp     x3, x5
    cset    w0, ne
    cneg    w0, w0, lo
    ret
"#
);

// The names that the compiler calls. On Linux for ARM they have others: there tests/all.rs tries them beside those of its library.
#[cfg(all(target_arch = "aarch64", target_os = "none"))]
core::arch::global_asm!(
    ".global memmove, memcpy, memset, memcmp, bcmp",
    ".set memmove, flyback_memmove",
    ".set memcpy, flyback_memcpy",
    ".set memset, flyback_memset",
    ".set memcmp, flyback_memcmp",
    ".set bcmp, flyback_memcmp",
);

/// Pixels as their bytes, on a computer whose lowest byte comes first: blue, green, red and one more.
#[cfg(target_endian = "little")]
pub fn bytes(words: &mut [u32]) -> &mut [u8] {
    // SAFETY: the same memory, borrowed as long; any bytes are a number, and bytes lie well anywhere.
    unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), words.len() * 4) }
}

/// Tries all of them, at all places and in all lengths that take another way, against what single bytes give. Panics if one is wrong. For
/// crates/emu-check/bare, which runs on the Pi's kind of processor.
pub fn check(room: &mut [u8; 2048]) {
    let number = |i: usize| (i * 7 + i / 251) as u8 | 1;
    let lengths = || (0..200).chain([255, 256, 257, 300, 511, 512, 513, 640, 700]);
    let fill = |room: &mut [u8; 2048]| room.iter_mut().enumerate().for_each(|(i, b)| *b = core::hint::black_box(number(i)));
    for len in lengths() {
        for at in (0..17).chain([31, 63]) {
            // Into another place, and both ways into one that it overlaps with.
            for (from, to) in [(at, 1024 + 5), (3, 1024 + at), (at, at + 1), (at + 1, at), (at, at + 15), (at + 17, at), (at, at + 64), (at + 100, at), (at, at + 130), (at + 130, at)] {
                fill(room);
                room.copy_within(core::hint::black_box(from..from + len), to);
                let right = room.iter().enumerate().all(|(i, b)| *b == if (to..to + len).contains(&i) { number(i - to + from) } else { number(i) });
                assert!(right, "move {len} from {from} to {to}");
            }
            fill(room);
            let (a, b) = room.split_at_mut(1024);
            b[at..at + len].copy_from_slice(core::hint::black_box(&a[9..9 + len]));
            assert!(b[at..at + len].iter().zip(&a[9..]).all(|(x, y)| x == y) && b[at + len] == number(1024 + at + len), "copy {len} to {at}");
            let equal = |a: &[u8], b: &[u8]| core::hint::black_box(a).cmp(core::hint::black_box(b));
            assert!(equal(&b[at..at + len], &a[9..9 + len]).is_eq(), "compare {len} at {at}");
            for wrong in [0, 7, 8, 15, 16, 31, 40, len.wrapping_sub(1)].into_iter().filter(|w| *w < len) {
                for new in [0, 255] {
                    let old = core::mem::replace(&mut b[at + wrong], new);
                    let want = new.cmp(&a[9 + wrong]);
                    // What comes behind it says the opposite.
                    let next = b[at + wrong + 1];
                    if wrong + 1 < len {
                        b[at + wrong + 1] = 255 - new;
                    }
                    assert!(equal(&b[at..at + len], &a[9..9 + len]) == want, "compare {len} at {at}, other at {wrong}");
                    (b[at + wrong], b[at + wrong + 1]) = (old, next);
                }
            }
            b[at..at + len].fill(core::hint::black_box(0xA4));
            let right = b.iter().enumerate().all(|(i, x)| *x == if (at..at + len).contains(&i) { 0xA4 } else { number(1024 + i) });
            assert!(right, "fill {len} at {at}");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blue_comes_first() {
        let mut words = [0x0403_0201, 0x0807_0605];
        assert_eq!(super::bytes(&mut words), [1, 2, 3, 4, 5, 6, 7, 8]);
        super::bytes(&mut words)[4] = 9;
        assert_eq!(words[1], 0x0807_0609);
    }

    /// Here with the memory functions of the PC: that what it wants is right.
    #[test]
    fn the_check_is_right() {
        super::check(&mut [0; 2048]);
    }
}
