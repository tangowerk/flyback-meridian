//! Numbers of 1, 2 and 4 bytes at any place in memory.
//!
//! The kernel's compiler must not assume that numbers may lie anywhere (before the memory map is on they mayn't), so it puts each together
//! from single bytes. Here the map is on, always: one instruction does it.

/// S: 0 to 2.
#[inline(always)]
pub(crate) fn get<const S: u8>(mem: &[u8], at: usize) -> Option<u32> {
    if at + (1 << S) > mem.len() {
        return None;
    }
    #[cfg(target_arch = "aarch64")]
    #[expect(unsafe_code, reason = "see above")]
    // SAFETY: within the slice, as was just asked, and it is ordinary memory.
    unsafe {
        use core::arch::asm;
        let from = mem.as_ptr().add(at);
        let value: u32;
        match S {
            0 => return Some(*from as u32),
            1 => asm!("ldrh {v:w}, [{p}]", v = out(reg) value, p = in(reg) from, options(pure, readonly, nostack, preserves_flags)),
            _ => asm!("ldr {v:w}, [{p}]", v = out(reg) value, p = in(reg) from, options(pure, readonly, nostack, preserves_flags)),
        }
        Some(value)
    }
    #[cfg(not(target_arch = "aarch64"))]
    Some(match S {
        0 => mem[at] as u32,
        1 => u16::from_le_bytes([mem[at], mem[at + 1]]) as u32,
        _ => u32::from_le_bytes([mem[at], mem[at + 1], mem[at + 2], mem[at + 3]]),
    })
}

#[inline(always)]
pub(crate) fn put<const S: u8>(mem: &mut [u8], at: usize, value: u32) -> Option<()> {
    if at + (1 << S) > mem.len() {
        return None;
    }
    #[cfg(target_arch = "aarch64")]
    #[expect(unsafe_code, reason = "see above")]
    // SAFETY: within the slice, as was just asked, and it is ordinary memory.
    unsafe {
        use core::arch::asm;
        let to = mem.as_mut_ptr().add(at);
        match S {
            0 => *to = value as u8,
            1 => asm!("strh {v:w}, [{p}]", v = in(reg) value, p = in(reg) to, options(nostack, preserves_flags)),
            _ => asm!("str {v:w}, [{p}]", v = in(reg) value, p = in(reg) to, options(nostack, preserves_flags)),
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    match S {
        0 => mem[at] = value as u8,
        1 => mem[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes()),
        _ => mem[at..at + 4].copy_from_slice(&value.to_le_bytes()),
    }
    Some(())
}

#[test]
fn anywhere_but_not_outside() {
    let mut mem = [1u8, 2, 3, 4, 5];
    assert_eq!((get::<2>(&mem, 1), get::<1>(&mem, 3), get::<0>(&mem, 4)), (Some(0x0504_0302), Some(0x0504), Some(5)));
    assert_eq!((get::<2>(&mem, 2), get::<1>(&mem, 4), get::<0>(&mem, 5)), (None, None, None));
    assert_eq!((put::<2>(&mut mem, 2, 0), put::<1>(&mut mem, 4, 0), put::<0>(&mut mem, 5, 0)), (None, None, None));
    put::<2>(&mut mem, 1, 0x0A0B_0C0D).unwrap();
    assert_eq!(mem, [1, 13, 12, 11, 10]);
}
