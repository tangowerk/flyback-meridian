//! The ARM generic timer.

use core::arch::asm;
use core::future::poll_fn;
use core::task::Poll;

pub fn micros() -> u64 {
    let (count, frequency): (u64, u64);
    // SAFETY: reads system registers.
    unsafe {
        asm!("isb", "mrs {}, cntpct_el0", "mrs {}, cntfrq_el0", out(reg) count, out(reg) frequency, options(nostack));
    }
    (count as u128 * 1_000_000 / frequency as u128) as u64
}

pub fn sleep(us: u64) {
    let end = micros() + us;
    while micros() < end {
        core::hint::spin_loop();
    }
}

/// Like `sleep`, but the main loop goes on meanwhile.
pub async fn pause(us: u64) {
    let _ = until::<()>(us, || None).await;
}

/// Asks once per turn of the main loop until there is an answer; `None` after `us`.
pub async fn until<T>(us: u64, mut answer: impl FnMut() -> Option<T>) -> Option<T> {
    let end = micros() + us;
    poll_fn(|_| match answer() {
        None if micros() < end => Poll::Pending,
        answer => Poll::Ready(answer),
    })
    .await
}
