//! Memory, in parts: the kernel's own, and a room for each guest that is open; one of them runs on the other cores, or answers there. When it
//! crashes nobody can tell what in its room is still whole, so that is thrown away in one piece (`wipe`), and the others must never have been
//! touched halfway.
//!
//! The kernel takes from its own part, a guest from its room (cores.rs `visit`). Neither gives anything back to the other: the kernel looks at
//! what a guest leaves in its room and takes a copy (`Own`), and what a guest is told lies in the tray, which it can only read.

use crate::{cores, gic::Masked};
use alloc::{boxed::Box, string::String, vec::Vec};
use core::alloc::{GlobalAlloc, Layout};
use core::any::Any;
use core::cell::UnsafeCell;
use core::ops::Range;
use core::ptr::{NonNull, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use core::task::Poll;
use linked_list_allocator::Heap;
use luneo_beam_emu::{Error, MOST, Wish};
use luneo_beam_home::{Entry, Fault};

/// Free RAM on every Pi 4, also one with 1 GiB: behind the graphics chip's, before the firmware's.
pub const KERNEL: Range<usize> = 0x2100_0000..0x2800_0000;
pub const GUEST: Range<usize> = 0x2800_0000..0x3800_0000;
/// So many can be open, and what each of them has.
pub const GUESTS: usize = 8;
pub const SIZE: usize = (GUEST.end - GUEST.start) / GUESTS;
/// What the guest is told for one piece of work. post.rs tests the RAM behind it.
pub const TRAY: Range<usize> = 0x1400_0000..0x1800_0000;
/// Two pictures for each guest, beside its room and as open to it: it draws one while the kernel shows the other. Whole blocks of the memory
/// map, which never changes for them.
pub const PICTURES: Range<usize> = 0x1800_0000..0x1A00_0000;
const PICTURE: usize = 2 << 20;
/// Pixels of the largest one: as `Machine::video` says.
pub const LARGEST_PICTURE: (usize, usize) = (768, 576);
const _: () = assert!(PICTURES.end - PICTURES.start == GUESTS * 2 * PICTURE && LARGEST_PICTURE.0 * LARGEST_PICTURE.1 * 4 <= PICTURE);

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
            // Whoever is stopped with the lock would leave the heap halfway changed; whoever waits for it can be stopped. A guest can't
            // mask anything, and its room is lost anyway when it is stopped.
            let masked = cores::room().is_none().then(Masked::new);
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

/// At the beginning of each room, for the guest itself: it may write all over it, and only hurts itself. The kernel follows no pointer in here.
#[repr(C, align(64))]
pub struct Room {
    part: Part,
    pub calls: cores::Calls,
    /// Where the guest has what it is.
    root: AtomicPtr<()>,
    /// Its last answer: the kernel may still look at it, so it is given back when the guest works again.
    answer: UnsafeCell<Option<Box<dyn Any>>>,
}
const HEAD: usize = 4096;
const _: () = assert!(size_of::<Room>() <= HEAD);

impl Room {
    pub fn at(address: usize) -> &'static Room {
        // SAFETY: `init` has made one at the beginning of each room, and any bits in the parts that others than the guest look at are fine.
        unsafe { &*(address as *const Room) }
    }

    pub fn of(guest: usize) -> &'static Room {
        Self::at(start(guest))
    }
}

/// Where a room begins.
pub fn start(guest: usize) -> usize {
    GUEST.start + guest.min(GUESTS - 1) * SIZE
}

/// Where a guest has its two pictures.
pub fn pictures(guest: usize) -> Range<usize> {
    let start = PICTURES.start + guest.min(GUESTS - 1) * 2 * PICTURE;
    start..start + 2 * PICTURE
}

/// Guest: one of its pictures, 0 or 1, to draw it. `None`: not so large.
pub fn canvas(side: usize, pixels: usize) -> Option<&'static mut [u32]> {
    let guest = (cores::room()? - GUEST.start) / SIZE;
    let start = pictures(guest).start + (side & 1) * PICTURE;
    // SAFETY: RAM for this, always mapped here; the kernel shows the other one, and only core 1 draws.
    (pixels * 4 <= PICTURE).then(|| unsafe { core::slice::from_raw_parts_mut(start as *mut u32, pixels) })
}

/// Kernel: the picture that a guest has drawn. If it scribbles there later it is an ugly picture and nothing else: every number is a colour.
pub fn drawn(guest: usize, side: usize, pixels: usize) -> &'static [u32] {
    assert!(pixels * 4 <= PICTURE);
    // SAFETY: see above.
    unsafe { core::slice::from_raw_parts((pictures(guest).start + (side & 1) * PICTURE) as *const u32, pixels) }
}

struct Kernel(Part);

