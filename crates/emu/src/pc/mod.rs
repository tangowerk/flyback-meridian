//! The PC of `crates/pc` with the image of a hard disk (`hard.rs`). It stands still until the card has given what it needs, in the middle of a
//! picture if it must be: the one before stays, and there is no sound.
//!
//! What it shows is of many sizes, and a TV set has two kinds of picture. Games with up to 240 lines get a signal that has just these, one
//! under the other; text and all that is finer gets twice as many, interlaced. A machine that changes its mode quickly, as some do when they
//! start, is shown in the signal that is there until it has made up its mind.

mod values;

use core::mem::take;

use alloc::{boxed::Box, vec::Vec};

use flyback_pc::{Asked, Config, Pc as Core, SECTOR, Serial, Speed, Voice};
use flyback_proto::Mode;

use crate::hard::{self, Image};
use crate::input::Keys;
use crate::state::{self, Reader};
use crate::{Alone, Crew, Error, Game, Input, Inside, Machine, Modem, Progress, System, Told, Video, Wish, Zone};

const STATE: &[u8; 4] = b"LBP3";
/// The same with a serial port before the machine.
const STATE_WITH_PORT: &[u8; 4] = b"LBP4";
/// The same of a machine that has shown a large picture; the port may be missing.
const STATE_HIGH: &[u8; 4] = b"LBP5";
/// The same without the size of its memory, which was always `MEMORY`.
const OLD_STATE: &[u8; 4] = b"LBP2";
/// Pictures until it runs, whatever it does.
const START: u32 = 300;
/// So many pictures the machine goes on while its disk doesn't answer.
const PATIENT: u32 = 60;
/// So many pictures of another kind, and the signal changes.
const SURE: u32 = 12;
/// Ctrl, Alt and Del, one of each two, and the pictures the machine has to start again then.
const CHORD: [[u8; 2]; 3] = [[0xE0, 0xE4], [0xE2, 0xE6], [0x4C, 0x63]];
const PATIENCE: u32 = 60;
/// More than that in one picture is no way of a mouse.
const FAR: i32 = 1000;
/// Pictures of a VGA in 1000 seconds.
const REAL: u64 = 70_086;
const SECOND: u64 = 1_000_000_000;

const SPEED: usize = 0;
const REFRESH: usize = 1;
/// Behind these. A state goes on with any.
const MODEM: usize = 2;
/// The value of each of the first of `System::Pc.options()`.
type Settings = [u8; 2];
const SPEEDS: [Speed; 4] = [Speed(2), Speed(7), Speed(20), Speed::FULL];

struct Screen {
    mode: &'static str,
    width: usize,
    height: usize,
}

const SMALL: usize = 0;
const WIDE: usize = 1;
const FINE: usize = 2;
static SCREENS: [Screen; 3] =
    [Screen { mode: "240p60-320", width: 320, height: 240 }, Screen { mode: "240p60", width: 720, height: 240 }, Screen { mode: "480i60", width: 720, height: 480 }];

impl Screen {
    /// In ns.
    fn period(&self) -> u64 {
        Mode::from_name(self.mode).map_or(SECOND / 60, Mode::period_ns)
    }

    /// How large a picture is on it: twice as large or half as large, if that fits better. Never larger than the room, also in the few pictures
    /// before the signal follows.
    fn fit(size: usize, room: usize) -> usize {
        let size = if size > room { size / 2 } else if 2 * size <= room { 2 * size } else { size };
        size.min(room)
    }
}

