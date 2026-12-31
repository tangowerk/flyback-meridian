//! Core 0 sleeps between two turns of the main loop when the last one was a short one. Asking everybody without a pause makes the chip some degrees warmer,
//! also while a game runs: core 0 waits most of the time there, too.
//!
//! Why nothing comes later for it: the timer wakes it with an event at least every `1 << BIT + 1` ticks, whatever happens. That is a small part of what a turn may take
//! anyway, so all that can wait for a turn (the sound's ring, frames of the network, the vsync, the radio) can wait for this. It takes no interrupt, and another
//! core that is done with its work ends it at once (`wake`). Who would notice says `not_now` or `not_for`: transfers that go from one turn to the next, where each would cost a sleep.

use crate::time;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};

/// Of the timer's 54 MHz: the event comes whenever this bit becomes 1, every 76 us.
const BIT: u32 = 11;
/// The bit now; below 1 it never sleeps. Only tests change it.
static NOW: AtomicU32 = AtomicU32::new(0);
/// Another core is done with something.
static WOKEN: AtomicBool = AtomicBool::new(false);
/// The next turn has to come at once.
static NOT_NOW: AtomicBool = AtomicBool::new(false);
/// And all of them until then, in microseconds.
static NOT_BEFORE: AtomicU64 = AtomicU64::new(0);
/// Microseconds asleep since the start.
static ASLEEP: AtomicU64 = AtomicU64::new(0);
/// Turns that were short.
static QUIET: AtomicU64 = AtomicU64::new(0);
/// When the last turn began.
static BEGAN: AtomicU64 = AtomicU64::new(0);
/// Who has been at something for longer is probably not done with it: pictures, commands and copies go on in pieces, one a turn. When nothing happens a turn takes 30 us.
const SHORT_US: u64 = 100;

/// Before the main loop. `bit`: 0 to 15, 0 is off.
pub fn set(bit: u32) {
    const ON: u64 = 1 << 2;
    let bit = bit.min(15);
    // EL1 may set this up for itself, and only this core gets the events.
    // SAFETY: the timer's events for this core, and nothing about who may read it: that is for EL0, which core 0 never enters.
    unsafe { asm!("msr cntkctl_el1, {}", "isb", in(reg) if bit > 0 { ON | u64::from(bit) << 4 } else { 0 }, options(nomem, nostack)) };
    NOW.store(bit, Relaxed);
}

pub fn start() {
    set(BIT);
}

/// Somebody waits for what comes within microseconds, and asks again in the next turn.
pub fn not_now() {
    NOT_NOW.store(true, Relaxed);
}

/// Something was there, and more of it may follow soon.
pub fn not_for(us: u64) {
    NOT_BEFORE.store(time::micros() + us, Relaxed);
}

/// On another core: core 0 has been waiting for this.
pub fn wake() {
    WOKEN.store(true, Release);
    // SAFETY: only wakes a core that sleeps, after it can see the word.
    unsafe { asm!("dsb sy", "sev", options(nostack)) };
}

/// Between two turns: whether it has slept.
pub fn rest() -> bool {
    let begin = time::micros();
    let was_short = begin - BEGAN.swap(begin, Relaxed) < SHORT_US;
    QUIET.fetch_add(was_short as u64, Relaxed);
    if NOT_NOW.swap(false, Relaxed) || !was_short || begin < NOT_BEFORE.load(Relaxed) || NOW.load(Relaxed) == 0 {
        return false;
    }
    // Every atomic operation of the last turn has left an event behind (a store that ends an exclusive access is one): the first `wfe` takes it away. That of
    // another core may have been the same one, so there is a word for it, too: it is written before the event, and read here after the old one is gone.
    // SAFETY: waits for events: the first is there, and the timer always brings another one, see `set`.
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

#[cfg(feature = "test-keys")]
pub fn quiet() -> u64 {
    QUIET.load(Relaxed)
}

/// Microseconds since the start.
pub fn asleep() -> u64 {
    ASLEEP.load(Relaxed)
}
