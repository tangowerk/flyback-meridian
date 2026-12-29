//! The kernel's memory. `linked_list_allocator` keeps its holes in one list, in the order of their addresses, and walks along it for each block
//! that is taken or given back. Whoever gives back ten thousand lines of text makes ten thousand holes: `sort` then had turns of 45 ms on a Pi, and
//! the sound of the game beside it had gaps.
//!
//! So small blocks have lists of their own, one for each size: taking and giving back is one step. They are cut from pieces that are never given
//! back, so the holes between larger blocks don't become many either. What was once needed for small blocks stays with them.
#![no_std]

use core::{alloc::Layout, ptr::{NonNull, null_mut}};

/// All small blocks begin at a multiple of this, and are as long as one.
const STEP: usize = 16;
/// The largest of them.
const SMALL: usize = 512;
/// What they are cut from.
const PIECE: usize = 64 << 10;

pub struct Heap {
    large: linked_list_allocator::Heap,
    /// For each size the block that was given back last. In it stands which one was before that.
    free: [*mut u8; SMALL / STEP],
    /// What is left of the last piece.
    next: *mut u8,
    left: usize,
    /// Bytes in `free` and `left`.
    idle: usize,
}

// SAFETY: the pointers are to memory that belongs to this heap alone.
unsafe impl Send for Heap {}

fn small(layout: Layout) -> Option<usize> {
    (layout.size() <= SMALL && layout.align() <= STEP).then(|| layout.size().max(1).div_ceil(STEP) - 1)
}

impl Heap {
    pub const fn empty() -> Self {
        Self { large: linked_list_allocator::Heap::empty(), free: [null_mut(); SMALL / STEP], next: null_mut(), left: 0, idle: 0 }
    }

    /// # Safety
    /// Once, with memory that nothing else uses.
    pub unsafe fn init(&mut self, start: *mut u8, size: usize) {
        // SAFETY: the caller's word.
        unsafe { self.large.init(start, size) }
    }

    pub fn allocate(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        let Some(class) = small(layout) else { return self.large.allocate_first_fit(layout).ok() };
        let size = (class + 1) * STEP;
        if let Some(block) = NonNull::new(self.free[class]) {
            // SAFETY: a block of ours that nobody has; `put` has written there which one was before it.
            self.free[class] = unsafe { block.cast::<*mut u8>().read() };
            self.idle -= size;
            return Some(block);
        }
        if self.left < size {
            let Ok(piece) = self.large.allocate_first_fit(Layout::from_size_align(PIECE, STEP).ok()?) else {
                // Hardly anything is left: perhaps there is still a hole for this one.
                return self.large.allocate_first_fit(Layout::from_size_align(size, STEP).ok()?).ok();
            };
            if self.left > 0 {
                // SAFETY: the rest of the last piece, some STEPs long.
                unsafe { self.put(self.next, self.left / STEP - 1) };
            }
            (self.next, self.left) = (piece.as_ptr(), PIECE);
            self.idle += PIECE;
        }
        let block = NonNull::new(self.next);
        // SAFETY: at most the end of the piece.
        self.next = unsafe { self.next.add(size) };
        self.left -= size;
        self.idle -= size;
        block
    }

    /// # Safety
    /// `block` is from `allocate` with the same `layout`, and nobody uses it any more.
    pub unsafe fn deallocate(&mut self, block: NonNull<u8>, layout: Layout) {
        match small(layout) {
            Some(class) => {
                // SAFETY: the caller's word.
                unsafe { self.put(block.as_ptr(), class) };
                self.idle += (class + 1) * STEP;
            }
            // SAFETY: the caller's word.
            None => unsafe { self.large.deallocate(block, layout) },
        }
    }

    /// # Safety
    /// `block` is ours, free, and as long as this class wants it.
    unsafe fn put(&mut self, block: *mut u8, class: usize) {
        // SAFETY: at least 16 bytes at a multiple of 16.
        unsafe { block.cast::<*mut u8>().write(self.free[class]) };
        self.free[class] = block;
    }

    /// Bytes that somebody has.
    pub fn used(&self) -> usize {
        self.large.used() - self.idle
    }

    /// Bytes that blocks of any size can still get. Those that wait for small ones don't count.
    pub fn free(&self) -> usize {
        self.large.free()
    }
}
