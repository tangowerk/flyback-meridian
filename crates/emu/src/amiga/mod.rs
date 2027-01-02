//! The Amiga 500 of `crates/a500` with disks in its drives. What is written belongs to the disk, whichever drive it is in.
//!
//! Or started with the image of a hard disk (`hard.rs`): then the disks are only at hand, and the first one is in the drive as long as nothing is on
//! the hard disk. The machine stands still until the card has given what it needs, in the middle of a picture if it must be: the one before stays,
//! and there is no sound.
//!
//! The first pad is in port 2, where games look for it, the mouse in port 1. The second pad takes port 1 as soon as it is used, until
//! the mouse moves.

mod disk;
pub mod blank;
mod keys;
mod values;

use core::mem::take;

use alloc::{boxed::Box, format, sync::Arc, string::String, vec, vec::Vec};

use flyback_a500::floppy::{Track, Written};
use flyback_a500::harddisk::{Asked, Controller};
use flyback_a500::denise::{HEIGHT, PARTS, WIDTH};
use flyback_a500::{Amiga as Core, Config, Disk as Medium, state as a500_state};

use crate::hard;
use crate::input::Keys;
use crate::drives::{Doings, kinds};
use crate::state::{self, Reader};
use crate::{Crew, Error, Field, Game, Input, Inside, Job, Machine, Memory, Modem, Pad, Progress, Roms, System, Told, Video, Wish, has_ending, sum};

const STATE: &[u8; 4] = b"LBA4";
/// The same of a machine with a modem.
const STATE_WITH_MODEM: &[u8; 4] = b"LBA5";
/// Those before it that are still taken: without anything about written disks, then without settings and a second drive, then with tracks that
/// were all of one length.
const OLD: [&[u8; 4]; 3] = [b"LBA1", b"LBA2", b"LBA3"];
/// All disks of a game together, as they are in memory: some more than 12 as strings of bits. The machine needs the rest.
const MOST: usize = 28 << 19;
/// Colour clocks a second.
const CLOCK: u32 = 3_546_895;
const LINE: u32 = 227;
/// The system looks for a disk after some 200 pictures. Whatever doesn't look for one runs after this time.
const START: u32 = 500;
/// Pictures without a disk when it is changed: programs look now and then whether there is one.
const EMPTY: u32 = 50;
/// Of the image of a hard disk.
const HARD: &str = "hdf";
/// In a state, instead of a disk.
const NONE: u8 = 0xFF;
/// The counters of the mouse have 8 bits: in one picture it can't go further, the rest comes in the next one.
const FAR: i32 = 100;

type Disk = (Medium, u64);

/// The value of each of `System::Amiga.options()`.
type Settings = [u8; 5];
/// Their places. All but the speed say what the machine is made of.
const CHIPS: usize = 0;
const CHIP_MEMORY: usize = 1;
const SLOW_MEMORY: usize = 2;
const SPEED: usize = 3;
const DRIVES: usize = 4;
/// Behind these. A state goes on with any.
const MODEM: usize = 8;
/// What there was before anything could be set.
const FIRST: Settings = [0, 0, 1, 0, 0];

/// Something that would be destroyed here isn't touched.
fn not_usable(first: &[u8]) -> Option<&'static str> {
    partition(first, u64::MAX).err()
}

/// Where the Amiga's disk is in an image that begins like this, and its length, in bytes: all of it, or the partition from which it starts. The controller's ROM
/// knows only one, with blocks as `driver.py` says.
fn partition(first: &[u8], size: u64) -> Result<(u64, u64), &'static str> {
    const TABLE: u64 = 16;
    let block = |at: u64| first.get(usize::try_from(at).ok()?.checked_mul(hard::SECTOR)?..)?.get(..hard::SECTOR);
    let Some(table) = (0..TABLE).filter_map(block).find(|b| b.starts_with(b"RDSK")) else { return Ok((0, size)) };
    let long = |b: &[u8], i: usize| b.get(i * 4..i * 4 + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let (mut next, mut found) = (long(table, 7), None);
    // A list that leads back to itself ends, too.
    for _ in 0..32 {
        let Some(b) = block(next as u64).filter(|b| b.starts_with(b"PART")) else { break };
        let starts = long(b, 5) & 1 != 0;
        if starts || found.is_none() {
            found = Some(b);
        }
        if starts {
            break;
        }
        next = long(b, 4);
    }
    let b = found.ok_or("has a table without partitions")?;
    if b[192..195] != *b"DOS" {
        return Err("has a file system that its Kickstart doesn't know");
    }
    let (cylinder, low, high) = (long(b, 35) as u64 * long(b, 37) as u64, long(b, 41) as u64, long(b, 42) as u64);
    let blocks = (high + 1).saturating_sub(low).saturating_mul(cylinder);
    let usual = long(b, 33) == 128 && long(b, 36) == 1 && long(b, 38) == 2 && blocks.is_multiple_of(32);
    if !usual {
        return Err("has a partition whose blocks aren't the usual ones");
    }
    let (from, len) = (low.saturating_mul(cylinder).saturating_mul(512), blocks.saturating_mul(512));
    if blocks == 0 || from.checked_add(len).is_none_or(|end| end > size) { Err("has a partition that is larger than it is") } else { Ok((from, len)) }
}