#[global_allocator]
static KERNELS: Kernel = Kernel(Part::new());
/// Rooms that are whole: the firmware may leave less.
static THERE: AtomicUsize = AtomicUsize::new(0);
/// Core 1 puts something on the tray, and how much there is.
static FILLING: AtomicBool = AtomicBool::new(false);
static FILLED: AtomicUsize = AtomicUsize::new(0);

// SAFETY: heaps that don't overlap; the address tells which one a block is of.
unsafe impl GlobalAlloc for Kernel {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let part = match cores::room() {
            Some(room) => &Room::at(room).part,
            None if FILLING.load(Relaxed) && cores::current() == 1 => return on_tray(layout),
            None => &self.0,
        };
        match part.with(|heap| heap.allocate_first_fit(layout)) {
            Some(block) => block.map_or(null_mut(), |block| block.as_ptr()),
            None => broken(),
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let address = block as usize;
        let part = match cores::room() {
            Some(room) if (room..room + SIZE).contains(&address) => &Room::at(room).part,
            Some(_) => panic!("gives back {address:#x}, which isn't its own"),
            // The tray is emptied in one go, and so is a room. The kernel stays away from a list that a guest can write.
            None if TRAY.contains(&address) || GUEST.contains(&address) => return,
            None => &self.0,
        };
        // SAFETY: the caller's word that it is one of ours.
        if part.with(|heap| unsafe { heap.deallocate(NonNull::new_unchecked(block), layout) }).is_none() {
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
    KERNELS.0.with(|heap| unsafe { heap.init(KERNEL.start as *mut u8, KERNEL.len()) });
    // SAFETY: the same.
    (0..there).for_each(|n| unsafe { wipe(n) });
    crate::mmu::make_rooms();
}

/// How many guests have room.
pub fn guests() -> usize {
    THERE.load(Relaxed)
}

/// Whether one of the other cores was at the kernel's memory when it crashed: then nothing can be saved.
pub fn is_broken() -> bool {
    !matches!(KERNELS.0.owner.load(Acquire), FREE | 0)
}

/// Bytes that a guest has, by its own word.
pub fn guest_used(guest: usize) -> usize {
    // SAFETY: a number in RAM. Whoever runs there may change it meanwhile: nothing depends on it.
    unsafe { (*Room::of(guest).part.heap.get()).used() }.min(SIZE)
}

/// Bytes that the kernel may still take.
pub fn kernel_free() -> usize {
    KERNEL.len() - kernel_used()
}

/// Bytes that the kernel has.
pub fn kernel_used() -> usize {
    KERNELS.0.with(|heap| heap.used()).unwrap_or(0)
}

/// All of a room is free again.
///
/// # Safety
/// No core may be at work for this guest.
pub unsafe fn wipe(guest: usize) {
    let at = start(guest);
    let (part, calls, root) = (Part::new(), cores::Calls::new(), AtomicPtr::new(null_mut()));
    // SAFETY: nobody is there, see above.
    unsafe {
        (at as *mut Room).write(Room { part, calls, root, answer: UnsafeCell::new(None) });
        (*Room::at(at).part.heap.get()).init((at + HEAD) as *mut u8, SIZE - HEAD);
    }
}

/// The same for another guest than the one before, of which nothing is left to read then. Takes milliseconds.
///
/// # Safety
/// As `wipe`.
pub unsafe fn scrub(guest: usize) {
    // SAFETY: nobody is there, see above.
    unsafe {
        core::ptr::write_bytes(start(guest) as *mut u8, 0, SIZE);
        core::ptr::write_bytes(pictures(guest).start as *mut u8, 0, pictures(guest).len());
        wipe(guest);
    }
}

fn on_tray(layout: Layout) -> *mut u8 {
    let from = (TRAY.start + FILLED.load(Relaxed)).next_multiple_of(layout.align());
    let Some(end) = from.checked_add(layout.size()).filter(|end| *end <= TRAY.end) else { return null_mut() };
    FILLED.store(end - TRAY.start, Relaxed);
    from as *mut u8
}

/// On core 1: what `make` makes, all of it on the tray. It must not refer to anything elsewhere: an `Arc` that is cloned does.
pub fn fill_tray<A>(make: impl FnOnce() -> A) -> *const A {
    empty_tray();
    FILLING.store(true, Relaxed);
    let made = Box::into_raw(Box::new(make()));
    FILLING.store(false, Relaxed);
    made
}

/// The next guest shall not read what this one was told.
pub fn empty_tray() {
    FILLING.store(false, Relaxed);
    // SAFETY: only core 1 uses the tray, and nothing there is needed any more.
    unsafe { core::ptr::write_bytes(TRAY.start as *mut u8, 0, FILLED.swap(0, Relaxed)) };
}

/// Guest: a value of its own, made by the first who asks. The kernel can find it (`root`).
pub fn own_root<T: Default>() -> Option<&'static mut T> {
    let room = Room::at(cores::room()?);
    if room.root.load(Relaxed).is_null() {
        room.root.store(Box::into_raw(Box::<T>::default()).cast(), Relaxed);
    }
    // SAFETY: only core 1 asks, once in each piece of work, always for the same type.
    Some(unsafe { &mut *room.root.load(Relaxed).cast() })
}

/// Guest: keeps an answer until it works again.
pub fn leave<R: 'static>(answer: R) -> *const R {
    let answer = Box::new(answer);
    let at = &raw const *answer;
    if let Some(room) = cores::room() {
        // SAFETY: only core 1 comes here.
        unsafe { *Room::at(room).answer.get() = Some(answer) };
    }
    at
}

