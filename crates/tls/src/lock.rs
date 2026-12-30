//! One at a time. The helper has only one processor and nobody ever waits there, but rustls wants everything to be fit for more.
#![allow(unsafe_code)]

use core::cell::UnsafeCell;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Relaxed, Release}};

pub struct Lock<T> {
    taken: AtomicBool,
    inside: UnsafeCell<T>,
}
// SAFETY: `with` lets one at a time at it.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(inside: T) -> Self {
        Self { taken: AtomicBool::new(false), inside: UnsafeCell::new(inside) }
    }

    /// `work` must neither panic nor come here again.
    pub fn with<R>(&self, work: impl FnOnce(&mut T) -> R) -> R {
        while self.taken.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: whoever is here has it alone until `taken` is false again.
        let result = work(unsafe { &mut *self.inside.get() });
        self.taken.store(false, Release);
        result
    }
}

impl<T> fmt::Debug for Lock<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Lock")
    }
}
