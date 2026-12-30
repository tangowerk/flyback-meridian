//! The radio for controllers and keyboards: the Pi's Bluetooth chip (CYW43455) at the PL011, GPIO 30 to 33. Off until somebody wants it.
//!
//! What is said to it is in crates/bluetooth. As with USB, everything runs in small steps from the main loop.

use crate::card::{Shelf, User};
use crate::{PERIPHERALS, mailbox, osd::Keys, println, time, uart};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::{cell::RefCell, future::Future, pin::Pin, task::{Context, Poll, Waker}};
use luneo_beam_bluetooth::{Bond, Desk, Kind as Seen, News, Wire, Wish, own_address};
use luneo_beam_home::{Air, Fault, Near, Paired, Seek};
use luneo_beam_usb::{Buttons, Kind, Protocol, Reader, Who};

/// The chip's own firmware is older and has faults. This file comes from its maker and is on the card beside its licence.
const PATCH: &str = "/firmware/BCM4345C0.hcd";
const MOST_PATCH: usize = 128 << 10;
/// On the firmware's GPIO expander.
const POWER: u32 = 128;
/// How long the log may take to be out.
const QUIET_US: u64 = 1_000_000;

const GPIO: usize = PERIPHERALS + 0x20_0000;
const FUNCTION_3: *mut u32 = (GPIO + 0x0C) as _;
const PULL_1: *mut u32 = (GPIO + 0xE8) as _;
const PULL_2: *mut u32 = (GPIO + 0xEC) as _;
/// Reading, writing, and both held back by the other end's line.
const BOTH_WAYS: u32 = 1 | 1 << 8 | 1 << 9 | AS_THERE_IS_ROOM | 1 << 15;
/// Our line to the chip follows the room for what it sends.
const AS_THERE_IS_ROOM: u32 = 1 << 14;

/// The PL011 belongs to the radio.
static ON: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
enum State {
    #[default]
    Off,
    /// The patch, as far as it is here.
    Reads(Vec<u8>),
    /// Waits until the log is out, to move it.
    Moves(Option<Vec<u8>>, u64),
    On(Pin<Box<dyn Future<Output = ()>>>),
}

struct Device {
    link: u16,
    reader: Reader,
    who: Who,
    /// Its number, once there is a place for it.
    player: Option<usize>,
}

pub struct Bluetooth {
    state: State,
    desk: Rc<RefCell<Desk>>,
    devices: Vec<Device>,
    /// The pairings of the card have been read.
    knows: bool,
    /// Where in `Desk::found` those are that a person sees.
    near: Vec<usize>,
}

impl Bluetooth {
    pub fn new(desk: Rc<RefCell<Desk>>) -> Self {
        Self { state: State::Off, desk, devices: Vec::new(), knows: false, near: Vec::new() }
    }

    /// Call in every turn of the main loop. Rarely more than a look at two things: it needn't be in there.
    #[inline(never)]
    pub fn poll(&mut self, wanted: bool, mac: [u8; 6], keys: &Keys, shelf: &mut Shelf, air: &mut Air) {
        if air.known && !core::mem::replace(&mut self.knows, true) {
            self.desk.borrow_mut().bonds = air.paired.iter().filter_map(|p| Bond::read(&p.line)).collect();
        }
        if let Some(seek) = air.seek.take() {
            self.seek(seek, air);
        }
        match &mut self.state {
            State::Off if wanted => {
                self.state = State::Reads(Vec::new());
                air.state = "starts".into();
            }
            State::Off => {}
            _ if !wanted => {
                self.desk.borrow_mut().wish = None;
                self.state = State::Off;
                stop();
                while self.desk.borrow_mut().take_news().is_some() {}
                self.devices.drain(..).for_each(|d| d.gone(keys));
                (air.state, air.works) = (String::new(), false);
                self.show(air);
                println!("bluetooth: off");
            }
            State::Reads(patch) => {
                if let Poll::Ready(there) = read(patch, shelf) {
                    let patch = there.then(|| core::mem::take(patch));
                    println!("bluetooth: {} on the card", if patch.is_some() { PATCH } else { "no firmware for the radio" });
                    self.state = State::Moves(patch, time::micros() + QUIET_US);
                }
            }
            State::Moves(patch, until) => {
                // Under a stream of text there is never a moment without: then a few letters are lost.
                if !mailbox::is_busy() && (uart::is_quiet() || time::micros() > *until) {
                    uart::make_way(true);
                    ON.store(true, Relaxed);
                    self.state = State::On(luneo_beam_bluetooth::run(Box::new(Line::new()), patch.take(), own_address(mac), self.desk.clone()));
                }
            }
            State::On(flow) => {
                #[cfg(feature = "test-keys")]
                let before = time::micros();
                _ = flow.as_mut().poll(&mut Context::from_waker(Waker::noop()));
                #[cfg(feature = "test-keys")]
                if time::micros() > before + 1000 {
                    println!("bluetooth: {} us for one step", time::micros() - before);
                }
                loop {
                    let news = self.desk.borrow_mut().take_news();
                    let Some(news) = news else { break };
                    self.hear(news, keys, air);
                }
            }
        }
    }

