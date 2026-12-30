//! One scenario on the Pi's kind of processor without an operating system, in QEMU's "virt" machine (scripts/emu-qemu-test.py):
//! writes its name and hash to the UART and switches off. The number of the scenario is in memory at WHICH.
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::fmt::Write;

use linked_list_allocator::LockedHeap;

const UART: *mut u8 = 0x0900_0000 as *mut u8;
const WHICH: *const u32 = 0x401f_f000 as *const u32;
/// QEMU gets 512 MB.
const MEMORY_END: usize = 0x6000_0000;

// Floating point on, stack, zeros, then the MMU with the caches: without it unaligned access would fail. The first GB is
// devices, the second memory.
global_asm!(
    r#"
.section .text.boot, "ax"
.global _start
_start:
    mov x0, #(3 << 20)
    msr cpacr_el1, x0
    isb
    ldr x0, =__stack
    mov sp, x0
    ldr x0, =__bss
    ldr x1, =__bss_end
1:  cmp x0, x1
    b.hs 2f
    stp xzr, xzr, [x0], #16
    b 1b
2:  ldr x0, =TABLE
    mov x1, #0x401
    str x1, [x0]
    ldr x1, =0x40000705
    str x1, [x0, #8]
    msr ttbr0_el1, x0
    ldr x1, =0xff00
    msr mair_el1, x1
    ldr x1, =0x100803519
    msr tcr_el1, x1
    isb
    mrs x1, sctlr_el1
    mov x2, #0x1005
    orr x1, x1, x2
    bic x1, x1, #2
    msr sctlr_el1, x1
    isb
    bl main
"#
);

#[repr(align(4096))]
struct Table(#[allow(dead_code)] [u64; 512]);

#[unsafe(no_mangle)]
static mut TABLE: Table = Table([0; 512]);

#[global_allocator]
static HEAP: LockedHeap = LockedHeap::empty();

unsafe extern "C" {
    static mut __stack: u8;
}

struct Uart;

impl Write for Uart {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            // SAFETY: the UART of QEMU's virt machine, which is always ready.
            unsafe { UART.write_volatile(b) };
        }
        Ok(())
    }
}

fn off() -> ! {
    // SAFETY: PSCI SYSTEM_OFF.
    unsafe { asm!("hvc #0", in("x0") 0x8400_0008u64, options(noreturn)) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = writeln!(Uart, "{info}");
    off()
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    // SAFETY: nothing else uses the memory behind the stack, and this runs once.
    let which = unsafe {
        let start = &raw mut __stack;
        HEAP.lock().init(start, MEMORY_END - start as usize);
        WHICH.read_volatile()
    };
    // The scenarios need them, too, and would only say that something is wrong.
    luneo_beam_memory::check(&mut [0; 2048]);
    let (name, run) = luneo_beam_emu_check::SCENARIOS[which as usize];
    let hash = run();
    let _ = writeln!(Uart, "{name} {hash:016x}");
    off()
}
