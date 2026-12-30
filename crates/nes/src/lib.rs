//! A NES, exact to the cycle: every access of the processor is one, and picture, sound and cartridge are never further than what it can see of
//! them. Plain computation: no clock, no files, nothing unsafe.
//!
//! [`cpu`] has the instructions, [`ppu`] the picture, [`apu`] the voices, [`cart`] and `boards` the cartridges. They run only when they are asked
//! for something or when something of theirs is due (`Nes::event`), then all at once up to that cycle: what comes out is the same as if
//! they had run with every cycle.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod apu;
mod boards;
pub mod cart;
pub mod cpu;
mod extra;
pub mod palette;
pub mod ppu;
mod sound;
mod state;

use alloc::{string::String, vec::Vec};

use apu::Apu;
use cart::Cart;
use cpu::Cpu;
use ppu::Ppu;
use state::{Keep, Keeper, kept};

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;

/// Which console.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Region {
    /// Of America and Japan.
    #[default]
    Ntsc,
    /// Of Europe.
    Pal,
    /// Copies of the Famicom for countries with PAL: games for 60 Hz run on them.
    Dendy,
}

impl Region {
    /// Master clocks in a cycle of the processor, and in a dot.
    fn clocks(self) -> (u32, u32) {
        match self {
            Region::Ntsc => (12, 4),
            Region::Pal => (16, 5),
            Region::Dendy => (15, 5),
        }
    }

    /// Cycles of the processor: so many in so many seconds.
    pub fn speed(self) -> (u32, u32) {
        match self {
            Region::Ntsc => (19_687_500, 11),
            Region::Pal => (53_203_425, 32),
            Region::Dendy => (53_203_425, 30),
        }
    }

    /// A picture lasts so many of so many ticks a second. With NTSC every other one is a dot shorter, here all are half a dot.
    pub fn picture(self) -> (u32, u32) {
        match self {
            Region::Ntsc => (178_683, 10_738_636),
            _ => (212_784, 10_640_685),
        }
    }
}

/// How the console is made, and how it is seen and heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub region: Region,
    /// The sound of the Japanese console, which has more low notes.
    pub famicom: bool,
    /// All sprites are drawn, not only eight in a line.
    pub all_sprites: bool,
}

/// Buttons of a controller, in the order in which it tells them.
pub mod buttons {
    pub const A: u8 = 1;
    pub const B: u8 = 2;
    pub const SELECT: u8 = 4;
    pub const START: u8 = 8;
    pub const UP: u8 = 16;
    pub const DOWN: u8 = 32;
    pub const LEFT: u8 = 64;
    pub const RIGHT: u8 = 128;
}

/// What the processor knows of the interrupt lines: it looks at the end of every cycle, and acts on what it saw one cycle before the last.
#[derive(Clone, Default)]
pub(crate) struct Lines {
    /// The line of the picture unit when it was looked at last: only its rise counts.
    nmi_was: bool,
    pub nmi_due: bool,
    pub nmi_before: bool,
    /// Somebody wants an interrupt.
    irq: bool,
    pub irq_now: bool,
    pub irq_before: bool,
}
kept!(Lines { nmi_was nmi_due nmi_before irq irq_now irq_before });

#[derive(Clone, Default)]
struct Pads {
    held: [u8; 2],
    left: [u8; 2],
    /// What each said last.
    bit: [u8; 2],
    strobe: bool,
    /// The cycle in which each was read last: two reads in a row are one for it.
    read_at: [u64; 2],
    /// The same of the picture unit's memory.
    memory_at: u64,
}
kept!(Pads { held left bit strobe read_at memory_at });

/// A light gun in the socket of the second controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gun {
    /// The dot that it points to.
    pub at: (u8, u8),
    pub pulled: bool,
}

#[derive(Clone)]
pub struct Nes {
    /// Not in a state: whoever holds it says so before every picture.
    pub gun: Option<Gun>,
    pub cpu: Cpu,
    pub ppu: Ppu,
    pub apu: Apu,
    pub cart: Cart,
    pub(crate) lines: Lines,
    pub ram: [u8; 0x800],
    pads: Pads,
    /// Cycles of the processor since it was switched on, and master clocks.
    pub cycle: u64,
    clock: u64,
    /// The clock at which somebody has to run although nobody asks.
    event: u64,
    /// What was last on the data lines.
    bus: u8,
    /// The page that is to be copied to the sprites.
    sprites: Option<u8>,
    /// The processor has to stop at its next read: for the sprites, or for a sample.
    stops: bool,
    config: Config,
    /// Master clocks of a cycle, and those before a read and a write take place.
    div: u64,
    before: [u64; 2],
}

