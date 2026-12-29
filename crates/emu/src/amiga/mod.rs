//! The Amiga 500 of `crates/a500` with disks in its drive.
//!
//! The first pad is in port 2, where games look for it, the mouse in port 1. The second pad takes port 1 as soon as it is used, until
//! the mouse moves.

mod disk;
mod keys;
mod values;

use core::mem::take;

use alloc::{boxed::Box, format, sync::Arc, vec, vec::Vec};

use luneo_beam_a500::floppy::Written;
use luneo_beam_a500::denise::{HEIGHT, PARTS, WIDTH};
use luneo_beam_a500::{Amiga as Core, Config, DISK_SIZE};

use crate::input::Keys;
use crate::state::{self, Reader};
use crate::{Alone, Crew, Error, Game, Input, Inside, Job, Machine, Pad, Progress, Roms, System, Video, sum};

const STATE: &[u8; 4] = b"LBA2";
/// Colour clocks a second.
const CLOCK: u32 = 3_546_895;
const LINE: u32 = 227;
/// The system looks for a disk after some 200 pictures. Whatever doesn't look for one runs after this time.
const START: u32 = 500;
/// Pictures without a disk when it is changed: programs look now and then whether there is one.
const EMPTY: u32 = 50;
/// The counters of the mouse have 8 bits: in one picture it can't go further, the rest comes in the next one.
const FAR: i32 = 100;

type Disk = (Arc<[u8]>, u64);

#[derive(Clone)]
pub struct Amiga {
    core: Core,
    id: u64,
    disks: Arc<[Disk]>,
    inside: usize,
    /// What was written to the disks that aren't in the drive.
    away: Vec<Written>,
    /// Something may have been written that nobody has fetched with `save_changes`.
    altered: bool,
    /// Pictures until the disk is in the drive.
    empty: u32,
    /// Pictures since it was switched on, up to `START`, which is also set when it reads from a disk.
    started: u32,
    held: Keys,
    caps: bool,
    /// The second pad is in port 1.
    second: bool,
    /// The way of the mouse that isn't told yet, and its counters.
    way: [i32; 2],
    counters: [u8; 2],
    pixels: Arc<Vec<u32>>,
}

/// As the switches of a joystick arrive in JOYxDAT.
fn switches(pad: Pad) -> u16 {
    let [up, down, left, right] = [Pad::UP, Pad::DOWN, Pad::LEFT, Pad::RIGHT].map(|b| pad.has(b) as u16);
    (up ^ left) << 8 | left << 9 | (down ^ right) | right << 1
}

