//! The kernel's USB driver (xhci.rs and usb.rs as they are) in QEMU's "virt" machine, which has a USB controller, unlike its Raspberry Pi.
//! Does what comes over the UART, a line for each command (scripts/usb-qemu-test.py).
#![no_std]
#![no_main]

extern crate alloc;

use alloc::{collections::VecDeque, format, string::String, vec, vec::Vec};
use core::arch::{asm, global_asm};
use core::fmt::Write;
use core::task::Poll;
use linked_list_allocator::LockedHeap;
use luneo_beam_storage::format::{Kind, Plan};

/// What the driver uses of the rest of the kernel.
#[path = "../../kernel/src/global.rs"]
mod global;
mod osd;
mod pcie;
// It never sleeps here, there is nothing to start that.
#[path = "../../kernel/src/rest.rs"]
#[allow(dead_code)]
mod rest;
#[path = "../../kernel/src/time.rs"]
#[allow(dead_code)]
mod time;
#[path = "../../kernel/src/usb.rs"]
mod usb;
#[path = "../../kernel/src/xhci.rs"]
mod xhci;

mod sticks {
    pub type Sticks = luneo_beam_storage::Stock<luneo_beam_storage::Part>;
}

mod mmu {
    /// Behind the heap. Here all memory is alike.
    pub const SHARED: usize = 0x5E00_0000;
    pub const SHARED_LEN: usize = 2 << 20;

    pub fn clean_invalidate(address: usize, len: usize) {
        assert!((0x4000_0000..SHARED).contains(&address) && address.is_multiple_of(4096) && len > 0);
    }
}

/// Only for a clock that this machine doesn't have.
const PERIPHERALS: usize = 0;
const UART: *mut u8 = 0x0900_0000 as *mut u8;

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => { $crate::print(format_args!($($arg)*)) };
}

fn print(line: core::fmt::Arguments) {
    let _ = writeln!(Uart, "[{:>9}] {line}", time::micros());
}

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

/// A command that isn't done yet.
struct Task {
    words: Vec<String>,
    began: u64,
    at: usize,
    sum: u64,
    /// To be written next.
    piece: Vec<u8>,
}

/// The same in the script.
fn byte(seed: u64, at: usize) -> u8 {
    ((at as u64 * 167 + seed * 31) ^ (at as u64 >> 9)) as u8
}

fn hash(sum: u64, data: &[u8]) -> u64 {
    data.iter().fold(sum, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01B3))
}

