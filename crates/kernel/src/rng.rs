//! The random generator of the BCM2711 (RNG200), as Linux' iproc-rng200.c drives it.

#![cfg_attr(feature = "qemu-card", allow(dead_code))]

use crate::{PERIPHERALS, time};

const BASE: usize = PERIPHERALS + 0x10_4000;
const CONTROL: usize = BASE;
const BITS: usize = BASE + 0x0C;
const WARM_UP: usize = BASE + 0x10;
const DATA: usize = BASE + 0x20;
const COUNT: usize = BASE + 0x24;
const ENABLE: u32 = 0x1FFF;
const PATIENCE_US: u64 = 100_000;

fn read(register: usize) -> u32 {
    // SAFETY: a register of the generator, in device memory.
    unsafe { (register as *const u32).read_volatile() }
}

fn write(register: usize, value: u32) {
    // SAFETY: as above.
    unsafe { (register as *mut u32).write_volatile(value) }
}

/// QEMU has no generator. These numbers can be guessed: only for its tests.
#[cfg(feature = "qemu-card")]
pub fn fill(out: &mut [u8]) -> bool {
    static STATE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
    for o in out {
        let mut x = STATE.load(core::sync::atomic::Ordering::Relaxed) ^ time::micros() << 20;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        STATE.store(x | 1, core::sync::atomic::Ordering::Relaxed);
        *o = (x >> 24) as u8;
    }
    true
}

#[cfg(feature = "qemu-card")]
pub fn some(out: &mut [u8]) -> usize {
    fill(out);
    out.len()
}

/// What it has right now, in whole words, without waiting for it: how many bytes.
#[cfg(not(feature = "qemu-card"))]
pub fn some(out: &mut [u8]) -> usize {
    begin();
    let mut n = 0;
    for word in out.as_chunks_mut::<4>().0 {
        if read(BITS) <= 16 || read(COUNT) & 0xFF == 0 {
            break;
        }
        *word = read(DATA).to_le_bytes();
        n += 4;
    }
    n
}

#[cfg(not(feature = "qemu-card"))]
fn begin() {
    if read(CONTROL) & ENABLE == 0 {
        // The first bits are thrown away.
        write(WARM_UP, 0x4_0000);
        write(COUNT, 2 << 8);
        write(CONTROL, 3 << 13 | ENABLE);
    }
}

/// False: it gives nothing.
#[cfg(not(feature = "qemu-card"))]
pub fn fill(out: &mut [u8]) -> bool {
    begin();
    let end = time::micros() + PATIENCE_US;
    for chunk in out.chunks_mut(4) {
        while read(BITS) <= 16 || read(COUNT) & 0xFF == 0 {
            if time::micros() > end {
                return false;
            }
        }
        chunk.copy_from_slice(&read(DATA).to_le_bytes()[..chunk.len()]);
    }
    true
}

#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), getrandom::Error> {
    // SAFETY: the caller's promise; zeros first, as it may be uninitialized.
    let out = unsafe {
        dest.write_bytes(0, len);
        core::slice::from_raw_parts_mut(dest, len)
    };
    if fill(out) { Ok(()) } else { Err(getrandom::Error::UNSUPPORTED) }
}
