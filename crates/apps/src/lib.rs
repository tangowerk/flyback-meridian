//! What every app from a file has around its machine: the way in and out, memory, last words. `app!` makes a program of a machine.
//!
//! The kernel jumps to `_start` for each question, on core 1, on a stack of its own, with the question's address and length in x0 and x1
//! (`emu::ask`). The answer (`emu::answer`) goes back with `svc #0` in the same way, and `svc #1` with a text says why it gives up. Everything
//! else is a fault that ends it. Memory stays as it is between two questions.
//!
//! With a picture come cores 2 and 3, as many as x2 says, in the same way but without a question: x0 is 0, and x1 their number. They help until
//! the answer is there, and leave with `svc #0`, too.
//!
//! x3 says where the heap has to end if the room is a small one (`luneo_beam_app::SMALL_ROOM`), else it is 0. Only an app whose head says that it
//! can live there gets one: `luneo_beam_app::SMALL`.
//!
//! `svc #2` lets the graphics chip draw and comes back: only for an app that says so (`About::draws`), and only while it makes a picture. The kernel's
//! `chip.rs` says how.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::ops::Range;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use linked_list_allocator::LockedHeap;
use luneo_beam_app::{BASE, MADE, PICTURE, PICTURES};
use luneo_beam_emu::desk::{Desk, Host};
use luneo_beam_crew::Calls;
use luneo_beam_emu::{Chip, Crew, Draw, Job, Zone};
pub use luneo_beam_emu::{Core, Known, System};

/// The program of a machine: `app!(System::Ringlet, Core::RINGLET);`
#[macro_export]
macro_rules! app {
    ($system:expr, $core:expr) => {
        #[unsafe(no_mangle)]
        extern "C" fn answer(told: *const u8, len: usize, hands: usize, end: usize) -> $crate::Answer {
            // SAFETY: only `_start` calls this, with what the kernel says.
            unsafe { $crate::answer([told as usize, len, hands, end], $system, |system| (system == $system).then_some($core)) }
        }
    };
}

global_asm!(".section .text.start, \"ax\"", ".global _start", "_start:", "bl answer", "svc #0");

/// Where it is: x0 and x1.
#[repr(C)]
pub struct Answer {
    at: *const u8,
    len: usize,
}

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

struct Mine(UnsafeCell<Option<(Desk, Vec<u8>)>>);
// SAFETY: only core 1 comes here, and never twice at a time.
unsafe impl Sync for Mine {}
static MINE: Mine = Mine(UnsafeCell::new(None));

unsafe extern "C" {
    static __heap: u8;
}

/// # Safety
/// Once for each question, which is at `told`; and by each processor that helps with it, without one.
pub unsafe fn answer([told, len, hands, end]: [usize; 4], system: System, known: Known) -> Answer {
    let told = told as *const u8;
    if told.is_null() {
        CALLS.help(len);
        return Answer { at: told, len: 0 };
    }
    CALLS.begin(hands);
    // SAFETY: see Mine.
    let mine = unsafe { &mut *MINE.0.get() };
    let (desk, out) = mine.get_or_insert_with(|| {
        let start = &raw const __heap as usize;
        SMALL.store(end != 0, Relaxed);
        let end = if end != 0 { end } else { BASE + PICTURES - if system.about().makes_code { MADE } else { 0 } };
        // SAFETY: from there to the pictures nothing else is in the room (link.ld), and the kernel's word for the end of a small one.
        unsafe { HEAP.lock().init(start as *mut u8, end - start) };
        (Desk::new(known), Vec::new())
    });
    /// Usual answers go without asking for memory.
    const KEPT: usize = 64 << 10;
    if out.capacity() > KEPT {
        *out = Vec::new();
    }
    out.clear();
    // SAFETY: the kernel's word.
    desk.answer(unsafe { core::slice::from_raw_parts(told, len) }, &Here { makes_code: system.about().makes_code, helpers: Helpers { draws: system.about().draws } }, out);
    #[cfg(feature = "probe")]
    desk.spoil(out);
    // The kernel waits until they have gone.
    CALLS.end();
    Answer { at: out.as_ptr(), len: out.len() }
}

static SMALL: AtomicBool = AtomicBool::new(false);

