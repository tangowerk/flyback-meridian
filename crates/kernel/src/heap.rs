//! Memory, in two parts: the kernel's own, and that of the guest that runs on the other cores. When a guest crashes nobody can tell what in its
//! part is still whole, so that is thrown away in one piece (`wipe`), and the kernel's must never have been touched halfway.
//!
//! Core 0 takes from the kernel's part, the others from the guest's, unless they make something that the kernel keeps (`for_kernel`).
//! Everybody can give back everything.

use crate::{cores, gic::Masked};
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ops::Range;
use core::ptr::{NonNull, null_mut};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use linked_list_allocator::Heap;

/// Free RAM on every Pi 4, also one with 1 GiB: behind the graphics chip's, before the firmware's.
const KERNEL: Range<usize> = 0x2100_0000..0x2800_0000;
const GUEST: Range<usize> = 0x2800_0000..0x3800_0000;

struct Part {
    /// The core that is at it, or FREE.
    owner: AtomicUsize,
    heap: UnsafeCell<Heap>,
}
// SAFETY: `with` lets one core at a time at the heap.
unsafe impl Sync for Part {}
const FREE: usize = usize::MAX;

impl Part {
    const fn new() -> Self {
        Self { owner: AtomicUsize::new(FREE), heap: UnsafeCell::new(Heap::empty()) }
    }

    fn with<T>(&self, work: impl FnOnce(&mut Heap) -> T) -> T {
        // Whoever is stopped in here would leave it locked and halfway changed.
        let _masked = Masked::new();
        while self.owner.compare_exchange_weak(FREE, cores::current(), Acquire, Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: this core has the lock.
        let result = work(unsafe { &mut *self.heap.get() });
        self.owner.store(FREE, Release);
        result
    }
}

struct Parts {
    kernel: Part,
    guest: Part,
}

#[global_allocator]
static PARTS: Parts = Parts { kernel: Part::new(), guest: Part::new() };
/// Whether a core makes something for the kernel right now.
static LENT: [AtomicBool; cores::CORES] = [const { AtomicBool::new(false) }; cores::CORES];
static END: AtomicUsize = AtomicUsize::new(0);

// SAFETY: two heaps that don't overlap; the address tells which one a block is of.
unsafe impl GlobalAlloc for Parts {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let core = cores::current();
        let part = if core == 0 || LENT[core].load(Relaxed) { &self.kernel } else { &self.guest };
        part.with(|heap| heap.allocate_first_fit(layout)).map_or(null_mut(), |block| block.as_ptr())
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let part = if GUEST.contains(&(block as usize)) { &self.guest } else { &self.kernel };
        // SAFETY: the caller's word that it is one of ours.
        part.with(|heap| unsafe { heap.deallocate(NonNull::new_unchecked(block), layout) });
    }
}

/// `memory`: end of the RAM the firmware leaves us in the first GiB. Call once, with the MMU on.
pub fn init(memory: usize) {
    let end = GUEST.end.min(memory);
    assert!(end > GUEST.start, "only {memory:#x} bytes of memory");
    END.store(end, Relaxed);
    // SAFETY: RAM that nothing else uses.
    PARTS.kernel.with(|heap| unsafe { heap.init(KERNEL.start as *mut u8, KERNEL.len()) });
    // SAFETY: the same.
    unsafe { wipe() };
}

/// What this core makes in `work` may stay with the kernel after the guest is gone.
pub fn for_kernel<T>(work: impl FnOnce() -> T) -> T {
    let mine = &LENT[cores::current()];
    let before = mine.swap(true, Relaxed);
    let result = work();
    mine.store(before, Relaxed);
    result
}

/// Of a core that was stopped in the middle of something. True: in the middle of `for_kernel`.
pub fn forget_lent(core: usize) -> bool {
    LENT[core].swap(false, Relaxed)
}

/// Whether one of the other cores was at the kernel's memory when it crashed: then nothing can be saved.
pub fn is_broken() -> bool {
    !matches!(PARTS.kernel.owner.load(Acquire), FREE | 0)
}

/// Bytes that the guest has.
pub fn guest_used() -> usize {
    PARTS.guest.with(|heap| heap.used())
}

/// Bytes that the kernel has.
pub fn kernel_used() -> usize {
    PARTS.kernel.with(|heap| heap.used())
}

/// All of the guest's memory is free again.
///
/// # Safety
/// Nobody may have anything of it any more, not even to give it back, and no other core may be at work.
pub unsafe fn wipe() {
    // SAFETY: only core 0 is here, see above.
    unsafe {
        *PARTS.guest.heap.get() = Heap::empty();
        (*PARTS.guest.heap.get()).init(GUEST.start as *mut u8, END.load(Relaxed) - GUEST.start);
    }
    PARTS.guest.owner.store(FREE, Release);
}
