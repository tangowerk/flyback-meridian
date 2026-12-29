//! Ringlet: a spark that never stands still draws a tail of light. Where it closes a ring all within is caught, and many at once are
//! worth far more than one by one. Plain computation with whole numbers: the same input gives the same picture and sound everywhere.
//! `crates/emu` makes a guest of it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod canvas;
mod keep;
mod logo;
mod math;
mod pilot;
mod scene;
mod sound;
pub mod world;

use alloc::vec::Vec;

pub use canvas::{Canvas, HEIGHT, WIDTH};
use keep::{Io, Keep};
use sound::Sound;
use world::{CLEAR, DEAD, OVER, PLAY, World};

/// Of 240p60-320: one picture lasts `TICKS / CLOCK` seconds.
pub const CLOCK: u32 = 54_000_000 / 8;
pub const TICKS: u32 = 430 * 262;

pub const TITLE: i32 = 0;
pub const PLAYED: i32 = 1;
/// The game plays by itself.
pub const DEMO: i32 = 2;
pub const BEST: i32 = 3;
pub const NAME: i32 = 4;

pub const UP: i32 = 1;
pub const DOWN: i32 = 2;
pub const LEFT: i32 = 4;
pub const RIGHT: i32 = 8;
pub const FIRE: i32 = 16;
pub const BACK: i32 = 32;

/// How many are in the table.
pub const PLACES: usize = 8;
const ENTRY: usize = 8;
/// Bytes of the table.
pub const TABLE: usize = PLACES * ENTRY;

/// Points (4 bytes), level, three letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table(pub [u8; TABLE]);

pub struct Entry {
    pub score: u32,
    pub level: u8,
    name: [u8; 3],
}

impl Entry {
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.name).unwrap_or("???")
    }
}

impl Default for Table {
    fn default() -> Self {
        let mut table = Table([0; TABLE]);
        for (i, name) in (0..).zip([b"BEA", b"MOT", b"DAR", b"THO", b"RIN", b"GLE", b"TUB", b"RGB"]) {
            table.put(i, [8000, 5000, 3500, 2500, 1500, 1000, 600, 300][i], [8, 6, 5, 4, 3, 2, 2, 1][i], *name);
        }
        table
    }
}

impl Table {
    pub fn entry(&self, i: usize) -> Entry {
        let e = &self.0[i * ENTRY..][..ENTRY];
        // Anybody may write to it.
        Entry { score: u32::from_le_bytes([e[0], e[1], e[2], e[3]]), level: e[4], name: [e[5], e[6], e[7]].map(|c| if (b' '..=b'~').contains(&c) { c } else { b'?' }) }
    }

    fn put(&mut self, i: usize, score: u32, level: u8, name: [u8; 3]) {
        let e = &mut self.0[i * ENTRY..][..ENTRY];
        e[..4].copy_from_slice(&score.to_le_bytes());
        e[4] = level;
        e[5..].copy_from_slice(&name);
    }

    /// Makes room for it. `None`: not good enough.
    fn insert(&mut self, score: u32, level: u8, name: [u8; 3]) -> Option<usize> {
        let place = (0..PLACES).find(|i| self.entry(*i).score < score)?;
        self.0.copy_within(place * ENTRY..TABLE - ENTRY, (place + 1) * ENTRY);
        self.put(place, score, level, name);
        Some(place)
    }
}

/// What is held during one picture.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    /// `UP` and so on.
    pub buttons: i32,
    /// A letter or digit on the keyboard, 8 for one back, or 0.
    pub letter: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Game {
    pub mode: i32,
    /// Since it began.
    pub ticks: i32,
    pub world: World,
    pub table: Table,
    /// Somebody wrote to the table and nobody has fetched it.
    pub altered: bool,
    /// The player has left. Not in a state: whoever goes on from one begins at the title.
    pub over: bool,
    /// It plays by itself, for looking on and for tests.
    pub pilot: i32,
    pub seed: u32,
    /// What it chose last, and until when it stays with that: a person isn't faster either.
    thought: i32,
    before: Held,
    /// How long up or down has been held.
    repeat: i32,
    /// While a name is entered: in the table, and which letter.
    pub place: i32,
    pub letter: i32,
    last_name: [u8; 3],
    sound: Sound,
    /// Of the samples that didn't come out even.
    rest: u32,
}