impl Amiga {
    pub fn load(game: &Game, roms: &Roms, changes: Option<&[u8]>) -> Result<Self, Error> {
        let disks = game.disks.iter().map(|data| {
            // Some have a few tracks more than the usual 80.
            let whole = data.len().is_multiple_of(DISK_SIZE / 80) && (80..=84).contains(&(data.len() / (DISK_SIZE / 80)));
            if whole { Ok((Arc::from(*data), sum(data))) } else { Err(Error::Game(format!("a disk of {} bytes, not of {DISK_SIZE}", data.len()))) }
        });
        let disks = disks.collect::<Result<Arc<[Disk]>, _>>()?;
        // The caller has checked that it is there.
        let mut core = Core::new(Config::default(), roms.get(&System::Amiga.roms()[0]).unwrap_or_default());
        let first = disks.get(game.first).ok_or(Error::Game("no disk".into()))?;
        let mut away = match changes {
            Some(changes) => disk::unpack(&disks, changes).ok_or(Error::Changes)?,
            None => vec![Written::new(); disks.len()],
        };
        let drive = &mut core.board.drives[0];
        drive.insert(None);
        drive.holds(Some(first.0.clone()), take(&mut away[game.first]));
        Ok(Self {
            core,
            id: sum(game.data()),
            inside: game.first,
            disks,
            away,
            altered: false,
            empty: 0,
            started: 0,
            held: Keys::default(),
            caps: false,
            second: false,
            way: [0; 2],
            counters: [0; 2],
            pixels: Arc::new(vec![0; WIDTH * HEIGHT]),
        })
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
    fn put_in(&mut self) {
        let drive = &mut self.core.board.drives[0];
        if self.empty == 0 {
            drive.holds(Some(self.disks[self.inside].0.clone()), take(&mut self.away[self.inside]));
        } else {
            drive.holds(None, Written::new());
        }
    }

    /// Of all disks.
    fn changes(&mut self) -> Vec<u8> {
        let mut all: Vec<&Written> = self.away.iter().collect();
        if self.empty == 0 {
            all[self.inside] = self.core.board.drives[0].written();
        }
        disk::pack(&self.disks, &all)
    }
}

/// See [`crate::Emulator::changes_in`].
pub fn changes_in(state: &[u8]) -> Option<&[u8]> {
    let mut r = Reader(state::peek(state, STATE)?);
    let size = r.number().ok()? as usize;
    r.take(size).ok()
}

impl Machine for Amiga {
    fn video(&self) -> Video {
        Video { width: WIDTH, height: HEIGHT, clock: CLOCK, ticks: LINE * (312 + self.core.board.shown.long as u32) }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        self.take_input(input);
        if self.empty > 0 {
            self.empty -= 1;
            if self.empty == 0 {
                self.put_in();
            }
        }
        self.core.run_picture();
        if self.started < START {
            self.started = if self.core.board.used_disk() { START } else { self.started + 1 };
        }
        sound.append(&mut self.core.board.mixer.out);
        // A copy of the machine may still show the picture before.
        if Arc::get_mut(&mut self.pixels).is_none() {
            self.pixels = Arc::new(vec![0; WIDTH * HEIGHT]);
        }
        if let Some(pixels) = Arc::get_mut(&mut self.pixels) {
            let shown = &self.core.board.shown;
            let mut parts: Vec<_> = pixels.chunks_mut(WIDTH * HEIGHT / PARTS).enumerate().map(|(i, part)| move || shown.draw(i, part)).collect();
            crew.work(&mut parts.iter_mut().map(|p| p as Job).collect::<Vec<_>>());
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        out[..WIDTH].copy_from_slice(&self.pixels[y * WIDTH..][..WIDTH]);
    }

    fn set_sound_rate(&mut self, rate: u32) {
        let now = self.core.board.now;
        self.core.board.mixer.set_rate(now, rate);
    }

    fn progress(&self) -> &Progress {
        if self.started < START { &Progress::Starting } else { &Progress::Running }
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = state::begin(STATE, self.id);
        let changes = self.changes();
        out.extend((changes.len() as u32).to_le_bytes());
        out.extend(changes);
        out.push(self.inside as u8);
        out.extend(self.disks[self.inside].1.to_le_bytes());
        out.extend([self.caps as u8, self.second as u8, self.counters[0], self.counters[1]]);
        [self.empty, self.started, self.way[0] as u32, self.way[1] as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend((0..32).map(|i| (0..8).fold(0u8, |b, bit| b | (self.held.has(i * 8 + bit) as u8) << bit)));
        out.extend(self.core.save());
        state::finish(out)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, self.id)?);
        let size = r.number()? as usize;
        let away = disk::unpack(&self.disks, r.take(size)?).ok_or(Error::State)?;
        let inside = r.byte()? as usize;
        let disk = r.take(8)?;
        // By its sum: there may be more disks now, or in another order.
        let is = |i: &usize| self.disks.get(*i).is_some_and(|d| d.1.to_le_bytes() == *disk);
        let inside = Some(inside).filter(is).or_else(|| (0..self.disks.len()).find(is)).ok_or(Error::State)?;
        let (caps, second, counters) = (r.byte()? != 0, r.byte()? != 0, [r.byte()?, r.byte()?]);
        let (empty, started, way) = (r.number()?, r.number()?, [r.number()? as i32, r.number()? as i32]);
        let mut held = Keys::default();
        r.take(32)?.iter().enumerate().for_each(|(i, b)| (0..8).for_each(|bit| held.set((i * 8 + bit) as u8, b >> bit & 1 != 0)));
        if empty > EMPTY || way.iter().any(|w| w.unsigned_abs() > 5 * FAR as u32) {
            return Err(Error::State);
        }
        // Only now, so that a bad one changes nothing.
        self.core = self.core.restored(r.0).ok_or(Error::State)?;
        (self.inside, self.caps, self.second, self.counters) = (inside, caps, second, counters);
        (self.empty, self.started, self.way, self.held) = (empty, started, way, held);
        (self.away, self.altered) = (away, true);
        self.put_in();
        Ok(())
    }

    fn has_disk(&self) -> bool {
        true
    }

    fn save_changes(&mut self) -> Option<Vec<u8>> {
        let wrote = take(&mut self.core.board.drives[0].wrote);
        (take(&mut self.altered) || wrote).then(|| self.changes())
    }

    fn drives(&self) -> usize {
        1
    }

    fn disk(&self, drive: usize) -> Option<usize> {
        (drive == 0).then_some(self.inside)
    }

    fn insert(&mut self, drive: usize, disk: Option<usize>) -> bool {
        let Some(disk) = disk.filter(|d| drive == 0 && *d < self.disks.len()) else { return false };
        let drive = &mut self.core.board.drives[0];
        if self.empty == 0 {
            self.away[self.inside] = drive.written().clone();
        }
        drive.insert(None);
        (self.inside, self.empty) = (disk, EMPTY);
        true
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}
