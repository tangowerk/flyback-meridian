//! Memory, in parts: the kernel's own, and one for each guest that is open; one of them runs on the other cores, or answers there. When it
//! crashes nobody can tell what in its part is still whole, so that is thrown away in one piece (`wipe`), and the others must never have been
//! touched halfway.
//!
//! Core 0 takes from the kernel's part, the others from that of the guest in front (`choose`), unless they make something that the kernel keeps (`for_kernel`).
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
/// So many can be open, and what each of them has.
pub const GUESTS: usize = 8;
const SIZE: usize = (GUEST.end - GUEST.start) / GUESTS;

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

    /// `None`: another core has crashed in here. Only core 0 is told, the others wait until it stops them.
    fn with<T>(&self, work: impl FnOnce(&mut Heap) -> T) -> Option<T> {
        let me = cores::current();
        loop {
            // Whoever is stopped with the lock would leave the heap halfway changed; whoever waits for it can be stopped.
            let masked = Masked::new();
            if self.owner.compare_exchange(FREE, me, Acquire, Relaxed).is_ok() {
                // SAFETY: this core has the lock.
                let result = work(unsafe { &mut *self.heap.get() });
                self.owner.store(FREE, Release);
                return Some(result);
            }
            drop(masked);
            if me == 0 && cores::has_crashed(self.owner.load(Relaxed)) {
                return None;
            }
            core::hint::spin_loop();
        }
    }
}

struct Parts {
    kernel: Part,
    guests: [Part; GUESTS],
}

#[global_allocator]
static PARTS: Parts = Parts { kernel: Part::new(), guests: [const { Part::new() }; GUESTS] };
/// The one the other cores work for.
static IN: AtomicUsize = AtomicUsize::new(0);
/// Whether a core makes something for the kernel right now.
static LENT: [AtomicBool; cores::CORES] = [const { AtomicBool::new(false) }; cores::CORES];
/// Parts that are whole: the firmware may leave less.
static THERE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: heaps that don't overlap; the address tells which one a block is of.
unsafe impl GlobalAlloc for Parts {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let core = cores::current();
        let part = if core == 0 || LENT[core].load(Relaxed) { &self.kernel } else { &self.guests[IN.load(Relaxed)] };
        match part.with(|heap| heap.allocate_first_fit(layout)) {
            Some(block) => block.map_or(null_mut(), |block| block.as_ptr()),
            None => broken(),
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let guests = GUEST.contains(&(block as usize));
        let part = if guests { &self.guests[(block as usize - GUEST.start) / SIZE] } else { &self.kernel };
        // SAFETY: the caller's word that it is one of ours.
        let done = part.with(|heap| unsafe { heap.deallocate(NonNull::new_unchecked(block), layout) });
        // The guest's will be wiped.
        if done.is_none() && !guests {
            broken();
        }
    }
}

fn broken() -> ! {
    panic!("a core has crashed in the kernel's memory");
}

/// `memory`: end of the RAM the firmware leaves us in the first GiB. Call once, with the MMU on.
pub fn init(memory: usize) {
    let there = memory.saturating_sub(GUEST.start).min(GUEST.len()) / SIZE;
    assert!(there > 0, "only {memory:#x} bytes of memory");
    THERE.store(there, Relaxed);
    // SAFETY: RAM that nothing else uses.
    PARTS.kernel.with(|heap| unsafe { heap.init(KERNEL.start as *mut u8, KERNEL.len()) });
    // SAFETY: the same.
    (0..there).for_each(|n| unsafe { wipe(n) });
}

/// How many guests have room.
pub fn guests() -> usize {
    THERE.load(Relaxed)
}

/// The guest whose memory the other cores take from now on. Only while they have nothing to do.
pub fn choose(guest: usize) {
    IN.store(guest.min(guests() - 1), Relaxed);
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

/// Of the guests' memory, after the others were stopped: one of them may have had the lock. That of the guest in front is still to be wiped.
pub fn unlock_guests() {
    PARTS.guests.iter().for_each(|g| g.owner.store(FREE, Release));
}

/// Bytes that a guest has.
pub fn guest_used(guest: usize) -> usize {
    PARTS.guests[guest].with(|heap| heap.used()).unwrap_or(0)
}

/// Bytes that the kernel may still take.
pub fn kernel_free() -> usize {
    KERNEL.len() - kernel_used()
}

/// Bytes that the kernel has.
pub fn kernel_used() -> usize {
    PARTS.kernel.with(|heap| heap.used()).unwrap_or(0)
}

/// All of a guest's memory is free again.
///
/// # Safety
/// Nobody may have anything of it any more, not even to give it back, and no other core may be at work.
pub unsafe fn wipe(guest: usize) {
    // SAFETY: only core 0 is here, see above.
    unsafe {
        let heap = &mut *PARTS.guests[guest].heap.get();
        *heap = Heap::empty();
        heap.init((GUEST.start + guest * SIZE) as *mut u8, SIZE);
    }
    unlock_guests();
}
