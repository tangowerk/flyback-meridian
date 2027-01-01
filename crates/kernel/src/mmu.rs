//! Identity map of the first 4 GiB in 2 MiB blocks, caches on, and of the window to PCIe. Without it all memory counts as device memory:
//! slow, and unaligned access faults.
//!
//! And one map more for each guest's room (heap.rs), for the cores that work there: the same addresses, but at EL0 only the room, its two
//! pictures and the stacks can be written, and nothing be read but these, the tray and the program with its constants. All of them are made once and never
//! change, and each has a number of its own (ASID): to change from one to another is a register, nothing has to be thrown out of the TLBs.
//! For that every entry of every map is of this map only (NOT_GLOBAL).

use core::arch::asm;
use core::cell::UnsafeCell;
use core::ptr::addr_of;

use crate::heap;
use flyback_package::{BASE, Behind, HELPER_ASKED, HELPER_ROOM, Plan, ROOM};

pub const BLOCK: usize = 2 << 20;
/// Everything from here to 4 GiB is peripherals (GENET, PCIe, GIC, the BCM2835 block).
const DEVICES: usize = 0xFC00_0000;
const LINE: usize = 64;
/// Where the CPU sees the first GiB behind the PCIe bridge.
pub const PCIE: usize = 0x6_0000_0000;
/// One block of RAM that nothing else uses, past the caches: for what the USB controller and we both write all the time.
pub const SHARED: usize = 0x0E00_0000;
pub const SHARED_LEN: usize = BLOCK;

// MAIR indices
const DEVICE: u64 = 0;
const CACHED: u64 = 1;
const UNCACHED: u64 = 2;
const MAIR: u64 = 0x04 | 0xFF << 8 | 0x44 << 16;

const VALID: u64 = 1;
const TABLE: u64 = 3;
const ACCESSED: u64 = 1 << 10;
const INNER_SHAREABLE: u64 = 3 << 8;
const NOT_GLOBAL: u64 = 1 << 11;
const NOT_BY_KERNEL: u64 = 1 << 53;
/// Without it EL0 could run what it can't even read.
const NOT_BY_GUESTS: u64 = 1 << 54;
const NEVER_EXECUTE: u64 = NOT_BY_KERNEL | NOT_BY_GUESTS;
/// EL0, too. Otherwise only EL1.
const FOR_ALL: u64 = 1 << 6;
const READ_ONLY: u64 = 1 << 7;
/// 16 pages in a row with the same rights: one entry of the TLB is enough for them.
const TOGETHER: u64 = 1 << 52;

#[repr(C, align(4096))]
struct Tables {
    level2: UnsafeCell<[[u64; 512]; 4]>,
    level1: UnsafeCell<[u64; 512]>,
}
// SAFETY: only core 0 writes them, before the others start.
unsafe impl Sync for Tables {}

static TABLES: Tables = Tables { level2: UnsafeCell::new([[0; 512]; 4]), level1: UnsafeCell::new([0; 512]) };

const PAGE: usize = 4096;
/// Blocks at the beginning of RAM that are mapped page by page for guests: program and constants end in there.
const FINE: usize = 8;

#[repr(C, align(4096))]
struct Rooms {
    /// For all of them.
    level3: UnsafeCell<[[u64; 512]; FINE]>,
    /// Of the first GiB; behind it there is nothing for them.
    level2: UnsafeCell<[[u64; 512]; heap::GUESTS]>,
    level1: UnsafeCell<[[u64; 512]; heap::GUESTS]>,
}
// SAFETY: only core 0 writes them, before the others use them.
unsafe impl Sync for Rooms {}

/// The maps for apps from files: these have an address of their own for the room, `BASE`, and see neither the program of the kernel nor its constants.
#[repr(C, align(4096))]
struct Apps {
    /// Of the first GiB, for all of them: what they are told and their stacks.
    low: UnsafeCell<[u64; 512]>,
    /// Of the GiB from `BASE` on: made anew for each app that is loaded.
    room: UnsafeCell<[[u64; 512]; heap::ROOMS]>,
    level1: UnsafeCell<[[u64; 512]; heap::ROOMS]>,
}
// SAFETY: core 0 writes them before the others use them, then core 1 those of a room that nobody is in.
unsafe impl Sync for Apps {}

