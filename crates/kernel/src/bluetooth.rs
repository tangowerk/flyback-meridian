//! The radio for controllers and keyboards: the Pi's Bluetooth chip (CYW43455) at the PL011, GPIO 30 to 33. Off until somebody wants it.
//!
//! What is said to it is in crates/bluetooth. As with USB, everything runs in small steps from the main loop.

use crate::card::{Shelf, User};
use crate::{PERIPHERALS, mailbox, println, time, uart};
use alloc::{boxed::Box, vec::Vec};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::{future::Future, pin::Pin, task::{Context, Poll, Waker}};
use luneo_beam_bluetooth::{Radio, Wire, own_address, start};
use luneo_beam_home::Fault;

/// The chip's own firmware is older and has faults. This file comes from its maker and is on the card beside its licence.
const PATCH: &str = "/firmware/BCM4345C0.hcd";
const MOST_PATCH: usize = 128 << 10;
/// On the firmware's GPIO expander.
const POWER: u32 = 128;
/// After a failure.
const AGAIN_US: u64 = 60_000_000;

const GPIO: usize = PERIPHERALS + 0x20_0000;
const FUNCTION_3: *mut u32 = (GPIO + 0x0C) as _;
const PULL_1: *mut u32 = (GPIO + 0xE8) as _;
const PULL_2: *mut u32 = (GPIO + 0xEC) as _;
/// Reading, writing, and both held back by the other end's line.
const BOTH_WAYS: u32 = 1 | 1 << 8 | 1 << 9 | 1 << 14 | 1 << 15;

/// The PL011 belongs to the radio.
static ON: AtomicBool = AtomicBool::new(false);

type Flow = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
enum State {
    #[default]
    Off,
    /// The patch, as far as it is here.
    Reads(Vec<u8>),
    On(Flow),
}

#[derive(Default)]
pub struct Bluetooth(State);

impl Bluetooth {
    /// Call in every turn of the main loop.
    pub fn poll(&mut self, wanted: bool, mac: [u8; 6], shelf: &mut Shelf) {
        match &mut self.0 {
            State::Off if wanted => self.0 = State::Reads(Vec::new()),
            State::Off => {}
            _ if !wanted => {
                self.0 = State::Off;
                stop();
                println!("bluetooth: off");
            }
            State::Reads(patch) => {
                if let Poll::Ready(there) = read(patch, shelf) {
                    let patch = there.then(|| core::mem::take(patch));
                    self.0 = State::On(Box::pin(run(patch, own_address(mac))));
                }
            }
            State::On(flow) => _ = flow.as_mut().poll(&mut Context::from_waker(Waker::noop())),
        }
    }
}

/// The next piece. Ready: that was all, and whether there is a file.
fn read(patch: &mut Vec<u8>, shelf: &mut Shelf) -> Poll<bool> {
    let mut piece = [0; 4096];
    match core::task::ready!(shelf.at(User::Radio, PATCH, |t, path| t.read(path, patch.len() as u64, &mut piece))) {
        Ok(n) if patch.len() + n > MOST_PATCH => {
            println!("bluetooth: {PATCH} is too long");
            Poll::Ready(false)
        }
        Ok(n) => {
            patch.extend_from_slice(&piece[..n]);
            if n < piece.len() { Poll::Ready(true) } else { Poll::Pending }
        }
        Err(why) => {
            if !matches!(why, Fault::NotFound) {
                println!("bluetooth: {PATCH}: {why}");
            }
            Poll::Ready(false)
        }
    }
}

/// Lets go of the chip, so that another kernel finds everything as after power on.
pub fn stop() {
    if !ON.swap(false, Relaxed) {
        return;
    }
    power(false);
    // SAFETY: registers of the PL011 and of its pins, which are the radio's as long as it is on.
    unsafe {
        write_volatile(uart::CONTROL, 0);
        write_volatile(FUNCTION_3, read_volatile(FUNCTION_3) & !0o7777);
    }
    uart::make_way(false);
}

fn power(on: bool) {
    if let Err(why) = mailbox::property(mailbox::SET_GPIO, [POWER, on as u32]) {
        println!("bluetooth: no power: {why:?}");
    }
}

/// Never ends.
async fn run(patch: Option<Vec<u8>>, address: [u8; 6]) {
    // Under a stream of text there is never a moment without: then a few letters are lost.
    time::until(1_000_000, || (uart::is_quiet() && !mailbox::is_busy()).then_some(())).await;
    uart::make_way(true);
    ON.store(true, Relaxed);
    loop {
        let mut radio = Radio::new(Line::new());
        let since = time::micros();
        match start(&mut radio, patch.as_deref(), address).await {
            Ok(about) => {
                println!("bluetooth: ready after {} ms, patch {}, {about:?}", (time::micros() - since) / 1000, patch.is_some());
                serve(&mut radio).await;
            }
            Err(why) => println!("bluetooth: {why}, {} bytes made no sense, {} arrived damaged", radio.strange(), radio.wire.damaged()),
        }
        radio.wire.power(false);
        time::pause(AGAIN_US).await;
    }
}

