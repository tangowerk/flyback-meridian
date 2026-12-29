//! The USB controller at the PCIe bus of QEMU's virt machine (with highmem=off).

use core::ptr::{read_volatile, write_volatile};

const CONFIGURATION: usize = 0x3F00_0000;
const WINDOW: usize = 0x1000_0000;
const USB_CLASS: u32 = 0x0C_0330;

/// Devices hang on the controller itself, with or without a hub.
pub const HAS_HUB: bool = false;

#[derive(Debug)]
#[allow(dead_code)]
pub enum Error {
    NoUsb(u32),
}

fn find() -> Option<usize> {
    // SAFETY: the configuration space of bus 0, mapped as device memory.
    (0..32).map(|device| CONFIGURATION + (device << 15)).find(|at| unsafe { read_volatile((at + 8) as *const u32) } >> 8 == USB_CLASS)
}

pub async fn start() -> Result<usize, Error> {
    let at = find().ok_or(Error::NoUsb(0))?;
    // SAFETY: as above.
    unsafe {
        write_volatile((at + 0x10) as *mut u32, WINDOW as u32);
        write_volatile((at + 0x14) as *mut u32, 0);
        write_volatile((at + 4) as *mut u32, 0x6);
    }
    Ok(WINDOW)
}

pub fn stop() {
    if let Some(at) = find() {
        // SAFETY: as above. No access to memory any more.
        unsafe { write_volatile((at + 4) as *mut u32, 0) };
    }
}