static APPS: Apps = Apps { low: UnsafeCell::new([0; 512]), room: UnsafeCell::new([[0; 512]; heap::ROOMS]), level1: UnsafeCell::new([[0; 512]; heap::ROOMS]) };
const _: () = assert!(BASE.is_multiple_of(1 << 30) && BASE >> 30 < 64 && BASE >> 30 != PCIE >> 30 && ROOM <= 1 << 30 && flyback_package::BLOCK == BLOCK);

static ROOMS: Rooms = Rooms { level3: UnsafeCell::new([[0; 512]; FINE]), level2: UnsafeCell::new([[0; 512]; heap::GUESTS]), level1: UnsafeCell::new([[0; 512]; heap::GUESTS]) };

/// The stacks for guests, in all of their maps: shut at first, page by page. Who comes to one that is shut has 16 of them opened (boot.s
/// `opens_stack`), so that it is known how far each was used, whatever a guest does there.
#[repr(C, align(4096))]
struct Stacks {
    level3: UnsafeCell<[[u64; 512]; 3]>,
}
// SAFETY: core 0 writes it before the others start. Then a core only opens pages, and core 1 shuts them while nobody is with a guest.
unsafe impl Sync for Stacks {}
#[unsafe(export_name = "guest_stack_pages")]
static STACKS: Stacks = Stacks { level3: UnsafeCell::new([[0; 512]; 3]) };
/// So much of a stack is opened at once.
const OPENED: usize = 16;

/// Shuts what guests have used of their stacks, and says what that was. On core 1, while nobody is with a guest.
pub fn shut_stacks(mut used: impl FnMut(core::ops::Range<usize>)) {
    let mut any = false;
    for core in 1..4 {
        for first in (0..512).step_by(OPENED) {
            // SAFETY: inside the array. The first one is opened first.
            let entry = |i: usize| unsafe { (STACKS.level3.get() as *mut u64).add((core - 1) * 512 + i) };
            // SAFETY: as above, nobody else is there.
            if unsafe { entry(first).read_volatile() } & VALID == 0 {
                continue;
            }
            for i in first..first + OPENED {
                // SAFETY: as above.
                unsafe { entry(i).write_volatile(entry(i).read_volatile() & !VALID) };
            }
            let start = guest_stack(core).start + first * PAGE;
            used(start..start + OPENED * PAGE);
            any = true;
        }
    }
    if any {
        // SAFETY: forgets what the maps had there, on all cores: these pages are in each of them.
        unsafe { asm!("dsb ishst", "tlbi vmalle1is", "dsb ish", "isb", options(nostack)) };
    }
}

/// The entry of a guest's map for a stack.
fn stack_table(address: usize) -> Option<u64> {
    (1..4).find(|core| guest_stack(*core).contains(&address)).map(|core| STACKS.level3.get() as u64 + (core as u64 - 1) * PAGE as u64 | TABLE)
}

/// The map for the kernel's helper: like that of an app, but below `BASE` there is nothing at all for it.
#[repr(C, align(4096))]
struct Clerk {
    room: UnsafeCell<[u64; 512]>,
    level1: UnsafeCell<[u64; 512]>,
}
// SAFETY: core 0 writes it before the others start, then core 3 while nobody is in that room.
unsafe impl Sync for Clerk {}
static CLERK: Clerk = Clerk { room: UnsafeCell::new([0; 512]), level1: UnsafeCell::new([0; 512]) };
/// Its number, behind those of the rooms.
const CLERK_ASID: u64 = (heap::GUESTS + heap::APPS + 1) as u64;
/// The block between what it is asked and its stack.
const CLERK_GUARD: usize = HELPER_ROOM - 2 * BLOCK;

