//! Memory for the emulators: their machines, states and games. Both cores use it. The rest of the kernel does without.

use linked_list_allocator::LockedHeap;

/// Free RAM on every Pi 4, also one with 1 GiB: behind the graphics chip's, before the firmware's.
const START: usize = 0x2100_0000;
const END: usize = 0x3800_0000;

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

/// `memory`: end of the RAM the firmware leaves us in the first GiB. Call once, with the MMU on.
pub fn init(memory: usize) {
    let end = END.min(memory);
    assert!(end > START, "only {memory:#x} bytes of memory");
    // SAFETY: RAM that nothing else uses.
    unsafe { HEAP.lock().init(START as *mut u8, end - START) };
}
