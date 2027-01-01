//! An Atari 2600, exact to the colour clock: every access of the processor is a cycle, and with each the picture goes on by three clocks. Plain
//! computation: no clock, no files, nothing unsafe.
//!
//! [`cpu`] has the instructions, [`tia`] the picture's chip with [`movers`] and [`sound`], [`riot`] memory, ports and timer, [`cart`] the cartridges
//! and [`tv`] what a TV set makes of it all.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cart;
pub mod cpu;
mod dpc;
pub mod movers;
pub mod palette;
pub mod riot;
pub mod sound;
mod state;
pub mod tia;
pub mod tv;

use alloc::{string::String, vec::Vec};

use cart::{Cart, Way, ways};
use cpu::{Bus, Cpu};
use palette::Colours;
use riot::Riot;
use state::{Keep, Keeper, kept};
use tia::{LINE, Tia, WIDTH};
use tv::Tv;

/// Colour clocks in a second.
pub fn clock(colours: Colours) -> u32 {
    if colours == Colours::Ntsc { 3_579_545 } else { 3_546_894 }
}

/// Which console, and what kind of TV set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub colours: Colours,
    /// Lines that its pictures are expected to have. They decide how many are seen.
    pub lines: u16,
}

impl Config {
    pub fn is_slow(self) -> bool {
        tv::is_slow(self.lines as u32)
    }
}

/// What is plugged in, and what is done with it. Bits of a joystick: up, down, left, right, fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plug {
    Joystick(u8),
    /// How far two paddles are turned, 0 is all to the right, and their buttons.
    Paddles([u8; 2], u8),
    /// Twelve keys from the upper left one on, a bit for each.
    Keypad(u16),
    /// Where a wheel is, four places a step, and its button.
    Wheel(u8, bool),
}

pub mod stick {
    pub const UP: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    pub const FIRE: u8 = 16;
}

/// What is held at the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    pub plugs: [Plug; 2],
    pub reset: bool,
    pub select: bool,
    pub is_colour: bool,
    /// For each player whether it is hard: A instead of B.
    pub hard: [bool; 2],
}

impl Default for Hold {
    fn default() -> Self {
        Self { plugs: [Plug::Joystick(0); 2], reset: false, select: false, is_colour: true, hard: [false; 2] }
    }
}

/// What the program has asked for so far, to guess which controllers it wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// How often it has read one of the four lines of the paddles, and how often it has emptied what they fill.
    pub paddles: u32,
    pub emptied: u32,
    /// How often it has read a line of a side while it sent to all four pins of the joystick there: only keypads want that.
    pub keys: [u32; 2],
    /// Directions and buttons of the joysticks.
    pub sticks: u32,
    pub fires: [u32; 2],
}

/// The lines of the controllers that aren't at a port.
#[derive(Clone, Default)]
struct Lines {
    /// Cycles since the capacitors behind the paddles began to fill.
    filling: u32,
    /// The two buttons, if they are to be remembered.
    kept: [bool; 2],
}
kept!(Lines { filling kept });

/// Of all but the processor.
#[derive(Clone)]
pub struct Board {
    pub tia: Tia,
    pub riot: Riot,
    pub cart: Cart,
    pub tv: Tv,
    hold: Hold,
    lines: Lines,
    /// What was last on the data lines.
    bus: u8,
    pub asked: Asked,
    /// Two samples a line.
    sound: Vec<i16>,
}

#[derive(Clone)]
pub struct A2600 {
    pub cpu: Cpu,
    pub board: Board,
    config: Config,
}

/// How long a paddle takes to fill its capacitor if it is turned all to the left: a bit more than the lines that any program looks at.
const FULL: u32 = 76 * 270;

