//! 15 kHz RGB over DPI for a Pi2SCART HAT, set up without the firmware: it can't change the timing at runtime and knows
//! no real interlacing.
//!
//! Compositor (HVS) channel 0, which the HDMI port used before, feeds pixel valve 0, and that the DPI block. The pixel
//! clock is the crystal divided by a whole number, for a stretched picture a PLL: exact, without the jitter of a
//! fractional divider.

use crate::fb::Framebuffer;
use crate::{PERIPHERALS, clock, display, println, time, uart};
use core::ptr::{read_volatile, write_volatile};
use luneo_beam_proto::{Signal, split};
use luneo_beam_signal::adapter;

const HVS: usize = PERIPHERALS + 0x40_0000;
/// The top bits choose the channel of HDMI 1.
const HDMI_1: usize = HVS + 0x14;
const NO_CHANNEL: u32 = 3 << 30;
/// HDMI 0 has channel 0 or 2. Only tested with HDMI 1.
const HDMI_0: usize = HVS + 0x0C;
const HDMI_0_CHANNEL_0: u32 = 1 << 31;
const LIST: usize = HVS + 0x20;
const CHANNEL: usize = HVS + 0x40;
const BACKGROUND: usize = HVS + 0x44;
const INTERLACED: u32 = 1 << 30;
const STATUS: usize = HVS + 0x48;
/// Not in any documentation; compared with the lines on the pins in both interlaced modes.
const LOWER_FIELD: u32 = 1 << 27;
/// Where our display list lies, in words; the firmware uses the start of the memory.
pub const LIST_AT: u32 = 0x600;
/// First word of a plane without scaling, 8 bits for alpha, red, green and blue.
pub const PLANE_FORMAT: u32 = 0x4800_D807;
const LIST_MEMORY: usize = HVS + 0x4000;

pub const PIXEL_VALVE: usize = PERIPHERALS + 0x20_6000;
const VERTICAL_CONTROL: usize = PIXEL_VALVE + 0x04;
const RUNNING: u32 = 1;

const DPI: usize = PERIPHERALS + 0x20_8000;
const DPI_ID: u32 = 0x0064_7069;

const GPIO: usize = PERIPHERALS + 0x20_0000;
const INPUT: u32 = 0;
const DPI_FUNCTION: u32 = 0b110;
/// Sync on 2 and 3, blue on 4 to 9, green on 10 to 15, red on 16 to 21, each from the lowest of 6 bits.
const PINS: core::ops::RangeInclusive<u32> = 2..=21;
const UART_PINS: core::ops::RangeInclusive<u32> = 14..=15;

fn read(address: usize) -> u32 {
    // SAFETY: only called with registers of the display hardware, the clocks and the pins.
    unsafe { read_volatile(address as *const u32) }
}

fn write(address: usize, value: u32) {
    // SAFETY: as in read.
    unsafe { write_volatile(address as *mut u32, value) }
}

/// False in QEMU, where reading the block would be a fault.
pub fn present() -> bool {
    display::port().is_some() && read(DPI + 4) == DPI_ID
}

/// Looks for an adapter on the pins, 1 ms. Before the log's first line and before anything makes a signal: takes the pins of both, also from a kernel
/// that ran before, and gives back none. `uart::init` has to follow. Not in QEMU, whose pins know no pull.
pub fn look() -> adapter::Found {
    for pin in PINS {
        function(pin, INPUT);
    }
    ask(adapter::look)
}

const PULLS: [usize; 2] = [GPIO + 0xE4, GPIO + 0xE8];

/// The pins of the colours, all of them inputs.
struct Inputs;

impl adapter::Pins for Inputs {
    fn pull(&mut self, up: u32) {
        for (i, register) in PULLS.into_iter().enumerate() {
            let (mut mask, mut pulls) = (0, 0);
            for bit in (0..16).filter(|bit| adapter::ALL >> (i * 16 + bit) & 1 == 1) {
                mask |= 0b11 << (bit * 2);
                pulls |= (if up >> (i * 16 + bit) & 1 == 1 { 0b01 } else { 0b10 }) << (bit * 2);
            }
            write(register, read(register) & !mask | pulls);
        }
        // A cable without a TV set takes 10 us to get there.
        time::sleep(50);
    }

    fn levels(&mut self) -> u32 {
        read(GPIO + 0x34)
    }
}

/// Leaves the pulls as they were.
fn ask<T>(question: impl FnOnce(&mut Inputs) -> T) -> T {
    let before = PULLS.map(read);
    let answer = question(&mut Inputs);
    for (register, pulls) in PULLS.into_iter().zip(before) {
        write(register, pulls);
    }
    answer
}

/// Whether a serial cable is on the pins of the log, 0.3 ms. Between `dark` and `pins`, when all the others are inputs. The log goes on afterwards.
pub fn cable() -> bool {
    uart::apart(|| ask(adapter::cable))
}

