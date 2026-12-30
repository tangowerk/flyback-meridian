//! Property calls to the VideoCore firmware.

use crate::global::Global;
use crate::{PERIPHERALS, mmu, time};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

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
/// Bits: too little voltage, slowed down, since when the chip is hot; those from 16 on say that it was so once.
pub const THROTTLED: u32 = 0x0003_0046;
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

/// Of a message: what `ask` brings is the longest.
pub const WORDS: usize = 304;

/// A message in whole cache lines of its own.
#[repr(C, align(64))]
pub struct Message(pub [u32; WORDS]);

/// A message with one tag.
pub fn message<const N: usize>(tag: u32, args: [u32; N]) -> Message {
    let mut m = Message([0; WORDS]);
    m.0[0] = (6 + N as u32) * 4;
    m.0[2] = tag;
    m.0[3] = N as u32 * 4;
    m.0[5..5 + N].copy_from_slice(&args);
    m
}

/// Calls one tag; the answer replaces the arguments.
pub fn property<const N: usize>(tag: u32, args: [u32; N]) -> Result<[u32; N], Error> {
    let mut m = message(tag, args);
    call(&mut m)?;
    if m.0[4] & DONE == 0 {
        return Err(Error::NoAnswer);
    }
    let mut out = [0; N];
    out.copy_from_slice(&m.0[5..5 + N]);
    Ok(out)
}

/// Switches a line of the chip next to the firmware's own, from 128 on. For these tags no answer has the mark; whether it went well is in the
/// place of the number: 0 (gpio-raspberrypi-exp.c of Linux).
pub fn set_line(line: u32, on: bool) -> Result<(), Error> {
    let mut m = message(SET_GPIO, [line, on as u32]);
    call(&mut m)?;
    if m.0[5] == 0 { Ok(()) } else { Err(Error::NoAnswer) }
}

/// One of the firmware's own commands, as its tool vcgencmd sends them.
pub fn ask(command: &str) -> Result<alloc::string::String, Error> {
    const COMMAND: u32 = 0x0003_0080;
    const TEXT: usize = 1024;
    let mut args = [0; 1 + TEXT / 4];
    for (i, b) in command.bytes().take(TEXT - 1).enumerate() {
        args[1 + i / 4] |= u32::from(b) << (i % 4 * 8);
    }
    let text: alloc::vec::Vec<u8> = property(COMMAND, args)?[1..].iter().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect();
    Ok(alloc::string::String::from_utf8_lossy(&text).into_owned())
}

/// The message under way: the firmware may still write to it when nobody waits for the answer any more, so never on the stack.
static CALLED: Global<Message> = Global::new(Message([0; WORDS]));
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
        let value = unsafe { read_volatile(READ) };
        if value == request {
            return Ok(());
        }
        note(value);
    }
}

/// The message whose answer nobody waits for, see `send`: the firmware's while it is on its way.
static SENT: Global<Message> = Global::new(Message([0; WORDS]));
/// What it was sent as, 0: there is none.
static REQUEST: AtomicU32 = AtomicU32::new(0);
static ARRIVED: AtomicBool = AtomicBool::new(false);
static SINCE: AtomicU64 = AtomicU64::new(0);
/// The firmware takes its time for a mode; QEMU doesn't, and is made to, so that everybody meets a change under way there, too.
const SLOW_US: u64 = if cfg!(feature = "qemu-card") { 60_000 } else { 0 };

/// Something from the mailbox that isn't for the one who reads it.
fn note(value: u32) {
    if value == REQUEST.load(Relaxed) {
        ARRIVED.store(true, Relaxed);
    } else if value == bus(&CALLED) {
        OWED.store(false, Relaxed);
    }
}