fn config(s: &Settings) -> Config {
    let (ecs, large) = (s[CHIPS] != 0, s[CHIP_MEMORY] != 0);
    Config { chip_kb: if large { 1024 } else { 512 }, slow_kb: 512 * s[SLOW_MEMORY] as usize, ecs_agnus: ecs || large, ecs_denise: ecs }
}

/// The modem that was chosen, whatever a state had.
fn plug(core: &mut Core, modem: Option<u32>) {
    if let Some(most) = modem {
        core.board.cable.get_or_insert_default().modem.set_line(most, true);
    }
}

/// A drive from outside.
#[derive(Clone, Copy, Default)]
struct Slot {
    disk: Option<usize>,
    /// Pictures until the disk is in it.
    empty: u32,
}

impl Slot {
    fn now(&self) -> Option<usize> {
        self.disk.filter(|_| self.empty == 0)
    }
}

#[derive(Clone)]
pub struct Amiga {
    core: Core,
    id: u64,
    settings: Settings,
    /// Bits a second of its line, 0: as fast as the port.
    modem: Option<u32>,
    disks: Arc<[Disk]>,
    slots: [Slot; 2],
    /// What was written to the disks that aren't in a drive.
    away: Vec<Written>,
    /// Something may have been written that nobody has fetched with `save_changes`.
    altered: bool,
    /// How often somebody has fetched it.
    fetched: u32,
    /// Pictures since it was switched on, up to `START`, which is also set when it reads from a disk.
    started: u32,
    held: Keys,
    caps: bool,
    /// The second pad is in port 1.
    second: bool,
    /// The way of the mouse that isn't told yet, and its counters.
    way: [i32; 2],
    counters: [u8; 2],
    hard: Option<Box<hard::Image>>,
    /// Where the machine's disk begins in it, as soon as that is known.
    start: Option<u64>,
    /// Just switched on, without its hard disk: for one that can't go on with a state.
    fresh: Option<Arc<Amiga>>,
    /// That was so.
    anew: Option<Progress>,
    /// The number of the picture that runs, and whether it isn't complete.
    now: u32,
    halfway: bool,
    rate: u32,
    marked: Option<Marked>,
}

/// What was written to the disks when the last mark was made: as long as it is the same nobody packs it again.
#[derive(Clone)]
struct Marked {
    disks: [Option<usize>; 2],
    written: Vec<Written>,
    changes: Vec<u8>,
}

/// The same tracks, not only equal ones.
fn are_same(a: &Written, b: &Written) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((n, a), (m, b))| {
            n == m
                && match (a, b) {
                    (Track::Sectors(a, x), Track::Sectors(b, y)) => a == b && Arc::ptr_eq(x, y),
                    (Track::Raw(x, a), Track::Raw(y, b)) => a == b && Arc::ptr_eq(x, y),
                    _ => false,
                }
        })
}

/// As the switches of a joystick arrive in JOYxDAT.
fn switches(pad: Pad) -> u16 {
    let [up, down, left, right] = [Pad::UP, Pad::DOWN, Pad::LEFT, Pad::RIGHT].map(|b| pad.has(b) as u16);
    (up ^ left) << 8 | left << 9 | (down ^ right) | right << 1
}