impl Nes {
    /// Switches it on with the cartridge of this file. `Err`: why not, in words.
    pub fn new(file: &[u8], config: Config) -> Result<Nes, String> {
        let cart = Cart::new(file)?;
        let (div, dot) = config.region.clocks();
        let (pause, last) = match config.region {
            Region::Ntsc => (241, 261),
            Region::Pal => (241, 311),
            Region::Dendy => (291, 311),
        };
        let mut ppu = Ppu::new(dot, pause, last, config.region == Region::Ntsc);
        ppu.all_sprites = config.all_sprites;
        let half = div as u64 / 2;
        let mut nes = Nes {
            gun: None,
            cpu: Cpu::new(), ppu, apu: Apu::new(config.region, config.famicom), cart, lines: Lines::default(), ram: [0; 0x800], pads: Pads::default(), cycle: 0, clock: 0, event: 0, bus: 0,
            sprites: None, stops: false, config, div: div as u64, before: [half - 1, half + 1],
        };
        nes.start();
        Ok(nes)
    }

    /// What the processor does before its first instruction.
    fn start(&mut self) {
        for _ in 0..5 {
            self.read(self.cpu.pc);
        }
        let low = self.read(0xFFFC);
        self.cpu.pc = u16::from_le_bytes([low, self.read(0xFFFD)]);
        self.lines = Lines { nmi_was: self.ppu.nmi, ..Lines::default() };
    }

    /// The button on the console. The memory stays.
    pub fn reset(&mut self) {
        self.cpu.s = self.cpu.s.wrapping_sub(3);
        (self.cpu.i, self.cpu.jammed) = (true, false);
        self.ppu.run(self.clock - 1, &mut self.cart);
        self.ppu.reset();
        self.apu.reset(self.cycle);
        self.sprites = None;
        self.settle();
        self.start();
    }

    pub fn config(&self) -> Config {
        self.config
    }

    /// More than eight sprites in a line are drawn. Nothing in the machine depends on it.
    pub fn draw_all_sprites(&mut self, all: bool) {
        (self.config.all_sprites, self.ppu.all_sprites) = (all, all);
    }

    /// What both players hold from now on.
    pub fn hold(&mut self, held: [u8; 2]) {
        self.pads.held = held;
    }

    /// Samples a second; 0: no sound, which is faster. The same rate again changes nothing.
    pub fn set_sound_rate(&mut self, rate: u32) {
        if self.apu.sound.rate() != rate {
            let (clock, per) = self.config.region.speed();
            self.apu.run(self.cycle);
            self.cart.extra.run(self.cycle, &mut self.apu.sound);
            self.apu.sound.set_rate(rate, clock, per, self.cycle);
        }
    }

    /// Up to the end of the next picture, which is in [`Ppu::frame`] then. Its sound comes behind what is in `sound`.
    pub fn run_picture(&mut self, sound: &mut Vec<[i16; 2]>) {
        let now = self.ppu.pictures;
        while self.ppu.pictures == now {
            self.step();
        }
        self.apu.run(self.cycle);
        self.cart.clock_to(self.cycle);
        self.cart.extra.run(self.cycle, &mut self.apu.sound);
        let begin = sound.len();
        self.apu.take(self.cycle, sound);
        if now == 0 {
            // The first one began at its top, not in the pause before it.
            let (ticks, clock) = self.config.region.picture();
            let whole = (ticks as u64 * self.apu.sound.rate() as u64 / clock as u64) as usize;
            sound.splice(begin..begin, core::iter::repeat_n([0; 2], whole.saturating_sub(sound.len() - begin)));
        }
        self.settle();
    }

    /// For comparing with logs of other machines.
    pub fn one_instruction(&mut self) {
        self.step();
    }

    // The bus. A cycle has a part before the access and one behind it.

    #[inline(always)]
    fn begin(&mut self, write: bool) {
        self.cycle += 1;
        self.clock += self.before[write as usize];
        if self.clock >= self.event {
            self.happen();
        }
    }

    #[inline(always)]
    fn end(&mut self, write: bool) {
        self.clock += self.div - self.before[write as usize];
        if self.clock >= self.event {
            self.happen();
        }
        let lines = &mut self.lines;
        lines.nmi_before = lines.nmi_due;
        if self.ppu.nmi != lines.nmi_was {
            lines.nmi_was = self.ppu.nmi;
            lines.nmi_due |= self.ppu.nmi;
        }
        lines.irq_before = lines.irq_now;
        lines.irq_now = lines.irq && !self.cpu.i;
    }

    #[inline(always)]
    pub(crate) fn read(&mut self, at: u16) -> u8 {
        if self.stops {
            self.stop(at);
        }
        self.begin(false);
        let value = self.look(at);
        self.end(false);
        value
    }