/// Sends a whole message, whose answer `answer` has in a later turn: for what takes the firmware long. One at a time. If the firmware never
/// answered the one before, that memory is still its own: nothing is sent, and `answer` says `Timeout` again.
pub fn send(m: Message) {
    // Behind the one that was sent aside: whoever did that has no more use for it, now that the signal changes.
    if ASIDE.swap(false, Relaxed) {
        // SAFETY: nobody else has a reference.
        *unsafe { NEXT.get() } = m;
        WAITS.store(true, Relaxed);
        return;
    }
    if is_busy() {
        return;
    }
    // SAFETY: nobody else has a reference, and the firmware is done with the one before.
    let sent = unsafe { SENT.get() };
    *sent = m;
    let address = &raw const *sent as usize;
    let request = bus(&SENT);
    mmu::clean_invalidate(address, size_of::<Message>());
    ARRIVED.store(false, Relaxed);
    REQUEST.store(request, Relaxed);
    SINCE.store(time::micros(), Relaxed);
    // SAFETY: mailbox registers; the message is static, and nobody touches it until the answer. The mailbox is never full for long.
    unsafe {
        while read_volatile(STATUS) & FULL != 0 {}
        write_volatile(WRITE, request);
    }
}

/// The message under way isn't one for the display.
static ASIDE: AtomicBool = AtomicBool::new(false);
/// One that goes as soon as the firmware is done with that.
static NEXT: Global<Message> = Global::new(Message([0; WORDS]));
static WAITS: AtomicBool = AtomicBool::new(false);

/// The same for others than the display, which goes first. False: later.
pub fn send_aside(m: Message) -> bool {
    if is_busy() {
        return false;
    }
    send(m);
    ASIDE.store(true, Relaxed);
    true
}

pub fn answer_aside() -> Option<Result<&'static [u32; WORDS], Error>> {
    if !ASIDE.load(Relaxed) {
        return Some(Err(Error::Refused));
    }
    let answer = answer();
    if answer.is_some() {
        ASIDE.store(false, Relaxed);
    }
    answer
}

/// Whether the firmware is at a message from `send`: others have to wait behind it.
pub fn is_busy() -> bool {
    REQUEST.load(Relaxed) != 0
}

/// The answer to `send`, once.
pub fn answer() -> Option<Result<&'static [u32; WORDS], Error>> {
    if WAITS.load(Relaxed) {
        arrived()?.ok();
        WAITS.store(false, Relaxed);
        // SAFETY: nobody else has a reference.
        send(Message(unsafe { NEXT.get() }.0));
    }
    arrived()
}

fn arrived() -> Option<Result<&'static [u32; WORDS], Error>> {
    if !is_busy() {
        return None;
    }
    // SAFETY: mailbox registers.
    while !ARRIVED.load(Relaxed) && unsafe { read_volatile(STATUS) } & EMPTY == 0 {
        // SAFETY: as above.
        note(unsafe { read_volatile(READ) });
    }
    let since = SINCE.load(Relaxed);
    if !ARRIVED.load(Relaxed) {
        return (time::micros() > since + PATIENCE_US).then_some(Err(Error::Timeout));
    }
    if time::micros() < since + SLOW_US {
        return None;
    }
    // SAFETY: the firmware is done with it, and the next `send` comes after whoever reads this.
    let sent = unsafe { SENT.get() };
    mmu::clean_invalidate(&raw const *sent as usize, size_of::<Message>());
    REQUEST.store(0, Relaxed);
    Some(if sent.0[1] == DONE { Ok(&sent.0) } else { Err(Error::Refused) })
}

/// Before another kernel starts: the firmware may still have to answer, also somebody who gave up, and would write into the new one's memory. The
/// last to use the mailbox. False: it doesn't answer.
pub fn settle() -> bool {
    let deadline = time::micros() + PATIENCE_US;
    while OWED.load(Relaxed) || is_busy() && !ARRIVED.load(Relaxed) {
        // SAFETY: mailbox registers.
        if unsafe { read_volatile(STATUS) } & EMPTY == 0 {
            // SAFETY: as above.
            note(unsafe { read_volatile(READ) });
        } else if timeout(deadline).is_err() {
            return false;
        }
    }
    true
}

fn timeout(deadline: u64) -> Result<(), Error> {
    if time::micros() > deadline { Err(Error::Timeout) } else { Ok(()) }
}