impl Task {
    fn step(&mut self, sticks: &sticks::Sticks) -> Poll<Result<String, String>> {
        let words: Vec<&str> = self.words.iter().map(String::as_str).collect();
        let speed = |n: usize| format!("{n} bytes, {} KB/s", n as u64 * 1_000_000 / 1024 / (time::micros() - self.began).max(1));
        match words[..] {
            ["infos"] => {
                let infos: Vec<_> = sticks.infos().iter().map(|i| format!("{}|{}|{}|{}|{}", i.name, i.device, i.kind, i.bytes, i.why)).collect();
                return Poll::Ready(Ok(infos.join(";")));
            }
            ["want disk"] => {
                usb::want_disk(true);
                return Poll::Ready(Ok("yes".into()));
            }
            ["plugged"] => return Poll::Ready(Ok(format!("{:?}", sticks.plugged()))),
            ["eject", name] => return sticks.eject(name, time::micros()).map_ok(|names| names.join(",")),
            ["media"] => {
                let all: Vec<_> = sticks.media().iter().map(|m| format!("{}|{}|{}|{}", m.number, m.name, m.bytes, m.volumes.len())).collect();
                return Poll::Ready(Ok(all.join(";")));
            }
            ["format", number, kind, label] => {
                let plan = Plan { kind: if kind == "fat32" { Kind::Fat32 } else { Kind::Exfat }, system: kind == "system", label: label.into(), serial: 0x1234_5678 };
                return sticks.format(number.parse().unwrap_or(0), &plan, time::micros()).map_ok(|name| format!("{name}, {} ms", (time::micros() - self.began) / 1000));
            }
            _ => {}
        }
        let Some(i) = words.get(1).and_then(|name| sticks.find(name)) else { return Poll::Ready(Err("no such volume".into())) };
        let mount = &mut sticks.mounts.borrow_mut()[i];
        let files = &mut mount.files;
        match words[..] {
            ["ls", _, path] => files.list(path).map_ok(|l| l.iter().map(|f| f.entry.name.clone()).collect::<Vec<_>>().join(",")).map_err(|e| format!("{e:?}")),
            ["sum", _, path] => {
                let mut buffer = vec![0; 128 << 10];
                loop {
                    match files.read(path, self.at as u64, &mut buffer) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Err(e)) => return Poll::Ready(Err(format!("{e:?}"))),
                        Poll::Ready(Ok(0)) => return Poll::Ready(Ok(format!("{:016x}, {}", self.sum, speed(self.at)))),
                        Poll::Ready(Ok(n)) => (self.at, self.sum) = (self.at + n, hash(self.sum, &buffer[..n])),
                    }
                }
            }
            ["write", _, path, len, seed] => {
                let (len, seed) = (len.parse().unwrap_or(0), seed.parse().unwrap_or(0));
                while self.at < len {
                    let n = (len - self.at).min(128 << 10);
                    if self.piece.is_empty() {
                        self.piece = (self.at..self.at + n).map(|i| byte(seed, i)).collect();
                    }
                    match files.write(path, self.at as u64, &self.piece) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Err(e)) => return Poll::Ready(Err(format!("{e:?}"))),
                        Poll::Ready(Ok(())) => {
                            self.at += n;
                            self.piece.clear();
                        }
                    }
                }
                match mount.disk.is_stored() {
                    Ok(true) => Poll::Ready(Ok(speed(len))),
                    Ok(false) => Poll::Pending,
                    Err(e) => Poll::Ready(Err(format!("{e:?}"))),
                }
            }
            _ => Poll::Ready(Err("what?".into())),
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    // SAFETY: nothing else uses the memory behind the stack, and this runs once.
    unsafe {
        let start = &raw mut __stack;
        HEAP.lock().init(start, mmu::SHARED - start as usize);
    }
    let (_, sticks) = usb::host();
    let mut line = String::new();
    let mut tasks: VecDeque<Task> = VecDeque::new();
    println!("ready");
    loop {
        usb::turn();
        sticks.poll(time::micros());
        sticks.take_log().iter().for_each(|l| println!("usb: {l}"));
        while let Some(n) = sticks.take_notice() {
            println!("notice: {n}");
        }
        // SAFETY: the UART, as above. Bit 4 of the flags: nothing has come.
        while unsafe { UART.add(0x18).read_volatile() } & 1 << 4 == 0 {
            // SAFETY: as above.
            match unsafe { UART.read_volatile() } {
                b'\n' => {
                    let words = core::mem::take(&mut line).split('|').map(String::from).collect();
                    tasks.push_back(Task { words, began: time::micros(), at: 0, sum: 0xCBF2_9CE4_8422_2325, piece: Vec::new() });
                }
                b => line.push(b as char),
            }
        }
        // One after the other on each volume, but all volumes at once. They tell their own words, as they end in any order.
        let mut busy: Vec<Option<String>> = Vec::new();
        for _ in 0..tasks.len() {
            let Some(mut task) = tasks.pop_front() else { break };
            let volume = task.words.get(1).cloned();
            if busy.contains(&volume) {
                tasks.push_back(task);
                continue;
            }
            busy.push(volume);
            match task.step(sticks) {
                Poll::Pending => tasks.push_back(task),
                Poll::Ready(done) => println!("= {} -> {done:?}", task.words.join("|")),
            }
        }
    }
}