unsafe extern "C" {
    static __text_end: u8;
    static __constants_end: u8;
    static __image_start: u8;
    static __image_end: u8;
    static __stacks: u8;
}

/// The 2 MB below each core's stack, link.ld.
fn guards() -> impl Iterator<Item = usize> {
    (0..4).map(|core| addr_of!(__stacks) as usize + core * 3 * BLOCK)
}

/// Whether somebody who touched this address had used up a stack.
pub fn is_guard(address: usize) -> bool {
    guards().any(|start| (start..start + BLOCK).contains(&address))
}

/// The stack for guests on this core, one of the others.
pub fn guest_stack(core: usize) -> core::ops::Range<usize> {
    let end = addr_of!(__stacks) as usize + (core + 1) * 3 * BLOCK;
    end - BLOCK..end
}

/// Whether a guest that touched this address had used up its stack.
pub fn is_guest_guard(address: usize) -> bool {
    (1..4).any(|core| (guest_stack(core).start - BLOCK..guest_stack(core).start).contains(&address))
}

/// What is at an address that a guest should have left alone, for people.
pub fn name(address: usize) -> &'static str {
    let (code, constants, end) = (addr_of!(__text_end) as usize, addr_of!(__constants_end) as usize, addr_of!(__image_end) as usize);
    match address {
        a if a < addr_of!(__image_start) as usize => "nothing",
        a if a < code => "the program",
        a if a < constants => "a constant",
        a if a < end => "the kernel's data",
        a if heap::GUEST.contains(&a) => "a guest's room",
        a if heap::KERNEL.contains(&a) => "the kernel's memory",
        a if (BASE..BASE + ROOM).contains(&a) => "its data",
        a if heap::TRAY.contains(&a) => "what it was told",
        a if heap::PICTURES.contains(&a) => "a guest's picture",
        a if heap::TOOLS.contains(&a) => "a tool's memory",
        a if (DEVICES..1 << 32).contains(&a) || (PCIE..PCIE + (1 << 30)).contains(&a) => "a device",
        a if a < DEVICES => "the kernel's",
        _ => "nowhere",
    }
}

/// Makes the maps for guests, on core 0, with the MMU on and before any core uses one of them.
pub fn make_rooms() {
    let (code, constants, start) = (addr_of!(__text_end) as usize, addr_of!(__constants_end) as usize, addr_of!(__image_start) as usize);
    assert!(constants <= FINE * BLOCK, "the program is too large for its map");
    let set = |table: *mut u64, i: usize, entry: u64| {
        // SAFETY: a table of ours that no core uses yet, and an index below 512.
        unsafe { table.add(i).write_volatile(entry) };
    };
    let level3 = ROOMS.level3.get() as *mut u64;
    let rights = |address: usize| match address {
        a if (start..code).contains(&a) => FOR_ALL | READ_ONLY,
        a if (code..constants).contains(&a) => FOR_ALL | READ_ONLY | NEVER_EXECUTE,
        _ => NEVER_EXECUTE,
    };
    for i in 0..FINE * 512 {
        let (address, first) = (i * PAGE, i / 16 * 16 * PAGE);
        let together = (0..16).all(|n| rights(first + n * PAGE) == rights(first));
        set(level3, i, page(address) | rights(address) | if together { TOGETHER } else { 0 });
    }
    for i in 0..3 * 512 {
        set(STACKS.level3.get() as *mut u64, i, (page(guest_stack(1 + i / 512).start + i % 512 * PAGE) | FOR_ALL | NEVER_EXECUTE) & !VALID);
    }
    let kernel = TABLES.level2.get() as *mut u64;
    for room in 0..heap::GUESTS {
        // SAFETY: inside the arrays.
        let (level1, level2) = unsafe { ((ROOMS.level1.get() as *mut u64).add(room * 512), (ROOMS.level2.get() as *mut u64).add(room * 512)) };
        let (own, pictures) = (heap::start(room)..heap::start(room) + heap::SIZE, heap::pictures(room));
        for i in 0..512 {
            let address = i * BLOCK;
            // SAFETY: the kernel's own entry for it.
            let before = unsafe { kernel.add(i).read_volatile() };
            let entry = match address {
                a if a < constants => (level3 as usize + i * PAGE) as u64 | TABLE,
                // A guard.
                _ if before & VALID == 0 => before,
                a if let Some(table) = stack_table(a) => table,
                a if own.contains(&a) || pictures.contains(&a) => before | FOR_ALL | NEVER_EXECUTE,
                a if heap::TRAY.contains(&a) => before | FOR_ALL | READ_ONLY | NEVER_EXECUTE,
                // Cores that were stopped with this map may be sent there.
                crate::cores::PARKING_BLOCK => before,
                _ => before | NEVER_EXECUTE,
            };
            set(level2, i, entry);
        }
        set(level1, 0, level2 as u64 | TABLE);
        // The kernel's own, which let EL0 do nothing: a stopped core still needs the GIC.
        for i in 1..4 {
            // SAFETY: inside the array.
            set(level1, i, unsafe { kernel.add(i * 512) } as u64 | TABLE);
        }
    }
    make_apps(kernel);
    // SAFETY: barriers: the tables are there before anybody gets to know of them.
    unsafe { asm!("dsb ish", "isb", options(nostack)) };
}

