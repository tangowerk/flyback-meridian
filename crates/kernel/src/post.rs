//! What a home computer or a PC tells about itself when it was switched on, between the start screen and the shell. Everything in it
//! was really looked at, most of it while the start screen was there: nobody waits longer for the shell because of it than the
//! lines need to be read, and any key ends that, too.

use crate::{card::{Shelf, User}, cores, date, display::Display, heap::{self, PICTURES}, mailbox, osd::Keys, println, record, seat, status::Status};
use alloc::{format, string::{String, ToString}};
use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::task::Poll;
use luneo_beam_games::State;
use luneo_beam_home::Zone;
use luneo_beam_proto::Mode;
use luneo_beam_shell::Shell;
use smoltcp::wire::Ipv4Address;

/// Between two lines, for the look.
const LINE_US: u64 = 130_000;
/// A line waits so long for what isn't known yet.
const PATIENCE_US: u64 = 1_500_000;

/// RAM that nothing else uses: behind the pages of the menu, the tray and the pictures of guests (heap.rs), and all behind the first GiB up to the peripherals.
const FREE: [Range<usize>; 2] = [PICTURES.end..0x2000_0000, if cfg!(feature = "usb-sim") { 0x6000_0000 } else { 0x4000_0000 }..0xFC00_0000];
/// In one go of core 1, a few milliseconds: a game that wants the core waits for it.
const PIECE: usize = 4 << 20;
/// The whole RAM, once `size` was asked.
static SIZE: AtomicUsize = AtomicUsize::new(0);
/// How far the test is, and how many words were wrong.
static DONE: AtomicUsize = AtomicUsize::new(0);
static WRONG: AtomicUsize = AtomicUsize::new(0);
/// A recording has it, or an app.
static SKIPPED: AtomicUsize = AtomicUsize::new(0);

/// Bytes of RAM, as the board's number says.
pub fn size() -> usize {
    if SIZE.load(Relaxed) == 0 {
        let size = match mailbox::property(mailbox::BOARD_REVISION, [0]) {
            Ok([revision]) if revision >> 23 & 1 == 1 => (256 << 20) << (revision >> 20 & 7),
            _ => 1 << 30,
        };
        SIZE.store(size, Relaxed);
    }
    SIZE.load(Relaxed)
}

/// For tests: as if the board had only 1 GB.
#[cfg(feature = "test-keys")]
pub fn shrink() {
    SIZE.store(1 << 30, Relaxed);
}

/// The free RAM that this board has.
fn free() -> [Range<usize>; 2] {
    let size = size();
    FREE.map(|part| part.start.min(size)..part.end.min(size))
}

fn free_len() -> usize {
    free().iter().map(Range::len).sum()
}

/// Whether core 1 may be writing there right now.
pub fn is_testing() -> bool {
    cores::busy() && DONE.load(Relaxed) < free_len()
}

/// Where the next piece is.
fn next_piece() -> usize {
    let [near, far] = free();
    let done = DONE.load(Relaxed);
    if done < near.len() { near.start + done } else { far.start + done - near.len() }
}

/// Runs on core 1: every word holds its own address, then the opposite of it.
fn test_piece() {
    let from = next_piece();
    let words = (from..from + PIECE).step_by(8);
    let mut wrong = 0;
    for turned in [0, !0] {
        for at in words.clone() {
            // SAFETY: see FREE.
            unsafe { (at as *mut usize).write_volatile(at ^ turned) };
        }
        for at in words.clone() {
            // SAFETY: as above.
            wrong += (unsafe { (at as *const usize).read_volatile() } != at ^ turned) as usize;
        }
    }
    WRONG.fetch_add(wrong, Relaxed);
    DONE.fetch_add(PIECE, Relaxed);
}

/// The next piece, if there is one and core 1 has nothing else to do.
fn test_memory() {
    if cores::works() && !cores::busy() && !cores::is_wanted() && DONE.load(Relaxed) < free_len() {
        let from = next_piece();
        if record::taken().is_some_and(|taken| from < taken.end && taken.start < from + PIECE) || heap::is_used(from..from + PIECE) {
            // It holds pictures, or an app.
            SKIPPED.fetch_add(PIECE, Relaxed);
            DONE.fetch_add(PIECE, Relaxed);
            return;
        }
        cores::run(test_piece);
    }
}

/// What only the main loop knows.
#[derive(Clone, Copy)]
pub struct Facts {
    pub mbit: Option<u32>,
    pub address: Option<Ipv4Address>,
    pub zone: Zone,
    /// Nobody has said yet what kind of keyboard it is.
    pub is_new: bool,
}

