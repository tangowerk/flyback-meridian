//! What a home computer or a PC tells about itself when it was switched on, between the start screen and the shell. Everything in it
//! was really looked at, most of it while the start screen was there: nobody waits longer for the shell because of it than the
//! lines need to be read, and any key ends that, too.

use crate::{card::{Shelf, User}, cores, date, display::Display, heap::{self, PICTURES}, mailbox, osd::Keys, println, record, sd, seat, status::Status, sticks::Sticks};
use alloc::{collections::VecDeque, format, string::{String, ToString}, vec, vec::Vec};
use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::task::Poll;
use luneo_beam_games::State;
use luneo_beam_home::{Paired, Zone};
use luneo_beam_post::{self as words, Link, Memory, Row, fit, section};
use luneo_beam_proto::Mode;
use luneo_beam_shell::Shell;
use luneo_beam_storage::home::Home;
use smoltcp::wire::Ipv4Address;

/// Between two lines, for the look.
const LINE_US: u64 = 130_000;
/// The same for more devices under one name.
const DEVICE_US: u64 = 40_000;
/// A line waits so long for what isn't known yet.
const PATIENCE_US: u64 = 1_500_000;
/// How much is free on one that came late is worth so much.
const LATE_US: u64 = 400_000;
/// A disk whose motor starts is worth that, a card reader without a card isn't: no longer than this after it was plugged in.
const DISK_US: u64 = 3_000_000;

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

/// What the shell and the menu know.
pub struct About<'a> {
    /// The keyboard's layout: US, else German.
    pub us: bool,
    /// Controllers that the radio waits for. Empty as long as it is off.
    pub paired: &'a [Paired],
    /// Of the screen.
    pub columns: usize,
    pub rows: usize,
}