impl Game {
    pub fn new() -> Self {
        Self { seed: 0x2F6E_2B1B, last_name: *b"AAA", ..Self::default() }
    }

    fn go(&mut self, mode: i32) {
        (self.mode, self.ticks) = (mode, 0);
    }

    pub fn start(&mut self, level: i32) {
        self.world = World::begin(level.max(1), &mut self.seed);
        self.sound.from_the_start();
        self.go(PLAYED);
    }

    pub fn playing(&self) -> bool {
        matches!(self.mode, PLAYED | DEMO)
    }

    /// One picture without drawing it. `rate`: samples per second, 0 for none.
    pub fn run(&mut self, held: Held, rate: u32, out: &mut Vec<[i16; 2]>) {
        let new = held.buttons & !self.before.buttons;
        let letter = if held.letter != self.before.letter { held.letter } else { 0 };
        if held.buttons != self.before.buttons || letter != 0 {
            self.seed = (self.seed ^ held.buttons as u32 ^ (self.ticks as u32) << 8).wrapping_mul(0x9E37_79B1) | 1;
        }
        self.before = held;
        self.ticks = (self.ticks + 1) & 0xFF_FFFF;
        self.world.events.clear();
        match self.mode {
            PLAYED | DEMO => self.play(held.buttons, new),
            NAME => self.write(held.buttons, new, letter),
            _ => {
                if new & BACK != 0 {
                    if self.mode == TITLE { self.over = true } else { self.go(TITLE) }
                } else if new & FIRE != 0 {
                    self.start(1);
                } else if self.mode == TITLE && self.ticks > 900 {
                    let level = 2 + (self.seed >> 9) as i32 % 4;
                    self.start(level);
                    self.mode = DEMO;
                } else if self.mode == BEST && self.ticks > 480 {
                    self.go(TITLE);
                }
            }
        }
        for i in 0..self.world.events.len() {
            // The demonstration is quiet: it would get on everybody's nerves.
            if self.mode == PLAYED {
                self.sound.hear(self.world.events[i]);
            }
        }
        let n = &self.world.now;
        let mood = match (self.mode, n.phase) {
            (PLAYED, DEAD | OVER) => sound::DARK,
            (PLAYED, PLAY) if n.time < n.whole / 4 => sound::HURRY,
            (PLAYED, _) => sound::FULL,
            _ => sound::CALM,
        };
        let all = self.rest as u64 + rate as u64 * TICKS as u64;
        self.rest = if rate == 0 { self.rest } else { (all % CLOCK as u64) as u32 };
        self.sound.run(mood, rate, if rate == 0 { 0 } else { (all / CLOCK as u64) as usize }, out);
    }

    fn play(&mut self, buttons: i32, new: i32) {
        let demo = self.mode == DEMO;
        if new & BACK != 0 || demo && (new != 0 || self.ticks > 1800) {
            let on = demo && new & FIRE != 0;
            self.go(if demo && new == 0 { BEST } else { TITLE });
            if on {
                self.start(1);
            }
            return;
        }
        let (want, fire) = if demo || self.pilot != 0 {
            if self.ticks % 6 == 1 {
                let (want, fire) = pilot::think(&mut self.world);
                self.thought = want | (fire as i32) << 16;
            }
            (Some(self.thought & 0xFFFF), self.thought >> 16 != 0)
        } else {
            let (x, y) = ((buttons & RIGHT != 0) as i32 - (buttons & LEFT != 0) as i32, (buttons & DOWN != 0) as i32 - (buttons & UP != 0) as i32);
            // Down is a quarter turn from the right.
            let want = match (x, y) {
                (0, 0) => None,
                (1, y) => Some((y * 0x2000) & 0xFFFF),
                (0, y) => Some((y * 0x4000) & 0xFFFF),
                (_, y) => Some(0x8000 - y * 0x2000),
            };
            (want, new & FIRE != 0)
        };
        self.world.step(want, fire, &mut self.seed);
        let n = self.world.now;
        if n.phase == OVER && (n.ticks > 240 || n.ticks > 60 && new & FIRE != 0) {
            if demo || self.pilot != 0 {
                self.go(BEST);
                return;
            }
            match self.table.insert(n.score as u32, n.level.min(99) as u8, self.last_name) {
                Some(place) => {
                    (self.place, self.letter, self.altered) = (place as i32, 0, true);
                    self.go(NAME);
                }
                None => self.go(TITLE),
            }
        }
    }