/// Takes the signal from the pins and stops it, and HDMI's. A frame later `take_over` may follow.
pub fn dark(hdmi_valve: usize) {
    for pin in PINS.filter(|&pin| is_dpi(pin)) {
        function(pin, INPUT);
    }
    halt();
    write(hdmi_valve + 4, read(hdmi_valve + 4) & !RUNNING);
    uart::hold();
}

/// Takes the compositor from HDMI, and stops the clock: `run` once that stands.
pub fn take_over(hdmi_valve: usize) {
    write(hdmi_valve, read(hdmi_valve) & !1);
    write(HDMI_1, read(HDMI_1) | NO_CHANNEL);
    write(HDMI_0, read(HDMI_0) & !HDMI_0_CHANNEL_0);
    clock::stop(clock::DPI);
}

/// Makes the signal for page 0 of `fb`, which must have the mode's size. It has to be measured before `pins` lets it out: a wrong clock could harm a
/// TV set. False: there is no such clock.
pub fn run(fb: &Framebuffer, t: &Signal) -> bool {
    let h = t.h.map(u32::from);
    let interlaced = t.interlaced as u32;
    if !t.fast {
        clock::start(clock::DPI, clock::Source::Crystal, t.divider as u32);
    } else if !split(t.divider).is_some_and(|by| clock::start_fast(clock::DPI, by)) {
        return false;
    }

    // One plane without scaling, so the pixels of a game stay as they are: format and size, position, alpha, source size, status, address, status, pitch, end.
    let lines = fb.height as u32;
    let list = [
        PLANE_FORMAT, 0, 0x4000_FFF0, lines << 16 | h[0], 0, fb.page_address(0) as u32 | 0xC000_0000, 0, fb.pitch as u32,
        0x8000_0000,
    ];
    for (i, word) in list.into_iter().enumerate() {
        write(LIST_MEMORY + (LIST_AT as usize + i) * 4, word);
    }
    for value in [0, 1 << 30, 0] {
        write(CHANNEL, value); // reset
    }
    write(LIST, LIST_AT);
    // In interlaced modes the compositor takes every other line on its own, and the even ones for the upper field.
    write(BACKGROUND, read(BACKGROUND) & !INTERLACED | (interlaced * INTERLACED));

    let control = 1 << 1 | 46 << 15 | 0b111 << 12 | 1 << 2; // empty FIFO, its fill level, start conditions, DPI clock
    let vertical = 1 << 1 | (interlaced * (1 << 4 | (h[3] / 2) << 6)); // continuous; every other field half a line later
    write(PIXEL_VALVE, 1 << 1);
    place(t);
    for (register, value) in [(0x08, 0), (0x04, vertical), (0x34, 8 << 2), (0x00, control)] {
        write(PIXEL_VALVE + register, value);
    }
    // On, 18 bits without gaps, both syncs active low.
    write(DPI, 1 | 4 << 11 | 1 << 16 | 0b11 << 8);
    write(PIXEL_VALVE, control | 1);
    write(CHANNEL, 1 << 31 | h[0] << 16 | lines);
    write(VERTICAL_CONTROL, vertical | RUNNING);
    true
}

/// Lets the signal out. A cable on the UART, as `cable` finds it, drives one of the pins: never against it.
pub fn pins(uart: bool) {
    if uart {
        println!("a serial cable is on the UART: green only has its lower 4 bits");
    } else {
        uart::stop();
    }
    for pin in PINS.filter(|p| !uart || !UART_PINS.contains(p)) {
        function(pin, DPI_FUNCTION);
    }
}

/// Of the picture's address in our list.
pub fn pointer(word: usize) -> usize {
    LIST_MEMORY + (LIST_AT as usize + word) * 4
}

/// Measures whether the fields are those of this signal: the check in `luneo-beam-signal` has to tell the modes apart.
#[cfg(feature = "test-keys")]
fn is_right(t: &Signal) -> bool {
    const ENABLE: usize = PIXEL_VALVE + 0x24;
    const EVENTS: usize = PIXEL_VALVE + 0x28;
    const FRONT_PORCH: u32 = 1 << 7;
    write(ENABLE, FRONT_PORCH);
    let next = || {
        write(EVENTS, FRONT_PORCH);
        let end = time::micros() + 60_000;
        while read(EVENTS) & FRONT_PORCH == 0 {
            if time::micros() > end {
                return None;
            }
        }
        Some(time::micros())
    };
    // The first field may be shorter.
    let (Some(_), Some(from), Some(to)) = (next(), next(), next()) else {
        println!("no fields");
        return false;
    };
    let want = t.period_ns() / 1000;
    let right = (to - from).abs_diff(want) <= want / 200;
    if !right {
        println!("a field takes {} us, not {want}", to - from);
    }
    right
}