impl Amiga {
    pub fn load(game: &Game, roms: &Roms, changes: Option<&[u8]>) -> Result<Self, Error> {
        let mut size = 0;
        let disks = game.disks.iter().enumerate().map(|(i, data)| {
            let which = if game.disks.len() > 1 { format!("disk {}: ", i + 1) } else { String::new() };
            let disk = Medium::read(data).map_err(|why| Error::Game(format!("{which}{why} ({} bytes)", data.len())))?;
            size += disk.size();
            if size > MOST { Err(Error::Game("there isn't enough memory for so many disks".into())) } else { Ok((disk, sum(data))) }
        });
        let disks = disks.collect::<Result<Arc<[Disk]>, _>>()?;
        // The caller has checked that it is there.
        let settings = core::array::from_fn(|i| game.option(System::Amiga, i) as u8);
        let mut core = Core::new(config(&settings), roms.get(&System::Amiga.roms()[0]).unwrap_or_default());
        let mut id = sum(game.data());
        core.board.disk.fast = settings[SPEED] != 0;
        let modem = crate::modem_speed(game.option(System::Amiga, MODEM));
        plug(&mut core, modem);
        core.board.drives[1].connected = settings[DRIVES] != 0;
        let hard = has_ending(game.name, HARD).then(|| Box::new(hard::Image::new(game.name, not_usable)));
        if let Some(image) = &hard {
            core.board.hard = Some(Box::default());
            id = image.id();
        } else if game.first >= disks.len() {
            return Err(Error::Game("no disk".into()));
        }
        let away = match changes {
            Some(changes) => disk::unpack(&disks, changes).ok_or(Error::Changes)?,
            None => vec![Written::new(); disks.len()],
        };
        let mut amiga = Self {
            core,
            id,
            settings,
            modem,
            slots: [Slot::default(); 2],
            disks,
            away,
            altered: false,
            fetched: 0,
            started: 0,
            held: Keys::default(),
            caps: false,
            second: false,
            way: [0; 2],
            counters: [0; 2],
            hard: None,
            start: None,
            fresh: None,
            anew: None,
            now: 0,
            halfway: false,
            rate: 0,
            marked: None,
        };
        for drive in 0..amiga.drives() {
            amiga.slots[drive].disk = Some(game.first + drive).filter(|d| *d < amiga.disks.len());
            amiga.put_in(drive);
        }
        if hard.is_some() {
            amiga.fresh = Some(Arc::new(amiga.clone()));
            amiga.hard = hard;
        }
        Ok(amiga)
    }

    fn take_input(&mut self, input: &Input) {
        if input.keys != self.held {
            for usage in 0..=u8::MAX {
                let now = input.keys.has(usage);
                let Some(code) = keys::code(usage).filter(|_| now != self.held.has(usage)) else { continue };
                let board = &mut self.core.board;
                if code != keys::CAPS {
                    board.key(code | (!now as u8) << 7);
                } else if now {
                    // It stays down by itself until it is pressed again.
                    self.caps = !self.caps;
                    board.key(code | (!self.caps as u8) << 7);
                }
            }
            // The keyboard restarts the machine, and itself. What waited there is gone.
            let resets = keys::resets(&input.keys);
            if resets != keys::resets(&self.held) {
                self.core.reset(resets);
                self.caps = false;
            }
            self.held = input.keys;
        }
        let (m, [first, second]) = (input.mouse, input.pads);
        if second != Pad::default() {
            self.second = true;
        } else if m.x != 0 || m.y != 0 || m.left || m.right {
            self.second = false;
        }
        for (i, by) in [m.x, m.y].into_iter().enumerate() {
            // Who waves about wildly doesn't want it to go on for seconds.
            self.way[i] = (self.way[i] + by as i32).clamp(-5 * FAR, 5 * FAR);
            let now = self.way[i].clamp(-FAR, FAR);
            self.way[i] -= now;
            self.counters[i] = self.counters[i].wrapping_add(now as u8);
        }
        let board = &mut self.core.board;
        board.joy = [if self.second { switches(second) } else { u16::from_le_bytes(self.counters) }, switches(first)];
        board.fire = [if self.second { second.has(Pad::FIRE) } else { m.left }, first.has(Pad::FIRE)];
        board.second = [if self.second { second.has(Pad::EAST) } else { m.right }, first.has(Pad::EAST)];
    }

    /// The disk is in the drive now, if it is time.
    fn put_in(&mut self, drive: usize) {
        let (disk, written) = match self.slots[drive].now() {
            Some(d) => (Some(self.disks[d].0.clone()), take(&mut self.away[d])),
            None => (None, Written::new()),
        };
        self.core.board.drives[drive].holds(disk, written);
    }

