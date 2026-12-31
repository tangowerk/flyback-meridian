//! The Macintosh of `crates/quadra` with the image of a hard disk (`hard`), and with the CDs whose images lie beside it. It is started from
//! either: a CD can be the only one there is.
//!
//! It doesn't stand still while the card is asked for something, as its drives take their time anyway.

mod keys;
mod values;

use core::mem::take;

use alloc::{format, string::{String, ToString}, vec::Vec, boxed::Box};

use luneo_beam_proto::Mode;
use luneo_beam_quadra::{Asked, DRIVES, HEIGHT, Quadra, RATE, TICKS, WIDTH};

use crate::answer::MOST_STATE;
use crate::hard::{self, Image, SECTOR};
use crate::input::Keys;
use crate::state::{self, Reader};
use crate::{Error, Game, Input, Inside, Machine, Progress, Roms, System, Told, Video, Wish, Zone, has_ending, sum};

const STATE: &[u8; 4] = b"LBM1";
const MODE: &str = "480i60";
const SCREEN: usize = 720;
const SECOND: u64 = 1_000_000_000;
/// Pictures until it runs, whatever it does.
const START: u32 = 300;
/// So many pictures it goes on while a drive waits for the card. Its system gives up at some time.
const PATIENT: u32 = 60;
/// More than that in one picture is no way of a mouse.
const FAR: i32 = 1000;
/// Pictures until what the system keeps in the chip with the clock goes to the card: it writes byte by byte.
const QUIET: u32 = 120;
/// Seconds from 1904, where the time of a Macintosh begins, to 1970; and to 1996, for a computer without a clock.
const FROM_1904: u64 = 2_082_844_800;
const SOME_TIME: u64 = 820_454_400;

const MEMORY: usize = 0;
const SPEED: usize = 1;
const START_FROM: usize = 2;
const PICTURE: usize = 3;
const MEMORIES: [u8; 3] = [16, 32, 64];
/// Instructions in a tick, of which there are 783360 in a second.
const SPEEDS: [u32; 4] = [10, 20, 40, 80];

/// Drives by their numbers on the SCSI bus. The ROM looks for a system on the hard disk first, then from 6 downwards.
const DISK: usize = 0;
const FIRST_CD: usize = 3;
const CDS: usize = 4;
/// What an image has to be called, if it is no hard disk.
const OF_CDS: [&str; 3] = ["ISO", "TOAST", "CDR"];
const OF_DISKS: [&str; 2] = ["IMG", "HDA"];
/// Pieces of 64 KB that are kept of each.
const PIECES: usize = 32;

/// Samples that wait: more than that and the machine is ahead of the sound.
const LATE: usize = 2000;

#[derive(Clone)]
struct Cd {
    image: Image,
    size: u64,
    /// In its drive, and not only beside it.
    inside: bool,
}

impl Cd {
    fn new(file: &str, size: u64) -> Self {
        let mut image = Image::of_cd(file, size);
        image.room = PIECES;
        Self { image, size, inside: false }
    }

    fn sectors(&self) -> u64 {
        self.size / SECTOR as u64
    }
}

/// Who has asked the card for something.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asker {
    Names,
    Time,
    Kept,
    Keeps,
    Disk,
    Cd(usize),
}

#[derive(Clone)]
pub struct Mac {
    core: Quadra,
    file: String,
    /// In MB.
    memory: u8,
    /// Instructions in a tick.
    speed: u32,
    from_cd: bool,
    is_soft: bool,
    /// `None`: it was started from a CD, and has no hard disk.
    disk: Option<Image>,
    cds: Vec<Cd>,
    asks: Option<Asker>,
    /// What the card has said: the files beside it, the time, what the chip with the clock keeps.
    knows: [bool; 3],
    time: u64,
    kept: [u8; 256],
    /// The same as it is now, for so many pictures.
    keeps: ([u8; 256], u32),
    on: bool,
    started: u32,
    held: Keys,
    is_caps: bool,
    way: [i32; 2],
    /// So many pictures in a row a drive hasn't been answered.
    waited: u32,
    /// It has to run until this tick for the picture that isn't complete.
    end: Option<u64>,
    /// Of a tick, in ns times ticks.
    rest: u64,
    rate: u32,
    /// Of the pictures so far, in ns within a second: says how many samples each has, the same after a state.
    clock: u64,
    /// Where the next sample is behind the first that waits, in parts of the rate.
    at: u32,
    failed: Option<Progress>,
    /// The hard disk beside a CD that it is started from.
    beside: Option<String>,
    anew: Option<Progress>,
}