impl Board {
    /// Not inline, and neither is a read: the instructions do that in hundreds of places.
    #[inline(never)]
    fn cycle(&mut self) {
        let was = self.tia.clock;
        let ends = self.tia.tick() | self.tia.tick() | self.tia.tick();
        self.riot.tick();
        self.lines.filling = self.lines.filling.saturating_add(1);
        self.tv.cycle(self.tia.vsync, was, ends, &self.tia.dots);
        // The voices have moved on a quarter of the line before.
        if was == 57 || was == 171 {
            self.sound.push(self.tia.sample());
        }
    }

    /// The pins of both ports.
    fn pins(&self) -> [u8; 2] {
        let mut sides = [0u8; 2];
        for (side, plug) in sides.iter_mut().zip(self.hold.plugs) {
            *side = match plug {
                Plug::Joystick(held) => !held & 15,
                // The first one's button is where a joystick has right.
                Plug::Paddles(_, buttons) => !(buttons << 3 & 8 | buttons << 1 & 4) & 15,
                Plug::Keypad(_) => 15,
                Plug::Wheel(at, _) => 12 | [3, 1, 0, 2][at as usize & 3],
            };
        }
        let Hold { reset, select, is_colour, hard, .. } = self.hold;
        [sides[0] << 4 | sides[1], !(reset as u8 | (select as u8) << 1) & 0x3 | 0x34 | (is_colour as u8) << 3 | (hard[0] as u8) << 6 | (hard[1] as u8) << 7]
    }

    /// Whether a key in this column is pressed in a row that the program has chosen.
    fn is_key(&self, side: usize, keys: u16, column: usize) -> bool {
        let rows = if side == 0 { self.riot.port(0) >> 4 } else { self.riot.port(0) & 15 };
        (0..4).any(|row| rows >> row & 1 == 0 && keys >> (3 * row + column) & 1 != 0)
    }

    /// One of the six lines: whether it is high.
    fn line(&self, n: usize) -> bool {
        if n < 4 {
            let side = n >> 1;
            return match self.hold.plugs[side] {
                Plug::Paddles(at, _) => self.tia.vblank & 0x80 == 0 && self.lines.filling >= FULL * at[n & 1] as u32 / 255,
                Plug::Keypad(keys) => !self.is_key(side, keys, n & 1),
                _ => false,
            };
        }
        if self.tia.vblank & 0x40 != 0 { !self.lines.kept[n - 4] && self.button(n - 4) } else { self.button(n - 4) }
    }

    /// Whether the line of a button is high: it is not pressed.
    fn button(&self, side: usize) -> bool {
        match self.hold.plugs[side] {
            Plug::Joystick(held) => held & stick::FIRE == 0,
            Plug::Paddles(..) => true,
            Plug::Keypad(keys) => !self.is_key(side, keys, 2),
            Plug::Wheel(_, pressed) => !pressed,
        }
    }

    /// Without doing anything, and without the chips.
    pub fn peek(&self, at: u16) -> u8 {
        match at {
            _ if at & 0x1000 != 0 => self.cart.peek(at),
            _ if at & 0x280 == 0x80 => self.riot.ram[at as usize & 127],
            _ => 0,
        }
    }

    pub fn poke(&mut self, at: u16, value: u8) {
        match at {
            _ if at & 0x1000 != 0 => self.cart.poke(at, value),
            _ if at & 0x280 == 0x80 => self.riot.ram[at as usize & 127] = value,
            _ => {}
        }
    }

    fn look(&mut self, at: u16) -> u8 {
        match at {
            _ if at & 0x80 == 0 => {
                let register = at as u8 & 15;
                // Six lines are driven by nobody.
                self.bus & 0x3F
                    | match register {
                        0..=7 => self.tia.read_met(register),
                        8..=13 => {
                            let n = register as usize - 8;
                            let side = if n < 4 { n >> 1 } else { n - 4 };
                            match n {
                                _ if (self.riot.sends[0] << (4 * side)) & 0xF0 == 0xF0 => self.asked.keys[side] += 1,
                                0..=3 => self.asked.paddles += 1,
                                _ => self.asked.fires[side] += 1,
                            }
                            if self.tia.vblank & 0x40 != 0 && n >= 4 {
                                self.lines.kept[n - 4] |= !self.button(n - 4);
                            }
                            (self.line(n) as u8) << 7
                        }
                        _ => 0,
                    }
            }
            _ if at & 0x200 == 0 => self.riot.ram[at as usize & 127],
            _ => {
                self.asked.sticks += (at & 7 == 0) as u32;
                self.riot.read(at)
            }
        }
    }

