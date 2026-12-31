//! Counts what each thread has allocated, and the most it had.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

/// More than this at once is as if there were no memory: the program ends, and `main.rs` keeps the case.
const MOST: usize = 2 << 30;

/// Who first has more than this is told, for `damage case`.
pub static TELL: AtomicIsize = AtomicIsize::new(isize::MAX);

pub struct Counting;

#[derive(Clone, Copy, Default)]
struct Held {
    now: isize,
    most: isize,
    from: isize,
}

thread_local!(static HELD: Cell<Held> = const { Cell::new(Held { now: 0, most: 0, from: isize::MAX / 2 }) });

fn count(by: isize) {
    _ = HELD.try_with(|cell| {
        let mut h = cell.get();
        h.now += by;
        h.most = h.most.max(h.now);
        cell.set(h);
        if h.now.saturating_sub(h.from) > TELL.load(Relaxed) {
            TELL.store(isize::MAX, Relaxed);
            eprintln!("{}", std::backtrace::Backtrace::force_capture());
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() > MOST {
            return std::ptr::null_mut();
        }
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() > MOST {
            return std::ptr::null_mut();
        }
        count(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }
}

/// The most this thread had at once beyond what it had before, in bytes, while `f` ran.
pub fn most<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = HELD.get().now;
    HELD.set(Held { now: before, most: before, from: before });
    let made = f();
    (made, (HELD.get().most - before) as usize)
}