/// Why this can't be the hard disk of a Macintosh, before anybody offers to erase it.
fn usable(first: &[u8]) -> Option<&'static str> {
    match () {
        _ if first.starts_with(b"ER") => None,
        _ if first.get(1024..1026) == Some(b"BD") => Some("is a single volume, not the image of a whole hard disk"),
        _ if first.get(510..512) == Some(&[0x55, 0xAA]) => Some("is the hard disk of a PC"),
        _ => None,
    }
}

fn is_cd(name: &str) -> bool {
    OF_CDS.iter().any(|e| has_ending(name, e))
}

fn period() -> u64 {
    Mode::from_name(MODE).map_or(SECOND / 60, Mode::period_ns)
}

/// Whether the ROM can start from a CD: it has the driver for it on it, which the CD of a game doesn't need.
fn has_driver(first: &[u8]) -> bool {
    first.starts_with(b"ER") && first.get(16..18).is_some_and(|n| n != [0, 0])
}

/// The first four bytes of a ROM are the sum of all others.
fn is_whole(rom: &[u8]) -> bool {
    let words = rom.as_chunks::<2>().0;
    let sum = words[2..].iter().fold(0u32, |sum, w| sum.wrapping_add(u16::from_be_bytes(*w) as u32));
    rom[..4] == sum.to_be_bytes()
}

impl Mac {
    pub fn load(game: &Game, roms: &Roms) -> Result<Self, Error> {
        let option = |i| game.option(System::Mac, i);
        let memory = MEMORIES[option(MEMORY)];
        let rom = System::Mac.roms().first().and_then(|r| roms.get(r)).unwrap_or(&[]);
        if rom.len() < 8 || !is_whole(rom) {
            return Err(Error::Game("the ROM is damaged".into()));
        }
        let core = Quadra::new(rom, (memory as usize) << 20, SPEEDS[option(SPEED)]).ok_or(Error::Game("the ROM is of another machine".into()))?;
        let file = game.name.rsplit('/').next().unwrap_or(game.name).to_string();
        let disk = (!is_cd(&file)).then(|| {
            let mut image = if game.data().is_empty() { Image::new(&file, usable) } else { Image::whole(&file, usable, game.data()) };
            image.room = PIECES;
            image
        });
        let kept = core.cpu.bus.clock.kept;
        Ok(Self {
            core, file, memory, speed: SPEEDS[option(SPEED)], from_cd: option(START_FROM) == 1, is_soft: option(PICTURE) == 1, disk, cds: Vec::new(), asks: None, knows: [false; 3], time: 0, kept, keeps: (kept, 0), on: false, started: 0,
            held: Keys::default(), is_caps: false, way: [0; 2], waited: 0, end: None, rest: 0, rate: 0, clock: 0, at: 0, failed: None, beside: None, anew: None,
        })
    }

    /// CDs beside it, the one it was started with first.
    fn set_cds(&mut self, names: &[(String, u64)]) {
        let mut found: Vec<_> = names.iter().filter(|(name, size)| is_cd(name) && *size >= 1 << 16).collect();
        found.sort_by_key(|(name, _)| *name != self.file);
        self.beside = names.iter().map(|(name, _)| name).find(|name| OF_DISKS.iter().any(|e| has_ending(name, e))).cloned();
        if self.disk.is_none() && found.first().is_none_or(|(name, _)| *name != self.file) {
            self.failed = Some(Progress::Failed(format!("{} is gone", self.file)));
        }
        if self.on {
            // It goes on from a state: what isn't there any more is taken out of its drive.
            for (i, cd) in self.cds.iter_mut().enumerate() {
                if !found.iter().any(|(name, size)| name == cd.image.file() && *size == cd.size) {
                    *cd = Cd::new("", 0);
                    self.core.insert(FIRST_CD + i, 0);
                }
            }
            // And what is new goes into the empty ones.
            for (name, size) in found {
                if self.cds.iter().any(|cd| cd.image.file() == name && cd.size == *size) {
                    continue;
                }
                let cd = Cd::new(name, *size);
                if self.cds.len() < CDS {
                    self.cds.push(cd);
                } else if let Some(empty) = self.cds.iter_mut().find(|cd| cd.size == 0) {
                    *empty = cd;
                }
            }
        } else {
            self.cds = found.into_iter().take(CDS).map(|(name, size)| Cd::new(name, *size)).collect();
        }
    }