    fn store(&mut self, at: u16, value: u8) {
        match at {
            _ if at & 0x80 == 0 => {
                let register = at as u8 & 0x3F;
                if register == tia::reg::VBLANK {
                    if value & 0x80 != 0 {
                        self.asked.emptied += (self.tia.vblank & 0x80 == 0) as u32;
                    } else if self.tia.vblank & 0x80 != 0 {
                        self.lines.filling = 0;
                    }
                    if value & 0x40 == 0 {
                        self.lines.kept = [false; 2];
                    }
                }
                self.tia.write(register, value);
            }
            _ if at & 0x200 == 0 => self.riot.ram[at as usize & 127] = value,
            _ => {
                self.riot.write(at, value);
            }
        }
    }
}

impl Bus for Board {
    #[inline(never)]
    fn read(&mut self, at: u16) -> u8 {
        // It waits for the next line, but only when it wants to read.
        while self.tia.wsync && self.tia.clock != 0 {
            self.cycle();
            self.cart.sees(at, self.bus, false);
        }
        self.cycle();
        let value = if at & 0x1000 != 0 { self.cart.read(at, self.bus) } else { self.look(at) };
        self.bus = value;
        self.cart.sees(at, value, false);
        value
    }

    #[inline(never)]
    fn write(&mut self, at: u16, value: u8) {
        self.cycle();
        self.bus = value;
        if at & 0x1000 != 0 { self.cart.write(at, value) } else { self.store(at, value) }
        self.cart.sees(at, value, true);
    }
}

impl A2600 {
    /// Switches it on with the cartridge of this file, which `look_at` has found to be of this kind.
    pub fn new(file: &[u8], way: Way, config: Config) -> Self {
        let board = Board {
            tia: Tia::default(), riot: Riot::default(), cart: Cart::new(file, way), tv: Tv::new(config.is_slow(), config.lines), hold: Hold::default(), lines: Lines::default(), bus: 0, asked: Asked::default(), sound: Vec::new(),
        };
        let mut console = Self { cpu: Cpu::new(), board, config };
        console.cpu.start(&mut console.board);
        console
    }

    /// Goes on up to the first picture that is as it is expected to be, if there is one soon: before that a TV set shows nothing that stands still.
    pub fn settle(&mut self) {
        for _ in 0..30 {
            self.run_picture(&mut Vec::new());
            if !self.board.tv.is_odd() {
                break;
            }
        }
    }

    pub fn config(&self) -> Config {
        self.config
    }

    pub fn hold(&mut self, hold: Hold) {
        self.board.hold = hold;
        let pins = self.board.pins();
        self.board.riot.hold(pins);
    }

    /// Up to the end of the next picture, which is in [`Tv::shown`] then. `sound`: two samples for each line.
    pub fn run_picture(&mut self, sound: &mut Vec<i16>) {
        let now = self.board.tv.pictures;
        while self.board.tv.pictures == now {
            self.cpu.step(&mut self.board);
        }
        sound.append(&mut self.board.sound);
    }

    /// Lines of its pictures, 16 times, and how long these take in colour clocks.
    pub fn told(&self) -> (u32, u32) {
        let lines = self.board.tv.told();
        (lines, lines * LINE as u32 / 16)
    }

    /// Between two pictures. `whole`: with the last picture, which the next one covers.
    pub fn save(&mut self, out: &mut Vec<u8>, whole: bool) {
        let mut k = Keeper::Out(core::mem::take(out));
        self.keep(&mut k);
        if whole {
            k.bytes(&mut self.board.tv.shown);
        }
        if let Keeper::Out(all) = k {
            *out = all;
        }
    }

