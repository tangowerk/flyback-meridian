//! Memory, in parts: the kernel's own, and a room for each guest that is open; one of them runs on the other cores, or answers there. When it
//! crashes nobody can tell what in its room is still whole, so that is thrown away in one piece (`wipe`), and the others must never have been
//! touched halfway.
//!
//! The kernel takes from its own part, a guest from its room (cores.rs `visit`). Neither gives anything back to the other: the kernel looks at
//! the bytes that a guest leaves in its room and makes values of its own of them (`emu::answer`), and what a guest is told lies in the tray, which it can only read.

use crate::{cores, gic::Masked};
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ops::Range;
use core::ptr::{NonNull, null_mut};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use linked_list_allocator::Heap;
use flyback_package::{self as app, App};
#[cfg(feature = "probe")]
use flyback_emu::Zone;
pub use flyback_emu::answer::LARGEST_PICTURE;

/// Free RAM on every Pi 4, also one with 1 GiB: behind the graphics chip's, before the firmware's.
pub const KERNEL: Range<usize> = 0x2100_0000..0x2800_0000;
pub const GUEST: Range<usize> = 0x2800_0000..0x3800_0000;
/// So many can be open, and what each of them has.
pub const GUESTS: usize = 8;
pub const SIZE: usize = (GUEST.end - GUEST.start) / GUESTS;
/// Apps from files have larger rooms where there is RAM for them, behind what a recording takes, as many as there is RAM for. They are numbered behind the others, and what
/// is in them is only the app's business: program, heap, and the pictures at the end (`flyback_package`).
const APP: usize = 0x6000_0000;
pub const APPS: usize = 8;
/// All of both kinds.
pub const ROOMS: usize = GUESTS + APPS;
const _: () = assert!(SIZE == app::SMALL_ROOM);
/// What the guest is told for one piece of work. post.rs tests the RAM behind it.
pub const TRAY: Range<usize> = 0x1400_0000..0x1800_0000;
/// Two pictures for each guest, beside its room and as open to it: it draws one while the kernel shows the other. Whole blocks of the memory
/// map, which never changes for them.
pub const PICTURES: Range<usize> = 0x1800_0000..0x1A00_0000;
/// The room of the kernel's helper (cores.rs, "clerk").
pub const CLERK: Range<usize> = PICTURES.end..PICTURES.end + app::HELPER_ROOM;
/// Memory for tools (tools.rs), in small units. On a Pi with 1 GB recordings go there, too.
pub const TOOLS: Range<usize> = CLERK.end..0x2000_0000;
const PICTURE: usize = 2 << 20;
const _: () = assert!(PICTURE == app::PICTURE && PICTURES.end - PICTURES.start == GUESTS * 2 * PICTURE && LARGEST_PICTURE.0 * LARGEST_PICTURE.1 * 4 <= PICTURE);

struct Part<H = Heap> {
    /// The core that is at it, or FREE.
    owner: AtomicUsize,
    heap: UnsafeCell<H>,
}
// SAFETY: `with` lets one core at a time at the heap.
unsafe impl<H> Sync for Part<H> {}
const FREE: usize = usize::MAX;

impl<H> Part<H> {
    const fn new(heap: H) -> Self {
        Self { owner: AtomicUsize::new(FREE), heap: UnsafeCell::new(heap) }
    }

    /// `None`: another core has crashed in here. Only core 0 is told, the others wait until it stops them.
    fn with<T>(&self, work: impl FnOnce(&mut H) -> T) -> Option<T> {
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
    /// Ticks of the timer that its jobs for several cores took, all together.
    #[cfg(feature = "bench")]
    pub shared: core::sync::atomic::AtomicU64,
    /// Where the guest has what it is.
    root: AtomicPtr<()>,
    /// Whether it has that memory for code, and nobody has taken it yet.
    code: AtomicBool,
    /// Its last answer (`emu::answer`).
    sheet: UnsafeCell<Vec<u8>>,
}
const HEAD: usize = 4096;
/// At the end of the room of a machine that makes code of its own: only there the guest may run what it has written. Whole blocks of the map.
pub const CODE: usize = 4 << 20;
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
    if is_app(guest) { APP + (guest - GUESTS).min(APPS - 1) * app::ROOM } else { GUEST.start + guest * SIZE }
}