    /// The same as [`Nes::read`], for the many places in the processor's instructions: `step` has to fit into the cache for code.
    #[inline(never)]
    pub(crate) fn read_apart(&mut self, at: u16) -> u8 {
        self.read(at)
    }

    /// Not inline, as it is in a hundred places: with it `step` was larger than the processor's cache for code.
    #[inline(never)]
    pub(crate) fn write(&mut self, at: u16, value: u8) {
        self.begin(true);
        self.bus = value;
        if at < 0x2000 { self.ram[at as usize & 0x7FF] = value } else { self.store(at, value) }
        self.end(true);
    }

    /// Something is due.
    #[cold]
    #[inline(never)]
    fn happen(&mut self) {
        self.ppu.run(self.clock - 1, &mut self.cart);
        if self.apu.next() <= self.cycle {
            self.apu.run(self.cycle);
        }
        if self.cart.next() <= self.cycle {
            self.cart.clock_to(self.cycle);
        }
        self.settle();
    }

    /// After anything that may have changed what is due.
    fn settle(&mut self) {
        self.lines.irq = self.apu.irq() || self.cart.irq;
        self.stops = self.sprites.is_some() || self.apu.wants(self.cycle);
        // The picture unit is always one clock behind.
        let cycle = self.apu.next().max(self.cycle + 1).min(self.cart.next().max(self.cycle + 1));
        self.event = (self.ppu.next(&self.cart) + 1).min((cycle - 1).saturating_mul(self.div).saturating_add(1));
    }

    #[inline(always)]
    fn look(&mut self, at: u16) -> u8 {
        let value = match at >> 13 {
            0 => self.ram[at as usize & 0x7FF],
            1 | 2 => return self.look_at_chips(at),
            _ => self.cart.read(at).unwrap_or(self.bus),
        };
        self.bus = value;
        if at >= 0xFF80 && self.cart.header.mapper == 234 {
            self.ppu.run(self.clock - 1, &mut self.cart);
            self.cart.saw(at, value);
        }
        value
    }

    #[inline(never)]
    fn look_at_chips(&mut self, at: u16) -> u8 {
        if at < 0x4000 {
            self.ppu.run(self.clock - 1, &mut self.cart);
            // Two reads of the memory in a row are one for it.
            let memory = at & 7 == 7;
            if !memory || self.pads.memory_at + 1 != self.cycle {
                self.bus = self.ppu.read(at, &mut self.cart);
            }
            if memory {
                self.pads.memory_at = self.cycle;
            }
            self.settle();
            return self.bus;
        }
        match at {
            // It doesn't come over the lines outside of the chip.
            0x4015 => {
                let value = self.apu.read_status(self.cycle) | self.bus & 0x20;
                self.settle();
                return value;
            }
            0x4017 if let Some(gun) = self.gun => {
                let dark = !self.is_bright(gun.at);
                self.bus = self.bus & 0xE0 | (dark as u8) << 3 | (gun.pulled as u8) << 4;
            }
            0x4016 | 0x4017 => {
                let (i, pads) = (at as usize & 1, &mut self.pads);
                if pads.strobe {
                    pads.left[i] = pads.held[i];
                }
                if pads.read_at[i] + 1 != self.cycle {
                    pads.bit[i] = pads.left[i] & 1;
                    pads.left[i] = pads.left[i] >> 1 | 0x80;
                }
                pads.read_at[i] = self.cycle;
                self.bus = self.bus & 0xE0 | pads.bit[i];
            }
            0x4000..=0x401F => {}
            _ => {
                if let Some(value) = self.cart.read_register(at, self.cycle) {
                    self.bus = value;
                }
                self.settle();
            }
        }
        self.bus
    }

    #[inline(never)]
    fn store(&mut self, at: u16, value: u8) {
        match at {
            0x2000..=0x3FFF => {
                self.ppu.run(self.clock - 1, &mut self.cart);
                self.ppu.write(at, value, &mut self.cart);
            }
            0x4014 => self.sprites = Some(value),
            0x4016 => {
                self.pads.strobe = value & 1 != 0;
                if self.pads.strobe {
                    self.pads.left = self.pads.held;
                }
            }
            0x4000..=0x4017 => self.apu.write(at, value, self.cycle),
            0x4018..=0x401F => return,
            _ => {
                if at >= 0x6000 && self.cart.store(at, value) {
                    return;
                }
                self.ppu.run(self.clock - 1, &mut self.cart);
                self.cart.extra.run(self.cycle, &mut self.apu.sound);
                self.cart.write(at, value, self.cycle);
            }
        }
        self.settle();
    }

