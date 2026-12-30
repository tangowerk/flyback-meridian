//! The graphics chip for apps from files: an app that says it needs it (`luneo_beam_app::CHIP`) makes its own programs and lists, and lets the chip do them
//! with `svc #2` (boot.s), x0: where `emu::Draw`s are, x1: how many. It comes back when all of them are done.
//!
//! Nothing in a list is believed, nor looked at: the chip only sees the app's room, but for its code and constants, through its MMU with a table of ours
//! (chip_map.rs). Whatever else it wants to touch ends the app, and so does a list that isn't done in time.
//!
//! Core 0 has the chip for the effects and lends it (`Gpu::lend`), while core 1 is free. All of this here is on core 1, in the middle of the app's work.

use crate::{chip_map, cores, time, v3d::{Run, Work}};
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use core::task::Poll;
use luneo_beam_emu::{DRAWS, Draw};

/// The room whose app may use it, or NOBODY.
static LENT: AtomicUsize = AtomicUsize::new(NOBODY);
const NOBODY: usize = usize::MAX;
/// There is a job on its way: whoever stops core 1 now has to reset the chip.
static AT_WORK: AtomicBool = AtomicBool::new(false);
static LAST: AtomicU64 = AtomicU64::new(0);

/// Core 0, while core 1 is free.
pub fn give_to(room: Option<usize>) {
    AT_WORK.store(false, Relaxed);
    LAST.store(time::micros(), Relaxed);
    LENT.store(room.unwrap_or(NOBODY), Release);
}

/// When an app got it, or drew with it.
pub fn last_used() -> u64 {
    LAST.load(Relaxed)
}

/// Core 0, after it has stopped the others.
pub fn was_at_work() -> bool {
    AT_WORK.load(Acquire)
}

/// `svc #2`: as the kernel, but still with the app's map. A panic in here ends the app, with these words.
#[unsafe(no_mangle)]
extern "C" fn app_draws(jobs: usize, count: usize) {
    assert!(cores::current() == 1, "a processor that only helps can't draw");
    assert!(LENT.load(Acquire) == cores::room_of_now(), "it may only draw while it makes a picture, and needs the graphics chip for that");
    assert!((1..=DRAWS).contains(&count), "{count} jobs for the graphics chip");
    let at = cores::visited(jobs, count * size_of::<Draw>()).filter(|at| at.is_multiple_of(align_of::<Draw>())).expect("jobs that aren't in its room");
    AT_WORK.store(true, Release);
    for i in 0..count {
        // Once: others of the app may write there.
        // SAFETY: RAM in the room, and any numbers will do.
        let Draw { bin, render, lists, more, state } = unsafe { (at as *const Draw).add(i).read_volatile() };
        let mut run = Run::begin(Work { bin, render, lists, more, state });
        let done = loop {
            if let Poll::Ready(done) = run.poll() {
                break done;
            }
            core::hint::spin_loop();
        };
        // Said here once more what it wanted, also if it hangs since then.
        if let Some(v) = chip_map::violation() {
            panic!("the graphics chip wanted {:#x}, which isn't open to it ({})", v.at, v.by);
        }
        assert!(done.is_ok(), "the graphics chip isn't done with its job in time");
    }
    AT_WORK.store(false, Release);
    LAST.store(time::micros(), Relaxed);
}
