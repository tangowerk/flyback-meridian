//! Flyback Meridian, the kernel: bare metal on a Raspberry Pi 4.
#![no_std]

extern crate alloc;

mod audio;
mod autoexec;
mod bench;
mod bluetooth;
mod browse;
mod card;
mod clock;
mod cores;
mod date;
mod display;
mod eth;
mod far;
mod fb;
mod front;
mod gic;
mod global;
mod grow;
mod heap;
mod hdmi;
mod heat;
mod home;
mod https;
mod led;
mod load;
mod log;
mod mailbox;
#[cfg(feature = "test-keys")]
mod measure;
mod mmu;
mod nas;
mod net;
mod osd;
mod over;
mod ota;
mod pattern;
mod pcie;
mod picture;
mod play;
mod post;
mod pull;
mod record;
mod rest;
mod restart;
mod rng;
mod roms;
mod scart;
mod chip;
mod chip_map;
mod sd;
mod seat;
mod ssh;
mod spent;
mod status;
mod sticks;
mod sweep;
mod time;
mod tools;
mod uart;
mod usb;
#[cfg(feature = "usb-sim")]
mod usb_sim;
mod v3d;
mod wifi;
mod world;
mod xhci;
mod zipped;

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;
use flyback_proto::Mode;
use flyback_signal::adapter::Found;
#[cfg(feature = "test-keys")]
use flyback_signal::output::Output;
use flyback_signal::output::{Said, choose};

// In one piece: `.if` has to know the constants.
global_asm!(".equ FOR_QEMU, {}", ".equ samples, {}", include_str!("boot.s"), const cfg!(feature = "qemu-card") as u32, const cfg!(feature = "bench") as u32);

/// Peripherals as the ARM cores see them ("low peripheral" mode, the firmware's default).
const PERIPHERALS: usize = 0xFE00_0000;

/// What config.txt sets.
const MODE: Mode = Mode::Hdmi480p60;

#[cfg_attr(feature = "home-test", expect(unreachable_code, reason = "the test never ends"))]
#[unsafe(no_mangle)]
extern "C" fn main(tree: usize) -> ! {
    let begun = (time::since_reset(), time::micros());
    // SAFETY: called once, on the only running core, before anything depends on the caches.
    unsafe { mmu::init() };
    log::init();
    led::init();
    // QEMU has no such pins. Before the log, which uses two of them.
    let found = if display::port().is_some() { scart::look() } else { Found::Other };
    uart::init();
    println!();
    println!("flyback {} (Raspberry Pi 4, EL{})", env!("CARGO_PKG_VERSION"), current_el());
    let start = restart::Start::new(tree);
    println!("{} ms after the reset, {} ms by the other clock", begun.0 / 1000, begun.1 / 1000);
    println!("started from {:?}, bootloader {}", start.origin, start.bootloader.unwrap_or(0));
    // From here on every way to hang or crash ends with a restart, on trial with the old kernel.
    restart::watchdog();
    restart::forget_partition();
    board();
    full_speed();
    heap::init(memory());
    cores::start();

    if start.origin == restart::Origin::Ram && !display::set_timing(MODE) {
        // The kernel before may have left another mode. Not after power on: the firmware is still busy with the display.
        println!("no {MODE}");
    }
    let mut fb = match fb::Framebuffer::new(MODE.width() as u32, MODE.height() as u32) {
        Ok(fb) => fb,
        Err(e) => panic!("no framebuffer: {e:?}"),
    };
    println!("framebuffer {}x{} pitch {} at {:#x}", fb.width, fb.height, fb.pitch, fb.address());
    let before = time::micros();
    pattern::draw(&mut fb, 0);
    println!("pattern drawn in {} us", time::micros() - before);
    let mut display = display::Display::new(fb, MODE);
    let before = time::micros();
    seat::find(&start);
    let settings = card::settings();
    println!("settings {}", settings.number);
    if settings.is_new {
        println!("nothing was ever set on this card");
    }
    display.set_places(settings);
    let (output, first) = card::output(start.origin == restart::Origin::Trial).unwrap_or_else(|e| {
        println!("no output or start mode from the card: {e:?}");
        (None, None)
    });
    // A kernel for a test in RAM may have another output than the card says.
    #[cfg(feature = "test-keys")]
    let output = option_env!("FLYBACK_OUTPUT").and_then(Output::from_name).or(output);
    let said = Said { output, start: first, chosen: settings.start.and_then(Mode::from_name) };
    let (chosen, mut mode) = choose(said, found);
    println!("output {chosen}: {found:?} on the pins, {said:?}");
    if display::port().is_some() || output.is_some() {
        display.set_output(Some(chosen));
    } else {
        // Both in QEMU, which has neither.
        mode = said.chosen.or(first).unwrap_or(MODE);
    }
    if mode != MODE {
        display.set_mode(mode);
        let done = display.finish();
        pattern::draw(&mut display.fb, 0);
        println!("start mode {mode}{} after {} ms", if done { "" } else { " failed" }, (time::micros() - before) / 1000);
    }
    grow::start(&mut display, &start);
    println!("all set up {} ms after the reset", time::since_reset() / 1000);
    println!("ready");

    #[cfg(feature = "home-test")]
    home::test(display);

    #[cfg(feature = "fault-test")]
    // SAFETY: not safe at all, the fault is the point.
    unsafe {
        core::ptr::read_volatile(0x1_0000_0000 as *const u32);
    }

    let Some(mac) = mac() else { panic!("no MAC address") };
    // SAFETY: called once.
    match unsafe { eth::Ethernet::new(mac) } {
        Ok(eth) => {
            uart::buffer();
            // SAFETY: called once.
            unsafe { net::run(eth, mac, display, start, settings) }
        }
        Err(e) => panic!("no Ethernet: {e:?}"),
    }
}