/// Whether this is a Pi with little memory: there are 32 MB for everything. For the `$core` of `app!`.
pub fn is_small() -> bool {
    SMALL.load(Relaxed)
}

/// What this processor and those that help tell each other.
static CALLS: Calls = Calls::new();

struct Helpers {
    draws: bool,
}

impl Crew for Helpers {
    fn hands(&self) -> usize {
        CALLS.hands()
    }

    fn work(&self, jobs: &mut [Job]) {
        // SAFETY: only `Desk::answer` has it, on the processor that was asked. Jobs have no crew.
        unsafe { CALLS.work(jobs) };
    }

    fn chip(&self) -> Option<&dyn Chip> {
        self.draws.then_some(&Graphics)
    }
}

/// The kernel lets the chip see the room from its first address on, as the lowest 32 bits of `BASE` are 0.
struct Graphics;
const _: () = assert!(BASE as u32 == 0);

impl Chip for Graphics {
    fn draw(&self, jobs: &[Draw]) {
        // SAFETY: the kernel only reads them, and comes back when the chip has done all; if it can't this is the end.
        unsafe { asm!("svc #2", in("x0") jobs.as_ptr(), in("x1") jobs.len(), clobber_abi("C")) };
    }

    fn share(&self, memory: Range<usize>) {
        const LINE: usize = 64;
        // SAFETY: changes nothing that this program sees. Outside of its room it is the end.
        unsafe {
            for line in (memory.start & !(LINE - 1)..memory.end).step_by(LINE) {
                asm!("dc civac, {}", in(reg) line, options(nostack));
            }
            asm!("dsb sy", options(nostack));
        }
    }

    fn micros(&self) -> u64 {
        let (count, frequency): (u64, u64);
        // SAFETY: only reads the counter, which guests may.
        unsafe { asm!("isb", "mrs {}, cntpct_el0", "mrs {}, cntfrq_el0", out(reg) count, out(reg) frequency, options(nostack)) };
        (u128::from(count) * 1_000_000 / u128::from(frequency)) as u64
    }
}

/// Bytes for marks to go back to, if the machine leaves so many.
const MARKS: usize = 32 << 20;

struct Here {
    makes_code: bool,
    helpers: Helpers,
}

impl Host for Here {
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]> {
        let start = BASE + PICTURES + (side & 1) * PICTURE;
        // SAFETY: RAM for this at the end of the room; the kernel shows the other one.
        (pixels <= PICTURE / 4).then(|| unsafe { core::slice::from_raw_parts_mut(start as *mut u32, pixels) })
    }

    fn micros(&self) -> u64 {
        let (now, frequency): (u64, u64);
        // SAFETY: the kernel lets everybody read the counter.
        unsafe { asm!("mrs {}, cntpct_el0", "mrs {}, cntfrq_el0", out(reg) now, out(reg) frequency, options(nomem, nostack)) };
        (now as u128 * 1_000_000 / frequency.max(1) as u128) as u64
    }

    fn used(&self) -> usize {
        HEAP.lock().used()
    }

    fn free(&self) -> usize {
        HEAP.lock().free()
    }

    /// A large room is four times one in the kernel.
    fn for_marks(&self) -> usize {
        if is_small() { luneo_beam_emu::desk::RING } else { MARKS }
    }

    fn crew(&self) -> &dyn Crew {
        &self.helpers
    }

    /// Asked for once, for the one machine that an app has.
    fn zone(&self) -> Option<Zone> {
        // SAFETY: behind the heap, and nobody else's; the packer tells the kernel by the same mark, which lets it write and run there.
        self.makes_code.then(|| unsafe { Zone::new((BASE + PICTURES - MADE) as *mut u32, MADE / 4) })
    }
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
    // A person reads it, too: as in the kernel, without the folders of whoever built this.
    let _ = match info.location() {
        Some(at) => write!(words, "{} ({}:{})", info.message(), at.file().rsplit_once("/crates/").map_or(at.file(), |(_, file)| file), at.line()),
        None => write!(words, "{}", info.message()),
    };
    // SAFETY: never comes back.
    unsafe { asm!("svc #1", in("x0") words.text.as_ptr(), in("x1") words.len, options(noreturn)) }
}