/// Name and value of a line, and whether all is well.
type Line = (&'static str, String, bool);

#[derive(Default)]
pub struct Post {
    /// The next line of `LINES`, and since when it is its turn.
    next: usize,
    since: u64,
    begun: bool,
    ended: bool,
}

const LINES: usize = 8;

impl Post {
    /// Somebody played before the shell was ever there: it is late for this.
    pub fn skip(&mut self, shell: &mut Shell) {
        if !core::mem::replace(&mut self.ended, true) {
            shell.begin();
        }
    }

    /// Call in every turn while the start screen is there: gets done what takes time. `free`: nobody plays.
    pub fn prepare(&mut self, free: bool, shelf: &Shelf) {
        if free {
            test_memory();
        }
        if shelf.library().state() == State::New {
            shelf.read();
        }
    }

    /// Call in every turn while the shell is on the screen. `hurry`: the rest at once.
    #[expect(clippy::too_many_arguments, reason = "it tells about all of them")]
    pub fn poll(&mut self, hurry: bool, now: u64, facts: Facts, keys: &Keys, display: &Display, status: &Status, shelf: &mut Shelf, shell: &mut Shell) {
        if self.ended {
            return;
        }
        if !core::mem::replace(&mut self.begun, true) {
            let build = status.build().map_or(String::new(), |b| format!(", {b}"));
            shell.report("Beam", &format!("{} \"{}\"{build}", env!("CARGO_PKG_VERSION"), luneo_beam_intro::release()), true);
            self.since = now;
        }
        while self.next < LINES && (hurry || now >= self.since + LINE_US) {
            let last = hurry || now >= self.since + PATIENCE_US;
            let Some((name, value, good)) = line(self.next, last, facts, keys, display, shelf) else { return };
            println!("post: {name}: {value}{}", if good { "" } else { " (!)" });
            shell.report(name, &value, good);
            (self.next, self.since) = (self.next + 1, now);
        }
        if self.next == LINES && (hurry || now >= self.since + LINE_US) {
            self.ended = true;
            println!("post: over");
            shell.begin();
            // Only a person who has a keyboard there, and hasn't gone past all of this to a game or come from the network.
            if facts.is_new && keys.types() {
                println!("asks which keyboard it is");
                shell.ask_keyboard();
            }
        }
    }
}

/// `None`: not known yet. `last`: then say so.
fn line(n: usize, last: bool, facts: Facts, keys: &Keys, display: &Display, shelf: &mut Shelf) -> Option<Line> {
    let get = |tag, id| mailbox::property(tag, [id, 0]).map_or(0, |[_, value]| value);
    Some(match n {
        0 => ("Processor", format!("ARM Cortex-A72, {} MHz, {} \u{b0}C", get(mailbox::CLOCK_RATE, 3) / 1_000_000, get(mailbox::TEMPERATURE, 0) / 1000), true),
        1 => match cores::works() {
            true if cores::helpers() == 2 => ("Cores", "4: one for the system, three for games".to_string(), true),
            true => ("Cores", "4, but two of those for games don't answer".to_string(), false),
            false => ("Cores", "4, but the one for games doesn't answer".to_string(), false),
        },
        2 => {
            let (done, wrong, all) = (DONE.load(Relaxed), WRONG.load(Relaxed), free_len());
            if done < all && cores::works() && !last {
                test_memory();
                return None;
            }
            let skipped = SKIPPED.load(Relaxed);
            let (size, all, done) = (size() >> 20, all >> 20, (done - skipped) >> 20);
            match wrong {
                0 if done < all => ("Memory", format!("{size} MB, {done} of {all} MB free tested"), true),
                0 => ("Memory", format!("{size} MB, {all} MB free, all of it tested"), true),
                _ => ("Memory", format!("{wrong} errors in {done} MB"), false),
            }
        }
        3 => {
            let (mode, mhz) = (display.mode(), 1_000_000_000_000 / display.period_ns());
            let lines = if mode.timing().interlaced { "i" } else { "p" };
            let port = if mode.is_scart() { "SCART" } else { "HDMI" };
            ("Picture", format!("{}, {port}, {}x{}{lines}, {}.{:02} Hz", standard(mode, mhz), mode.width(), mode.height(), mhz / 1000, mhz % 1000 / 10), true)
        }
        4 => match shelf.free(User::Shell) {
            Poll::Pending if !last => return None,
            Poll::Pending => ("Storage", format!("{}, still being read", seat::name()), true),
            Poll::Ready(Ok(room)) => ("Storage", format!("{}, {}, {} free", seat::name(), bytes(room.all), bytes(room.free)), true),
            Poll::Ready(Err(why)) => ("Storage", format!("{}: {why}", seat::name()), false),
        },
        5 => match (keys.device(), keys.device_name()) {
            (Some((vendor, product)), name) if name.is_empty() => ("Keys", format!("USB device {vendor:04x}:{product:04x}"), true),
            (Some(_), name) => ("Keys", name, true),
            // Not its name: many have that of their owner in it.
            _ if let Some(here) = keys.radio() => ("Keys", (if here { "a keyboard by radio" } else { "a keyboard by radio, not here yet" }).to_string(), true),
            (None, _) => ("Keys", "no keyboard or remote".to_string(), false),
        },
        // Not the address, where a video shows it to everybody.
        6 if facts.address.is_some() && record::taken().is_some() => ("Network", format!("{} Mbit/s, DHCP", facts.mbit.unwrap_or(0)), true),
        6 => match (facts.mbit, facts.address) {
            (None | Some(_), None) if !last => return None,
            (None, _) => ("Network", "no cable".to_string(), false),
            (Some(mbit), None) => ("Network", format!("{mbit} Mbit/s, DHCP gave no address yet"), true),
            (Some(mbit), Some(address)) => ("Network", format!("{address} (DHCP), {mbit} Mbit/s"), true),
        },
        _ => match date::now() {
            0 if !last => return None,
            0 => ("Clock", "not set, the router doesn't tell".to_string(), true),
            now => ("Clock", format!("{} {}", crate::status::when(facts.zone.local(now)), facts.zone.name(now)), true),
        },
    })
}

/// The name of the signal for people.
fn standard(mode: Mode, mhz: u64) -> &'static str {
    let interlaced = mode.timing().interlaced;
    match (mode, mhz) {
        (Mode::Scart(_), 49_000..=51_000) => if interlaced { "SD PAL" } else { "Low-res PAL" },
        (Mode::Scart(_), 59_000..=61_000) => if interlaced { "SD NTSC" } else { "Low-res NTSC" },
        (Mode::Scart(_), _) => "a timing of its own",
        _ if mode.height() >= 720 => "HD",
        _ => "SD",
    }
}

fn bytes(n: u64) -> String {
    if n >= 10_000_000_000 { format!("{} GB", n / 1_000_000_000) } else { format!("{} MB", n / 1_000_000) }
}