    #[inline(never)]
    fn hear(&mut self, news: News, keys: &Keys, air: &mut Air) {
        let is_report = matches!(news, News::Report { .. });
        self.take(news, keys, air);
        if !is_report {
            self.show(air);
        }
    }

    /// Who is known, and who of them is here.
    fn show(&self, air: &mut Air) {
        let here = |b: &Bond| self.devices.iter().any(|d| d.who.socket == b.who());
        air.paired = self.desk.borrow().bonds.iter().map(|b| Paired { name: b.title.clone(), here: here(b), line: b.write() }).collect();
    }

    fn seek(&mut self, seek: Seek, air: &mut Air) {
        let mut desk = self.desk.borrow_mut();
        desk.wish = match seek {
            Seek::Look(seconds) => Some(Wish::Look(seconds)),
            Seek::Pair(place) => Some(Wish::Pair(self.near.get(place).copied().unwrap_or(usize::MAX))),
            // Nobody is connected.
            Seek::Forget(place) if matches!(self.state, State::Off) => {
                if place < desk.bonds.len() {
                    desk.bonds.remove(place);
                }
                drop(desk);
                self.show(air);
                air.changed = true;
                return;
            }
            Seek::Forget(place) => Some(Wish::Forget(place)),
        };
    }

    fn take(&mut self, news: News, keys: &Keys, air: &mut Air) {
        match news {
            News::Ready(about) => {
                println!("bluetooth: ready, {about:?}");
                (air.state, air.works) = ("is on".into(), true);
            }
            News::Failed(why) => {
                println!("bluetooth: {why}");
                (air.state, air.works) = (format!("doesn't work: {why}"), false);
            }
            News::Opened { link, who, input } => {
                let kind = Kind::Hid { protocol: Protocol::Other, boot: false, descriptor: 0 };
                let id = (input.vendor, input.product);
                let Some(reader) = Reader::new(kind, &input.description, id, 0) else {
                    println!("bluetooth: {:04x}:{:04x} isn't a controller", id.0, id.1);
                    return;
                };
                let who = Who { id, socket: who, number: 0 };
                let player = keys.plug_pad(who);
                println!("bluetooth: controller {:04x}:{:04x}, player {player:?}", id.0, id.1);
                self.devices.push(Device { link, reader, who, player });
            }
            News::Report { link, number, data } => {
                let Some(d) = self.devices.iter_mut().find(|d| d.link == link) else { return };
                // As with USB: the number in front, if there is one.
                let mut report = Vec::with_capacity(1 + data.len());
                report.extend((number > 0).then_some(number));
                report.extend(data);
                let Some(state) = d.reader.report(&report) else { return };
                if d.player.is_none() && state.buttons != Buttons::NONE {
                    d.player = keys.plug_pad(d.who);
                }
                if let Some(player) = d.player {
                    keys.update_pad(player, state);
                }
            }
            News::Closed { link } => {
                if let Some(at) = self.devices.iter().position(|d| d.link == link) {
                    self.devices.remove(at).gone(keys);
                    println!("bluetooth: a controller has gone");
                }
            }
            News::Bonds => air.changed = true,
            // Names and addresses of others never go to the log.
            News::Found => {
                self.near.clear();
                air.near.clear();
                for (i, f) in self.desk.borrow().found.iter().enumerate().filter(|(_, f)| f.kind == Seen::Pad) {
                    self.near.push(i);
                    air.near.push(Near { kind: "controller", name: f.name.clone(), strength: f.strength });
                }
            }
            News::NotPaired(why) => {
                println!("bluetooth: {why}");
                air.why = Some(format!("{why}"));
            }
            #[cfg(feature = "test-keys")]
            News::Can(can) => can.iter().for_each(|(question, answer)| println!("bluetooth: {question:04x}: {}", trial::hex(answer))),
            #[cfg(feature = "test-keys")]
            News::Counted(found) => trial::counted(found),
        }
    }
}