    /// One that goes on from there. `None`: this is no state of it.
    pub fn restored(&self, state: &[u8], whole: bool) -> Option<Self> {
        let mut new = self.clone();
        new.board.sound.clear();
        let mut k = Keeper::In { rest: state, bad: false };
        new.keep(&mut k);
        if whole {
            k.bytes(&mut new.board.tv.shown);
        }
        let Keeper::In { rest, bad } = k else { return None };
        let Board { tia, riot, cart, tv, .. } = &new.board;
        (rest.is_empty() && !bad && tia.check() && riot.check() && cart.check() && tv.check()).then_some(new)
    }
}

impl Keep for A2600 {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { cpu, board, config: _ } = self;
        // What is held is said anew before every picture.
        let Board { tia, riot, cart, tv, hold: _, lines, bus, asked: _, sound: _ } = board;
        cpu.keep(k);
        tia.keep(k);
        riot.keep(k);
        cart.keep(k);
        tv.keep(k);
        lines.keep(k);
        bus.keep(k);
    }
}

/// What a program is like, found out by letting it run for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub way: Way,
    /// Lines of most of its pictures.
    pub lines: u16,
    pub asked: Asked,
    /// How well it ran.
    pub runs: Runs,
}

/// The worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Runs {
    /// Its processor has stopped.
    Jammed,
    /// It says nowhere where a picture begins, or not in a way that a TV set could follow.
    Lost,
    /// It shows nothing.
    Empty,
    Well,
}

/// Fewer lines than that no program has that is as it should be.
const FEW: u16 = 230;
/// So many pictures show whether it is the right kind.
const TRIAL: usize = 40;

/// Lets a console of its own run for so many pictures, with a cartridge of the first kind that runs well, or of the one that runs best.
pub fn look_at(file: &[u8], pictures: usize) -> Result<Found, String> {
    let all = ways(file)?;
    let mut best: Option<(Runs, Trial)> = None;
    for way in all.iter().copied() {
        let mut trial = Trial { way, console: A2600::new(file, way, Config { colours: Colours::Ntsc, lines: 262 }), lines: Vec::with_capacity(pictures) };
        // With one there is nothing to choose.
        trial.run(if all.len() > 1 { TRIAL.min(pictures) } else { pictures });
        let runs = trial.runs();
        if best.as_ref().is_none_or(|(b, _)| runs > *b) {
            best = Some((runs, trial));
        }
        if runs == Runs::Well {
            break;
        }
    }
    let (_, mut trial) = best.ok_or("this kind of cartridge isn't supported")?;
    trial.run(pictures.saturating_sub(trial.lines.len()));
    Ok(Found { way: trial.way, lines: trial.most(), asked: trial.console.board.asked, runs: trial.runs() })
}

struct Trial {
    way: Way,
    console: A2600,
    lines: Vec<u16>,
}

impl Trial {
    fn run(&mut self, pictures: usize) {
        for _ in 0..pictures {
            self.console.run_picture(&mut Vec::new());
            self.lines.push(self.console.board.tv.lines);
        }
    }

    /// Those at the beginning say nothing.
    fn most(&self) -> u16 {
        let of = &self.lines[self.lines.len() / 3..];
        of.iter().copied().max_by_key(|l| (of.iter().filter(|o| *o == l).count(), *l)).unwrap_or(262)
    }

    fn runs(&self) -> Runs {
        let shown = &self.console.board.tv.shown;
        let last = &self.lines[self.lines.len().saturating_sub(10)..];
        let is_steady = last.iter().max().zip(last.iter().min()).is_some_and(|(most, least)| most - least < 10);
        match () {
            _ if self.console.cpu.jammed => Runs::Jammed,
            _ if !is_steady || !(FEW..tv::MOST).contains(&self.most()) => Runs::Lost,
            _ if shown.iter().all(|c| *c == shown[0]) => Runs::Empty,
            _ => Runs::Well,
        }
    }
}

const _: () = assert!(WIDTH == 160);