/// Whether the guest in this room may run what it writes into the last `heap::CODE` bytes of it. The kernel never does.
///
/// # Safety
/// No core is there. Not a large room.
pub unsafe fn let_run(guest: usize, code: bool) {
    assert!(guest < heap::GUESTS);
    let end = (heap::start(guest) + heap::SIZE) / BLOCK;
    // SAFETY: inside the arrays, and nobody uses this map.
    let table = |i: usize| unsafe { (ROOMS.level2.get() as *mut u64).add(guest * 512 + i) };
    let blocks = end - heap::CODE / BLOCK..end;
    // SAFETY: as above. What was there is forgotten before something else is.
    unsafe {
        blocks.clone().for_each(|i| table(i).write_volatile(0));
        asm!("dsb ishst", "tlbi aside1is, {}", "dsb ish", "isb", in(reg) (guest as u64 + 1) << 48, options(nostack));
        for i in blocks {
            let rights = if code { NOT_BY_KERNEL } else { NEVER_EXECUTE };
            table(i).write_volatile((i * BLOCK) as u64 | INNER_SHAREABLE | NOT_GLOBAL | ACCESSED | CACHED << 2 | VALID | FOR_ALL | rights);
        }
        asm!("dsb ish", "isb", options(nostack));
    }
}

/// The part of the maps for apps that stays, their rooms still shut.
fn make_apps(kernel: *mut u64) {
    let (low, rooms, level1) = (APPS.low.get() as *mut u64, APPS.room.get() as *mut u64, APPS.level1.get() as *mut u64);
    // SAFETY: tables of ours that no core uses yet, and all indices are inside.
    unsafe {
        for i in 0..512 {
            let (address, before) = (i * BLOCK, kernel.add(i).read_volatile());
            let entry = match address {
                // A guard. All else is the kernel's, as it was.
                _ if before & VALID == 0 => before,
                a if let Some(table) = stack_table(a) => table,
                a if heap::TRAY.contains(&a) => before | FOR_ALL | READ_ONLY | NEVER_EXECUTE,
                _ => before,
            };
            low.add(i).write_volatile(entry);
        }
        for app in 0..heap::ROOMS {
            let level1 = level1.add(app * 512);
            level1.write_volatile(low as u64 | TABLE);
            (1..4).for_each(|i| level1.add(i).write_volatile(kernel.add(i * 512) as u64 | TABLE));
            level1.add(BASE >> 30).write_volatile(rooms.add(app * 512) as u64 | TABLE);
        }
        let level1 = CLERK.level1.get() as *mut u64;
        (0..4).for_each(|i| level1.add(i).write_volatile(kernel.add(i * 512) as u64 | TABLE));
        level1.add(BASE >> 30).write_volatile(CLERK.room.get() as u64 | TABLE);
    }
}

