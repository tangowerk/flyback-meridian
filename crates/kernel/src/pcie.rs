//! The PCIe bridge, for the one thing behind it: the VL805 USB controller of the Pi 4.
//!
//! The order of the steps follows Linux (pcie-brcmstb.c) and Circle (bcmpciehostbridge.cpp).

use crate::{mailbox, mmu, println, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};

const BASE: usize = 0xFD50_0000;
const LINK_CAPABILITY: usize = 0x00B8;
const LINK_STATUS: usize = 0x00BE;
const ROOT_CONTROL: usize = 0x00C8;
const LINK_CONTROL_2: usize = 0x00DC;
const VENDOR_REG1: usize = 0x0188;
const CLASS: usize = 0x043C;
const MISC_CONTROL: usize = 0x4008;
const OUT_LOW: usize = 0x400C;
const OUT_HIGH: usize = 0x4010;
const IN1_LOW: usize = 0x402C;
const IN2_LOW: usize = 0x4034;
const IN2_HIGH: usize = 0x4038;
const IN3_LOW: usize = 0x403C;
const STATUS: usize = 0x4068;
const REVISION: usize = 0x406C;
const OUT_BASE_LIMIT: usize = 0x4070;
const OUT_BASE_HIGH: usize = 0x4080;
const OUT_LIMIT_HIGH: usize = 0x4084;
const HARD_DEBUG: usize = 0x4204;
const INTERRUPT_CLEAR: usize = 0x4308;
const INTERRUPT_MASK: usize = 0x4310;
/// The configuration space of the device that INDEX names.
const DEVICE: usize = 0x8000;
const INDEX: usize = 0x9000;
const RESET: usize = 0x9210;

const RESET_DEVICE: u32 = 1;
const RESET_BRIDGE: u32 = 2;
const LINK_UP: u32 = 0x30;
const ROOT: u32 = 0x80;
/// Bus 1, the first device, its first function.
const USB: u32 = 1 << 20;
const USB_CLASS: u32 = 0x0C_0330;
const BRIDGE_CLASS: u32 = 0x06_0400;

/// The window as the bus sees it, and its size.
const BUS: usize = 0xF800_0000;
const WINDOW: usize = 64 << 20;

// Standard configuration space
const COMMAND: usize = 0x04;
const REVISION_CLASS: usize = 0x08;
const CACHE_LINE: usize = 0x0C;
const BAR0: usize = 0x10;
const BAR1: usize = 0x14;
const SECONDARY_BUS: usize = 0x19;
const SUBORDINATE_BUS: usize = 0x1A;
const MEMORY_BASE: usize = 0x20;
const MEMORY_LIMIT: usize = 0x22;
const BRIDGE_CONTROL: usize = 0x3E;
/// Memory, bus master, report parity and system errors.
const COMMAND_ON: u16 = 0x146;

