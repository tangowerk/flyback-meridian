//! Clocks of peripherals. Only whole dividers: exact, and without jitter.

use crate::{PERIPHERALS, time};
use core::ptr::{read_volatile, write_volatile};

/// Control registers; the divider comes after each.
pub const DPI: usize = PERIPHERALS + 0x10_1068;
pub const PWM: usize = PERIPHERALS + 0x10_10A0;

/// Sources. All of them follow the crystal, so nothing drifts apart.
#[derive(Clone, Copy)]
pub enum Source {
    /// 54 MHz.
    Crystal = 1,
    /// The output of PLL A that `start_fast` sets up.
    Own = 4,
    /// PLL D, 750 MHz.
    Fast = 6,
}

const PASSWORD: u32 = 0x5A00_0000;
const ON: u32 = 1 << 4;
const BUSY: u32 = 1 << 7;

const MANAGER: usize = PERIPHERALS + 0x10_1000;
/// PLL A also makes the clock of the whole chip: only its output for peripherals is ours, which nobody else uses.
const PLL_A: usize = MANAGER + 0x104;
const LOAD: u32 = 1 << 6;
const HOLD: u32 = 1 << 7;
const PLL_A_CONTROL: usize = MANAGER + 0x1100;
const PLL_A_FRACTION: usize = MANAGER + 0x1200;
const PLL_A_OUTPUT: usize = MANAGER + 0x1500;

/// Runs a clock at 3 GHz / `first` / `second`. False: PLL A doesn't run at that rate.
pub fn start_fast(control: usize, (first, second): (u16, u16)) -> bool {
    // SAFETY: registers of the clock manager.
    let read = |address: usize| unsafe { read_volatile(address as *const u32) };
    // SAFETY: as above.
    let write = |address: usize, value: u32| unsafe { write_volatile(address as *mut u32, PASSWORD | value) };
    // 54 MHz times 55 and 5/9, not divided before.
    let (whole, fraction) = (read(PLL_A_CONTROL), read(PLL_A_FRACTION) & 0xF_FFFF);
    if whole & 0x73FF != 1 << 12 | 55 || fraction.abs_diff((5 << 20) / 9) > 8 || !(1..=255).contains(&first) {
        return false;
    }
    let others = read(PLL_A) & 0xFFF;
    write(PLL_A_OUTPUT, first as u32);
    write(PLL_A, others | LOAD);
    write(PLL_A, others & !(LOAD | HOLD));
    start(control, Source::Own, second as u32);
    true
}

/// Stops a clock at the end of its period: `stands` tells when it does.
pub fn stop(control: usize) {
    // SAFETY: a register of the clock manager.
    unsafe { write_volatile(control as *mut u32, PASSWORD | read_volatile(control as *const u32) & 0xF) };
}

pub fn stands(control: usize) -> bool {
    // SAFETY: as above.
    unsafe { read_volatile(control as *const u32) & BUSY == 0 }
}

/// Runs a clock at the source's rate / `divider`, at least 2: with 1 nothing comes out.
pub fn start(control: usize, source: Source, divider: u32) {
    assert!(control != DPI || divider < 16, "the divider of this clock only has 4 bits");
    let source = source as u32;
    let write = |address: usize, value: u32| {
        // SAFETY: a register of the clock manager.
        unsafe { write_volatile(address as *mut u32, PASSWORD | value) }
    };
    write(control, source);
    let deadline = time::micros() + 10_000;
    // SAFETY: as above.
    while unsafe { read_volatile(control as *const u32) } & BUSY != 0 && time::micros() < deadline {}
    write(control + 4, divider << 12);
    write(control, source | ON);
    time::sleep(100);
}
