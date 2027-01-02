//! `/apps/commands.app`: `flyback_shell::errand` as a program for crates/process. All that it needs of the system are four calls, one of which only Flyback's own get
//! an answer to.
#![no_std]
#![no_main]

use core::{
    alloc::{GlobalAlloc, Layout},
    arch::{asm, global_asm},
    cell::{Cell, UnsafeCell},
    fmt::{self, Write},
    ptr::null_mut,
};
use flyback_heap::Heap;
use flyback_process::{FLYBACK, MOST_FLYBACK, PLACE};
use flyback_shell::errand::there::{self, Book, Wire};
extern crate alloc;
use alloc::{vec, vec::Vec};

const _: () = assert!(PLACE == 0x2_0040_0000, "link.ld says something else");

/// The manual (build.rs).
const BOOKS: &[Book] = include!(concat!(env!("OUT_DIR"), "/books.rs"));

const WRITE: u64 = 64;
const EXIT: u64 = 94;
const CLOCK: u64 = 113;
const NO_MEMORY: i64 = -12;
/// It only grows.
const MONOTONIC: u64 = 1;
/// Memory costs nothing before it is touched. A text of `ed` and all that it can take back are the most that anybody needs.
const ROOM: usize = 48 << 20;

global_asm!(".globl _start", "_start:", "mov x29, xzr", "mov x30, xzr", "bl {main}", "brk #0", main = sym main);

fn call(number: u64, [a, b, c, d]: [u64; 4]) -> i64 {
    let answer;
    // SAFETY: the kernel only reads and writes what these numbers stand for, and whoever calls this here has it.
    unsafe { asm!("svc #0", in("x8") number, inlateout("x0") a => answer, in("x1") b, in("x2") c, in("x3") d, options(nostack)) };
    answer
}

#[repr(C, align(4096))]
struct Room(UnsafeCell<[u8; ROOM]>);
// SAFETY: there is one thread.
unsafe impl Sync for Room {}
static ROOM_FOR_ALL: Room = Room(UnsafeCell::new([0; ROOM]));

struct Memory(UnsafeCell<Heap>);
// SAFETY: there is one thread.
unsafe impl Sync for Memory {}
#[global_allocator]
static MEMORY: Memory = Memory(UnsafeCell::new(Heap::empty()));

// SAFETY: `Heap` keeps what the trait wants, and nobody is in it twice.
unsafe impl GlobalAlloc for Memory {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        unsafe { &mut *self.0.get() }.allocate(layout).map_or(null_mut(), |p| p.as_ptr())
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let Some(block) = core::ptr::NonNull::new(block) else { return };
        // SAFETY: the caller has it from `alloc`.
        unsafe { (*self.0.get()).deallocate(block, layout) }
    }
}

struct Shell {
    hears: Vec<u8>,
    /// The clock is asked often, and always writes here.
    time: Cell<[u64; 2]>,
}

impl Wire for Shell {
    fn exchange(&mut self, say: &[u8]) -> Option<Vec<u8>> {
        let mut says = [say.as_ptr() as u64, say.len() as u64];
        loop {
            let answer = call(FLYBACK, [says[0], says[1], self.hears.as_mut_ptr() as u64, self.hears.len() as u64]);
            let Ok(n) = usize::try_from(answer) else {
                // It ends with that: without these words nobody would know why.
                _ = match answer {
                    NO_MEMORY => write!(Errors, "there isn't enough memory for that now"),
                    other => write!(Errors, "no answer from the shell ({other})"),
                };
                return None;
            };
            if let Some(heard) = self.hears.get(..n) {
                return Some(heard.into());
            }
            if n > MOST_FLYBACK {
                return None;
            }
            // Once more, with enough room.
            self.hears = vec![0; n];
            says = [0, 0];
        }
    }

    fn micros(&self) -> u64 {
        call(CLOCK, [MONOTONIC, self.time.as_ptr() as u64, 0, 0]);
        let [seconds, nanos] = self.time.get();
        seconds * 1_000_000 + nanos / 1000
    }
}

extern "C" fn main() -> ! {
    // SAFETY: once, before anybody wants memory.
    unsafe { (*MEMORY.0.get()).init(ROOM_FOR_ALL.0.get().cast(), ROOM) };
    there::run(&mut Shell { hears: vec![0; 4 << 10], time: Cell::new([0; 2]) }, BOOKS);
    exit(0)
}

fn exit(code: u64) -> ! {
    call(EXIT, [code, 0, 0, 0]);
    loop {
        core::hint::spin_loop();
    }
}

struct Errors;

impl Write for Errors {
    fn write_str(&mut self, words: &str) -> fmt::Result {
        call(WRITE, [2, words.as_ptr() as u64, words.len() as u64, 0]);
        Ok(())
    }
}

/// The shell says it, with the command's name before it.
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = match info.location() {
        Some(at) => write!(Errors, "went wrong at {}:{}: {}", at.file(), at.line(), info.message()),
        None => write!(Errors, "went wrong: {}", info.message()),
    };
    exit(101)
}
