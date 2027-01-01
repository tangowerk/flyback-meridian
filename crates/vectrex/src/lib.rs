//! A Vectrex: 6809, 6522, AY-3-8912 and the board around them, cycle by cycle. Written from the data sheets of the chips and the maker's service manual.
//!
//! There is no picture in it, only a beam that goes somewhere: [`Vectrex::trail`] is where it went and how bright, [`view`] makes a picture of
//! that for a TV set.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod beam;
pub mod cpu;
pub mod film;
pub mod psg;
pub mod sound;
mod state;
pub mod via;
pub mod view;

use alloc::{string::{String, ToString}, sync::Arc, vec::Vec};

use beam::{Beam, Pins, Trail};
use cpu::{Bus, Cpu};
use film::Film;
use psg::Psg;
use sound::Sound;
use state::{Keep, Keeper};
use via::Via;

/// Cycles a second: a quarter of the crystal.
pub const CLOCK: u32 = 1_500_000;
/// The ROM in the machine: the game that is in it, and behind it all that games call.
pub const BIOS: usize = 0x2000;
const RAM: usize = 0x400;
/// What a cartridge can have: twice as much as the processor sees of it.
pub const LARGEST: usize = 0x1_0000;
const BANK: usize = 0x8000;
/// Memory on a cartridge, for what its player makes: behind a ROM that ends where it begins.
const MORE: core::ops::Range<u16> = 0x2000..0x2800;
/// So long strokes are remembered.
pub const REMEMBERED: u32 = CLOCK / 5;
/// Two starts of the timer that are nearer than this don't begin two pictures.
const SHORTEST: u32 = 12_000;
/// The last beginnings of a picture that are known.
pub const BEGINNINGS: usize = 16;
/// How near the beam comes to a light pen.
pub const SEES: f32 = 700.0;

/// What the players hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    /// The four buttons of the first one from the left, then those of the second one.
    pub buttons: u8,
    /// Each stick: to the right and up.
    pub sticks: [[i8; 2]; 2],
    /// Where on the glass a light pen is, instead of the second one's fourth button, in the steps of the beam.
    pub pen: Option<[f32; 2]>,
}

#[derive(Clone)]
pub struct Board {
    bios: Arc<[u8]>,
    cart: Arc<[u8]>,
    ram: [u8; RAM],
    /// What is in [`MORE`]. Empty: the program has never written there, and the cartridge has none.
    more: Vec<u8>,
    pub via: Via,
    pub psg: Psg,
    pub beam: Beam,
    pub sound: Sound,
    trail: Trail,
    /// Cycles since it was switched on, and those of them that the board hasn't done yet: it does many at once if nobody looks.
    now: u32,
    left: u32,
    /// When the game began its last pictures, the newest one first.
    begins: [u32; BEGINNINGS],
    known: u8,
    starts: u32,
    /// What was last on the lines, which stays there if nobody answers.
    bus: u8,
    /// How loud the three waves are.
    waves: i32,
    /// Whether the 6522 called a cycle ago: the processor needs that long to hear it.
    calls: bool,
    hold: Hold,
    pots: [f32; 4],
    pub film: Film,
}

impl Board {
    fn keep(&mut self, k: &mut Keeper, places: bool) {
        let Self { bios: _, cart: _, ram, more, via, psg, beam, sound, trail, now, left, begins, known, starts, bus, waves, calls, hold: _, pots, film } = self;
        ram.keep(k);
        via.keep(k);
        psg.keep(k);
        beam.keep(k);
        sound.keep(k);
        now.keep(k);
        left.keep(k);
        begins.keep(k);
        known.keep(k);
        starts.keep(k);
        bus.keep(k);
        waves.keep(k);
        calls.keep(k);
        pots.keep(k);
        k.refuse_if(*left != 0 || *known as usize > BEGINNINGS || !(0..1 << 16).contains(waves) || !beam.is_possible() || !psg.is_possible());
        if places { trail.keep_places(k) } else { trail.keep(k) }
        // Nothing at all without one: those states are as they always were. What may come behind it is shorter.
        let is_more = match k {
            Keeper::Out(_) => !more.is_empty(),
            Keeper::In { rest, .. } => rest.len() >= MORE.len(),
        };
        more.resize(if is_more { MORE.len() } else { 0 }, 0);
        k.bytes(more);
        film.keep(k);
    }