/// Sync and porches. While the output runs: only for the same raster, and best right after a vsync.
pub fn place(t: &Signal) {
    let [h, v] = [t.h, t.v].map(|t| t.map(u32::from));
    let (front, sync, back) = (v[1] - v[0], v[2] - v[1], v[3] - v[2]);
    for (register, value) in [
        (0x0C, (h[3] - h[2]) << 16 | (h[2] - h[1])),
        (0x10, (h[1] - h[0]) << 16 | h[0]),
        (0x14, (back + t.interlaced as u32) << 16 | sync),
        (0x18, front << 16 | v[0]),
        (0x1C, back << 16 | sync),
        (0x20, front << 16 | v[0]),
    ] {
        write(PIXEL_VALVE + register, value);
    }
}

/// Between a vsync and the next one: whether the field has the odd lines.
pub fn lower_field() -> bool {
    read(STATUS) & LOWER_FIELD != 0
}

/// Gives the compositor back to HDMI, which needs a new mode from the firmware then. False: nothing to do.
pub fn stop() -> bool {
    if !present() || read(VERTICAL_CONTROL) & RUNNING == 0 && read(HDMI_1) & NO_CHANNEL != NO_CHANNEL {
        return false;
    }
    give_back();
    // For the start of a kernel: the one before may have left another clock.
    uart::init();
    true
}

/// The same, whatever runs.
pub fn give_back() {
    for pin in PINS {
        function(pin, INPUT);
    }
    uart::start();
    halt();
    write(CHANNEL, 0);
    write(BACKGROUND, read(BACKGROUND) & !INTERLACED);
    write(HDMI_1, read(HDMI_1) & !NO_CHANNEL);
}

/// Whether a pixel valve makes a signal.
pub fn runs(valve: usize) -> bool {
    read(valve + 4) & RUNNING != 0
}

pub fn halt() {
    write(VERTICAL_CONTROL, read(VERTICAL_CONTROL) & !RUNNING);
    write(PIXEL_VALVE, 0);
    write(DPI, 0);
}

fn is_dpi(pin: u32) -> bool {
    read(GPIO + (pin / 10 * 4) as usize) >> (pin % 10 * 3) & 0b111 == DPI_FUNCTION
}

fn function(pin: u32, function: u32) {
    let (register, shift) = (GPIO + (pin / 10 * 4) as usize, pin % 10 * 3);
    write(register, read(register) & !(0b111 << shift) | function << shift);
}

/// How much of two pictures the highest bit of red, green and blue is on at the pins, and the display list: shows without
/// a TV set what comes out. Takes 40 ms.
#[cfg(feature = "test-keys")]
pub fn log_colours() {
    const LEVELS: usize = GPIO + 0x34;
    let (end, mut n, mut on) = (time::micros() + 40_000, 0u32, [0u32; 3]);
    while time::micros() < end {
        for _ in 0..64 {
            let pins = read(LEVELS);
            for (on, pin) in on.iter_mut().zip([21, 15, 9]) {
                *on += pins >> pin & 1;
            }
            n += 1;
        }
    }
    let list: [u32; 17] = core::array::from_fn(|i| read(LIST_MEMORY + (LIST_AT as usize + i) * 4));
    // The check before a signal gets out has to tell the modes apart.
    for (name, mode) in luneo_beam_proto::Mode::PRESETS {
        if let luneo_beam_proto::Mode::Scart(t) = mode && matches!(name, "480i60" | "576i50" | "240p60-384") {
            println!("is it {name}? {}", is_right(&t.plain()));
        }
    }
    println!("colours {:?} of 1000, list {list:x?}", on.map(|c| c as u64 * 1000 / n as u64));
}

/// Follows red at the pins, one look per turn of the main loop: in a standing picture every two fields have as much of it.
#[cfg(feature = "test-keys")]
pub struct Watch {
    field: (u64, u32, u32),
    least: u32,
    most: u32,
    until: u64,
}

#[cfg(feature = "test-keys")]
impl Watch {
    pub const fn new() -> Self {
        Self { field: (0, 0, 0), least: u32::MAX, most: 0, until: 0 }
    }

    pub fn poll(&mut self, two_fields_us: u64, vsyncs: u32) {
        let now = time::micros();
        let (start, n, on) = &mut self.field;
        *n += 1;
        *on += read(GPIO + 0x34) >> 21 & 1;
        if now >= *start + two_fields_us {
            // Turns that took long leave holes: only well filled ones count.
            if *n > 1000 {
                let part = *on * 1000 / *n;
                (self.least, self.most) = (self.least.min(part), self.most.max(part));
            }
            self.field = (now, 0, 0);
        }
        if now >= self.until {
            println!("red between {} and {} of 1000, vsync {vsyncs} at {now} us", self.least, self.most);
            (self.least, self.most, self.until) = (u32::MAX, 0, now + 2_000_000);
        }
    }
}
