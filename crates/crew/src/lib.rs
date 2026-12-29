//! How several processors share the work of one guest. One asks (`Calls::work`), the others are there and wait for that (`Calls::help`), until it
//! lets them go (`Calls::end`). All of it lies in the guest's own memory: built into the kernel or in the program of an app from a file.
//!
//! Whoever helps comes and goes with every piece of work. When all have gone everything is as at the beginning, so it doesn't matter who
//! is there first the next time.

#![no_std]

use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

/// As `luneo_beam_emu::Job`.
pub type Job<'a> = &'a mut (dyn FnMut() + Send);

/// The one that asks has number 0.
pub const HANDS: usize = 3;

pub struct Calls {
    /// The jobs of now: where they are, how many, and the next one that nobody has taken.
    jobs: AtomicPtr<Job<'static>>,
    count: AtomicUsize,
    next: AtomicUsize,
    /// How many are there, with the one that asks.
    hands: AtomicUsize,
    /// What each is to do. It answers with NOTHING.
    call: [AtomicUsize; HANDS],
}
const NOTHING: usize = 0;
const JOBS: usize = 1;
const OVER: usize = 2;

impl Default for Calls {
    fn default() -> Self {
        Self::new()
    }
}

impl Calls {
    pub const fn new() -> Self {
        let [count, next, hands] = [const { AtomicUsize::new(0) }; 3];
        Self { jobs: AtomicPtr::new(core::ptr::null_mut()), count, next, hands, call: [const { AtomicUsize::new(NOTHING) }; HANDS] }
    }

    /// So many are there from here on, or on their way: each must come to `help` with a number of its own, from 1.
    pub fn begin(&self, hands: usize) {
        self.hands.store(hands.clamp(1, HANDS), Ordering::Relaxed);
    }

    pub fn hands(&self) -> usize {
        self.hands.load(Ordering::Relaxed).max(1)
    }

    /// Lets them go. Whoever wants to be sure that they have gone waits for that elsewhere.
    pub fn end(&self) {
        (1..self.hands.swap(1, Ordering::Relaxed)).for_each(|n| self.ring(n, OVER));
    }

    fn ring(&self, n: usize, what: usize) {
        self.call[n].store(what, Ordering::Release);
        wake();
    }

    /// Does jobs until `end`.
    pub fn help(&self, n: usize) {
        let mine = &self.call[n];
        loop {
            match mine.load(Ordering::Acquire) {
                NOTHING => sleep(),
                JOBS => {
                    self.take_jobs();
                    mine.store(NOTHING, Ordering::Release);
                }
                _ => {
                    mine.store(NOTHING, Ordering::Release);
                    return;
                }
            }
        }
    }

    fn take_jobs(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.count.load(Ordering::Relaxed) {
                return;
            }
            // SAFETY: `work` waits until all are done, and every number is given out once.
            let job = unsafe { &mut *self.jobs.load(Ordering::Relaxed).add(i) };
            job();
        }
    }

    /// Does all of them and returns when the last one is done.
    ///
    /// # Safety
    /// Only by the one that asks, between `begin` and `end`, and never by a job.
    pub unsafe fn work(&self, jobs: &mut [Job]) {
        let (hands, count) = (self.hands(), jobs.len());
        if hands == 1 || count < 2 {
            return jobs.iter_mut().for_each(|job| job());
        }
        // Nobody helps yet: the ones before have all gone to sleep. The first one is for this processor.
        self.jobs.store(jobs.as_mut_ptr().cast(), Ordering::Relaxed);
        self.count.store(count, Ordering::Relaxed);
        self.next.store(1, Ordering::Relaxed);
        let helping = 1..hands.min(count);
        helping.clone().for_each(|n| self.ring(n, JOBS));
        // SAFETY: as in `take_jobs`; nobody else gets number 0.
        unsafe { (*jobs.as_mut_ptr())() };
        self.take_jobs();
        for n in helping {
            // On the Pi the kernel stops all of them if one never comes back.
            while self.call[n].load(Ordering::Acquire) != NOTHING {
                core::hint::spin_loop();
            }
        }
    }
}

/// Until something happens, or a little earlier.
#[cfg(target_os = "none")]
fn sleep() {
    // SAFETY: waits for an event.
    unsafe { core::arch::asm!("wfe", options(nomem, nostack)) };
}

#[cfg(target_os = "none")]
fn wake() {
    // SAFETY: only wakes a processor that sleeps.
    unsafe { core::arch::asm!("dsb sy", "sev", options(nostack)) };
}

#[cfg(not(target_os = "none"))]
fn sleep() {
    core::hint::spin_loop();
}

#[cfg(not(target_os = "none"))]
fn wake() {}