    /// The board does all cycles that have passed.
    fn catch_up(&mut self) {
        while self.left > 0 {
            let quiet = if self.hold.pen.is_some() { 0 } else { self.via.quiet().min(self.left) };
            if quiet == 0 {
                self.tick();
                self.left -= 1;
                continue;
            }
            self.left -= quiet;
            self.calls = self.via.irq();
            self.via.skip(quiet);
            let pins = self.pins();
            self.beam.run(pins, quiet, self.now, &mut self.trail);
            // The same as one after the other.
            let voice = self.voice(pins);
            let end = self.now.wrapping_add(quiet);
            self.sound.pass(1);
            self.now = self.now.wrapping_add(1);
            if self.now & 7 == 0 {
                self.waves = self.psg.step();
            }
            self.sound.set(self.waves + voice);
            while self.now != end {
                let next = (8 - (self.now & 7)).min(end.wrapping_sub(self.now));
                self.now = self.now.wrapping_add(next);
                self.sound.pass(next);
                if self.now & 7 == 0 {
                    self.waves = self.psg.step();
                    self.sound.set(self.waves + voice);
                }
            }
        }
    }

    fn pins(&self) -> Pins {
        Pins { dac: self.lines() as i8, b: self.via.port_b(), home: !self.via.ca2(), on: self.via.cb2(), pots: self.pots }
    }

    /// The converter itself can be heard, too, as loud as a wave and a half.
    fn voice(&self, pins: Pins) -> i32 {
        if pins.b & 7 == 6 { pins.dac as i32 * 48 } else { 0 }
    }

    fn tick(&mut self) {
        self.now = self.now.wrapping_add(1);
        self.calls = self.via.irq();
        self.via.tick();
        let pins = self.pins();
        self.beam.run(pins, 1, self.now.wrapping_sub(1), &mut self.trail);
        if let Some(pen) = self.hold.pen {
            // It pulls the line of the fourth button while it sees light.
            let near = self.beam.place().iter().zip(pen).all(|(is, pen)| (is - pen).abs() < SEES);
            self.via.set_ca1(!(near && pins.on && self.beam.is_lit()));
        }
        if self.now & 7 == 0 {
            self.waves = self.psg.step();
        }
        self.sound.pass(1);
        self.sound.set(self.waves + self.voice(pins));
        if self.via.starts != self.starts {
            self.starts = self.via.starts;
            if self.known == 0 || self.now.wrapping_sub(self.begins[0]) >= SHORTEST {
                self.begins.rotate_right(1);
                self.begins[0] = self.now;
                self.known = (self.known + 1).min(BEGINNINGS as u8);
            }
        }
    }

    /// What is on port A's lines: of the 6522, or of the sound chip if that is asked.
    #[inline]
    fn lines(&self) -> u8 {
        let a = self.via.port_a();
        if self.asks() { a & self.psg.read(!self.hold.buttons) } else { a }
    }

    /// The sound chip shall say something: one of its two lines is high.
    fn asks(&self) -> bool {
        self.via.port_b() & 0x18 == 0x08
    }

    /// The sound chip takes what is on the lines, as long as its lines say so.
    fn tell_psg(&mut self) {
        let a = self.via.port_a();
        match self.via.port_b() >> 3 & 3 {
            2 => self.psg.write(a),
            3 => self.psg.choose(a),
            _ => {}
        }
    }

    /// A program that writes there has memory there: on a cartridge without any nobody would.
    fn has_more(&self, at: u16) -> bool {
        MORE.contains(&at) && (1..=MORE.start as usize).contains(&self.cart.len())
    }

