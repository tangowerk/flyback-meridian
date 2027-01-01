//! What a home computer or a PC tells about itself when it was switched on, between the start screen and the shell. Everything in it
//! was really looked at, most of it while the start screen was there: nobody waits longer for the shell because of it than the
//! lines need to be read, and any key ends that, too.

use crate::{card::{Shelf, User}, cores, date, display::Display, heap::{self, TOOLS}, mailbox, osd::Keys, println, record, sd, seat, status::Status, sticks::Sticks};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::task::Poll;
use flyback_games::State;
use flyback_home::{Layout, Paired, What, Zone};
use flyback_post::{self as words, Link, Marks, Memory, Row, fit, section};
use flyback_proto::Mode;
use flyback_shell::Shell;
use flyback_storage::{Plugged, home::Home};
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

/// RAM that nothing else uses: behind the pages of the menu, the tray, the pictures of guests and the helper (heap.rs), and all behind the first GiB up to the peripherals.
const FREE: [Range<usize>; 2] = [TOOLS, if cfg!(feature = "usb-sim") { 0x6000_0000 } else { 0x4000_0000 }..0xFC00_0000];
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

/// Whether it may be writing to the memory of tools right now. Once these have it (`heap::is_used`) it doesn't begin there.
pub fn is_at_tools() -> bool {
    cores::busy() && DONE.load(Relaxed) < free()[0].len()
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
    /// A person has set it.
    pub is_fixed: bool,
    pub zone: Zone,
    /// Nobody has said yet what kind of keyboard it is.
    pub is_new: bool,
}

/// What the shell and the menu know.
pub struct About<'a> {
    pub keyboard: Layout,
    /// What the radio waits for. Empty as long as it is off.
    pub paired: &'a [Paired],
    /// Of the screen.
    pub columns: usize,
    pub rows: usize,
}

