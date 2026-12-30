//! Log output on GPIO 14/15, 115200 8N1. In SCART mode the DPI output needs these pins.
//!
//! It comes from the PL011 (UART0). The Bluetooth chip can only be reached with that one or with the mini UART (UART1), and needs the better one:
//! while the radio is on (bluetooth.rs), the log comes from the mini UART, on the same pins and at the same speed.

use crate::{PERIPHERALS, global::Global, log, mailbox, time};
use core::fmt;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

const GPIO: usize = PERIPHERALS + 0x20_0000;
const FUNCTION_1: *mut u32 = (GPIO + 0x04) as _;
const PULL_0: *mut u32 = (GPIO + 0xE4) as _;

// The PL011, also for bluetooth.rs while the log is at the mini UART.
const UART: usize = PERIPHERALS + 0x20_1000;
pub const DATA: *mut u32 = UART as _;
pub const FLAGS: *const u32 = (UART + 0x18) as _;
const BAUD_INTEGER: *mut u32 = (UART + 0x24) as _;
const BAUD_FRACTION: *mut u32 = (UART + 0x28) as _;
const LINE_CONTROL: *mut u32 = (UART + 0x2C) as _;
pub const CONTROL: *mut u32 = (UART + 0x30) as _;
pub const LEVELS: *mut u32 = (UART + 0x34) as _;
pub const TX_FULL: u32 = 1 << 5;
pub const RX_EMPTY: u32 = 1 << 4;
pub const BUSY: u32 = 1 << 3;

// The mini UART (BCM2711 ARM Peripherals, 2.2)
const AUX: usize = PERIPHERALS + 0x21_5000;
const AUX_ENABLES: *mut u32 = (AUX + 0x04) as _;
const MINI_DATA: *mut u32 = (AUX + 0x40) as _;
const MINI_CLEAR: *mut u32 = (AUX + 0x48) as _;
const MINI_LINE_CONTROL: *mut u32 = (AUX + 0x4C) as _;
const MINI_STATUS: *const u32 = (AUX + 0x54) as _;
const MINI_CONTROL: *mut u32 = (AUX + 0x60) as _;
const MINI_BAUD: *mut u32 = (AUX + 0x68) as _;
const MINI_READY: u32 = 1;
const MINI_ROOM: u32 = 1 << 5;
const MINI_IDLE: u32 = 1 << 6;

/// The log is at the mini UART.
static MINI: AtomicBool = AtomicBool::new(false);
/// For its register: the chip's clock by 8 times the speed.
static MINI_DIVISOR: AtomicU32 = AtomicU32::new(0);

const CORE_CLOCK: u32 = 4;
const UART_CLOCK: u32 = 2;
const CLOCK_HZ: u32 = 48_000_000;
const BAUD: u32 = 115_200;

pub fn init() {
    // The firmware's default is the same rate; this only guards against a config.txt that changes it.
    let _ = mailbox::property(mailbox::SET_CLOCK_RATE, [UART_CLOCK, CLOCK_HZ, 0]);
    start();
}

/// Takes the pins again after `stop`.
pub fn start() {
    let mini = MINI.load(Relaxed);
    // Alternate function 0 or 5; no pull on TX, pull-up on RX.
    let function = if mini { 0o22 } else { 0o44 };
    // SAFETY: GPIO and UART registers, only used here.
    unsafe {
        if mini {
            write_volatile(MINI_CONTROL, 0);
            write_volatile(MINI_LINE_CONTROL, 0b11); // 8 bits
            write_volatile(MINI_CLEAR, 0b110);
            write_volatile(MINI_BAUD, MINI_DIVISOR.load(Relaxed));
            write_volatile(MINI_CONTROL, 0b11);
        } else {
            set_speed(BAUD);
            write_volatile(CONTROL, 1 | 1 << 8 | 1 << 9); // on, TX, RX
        }
        write_volatile(FUNCTION_1, read_volatile(FUNCTION_1) & !(0o77 << 12) | function << 12);
        write_volatile(PULL_0, read_volatile(PULL_0) & !(0xF << 28) | 0b01 << 30);
    }
    queue(|q| q.held = false);
}

