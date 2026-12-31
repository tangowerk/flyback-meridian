//! The helper for https as a program: a guest at EL0 that the kernel asks (`luneo_beam_secure`), with TLS in it (`luneo_beam_tls`). Its file is one like
//! those of the apps (crates/app), but nobody can start it: it has no picture and no buttons, and another place in memory (kernel, cores.rs).
//!
//! It gets bytes and gives bytes. Everything else, like an address, a file or the clock, is out of its reach, and so are apps and games.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::panic::PanicInfo;
use linked_list_allocator::LockedHeap;
use luneo_beam_app::HELPER_HEAP;
use luneo_beam_tls::{Engine, noise};

global_asm!(".section .text.start, \"ax\"", ".global _start", "_start:", "bl answer", "svc #0");

/// Where it is: x0 and x1.
#[repr(C)]
struct Answer {
    at: *const u8,
    len: usize,
}

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

struct Mine(UnsafeCell<Option<(Engine, Vec<u8>)>>);
// SAFETY: one processor at a time comes here.
unsafe impl Sync for Mine {}
static MINE: Mine = Mine(UnsafeCell::new(None));

unsafe extern "C" {
    static __heap: u8;
}

/// Once for each question. An empty answer: it was none.
#[unsafe(no_mangle)]
extern "C" fn answer(asked: *const u8, len: usize) -> Answer {
    // SAFETY: see Mine.
    let (engine, out) = unsafe { &mut *MINE.0.get() }.get_or_insert_with(|| {
        let start = &raw const __heap as usize;
        // SAFETY: from there to HELPER_HEAP nothing else is in the room.
        unsafe { HEAP.lock().init(start as *mut u8, HELPER_HEAP - start) };
        (Engine::default(), Vec::with_capacity(luneo_beam_secure::MOST_ANSWER))
    });
    out.clear();
    // SAFETY: the kernel's word.
    let asked = unsafe { core::slice::from_raw_parts(asked, len) };
    #[cfg(feature = "probe")]
    misbehave(asked);
    if engine.answer(asked, out).is_none() {
        out.clear();
    }
    Answer { at: out.as_ptr(), len: out.len() }
}

// ring's only source of random numbers here: those that the kernel has sent, or none.
getrandom::register_custom_getrandom!(chip);
fn chip(out: &mut [u8]) -> Result<(), getrandom::Error> {
    if noise::fill(out) { Ok(()) } else { Err(getrandom::Error::UNSUPPORTED) }
}

// ring looks at this once, when it is compiled, and never at the processor. The Pi 4 has none of these.
const _: () = assert!(!cfg!(any(target_feature = "aes", target_feature = "sha2", target_feature = "sha3")));

#[cfg(feature = "probe")]
fn misbehave(asked: &[u8]) {
    use luneo_beam_secure::{Ask, What};
    let Some(Ask { what: What::Open(name), .. }) = Ask::read(asked) else { return };
    match name {
        "crash.example" => panic!("it was told to crash"),
        "hang.example" => loop {
            core::hint::spin_loop();
        },
        // SAFETY: none at all: the map stops it.
        "wild.example" => unsafe { (0x2100_0000 as *mut u8).write_volatile(1) },
        // SAFETY: as above.
        "read.example" => _ = unsafe { (0x1400_0000 as *const u8).read_volatile() },
        "deep.example" => _ = deep(1),
        "full.example" => {
            let mut all = Vec::new();
            loop {
                all.push(core::hint::black_box(alloc::vec![1u8; 100_000]));
            }
        }
        _ => {}
    }
}

#[cfg(feature = "probe")]
#[inline(never)]
fn deep(n: u64) -> u64 {
    let room = core::hint::black_box([n; 100]);
    if n == 0 { 0 } else { deep(n + 1) + core::hint::black_box(room)[7] }
}

/// As much as the kernel takes.
struct Words {
    text: [u8; 256],
    len: usize,
}

impl Write for Words {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for c in text.chars() {
            let Some(place) = self.text.get_mut(self.len..self.len + c.len_utf8()) else { return Err(core::fmt::Error) };
            c.encode_utf8(place);
            self.len += c.len_utf8();
        }
        Ok(())
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut words = Words { text: [0; 256], len: 0 };
    let _ = match info.location() {
        Some(at) => write!(words, "{} ({}:{})", info.message(), at.file().rsplit_once('/').map_or(at.file(), |(_, file)| file), at.line()),
        None => write!(words, "{}", info.message()),
    };
    // SAFETY: never comes back.
    unsafe { asm!("svc #1", in("x0") words.text.as_ptr(), in("x1") words.len, options(noreturn)) }
}