    fn peek_cart(&self, at: u16) -> u8 {
        if let Some(v) = at.checked_sub(MORE.start).and_then(|i| self.more.get(i as usize)) {
            return *v;
        }
        if let Some(v) = (at as usize).checked_sub(film::WINDOW).and_then(|i| self.film.window.get(i)) {
            return *v;
        }
        let at = at as usize & (BANK - 1) | if self.cart.len() > BANK && self.via.port_b() & 0x40 != 0 { BANK } else { 0 };
        // Lines that a smaller one doesn't have make no difference.
        let size = self.cart.len().next_power_of_two();
        self.cart.get(at & (size - 1)).copied().unwrap_or(0xFF)
    }

    /// What is there, without touching it.
    pub fn peek(&self, at: u16) -> u8 {
        match at {
            0..0x8000 => self.peek_cart(at),
            0xE000.. => self.bios[at as usize & (BIOS - 1)],
            0xC800..0xE000 if at & 0x800 != 0 => self.ram[at as usize & (RAM - 1)],
            _ => 0xFF,
        }
    }

    /// Only memory takes something.
    pub fn poke(&mut self, at: u16, v: u8) {
        if let Some(there) = at.checked_sub(MORE.start).and_then(|i| self.more.get_mut(i as usize)) {
            *there = v;
        }
        if (0xC800..0xE000).contains(&at) && at & 0x800 != 0 {
            self.ram[at as usize & (RAM - 1)] = v;
        }
    }

    pub fn ram(&self) -> &[u8; RAM] {
        &self.ram
    }

    pub fn ram_mut(&mut self) -> &mut [u8; RAM] {
        &mut self.ram
    }

    pub fn now(&self) -> u32 {
        self.now.wrapping_add(self.left)
    }

    /// When the game began its last pictures, the newest one first.
    pub fn begins(&self) -> &[u32] {
        &self.begins[..self.known as usize]
    }
}

impl Bus for Board {
    fn read(&mut self, at: u16) -> u8 {
        self.left += 1;
        let v = match at {
            0..0x8000 => self.peek_cart(at),
            0xE000.. => self.bios[at as usize & (BIOS - 1)],
            0xC000..0xE000 => {
                let mut v = if at & 0x1800 == 0 { self.bus } else { 0xFF };
                if at & 0x800 != 0 {
                    v &= self.ram[at as usize & (RAM - 1)];
                }
                if at & 0x1000 != 0 {
                    self.catch_up();
                    let a = if self.asks() { self.psg.read(!self.hold.buttons) } else { 0xFF };
                    let b = 0xDF | (self.beam.compares(self.lines() as i8) as u8) << 5;
                    v &= self.via.read(at as u8, a, b);
                }
                v
            }
            _ => self.bus,
        };
        self.bus = v;
        v
    }

    fn write(&mut self, at: u16, v: u8) {
        self.left += 1;
        self.bus = v;
        if at & 0xE000 != 0xC000 {
            if self.has_more(at) {
                self.more.resize(MORE.len(), 0);
                self.more[(at - MORE.start) as usize] = v;
            }
            if at == film::TURN && v == 2 && self.cart.len() <= BANK {
                self.film.turn();
            }
            return;
        }
        if at & 0x800 != 0 {
            self.ram[at as usize & (RAM - 1)] = v;
        }
        if at & 0x1000 != 0 {
            self.catch_up();
            self.via.write(at as u8, v);
            if at & 12 == 0 || at & 15 == 15 {
                self.tell_psg();
            }
        }
    }

    fn idle(&mut self) {
        self.left += 1;
    }

    fn irq(&mut self) -> bool {
        if !self.via.may_call() {
            return false;
        }
        self.catch_up();
        self.calls
    }

    fn firq(&mut self) -> bool {
        self.hold.buttons & 8 != 0
    }
}

#[derive(Clone)]
pub struct Vectrex {
    pub cpu: Cpu,
    pub board: Board,
    /// Cycles that the last instruction went over the end of the last picture.
    over: u32,
}