/// 1/64 steps of clock / 16 / baud.
const fn divisor(baud: u32) -> u32 {
    (CLOCK_HZ * 4 + baud / 2) / baud
}

/// The PL011's speed, 8 bits, empty FIFOs. It is off afterwards.
///
/// It takes what is written over with its own clock of 48 MHz. Without a pause behind each the speed was wrong now and then, or the other end got
/// nonsense: of 150 starts of the radio's chip 49 went well, with it all of 500.
pub fn set_speed(speed: u32) {
    let divisor = divisor(speed);
    for (register, value) in [(CONTROL, 0), (LINE_CONTROL, 0), (BAUD_INTEGER, divisor >> 6), (BAUD_FRACTION, divisor & 63), (LINE_CONTROL, 0b111 << 4)] {
        // SAFETY: registers of the PL011.
        unsafe { write_volatile(register, value) };
        time::sleep(2);
    }
}

/// Leaves the PL011 to somebody else, or takes it back. Only when `is_quiet`.
pub fn make_way(yes: bool) {
    if MINI.load(Relaxed) == yes {
        return;
    }
    let was_on = is_on();
    if yes {
        // From the clock of the whole chip, which `enable_uart=1` in config.txt keeps where it is.
        let clock = mailbox::property(mailbox::CLOCK_RATE, [CORE_CLOCK, 0]).map_or(0, |[_, hz]| hz);
        MINI_DIVISOR.store(((clock + 4 * BAUD) / (8 * BAUD)).saturating_sub(1), Relaxed);
    }
    // SAFETY: UART registers. The mini UART's only answer once it is enabled.
    unsafe {
        if yes {
            write_volatile(CONTROL, 0);
            write_volatile(AUX_ENABLES, read_volatile(AUX_ENABLES) | 1);
        } else {
            write_volatile(MINI_CONTROL, 0);
        }
    }
    MINI.store(yes, Relaxed);
    if was_on {
        start();
    }
}

fn is_on() -> bool {
    // SAFETY: UART registers.
    unsafe { if MINI.load(Relaxed) { read_volatile(MINI_CONTROL) & 1 == 1 } else { read_volatile(CONTROL) & 1 == 1 } }
}

fn has_room() -> bool {
    // SAFETY: UART registers.
    unsafe { if MINI.load(Relaxed) { read_volatile(MINI_STATUS) & MINI_ROOM != 0 } else { read_volatile(FLAGS) & TX_FULL == 0 } }
}

fn is_busy() -> bool {
    // SAFETY: UART registers.
    unsafe { if MINI.load(Relaxed) { read_volatile(MINI_STATUS) & MINI_IDLE == 0 } else { read_volatile(FLAGS) & BUSY != 0 } }
}

fn pull(up: u32) {
    // SAFETY: a GPIO register, only used here.
    unsafe { write_volatile(PULL_0, read_volatile(PULL_0) & !(0b11 << 30) | up << 30) }
}

/// Keeps what is queued until `apart` or `start`, so that nothing is on the wire then.
pub fn hold() {
    queue(|q| q.held = true);
}

/// Asks whether a cable is on the pins, while the output is an input and drives nothing. With a cable the log is on afterwards, without it is as it was.
pub fn apart(is_cable: impl FnOnce() -> bool) -> bool {
    if is_on() {
        drain();
    }
    // SAFETY: a GPIO register, only used here and, never at the same time, by scart.rs.
    let before = unsafe { read_volatile(FUNCTION_1) };
    // SAFETY: as before.
    unsafe { write_volatile(FUNCTION_1, before & !(0b111 << 12)) };
    let cable = is_cable();
    // SAFETY: as before.
    unsafe { write_volatile(FUNCTION_1, before) };
    if cable && !is_on() {
        start();
    }
    pull(if cable { 0b01 } else { 0 });
    queue(|q| q.held = false);
    cable
}