/// Gives an app the rights to its room: code that can't be written to, constants, the
/// blocks for code that it makes, and all the rest without execution.
///
/// # Safety
/// No core is there, and the room is this app's (`heap::load`).
pub unsafe fn open_app(guest: usize, plan: &Plan) {
    let table = |i: usize| {
        assert!(i < 512);
        // SAFETY: inside the array.
        unsafe { (APPS.room.get() as *mut [u64; 512]).add(guest.min(heap::ROOMS - 1)).cast::<u64>().add(i) }
    };
    // Everything of the one before is forgotten first.
    // SAFETY: nobody uses this map.
    (0..512).for_each(|i| unsafe { table(i).write_volatile(0) });
    // SAFETY: only makes the cores forget, by the number that `enter` gives this map.
    unsafe { asm!("dsb ishst", "tlbi aside1is, {}", "dsb ish", "isb", in(reg) (guest as u64 + 1) << 48, options(nostack)) };
    for i in 0..ROOM / BLOCK {
        let at = match plan.behind(i, !heap::is_app(guest)) {
            Some(Behind::Room(n)) => heap::start(guest) + n * BLOCK,
            Some(Behind::Pictures(n)) => heap::pictures(guest).start + n * BLOCK,
            None => continue,
        };
        let rights = match i {
            i if i < plan.code => READ_ONLY | NOT_BY_KERNEL,
            i if i < plan.code + plan.constants => READ_ONLY | NEVER_EXECUTE,
            i if plan.made().contains(&i) => NOT_BY_KERNEL,
            _ => NEVER_EXECUTE,
        };
        // SAFETY: as above.
        unsafe { table(i).write_volatile(at as u64 | INNER_SHAREABLE | NOT_GLOBAL | ACCESSED | CACHED << 2 | VALID | FOR_ALL | rights) };
    }
    // SAFETY: barriers.
    unsafe { asm!("dsb ish", "isb", options(nostack)) };
}

/// The same for the kernel's helper.
///
/// # Safety
/// No core is there.
pub unsafe fn open_clerk(at: usize, plan: &Plan) {
    // SAFETY: inside the array, and nobody uses this map.
    let table = |i: usize| unsafe { (CLERK.room.get() as *mut u64).add(i) };
    // SAFETY: as above. What was there is forgotten before something else is.
    unsafe {
        (0..HELPER_ROOM / BLOCK).for_each(|i| table(i).write_volatile(0));
        asm!("dsb ishst", "tlbi aside1is, {}", "dsb ish", "isb", in(reg) CLERK_ASID << 48, options(nostack));
        for i in (0..HELPER_ROOM / BLOCK).filter(|i| i * BLOCK != CLERK_GUARD) {
            let rights = match i {
                i if i < plan.code => READ_ONLY | NOT_BY_KERNEL,
                i if i < plan.code + plan.constants || i * BLOCK == HELPER_ASKED => READ_ONLY | NEVER_EXECUTE,
                _ => NEVER_EXECUTE,
            };
            table(i).write_volatile((at + i * BLOCK) as u64 | INNER_SHAREABLE | NOT_GLOBAL | ACCESSED | CACHED << 2 | VALID | FOR_ALL | rights);
        }
        asm!("dsb ish", "isb", options(nostack));
    }
}

/// This core uses the map of the kernel's helper until `enter(None)`.
pub fn enter_clerk() {
    let table = CLERK.level1.get() as u64 | CLERK_ASID << 48;
    // SAFETY: as in `enter`.
    unsafe { asm!("msr ttbr0_el1, {}", "isb", in(reg) table, options(nostack)) };
}

/// The numbers of the maps of tools begin here, behind the clerk's.
const FIRST_TOOL: u64 = CLERK_ASID + 1;

