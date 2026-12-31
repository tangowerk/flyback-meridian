//! Core 0 sleeps between two turns of the main loop, if the last one was a short one. Asking everybody without a pause makes the chip some degrees warmer, also
//! while a game runs: core 0 waits most of the time there, too.
//!
//! Why nothing suffers: the timer ends each sleep after 76 us at most, whatever happens. A turn may take thirty times as long, so all that can wait for one (the
//! sound's ring, frames of the network, the vsync, the radio) can wait for that. It takes no interrupt. Another core that is done with its work ends it at
//! once (`wake`). Only what goes on from one turn to the next would lose time, with a sleep in between each: whoever has such a thing says `not_for`.

use crate::time;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};

/// The timer's event comes whenever this bit of its count becomes 1: at 54 MHz every 76 us.
const BIT: u32 = 11;
/// The one that holds now, 0: core 0 never sleeps. Only tests change it.
static NOW: AtomicU32 = AtomicU32::new(0);
/// When nothing happens a turn takes 30 us. Whoever was at something for longer is probably not done with it: pictures, commands and copies go on in pieces, one
/// a turn.
const SHORT_US: u64 = 100;
/// From one step to the next, for disks, the card and a game's picture.
pub const STEP_US: u64 = 500;
/// Until then, in microseconds, the turns follow each other at once.
static NOT_BEFORE: AtomicU64 = AtomicU64::new(0);
/// When the last turn began.
static BEGAN: AtomicU64 = AtomicU64::new(0);
/// Another core is done with something.
static WOKEN: AtomicBool = AtomicBool::new(false);
/// Microseconds since the start.
static ASLEEP: AtomicU64 = AtomicU64::new(0);

/// Before the main loop. Not in QEMU: 11.2 loses the timer's events now and then, and a sleep lasts up to half a second there, although the timer is on.
pub fn start(is_pi: bool) {
    if is_pi && !cfg!(feature = "qemu-card") {
        set(BIT);
    }
}

/// `bit`: 0 to 15.
pub fn set(bit: u32) {
    const ON: u64 = 1 << 2;
    let bit = bit.min(15);
    let events = if bit > 0 { ON | u64::from(bit) << 4 } else { 0 };
    // SAFETY: the timer's events, which only this core gets. The other bits say what EL0 may do, where core 0 never is.
    unsafe { asm!("msr cntkctl_el1, {}", "isb", in(reg) events, options(nomem, nostack)) };
    NOW.store(bit, Relaxed);
}

/// Something came or is on its way, and what comes next is worth staying awake for so long.
pub fn not_for(us: u64) {
    NOT_BEFORE.fetch_max(time::micros() + us, Relaxed);
}

/// On another core: core 0 may have been waiting for this.
pub fn wake() {
    WOKEN.store(true, Release);
    // SAFETY: only wakes a core that sleeps, after it can see the word.
    unsafe { asm!("dsb sy", "sev", options(nostack)) };
}

/// Between two turns: whether it has slept.
pub fn rest() -> bool {
    let begin = time::micros();
    let took = begin - BEGAN.swap(begin, Relaxed);
    if took >= SHORT_US || begin < NOT_BEFORE.load(Relaxed) || NOW.load(Relaxed) == 0 {
        return false;
    }
    // Every atomic change in the last turn has left an event behind, as the end of an exclusive access is one, and `wfe` would return at once. So a first one
    // takes the old event away. That may have been the one of another core: hence the word, written before its event and read here after that.
    // SAFETY: waits for events: `sevl` makes the first, and the timer always brings another one, see `set`.
    unsafe { asm!("sevl", "wfe", options(nostack)) };
    if WOKEN.load(Acquire) {
        WOKEN.store(false, Relaxed);
        return false;
    }
    // SAFETY: as above.
    unsafe { asm!("wfe", options(nostack)) };
    let end = time::micros();
    BEGAN.store(end, Relaxed);
    ASLEEP.fetch_add(end - begin, Relaxed);
    true
}

pub fn asleep() -> u64 {
    ASLEEP.load(Relaxed)
}