#[derive(Clone)]
pub struct Pc {
    core: Core,
    /// MB that there is room for, and that it has.
    most: u8,
    memory: u8,
    settings: Settings,
    /// Bits a second of its line, 0: as fast as the port.
    modem: Option<u32>,
    image: Image,
    /// It has its disk and is switched on.
    on: bool,
    started: u32,
    held: Keys,
    /// Ctrl+Alt+Del is held: one that is so from the start on was meant for the machine before.
    chord: bool,
    /// Since it was pressed: complete pictures, and how often the machine had started again by then.
    waits: Option<(u32, u32)>,
    stuck: bool,
    /// The way of the mouse that isn't told yet.
    way: [i32; 2],
    screen: usize,
    /// Another one is wanted, for so many pictures.
    other: (usize, u32),
    /// The picture that runs isn't complete, and ends there. What is too short by less than an instruction, in ns.
    halfway: bool,
    /// So many pictures in a row the disk hasn't answered.
    waited: u32,
    end: u64,
    rest: u64,
    anew: Option<Progress>,
    rate: u32,
    /// Of the pictures so far, in ns within a second: says how many samples each has, the same after a state.
    time: u64,
}

/// In MB, in a room of 32 MB for everything: 16 would leave nothing for a state.
pub(crate) const MEMORY: u8 = 8;
/// The same in the large room of an app from a file, on a Pi with 2 GB or more.
pub(crate) const MEMORY_OF_APP: u8 = 16;
/// Pieces of 64 KB of its disk: with more of them a state wouldn't find room.
const PIECES: usize = 16;

fn config(settings: &Settings, modem: Option<u32>, memory: u8, sectors: u64) -> Config {
    let speed = SPEEDS[settings[SPEED] as usize & 3];
    Config { speed, memory_mb: memory as u32, modem: modem.is_some(), sectors: sectors.min(u32::MAX as u64) as u32, ..Config::default() }
}

impl Pc {
    /// `most`: MB of memory, at most. One from a state has what it had then.
    pub fn load(game: &Game, most: u8) -> Result<Self, Error> {
        let settings: Settings = core::array::from_fn(|i| game.option(System::Pc, i) as u8);
        let modem = crate::modem_speed(game.option(System::Pc, MODEM));
        let usable = |_: &[u8]| None;
        let mut image = if game.data().is_empty() { Image::new(game.name, usable) } else { Image::whole(game.name, usable, game.data()) };
        image.room = PIECES;
        Ok(Self {
            core: Core::new(&config(&settings, modem, most, 0)),
            most,
            memory: most,
            settings,
            modem,
            image,
            on: false,
            started: 0,
            held: Keys::default(),
            chord: true,
            waits: None,
            stuck: false,
            way: [0; 2],
            screen: FINE,
            other: (FINE, 0),
            halfway: false,
            waited: 0,
            end: 0,
            rest: 0,
            anew: None,
            rate: 0,
            time: 0,
        })
    }

    fn switch_on(&mut self) {
        let sectors = self.image.size.filter(|_| self.image.broken.is_none()).unwrap_or(0) / SECTOR as u64;
        self.core.start_again(&config(&self.settings, self.modem, self.memory, sectors));
        self.plug();
        (self.on, self.started, self.halfway, self.held) = (true, 0, false, Keys::default());
        self.forget_chord();
    }

    /// The line of the modem, which no state knows.
    fn plug(&mut self) {
        if let (Some(serial), Some(most)) = (self.core.serial(), self.modem) {
            serial.modem.set_line(most, true);
        }
    }

    fn forget_chord(&mut self) {
        (self.chord, self.waits, self.stuck) = (true, None, false);
    }

    fn take_input(&mut self, input: &Input) {
        if input.keys != self.held {
            // What is let go comes first, and of what goes down Shift, Ctrl and Alt, for the others to go with them.
            for down in [false, true] {
                for usage in (0xE0..=0xE7).filter(|_| down).chain(0..=u8::MAX) {
                    let now = input.keys.has(usage);
                    if now == down && now != self.held.has(usage) {
                        self.core.key(usage, down);
                        self.held.set(usage, down);
                    }
                }
            }
            self.held = input.keys;
        }
        let chord = CHORD.iter().all(|two| two.iter().any(|&k| input.keys.has(k)));
        if chord && !self.chord {
            self.waits.get_or_insert((0, self.core.restarts));
        }
        self.chord = chord;
        let m = input.mouse;
        let [x, y] = take(&mut self.way);
        self.core.mouse(x, y, m.left as u8 | (m.right as u8) << 1 | (m.middle as u8) << 2);
    }

