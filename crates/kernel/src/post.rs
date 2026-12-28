//! What a home computer or a PC tells about itself when it was switched on, between the start screen and the shell. Everything in it
//! was really looked at, most of it while the start screen was there: nobody waits longer for the shell because of it than the
//! lines need to be read, and any key ends that, too.

use crate::{card::{Shelf, User}, cores, date, display::Display, mailbox, osd::Keys, println, status::Status};
use alloc::{format, string::{String, ToString}};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::task::Poll;
use luneo_beam_games::State;
use luneo_beam_shell::Shell;
use smoltcp::wire::Ipv4Address;

/// Between two lines, for the look.
const LINE_US: u64 = 130_000;
/// A line waits so long for what isn't known yet.
const PATIENCE_US: u64 = 1_500_000;

/// RAM that nothing else uses, behind the pages of the menu.
const TESTED: core::ops::Range<usize> = 0x1400_0000..0x2000_0000;
/// In one go of core 1, a few milliseconds: a game that wants the core waits for it.
const PIECE: usize = 4 << 20;
/// How far the test is, and how many words were wrong.
static DONE: AtomicUsize = AtomicUsize::new(0);
static WRONG: AtomicUsize = AtomicUsize::new(0);

/// Runs on core 1: every word holds its own address, then the opposite of it.
fn test_piece() {
    let from = TESTED.start + DONE.load(Relaxed);
    let words = (from..from + PIECE).step_by(8);
    let mut wrong = 0;
    for turned in [0, !0] {
        for at in words.clone() {
            // SAFETY: see TESTED.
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
    if cores::works() && !cores::busy() && DONE.load(Relaxed) < TESTED.len() {
        cores::run(test_piece);
    }
}

/// What only the main loop knows.
#[derive(Clone, Copy)]
pub struct Facts {
    pub mbit: Option<u32>,
    pub address: Option<Ipv4Address>,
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

const LINES: usize = 10;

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
            shell.report("Beam", &format!("{}{build}", env!("CARGO_PKG_VERSION")), true);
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
        }
    }
}

/// `None`: not known yet. `last`: then say so.
fn line(n: usize, last: bool, facts: Facts, keys: &Keys, display: &Display, shelf: &mut Shelf) -> Option<Line> {
    let get = |tag, id| mailbox::property(tag, [id, 0]).map_or(0, |[_, value]| value);
    Some(match n {
        0 => ("Processor", format!("ARM Cortex-A72, {} MHz, {} \u{b0}C", get(mailbox::CLOCK_RATE, 3) / 1_000_000, get(mailbox::TEMPERATURE, 0) / 1000), true),
        1 => ("Second core", if cores::works() { "works" } else { "doesn't answer" }.to_string(), cores::works()),
        2 => {
            let (done, wrong) = (DONE.load(Relaxed), WRONG.load(Relaxed));
            if done < TESTED.len() && cores::works() && !last {
                test_memory();
                return None;
            }
            let all = crate::memory() >> 20;
            match wrong {
                0 => ("Memory", format!("{all} MB, {} MB tested", done >> 20), true),
                _ => ("Memory", format!("{wrong} errors in {} MB", done >> 20), false),
            }
        }
        3 => {
            let (mode, mhz) = (display.mode(), 1_000_000_000_000 / display.period_ns());
            let lines = if mode.timing().interlaced { "i" } else { "p" };
            let port = if mode.is_scart() { "SCART" } else { "HDMI" };
            ("Picture", format!("{port}, {}x{}{lines}, {}.{:02} Hz", mode.width(), mode.height(), mhz / 1000, mhz % 1000 / 10), true)
        }
        4 => match shelf.tree(User::Shell, |t| t.room()) {
            Poll::Pending if !last => return None,
            Poll::Pending => ("Card", "still being read".to_string(), true),
            Poll::Ready(Ok((free, all))) => ("Card", format!("{} MB, {} MB free", all / 1_000_000, free / 1_000_000), true),
            Poll::Ready(Err(why)) => ("Card", format!("{why}"), false),
        },
        5 => {
            let library = shelf.library();
            let games = |rest: &str| format!("{} game{}{rest}", library.len(), if library.len() == 1 { "" } else { "s" });
            match library.state() {
                State::New | State::Reading if !last => return None,
                State::New | State::Reading => ("Games", games(" so far"), true),
                State::Ready => ("Games", games(""), true),
                State::Failed => ("Games", "no card to read".to_string(), false),
            }
        }
        6 => match keys.device() {
            Some((vendor, product)) => ("Keys", format!("USB {vendor:04x}:{product:04x}"), true),
            None => ("Keys", "no keyboard or remote".to_string(), false),
        },
        7 => match (facts.mbit, facts.address) {
            (None | Some(_), None) if !last => return None,
            (None, _) => ("Network", "no cable".to_string(), false),
            (Some(mbit), None) => ("Network", format!("{mbit} Mbit/s, no address yet"), true),
            (Some(mbit), Some(address)) => ("Network", format!("{address}, {mbit} Mbit/s"), true),
        },
        8 => match date::now() {
            0 if !last => return None,
            0 => ("Clock", "not set, the router doesn't tell".to_string(), true),
            now => ("Clock", format!("{} UTC", crate::status::when(now)), true),
        },
        _ => ("Start", format!("{}.{} s to the first picture", crate::status::seen() / 1000, crate::status::seen() % 1000 / 100), true),
    })
}
