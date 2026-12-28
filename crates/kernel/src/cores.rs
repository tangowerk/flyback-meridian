//! The second CPU core, for what takes most of a frame: core 0 keeps the display, sound and network going meanwhile.
//!
//! Core 1 runs one piece of work at a time and sleeps in between. It must not print or use anything of core 0's; memory from the heap is
//! fine. The firmware lets it wait for an address at SLOT, and before another kernel starts it goes back to such a loop.

use crate::{mmu, println, time};
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::ptr::{addr_of, read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use luneo_beam_menu::Text;

/// Where core 1 looks for the address to start at: the convention of the firmware (and QEMU), "spin table".
const SLOT: usize = 0xE0;
/// RAM that nothing else uses, behind the log: the loop that core 1 waits in between two kernels, and its answer.
const PARKING: usize = 0x0F08_0000;
const PARKED: usize = PARKING + 0x800;
const HERE: u64 = 0x5041;

/// What core 1 is to do: nothing, go and wait for the next kernel, or the address of a `fn()`.
static WORK: AtomicUsize = AtomicUsize::new(IDLE);
const IDLE: usize = 0;
const PARK: usize = 1;

static STATE: AtomicUsize = AtomicUsize::new(OFF);
const OFF: usize = 0;
const ON: usize = 1;
const CRASHED: usize = 2;

/// Registers for the memory map, for core 1 to take over: it reads them before its caches are on.
#[repr(C, align(64))]
struct Map([AtomicU64; 3]);
#[unsafe(no_mangle)]
static second_map: Map = Map([const { AtomicU64::new(0) }; 3]);

struct LastWords(UnsafeCell<Text<256>>);
// SAFETY: written by core 1 before it sets CRASHED, read by core 0 after that.
unsafe impl Sync for LastWords {}
static LAST_WORDS: LastWords = LastWords(UnsafeCell::new(Text::new()));

unsafe extern "C" {
    static second_start: u8;
    static parking_start: u8;
    static parking_end: u8;
}

// Position independent, copied to PARKING. x0: PARKED, x1: SLOT.
global_asm!(
    ".global parking_start, parking_end",
    "parking_start:",
    "    mrs x2, sctlr_el1",
    "    mov x3, #0x1005", // MMU, data cache, instruction cache
    "    bic x2, x2, x3",
    "    msr sctlr_el1, x2",
    "    isb",
    "    ic iallu",
    "    tlbi vmalle1",
    "    dsb sy",
    "    isb",
    "    mov x2, #{here}", // from the code: without the MMU reading a constant at an odd place is a fault
    "    str x2, [x0]",
    "    dsb sy",
    "1:  wfe",
    "    ldr x2, [x1]",
    "    cbz x2, 1b",
    "    br x2",
    "parking_end:",
    here = const HERE,
);

pub fn current() -> u64 {
    let id: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) id, options(nomem, nostack)) };
    id & 3
}

fn wake() {
    // SAFETY: only wakes a core that sleeps.
    unsafe { asm!("dsb sy", "sev", options(nostack)) };
}

fn set_slot(address: usize) {
    // SAFETY: a word in the firmware's page that is there for this.
    unsafe { write_volatile(SLOT as *mut u64, address as u64) };
    mmu::clean(SLOT, 8);
}