/// Whether this is one of the large rooms, which are only for apps from files.
pub fn is_app(guest: usize) -> bool {
    guest >= GUESTS
}

/// Whether an app from a file is in there.
pub fn has_file(guest: usize) -> bool {
    is_app(guest) || FROM_FILE[guest].load(Relaxed)
}

pub fn size(guest: usize) -> usize {
    if is_app(guest) { app::ROOM } else { SIZE }
}

/// The rooms for apps from files: the large ones, or on a Pi with 1 GB those that the others have, for apps that say that this is enough.
pub fn for_files() -> Range<usize> {
    match large() {
        _ if cfg!(feature = "unguarded") => 0..0,
        none if none.is_empty() => 0..guests(),
        large => large,
    }
}

/// None on a Pi with 1 GB.
pub fn large() -> Range<usize> {
    let there = if cfg!(feature = "unguarded") { 0 } else { crate::post::size().min(APP + APPS * app::ROOM).saturating_sub(APP) / app::ROOM };
    GUESTS..GUESTS + there
}

/// Whether an app or a tool has been in there: the test of the RAM stays away from it.
pub fn is_used(part: Range<usize>) -> bool {
    if part.start < TOOLS.end && TOOLS.start < part.end && crate::tools::is_begun() {
        return true;
    }
    LOADED.iter().enumerate().any(|(n, loaded)| loaded.load(Relaxed) && part.start < start(GUESTS + n) + app::ROOM && start(GUESTS + n) < part.end)
}

/// Where a guest has its two pictures.
pub fn pictures(guest: usize) -> Range<usize> {
    let start = if is_app(guest) { start(guest) + app::PICTURES } else { PICTURES.start + guest * 2 * PICTURE };
    start..start + 2 * PICTURE
}

/// Guest: one of its pictures, 0 or 1, to draw it. `None`: not so large.
#[cfg(feature = "probe")]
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

/// Its shell takes and gives back tens of thousands of small blocks, beside a game whose sound can't wait.
struct Kernel(Part<flyback_heap::Heap>);

#[global_allocator]
static KERNELS: Kernel = Kernel(Part::new(flyback_heap::Heap::empty()));
/// Rooms that are whole: the firmware may leave less.
static THERE: AtomicUsize = AtomicUsize::new(0);
static LOADED: [AtomicBool; APPS] = [const { AtomicBool::new(false) }; APPS];
/// Which of the small rooms have an app from a file.
static FROM_FILE: [AtomicBool; GUESTS] = [const { AtomicBool::new(false) }; GUESTS];
/// Bytes that a guest has, by its own word, after its last work.
static USED: [AtomicUsize; ROOMS] = [const { AtomicUsize::new(0) }; ROOMS];
/// Core 1 puts something on the tray, and how much there is.
static FILLING: AtomicBool = AtomicBool::new(false);
static FILLED: AtomicUsize = AtomicUsize::new(0);

