//! The other CPU cores. Core 1 is for what takes most of a frame: core 0 keeps the display, sound and network going meanwhile. Cores 2 and 3
//! only help core 1 with it, if a machine wants that (`Helpers`).
//!
//! Each runs one piece of work at a time and sleeps in between. They must not print or use anything of core 0's; memory from the heap is
//! fine. The firmware lets each wait for an address at its `slot`, and before another kernel starts they go back to such a loop.

use crate::{mmu, println, time};
use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::fmt::Write;
use core::ptr::{addr_of, read_volatile, write_volatile};
use core::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use luneo_beam_emu::{Alone, Crew, Job};
use luneo_beam_menu::Text;

const CORES: usize = 4;

/// Where a core looks for the address to start at: the convention of the firmware (and QEMU), "spin table".
const fn slot(core: usize) -> usize {
    0xD8 + 8 * core
}

/// RAM that nothing else uses, behind the log: the loop that the cores wait in between two kernels, and their answers. A core may still be in
/// it, put there by the kernel before this one, when another one is sent there: never change this code.
const PARKING: usize = 0x0F08_0000;
const fn parked(core: usize) -> usize {
    PARKING + 0x800 + 8 * (core - 1)
}
const HERE: u64 = 0x5041;

/// What each core is to do: nothing, go and wait for the next kernel, or the address of a `fn()`.
static WORK: [AtomicUsize; CORES] = [const { AtomicUsize::new(IDLE) }; CORES];
const IDLE: usize = 0;
const PARK: usize = 1;

static STATE: [AtomicUsize; CORES] = [const { AtomicUsize::new(OFF) }; CORES];
const OFF: usize = 0;
const ON: usize = 1;
const CRASHED: usize = 2;

/// Registers for the memory map, for the others to take over: they read them before their caches are on.
#[repr(C, align(64))]
struct Map([AtomicU64; 3]);
#[unsafe(no_mangle)]
static second_map: Map = Map([const { AtomicU64::new(0) }; 3]);

struct LastWords(UnsafeCell<Text<256>>);
// SAFETY: written by one core before it sets CRASHED, read by core 0 after that.
unsafe impl Sync for LastWords {}
static LAST_WORDS: [LastWords; CORES] = [const { LastWords(UnsafeCell::new(Text::new())) }; CORES];

unsafe extern "C" {
    static second_start: u8;
    static parking_start: u8;
    static parking_end: u8;
}

// Position independent, copied to PARKING. x0: where to answer, x1: the core's slot.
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

pub fn current() -> usize {
    let id: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) id, options(nomem, nostack)) };
    id as usize & 3
}

fn wake() {
    // SAFETY: only wakes a core that sleeps.
    unsafe { asm!("dsb sy", "sev", options(nostack)) };
}