    /// One picture, or what of it can be done. False: it isn't complete, the disk is needed.
    fn run(&mut self, input: &Input) -> bool {
        if !self.image.is_settled() {
            return false;
        }
        if self.image.is_lost() {
            self.on = false;
            self.anew = Some(Progress::Failed("The hard disk has changed too much since then: started from the beginning".into()));
        }
        if !self.on {
            if !self.image.is_ready() {
                return false;
            }
            self.switch_on();
        }
        if !self.halfway {
            self.take_input(input);
            // As long as the TV set shows a picture; what is left of an instruction counts for the next one.
            let all = self.core.rate() * SCREENS[self.screen].period() + self.rest;
            let now = self.core.cpu.count;
            self.rest = all % SECOND;
            if self.settings[REFRESH] == 0 {
                // The VGA has its pictures in step.
                self.core.set_period(all / SECOND);
                self.end = self.core.picture_ends();
            } else {
                self.core.set_period(self.core.rate() * 1000 / REAL);
                self.end = self.end.max(now) + all / SECOND;
            }
        }
        self.halfway = true;
        let mut patient = false;
        while !self.core.run_to(self.end, patient) {
            let Some(asked) = self.core.asked() else { break };
            let asked = match asked {
                Asked::Read { from, len } => hard::Asked::Read { from: from * SECTOR as u64, len: *len },
                Asked::Write { from, data } => hard::Asked::Write { from: from * SECTOR as u64, data },
            };
            let Some(answer) = self.image.serve(asked) else {
                // It comes between two pictures. The machine goes on meanwhile, or its music would stop; but not for so long that it gives up.
                if self.waited >= PATIENT {
                    return false;
                }
                self.waited += 1;
                patient = true;
                continue;
            };
            self.waited = 0;
            self.core.answer(answer.as_deref().ok());
            self.started = START;
        }
        self.halfway = false;
        true
    }

    /// The signal that suits what is shown now.
    fn choose(&mut self) {
        let (width, height, _) = self.core.picture();
        let best = match () {
            _ if height > 240 => FINE,
            _ if width > 320 => WIDE,
            _ => SMALL,
        };
        self.other = if best == self.screen { (best, 0) } else if best == self.other.0 { (best, self.other.1 + 1) } else { (best, 1) };
        if self.other.1 > SURE {
            (self.screen, self.other) = (best, (best, 0));
        }
    }
}

impl Machine for Pc {
    fn video(&self) -> Video {
        let screen = &SCREENS[self.screen];
        Video { width: screen.width, height: screen.height, clock: SECOND as u32, ticks: screen.period() as u32 }
    }

    fn run_frame(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>) {
        self.run_frame_with(input, sound, &Alone);
    }

    /// Another processor makes the sound of the picture before.
    fn run_frame_with(&mut self, input: &Input, sound: &mut Vec<[i16; 2]>, crew: &dyn Crew) {
        self.way = [self.way[0] + input.mouse.x as i32, self.way[1] + input.mouse.y as i32].map(|w| w.clamp(-FAR, FAR));
        let samples = |time: u64| time * self.rate as u64 / SECOND;
        let now = self.time + SCREENS[self.screen].period();
        let (gone, first, before) = (self.time, samples(self.time), sound.len());
        sound.resize(before + (samples(now) - first) as usize, [0; 2]);
        self.time = now % SECOND;
        let (rate, was_on, from) = (self.rate, self.on, self.core.cpu.count);
        let mut voice = core::mem::take(&mut self.core.voice);
        let mut complete = false;
        let mut run = || complete = self.run(input);
        let mut speak = || match rate {
            0 => voice.skip(now - gone),
            _ => voice.sound(now - gone, rate, first, gone, &mut sound[before..]),
        };
        crew.work(&mut [&mut run, &mut speak]);
        // Switched on in between it is another machine, which counts from 0.
        let from = if was_on && self.on && self.core.cpu.count >= from { from } else { 0 };
        if from == 0 {
            voice = Voice::new();
        }
        let speed = self.core.rate();
        voice.hear(self.core.events(), from, speed);
        self.core.voice = voice;
        if complete {
            self.started = START.min(self.started + 1);
            if let Some((pictures, before)) = &mut self.waits {
                *pictures += 1;
                if self.core.restarts != *before {
                    self.waits = None;
                } else if *pictures > PATIENCE {
                    (self.waits, self.stuck) = (None, true);
                }
            }
            self.choose();
        }
    }