// SAFETY: heaps that don't overlap; the address tells which one a block is of.
unsafe impl GlobalAlloc for Kernel {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let block = match cores::room() {
            Some(room) => Room::at(room).part.with(|heap| heap.allocate_first_fit(layout).ok()),
            None if FILLING.load(Relaxed) && cores::current() == 1 => return on_tray(layout),
            None => self.0.with(|heap| heap.allocate(layout)),
        };
        match block {
            Some(block) => block.map_or(null_mut(), |block| block.as_ptr()),
            None => broken(),
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let address = block as usize;
        // SAFETY: no block is at 0.
        let block = unsafe { NonNull::new_unchecked(block) };
        let done = match cores::room() {
            // SAFETY: the caller's word that it is one of ours.
            Some(room) if (room..room + SIZE).contains(&address) => Room::at(room).part.with(|heap| unsafe { heap.deallocate(block, layout) }),
            Some(_) => panic!("gives back {address:#x}, which isn't its own"),
            // The tray is emptied in one go, and so is a room. The kernel stays away from a list that a guest can write.
            None if TRAY.contains(&address) || GUEST.contains(&address) => return,
            // SAFETY: the caller's word that it is one of ours.
            None => self.0.with(|heap| unsafe { heap.deallocate(block, layout) }),
        };
        if done.is_none() {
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
    (0..there).for_each(|n| unsafe { empty(n, false) });
    crate::mmu::make_rooms();
}

/// How many guests have room.
pub fn guests() -> usize {
    THERE.load(Relaxed)
}

/// Whether one of the other cores was at the kernel's memory when it crashed: then nothing can be saved. Those that go on may be at it right now,
/// and one that core 0 has stopped wasn't (see `with`).
pub fn is_broken() -> bool {
    let owner = KERNELS.0.owner.load(Acquire);
    !matches!(owner, FREE | 0) && cores::has_crashed(owner)
}

/// Bytes that a guest has, by its own word.
pub fn guest_used(guest: usize) -> usize {
    USED.get(guest).map_or(0, |used| used.load(Relaxed))
}

pub fn note_used(guest: usize, bytes: usize) {
    USED[guest].store(bytes.min(size(guest)), Relaxed);
}

/// Guest: bytes that it has.
#[cfg(feature = "probe")]
pub fn used() -> usize {
    cores::room().and_then(|room| Room::at(room).part.with(|heap| heap.used())).unwrap_or(0)
}

/// Guest: bytes that it may still take.
#[cfg(feature = "probe")]
pub fn free() -> usize {
    cores::room().and_then(|room| Room::at(room).part.with(|heap| heap.free())).unwrap_or(0)
}

/// Bytes that the kernel may still take, for whatever it is.
pub fn kernel_free() -> usize {
    KERNELS.0.with(|heap| heap.free()).unwrap_or(0)
}

/// Bytes that the kernel has.
pub fn kernel_used() -> usize {
    KERNELS.0.with(|heap| heap.used()).unwrap_or(0)
}

/// All that games may have together.
pub fn for_games() -> usize {
    THERE.load(Relaxed) * SIZE
}

/// All of a room is free again.
///
/// # Safety
/// No core may be at work for this guest.
pub unsafe fn wipe(guest: usize) {
    // Nothing of ours is in there, and `load` makes it empty.
    if !is_app(guest) {
        // SAFETY: the caller's word.
        unsafe { make(guest, false) };
    }
}

/// `code`: for a machine that makes some of its own.
unsafe fn make(guest: usize, code: bool) {
    // SAFETY: the callers' word that nobody is there.
    unsafe {
        crate::mmu::let_run(guest, code);
        empty(guest, code);
    }
}

unsafe fn empty(guest: usize, code: bool) {
    let at = start(guest);
    FROM_FILE[guest].store(false, Relaxed);
    let (part, calls, root) = (Part::new(Heap::empty()), cores::Calls::new(), AtomicPtr::new(null_mut()));
    // SAFETY: nobody is there, see above.
    unsafe {
        (at as *mut Room).write(Room {
            #[cfg(feature = "bench")]
            shared: Default::default(),
            part, calls, root, code: AtomicBool::new(code), sheet: UnsafeCell::new(Vec::new()) });
        (*Room::at(at).part.heap.get()).init((at + HEAD) as *mut u8, SIZE - HEAD - if code { CODE } else { 0 });
    }
}

/// The same for another guest than the one before, of which nothing is left to read then. Takes milliseconds.
///
/// # Safety
/// As `wipe`.
pub unsafe fn scrub(guest: usize, code: bool) {
    // SAFETY: nobody is there, see above.
    unsafe {
        core::ptr::write_bytes(start(guest) as *mut u8, 0, SIZE);
        core::ptr::write_bytes(pictures(guest).start as *mut u8, 0, pictures(guest).len());
        make(guest, code);
    }
}

/// Guest: its memory for code, once.
#[cfg(feature = "probe")]
pub fn zone() -> Option<Zone> {
    let room = cores::room()?;
    let code = Room::at(room).code.swap(false, Relaxed);
    // SAFETY: behind its heap, and nobody else gets it; the map lets it write and run there.
    code.then(|| unsafe { Zone::new((room + SIZE - CODE) as *mut u32, CODE / 4) })
}

/// Puts an app from a file into its room, where nothing is left of the one before. Takes some 50 ms, in a small one less.
///
/// # Safety
/// As `wipe`; one of `for_files`, or a small one for an app that has enough there.
pub unsafe fn load(guest: usize, app: &App) {
    let (at, plan) = (start(guest), app.plan);
    if is_app(guest) { &LOADED[guest - GUESTS] } else { &FROM_FILE[guest] }.store(true, Relaxed);
    // SAFETY: RAM for this, see above; the slices are gone before the app comes.
    let (room, pictures) = unsafe { (core::slice::from_raw_parts_mut(at as *mut u8, size(guest)), pictures(guest)) };
    room.fill(0);
    // SAFETY: as above. In a large room that was done with it.
    unsafe { core::ptr::write_bytes(pictures.start as *mut u8, 0, pictures.len()) };
    let parts = &app.parts;
    for (from, part) in [(0, parts.code), (plan.code * app::BLOCK, parts.constants), (plan.data, parts.data)] {
        room[from..from + part.len()].copy_from_slice(part);
    }
    crate::mmu::make_code(at, parts.code.len());
    // SAFETY: nobody is there.
    unsafe { crate::mmu::open_app(guest, &plan) };
}

/// Puts the kernel's helper into its room, where nothing is left of the one before. Takes some 5 ms.
///
/// # Safety
/// No core is there.
pub unsafe fn load_clerk(app: &App) {
    // SAFETY: RAM for this, and the caller's word.
    let room = unsafe { core::slice::from_raw_parts_mut(CLERK.start as *mut u8, CLERK.len()) };
    room.fill(0);
    let (parts, plan) = (&app.parts, app.plan);
    for (from, part) in [(0, parts.code), (plan.code * app::BLOCK, parts.constants), (plan.data, parts.data)] {
        room[from..from + part.len()].copy_from_slice(part);
    }
    crate::mmu::make_code(CLERK.start, parts.code.len());
    // SAFETY: nobody is there.
    unsafe { crate::mmu::open_clerk(CLERK.start, &plan) };
}

fn on_tray(layout: Layout) -> *mut u8 {
    let from = (TRAY.start + FILLED.load(Relaxed)).next_multiple_of(layout.align());
    let Some(end) = from.checked_add(layout.size()).filter(|end| *end <= TRAY.end) else { return null_mut() };
    FILLED.store(end - TRAY.start, Relaxed);
    from as *mut u8
}

/// On core 1: what `put` writes, `most` bytes or a little more, on the tray.
pub fn tell(most: usize, put: impl FnOnce(&mut Vec<u8>)) -> &'static [u8] {
    empty_tray();
    FILLING.store(true, Relaxed);
    let mut told = Vec::with_capacity(most);
    put(&mut told);
    FILLING.store(false, Relaxed);
    told.leak()
}

/// The next guest shall not read what this one was told.
pub fn empty_tray() {
    FILLING.store(false, Relaxed);
    // SAFETY: only core 1 uses the tray, and nothing there is needed any more.
    unsafe { core::ptr::write_bytes(TRAY.start as *mut u8, 0, FILLED.swap(0, Relaxed)) };
}

/// Guest: a value of its own, made by the first who asks.
#[cfg(feature = "probe")]
pub fn own_root<T>(make: impl FnOnce() -> T) -> Option<&'static mut T> {
    let room = Room::at(cores::room()?);
    if room.root.load(Relaxed).is_null() {
        room.root.store(alloc::boxed::Box::into_raw(alloc::boxed::Box::new(make())).cast(), Relaxed);
    }
    // SAFETY: only core 1 asks, once in each piece of work, always for the same type.
    Some(unsafe { &mut *room.root.load(Relaxed).cast() })
}

/// Guest: where its answer goes, still empty. The last one isn't needed any more once it works again.
pub fn sheet() -> Option<&'static mut Vec<u8>> {
    /// Usual answers go without asking for memory.
    const KEPT: usize = 64 << 10;
    // SAFETY: only core 1 comes here, once in each piece of work.
    let sheet = unsafe { &mut *Room::at(cores::room()?).sheet.get() };
    if sheet.capacity() > KEPT {
        *sheet = Vec::new();
    }
    sheet.clear();
    Some(sheet)
}
