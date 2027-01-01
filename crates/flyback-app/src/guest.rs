//! What is around an app on the Pi: the way in and out, memory, last words.
//!
//! Flyback jumps to `_start` for each question, on one processor, with the question's address and length in x0 and x1 (`ask`). The answer
//! (`answer`) goes back with `svc #0` in the same way, and `svc #1` with a text says why it gives up. Everything else is a fault that ends it.
//! Memory stays as it is between two questions.
//!
//! With a picture come two processors more, as many as x2 says, in the same way but without a question: x0 is 0, and x1 their number. They
//! help until the answer is there, and leave with `svc #0`, too. x3 says where its memory ends if that is less than usual, else it is 0.
//!
//! `svc #2` lets the graphics chip draw and comes back: only for an app that says `uses: chip`.

use alloc::vec::Vec;
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::ops::Range;
use core::panic::PanicInfo;

use crate::heap::Heap;
use crate::{App, Calls, Chip, Crew, Desk, Draw, Host, Job};

/// Where a program finds itself, what it has there, and its two pictures at the end of that. As Flyback's `crates/app` has it.
pub const BASE: usize = 0x2_0000_0000;
pub const ROOM: usize = 128 << 20;
pub const PICTURE: usize = 2 << 20;
pub const PICTURES: usize = ROOM - 2 * PICTURE;

global_asm!(
    ".section .text.start, \"ax\"",
    ".global _start",
    "_start:",
    "bl flyback_app_answer",
    "svc #0",
    // flyback_app_on(work, stack): on another stack.
    ".section .text.flyback_app_on, \"ax\"",
    ".global flyback_app_on",
    "flyback_app_on:",
    "stp x29, x30, [sp, #-32]!",
    "str x19, [sp, #16]",
    "mov x19, sp",
    "mov x9, x0",
    "mov x0, x2",
    "mov sp, x1",
    "blr x9",
    "mov sp, x19",
    "ldr x19, [sp, #16]",
    "ldp x29, x30, [sp], #32",
    "ret",
);

unsafe extern "C" {
    static __heap: u8;
    fn flyback_app_on(work: extern "C" fn(*mut u8), stack: usize, with: *mut u8);
}

/// Where it is: x0 and x1.
#[repr(C)]
pub struct Answer {
    at: *const u8,
    len: usize,
}

#[global_allocator]
static HEAP: Heap = Heap::new();

pub struct Mine<A>(UnsafeCell<(Desk<A>, Vec<u8>, bool)>);
// SAFETY: only the processor that is asked comes here, and never twice at a time.
unsafe impl<A> Sync for Mine<A> {}

impl<A: App> Mine<A> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(UnsafeCell::new((Desk::new(), Vec::new(), false)))
    }
}

/// Lies at the end of an own stack, which has nothing below it that would stop a program: whoever writes over it has gone too far. Up to `SPARE` bytes
/// more that does no harm, and is said; behind them are the app's own statics.
const MARK: [u64; 8] = [0x6265_616d_2d61_7070; 8];
const SPARE: usize = 64 << 10;