/// The firmware leaves the CPU at its lowest clock (600 MHz) and expects the system to raise it. It still slows the CPU
/// down on its own when it gets too hot.
fn full_speed() {
    const ARM: u32 = 3;
    let rate = || mailbox::property(mailbox::CLOCK_RATE, [ARM, 0]).map_or(0, |[_, hz]| hz / 1_000_000);
    let before = rate();
    if let Ok([_, max]) = mailbox::property(mailbox::MAX_CLOCK_RATE, [ARM, 0]) {
        let _ = mailbox::property(mailbox::SET_CLOCK_RATE, [ARM, max, 0]);
    }
    println!("cpu {} MHz, was {before}", rate());
}

fn mac() -> Option<[u8; 6]> {
    let [low, high] = mailbox::property(mailbox::MAC_ADDRESS, [0, 0]).ok()?;
    let (a, b) = (low.to_le_bytes(), high.to_le_bytes());
    Some([a[0], a[1], a[2], a[3], b[0], b[1]])
}

/// End of our part of the first GiB.
fn memory() -> usize {
    mailbox::property(mailbox::ARM_MEMORY, [0, 0]).map_or(0, |[base, size]| base as usize + size as usize)
}

fn board() {
    if let Ok([revision]) = mailbox::property(mailbox::BOARD_REVISION, [0]) {
        println!("board revision {revision:x}");
    }
    if let Some([a, b, c, d, e, f]) = mac() {
        println!("mac {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
    }
    println!("arm memory {} MiB", memory() >> 20);
    // The framebuffer goes to the first display. Firmware ids: 2 is HDMI 0, 7 is HDMI 1.
    if let Ok([count]) = mailbox::property(mailbox::DISPLAY_COUNT, [0]) {
        println!("displays {count}");
    }
    if let Ok([id]) = mailbox::property(mailbox::DISPLAY_ID, [0]) {
        println!("display id {id}");
    }
}

fn current_el() -> u64 {
    let el: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    el >> 2 & 3
}

/// The end, except that a new kernel can still come over the UART for a while. Then the device restarts, and the log of
/// this start can be read over the network.
fn halt() -> ! {
    const WAIT_US: u64 = 10_000_000;
    // The ring would repeat its last sound.
    audio::stop();
    restart::watchdog();
    let mut loader = load::Loader::new(0);
    let end = time::micros() + WAIT_US;
    while time::micros() < end {
        loader.poll();
    }
    restart::restart();
}

/// Class of an exception: memory that can't be read or written.
const DATA_ABORT: u64 = 0x25;

#[unsafe(no_mangle)]
extern "C" fn exception(kind: u64, esr: u64, elr: u64, far: u64, a: usize, b: usize) -> ! {
    // The next four are of guests that were 32 bit programs, which nothing here is.
    const GUEST: u64 = 8;
    if kind == GUEST {
        cores::guest_crashed(esr, elr, far, a, b);
    }
    let name = ["sync", "irq", "fiq", "serror"][kind as usize & 3];
    let why = if name == "sync" && esr >> 26 == DATA_ABORT && mmu::is_guard(far as usize) { "out of stack, " } else { "" };
    if cores::current() != 0 {
        if name == "irq" {
            cores::stopped();
        }
        cores::crash(format_args!("{why}exception {name} esr {esr:#x} elr {elr:#x} far {far:#x}"));
    }
    uart::flush();
    println!("EXCEPTION {name} (vector {kind}) {why}esr {esr:#x} elr {elr:#x} far {far:#x}");
    halt()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    if cores::current() != 0 {
        match info.location() {
            Some(at) => {
                // A person reads it, too: without the folders of whoever built this.
                let file = at.file().rsplit_once("/crates/").map_or(at.file(), |(_, file)| file);
                cores::crash(format_args!("{} ({file}:{})", info.message(), at.line()))
            }
            None => cores::crash(format_args!("{}", info.message())),
        }
    }
    uart::flush();
    println!("PANIC {info}");
    halt()
}
