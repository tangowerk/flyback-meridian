//! The interrupt controller (GIC-400), for one thing only: a core stops another one, whatever that one is doing, or only the tool that is there. Everything else in
//! this kernel looks for itself whether something has happened. The firmware leaves all interrupts to us (group 1).

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

const DISTRIBUTOR: usize = 0xFF84_1000;
const ENABLE: usize = DISTRIBUTOR;
/// The first 32 are each core's own: 0 to 15 are sent by cores, the others come from devices.
const DISABLE_OWN: usize = DISTRIBUTOR + 0x180;
const SEND: usize = DISTRIBUTOR + 0xF00;
const INTERFACE: usize = 0xFF84_2000;
const INTERFACE_ENABLE: usize = INTERFACE;
const PRIORITY_MASK: usize = INTERFACE + 0x04;
const ACKNOWLEDGE: usize = INTERFACE + 0x0C;
const END: usize = INTERFACE + 0x10;
const NONE: u32 = 1020;

fn write(register: usize, value: u32) {
    // SAFETY: registers of the GIC, which nothing else uses; a mask or an answer for this core only, or a signal to another one.
    unsafe { write_volatile(register as *mut u32, value) };
}

fn read(register: usize) -> u32 {
    // SAFETY: as above.
    unsafe { read_volatile(register as *const u32) }
}

/// On core 0, before the others `listen`.
pub fn init() {
    write(ENABLE, 1);
}

/// This core can be stopped from here on. What was sent to it before is over.
pub fn listen() {
    mask();
    write(DISABLE_OWN, 0xFFFF_0000);
    write(PRIORITY_MASK, 0xFF);
    write(INTERFACE_ENABLE, 1);
    loop {
        let signal = read(ACKNOWLEDGE);
        if signal & 0x3FF >= NONE {
            break;
        }
        write(END, signal);
    }
    // SAFETY: the vector for it never returns (cores::stopped).
    unsafe { asm!("dsb sy", "msr daifclr, #2", "isb", options(nostack)) };
}

/// Until this core listens again.
pub fn mask() {
    core::mem::forget(Masked::new());
}

/// Interrupts this core, if it listens.
pub fn stop(core: usize) {
    // SAFETY: a barrier: the other one sees everything written so far.
    unsafe { asm!("dsb sy", options(nostack)) };
    write(SEND, 1 << (16 + core));
    // It has arrived at the controller before anything else happens: the other core throws old signals away when it begins anew.
    read(ENABLE);
    // SAFETY: a barrier.
    unsafe { asm!("dsb sy", options(nostack)) };
}

/// Has a tool on that core stop for now (boot.s). Nothing happens to anybody else there.
pub fn pause(core: usize) {
    // SAFETY: a barrier, as in `stop`.
    unsafe { asm!("dsb sy", options(nostack)) };
    write(SEND, 1 << (16 + core) | 2);
}

/// Asks where that core is: `bench.rs`, and `interrupt` in boot.s.
#[cfg(feature = "bench")]
pub fn sample(core: usize) {
    write(SEND, 1 << (16 + core) | 1);
}

/// While it is alive this core can't be stopped.
pub struct Masked(u64);

impl Masked {
    pub fn new() -> Self {
        let before;
        // SAFETY: only this core's mask.
        unsafe { asm!("mrs {}, daif", "msr daifset, #2", out(reg) before, options(nostack)) };
        Self(before)
    }
}

impl Drop for Masked {
    fn drop(&mut self) {
        // SAFETY: as it was.
        unsafe { asm!("msr daif, {}", in(reg) self.0, options(nostack)) };
    }
}