/// # Safety
/// Once for each question, which is at `told`; and by each processor that helps with it, without one.
pub unsafe fn answer<A: App>([told, len, hands, end]: [usize; 4], mine: &Mine<A>, stack: usize) -> Answer {
    if told == 0 {
        CALLS.help(len);
        return Answer { at: core::ptr::null(), len: 0 };
    }
    CALLS.begin(hands);
    // SAFETY: see Mine.
    let (desk, out, begun) = unsafe { &mut *mine.0.get() };
    let mark = &raw const __heap as usize;
    let mark = (mark + SPARE).next_multiple_of(64) as *mut [u64; 8];
    if !*begun {
        *begun = true;
        let start = if stack > 0 { mark as usize + stack } else { &raw const __heap as usize };
        let end = if end != 0 { end } else { BASE + PICTURES };
        assert!(start < end, "its stack is larger than its memory");
        // SAFETY: from `__heap` to the pictures nothing else is in the room (link.ld), and Flyback's word for the end of a small one.
        unsafe {
            if stack > 0 {
                mark.write(MARK);
            }
            HEAP.begin(start, end);
        }
    }
    /// Usual answers go without asking for memory.
    const KEPT: usize = 64 << 10;
    if out.capacity() > KEPT {
        *out = Vec::new();
    }
    out.clear();
    // SAFETY: Flyback's word.
    let told = unsafe { core::slice::from_raw_parts(told as *const u8, len) };
    let mut work = || desk.answer(told, &Here, out);
    if stack > 0 {
        let mut work: &mut dyn FnMut() = &mut work;
        extern "C" fn enter(work: *mut u8) {
            // SAFETY: what is below, which waits for this.
            unsafe { (*work.cast::<&mut dyn FnMut()>())() }
        }
        // SAFETY: memory between the mark and the heap, for nobody else; the top is a multiple of 16.
        unsafe { flyback_app_on(enter, (mark as usize + stack) & !15, (&raw mut work).cast()) };
        // SAFETY: written above.
        assert!(unsafe { mark.read_volatile() } == MARK, "its stack was too small");
    } else {
        work();
    }
    // Flyback waits until they have gone.
    CALLS.end();
    Answer { at: out.as_ptr(), len: out.len() }
}

/// What this processor and those that help tell each other.
static CALLS: Calls = Calls::new();

struct Here;

impl Crew for Here {
    fn hands(&self) -> usize {
        CALLS.hands()
    }

    fn work(&self, jobs: &mut [Job]) {
        // SAFETY: only the app has this, on the processor that was asked. Jobs have no crew.
        unsafe { CALLS.work(jobs) };
    }

    fn chip(&self) -> Option<&dyn Chip> {
        Some(&Graphics)
    }
}

/// Flyback lets the chip see the room from its first address on, as the lowest 32 bits of `BASE` are 0. For an app that didn't say that it draws, the
/// first call is the end.
struct Graphics;
const _: () = assert!(BASE as u32 == 0);

impl Chip for Graphics {
    fn draw(&self, jobs: &[Draw]) {
        // SAFETY: Flyback only reads them, and comes back when the chip has done all; if it can't this is the end.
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
        micros()
    }
}

pub(crate) fn memory() -> (usize, usize) {
    (HEAP.used(), HEAP.all())
}

pub(crate) fn micros() -> u64 {
    let (count, frequency): (u64, u64);
    // SAFETY: only reads the counter, which everybody may.
    unsafe { asm!("isb", "mrs {}, cntpct_el0", "mrs {}, cntfrq_el0", out(reg) count, out(reg) frequency, options(nostack)) };
    (count as u128 * 1_000_000 / frequency.max(1) as u128) as u64
}

impl Host for Here {
    fn canvas(&self, side: usize, pixels: usize) -> &'static mut [u32] {
        assert!(pixels <= PICTURE / 4);
        // SAFETY: RAM for this at the end of the room; Flyback shows the other one.
        unsafe { core::slice::from_raw_parts_mut((BASE + PICTURES + (side & 1) * PICTURE) as *mut u32, pixels) }
    }

    fn micros(&self) -> u64 {
        micros()
    }

    fn used(&self) -> usize {
        HEAP.used()
    }

    fn all(&self) -> usize {
        HEAP.all()
    }

    fn crew(&self) -> &dyn Crew {
        self
    }
}

/// As much as Flyback takes.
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
    // A person reads it, too: the file without its folders.
    let _ = match info.location() {
        Some(at) => write!(words, "{} ({}:{})", info.message(), at.file().rsplit('/').next().unwrap_or(""), at.line()),
        None => write!(words, "{}", info.message()),
    };
    // SAFETY: never comes back.
    unsafe { asm!("svc #1", in("x0") words.text.as_ptr(), in("x1") words.len, options(noreturn)) }
}
