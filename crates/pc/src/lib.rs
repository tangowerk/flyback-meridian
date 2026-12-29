//! An IBM PC of about 1993: a 486 (`crates/pc486`), 16 MB, VGA, one hard disk, keyboard and mouse. Plain computation: no clock, no files; the
//! same input always gives the same.
//!
//! The processor's instructions are the only clock. [`Speed`] says how many of them make a tick of the timer chip, and all other times
//! follow from it. Ports and the memory of the graphics card let the processor wait, as the slow bus of a PC does: such an access costs as
//! much time as many instructions, there and here, and so no program can ask for more work than was reckoned with.
//!
//! The machine starts with two free ROMs (`bios/`, SeaBIOS) from the disk, whose sectors its owner brings: [`Pc::asked`], [`Pc::answer`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
mod clock;
mod disk;
mod dma;
mod draw;
mod interrupts;
mod keyboard;
mod timer;
mod vga;

use alloc::vec::Vec;

use luneo_beam_pc486::Cpu;
use luneo_beam_pc486::keep::{Keep, Keeper};

pub use board::Board;
pub use clock::Date;
pub use disk::{Asked, SECTOR};
pub use draw::{HEIGHT, WIDTH};

static BIOS: &[u8] = include_bytes!("../bios/bios.bin");
static VGA_BIOS: &[u8] = include_bytes!("../bios/vgabios.bin");

/// Instructions for one tick of the timer chip: this times 1.193 is the speed in million instructions a second. A 486 DX2/66 does some 30 to 50.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Speed(pub u32);

impl Speed {
    pub const FULL: Speed = Speed(46);

    /// Instructions a second.
    pub fn rate(self) -> u64 {
        self.0 as u64 * timer::RATE as u64
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub speed: Speed,
    pub memory_mb: u32,
    /// Of the disk; 0: there is none.
    pub sectors: u32,
    /// Pictures of the VGA in 1000 seconds, whatever its registers say.
    pub pictures: u32,
    pub date: Date,
}

impl Default for Config {
    fn default() -> Self {
        Self { speed: Speed::FULL, memory_mb: 16, sectors: 0, pictures: 60_000, date: Date { year: 1994, month: 1, day: 1, hour: 12, minute: 0, second: 0 } }
    }
}

/// Where the last 128 KB below 1 MB are, which the BIOS writes to.
const TOP: usize = 0xE_0000;
/// At the end of all addresses: 64 KB for the graphics card, 128 KB for the BIOS.
const ROMS: usize = 192 << 10;

#[derive(Clone)]
pub struct Pc {
    pub cpu: Cpu<Board>,
}

impl Pc {
    pub fn new(config: &Config) -> Self {
        let size = (config.memory_mb.clamp(1, 64) as usize) << 20;
        // RAM; the row of mode 13h lies in it, where programs see it. Then the planes and the ROMs as nobody can change them: the BIOS
        // takes the one of the graphics card from there.
        let mut mem: Vec<u8> = luneo_beam_pc486::memory(size + vga::SIZE + ROMS);
        let rom = size + vga::SIZE;
        mem[rom..rom + VGA_BIOS.len()].copy_from_slice(VGA_BIOS);
        mem[rom + ROMS - BIOS.len()..].copy_from_slice(BIOS);
        mem[TOP..TOP + BIOS.len()].copy_from_slice(BIOS);
        Self { cpu: Cpu::new(Board::new(config, size), mem) }
    }

    /// Up to the end of the picture of the VGA that runs, which is complete then. False: the disk is needed first ([`Pc::asked`]).
    pub fn run(&mut self) -> bool {
        let end = self.cpu.bus.vga.origin + self.cpu.bus.vga.period;
        loop {
            self.look();
            if self.cpu.bus.disk.asked().is_some() {
                return false;
            }
            if self.cpu.count >= end {
                self.cpu.bus.vga.finish(&self.cpu.mem);
                return true;
            }
            let until = self.cpu.bus.next(self.cpu.count).min(end);
            self.cpu.run(until);
        }
    }

    /// Between two pieces of work of the processor: what its writes have changed around it, and who wants to interrupt it.
    fn look(&mut self) {
        let cpu = &mut self.cpu;
        if cpu.shut_down || cpu.bus.take_reset() {
            // Programs of the 286 leave protected mode this way: the memory stays, and the BIOS finds out.
            cpu.reset();
        }
        if cpu.bus.vga.changed && cpu.bus.vga.settle(&mut cpu.mem) {
            cpu.remap();
        }
        cpu.set_a20(cpu.bus.a20());
        cpu.bus.advance(cpu.count, core::mem::take(&mut cpu.fpu_error));
        cpu.intr = cpu.bus.interrupts.wanted();
    }

    /// The whole machine but for its ROMs and the sectors of its disk.
    pub fn save(&mut self) -> Vec<u8> {
        let mut k = Keeper::writer();
        self.keep(&mut k);
        k.written()
    }

    fn keep(&mut self, k: &mut Keeper) {
        self.cpu.keep_state(k);
        self.cpu.bus.keep(k);
        let end = self.cpu.mem.len() - ROMS;
        k.memory(&mut self.cpu.mem[..end]);
    }

    /// The one that was saved, if this one is of the same kind. `None`: that isn't one, or a damaged one.
    pub fn restored(&self, state: &[u8]) -> Option<Self> {
        let mut new = self.clone();
        let mut k = Keeper::reader(state);
        new.keep(&mut k);
        let (old, now) = (&self.cpu.bus, &new.cpu.bus);
        let fits = old.speed == now.speed && old.ram == now.ram && old.disk.sectors == now.disk.sectors && old.has_disk == now.has_disk && now.vga.is_possible();
        (k.is_done() && fits).then_some(new)
    }

    /// What of the disk is needed.
    pub fn asked(&self) -> Option<&Asked> {
        self.cpu.bus.disk.asked()
    }

    /// The sectors, or for a write anything; `None` if it failed.
    pub fn answer(&mut self, data: Option<&[u8]>) {
        let now = self.cpu.bus.micros(self.cpu.count);
        self.cpu.bus.disk.answer(data, now);
    }

    /// By its USB usage.
    pub fn key(&mut self, usage: u8, down: bool) {
        let now = self.cpu.bus.micros(self.cpu.count);
        self.cpu.bus.keyboard.key(usage, down, now);
    }

    /// How far it was moved, y grows downwards; buttons: 1 left, 2 right, 4 in the middle.
    pub fn mouse(&mut self, x: i32, y: i32, buttons: u8) {
        self.cpu.bus.keyboard.mouse(x, y, buttons);
    }

    /// Width and height of the last complete picture, and its pixels as 0x00RRGGBB.
    pub fn picture(&self) -> (usize, usize, &[u32]) {
        let p = &self.cpu.bus.vga.picture;
        (p.width, p.height, &p.pixels[..p.width * p.height])
    }

    /// The letter at this place of the text screen, which begins at B8000h.
    pub fn letter(&self, at: usize) -> u8 {
        self.cpu.bus.vga.shown(&self.cpu.mem, at as u32 & !1) as u8
    }

    /// What the BIOS says about itself, if somebody wanted to know.
    pub fn listen(&mut self) -> &mut Option<Vec<u8>> {
        &mut self.cpu.bus.said
    }
}
