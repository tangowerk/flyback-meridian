//! Memory for an app. It may be nearly all of its 128 MB in small pieces: a list of all holes takes 0.1 ms on a Pi for each piece then
//! (measured with 64 MB in 110,000 pieces), talc's lists by size half a microsecond.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};

use talc::{DefaultBinning, base::Talc, source::Manual};

pub struct Heap {
    /// Those that help may ask for memory, too.
    busy: AtomicBool,
    lists: UnsafeCell<Talc<Manual, DefaultBinning>>,
    used: AtomicUsize,
    all: AtomicUsize,
}
// SAFETY: only `with` looks into it, one at a time.
unsafe impl Sync for Heap {}
// SAFETY: as `Sync`.
unsafe impl Send for Heap {}

impl Heap {
    pub const fn new() -> Self {
        Self { busy: AtomicBool::new(false), lists: UnsafeCell::new(Talc::new(Manual)), used: AtomicUsize::new(0), all: AtomicUsize::new(0) }
    }

    /// # Safety
    /// Nothing else is there between the two.
    pub unsafe fn begin(&self, start: usize, end: usize) {
        // SAFETY: said above.
        let heap = self.with(|lists| unsafe { lists.claim(start as *mut u8, end - start) });
        assert!(heap.is_some(), "no memory is left for it");
        self.all.store(end - start, Relaxed);
    }

    pub fn used(&self) -> usize {
        self.used.load(Relaxed)
    }

    pub fn all(&self) -> usize {
        self.all.load(Relaxed)
    }

    fn with<T>(&self, work: impl FnOnce(&mut Talc<Manual, DefaultBinning>) -> T) -> T {
        while self.busy.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: nobody else is here until `busy` is false again, and nothing in here gives up.
        let done = work(unsafe { &mut *self.lists.get() });
        self.busy.store(false, Release);
        done
    }
}

// SAFETY: talc's word, whose rules are those of `GlobalAlloc` but for sizes of 0, which Rust never asks for.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        let at = self.with(|lists| unsafe { lists.allocate(layout) });
        self.used.fetch_add(if at.is_some() { layout.size() } else { 0 }, Relaxed);
        at.map_or(null_mut(), |at| at.as_ptr())
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        self.used.fetch_sub(layout.size(), Relaxed);
        // SAFETY: as above.
        self.with(|lists| unsafe { lists.deallocate(at, layout) });
    }

    /// Without a copy, if there is a hole behind it.
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as above.
        if self.with(|lists| unsafe { lists.try_realloc_in_place(at, layout, size) }) {
            self.used.fetch_add(size.wrapping_sub(layout.size()), Relaxed);
            return at;
        }
        // SAFETY: whoever asks says that the size is good; the two don't overlap.
        unsafe {
            let new = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
            if !new.is_null() {
                new.copy_from_nonoverlapping(at, size.min(layout.size()));
                self.dealloc(at, layout);
            }
            new
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    #[test]
    fn nothing_lies_on_something_else() {
        let mut memory = vec![0u64; 1 << 17];
        let heap = Heap::new();
        // SAFETY: nobody else has it, and it is there until the end.
        unsafe { heap.begin(memory.as_mut_ptr() as usize, memory.as_mut_ptr() as usize + (8 << 17)) };
        assert_eq!((heap.used(), heap.all()), (0, 8 << 17));
        let mut have: Vec<(*mut u8, Layout, u8)> = Vec::new();
        let mut dice = 1u64;
        let mut next = |n: u64| {
            dice = dice.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (dice >> 33) % n
        };
        for i in 0..60_000 {
            let mark = i as u8;
            let size = 1 + next(3000) as usize;
            match next(3) {
                0 | 1 if have.len() < 400 => {
                    let layout = Layout::from_size_align(size, 1 << next(7)).unwrap();
                    // SAFETY: a good layout; what is there is written before it is read.
                    let at = unsafe { heap.alloc(layout) };
                    if !at.is_null() {
                        assert!((at as usize).is_multiple_of(layout.align()));
                        unsafe { at.write_bytes(mark, size) };
                        have.push((at, layout, mark));
                    }
                }
                what if !have.is_empty() => {
                    let (at, layout, before) = have.swap_remove(next(have.len() as u64) as usize);
                    // SAFETY: it was given out with this layout, and is given back once.
                    unsafe {
                        assert!(core::slice::from_raw_parts(at, layout.size()).iter().all(|b| *b == before));
                        if what == 1 {
                            let new = heap.realloc(at, layout, size);
                            assert!(!new.is_null() && core::slice::from_raw_parts(new, size.min(layout.size())).iter().all(|b| *b == before));
                            new.write_bytes(mark, size);
                            have.push((new, Layout::from_size_align(size, layout.align()).unwrap(), mark));
                        } else {
                            heap.dealloc(at, layout);
                        }
                    }
                }
                _ => {}
            }
            assert_eq!(heap.used(), have.iter().map(|h| h.1.size()).sum::<usize>());
        }
    }
}