    fn take_out(&mut self, drive: usize) {
        if let Some(d) = take(&mut self.slots[drive]).now() {
            self.away[d] = self.core.board.drives[drive].written().clone();
        }
        self.core.board.drives[drive].insert(None);
    }

    /// The disk of a state, by its sum: there may be more disks now, or in another order.
    fn find(&self, r: &mut Reader) -> Result<Option<usize>, Error> {
        let (place, sum) = (r.byte()?, r.take(8)?);
        if place == NONE {
            return Ok(None);
        }
        let is = |i: &usize| self.disks.get(*i).is_some_and(|d| d.1.to_le_bytes() == *sum);
        Some(place as usize).filter(is).or_else(|| (0..self.disks.len()).find(is)).ok_or(Error::State).map(Some)
    }

    fn name_disk(&self, drive: usize, out: &mut Vec<u8>) {
        let disk = self.slots[drive].disk;
        out.push(disk.map_or(NONE, |d| d as u8));
        out.extend(disk.map_or(0, |d| self.disks[d].1).to_le_bytes());
    }

    /// Switched off and on. What was written to the disks stays.
    fn begin_anew(&mut self) {
        let Some(fresh) = self.fresh.clone() else { return };
        (0..2).for_each(|drive| self.take_out(drive));
        let mut new = Amiga::clone(&fresh);
        (0..2).for_each(|drive| new.take_out(drive));
        new.slots = fresh.slots;
        (new.away, new.altered, new.hard, new.fresh) = (take(&mut self.away), true, self.hard.take(), Some(fresh));
        new.anew = Some(Progress::Failed("The hard disk has changed too much since then: started from the beginning".into()));
        new.set_sound_rate(self.rate);
        *self = new;
        (0..2).for_each(|drive| self.put_in(drive));
    }

    /// Looks where the disk is in its image. False: nobody knows yet.
    fn find_start(&mut self) -> bool {
        let Some(image) = self.hard.as_mut().filter(|_| self.start.is_none()) else { return true };
        let size = image.size.unwrap_or(0);
        if let Some(first) = image.beginning() {
            self.start = Some(partition(first, size).map_or(0, |p| p.0));
        }
        self.start.is_some() || image.broken.is_some()
    }

    /// The beginning of the hard disk is here: the machine can be switched on. False: more of it is needed for that.
    fn begin(&mut self) -> bool {
        let Some(image) = &mut self.hard else { return true };
        let size = image.size.unwrap_or(0);
        let (from, len) = image.first().and_then(|first| partition(first, size).ok()).unwrap_or((0, size));
        let controller = Controller::new(len);
        let mut has_system = false;
        if image.broken.is_none() {
            let mut sector = |at: u64| image.serve(hard::Asked::Read { from: from + at * 512, len: 512 });
            let Some(first) = sector(0) else { return false };
            if first.is_ok_and(|b| b.starts_with(b"DOS")) {
                // In the middle. As long as no file is there nothing can start from it, and the disk with the system stays in the drive.
                let Some(root) = sector((controller.sectors as u64).div_ceil(2)) else { return false };
                has_system = !root.is_ok_and(|b| b[..4] == [0, 0, 0, 2] && b[24..312].iter().all(|b| *b == 0));
            }
        }
        if has_system {
            (0..2).for_each(|drive| self.take_out(drive));
        }
        self.core.board.hard = self.hard.as_ref().is_some_and(|i| i.broken.is_none()).then(|| Box::new(controller));
        true
    }

    /// One picture, or what of it can be done. False: it isn't complete, the hard disk is needed.
    fn run(&mut self, input: &Input) -> bool {
        if let Some(image) = &mut self.hard {
            if !image.is_settled() {
                return false;
            }
            if image.is_lost() {
                self.begin_anew();
            }
        }
        if let Some(image) = &self.hard && self.core.board.hard.as_ref().is_some_and(|h| h.sectors == 0) {
            if !image.is_ready() {
                return false;
            }
            if !self.begin() {
                return false;
            }
        }
        if !self.find_start() {
            return false;
        }
        if !self.halfway {
            self.take_input(input);
            for drive in 0..2 {
                let empty = &mut self.slots[drive].empty;
                if *empty > 0 {
                    *empty -= 1;
                    if *empty == 0 {
                        self.put_in(drive);
                    }
                }
            }
            self.now = self.core.board.pictures;
        }
        self.halfway = true;
        loop {
            if let Some(asked) = self.core.board.asked() {
                let start = self.start.unwrap_or(0);
                let Some(answer) = self.hard.as_mut().and_then(|image| image.serve(match &asked {
                    Asked::Read { from, len } => hard::Asked::Read { from: start + from, len: *len },
                    Asked::Write { from, data } => hard::Asked::Write { from: start + from, data },
                })) else { return false };
                self.core.board.answer(answer.as_deref().ok());
                self.started = START;
            }
            if self.core.run_from(self.now) {
                self.halfway = false;
                return true;
            }
        }
    }

