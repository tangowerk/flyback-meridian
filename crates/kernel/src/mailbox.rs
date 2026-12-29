//! Property calls to the VideoCore firmware.

use crate::global::Global;
use crate::{PERIPHERALS, mmu, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub const BOARD_REVISION: u32 = 0x0001_0002;
pub const MAC_ADDRESS: u32 = 0x0001_0003;
pub const ARM_MEMORY: u32 = 0x0001_0005;
pub const DISPLAY_COUNT: u32 = 0x0004_0013;
pub const DISPLAY_ID: u32 = 0x0004_0016;
pub const SET_TIMING: u32 = 0x0004_8017;
pub const CLOCK_RATE: u32 = 0x0003_0002;
/// Of the chip, in 1/1000 degrees Celsius.
pub const TEMPERATURE: u32 = 0x0003_0006;
pub const MAX_CLOCK_RATE: u32 = 0x0003_0004;
pub const SET_CLOCK_RATE: u32 = 0x0003_8002;
pub const SET_GPIO: u32 = 0x0003_8041;
pub const SET_REBOOT_FLAGS: u32 = 0x0003_8064;
pub const NOTIFY_REBOOT: u32 = 0x0003_0048;
/// The USB controller has been reset and needs its firmware again.
pub const NOTIFY_USB_RESET: u32 = 0x0003_0058;

const BASE: usize = PERIPHERALS + 0xB880;
const READ: *const u32 = BASE as _;
const STATUS: *const u32 = (BASE + 0x18) as _;
const WRITE: *mut u32 = (BASE + 0x20) as _;
const FULL: u32 = 1 << 31;
const EMPTY: u32 = 1 << 30;
const PROPERTY_CHANNEL: u32 = 8;
/// RAM as the GPU sees it, past its caches.
const BUS: u32 = 0xC000_0000;
const DONE: u32 = 1 << 31;

#[derive(Debug)]
pub enum Error {
    Timeout,
    /// The firmware refused the request.
    Refused,
    /// The firmware doesn't know this tag, or gave an unusable answer.
    NoAnswer,
}

/// A message in whole cache lines of its own.
#[repr(C, align(64))]
pub struct Message(pub [u32; 48]);

/// Calls one tag; the answer replaces the arguments.
pub fn property<const N: usize>(tag: u32, args: [u32; N]) -> Result<[u32; N], Error> {
    let mut m = Message([0; 48]);
    m.0[0] = (6 + N as u32) * 4;
    m.0[2] = tag;
    m.0[3] = N as u32 * 4;
    m.0[5..5 + N].copy_from_slice(&args);
    call(&mut m)?;
    if m.0[4] & DONE == 0 {
        return Err(Error::NoAnswer);
    }
    let mut out = [0; N];
    out.copy_from_slice(&m.0[5..5 + N]);
    Ok(out)
}

/// The message under way: the firmware may still write to it when nobody waits for the answer any more, so never on the stack.
static CALLED: Global<Message> = Global::new(Message([0; 48]));
/// The answer to the last one didn't come in time.
static OWED: AtomicBool = AtomicBool::new(false);
/// A new timing for HDMI takes the firmware about 1.4 s, and everybody else waits behind it.
const PATIENCE_US: u64 = 3_000_000;

/// Sends a whole message, which may hold several tags, and waits for the answer.
pub fn call(m: &mut Message) -> Result<(), Error> {
    // SAFETY: only core 0 calls, and nobody keeps the reference.
    let called = unsafe { CALLED.get() };
    let address = &raw const *called as usize;
    let len = size_of::<Message>();
    let request = bus(&CALLED);
    let deadline = time::micros() + PATIENCE_US;
    // It would be taken for the answer to this one, and the memory is still the firmware's.
    if OWED.load(Relaxed) {
        wait_for(request, deadline)?;
        OWED.store(false, Relaxed);
    }
    called.0 = m.0;
    mmu::clean_invalidate(address, len);
    // SAFETY: mailbox registers; the message is aligned, below 1 GiB and nobody touches it until the answer.
    unsafe {
        while read_volatile(STATUS) & FULL != 0 {
            timeout(deadline)?;
        }
        write_volatile(WRITE, request);
    }
    wait_for(request, deadline).inspect_err(|_| OWED.store(true, Relaxed))?;
    mmu::clean_invalidate(address, len);
    m.0 = called.0;
    if m.0[1] == DONE { Ok(()) } else { Err(Error::Refused) }
}

/// What a message is sent as.
fn bus(message: &'static Global<Message>) -> u32 {
    &raw const *message as usize as u32 | BUS | PROPERTY_CHANNEL
}

fn wait_for(request: u32, deadline: u64) -> Result<(), Error> {
    loop {
        // SAFETY: mailbox registers.
        while unsafe { read_volatile(STATUS) } & EMPTY != 0 {
            timeout(deadline)?;
        }
        // SAFETY: as above.
        if unsafe { read_volatile(READ) } == request {
            return Ok(());
        }
    }
}

/// Before another kernel starts: the firmware may still have to answer somebody who gave up, and would write into the new one's memory. The last to
/// use the mailbox. False: it doesn't answer.
pub fn settle() -> bool {
    !OWED.load(Relaxed) || wait_for(bus(&CALLED), time::micros() + PATIENCE_US).inspect(|_| OWED.store(false, Relaxed)).is_ok()
}

fn timeout(deadline: u64) -> Result<(), Error> {
    if time::micros() > deadline { Err(Error::Timeout) } else { Ok(()) }
}