impl Vectrex {
    /// `cart`: empty if there is none.
    pub fn new(bios: &[u8], cart: &[u8]) -> Result<Self, String> {
        if bios.len() != BIOS {
            return Err("the ROM of the machine has 8 KB".to_string());
        }
        if cart.len() > LARGEST {
            return Err("a cartridge has 64 KB at most".to_string());
        }
        let board = Board {
            bios: bios.into(), cart: cart.into(), ram: [0; RAM], more: Vec::new(), via: Via::default(), psg: Psg::default(), beam: Beam::new(), sound: Sound::new(), trail: Trail::default(), now: 0, left: 0, begins: [0; BEGINNINGS], known: 0, starts: 0, bus: 0xFF, waves: 0, calls: false,
            hold: Hold::default(), pots: [0.0; 4], film: Film::default(),
        };
        let mut new = Self { cpu: Cpu::default(), board, over: 0 };
        // What memory has when it is switched on is chance; the built-in game counts on nothing.
        new.cpu.reset(&mut new.board);
        new.board.catch_up();
        Ok(new)
    }

    pub fn hold(&mut self, hold: Hold) {
        let board = &mut self.board;
        board.catch_up();
        if hold.pen.is_none() {
            board.via.set_ca1(hold.buttons & 0x80 == 0);
        }
        let [[a, b], [c, d]] = hold.sticks;
        // They reach from one supply to the other, further than the converter.
        board.pots = [a, b, c, d].map(|v| v as f32 * 1.5);
        board.hold = hold;
    }

    pub fn set_sound_rate(&mut self, rate: u32) {
        self.board.sound.set_rate(rate);
    }

    /// So many cycles pass, or fewer if a film has to be waited for, and an instruction that has begun is done. Its sound goes behind what is in `sound`.
    pub fn run(&mut self, cycles: u32, sound: &mut Vec<[i16; 2]>) {
        let start = self.board.now();
        let cycles = cycles.saturating_sub(self.over);
        while self.board.now().wrapping_sub(start) < cycles && !self.board.film.waits {
            self.cpu.step(&mut self.board);
        }
        self.over = self.board.now().wrapping_sub(start).saturating_sub(cycles);
        let board = &mut self.board;
        board.catch_up();
        board.beam.lift(board.now, &mut board.trail);
        board.trail.forget(board.now, REMEMBERED);
        board.sound.take(sound);
    }

    /// Everything as in the other one, but its own cartridge: for tests.
    #[doc(hidden)]
    pub fn go_on(&mut self, other: &Self) {
        let cart = self.board.cart.clone();
        *self = other.clone();
        self.board.cart = cart;
    }

    pub fn trail(&self) -> &Trail {
        &self.board.trail
    }

    /// Memory that isn't in a mark, and which pages of [`beam::PAGE`] words of it were written.
    pub fn memory(&mut self) -> (&mut [u16], &mut [u8]) {
        self.board.trail.memory()
    }

    fn keep(&mut self, k: &mut Keeper, places: bool) {
        self.cpu.keep(k);
        self.over.keep(k);
        k.refuse_if(self.over > 100);
        self.board.keep(k, places);
    }

    /// Behind what is in `out`, without the ROMs.
    pub fn save(&mut self, out: &mut Vec<u8>) {
        self.put(out, false);
    }

    /// Smaller and quicker, without its `memory`.
    pub fn mark(&mut self, out: &mut Vec<u8>) {
        self.put(out, true);
    }

    fn put(&mut self, out: &mut Vec<u8>, places: bool) {
        let mut k = Keeper::Out(core::mem::take(out));
        self.keep(&mut k, places);
        if let Keeper::Out(done) = k {
            *out = done;
        }
    }

    /// The same machine as it was then. `None`: that is no state of one.
    pub fn restored(&self, state: &[u8]) -> Option<Self> {
        let mut new = self.clone();
        new.take(state, false).then_some(new)
    }

    /// Back to a mark; what `memory` was then comes after that. False: it is none, and this is no machine any more.
    pub fn back_to(&mut self, mark: &[u8]) -> bool {
        self.take(mark, true)
    }

    fn take(&mut self, state: &[u8], places: bool) -> bool {
        let mut k = Keeper::In { rest: state, bad: false };
        self.keep(&mut k, places);
        self.board.sound.follow();
        matches!(k, Keeper::In { rest: [], bad: false })
    }
}