    /// What was written to each disk.
    fn written(&mut self) -> Vec<&Written> {
        let mut all: Vec<&Written> = self.away.iter().collect();
        for (slot, drive) in self.slots.iter().zip(&mut self.core.board.drives) {
            if let Some(d) = slot.now() {
                all[d] = drive.written();
            }
        }
        all
    }

    /// Of all disks.
    fn changes(&mut self) -> Vec<u8> {
        if self.disks.is_empty() {
            return Vec::new();
        }
        let disks = self.disks.clone();
        disk::pack(&disks, &self.written())
    }
}

/// See [`crate::Emulator::changes_in`].
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let mut r = Reader([STATE, STATE_WITH_MODEM, OLD[2], OLD[1]].iter().find_map(|magic| state::peek(state, magic))?);
    let size = r.number().ok()? as usize;
    // Of a machine without disks there are none.
    r.take(size).ok().filter(|changes| !changes.is_empty())
}

impl Machine for Amiga {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: LINE * (312 + self.core.board.shown.long as u32) }
    }

    fn field(&self) -> Option<Field> {
        let shown = &self.core.board.shown;
        shown.laced.then_some(if shown.long { Field::Upper } else { Field::Lower })
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        if !self.run(input) {
            // The way of the mouse isn't lost.
            self.way[0] = (self.way[0] + input.mouse.x as i32).clamp(-5 * FAR, 5 * FAR);
            self.way[1] = (self.way[1] + input.mouse.y as i32).clamp(-5 * FAR, 5 * FAR);
            let samples = self.rate as u64 * self.video().ticks as u64 / CLOCK as u64;
            sound.resize(sound.len() + samples as usize, [0; 2]);
            return;
        }
        if self.started < START {
            self.started = if self.core.board.used_disk() { START } else { self.started + 1 };
        }
        sound.append(&mut self.core.board.mixer.out);
    }

    /// As much work as a third of the picture: whoever wants all of it takes `whole`.
    fn line(&self, y: usize, out: &mut [u32]) {
        const PART: usize = HEIGHT / PARTS;
        let mut part = vec![0; WIDTH * PART];
        self.core.board.shown.draw(y / PART, &mut part);
        out[..WIDTH].copy_from_slice(&part[y % PART * WIDTH..][..WIDTH]);
    }

    fn whole(&self, out: &mut [u32], crew: &dyn Crew) {
        let shown = &self.core.board.shown;
        let mut parts: Vec<_> = out.chunks_mut(WIDTH * HEIGHT / PARTS).take(PARTS).enumerate().map(|(i, part)| move || shown.draw(i, part)).collect();
        crew.work(&mut parts.iter_mut().map(|p| p as Job).collect::<Vec<_>>());
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
        let now = self.core.board.now;
        self.core.board.mixer.set_rate(now, rate);
    }

    fn progress(&self) -> &Progress {
        match self.hard.as_ref().and_then(|image| image.broken.as_ref()) {
            Some(failed) => failed,
            None if self.started < START => &Progress::Starting,
            None => self.anew.as_ref().unwrap_or(&Progress::Running),
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(if self.modem.is_some() { STATE_WITH_MODEM } else { STATE }, self.id);
        let changes = self.changes();
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        self.name_disk(0, &mut out);
        out.extend([self.caps as u8, self.second as u8, self.counters[0], self.counters[1]]);
        [self.slots[0].empty, self.started, self.way[0] as u32, self.way[1] as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend((0..32).map(|i| (0..8).fold(0u8, |b, bit| b | (self.held.has(i * 8 + bit) as u8) << bit)));
        out.extend(self.settings);
        self.name_disk(1, &mut out);
        out.extend(self.slots[1].empty.to_le_bytes());
        if let Some(image) = &self.hard {
            image.save(&mut out);
            out.extend(self.now.to_le_bytes());
            out.push(self.halfway as u8);
        }
        out.extend(self.core.save());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let all = [OLD[0], OLD[1], OLD[2], STATE, STATE_WITH_MODEM];
        let version = all.iter().position(|m| state.starts_with(*m)).unwrap_or(OLD.len());
        let mut r = Reader(state::open(state, all[version], self.id)?);
        let away = if version == 0 {
            vec![Written::new(); self.disks.len()]
        } else {
            let size = r.number()? as usize;
            let changes = r.take(size)?;
            if self.disks.is_empty() && changes.is_empty() { Vec::new() } else { disk::unpack(&self.disks, changes).ok_or(Error::State)? }
        };
        let first = self.find(&mut r)?;
        let (caps, second, counters) = (r.byte()? != 0, r.byte()? != 0, [r.byte()?, r.byte()?]);
        let (empty, started, way) = (r.number()?, r.number()?, [r.number()? as i32, r.number()? as i32]);
        let mut held = Keys::default();
        r.take(32)?.iter().enumerate().for_each(|(i, b)| (0..8).for_each(|bit| held.set((i * 8 + bit) as u8, b >> bit & 1 != 0)));
        let (mut settings, mut slots) = (FIRST, [Slot { disk: first, empty }, Slot::default()]);
        if version >= 2 {
            settings = *r.take(settings.len())?.first_chunk().ok_or(Error::State)?;
            slots[1] = Slot { disk: self.find(&mut r)?, empty: r.number()? };
        }
        // Another machine. Only the disks may be faster or slower now than they were.
        let slower = settings[SPEED] != self.settings[SPEED];
        settings[SPEED] = self.settings[SPEED];
        if settings != self.settings || slots[0].disk.is_some() && slots[0].disk == slots[1].disk {
            return Err(Error::State);
        }
        if slots.iter().any(|s| s.empty > EMPTY) || way.iter().any(|w| w.unsigned_abs() > 5 * FAR as u32) {
            return Err(Error::State);
        }
        let (mut image, mut now, mut halfway) = (None, 0, false);
        if let Some(hard) = &self.hard {
            image = Some(Box::new(hard.restored(&mut r)?));
            (now, halfway) = (r.number()?, r.byte()? != 0);
        }
        // Only now, so that a bad one changes nothing.
        self.core = self.core.restored(r.0, match version { 0 => 0, 1 | 2 => 1, 3 => a500_state::NOW, _ => a500_state::WITH_CABLE }).ok_or(Error::State)?;
        plug(&mut self.core, self.modem);
        if slower {
            self.core.board.disk.fast = settings[SPEED] != 0;
        }
        (self.hard, self.now, self.halfway) = (image, now, halfway);
        (self.slots, self.caps, self.second, self.counters) = (slots, caps, second, counters);
        (self.started, self.way, self.held) = (started, way, held);
        (self.away, self.altered, self.anew, self.marked) = (away, true, None, None);
        (0..2).for_each(|drive| self.put_in(drive));
        Ok(())
    }

    fn mark(&mut self, out: &mut Vec<u8>) -> bool {
        // What was written to a hard disk is on the card already, and would have to be taken back there.
        if self.hard.is_some() {
            return false;
        }
        let now = self.slots.map(|s| s.disk);
        let before = self.marked.take();
        let all = self.written();
        let same = before.filter(|m| m.disks == now && m.written.iter().zip(&all).all(|(a, b)| are_same(a, b)));
        let marked = match same {
            Some(marked) => marked,
            None => {
                let written = all.into_iter().cloned().collect();
                Marked { disks: now, written, changes: self.changes() }
            }
        };
        for slot in &self.slots {
            out.push(slot.disk.map_or(NONE, |d| d as u8));
            out.extend(slot.empty.to_le_bytes());
        }
        out.extend([self.caps as u8, self.second as u8, self.counters[0], self.counters[1]]);
        let altered = self.altered || self.core.board.drives.iter().any(|d| d.wrote);
        [altered as u32, self.fetched, self.started, self.way[0] as u32, self.way[1] as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend((0..32).map(|i| (0..8).fold(0u8, |b, bit| b | (self.held.has(i * 8 + bit) as u8) << bit)));
        let head = out.len();
        out.extend([0; 4]);
        *out = self.core.mark(take(out));
        let size = (out.len() - head - 4) as u32;
        out[head..head + 4].copy_from_slice(&size.to_le_bytes());
        out.extend(&marked.changes);
        self.marked = Some(marked);
        true
    }

    fn memory(&mut self) -> Option<Memory<'_>> {
        let (words, touched) = self.core.memory();
        Some(Memory { words, touched, page: flyback_a500::board::PAGE })
    }

    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
        let mut r = Reader(mark);
        let mut slots = [Slot::default(); 2];
        for slot in &mut slots {
            *slot = Slot { disk: Some(r.byte()? as usize).filter(|d| *d < self.disks.len()), empty: r.number()? };
        }
        let (caps, second, counters) = (r.byte()? != 0, r.byte()? != 0, [r.byte()?, r.byte()?]);
        // What somebody has kept since then is of later.
        let (altered, fetched) = (r.number()? != 0, r.number()?);
        let altered = altered || fetched != self.fetched;
        let (started, way) = (r.number()?, [r.number()? as i32, r.number()? as i32]);
        // What the machine knows of: it hears of a key that went up since then with the next picture.
        let mut held = Keys::default();
        r.take(32)?.iter().enumerate().for_each(|(i, b)| (0..8).for_each(|bit| held.set((i * 8 + bit) as u8, b >> bit & 1 != 0)));
        let size = r.number()? as usize;
        let core = r.take(size)?;
        let away = match self.marked.take().filter(|m| m.changes == r.0) {
            Some(marked) => marked.written,
            None if self.disks.is_empty() => Vec::new(),
            None => disk::unpack(&self.disks, r.0).ok_or(Error::State)?,
        };
        if !self.core.back_to(core) {
            return Err(Error::State);
        }
        self.marked = Some(Marked { disks: slots.map(|s| s.disk), written: away.clone(), changes: r.0.to_vec() });
        (self.slots, self.caps, self.second, self.counters) = (slots, caps, second, counters);
        (self.started, self.way, self.held, self.away, self.altered, self.anew) = (started, way, held, away, altered, None);
        for drive in &mut self.core.board.drives {
            drive.wrote = false;
            drive.moved.clear();
        }
        (0..2).for_each(|drive| self.put_in(drive));
        Ok(())
    }

    fn has_disk(&self) -> bool {
        !self.disks.is_empty()
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let wrote = self.core.board.drives.iter_mut().fold(take(&mut self.altered), |any, d| any | take(&mut d.wrote));
        self.fetched = self.fetched.wrapping_add(wrote as u32);
        (wrote && self.has_disk()).then(|| self.changes())
    }

    fn drives(&self) -> usize {
        1 + self.settings[DRIVES] as usize
    }

    fn disk(&self, drive: usize) -> Option<usize> {
        self.slots.get(drive)?.disk
    }

    fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        if drive >= self.drives() || disk.is_some_and(|d| d >= self.disks.len()) {
            return false;
        }
        if let Some(other) = (0..2).find(|other| *other != drive && disk.is_some() && self.slots[*other].disk == disk) {
            self.take_out(other);
        }
        self.take_out(drive);
        self.slots[drive] = Slot { disk, empty: if disk.is_some() { EMPTY } else { 0 } };
        true
    }

    fn drives_did(&mut self, doings: &mut Doings) {
        let begin = self.core.board.now.saturating_sub(self.video().ticks as u64);
        for (i, drive) in self.core.board.drives.iter_mut().enumerate().filter(|(_, d)| d.connected) {
            let doing = doings.drive(i, &kinds::AMIGA, drive.motor, drive.track() as u16 / 2);
            take(&mut drive.moved).into_iter().for_each(|at| doing.step(at.saturating_sub(begin) as u32));
        }
    }

    fn wants(&mut self) -> Option<Wish> {
        self.hard.as_mut()?.wants()
    }

    fn told(&mut self, answer: &Told) {
        if let Some(image) = &mut self.hard {
            image.told(answer);
        }
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn with_modem(&mut self, f: &mut dyn FnMut(&mut Modem, u64)) {
        let now = self.core.board.now;
        if let Some(cable) = &mut self.core.board.cable {
            f(&mut cable.modem, now);
            self.core.board.cable_changed();
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}