/// Lets go of the pins; what is printed from now on only goes to the log in RAM. `init` turns it on again.
pub fn stop() {
    flush_queue();
    drain();
    // SAFETY: a UART register.
    unsafe { write_volatile(if MINI.load(Relaxed) { MINI_CONTROL } else { CONTROL }, 0) };
}

/// Whether `stop` has nothing to wait for.
pub fn is_quiet() -> bool {
    !is_on() || !is_busy() && queue(|q| q.len) == 0
}

/// Text waiting for the UART once `buffer` was called: 115200 baud would hold up the network.
struct Queue {
    on: bool,
    /// `poll` sends nothing.
    held: bool,
    text: [u8; 4096],
    start: usize,
    len: usize,
}

static QUEUE: Global<Queue> = Global::new(Queue { on: false, held: false, text: [0; 4096], start: 0, len: 0 });

/// Runs `f` on the queue.
fn queue<R>(f: impl FnOnce(&mut Queue) -> R) -> R {
    // SAFETY: the one place that uses QUEUE, `f` never comes back here, and there are no interrupts. A fault inside
    // `f` ends in the exception report, which never returns to it.
    f(unsafe { QUEUE.get() })
}

impl Queue {
    fn pop(&mut self) -> Option<u8> {
        let b = (self.len > 0).then(|| self.text[self.start])?;
        self.start = (self.start + 1) % self.text.len();
        self.len -= 1;
        Some(b)
    }

    /// False: not buffered. Text that doesn't fit is lost.
    fn push(&mut self, b: u8) -> bool {
        if self.on && self.len < self.text.len() {
            self.text[(self.start + self.len) % self.text.len()] = b;
            self.len += 1;
        }
        self.on
    }
}

/// From now on printing only queues the text, and `poll` sends it.
pub fn buffer() {
    queue(|q| q.on = true);
}

/// Sends what fits into the UART now.
pub fn poll() {
    if queue(|q| q.held) {
        return;
    }
    // Turned off, `put` drops the text.
    while !is_on() || has_room() {
        let Some(b) = queue(Queue::pop) else { return };
        put(b);
    }
}

pub fn read() -> Option<u8> {
    // SAFETY: UART registers.
    unsafe {
        if MINI.load(Relaxed) {
            (read_volatile(MINI_STATUS) & MINI_READY != 0).then(|| read_volatile(MINI_DATA) as u8)
        } else {
            (read_volatile(FLAGS) & RX_EMPTY == 0).then(|| read_volatile(DATA) as u8)
        }
    }
}

/// Waits until the last byte is on the wire.
pub fn drain() {
    while is_on() && is_busy() {}
}

fn flush_queue() {
    while let Some(b) = queue(Queue::pop) {
        put(b);
    }
}

/// Sends everything queued and prints directly again, for the last words.
pub fn flush() {
    flush_queue();
    queue(|q| q.on = false);
}

struct Uart;

impl fmt::Write for Uart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        log::add(s.as_bytes());
        for b in s.bytes() {
            if b == b'\n' {
                out(b'\r');
            }
            out(b);
        }
        Ok(())
    }
}

fn out(b: u8) {
    if !queue(|q| q.push(b)) {
        put(b);
    }
}

fn put(b: u8) {
    // Turned off it would never have room again.
    if !is_on() {
        return;
    }
    while !has_room() {}
    // SAFETY: a UART register.
    unsafe { write_volatile(if MINI.load(Relaxed) { MINI_DATA } else { DATA }, b as u32) }
}

pub fn print(args: fmt::Arguments) {
    let _ = fmt::Write::write_fmt(&mut Uart, args);
}

#[macro_export]
macro_rules! println {
    () => { $crate::uart::print(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::uart::print(format_args!("{}\n", format_args!($($arg)*))) };
}