    fn line(&self, y: usize, out: &mut [u32]) {
        let screen = &SCREENS[self.screen];
        let out = &mut out[..screen.width];
        let (width, height, pixels) = self.core.picture();
        out.fill(self.core.border());
        // Lines are doubled only where the signal has room for both; on the small ones a low picture stays as it is.
        let high = if screen.height > 240 || height > 240 { Screen::fit(height, screen.height) } else { height };
        let wide = Screen::fit(width, screen.width);
        let (left, top) = ((screen.width - wide) / 2, (screen.height - high) / 2);
        let Some(row) = y.checked_sub(top).filter(|row| *row < high) else { return };
        let line = &pixels[row * height / high * width..][..width];
        let out = &mut out[left..left + wide];
        if wide == width {
            out.copy_from_slice(line);
        } else if wide == 2 * width {
            out.as_chunks_mut::<2>().0.iter_mut().zip(line).for_each(|(two, p)| *two = [*p; 2]);
        } else {
            out.iter_mut().enumerate().for_each(|(x, o)| *o = line[x * width / wide]);
        }
    }

    fn set_sound_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    fn progress(&self) -> &Progress {
        match &self.image.broken {
            Some(failed) => failed,
            None if self.started < START => &Progress::Starting,
            None => self.anew.as_ref().unwrap_or(&Progress::Running),
        }
    }

    fn is_stuck(&self) -> bool {
        self.stuck
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.add_state(&mut out);
        state::finish(out)
    }