#[cfg(not(feature = "test-keys"))]
async fn serve(_: &mut Radio) {
    core::future::pending().await
}

#[cfg(feature = "test-keys")]
pub use trial::look;
#[cfg(feature = "test-keys")]
use trial::serve;

/// For tests: how many of which kind are around. Nothing about them is kept or shown.
#[cfg(feature = "test-keys")]
mod trial {
    use super::*;
    use crate::global::Global;
    use alloc::{format, string::String};
    use luneo_beam_bluetooth::{Kind, scan};

    /// Seconds that are asked for, and what came of it.
    static ASKED: Global<(Option<u8>, Option<String>, bool)> = Global::new((None, None, false));

    pub fn look(seconds: u8) -> Poll<String> {
        // SAFETY: only core 0 comes here, and nobody keeps the reference.
        let asked = unsafe { ASKED.get() };
        if let Some(found) = asked.1.take() {
            asked.2 = false;
            return Poll::Ready(found);
        }
        if !asked.2 {
            (asked.0, asked.2) = (Some(seconds), true);
        }
        Poll::Pending
    }

    pub async fn serve(radio: &mut Radio) {
        loop {
            // SAFETY: as above.
            let seconds = time::until(u64::MAX / 2, || unsafe { ASKED.get() }.0.take()).await.unwrap_or(1);
            let found = match scan(radio, seconds).await {
                Ok(around) => [Kind::Pad, Kind::Keyboard, Kind::Mouse, Kind::Input, Kind::Other]
                    .iter()
                    .map(|k| format!("{k:?} {} classic {} LE, ", around.count(false, *k), around.count(true, *k)))
                    .collect(),
                Err(why) => format!("{why}, "),
            };
            // SAFETY: as above.
            unsafe { ASKED.get() }.1 = Some(format!("{found}{} bytes without sense, {} damaged", radio.strange(), radio.wire.damaged()));
        }
    }
}

struct Line {
    /// Bytes that the UART marked as wrong, or that came behind lost ones.
    damaged: u32,
}

impl Line {
    fn new() -> Self {
        // SAFETY: registers of the pins 30 to 33, which nothing else uses.
        unsafe {
            // Alternate function 3: CTS, RTS, TX, RX. Pull-ups where the chip drives.
            write_volatile(FUNCTION_3, read_volatile(FUNCTION_3) & !0o7777 | 0o7777);
            write_volatile(PULL_1, read_volatile(PULL_1) & !(0xF << 28) | 0b01 << 28);
            write_volatile(PULL_2, read_volatile(PULL_2) & !0xF | 0b01 << 2);
        }
        Self { damaged: 0 }
    }
}

impl Wire for Line {
    fn now(&self) -> u64 {
        time::micros()
    }

    fn receive(&mut self) -> Option<u8> {
        // SAFETY: registers of the PL011, which is the radio's.
        let word = unsafe {
            if read_volatile(uart::FLAGS) & uart::RX_EMPTY != 0 {
                return None;
            }
            read_volatile(uart::DATA)
        };
        self.damaged += (word >> 8 & 0xF != 0) as u32;
        Some(word as u8)
    }

    fn send(&mut self, data: &[u8]) -> usize {
        // SAFETY: as above.
        data.iter().take_while(|b| unsafe {
            let room = read_volatile(uart::FLAGS) & uart::TX_FULL == 0;
            if room {
                write_volatile(uart::DATA, u32::from(**b));
            }
            room
        }).count()
    }

    fn is_sent(&self) -> bool {
        // SAFETY: as above.
        unsafe { read_volatile(uart::FLAGS) & uart::BUSY == 0 }
    }

    fn set_speed(&mut self, speed: u32) {
        let divisor = uart::divisor(speed);
        // SAFETY: as above. Writing LINE_CONTROL makes the new divisor count, and empties the FIFOs when they are turned off before.
        unsafe {
            write_volatile(uart::CONTROL, 0);
            write_volatile(uart::LINE_CONTROL, 0);
            write_volatile(uart::BAUD_INTEGER, divisor >> 6);
            write_volatile(uart::BAUD_FRACTION, divisor & 63);
            write_volatile(uart::LINE_CONTROL, 0b111 << 4);
            // Received: the other end is held back from 3/4 on.
            write_volatile(uart::LEVELS, 0b011 << 3);
            write_volatile(uart::CONTROL, BOTH_WAYS);
        }
    }

    fn power(&mut self, on: bool) {
        power(on);
    }

    fn damaged(&self) -> u32 {
        self.damaged
    }
}