#[derive(Debug)]
pub enum Error {
    NoLink,
    NotRoot,
    /// The class of what was found.
    NoUsb(#[allow(dead_code)] u32),
}

/// The four sockets hang on a hub that is always there.
pub const HAS_HUB: bool = true;

static ON: AtomicBool = AtomicBool::new(false);

fn read(register: usize) -> u32 {
    // SAFETY: registers of the bridge, mapped as device memory.
    unsafe { read_volatile((BASE + register) as *const u32) }
}

fn write(register: usize, value: u32) {
    // SAFETY: as above.
    unsafe { write_volatile((BASE + register) as *mut u32, value) }
}

fn write16(register: usize, value: u16) {
    // SAFETY: as above.
    unsafe { write_volatile((BASE + register) as *mut u16, value) }
}

fn write8(register: usize, value: u8) {
    // SAFETY: as above.
    unsafe { write_volatile((BASE + register) as *mut u8, value) }
}

fn change(register: usize, clear: u32, set: u32) {
    write(register, read(register) & !clear | set);
    read(register);
}

/// Starts the bridge and the USB controller behind it; returns the address of the controller's registers. All that was
/// under way there ends.
pub async fn start() -> Result<usize, Error> {
    ON.store(true, Ordering::Relaxed);
    change(RESET, 0, RESET_BRIDGE);
    change(RESET, 0, RESET_DEVICE);
    time::pause(200).await;
    change(RESET, RESET_BRIDGE, 0);
    change(HARD_DEBUG, 1 << 27, 0); // power for the serial lanes
    time::pause(200).await;
    let revision = read(REVISION) & 0xFFFF;

    // Access to RAM on, answers for missing devices instead of a crash, bursts of 128 bytes.
    change(MISC_CONTROL, 3 << 20, 1 << 12 | 1 << 13);
    // The device sees RAM where we do: 4 GiB from 0 (the size as log2 - 15).
    write(IN2_LOW, 17);
    write(IN2_HIGH, 0);
    change(MISC_CONTROL, 0x1F << 27, 17 << 27);
    change(IN1_LOW, 0x1F, 0);
    change(IN3_LOW, 0x1F, 0);
    write(INTERRUPT_CLEAR, u32::MAX);
    write(INTERRUPT_MASK, u32::MAX);
    change(LINK_CAPABILITY, 0xF, 2);
    // SAFETY: a register of the bridge.
    let control = unsafe { read_volatile((BASE + LINK_CONTROL_2) as *const u16) };
    write16(LINK_CONTROL_2, control & !0xF | 2);

    change(RESET, RESET_DEVICE, 0);
    time::pause(100_000).await;
    time::until(100_000, || (read(STATUS) & LINK_UP == LINK_UP).then_some(())).await.ok_or(Error::NoLink)?;
    if read(STATUS) & ROOT == 0 {
        return Err(Error::NotRoot);
    }

    write(OUT_LOW, BUS as u32);
    write(OUT_HIGH, 0);
    let (first, last) = (mmu::PCIE >> 20, (mmu::PCIE + WINDOW - 1) >> 20);
    write(OUT_BASE_LIMIT, ((last & 0xFFF) << 20 | (first & 0xFFF) << 4) as u32);
    write(OUT_BASE_HIGH, (first >> 12) as u32);
    write(OUT_LIMIT_HIGH, (last >> 12) as u32);
    change(CLASS, 0xFF_FFFF, BRIDGE_CLASS);
    change(VENDOR_REG1, 0xC, 0); // little endian
    change(HARD_DEBUG, 0, 1 << 1); // the clock follows the device's request
    // SAFETY: a register of the bridge.
    let link = unsafe { read_volatile((BASE + LINK_STATUS) as *const u16) };
    println!("pcie: revision {revision:#x}, link generation {} x{}", link & 0xF, link >> 4 & 0x3F);

    write8(CACHE_LINE, 16);
    write8(SECONDARY_BUS, 1);
    write8(SUBORDINATE_BUS, 1);
    write16(MEMORY_BASE, (BUS >> 16) as u16);
    write16(MEMORY_LIMIT, (BUS >> 16) as u16);
    write8(BRIDGE_CONTROL, 1);
    write8(ROOT_CONTROL, 0x10);
    write16(COMMAND, COMMAND_ON);

    // Pis without a flash chip for it get the controller's firmware from the VideoCore.
    let before = time::micros();
    let answer = mailbox::property(mailbox::NOTIFY_USB_RESET, [USB]);
    println!("pcie: USB firmware {answer:x?} after {} us", time::micros() - before);

    write(INDEX, USB);
    let class = read(DEVICE + REVISION_CLASS) >> 8;
    if class != USB_CLASS {
        return Err(Error::NoUsb(class));
    }
    write8(DEVICE + CACHE_LINE, 16);
    write(DEVICE + BAR0, BUS as u32 | 4); // 64 bit
    write(DEVICE + BAR1, 0);
    write16(DEVICE + COMMAND, COMMAND_ON);
    Ok(mmu::PCIE)
}

/// Stops all access to memory, before another program takes it over.
pub fn stop() {
    if ON.swap(false, Ordering::Relaxed) {
        write(RESET, read(RESET) | RESET_DEVICE);
        time::sleep(100);
        write(RESET, read(RESET) | RESET_BRIDGE);
        time::sleep(100);
    }
}