    fn switch_on(&mut self) {
        let first = self.disk.as_ref().and_then(Image::first);
        // Also from a CD if there is nothing on the disk yet: that is how a system gets there.
        let from_cd = self.from_cd || first.is_none_or(|f| !f.starts_with(b"ER"));
        if let Some(disk) = &self.disk {
            self.core.attach(DISK, false, disk.size.filter(|_| disk.broken.is_none()).unwrap_or(0) / SECTOR as u64);
        }
        // All drives are there, as the system looks for them only now: a CD may come later.
        for i in 0..CDS {
            let first = self.cds.get_mut(i).filter(|_| i == 0 && from_cd);
            let sectors = first.map_or(0, |cd| {
                cd.inside = true;
                cd.sectors()
            });
            self.core.attach(FIRST_CD + i, true, sectors);
        }
        let clock = &mut self.core.cpu.bus.clock;
        (clock.kept, self.keeps) = (self.kept, (self.kept, 0));
        self.core.reset();
        self.set_time();
        (self.on, self.started, self.end, self.held, self.is_caps) = (true, 0, None, Keys::default(), false);
    }

    fn set_time(&mut self) {
        let now = if self.time == 0 { SOME_TIME } else { self.time };
        self.core.cpu.bus.clock.seconds = (now + FROM_1904) as u32;
    }

    /// Whether what the chip keeps has to go to the card now: it has changed, and stays so.
    fn has_news(&mut self) -> bool {
        let now = &self.core.cpu.bus.clock.kept;
        if self.keeps.0 != *now {
            self.keeps = (*now, 0);
        }
        self.keeps.1 = QUIET.min(self.keeps.1 + 1);
        self.on && self.keeps.1 == QUIET && self.keeps.0 != self.kept
    }

    /// What the chip has played since the last picture, at the rate that is wanted: in between it goes in a straight line.
    fn sound(&mut self, out: &mut [[i16; 2]]) {
        let queue = &mut self.core.cpu.bus.sound.out;
        if self.rate == 0 {
            return queue.clear();
        }
        let mut from = 0;
        for o in out.iter_mut() {
            let of = |i: usize| queue.get(i).copied().unwrap_or([0; 2]);
            let (a, b) = (of(from), of(from + 1));
            *o = core::array::from_fn(|i| (a[i] as i32 + (b[i] as i32 - a[i] as i32) * self.at as i32 / self.rate as i32) as i16);
            self.at += RATE as u32;
            while self.at >= self.rate {
                self.at -= self.rate;
                from += 1;
            }
        }
        // Whoever has fallen behind goes on with the newest.
        let left = queue.len().saturating_sub(from);
        queue.drain(..if left > LATE { queue.len() } else { from.min(queue.len()) });
    }

    /// The Finder is there: only then does a system take a CD from which it hasn't started.
    fn is_up(&self) -> bool {
        self.core.cpu.mem[0x910..].starts_with(b"\x06Finder")
    }

    fn take_input(&mut self, input: &Input) {
        // What is let go comes first.
        for down in [false, true] {
            for usage in 4..=0xE7 {
                if input.keys.has(usage) != down || self.held.has(usage) == down {
                    continue;
                }
                self.held.set(usage, down);
                let Some(key) = keys::of(usage) else { continue };
                if key == keys::CAPS_LOCK {
                    // On a Macintosh it stays down until it is pressed again.
                    if down {
                        self.is_caps = !self.is_caps;
                        self.core.cpu.bus.adb.key(key, self.is_caps);
                    }
                } else if !keys::others(usage).any(|o| self.held.has(o)) {
                    self.core.cpu.bus.adb.key(key, down);
                }
            }
        }
        let [x, y] = take(&mut self.way);
        self.core.cpu.bus.adb.mouse(x, y, input.mouse.left);
    }

    /// Answers a drive, if what it wants is here.
    fn serve(&mut self) -> bool {
        let Some((number, asked)) = self.core.asked() else { return true };
        let image = match number as usize {
            DISK => self.disk.as_mut(),
            n => n.checked_sub(FIRST_CD).and_then(|i| self.cds.get_mut(i)).map(|cd| &mut cd.image),
        };
        let asked = match asked {
            Asked::Read { from, len } => hard::Asked::Read { from: from * SECTOR as u64, len: *len },
            Asked::Write { from, data } => hard::Asked::Write { from: from * SECTOR as u64, data },
        };
        let Some(answer) = image.map_or(Some(Err(())), |image| image.serve(asked)) else { return false };
        self.core.answer(answer.ok());
        true
    }