fn wait(us: u64, mut done: impl FnMut() -> bool) -> bool {
    let end = time::micros() + us;
    while !done() {
        if time::micros() > end {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// Starts core 1 and lets it show that it computes. False: it doesn't answer, and `run` must not be called.
pub fn start() -> bool {
    let begin = time::micros();
    let [mair, tcr, table]: [u64; 3];
    // SAFETY: reads what mmu::init has set.
    unsafe { asm!("mrs {}, mair_el1", "mrs {}, tcr_el1", "mrs {}, ttbr0_el1", out(reg) mair, out(reg) tcr, out(reg) table, options(nomem, nostack)) };
    for (to, value) in second_map.0.iter().zip([mair, tcr, table]) {
        to.store(value, Ordering::Relaxed);
    }
    mmu::clean(addr_of!(second_map) as usize, size_of::<Map>());
    set_slot(addr_of!(second_start) as usize);
    wake();
    let on = wait(100_000, || STATE.load(Ordering::Acquire) == ON);
    set_slot(0);
    if !on {
        println!("core 1 doesn't start");
        return false;
    }
    static SEEN: AtomicUsize = AtomicUsize::new(0);
    run(|| SEEN.store(*alloc::boxed::Box::new(current() as usize), Ordering::Relaxed));
    let works = wait(100_000, || !busy()) && SEEN.load(Ordering::Relaxed) == 1;
    println!("core 1 {} after {} us", if works { "works" } else { "computes nothing" }, time::micros() - begin);
    works
}

/// Whether core 1 does what `run` says.
pub fn works() -> bool {
    STATE.load(Ordering::Relaxed) == ON
}

/// Whether core 1 still has something to do.
pub fn busy() -> bool {
    WORK.load(Ordering::Acquire) != IDLE
}

/// Lets core 1 do this. Only when it isn't busy.
pub fn run(work: fn()) {
    assert!(STATE.load(Ordering::Relaxed) == ON && !busy());
    WORK.store(work as usize, Ordering::Release);
    wake();
}

/// Call often: a crash of core 1 is one of the whole kernel, but only core 0 can tell.
pub fn check() {
    if STATE.load(Ordering::Acquire) == CRASHED {
        // SAFETY: see LastWords.
        let words = unsafe { &*LAST_WORDS.0.get() };
        panic!("core 1: {}", core::str::from_utf8(words.bytes()).unwrap_or("?"));
    }
}

/// Core 1 has found an error: leaves the message to core 0.
pub fn crash(message: core::fmt::Arguments) -> ! {
    // SAFETY: see LastWords; core 1 comes here once, or again while it writes, and then only the message suffers.
    let _ = unsafe { &mut *LAST_WORDS.0.get() }.write_fmt(message);
    STATE.store(CRASHED, Ordering::Release);
    loop {
        if WORK.load(Ordering::Acquire) == PARK {
            park();
        }
        sleep();
    }
}

fn sleep() {
    // SAFETY: waits for an event.
    unsafe { asm!("wfe", options(nomem, nostack)) };
}

#[unsafe(no_mangle)]
extern "C" fn second_main() -> ! {
    STATE.store(ON, Ordering::Release);
    loop {
        match WORK.load(Ordering::Acquire) {
            IDLE => sleep(),
            PARK => park(),
            work => {
                // SAFETY: `run` stored a `fn()`.
                let work: fn() = unsafe { core::mem::transmute(work) };
                work();
                // `stop` may have asked meanwhile.
                let _ = WORK.compare_exchange(work as usize, IDLE, Ordering::Release, Ordering::Relaxed);
            }
        }
    }
}

fn park() -> ! {
    // SAFETY: `stop` has put the loop there; nothing of this kernel is used from here on.
    unsafe { asm!("br {}", in(reg) PARKING, in("x0") PARKED, in("x1") SLOT, options(noreturn)) }
}

/// Before another kernel takes this one's place: core 1 waits outside of it, as after power on.
pub fn stop() {
    if STATE.load(Ordering::Relaxed) == OFF {
        return;
    }
    let (from, to) = (addr_of!(parking_start), addr_of!(parking_end));
    // SAFETY: free RAM, see PARKING.
    unsafe {
        core::ptr::copy_nonoverlapping(from, PARKING as *mut u8, to as usize - from as usize);
        write_volatile(PARKED as *mut u64, 0);
    }
    mmu::clean_invalidate(PARKING, 4096);
    set_slot(0);
    // SAFETY: drops old code from the instruction caches of all cores.
    unsafe { asm!("ic ialluis", "dsb sy", "isb", options(nostack)) };
    WORK.store(PARK, Ordering::Release);
    wake();
    let parked = wait(200_000, || {
        mmu::clean_invalidate(PARKED, 8);
        // SAFETY: as above.
        unsafe { read_volatile(PARKED as *const u64) == HERE }
    });
    assert!(parked, "core 1 doesn't stop");
}