impl Device {
    fn gone(self, keys: &Keys) {
        if let Some(player) = self.player {
            keys.unplug_pad(player);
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
    if let Err(why) = mailbox::set_line(POWER, on) {
        println!("bluetooth: no power: {why:?}");
    }
}

#[cfg(feature = "test-keys")]
pub use trial::look;

/// For tests: how many of which kind are around. Nothing about them is kept or shown.
#[cfg(feature = "test-keys")]
mod trial {
    use super::*;
    use crate::global::Global;
    use luneo_beam_bluetooth::{Around, Error, Kind};

    /// Whether somebody waits, and what came of it.
    static ASKED: Global<(bool, Option<String>)> = Global::new((false, None));

    pub fn look(desk: &RefCell<Desk>, seconds: u8) -> Poll<String> {
        // SAFETY: only core 0 comes here, and nobody keeps the reference.
        let asked = unsafe { ASKED.get() };
        if let Some(found) = asked.1.take() {
            asked.0 = false;
            return Poll::Ready(found);
        }
        if !core::mem::replace(&mut asked.0, true) {
            desk.borrow_mut().wish = Some(Wish::Count(seconds));
        }
        Poll::Pending
    }

    pub fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn counted(found: Result<Around, Error>) {
        let text = match found {
            Ok(around) => [Kind::Pad, Kind::Keyboard, Kind::Mouse, Kind::Input, Kind::Other]
                .iter()
                .map(|k| format!("{k:?} {} classic {} LE, ", around.count(false, *k), around.count(true, *k)))
                .collect(),
            Err(why) => format!("{why}"),
        };
        // SAFETY: as above.
        unsafe { ASKED.get() }.1 = Some(text);
    }
}

struct Line {
    /// Bytes that the UART marked as wrong, or that came behind lost ones.
    damaged: u32,
    held: bool,
    /// Since the last change of speed.
    #[cfg(feature = "test-keys")]
    bytes: [usize; 2],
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
        Self { damaged: 0, held: false, #[cfg(feature = "test-keys")] bytes: [0; 2] }
    }
}

#[cfg(feature = "test-keys")]
impl Drop for Line {
    fn drop(&mut self) {
        println!("bluetooth: line: {} bytes came, {} damaged, {} sent at the end", self.bytes[0], self.damaged, self.bytes[1]);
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
        #[cfg(feature = "test-keys")]
        (self.bytes[0] += 1);
        Some(word as u8)
    }

    fn send(&mut self, data: &[u8]) -> usize {
        // SAFETY: as above.
        let sent = data.iter().take_while(|b| unsafe {
            let room = read_volatile(uart::FLAGS) & uart::TX_FULL == 0;
            if room {
                write_volatile(uart::DATA, u32::from(**b));
            }
            room
        }).count();
        #[cfg(feature = "test-keys")]
        (self.bytes[1] += sent);
        sent
    }

    fn is_sent(&self) -> bool {
        // SAFETY: as above.
        unsafe { read_volatile(uart::FLAGS) & uart::BUSY == 0 }
    }

    fn set_speed(&mut self, speed: u32) {
        #[cfg(feature = "test-keys")]
        {
            // SAFETY: as above.
            let flags = unsafe { read_volatile(uart::FLAGS) };
            println!("bluetooth: line: {} bytes came, {} damaged, {} sent, flags {flags:x}; now {speed}", self.bytes[0], self.damaged, self.bytes[1]);
            self.bytes = [0; 2];
        }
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
            write_volatile(uart::CONTROL, if self.held { BOTH_WAYS & !AS_THERE_IS_ROOM } else { BOTH_WAYS });
        }
    }

    fn hold(&mut self, held: bool) {
        self.held = held;
        // SAFETY: as above. Without the automatic the line is what bit 11 says: off.
        unsafe { write_volatile(uart::CONTROL, if held { BOTH_WAYS & !AS_THERE_IS_ROOM } else { BOTH_WAYS }) };
    }

    fn power(&mut self, on: bool) {
        #[cfg(feature = "test-keys")]
        println!("bluetooth: power {on}");
        power(on);
    }

    fn damaged(&self) -> u32 {
        self.damaged
    }
}