/// The first tables of a tool's map: `BASE` leads to `level2`, all else is the kernel's, which it can't touch. Both have to be full of zeros.
///
/// # Safety
/// Two pages that nothing else uses, and no core has this map.
pub unsafe fn begin_tool(level1: *mut u64, level2: usize) {
    let kernel = TABLES.level2.get() as u64;
    // SAFETY: the caller's word, and indices below 512.
    unsafe {
        (0..4).for_each(|i| level1.add(i).write_volatile((kernel + (i * PAGE) as u64) | TABLE));
        level1.add(BASE >> 30).write_volatile(level2 as u64 | TABLE);
    }
}

/// What leads to a table of level 3.
pub fn table_at(address: usize) -> u64 {
    address as u64 | TABLE
}

/// One of 16 entries that belong together, for a piece of 64 KB. What can be written to is never run, whatever is asked for.
pub fn tool_page(address: usize, write: bool, run: bool) -> u64 {
    page(address) | TOGETHER | FOR_ALL | NOT_BY_KERNEL | if write { 0 } else { READ_ONLY } | if run && !write { 0 } else { NOT_BY_GUESTS }
}

/// Everything about this tool's map that the cores remember is gone.
pub fn forget_tool(slot: usize) {
    // SAFETY: only makes the cores forget.
    unsafe { asm!("dsb ishst", "tlbi aside1is, {}", "dsb ish", "isb", in(reg) (FIRST_TOOL + slot as u64) << 48, options(nostack)) };
}

/// New entries are there before the tool goes on.
pub fn tables_written() {
    // SAFETY: a barrier.
    unsafe { asm!("dsb ishst", "isb", options(nostack)) };
}

/// This core uses this tool's map until `enter(None)`.
pub fn enter_tool(slot: usize, level1: usize) {
    let table = level1 as u64 | (FIRST_TOOL + slot as u64) << 48;
    // SAFETY: as in `enter`.
    unsafe { asm!("msr ttbr0_el1, {}", "isb", in(reg) table, options(nostack)) };
}

/// Whether the helper that touched this address had used up its stack.
pub fn is_clerk_guard(address: usize) -> bool {
    (BASE + CLERK_GUARD..BASE + CLERK_GUARD + BLOCK).contains(&address)
}

/// What was written there can be executed.
pub fn make_code(address: usize, len: usize) {
    // SAFETY: cache maintenance doesn't change what the program sees.
    unsafe {
        for line in (address & !(LINE - 1)..address + len).step_by(LINE) {
            asm!("dc cvau, {}", in(reg) line, options(nostack));
        }
        asm!("dsb ish", "ic ialluis", "dsb ish", "isb", options(nostack));
    }
}

/// This core uses the map of this room from here on, or the kernel's. Both have the kernel's program and stacks at the same place.
pub fn enter(room: Option<usize>) {
    let table = match room {
        // SAFETY: inside the arrays.
        Some(room) if heap::has_file(room) => unsafe { (APPS.level1.get() as *const u64).add(room * 512) as u64 | (room as u64 + 1) << 48 },
        // SAFETY: as above.
        Some(room) => unsafe { (ROOMS.level1.get() as *const u64).add(room * 512) as u64 | (room as u64 + 1) << 48 },
        None => TABLES.level1.get() as u64,
    };
    // SAFETY: table and ASID change at once, and no other map has this ASID.
    unsafe { asm!("msr ttbr0_el1, {}", "isb", in(reg) table, options(nostack)) };
}

/// Whether a guest could read or write here, with the map that this core uses.
pub fn is_open(address: usize, write: bool) -> bool {
    let result: u64;
    // SAFETY: only asks. No interrupt between that returns.
    unsafe {
        match write {
            true => asm!("at s1e0w, {}", "isb", "mrs {}, par_el1", in(reg) address, out(reg) result, options(nostack)),
            false => asm!("at s1e0r, {}", "isb", "mrs {}, par_el1", in(reg) address, out(reg) result, options(nostack)),
        }
    }
    result & 1 == 0
}