    fn add_state(&mut self, out: &mut Vec<u8>) {
        let port = self.core.serial().as_mut().filter(|_| self.on).map(|s| s.save());
        let high = self.on && self.core.is_high();
        out.extend(state::begin(if high { STATE_HIGH } else if port.is_some() { STATE_WITH_PORT } else { STATE }, self.image.id()));
        out.extend(self.settings);
        out.push(self.memory);
        out.extend([self.on as u8, self.halfway as u8, self.screen as u8, self.other.0 as u8]);
        [self.other.1, self.started, self.way[0] as u32, self.way[1] as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        [self.end, self.rest, self.time].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend((0..32).map(|i| (0..8).fold(0u8, |b, bit| b | (self.held.has(i * 8 + bit) as u8) << bit)));
        self.image.save(out);
        if high || port.is_some() {
            let port = port.unwrap_or_default();
            out.extend((port.len() as u32).to_le_bytes());
            out.extend(port);
        }
        if self.on {
            out.extend((self.core.sectors()).to_le_bytes());
            *out = self.core.save(core::mem::take(out));
        }
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), Error> {
        let (old, high) = (state.starts_with(OLD_STATE), state.starts_with(STATE_HIGH));
        let kind = [OLD_STATE, STATE_WITH_PORT, STATE_HIGH].into_iter().find(|kind| state.starts_with(*kind)).unwrap_or(STATE);
        let has_port = high || kind == STATE_WITH_PORT;
        let inside = state::open(state, kind, self.image.id())?;
        let mut r = Reader(inside);
        let long = |r: &mut Reader| Ok::<_, Error>(r.number()? as u64 | (r.number()? as u64) << 32);
        if r.take(self.settings.len())? != self.settings {
            return Err(Error::State);
        }
        let memory = if old { MEMORY } else { r.byte()? };
        if ![MEMORY, MEMORY_OF_APP].contains(&memory) || memory > self.most {
            return Err(Error::State);
        }
        let (on, halfway, screen, other) = (r.byte()? != 0, r.byte()? != 0, r.byte()? as usize, r.byte()? as usize);
        let (sure, started, way) = (r.number()?, r.number()?, [r.number()? as i32, r.number()? as i32]);
        let (end, rest, time) = (long(&mut r)?, long(&mut r)?, long(&mut r)?);
        let mut held = Keys::default();
        r.take(32)?.iter().enumerate().for_each(|(i, b)| (0..8).for_each(|bit| held.set((i * 8 + bit) as u8, b >> bit & 1 != 0)));
        if screen >= SCREENS.len() || other >= SCREENS.len() || sure > SURE || rest >= SECOND || time >= SECOND || way.iter().any(|w| w.abs() > FAR) {
            return Err(Error::State);
        }
        let image = self.image.restored(&mut r)?;
        let port = if has_port {
            let len = r.number()? as usize;
            Some(r.take(len)?).filter(|p| !p.is_empty())
        } else {
            None
        };
        // The machine is the last that can be bad, and stays as it is then.
        if on {
            let sectors = r.number()? as u64;
            let config = config(&self.settings, self.modem, memory, sectors);
            // One that runs with another memory stays until it is sure that the new one is good. Only an app has both sizes, and room for both.
            let before = (self.on && memory != self.memory).then(|| core::mem::replace(&mut self.core, Core::new(&config)));
            if !self.on {
                // Nothing has run in it yet.
                self.core.start_again(&config);
            }
            if !self.core.restore(r.0, high) {
                before.into_iter().for_each(|core| self.core = core);
                return Err(Error::State);
            }
            if let Some(zone) = before.and_then(|mut core| core.cpu.take_apart().1) {
                self.core.cpu.translate_into(zone);
            }
            // The end of a picture isn't far.
            self.halfway = halfway && end.saturating_sub(self.core.cpu.count) < self.core.rate();
        } else if r.0.is_empty() {
            self.core.start_again(&config(&self.settings, self.modem, memory, 0));
            self.halfway = false;
        } else {
            return Err(Error::State);
        }
        let (now, rate) = (self.core.cpu.count, self.core.rate());
        if let Some(serial) = self.core.serial() {
            // One that had none has a new one now.
            **serial = Serial::new(rate);
            if let Some(port) = port {
                serial.load(port, now);
            }
        }
        self.plug();
        self.memory = memory;
        (self.image, self.on, self.end, self.rest, self.time) = (image, on, end, rest, time);
        (self.screen, self.other, self.started, self.way, self.held, self.anew) = (screen, (other, sure), started, way, held, None);
        self.forget_chord();
        Ok(())
    }

    /// 4 MB and more: that isn't made beside a picture. And what was written to its disk is on the card already.
    fn mark(&mut self, _: &mut Vec<u8>) -> bool {
        false
    }

    fn inside(&mut self) -> &mut dyn Inside {
        self
    }

    fn translate_into(&mut self, zone: Zone) {
        self.core.cpu.translate_into(zone);
    }

    fn screen(&self) -> Option<&'static str> {
        Some(SCREENS[self.screen].mode)
    }

    fn wants(&mut self) -> Option<Wish> {
        self.image.wants()
    }

    fn told(&mut self, answer: &Told) {
        self.image.told(answer);
    }

    fn with_modem(&mut self, f: &mut dyn FnMut(&mut Modem, u64)) {
        let now = self.core.cpu.count;
        if let Some(serial) = self.core.serial() {
            f(&mut serial.modem, now);
        }
    }

    fn copy(&self) -> Box<dyn Machine> {
        Box::new(self.clone())
    }
}
