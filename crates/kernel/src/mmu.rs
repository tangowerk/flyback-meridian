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

const BLOCK: usize = 2 << 20;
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

static ROOMS: Rooms = Rooms { level3: UnsafeCell::new([[0; 512]; FINE]), level2: UnsafeCell::new([[0; 512]; heap::GUESTS]), level1: UnsafeCell::new([[0; 512]; heap::GUESTS]) };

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
        a if heap::TRAY.contains(&a) => "what it was told",
        a if heap::PICTURES.contains(&a) => "a guest's picture",
        a if (DEVICES..1 << 32).contains(&a) || (PCIE..PCIE + (1 << 30)).contains(&a) => "a device",
        a if a < DEVICES => "the kernel's",
        _ => "nowhere",
    }
}

/// Whether this is one of the program's own constants, which no guest can have made up or changed.
pub fn is_constant(address: usize, len: usize) -> bool {
    address >= addr_of!(__text_end) as usize && address.checked_add(len).is_some_and(|end| end <= addr_of!(__constants_end) as usize)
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
                a if own.contains(&a) || pictures.contains(&a) || (1..4).any(|core| guest_stack(core).contains(&a)) => before | FOR_ALL | NEVER_EXECUTE,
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
    // SAFETY: barriers: the tables are there before anybody gets to know of them.
    unsafe { asm!("dsb ish", "isb", options(nostack)) };
}

/// This core uses the map of this room from here on, or the kernel's. Both have the kernel's program and stacks at the same place.
pub fn enter(room: Option<usize>) {
    let table = match room {
        // SAFETY: inside the array.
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