    /// Whether the beam has just drawn something bright there: what the gun sees glows for about twenty lines.
    fn is_bright(&mut self, (x, y): (u8, u8)) -> bool {
        self.ppu.run(self.clock - 1, &mut self.cart);
        let now = self.ppu.line as usize * 341 + self.ppu.dot as usize;
        let near = |at: u8, end: usize| (at as usize).saturating_sub(2)..(at as usize + 3).min(end);
        near(y, HEIGHT).any(|y| {
            near(x, WIDTH).any(|x| {
                let drawn = y * 341 + x + 1;
                let colour = self.ppu.frame[y * WIDTH + x] & 0x3F;
                (drawn..drawn + 20 * 341).contains(&now) && (colour >= 0x20 && colour & 15 < 13 || colour == 0x10)
            })
        })
    }

    /// The processor stands still at a read, which it does again and again, while the sprites are copied or a byte of a sample is fetched.
    #[inline(never)]
    fn stop(&mut self, at: u16) {
        let mut sample = self.apu.wants(self.cycle);
        // Cycles until its address may be on the bus: one to stop, one for nothing.
        let mut wait = 1;
        let again = |nes: &mut Nes| {
            // But these all count.
            nes.pads.memory_at = 0;
            nes.begin(false);
            nes.look(at);
            nes.end(false);
        };
        again(self);
        let (page, mut done, mut byte) = (self.sprites.take(), 0u16, 0);
        let mut left = if page.is_some() { 512 } else { 0 };
        loop {
            if !sample && self.apu.wants(self.cycle) {
                (sample, wait) = (true, 2);
            }
            if !sample && left == 0 {
                break;
            }
            // Memory can be read in every other cycle, and written in those between.
            let reads = self.cycle & 1 == 0;
            let waited = wait > 0;
            if reads && sample && !waited {
                self.begin(false);
                let byte = self.look(self.apu.wanted());
                self.apu.give(byte, self.cycle);
                sample = false;
                self.settle();
                self.end(false);
            } else if reads && left > 0 {
                self.begin(false);
                byte = self.look((page.unwrap_or(0) as u16) << 8 | done >> 1);
                (done, left) = (done + 1, left - 1);
                self.end(false);
            } else if !reads && done & 1 != 0 {
                self.begin(true);
                self.bus = byte;
                self.store(0x2004, byte);
                (done, left) = (done + 1, left - 1);
                self.end(true);
            } else {
                again(self);
            }
            if waited && sample {
                wait -= 1;
            }
        }
        self.settle();
    }

    // From outside.

    /// What the processor would read there. Looking changes nothing: from the chips nothing comes.
    pub fn peek(&self, at: u16) -> u8 {
        match at {
            0..=0x1FFF => self.ram[at as usize & 0x7FF],
            0x6000.. => self.cart.read(at).unwrap_or(0),
            _ => 0,
        }
    }

    /// Writes as the processor would, but without a cycle.
    pub fn poke(&mut self, at: u16, value: u8) {
        if at < 0x2000 { self.ram[at as usize & 0x7FF] = value } else { self.store(at, value) }
    }

    /// Everything but what is in the cartridge's ROMs, and the last picture.
    pub fn save(&self) -> Vec<u8> {
        let mut k = Keeper::Out(Vec::with_capacity(64 << 10));
        // It is read only here, but both ways are one.
        self.clone().keep(&mut k);
        let Keeper::Out(out) = k else { unreachable!() };
        out
    }

    /// The same machine as it was then. `None`: it isn't one, or of another cartridge or console.
    pub fn restored(&self, state: &[u8]) -> Option<Nes> {
        let mut k = Keeper::In { rest: state, bad: false };
        let mut new = self.clone();
        new.keep(&mut k);
        matches!(k, Keeper::In { rest: [], bad: false }).then_some(new)
    }
}

impl Keep for Nes {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { gun: _, cpu, ppu, apu, cart, lines, ram, pads, cycle, clock, event: _, bus, sprites, stops: _, config: _, div, before: _ } = self;
        k.bytes(ram);
        cycle.keep(k);
        clock.keep(k);
        // They follow each other closely, else one would run for hours to reach the other.
        k.refuse_if(*clock > 1 << 60 || cycle.checked_mul(*div) != Some(*clock));
        if matches!(k, Keeper::In { bad: true, .. }) {
            return;
        }
        cpu.keep(k);
        cart.keep(k);
        ppu.keep(k);
        apu.keep(k);
        lines.keep(k);
        pads.keep(k);
        bus.keep(k);
        let mut page = sprites.map_or(0, |p| p as u16 | 0x100);
        page.keep(k);
        *sprites = (page & 0x100 != 0).then_some(page as u8);
        k.refuse_if(ppu.time.abs_diff(*clock) > 1 << 20 || apu.is_far(*cycle) || cart.is_far(*cycle));
        let (clock, per) = self.config.region.speed();
        self.apu.sound.follow(clock, per);
        if !matches!(k, Keeper::In { bad: true, .. }) {
            self.settle();
        }
    }
}