/// Guest: gives back its last answer.
pub fn forget_answer() {
    if let Some(room) = cores::room() {
        // SAFETY: as in `leave`; the kernel doesn't look any more.
        drop(unsafe { (*Room::at(room).answer.get()).take() });
    }
}

/// Kernel, on core 1: what lies in the room of the guest that has just worked. No guest can make the kernel look elsewhere with it.
///
/// # Safety
/// The guest must have put a `T` there. What it refers to is to be looked at with `check` only.
pub unsafe fn left<'a, T>(at: *const T) -> &'a T {
    assert!(size_of::<T>() == 0 || at.is_aligned() && cores::is_visited(at as usize, size_of::<T>()), "its answer isn't in its room");
    // SAFETY: see above.
    unsafe { &*at }
}

/// The root of the guest that has just worked.
///
/// # Safety
/// It must be a `T`.
pub unsafe fn root<'a, T>(guest: usize) -> Option<&'a T> {
    let at = Room::of(guest).root.load(Relaxed);
    // SAFETY: see above.
    (!at.is_null()).then(|| unsafe { left(at.cast()) })
}

/// The same for a slice.
pub fn check<T>(slice: &[T]) -> &[T] {
    assert!(slice.is_empty() || cores::is_visited(slice.as_ptr() as usize, size_of_val(slice)), "a part of its answer isn't in its room");
    slice
}

/// A copy of what a guest has left, with nothing in it that is still the guest's.
pub trait Own {
    fn own(&self) -> Self;
}

macro_rules! plain {
    ($($t:ty)*) => { $(impl Own for $t { fn own(&self) -> Self { *self } })* };
}
plain!(() bool u8 u32 u64 usize);

impl Own for String {
    fn own(&self) -> Self {
        String::from_utf8_lossy(check(self.as_bytes())).into_owned()
    }
}

impl<T: Own> Own for Vec<T> {
    fn own(&self) -> Self {
        check(self).iter().map(Own::own).collect()
    }
}

impl<T: Own> Own for Option<T> {
    fn own(&self) -> Self {
        self.as_ref().map(Own::own)
    }
}

impl<T: Own, E: Own> Own for Result<T, E> {
    fn own(&self) -> Self {
        self.as_ref().map(Own::own).map_err(Own::own)
    }
}

impl<T: Own> Own for Poll<T> {
    fn own(&self) -> Self {
        match self {
            Poll::Ready(value) => Poll::Ready(value.own()),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<A: Own, B: Own> Own for (A, B) {
    fn own(&self) -> Self {
        (self.0.own(), self.1.own())
    }
}

impl Own for Entry {
    /// Without a picture: machines have none, and it would be shared.
    fn own(&self) -> Self {
        Self { name: self.name.own(), kind: self.kind, size: self.size, time: self.time, picture: None }
    }
}

impl Own for Fault {
    fn own(&self) -> Self {
        match self {
            Fault::Other(why) => Fault::Other(why.own()),
            // Nothing but a number.
            other => other.clone(),
        }
    }
}

impl Own for Error {
    fn own(&self) -> Self {
        match self {
            Error::Game(why) => Error::Game(why.own()),
            Error::Roms(roms) => Error::Roms(check(roms).to_vec()),
            other => other.clone(),
        }
    }
}

impl Own for Wish {
    fn own(&self) -> Self {
        match self {
            Wish::Names => Wish::Names,
            Wish::Journal => Wish::Journal,
            Wish::Read { file, from, len } => {
                // Core 0 makes room for it.
                assert!(*len <= MOST, "it wants to read {len} bytes at once");
                Wish::Read { file: file.own(), from: *from, len: *len }
            }
            Wish::Write { file, from, data } => {
                assert!(data.len() <= MOST, "it wants to write {} bytes at once", data.len());
                Wish::Write { file: file.own(), from: *from, data: check(data).to_vec() }
            }
        }
    }
}