fn set_slot(core: usize, address: usize) {
    // SAFETY: a word in the firmware's page that is there for this.
    unsafe { write_volatile(slot(core) as *mut u64, address as u64) };
    mmu::clean(slot(core), 8);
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

/// Starts the others and lets each show that it computes. False: core 1 doesn't answer, and `run` must not be called.
pub fn start() -> bool {
    let begin = time::micros();
    let [mair, tcr, table]: [u64; 3];
    // SAFETY: reads what mmu::init has set.
    unsafe { asm!("mrs {}, mair_el1", "mrs {}, tcr_el1", "mrs {}, ttbr0_el1", out(reg) mair, out(reg) tcr, out(reg) table, options(nomem, nostack)) };
    for (to, value) in second_map.0.iter().zip([mair, tcr, table]) {
        to.store(value, Ordering::Relaxed);
    }
    mmu::clean(addr_of!(second_map) as usize, size_of::<Map>());
    static SEEN: [AtomicUsize; CORES] = [const { AtomicUsize::new(0) }; CORES];
    let all = [1, 2, 3].map(|core| {
        set_slot(core, addr_of!(second_start) as usize);
        wake();
        let on = wait(100_000, || STATE[core].load(Ordering::Acquire) == ON);
        set_slot(core, 0);
        if !on {
            println!("core {core} doesn't start");
            return false;
        }
        give(core, || SEEN[current()].store(*alloc::boxed::Box::new(current()), Ordering::Relaxed));
        let works = wait(100_000, || WORK[core].load(Ordering::Acquire) == IDLE) && SEEN[core].load(Ordering::Relaxed) == core;
        println!("core {core} {} after {} us", if works { "works" } else { "computes nothing" }, time::micros() - begin);
        works
    });
    // One without the other isn't worth a case of its own.
    if all == [true; 3] {
        HELPERS.store(2, Ordering::Relaxed);
        run(try_helpers);
        if !wait(100_000, || !busy()) || HELPED.load(Ordering::Relaxed) == 0 {
            println!("cores 2 and 3 don't help");
            HELPERS.store(0, Ordering::Relaxed);
        } else {
            println!("cores 2 and 3 help: {} us instead of {}", HELPED.load(Ordering::Relaxed), ALONE.load(Ordering::Relaxed));
        }
    }
    all[0]
}

/// How long the same work took with the others and without. 0: something else came out.
static HELPED: AtomicUsize = AtomicUsize::new(0);
static ALONE: AtomicUsize = AtomicUsize::new(0);

/// On core 1: many short pieces and a few long ones, as a machine may have them.
fn try_helpers() {
    let compute = |crew: &dyn Crew| {
        let begin = time::micros();
        let mut sum = 0u32;
        for round in 0..20 {
            let mut parts = [round, round + 1, round + 2u32];
            let mut jobs = parts.each_mut().map(|n: &mut u32| move || (0..3000).for_each(|_| *n = core::hint::black_box(n.wrapping_mul(0x9E37_79B1).rotate_left(7) ^ 5)));
            let [a, b, c] = &mut jobs;
            crew.work(&mut [a, b, c]);
            sum = parts.iter().fold(sum, |s, n| s.rotate_left(3) ^ n);
        }
        (sum, (time::micros() - begin) as usize)
    };
    let (alone, together) = (compute(&Alone), compute(&Helpers));
    ALONE.store(alone.1, Ordering::Relaxed);
    HELPED.store(if alone.0 == together.0 { together.1.max(1) } else { 0 }, Ordering::Relaxed);
}

/// Whether core 1 does what `run` says.
pub fn works() -> bool {
    STATE[1].load(Ordering::Relaxed) == ON
}

/// How many cores can help core 1.
pub fn helpers() -> usize {
    HELPERS.load(Ordering::Relaxed)
}
static HELPERS: AtomicUsize = AtomicUsize::new(0);

/// Whether core 1 still has something to do.
pub fn busy() -> bool {
    WORK[1].load(Ordering::Acquire) != IDLE
}

/// Lets core 1 do this. Only when it isn't busy.
pub fn run(work: fn()) {
    assert!(works() && !busy());
    give(1, work);
}

fn give(core: usize, work: fn()) {
    WORK[core].store(work as usize, Ordering::Release);
    wake();
}

/// Cores 2 and 3, for a machine on core 1.
pub struct Helpers;

/// The jobs of now: where they are, how many, and the next one that nobody has taken.
static JOBS: AtomicPtr<Job<'static>> = AtomicPtr::new(core::ptr::null_mut());
static COUNT: AtomicUsize = AtomicUsize::new(0);
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn take_jobs() {
    loop {
        let i = NEXT.fetch_add(1, Ordering::Relaxed);
        if i >= COUNT.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: `work` waits until all are done, and every number is given out once.
        let job = unsafe { &mut *JOBS.load(Ordering::Relaxed).add(i) };
        job();
    }
}

impl Crew for Helpers {
    fn hands(&self) -> usize {
        1 + helpers()
    }

    fn work(&self, jobs: &mut [Job]) {
        let Some(count @ 2..) = Some(jobs.len()).filter(|_| helpers() > 0 && current() == 1) else {
            return jobs.iter_mut().for_each(|job| job());
        };
        // Nobody helps yet: the ones before have all gone to sleep. The first one is for this core.
        JOBS.store(jobs.as_mut_ptr().cast(), Ordering::Relaxed);
        COUNT.store(count, Ordering::Relaxed);
        NEXT.store(1, Ordering::Relaxed);
        let helping = 2..2 + helpers().min(count - 1);
        helping.clone().for_each(|core| give(core, take_jobs));
        // SAFETY: as in `take_jobs`; nobody else gets number 0.
        unsafe { (*jobs.as_mut_ptr())() };
        take_jobs();
        for core in helping {
            while WORK[core].load(Ordering::Acquire) != IDLE {
                // It won't come back, and the next kernel wants this core.
                if STATE[core].load(Ordering::Relaxed) == CRASHED && WORK[1].load(Ordering::Acquire) == PARK {
                    park();
                }
                core::hint::spin_loop();
            }
        }
    }
}

/// Call often: a crash of another core is one of the whole kernel, but only core 0 can tell.
pub fn check() {
    for core in 1..CORES {
        if STATE[core].load(Ordering::Acquire) == CRASHED {
            // SAFETY: see LastWords.
            let words = unsafe { &*LAST_WORDS[core].0.get() };
            panic!("core {core}: {}", core::str::from_utf8(words.bytes()).unwrap_or("?"));
        }
    }
}

/// This core, not core 0, has found an error: leaves the message to core 0.
pub fn crash(message: core::fmt::Arguments) -> ! {
    let core = current();
    // SAFETY: see LastWords; a core comes here once, or again while it writes, and then only the message suffers.
    let _ = unsafe { &mut *LAST_WORDS[core].0.get() }.write_fmt(message);
    STATE[core].store(CRASHED, Ordering::Release);
    loop {
        if WORK[core].load(Ordering::Acquire) == PARK {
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
    let mine = &WORK[current()];
    STATE[current()].store(ON, Ordering::Release);
    loop {
        match mine.load(Ordering::Acquire) {
            IDLE => sleep(),
            PARK => park(),
            work => {
                // SAFETY: `give` stored a `fn()`.
                let call: fn() = unsafe { core::mem::transmute(work) };
                call();
                // `stop` may have asked meanwhile.
                let _ = mine.compare_exchange(work, IDLE, Ordering::Release, Ordering::Relaxed);
            }
        }
    }
}

fn park() -> ! {
    let core = current();
    // SAFETY: `stop` has put the loop there; nothing of this kernel is used from here on.
    unsafe { asm!("br {}", in(reg) PARKING, in("x0") parked(core), in("x1") slot(core), options(noreturn)) }
}

/// Before another kernel takes this one's place: the others wait outside of it, as after power on.
pub fn stop() {
    let running = (1..CORES).filter(|core| STATE[*core].load(Ordering::Relaxed) != OFF);
    let (from, to) = (addr_of!(parking_start), addr_of!(parking_end));
    // SAFETY: free RAM, see PARKING.
    unsafe {
        core::ptr::copy_nonoverlapping(from, PARKING as *mut u8, to as usize - from as usize);
        running.clone().for_each(|core| write_volatile(parked(core) as *mut u64, 0));
    }
    mmu::clean_invalidate(PARKING, 4096);
    // SAFETY: drops old code from the instruction caches of all cores.
    unsafe { asm!("ic ialluis", "dsb sy", "isb", options(nostack)) };
    // Core 1 first: it may still need the others.
    for core in running {
        set_slot(core, 0);
        WORK[core].store(PARK, Ordering::Release);
        wake();
        let gone = wait(200_000, || {
            mmu::clean_invalidate(parked(core), 8);
            // SAFETY: as above.
            unsafe { read_volatile(parked(core) as *const u64) == HERE }
        });
        assert!(gone, "core {core} doesn't stop");
    }
}