    fn write(&mut self, buttons: i32, new: i32, letter: u8) {
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-. ";
        let at = (self.place as usize % PLACES) * ENTRY + 5 + (self.letter as usize).min(2);
        self.repeat = if buttons & (UP | DOWN) == 0 || new & (UP | DOWN) != 0 { 0 } else { self.repeat + 1 };
        let turn = new & (UP | DOWN) != 0 || self.repeat > 22 && self.repeat % 6 == 0;
        if turn {
            let i = LETTERS.iter().position(|c| *c == self.table.0[at]).unwrap_or(0) + if buttons & DOWN != 0 { 1 } else { LETTERS.len() - 1 };
            self.table.0[at] = LETTERS[i % LETTERS.len()];
        }
        if letter > b' ' {
            self.table.0[at] = letter;
        }
        // On a keyboard a letter is also one step on, but only OK ends it.
        if letter > b' ' && self.letter < 2 || new & RIGHT != 0 && self.letter < 2 {
            self.letter += 1;
        } else if (new & LEFT != 0 || letter == 8) && self.letter > 0 {
            self.letter -= 1;
        } else if new & FIRE != 0 {
            self.letter += 1;
        }
        if self.letter > 2 || new & BACK != 0 || self.ticks > 60 * 60 {
            self.last_name.copy_from_slice(&self.table.0[at - (at - 5) % ENTRY..][..3]);
            self.letter = 0;
            self.go(BEST);
        }
        self.altered = true;
    }

    /// Starts this level with what there is, for the folder.
    pub fn jump(&mut self, level: i32) {
        let old = self.world.now;
        self.start(level);
        if old.lives > 0 {
            (self.world.now.lives, self.world.now.score, self.world.now.next) = (old.lives, old.score, old.next);
        }
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        scene::draw(canvas, self);
    }

    fn keep(&mut self, io: &mut Io) -> Option<()> {
        let mut seed = self.seed as i32;
        let mut rest = self.rest as i32;
        let mut more = [self.altered as i32, self.before.letter as i32, i32::from_le_bytes([self.last_name[0], self.last_name[1], self.last_name[2], 0])];
        for n in [&mut self.mode, &mut self.ticks, &mut self.pilot, &mut self.thought, &mut self.before.buttons, &mut self.repeat, &mut self.place, &mut self.letter, &mut seed, &mut rest] {
            io.number(n)?;
        }
        more.iter_mut().try_for_each(|n| io.number(n))?;
        (self.seed, self.rest) = (seed as u32, rest as u32);
        (self.altered, self.before.letter) = (more[0] != 0, more[1] as u8);
        self.last_name.copy_from_slice(&more[2].to_le_bytes()[..3]);
        self.world.keep(io)?;
        self.sound.keep(io)
    }

    /// Everything but the table.
    pub fn save(&self, out: &mut Vec<u8>) {
        let _ = self.clone().keep(&mut Io::Write(out));
    }

    /// `None`: it isn't one.
    pub fn load(from: &[u8], table: Table) -> Option<Game> {
        let mut game = Game { table, ..Game::new() };
        let mut io = Io::Read(from);
        game.keep(&mut io)?;
        let whole = matches!(io, Io::Read([])) && game.rest < CLOCK && game.world.rings.iter().all(|r| !r.points.is_empty());
        whole.then_some(game)
    }

    /// Whether the picture between two levels is shown.
    pub fn cleared(&self) -> bool {
        self.playing() && self.world.now.phase == CLEAR
    }
}