/// Name and text of a line, and whether all is well.
type Line = (&'static str, String, bool);

/// A device under its number, which it keeps as long as it is there.
type Device = (u32, Row);
/// The device that Flyback was started from, storage without a medium by its slot, players, and other devices for hands.
const START: u32 = 0;
type Room = Result<u64, String>;
const EMPTY: u32 = 1 << 31;
const PLAYER: u32 = 1 << 30;
const HAND: u32 = 1 << 29;
const PAIRED: u32 = 1 << 28;
/// Beside `HAND`: by radio.
const HERE: u32 = 1 << 27;

#[derive(Default)]
pub struct Post {
    /// The next one of `STEPS`, and since when it is its turn.
    next: usize,
    since: u64,
    begun: bool,
    ended: bool,
    /// Still to be shown, the last one first.
    lines: Vec<Line>,
    /// Lines on the screen.
    used: usize,
    /// Devices that were told about.
    told: Vec<u32>,
    /// How much is free there, or why nobody knows.
    rooms: Vec<(u32, Room)>,
    /// What the graphics chip said about itself.
    chip: Option<String>,
    /// Since when something at USB isn't ready.
    unready: Option<u64>,
}

const CHIP: usize = 1;
const STORAGE: usize = 4;
const HANDS: usize = 5;
/// What came after its turn.
const LATE: usize = 8;
const STEPS: usize = 9;
/// Below the devices: the network, which may need two lines, and the clock.
const BELOW: usize = 3;

impl Post {
    /// Somebody played before the shell was ever there: it is late for this.
    pub fn skip(&mut self, shell: &mut Shell) {
        if !core::mem::replace(&mut self.ended, true) {
            shell.begin();
        }
    }

    /// Whether all was told, or won't be.
    pub fn is_over(&self) -> bool {
        self.ended
    }

    /// Call before `poll`: asks when it is the chip's turn, and only once.
    pub fn look_at_chip(&mut self, ask: impl FnOnce() -> Option<([u32; 2], u32)>) {
        if self.next == CHIP && self.chip.is_none() && !self.ended {
            self.chip = Some(words::graphics(ask()));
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
            let build = status.build().map_or(String::new(), |b| format!(", {b}"));
            self.show(shell, "Flyback", &fit(&format!("{} \"{}\"{build}", env!("CARGO_PKG_VERSION"), flyback_intro::release()), width), true);
            self.since = now;
        }
        loop {
            let pause = if self.lines.last().is_some_and(|l| l.0.is_empty()) { DEVICE_US } else { LINE_US };
            if !hurry && now < self.since + pause {
                return;
            }
            if let Some((name, text, good)) = self.lines.pop() {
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
                CHIP => {
                    // After a CPU's line in the same turn: in the next one.
                    let Some(text) = &self.chip else { return };
                    println!("post: GPU: {text}");
                    self.lines.push(("GPU", fit(text, width), true));
                }
                n => {
                    let Some((name, text, good)) = line(n, last, facts, display) else { return };
                    println!("post: {name}: {text}{}", if good { "" } else { " (!)" });
                    self.lines.push((name, fit(&text, if good { width } else { width.saturating_sub(2) }), good));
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
        let mut new = Vec::new();
        for (number, row) in devices {
            if !self.told.contains(&number) {
                self.told.push(number);
                println!("post: {name}: {}{}", row.log(), if row.good { "" } else { " (!)" });
                new.push(row);
            }
        }
        let mut name = name;
        for (text, good) in section(&mut new, width, most) {
            self.lines.insert(0, (core::mem::take(&mut name), text, good));
        }
    }

    /// How much is free on a device, once that is known. `path`: of a stick.
    fn free(&mut self, number: u32, shelf: &mut Shelf, path: Option<&str>) -> Option<&Room> {
        // It is asked only once: two that take their time would never have an answer in the same turn.
        if !self.rooms.iter().any(|r| r.0 == number) {
            let answer = match path {
                Some(path) => shelf.at(User::Shell, path, |t, _| t.room()),
                None => shelf.free(User::Shell),
            };
            if let Poll::Ready(room) = answer {
                self.rooms.push((number, room.map(|r| r.free).map_err(|why| why.to_string())));
            }
        }
        self.rooms.iter().find(|r| r.0 == number).map(|r| &r.1)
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
        // The SD card, or the disk in its place.
        let (at, name, size) = match media.iter().find(|m| m.kept) {
            Some(disk) => (wire(&plugged, disk.slot), disk.name.clone(), disk.bytes),
            None if seat::is_usb() => (Link::None, "USB disk".into(), 0),
            None if sd::cid() == [0; 4] => (Link::Sd, String::new(), 0),
            None => (Link::Sd, words::card_name(sd::cid()), sd::Card::size() * 512),
        };
        let free = self.free(START, shelf, None);
        let mut known = free.is_some();
        let mut rows = Vec::new();
        // On the same disk may be the home, in a partition of its own: that is the large one, and where there has to be room.
        let beside = match shelf.home() {
            Home::Here(_, _, name) => media.iter().filter(|m| m.kept).find_map(|m| Some((m.number, m.volumes.iter().find(|v| v.name == *name)?))),
            _ => None,
        };
        rows.push((START, match (free, beside) {
            (Some(Err(why)), _) => Row::refused(at, name, size, "", why),
            (_, Some((number, large))) => {
                let kind = format!("{} +1", large.kind);
                let free = self.free(number, shelf, Some(&format!("/usb/{}", large.name)));
                known &= free.is_some();
                Row::disk(at, name, size, &kind, bytes(free), Marks { boot: true, home: true, locked: false })
            }
            (free, None) => Row::disk(at, name, size, shelf.kind(), bytes(free), Marks { boot: true, home: home == Some(START), locked: false }),
        }));
        for m in media {
            if m.kept {
                continue;
            }
            let link = wire(&plugged, m.slot);
            // Of several the home, or the largest.
            let volume = m.volumes.iter().filter(|v| !v.name.is_empty()).max_by_key(|v| (shelf.home().is_on(&v.name), v.bytes));
            rows.push((m.number, match volume.or(m.volumes.first()) {
                None => Row::refused(link, m.name, m.bytes, "", "can't be read"),
                Some(v) if v.name.is_empty() => Row::refused(link, m.name, m.bytes, &v.kind, v.why.trim_start_matches(&*v.kind).trim_start_matches(": ")),
                Some(v) => {
                    let free = self.free(m.number, shelf, Some(&format!("/usb/{}", v.name)));
                    known &= free.is_some();
                    let marks = Marks { boot: false, home: home.is_some_and(|h| sticks.mounts_of(m.number).contains(&h)), locked: !v.why.is_empty() };
                    let more = if m.volumes.len() > 1 { format!("{} +{}", v.kind, m.volumes.len() - 1) } else { String::new() };
                    Row::disk(link, m.name, m.bytes, if more.is_empty() { &v.kind } else { &more }, bytes(free), marks)
                }
            }));
        }
        for (slot, name) in empty(sticks) {
            // No reason to worry: a card reader is like that all the time.
            let mut row = Row::refused(wire(&plugged, slot), name, 0, "", "no medium yet");
            row.good = true;
            rows.push((EMPTY | slot as u32, row));
        }
        (rows, known)
    }
}

fn bytes(free: Option<&Room>) -> Option<u64> {
    free?.as_ref().ok().copied()
}

/// How the device of a slot is connected.
fn wire(plugged: &[Plugged], slot: u8) -> Link {
    if plugged.iter().any(|p| p.slot == slot && p.speed == "5 Gbit/s") { Link::Usb3 } else { Link::Usb2 }
}

/// Storage at USB that has nothing to read so far, by its slot, with its name.
fn empty(sticks: &Sticks) -> Vec<(u8, String)> {
    let media = sticks.all_media();
    let mut all = Vec::new();
    for p in sticks.plugged() {
        if p.storage && !media.iter().any(|m| m.slot == p.slot) {
            all.push((p.slot, p.name));
        }
    }
    all
}

/// The same for what is held in hands.
fn held(link: flyback_usb::Link, name: &str, id: (u16, u16), words: String, short: &str) -> Row {
    let link = match link {
        flyback_usb::Link::Bluetooth => Link::Bluetooth,
        _ if flyback_usb::link(name) == flyback_usb::Link::Receiver => Link::Receiver,
        _ => Link::Usb2,
    };
    Row::hand(link, if name.is_empty() { format!("{:04x}:{:04x}", id.0, id.1) } else { name.into() }, words, short)
}

/// Keyboards, mice and controllers.
#[inline(never)]
fn hands(about: &About, keys: &Keys, sticks: &Sticks) -> Vec<Device> {
    let usb = flyback_usb::Link::Usb;
    let plugged = sticks.plugged();
    let seats = keys.seats.borrow();
    let mut rows = Vec::new();
    let mut can_type = false;
    for p in &plugged {
        if p.hands.keys {
            can_type |= p.hands.keyboard || !p.hands.mouse;
            let words = words::functions(p.hands.keyboard, p.hands.mouse, about.keyboard.name());
            rows.push((HAND | p.slot as u32, held(usb, &p.name, p.id, words, if p.hands.keyboard { "keyboard" } else if p.hands.mouse { "mouse" } else { "remote" })));
        }
    }
    for (i, p) in about.paired.iter().enumerate() {
        if let What::Hand { keyboard, mouse, id } = p.what {
            can_type |= keyboard;
            // Under another number once it is here: then it is told about, even if that is late.
            rows.push((if p.here { HAND | HERE } else { PAIRED } | i as u32, words::by_radio(keyboard, mouse, id, p.here, about.keyboard.name())));
        }
    }
    if !can_type {
        rows.push((HAND, Row::refused(Link::None, String::new(), 0, "", "no keyboard")));
    }
    // Those that play, and how many of the same kind.
    let mut playing: Vec<(u16, u16)> = Vec::new();
    for (i, seat) in seats.all().iter().enumerate() {
        let Some(seat) = seat else { continue };
        let mut words = format!("gamepad, player {}", i + 1);
        if seat.link != flyback_usb::Link::Bluetooth {
            playing.push(seat.id);
            if let Some(p) = plugged.iter().find(|p| p.id == seat.id && !p.hands.pad.is_empty()) {
                words = words + ", " + p.hands.pad;
            }
        }
        rows.push((PLAYER | i as u32, held(seat.link, &seat.name, seat.id, words, &format!("player {}", i + 1))));
    }
    for p in &plugged {
        if p.hands.pad.is_empty() {
            continue;
        }
        match playing.iter().position(|id| *id == p.id) {
            Some(i) => _ = playing.swap_remove(i),
            // More of them than can play.
            None => rows.push((PLAYER | (p.slot as u32) << 8, held(usb, &p.name, p.id, format!("gamepad, no player left, {}", p.hands.pad), "gamepad"))),
        }
    }
    for (i, pad) in about.paired.iter().enumerate() {
        if !pad.here && pad.what == What::Pad {
            rows.push((PAIRED | i as u32, held(flyback_usb::Link::Bluetooth, &pad.name, (0, 0), words::AWAY.into(), "paired")));
        }
    }
    rows
}

/// `None`: not known yet. `last`: then say so.
fn line(n: usize, last: bool, facts: Facts, display: &Display) -> Option<Line> {
    let get = |tag, id| mailbox::property(tag, [id, 0]).map_or(0, |[_, value]| value);
    Some(match n {
        0 => {
            let fault = match cores::works() {
                true if cores::helpers() == 2 => "",
                true => "cores 2 and 3 don't answer",
                false => "core 1 doesn't answer",
            };
            ("CPU", words::processor(get(mailbox::CLOCK_RATE, 3) / 1_000_000, get(mailbox::TEMPERATURE, 0) / 1000, fault), fault.is_empty())
        }
        2 => {
            let (done, errors, all) = (DONE.load(Relaxed), WRONG.load(Relaxed), free_len());
            if done < all && cores::works() && !last {
                test_memory();
                return None;
            }
            let memory = Memory { size: size() >> 20, free: all >> 20, tested: (done - SKIPPED.load(Relaxed)) >> 20, errors };
            ("Memory", memory.text(), memory.is_good())
        }
        3 => {
            let (mode, mhz) = (display.mode(), 1_000_000_000_000 / display.period_ns());
            let lines = if mode.timing().interlaced { "i" } else { "p" };
            let port = if mode.is_scart() { "SCART" } else { "HDMI" };
            ("Display", format!("{}, {port}, {}x{}{lines}, {}.{:02} Hz", standard(mode, mhz), mode.width(), mode.height(), mhz / 1000, mhz % 1000 / 10), true)
        }
        // Not the address, where a video shows it to everybody.
        6 if facts.address.is_some() && record::taken().is_some() => ("Network", format!("{}, {}", pace(facts.mbit.unwrap_or(0)), if facts.is_fixed { "fixed" } else { "DHCP" }), true),
        6 => match (facts.mbit, facts.address) {
            (None | Some(_), None) if !last => return None,
            (None, _) => ("Network", "no cable".into(), false),
            (Some(mbit), None) => ("Network", format!("{}, DHCP gave no address yet", pace(mbit)), true),
            (Some(mbit), Some(address)) => ("Network", format!("{address} ({}), {}", if facts.is_fixed { "fixed" } else { "DHCP" }, pace(mbit)), true),
        },
        _ => match date::now() {
            0 if !last => return None,
            0 => ("Clock", "not set, the router doesn't tell".into(), true),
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

fn pace(mbit: u32) -> String {
    if mbit == flyback_home::BY_AIR { "Wi-Fi".into() } else { format!("{mbit} Mbit/s") }
}
