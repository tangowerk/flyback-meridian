//! A Super Nintendo (Super Famicom). The processor, the memories with their speeds and the sound run cycle by cycle; the picture is made from the registers as they are when the
//! beam is at each dot. Everything is written from what others have found out and published about the console: fullsnes, anomie's documents and the SNESdev wiki.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod apu;
mod board;
pub mod cart;
mod chips;
pub mod cpu;
mod draw;
mod dsp;
pub mod pad;
mod ppu;
pub mod spc;
mod state;

use alloc::{string::String, vec::Vec};

use board::{Board, NEVER};
use cart::Cart;
use cpu::{Bus, Cause, Cpu};
use pad::Device;
use state::{Keep, Keeper};

/// The picture: always 512 dots, of which most games use each twice, and as many lines as there can be. One of 224 lines is in the middle.
pub const WIDTH: usize = 512;
pub const HEIGHT: usize = 240;

/// Samples of sound in a second.
pub const SOUND: u32 = 32_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    #[default]
    Ntsc,
    Pal,
}

impl Region {
    /// Clocks of the console in so many seconds.
    pub fn clock(self) -> (u32, u32) {
        match self {
            Region::Ntsc => (236_250_000, 11),
            Region::Pal => (21_281_370, 1),
        }
    }

    fn lines(self) -> u16 {
        match self {
            Region::Ntsc => 262,
            Region::Pal => 312,
        }
    }

    /// How long a picture takes: so many ticks of a clock. `interlaced`: half a line longer, or one that every second picture hasn't.
    pub fn picture(self, interlaced: bool) -> (u32, u32) {
        match (self, interlaced) {
            // One line is four clocks shorter in every second picture.
            (Region::Ntsc, false) => (357_366 * 11 / 2, 118_125_000),
            (Region::Ntsc, true) => (525 * 1364 * 11 / 4, 118_125_000 / 2),
            (Region::Pal, false) => (312 * 1364, 21_281_370),
            // One line is four clocks longer.
            (Region::Pal, true) => ((625 * 1364 + 4) / 2, 21_281_370),
        }
    }

    /// Cycles of the SPC700, 1,024,000 a second, in so many clocks.
    fn sound_speed(self) -> (u64, u64) {
        match self {
            Region::Ntsc => (5632, 118_125),
            Region::Pal => (102_400, 2_128_137),
        }
    }
}

#[derive(Clone)]
pub struct Snes {
    cpu: Cpu,
    board: Board,
    region: Region,
}

impl Snes {
    /// `region`: `None` as the cartridge says.
    pub fn new(file: &[u8], region: Option<Region>) -> Result<Snes, String> {
        let cart = Cart::new(file)?;
        let region = region.unwrap_or(cart.header.region);
        let mut snes = Snes { cpu: Cpu::default(), board: Board::new(cart, region), region };
        snes.cpu.reset(&mut snes.board);
        Ok(snes)
    }

    pub fn reset(&mut self) {
        self.board.reset();
        self.cpu.reset(&mut self.board);
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn cart(&mut self) -> &mut Cart {
        &mut self.board.cart
    }

    /// What is plugged in, and what somebody does with it.
    pub fn hold(&mut self, devices: [Device; 2]) {
        self.board.ports.0.iter_mut().zip(devices).for_each(|(port, device)| port.set(device));
    }

    /// Whether anybody will see the next pictures: otherwise they aren't made.
    pub fn show(&mut self, wanted: bool) {
        self.board.ppu.wanted = wanted;
    }

    /// Runs until the last line of a picture is over. What was held before counts in the next one.
    pub fn run_picture(&mut self) {
        self.board.picture_over = false;
        // Whatever a program does to the counters, nobody waits for longer than a few pictures.
        let most = self.board.now + 2_000_000;
        while !self.board.picture_over && self.board.now < most {
            self.one_instruction();
        }
        self.board.apu.run(self.board.now);
    }

    /// Or an interrupt, or a moment of waiting.
    #[inline(always)]
    pub fn one_instruction(&mut self) {
        let (cpu, board) = (&mut self.cpu, &mut self.board);
        if cpu.waits | cpu.stopped {
            // Interrupts end it, also one that isn't allowed.
            if !cpu.stopped && (board.nmi_at != NEVER || board.irq_at != NEVER) {
                cpu.waits = false;
                cpu.i_then = cpu.i;
                // What woke it up comes before its next instruction.
                board.idle();
                board.idle();
            } else {
                return board.wait();
            }
        }
        if board.nmi_at <= board.last {
            board.nmi_at = NEVER;
            cpu.interrupt(board, Cause::Nmi);
        } else if board.irq_at <= board.last && !cpu.i_then {
            cpu.interrupt(board, Cause::Irq);
        } else {
            cpu.step(board);
        }
    }

    /// The sound since it was taken the last time, `SOUND` samples a second.
    pub fn sound(&mut self) -> &mut Vec<[i16; 2]> {
        self.board.apu.sound()
    }

    /// Line `y` of `HEIGHT` as 0x00RRGGBB, `WIDTH` dots.
    pub fn line(&self, y: usize, out: &mut [u32]) {
        self.board.ppu.line(y, out);
    }

    /// Whether the last picture was one of two that belong together, whether it was the second one, and how many lines the program shows.
    pub fn shown(&self) -> (bool, bool, u16) {
        self.board.ppu.shown
    }

    /// How loud the eight voices are, of 128.
    pub fn voices(&self) -> [u8; 8] {
        self.board.apu.levels()
    }

    pub fn peek(&self, at: u32) -> u8 {
        self.board.peek(at)
    }

    /// Only into memory.
    pub fn poke(&mut self, at: u32, value: u8) {
        self.board.poke(at, value);
    }

    pub fn cpu(&mut self) -> &mut Cpu {
        &mut self.cpu
    }

    /// Brings the sound up to now, to look at it.
    pub fn peek_ports(&mut self) {
        self.board.apu.run(self.board.now);
    }

    /// Clocks since it was switched on.
    pub fn now(&self) -> u64 {
        self.board.now
    }

    /// The processor of the sound.
    pub fn sound_cpu(&mut self) -> &mut spc::Spc {
        self.board.apu.spc()
    }

    pub fn vram(&mut self) -> &mut [u8] {
        &mut self.board.ppu.vram[..]
    }

    pub fn colours(&mut self) -> &mut [u16; 256] {
        &mut self.board.ppu.cgram
    }

    pub fn objects(&mut self) -> &mut [u8; 544] {
        &mut self.board.ppu.oam
    }

    pub fn sound_ram(&mut self) -> &mut [u8] {
        &mut self.board.apu.ram()[..]
    }

    fn keep(&mut self, k: &mut Keeper) {
        self.cpu.keep(k);
        k.bytes(&mut self.board.cart.ram);
        self.board.keep(k);
    }

    /// Everything but the ROM. No sum and no version: whoever keeps it adds these.
    pub fn save(&mut self) -> Vec<u8> {
        let mut k = Keeper::Out(Vec::with_capacity(300 << 10));
        self.keep(&mut k);
        match k {
            Keeper::Out(out) => out,
            Keeper::In { .. } => Vec::new(),
        }
    }

    /// The same machine as it was when `state` was made; `None` if it isn't one.
    pub fn restored(&self, state: &[u8]) -> Option<Snes> {
        let mut new = self.clone();
        let mut k = Keeper::In { rest: state, bad: false };
        new.keep(&mut k);
        let Keeper::In { rest: [], bad: false } = k else { return None };
        new.board.map();
        new.board.is_sound().then_some(new)
    }
}