    /// One picture. False: it stands still for the card.
    fn run(&mut self, input: &Input) -> bool {
        if let Some(disk) = &mut self.disk {
            if !disk.is_settled() {
                return false;
            }
            if disk.is_lost() {
                self.on = false;
                self.anew = Some(Progress::Failed("The hard disk has changed too much since then: started from the beginning".into()));
            }
        }
        if !self.on {
            if self.failed.is_some() || self.knows != [true; 3] || !self.disk.as_ref().is_none_or(Image::is_ready) {
                return false;
            }
            if self.disk.is_none() && let Some(cd) = self.cds.first_mut() {
                // Its ROM would only show a question mark, for ever.
                let Some(first) = cd.image.serve(hard::Asked::Read { from: 0, len: SECTOR }) else { return false };
                if first.is_ok_and(|first| !has_driver(&first)) {
                    self.failed = Some(Progress::Failed(match &self.beside {
                        Some(disk) => format!("There is no system on {}. Start {disk}: the CD is on its desktop then", self.file),
                        None => format!("There is no system on {}. Put the image of a hard disk with one beside it, and start that", self.file),
                    }));
                    return false;
                }
            }
            self.switch_on();
        }
        let end = match self.end {
            Some(end) => end,
            None => {
                self.take_input(input);
                if self.is_up() {
                    for (i, cd) in self.cds.iter_mut().enumerate().filter(|(_, cd)| !cd.inside && cd.size > 0 && cd.image.broken.is_none()) {
                        cd.inside = true;
                        self.core.insert(FIRST_CD + i, cd.sectors());
                    }
                }
                let all = TICKS * period() + self.rest;
                self.rest = all % SECOND;
                self.core.now() + all / SECOND
            }
        };
        self.end = Some(end);
        let mut patient = false;
        while !self.core.run_to(end, patient) {
            if self.serve() {
                (self.waited, self.started) = (0, START);
            } else if self.waited >= PATIENT {
                return false;
            } else {
                self.waited += 1;
                patient = true;
            }
        }
        self.end = None;
        true
    }

    fn resize(&mut self, memory: u8) {
        let rom = self.core.rom().to_vec();
        let zone = self.core.cpu.give_zone();
        // The old one goes first.
        for memory in [8, memory] {
            if let Some(core) = Quadra::new(&rom, (memory as usize) << 20, self.speed) {
                self.core = core;
            }
        }
        self.memory = memory;
        if let Some(zone) = zone {
            self.core.translate_into(zone);
        }
    }

    fn line_of(&self, y: usize) -> [u32; WIDTH] {
        let mut line = [0; WIDTH];
        self.core.line(y, &mut line);
        line
    }
}

/// A line and its neighbours, a half and two quarters: what is only one line high flickers less on a TV set.
fn soften(above: &[u32; WIDTH], line: &[u32; WIDTH], below: &[u32; WIDTH], out: &mut [u32]) {
    let half = |a: u32, b: u32| (a & b) + ((a ^ b) >> 1 & 0x7F_7F7F);
    out.iter_mut().zip(line).zip(above.iter().zip(below)).for_each(|((o, l), (a, b))| *o = half(*l, half(*a, *b)));
}