/// Name and parts of a line, and whether all is well.
type Line = (&'static str, Vec<String>, bool);

/// A device under its number, which it keeps as long as it is there.
type Device = (u32, Row);
/// The device that Beam was started from, storage without a medium by its slot, players, and other devices for hands.
const START: u32 = 0;
const EMPTY: u32 = 1 << 31;
const PLAYER: u32 = 1 << 30;
const HAND: u32 = 1 << 29;
const PAIRED: u32 = 1 << 28;

#[derive(Default)]
pub struct Post {
    /// The next one of `STEPS`, and since when it is its turn.
    next: usize,
    since: u64,
    begun: bool,
    ended: bool,
    /// Still to be shown: name, text, and whether all is well.
    lines: VecDeque<(&'static str, String, bool)>,
    /// Lines on the screen.
    used: usize,
    /// Devices that were told about.
    told: Vec<u32>,
    /// How much is free there, or why nobody knows.
    rooms: Vec<(u32, Result<u64, String>)>,
    /// Since when something at USB isn't ready.
    unready: Option<u64>,
}

const STORAGE: usize = 3;
const HANDS: usize = 4;
/// What came after its turn.
const LATE: usize = 7;
const STEPS: usize = 8;
/// Below the devices: the network, which may need two lines, and the clock.
const BELOW: usize = 3;

impl Post {
    /// Somebody played before the shell was ever there: it is late for this.
    pub fn skip(&mut self, shell: &mut Shell) {
        if !core::mem::replace(&mut self.ended, true) {
            shell.begin();
        }
    }

    /// Call in every turn while the start screen is there: gets done what takes time. `free`: nobody plays.
    pub fn prepare(&mut self, free: bool, now: u64, shelf: &Shelf) {
        if free {
            test_memory();
        }
        if shelf.library().state() == State::New {
            shelf.read();
        }
        if !self.ended {
            self.is_ready(now, shelf);
        }
    }

    /// Whether all at USB is known, or has had its time.
    fn is_ready(&mut self, now: u64, shelf: &Shelf) -> bool {
        // Whether a disk is the home stands on it.
        let is_ready = empty(shelf.sticks).is_empty() && !(matches!(shelf.home(), Home::Wanted(_)) && !shelf.sticks.mounts.borrow().is_empty());
        if is_ready {
            self.unready = None;
        }
        is_ready || now > *self.unready.get_or_insert(now) + DISK_US
    }

    /// Call in every turn while the shell is on the screen. `hurry`: the rest at once.
    #[expect(clippy::too_many_arguments, reason = "it tells about all of them")]
    pub fn poll(&mut self, hurry: bool, now: u64, facts: Facts, about: &About, keys: &Keys, display: &Display, status: &Status, shelf: &mut Shelf, shell: &mut Shell) {
        if self.ended {
            return;
        }
        let width = about.columns.saturating_sub(Shell::REPORTED);
        if !core::mem::replace(&mut self.begun, true) {
            let mut pieces = vec![format!("{} \"{}\"", env!("CARGO_PKG_VERSION"), luneo_beam_intro::release())];
            pieces.extend(status.build());
            self.show(shell, "Beam", &fit(&pieces, width), true);
            self.since = now;
        }
        loop {
            let pause = if self.lines.front().is_some_and(|l| l.0.is_empty()) { DEVICE_US } else { LINE_US };
            if !hurry && now < self.since + pause {
                return;
            }
            if let Some((name, text, good)) = self.lines.pop_front() {
                self.show(shell, name, &text, good);
                self.since = now;
                continue;
            }
            let last = hurry || now >= self.since + PATIENCE_US;
            match self.next {
                STORAGE => {
                    let ready = self.is_ready(now, shelf);
                    let (rows, known) = self.storage(shelf);
                    if !(ready && known || last) {
                        return;
                    }
                    let below = hands(about, keys, shelf.sticks).len() + BELOW;
                    self.list("Storage", rows, width, about.rows.saturating_sub(self.used + below));
                }
                HANDS => self.list("HID", hands(about, keys, shelf.sticks), width, about.rows.saturating_sub(self.used + BELOW)),
                LATE => {
                    let (mut rows, known) = self.storage(shelf);
                    rows.retain(|r| r.0 & EMPTY == 0 && !self.told.contains(&r.0));
                    if !(rows.is_empty() || known || hurry || now >= self.since + LATE_US) {
                        return;
                    }
                    self.list("Storage", rows, width, about.rows);
                    self.list("HID", hands(about, keys, shelf.sticks), width, about.rows);
                }
                STEPS => {
                    self.ended = true;
                    println!("post: over");
                    shell.begin();
                    // Only a person who has a keyboard there, and hasn't gone past all of this to a game or come from the network.
                    if facts.is_new && keys.types() {
                        println!("asks which keyboard it is");
                        shell.ask_keyboard();
                    }
                    return;
                }
                n => {
                    let Some((name, pieces, good)) = line(n, last, facts, display) else { return };
                    println!("post: {name}: {}{}", pieces.join(", "), if good { "" } else { " (!)" });
                    self.lines.push_back((name, fit(&pieces, if good { width } else { width.saturating_sub(2) }), good));
                }
            }
            self.next += 1;
        }
    }

    fn show(&mut self, shell: &mut Shell, name: &str, text: &str, good: bool) {
        self.used += text.lines().count();
        shell.report(name, text, good);
    }

    /// Those that nobody was told about yet, on `most` lines.
    fn list(&mut self, name: &'static str, devices: Vec<Device>, width: usize, most: usize) {
        let told = &mut self.told;
        let new: Vec<Row> = devices.into_iter().filter_map(|(number, row)| {
            if told.contains(&number) {
                return None;
            }
            told.push(number);
            println!("post: {name}: {}{}", row.log(), if row.good { "" } else { " (!)" });
            Some(row)
        }).collect();
        for (i, text) in section(&new, width, most).into_iter().enumerate() {
            self.lines.push_back((if i == 0 { name } else { "" }, text, new[i].good));
        }
    }

    /// How much is free on a device, once that is known.
    fn free(&mut self, number: u32, mut ask: impl FnMut() -> luneo_beam_home::Answer<luneo_beam_home::Room>) -> Option<Result<u64, String>> {
        // It is asked only once: two that take their time would never have an answer in the same turn.
        if !self.rooms.iter().any(|r| r.0 == number) && let Poll::Ready(room) = ask() {
            self.rooms.push((number, room.map(|r| r.free).map_err(|why| why.to_string())));
        }
        self.rooms.iter().find(|r| r.0 == number).map(|r| r.1.clone())
    }

    /// All devices with something to keep files on, and whether everything about them is known.
    #[inline(never)]
    fn storage(&mut self, shelf: &mut Shelf) -> (Vec<Device>, bool) {
        let (sticks, plugged, media) = (shelf.sticks, shelf.sticks.plugged(), shelf.sticks.all_media());
        let home = match shelf.home() {
            Home::Here(_, mount, _) => Some(*mount),
            Home::Card | Home::Missed(..) => Some(START),
            _ => None,
        };
        let link = |slot: u8| plugged.iter().find(|p| p.slot == slot).map_or(Link::Usb(false), |p| match p.speed {
            "5 Gbit/s" => Link::Usb3,
            "480 Mbit/s" => Link::Usb2(p.hub),
            _ => Link::Usb(p.hub),
        });
        // The SD card, or the disk in its place.
        let free = self.free(START, || shelf.free(User::Shell));
        let mut known = free.is_some();
        let (at, name, size) = match media.iter().find(|m| m.kept) {
            Some(disk) => (link(disk.slot), disk.name.clone(), disk.bytes),
            None if seat::is_usb() => (Link::Usb(false), String::new(), 0),
            None if sd::cid() == [0; 4] => (Link::Sd, String::new(), 0),
            None => (Link::Sd, words::card_name(sd::cid()), sd::Card::size() * 512),
        };
        let marks = ["boot"].into_iter().chain((home == Some(START)).then_some("home")).collect();
        let mut rows = vec![(START, match free {
            Some(Err(why)) => refused(at, name, size, "", &why),
            free => disk(at, name, size, shelf.kind().into(), free, marks),
        })];
        for m in media.iter().filter(|m| !m.kept) {
            let volume = m.volumes.iter().find(|v| !v.name.is_empty()).or(m.volumes.first());
            let row = match volume {
                Some(v) if !v.name.is_empty() => {
                    let free = self.free(m.number, || shelf.at(User::Shell, &format!("/usb/{}", v.name), |t, _| t.room()));
                    known &= free.is_some();
                    let is_home = home.is_some_and(|h| sticks.mounts_of(m.number).contains(&h));
                    let marks = is_home.then_some("home").into_iter().chain((!v.why.is_empty()).then_some("read only")).collect();
                    let kind = if m.volumes.len() > 1 { format!("{} +{}", v.kind, m.volumes.len() - 1) } else { v.kind.clone() };
                    disk(link(m.slot), m.name.clone(), m.bytes, kind, free, marks)
                }
                volume => {
                    let (kind, why) = volume.map_or(("", "can't be read"), |v| (&v.kind, &v.why));
                    refused(link(m.slot), m.name.clone(), m.bytes, kind, why.trim_start_matches(kind).trim_start_matches(": "))
                }
            };
            rows.push((m.number, row));
        }
        // No reason to worry: a card reader is like that all the time.
        rows.extend(empty(sticks).into_iter().map(|(slot, name)| (EMPTY | slot as u32, Row { words: "no medium yet".into(), short: "empty".into(), good: true, ..refused(link(slot), name, 0, "", "") })));
        (rows, known)
    }
}

/// Storage at USB that has nothing to read so far, by its slot, with its name.
fn empty(sticks: &Sticks) -> Vec<(u8, String)> {
    let media = sticks.all_media();
    sticks.plugged().into_iter().filter(|p| p.storage && !media.iter().any(|m| m.slot == p.slot)).map(|p| (p.slot, p.name)).collect()
}

fn disk(link: Link, name: String, bytes: u64, kind: String, free: Option<Result<u64, String>>, marks: Vec<&'static str>) -> Row {
    let size = if bytes > 0 { words::size(bytes) } else { String::new() };
    let free = free.and_then(Result::ok).map_or(String::new(), |free| format!("{} free", words::size(free)));
    Row { link, name, short: size.clone(), cells: vec![size, kind, free], words: String::new(), marks, good: true }
}

fn refused(link: Link, name: String, bytes: u64, kind: &str, why: &str) -> Row {
    Row { words: why.into(), short: format!("{kind} {why}").trim().into(), good: false, ..disk(link, name, bytes, kind.into(), None, Vec::new()) }
}

/// Keyboards, mice and controllers.
#[inline(never)]
fn hands(about: &About, keys: &Keys, sticks: &Sticks) -> Vec<Device> {
    let plugged = sticks.plugged();
    let seats = keys.seats.borrow();
    let row = |link, name: &str, words: String, short: &str| Row { link, name: name.into(), cells: Vec::new(), words, marks: Vec::new(), short: short.into(), good: true };
    let link = |name: &str, hub| if luneo_beam_usb::link(name) == luneo_beam_usb::Link::Receiver { Link::Receiver } else { Link::Usb(hub) };
    let title = |name: &str, id: (u16, u16)| if name.is_empty() { format!("{:04x}:{:04x}", id.0, id.1) } else { name.into() };
    let mut rows = Vec::new();
    for p in plugged.iter().filter(|p| p.hands.keys) {
        let words = words::functions(p.hands.keyboard, p.hands.mouse, about.us);
        let short = if p.hands.keyboard { "keyboard" } else { &words };
        rows.push((HAND | p.slot as u32, row(link(&p.name, p.hub), &title(&p.name, p.id), words.clone(), short)));
    }
    if !plugged.iter().any(|p| p.hands.keyboard || p.hands.keys && !p.hands.mouse) {
        rows.push((HAND, Row { good: false, ..row(Link::None, "", "no keyboard".into(), "no keyboard") }));
    }
    for (player, seat) in seats.all().iter().enumerate().filter_map(|(i, s)| Some((i as u32 + 1, s.as_ref()?))) {
        let device = plugged.iter().find(|p| p.id == seat.id && !p.hands.pad.is_empty() && seat.link != luneo_beam_usb::Link::Bluetooth);
        let link = match seat.link {
            luneo_beam_usb::Link::Bluetooth => Link::Bluetooth,
            _ => link(&seat.name, device.is_some_and(|d| d.hub)),
        };
        let kind = device.map_or(String::new(), |d| format!(", {}", d.hands.pad));
        rows.push((PLAYER | player, row(link, &title(&seat.name, seat.id), format!("gamepad, player {player}{kind}"), &format!("player {player}"))));
    }
    // More of them than can play.
    for (i, p) in plugged.iter().enumerate().filter(|(_, p)| !p.hands.pad.is_empty()) {
        let before = plugged[..i].iter().filter(|q| q.id == p.id && !q.hands.pad.is_empty()).count();
        if seats.all().iter().flatten().filter(|s| s.id == p.id).count() <= before {
            rows.push((PLAYER | (p.slot as u32) << 8, row(link(&p.name, p.hub), &title(&p.name, p.id), format!("gamepad, no player left, {}", p.hands.pad), "gamepad")));
        }
    }
    for (i, pad) in about.paired.iter().enumerate().filter(|(_, p)| !p.here) {
        rows.push((PAIRED | i as u32, row(Link::Bluetooth, &pad.name, "paired, not connected".into(), "paired")));
    }
    rows
}

/// `None`: not known yet. `last`: then say so.
fn line(n: usize, last: bool, facts: Facts, display: &Display) -> Option<Line> {
    let get = |tag, id| mailbox::property(tag, [id, 0]).map_or(0, |[_, value]| value);
    let one = |text: &str| vec![text.to_string()];
    Some(match n {
        0 => {
            let fault = match cores::works() {
                true if cores::helpers() == 2 => None,
                true => Some("cores 2 and 3 don't answer"),
                false => Some("core 1 doesn't answer"),
            };
            ("CPU", words::processor(get(mailbox::CLOCK_RATE, 3) / 1_000_000, get(mailbox::TEMPERATURE, 0) / 1000, fault), fault.is_none())
        }
        1 => {
            let (done, errors, all) = (DONE.load(Relaxed), WRONG.load(Relaxed), free_len());
            if done < all && cores::works() && !last {
                test_memory();
                return None;
            }
            let memory = Memory { size: size() >> 20, free: all >> 20, tested: (done - SKIPPED.load(Relaxed)) >> 20, errors };
            ("Memory", memory.pieces(), memory.is_good())
        }
        2 => {
            let (mode, mhz) = (display.mode(), 1_000_000_000_000 / display.period_ns());
            let lines = if mode.timing().interlaced { "i" } else { "p" };
            let port = if mode.is_scart() { "SCART" } else { "HDMI" };
            ("Display", vec![standard(mode, mhz).into(), port.into(), format!("{}x{}{lines}", mode.width(), mode.height()), format!("{}.{:02} Hz", mhz / 1000, mhz % 1000 / 10)], true)
        }
        // Not the address, where a video shows it to everybody.
        5 if facts.address.is_some() && record::taken().is_some() => ("Network", vec![format!("{} Mbit/s", facts.mbit.unwrap_or(0)), "DHCP".into()], true),
        5 => match (facts.mbit, facts.address) {
            (None | Some(_), None) if !last => return None,
            (None, _) => ("Network", one("no cable"), false),
            (Some(mbit), None) => ("Network", vec![format!("{mbit} Mbit/s"), "DHCP gave no address yet".into()], true),
            (Some(mbit), Some(address)) => ("Network", vec![format!("{address} (DHCP)"), format!("{mbit} Mbit/s")], true),
        },
        _ => match date::now() {
            0 if !last => return None,
            0 => ("Clock", vec!["not set".into(), "the router doesn't tell".into()], true),
            now => ("Clock", one(&format!("{} {}", crate::status::when(facts.zone.local(now)), facts.zone.name(now))), true),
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