/// Before another kernel takes the place of all this, its guards included.
pub fn open_guards() {
    for start in guards() {
        // SAFETY: plain RAM, which nothing here uses; an entry that wasn't valid isn't in any buffer.
        unsafe { (TABLES.level2.get() as *mut u64).add(start / BLOCK).write_volatile(block(start, CACHED)) };
    }
    // SAFETY: a barrier.
    unsafe { asm!("dsb sy", "isb", options(nostack)) };
}

fn block(address: usize, kind: u64) -> u64 {
    let attributes = match kind {
        CACHED => INNER_SHAREABLE | NOT_BY_GUESTS,
        UNCACHED => INNER_SHAREABLE | NEVER_EXECUTE,
        _ => NEVER_EXECUTE,
    };
    address as u64 | attributes | NOT_GLOBAL | ACCESSED | kind << 2 | VALID
}

/// 4 KB of RAM, in a table of level 3.
fn page(address: usize) -> u64 {
    address as u64 | INNER_SHAREABLE | NOT_GLOBAL | ACCESSED | CACHED << 2 | 3
}

/// # Safety
/// Once, on the only running core, with the MMU off.
pub unsafe fn init() {
    // SAFETY: as above; the tables are ours alone, and the map keeps every address where it is.
    unsafe {
        let level1 = TABLES.level1.get() as *mut u64;
        let level2 = TABLES.level2.get() as *mut u64;
        for i in 0..2048 {
            let address = i * BLOCK;
            let kind = match address {
                DEVICES.. => DEVICE,
                SHARED => UNCACHED,
                _ => CACHED,
            };
            level2.add(i).write_volatile(block(address, kind));
        }
        for start in guards() {
            level2.add(start / BLOCK).write_volatile(0);
        }
        for i in 0..4 {
            level1.add(i).write_volatile(level2.add(i * 512) as u64 | TABLE);
        }
        level1.add(PCIE >> 30).write_volatile(block(PCIE, DEVICE));
        // All writes so far went to RAM; drop whatever stale lines the caches hold over our memory.
        let (start, end) = (addr_of!(__image_start) as usize, addr_of!(__image_end) as usize);
        for line in (start..end).step_by(LINE) {
            asm!("dc ivac, {}", in(reg) line, options(nostack));
        }
        for line in (SHARED..SHARED + SHARED_LEN).step_by(LINE) {
            asm!("dc ivac, {}", in(reg) line, options(nostack));
        }
        // 4 KiB granule, 36 bit addresses, inner shareable write-back table walks, no TTBR1.
        let tcr: u64 = 28 | 1 << 8 | 1 << 10 | 3 << 12 | 1 << 23 | 1 << 32;
        asm!(
            "msr mair_el1, {mair}",
            "msr tcr_el1, {tcr}",
            "msr ttbr0_el1, {table}",
            "dsb sy",
            "isb",
            "tlbi vmalle1",
            "ic iallu",
            "dsb sy",
            "isb",
            "mrs {t}, sctlr_el1",
            "orr {t}, {t}, {on}",
            "msr sctlr_el1, {t}",
            "isb",
            mair = in(reg) MAIR,
            tcr = in(reg) tcr,
            table = in(reg) level1,
            on = in(reg) 1u64 | 1 << 2 | 1 << 12, // MMU, data cache, instruction cache
            t = out(reg) _,
            options(nostack),
        );
    }
}

/// Writes cached data back to RAM, for another bus master that only reads.
pub fn clean(address: usize, len: usize) {
    // SAFETY: cache maintenance doesn't change what the program sees.
    unsafe {
        for line in (address & !(LINE - 1)..address + len).step_by(LINE) {
            asm!("dc cvac, {}", in(reg) line, options(nostack));
        }
        asm!("dsb sy", options(nostack));
    }
}

/// Writes cached data back to RAM and drops it from the caches, before and after another bus master uses it.
pub fn clean_invalidate(address: usize, len: usize) {
    // SAFETY: cache maintenance doesn't change what the program sees.
    unsafe {
        for line in (address & !(LINE - 1)..address + len).step_by(LINE) {
            asm!("dc civac, {}", in(reg) line, options(nostack));
        }
        asm!("dsb sy", options(nostack));
    }
}