impl Machine for Mac {
    fn video(&self) -> Video {
        Video { width: SCREEN, height: HEIGHT, clock: SECOND as u32, ticks: period() as u32 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.way = [self.way[0] + input.mouse.x as i32, self.way[1] + input.mouse.y as i32].map(|w| w.clamp(-FAR, FAR));
        let samples = |time: u64| time * self.rate as u64 / SECOND;
        let (now, before) = (self.clock + period(), sound.len());
        sound.resize(before + (samples(now) - samples(self.clock)) as usize, [0; 2]);
        self.clock = now % SECOND;
        if self.run(input) {
            self.started = START.min(self.started + 1);
            self.sound(&mut sound[before..]);
        }
        if self.core.cpu.is_halted() && self.failed.is_none() {
            self.failed = Some(Progress::Failed("The processor has stopped: a program has destroyed what it needs. Reset it".into()));
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        out[..SCREEN].fill(0);
        let out = &mut out[(SCREEN - WIDTH) / 2..][..WIDTH];
        let line = self.line_of(y);
        if self.is_soft {
            soften(&self.line_of(y.saturating_sub(1)), &line, &self.line_of((y + 1).min(HEIGHT - 1)), out);
        } else {
            out.copy_from_slice(&line);
        }
    }

    fn whole(&self, out: &mut [u32], _: &dyn crate::Crew) {
        if !self.is_soft {
            return out.as_chunks_mut::<SCREEN>().0.iter_mut().enumerate().for_each(|(y, line)| self.line(y, line));
        }
        let (mut above, mut line) = (self.line_of(0), self.line_of(0));
        for (y, out) in out.as_chunks_mut::<SCREEN>().0.iter_mut().enumerate() {
            let below = self.line_of((y + 1).min(HEIGHT - 1));
            out.fill(0);
            soften(&above, &line, &below, &mut out[(SCREEN - WIDTH) / 2..][..WIDTH]);
            (above, line) = (line, below);
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        (self.rate, self.at) = (rate, 0);
    }

    fn progress(&self) -> &Progress {
        if let Some(failed) = self.failed.as_ref().or(self.disk.as_ref().and_then(|d| d.broken.as_ref())) {
            return failed;
        }
        if self.started < START { &Progress::Starting } else { self.anew.as_ref().unwrap_or(&Progress::Running) }
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.add_state(&mut out);
        if out.is_empty() { out } else { state::finish(out) }
    }

    /// Nothing, if the memory of a large one is so full that nobody would take it.
    fn add_state(&mut self, out: &mut Vec<u8>) {
        let before = out.len();
        out.extend(state::begin(STATE, sum(self.file.to_ascii_lowercase().as_bytes())));
        out.extend([self.memory, self.on as u8, self.is_caps as u8, self.disk.is_some() as u8]);
        [self.started, self.way[0] as u32, self.way[1] as u32, self.at].iter().for_each(|n| out.extend(n.to_le_bytes()));
        [self.rest, self.clock].iter().for_each(|n| out.extend(n.to_le_bytes()));
        self.held.words().iter().for_each(|w| out.extend(w.to_le_bytes()));
        if let Some(disk) = &self.disk {
            disk.save(out);
        }
        out.push(self.cds.len() as u8);
        for cd in &self.cds {
            out.extend([cd.inside as u8, cd.image.file().len().min(255) as u8]);
            out.extend(cd.size.to_le_bytes());
            out.extend(&cd.image.file().as_bytes()[..cd.image.file().len().min(255)]);
        }
        let waits = &self.core.cpu.bus.sound.out;
        out.extend((waits.len() as u32).to_le_bytes());
        waits.iter().flatten().for_each(|v| out.extend(v.to_le_bytes()));
        if self.on && !self.core.save(out, before + MOST_STATE) {
            out.truncate(before);
        }
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let mut r = Reader(state::open(state, STATE, sum(self.file.to_ascii_lowercase().as_bytes()))?);
        let long = |r: &mut Reader| Ok::<_, Error>(r.number()? as u64 | (r.number()? as u64) << 32);
        let (memory, on, is_caps, has_disk) = (r.byte()?, r.byte()? != 0, r.byte()? != 0, r.byte()? != 0);
        let (started, way, at) = (r.number()?, [r.number()? as i32, r.number()? as i32], r.number()?);
        let (rest, clock) = (long(&mut r)?, long(&mut r)?);
        let mut held = [0; 8];
        for word in &mut held {
            *word = r.number()?;
        }
        if !MEMORIES.contains(&memory) || has_disk != self.disk.is_some() || started > START || way.iter().any(|w| w.abs() > FAR) || rest >= SECOND || clock >= SECOND {
            return Err(Error::State);
        }
        // Another amount of memory only as long as nothing runs: there isn't room for two.
        if memory != self.memory && self.on {
            return Err(Error::Game(format!("this state is of a Macintosh with {memory} MB")));
        }
        let disk = match &self.disk {
            Some(disk) => Some(disk.restored(&mut r)?),
            None => None,
        };
        let mut drives = [None; DRIVES];
        if let Some(disk) = &disk {
            let sectors = disk.wanted_size() / SECTOR as u64;
            drives[DISK] = Some((false, sectors));
        }
        drives[FIRST_CD..][..CDS].fill(Some((true, 0)));
        let mut cds = Vec::new();
        for i in 0..r.byte()? as usize {
            let (inside, len) = (r.byte()? != 0, r.byte()? as usize);
            let size = long(&mut r)?;
            let name = core::str::from_utf8(r.take(len)?).map_err(|_| Error::State)?;
            if i >= CDS || size > 1 << 40 {
                return Err(Error::State);
            }
            let known = self.cds.iter().find(|cd| cd.image.file() == name && cd.size == size);
            let mut cd = known.cloned().unwrap_or_else(|| Cd::new(name, size));
            cd.image.ask_again();
            cd.inside = inside;
            drives[FIRST_CD + i] = Some((true, if inside { cd.sectors() } else { 0 }));
            cds.push(cd);
        }
        let mut waits = Vec::new();
        for _ in 0..r.number()? {
            let v = r.number()?;
            waits.push([v as i16, (v >> 16) as i16]);
        }
        if on {
            let before = self.memory;
            if memory != before {
                self.resize(memory);
            }
            if !self.core.restore(r.0, &drives) {
                if memory != before {
                    self.resize(before);
                }
                return Err(Error::State);
            }
            self.core.cpu.bus.sound.out = waits;
        } else if !r.0.is_empty() {
            return Err(Error::State);
        }
        (self.disk, self.cds, self.on, self.started, self.way, self.at, self.rest, self.clock) = (disk, cds, on, started, way, at, rest, clock);
        (self.held, self.is_caps, self.end, self.waited, self.failed, self.anew) = (Keys::of_words(held), is_caps, None, 0, None, None);
        // What lies beside it now, and how late it is. What the chip keeps is as in the state, and goes to the card as if it had been changed.
        (self.asks, self.knows) = (None, [false, false, self.knows[2]]);
        Ok(())
    }

    /// Some MB: that isn't made beside a picture. And what was written to its disk is on the card already.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn translate_into(&mut self, zone: Zone) {
        self.core.translate_into(zone);
    }

    fn screen(&self) -> Option<&'static str> {
        Some(MODE)
    }

    fn wants(&mut self) -> Option<Wish> {
        let has_news = self.has_news();
        if self.asks.is_some() {
            return None;
        }
        let (asker, wish) = match self.knows {
            [false, ..] => (Asker::Names, Wish::Names),
            [_, false, _] => (Asker::Time, Wish::Time),
            [.., false] => (Asker::Kept, Wish::Notes),
            _ if let Some(wish) = self.disk.as_mut().and_then(Image::wants) => (Asker::Disk, wish),
            _ if let Some((i, wish)) = self.cds.iter_mut().enumerate().find_map(|(i, cd)| Some((i, cd.image.wants()?))) => (Asker::Cd(i), wish),
            _ if has_news => {
                self.kept = self.keeps.0;
                (Asker::Keeps, Wish::Note(self.kept.iter().map(|b| format!("{b:02x}")).collect()))
            }
            _ => return None,
        };
        self.asks = Some(asker);
        Some(wish)
    }

    fn told(&mut self, answer: &Told) {
        match (self.asks.take(), answer) {
            (Some(Asker::Disk), _) => self.disk.iter_mut().for_each(|disk| disk.told(answer)),
            (Some(Asker::Cd(i)), _) => self.cds.get_mut(i).into_iter().for_each(|cd| cd.image.told(answer)),
            (Some(Asker::Names), _) => {
                self.set_cds(if let Told::Names(names) = answer { names } else { &[] });
                self.knows[0] = true;
            }
            (Some(Asker::Time), _) => {
                self.time = if let Told::Time { now, zone } = answer { now.saturating_add_signed(*zone as i64) } else { 0 };
                self.knows[1] = true;
                if self.on && self.time != 0 {
                    self.set_time();
                }
            }
            (Some(Asker::Kept), _) => {
                // Nobody has to believe it: a system sees by a mark in it whether it is good.
                if let Told::Notes(text) = answer
                    && text.len() == 2 * self.kept.len()
                    && let Ok(kept) = (0..text.len() / 2).map(|i| u8::from_str_radix(text.get(2 * i..2 * i + 2).unwrap_or(""), 16)).collect::<Result<Vec<u8>, _>>()
                {
                    self.kept.copy_from_slice(&kept);
                }
                self.knows[2] = true;
            }
            _ => {}
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}
