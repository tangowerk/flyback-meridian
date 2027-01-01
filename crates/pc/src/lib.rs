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
mod high;
mod interrupts;
mod keyboard;
mod serial;
mod sound;
mod timer;
mod vga;
mod voice;

use alloc::{boxed::Box, vec::Vec};

use lz4_flex::block::decompress_into;
use flyback_pc486::Cpu;
use flyback_pc486::keep::{Keep, Keeper};

pub use board::Board;
pub use clock::Date;
pub use disk::{Asked, SECTOR};
pub use serial::Serial;
pub use sound::Event;
pub use draw::{HEIGHT, WIDTH};
pub use voice::Voice;

/// Packed (build.rs), and how long they are.
static BIOS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bios.bin"));
const BIOS_LEN: usize = include_bytes!("../bios/bios.bin").len();
static VGA_BIOS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vgabios.bin"));
const VGA_BIOS_LEN: usize = include_bytes!("../bios/vgabios.bin").len();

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
    /// COM1 with a modem.
    pub modem: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { speed: Speed::FULL, memory_mb: 16, sectors: 0, pictures: 60_000, date: Date { year: 1994, month: 1, day: 1, hour: 12, minute: 0, second: 0 }, modem: false }
    }
}

/// Where the last 128 KB below 1 MB are, which the BIOS writes to.
const TOP: usize = 0xE_0000;
/// At the end of all addresses: 64 KB for the graphics card, 128 KB for the BIOS.
const ROMS: usize = 192 << 10;

#[derive(Clone)]
pub struct Pc {
    pub cpu: Cpu<Board>,
    pub voice: Voice,
    /// How often it has started again by itself since it is there, a program or a key having wanted it.
    pub restarts: u32,
}

impl Pc {
    pub fn new(config: &Config) -> Self {
        // RAM; the row of mode 13h lies in it, where programs see it. Then the planes and the ROMs as nobody can change them: the BIOS
        // takes the one of the graphics card from there.
        let mem = flyback_pc486::memory(Self::ram(config) + high::MEMORY + ROMS);
        Self::with(config, mem)
    }

    fn ram(config: &Config) -> usize {
        (config.memory_mb.clamp(1, 64) as usize) << 20
    }

    /// The memory is all zero.
    fn with(config: &Config, mut mem: Vec<u8>) -> Self {
        let size = Self::ram(config);
        let rom = size + high::MEMORY;
        let unpack = |packed, to: &mut [u8]| assert_eq!(decompress_into(packed, to).ok(), Some(to.len()), "a ROM that build.rs has packed");
        unpack(VGA_BIOS, &mut mem[rom..rom + VGA_BIOS_LEN]);
        unpack(BIOS, &mut mem[rom + ROMS - BIOS_LEN..]);
        mem.copy_within(rom + ROMS - BIOS_LEN.., TOP);
        Self { cpu: Cpu::new(Board::new(config, size), mem), voice: Voice::new(), restarts: 0 }
    }

    /// Off and on again, perhaps with another disk, in the same memory.
    pub fn start_again(&mut self, config: &Config) {
        // All of the old one goes before the new one comes, or the memory is in pieces afterwards, and a state finds no room.
        let (mut mem, zone) = self.cpu.take_apart();
        self.cpu.bus.vga.picture.give_back();
        mem.fill(0);
        // Nothing the first time but a little less or more.
        mem.resize(Self::ram(config) + high::MEMORY + ROMS, 0);
        *self = Self::with(config, mem);
        if let Some(zone) = zone {
            self.cpu.translate_into(zone);
        }
    }

    /// Up to the end of the picture of the VGA that runs, which is complete then. False: the disk is needed first ([`Pc::asked`]).
    pub fn run(&mut self) -> bool {
        self.run_to(self.cpu.bus.vga.origin + self.cpu.bus.vga.period, false)
    }

    /// Up to this number of instructions, whatever the picture does. `patient`: also while the disk waits for its answer.
    pub fn run_to(&mut self, end: u64, patient: bool) -> bool {
        loop {
            self.look();
            if !patient && self.cpu.bus.disk.asked().is_some() {
                return false;
            }
            let vga = &mut self.cpu.bus.vga;
            let complete = vga.origin + vga.period;
            if self.cpu.count >= complete {
                vga.finish(&self.cpu.mem);
            }
            if self.cpu.count >= end {
                return true;
            }
            let until = self.cpu.bus.next(self.cpu.count).min(end).min(self.cpu.bus.vga.origin + self.cpu.bus.vga.period);
            self.cpu.run(until);
        }
    }

    /// Between two pieces of work of the processor: what its writes have changed around it, and who wants to interrupt it.
    fn look(&mut self) {
        let cpu = &mut self.cpu;
        if cpu.shut_down || cpu.bus.take_reset() {
            // Programs of the 286 leave protected mode this way: the memory stays, and the BIOS finds out by what they have left in the clock.
            let anew = cpu.bus.clock.memory[clock::SHUTDOWN] == 0;
            self.restarts = self.restarts.wrapping_add(anew as u32);
            cpu.reset();
            if anew {
                // The BIOS of a real one counts its memory then, and nothing is left in it. Drivers for the memory above 1 MB look there whether
                // another one has it already.
                let end = cpu.mem.len() - ROMS - high::MEMORY;
                cpu.mem[1 << 20..end].fill(0);
            }
        }
        if cpu.bus.vga.changed && cpu.bus.vga.settle(&mut cpu.mem) {
            cpu.remap();
        }
        cpu.set_a20(cpu.bus.a20());
        cpu.bus.advance(&cpu.mem, cpu.count, core::mem::take(&mut cpu.fpu_error));
        cpu.intr = cpu.bus.interrupts.wanted();
    }

    /// Whether its state has what belongs to large pictures. One that has never shown any is as it was before there were such.
    pub fn is_high(&self) -> bool {
        self.cpu.bus.vga.high.used
    }

    /// Of its memory, what is in a state.
    fn kept(&self, high: bool) -> usize {
        self.cpu.mem.len() - ROMS - high::MEMORY + if high { high::MEMORY } else { vga::SIZE }
    }

    /// The whole machine but for its ROMs and the sectors of its disk, behind what is in `out`.
    pub fn save(&mut self, out: Vec<u8>) -> Vec<u8> {
        let mut k = Keeper::writer(out);
        let high = self.is_high();
        self.keep(&mut k, high);
        let end = self.kept(high);
        k.memory(&mut self.cpu.mem[..end]);
        k.written()
    }

    /// All but the memory.
    fn keep(&mut self, k: &mut Keeper, high: bool) {
        self.cpu.keep_state(k);
        self.cpu.bus.keep(k);
        self.voice.keep(k);
        if high {
            self.cpu.bus.vga.high.keep(k);
        }
    }

    /// Goes on as the one that was saved, if this one is of the same kind; `high` is what it said of itself then. False: that isn't one, or a
    /// damaged one, and nothing has changed. There is never a second machine: the memory of a small computer may have no room for it.
    pub fn restore(&mut self, state: &[u8], high: bool) -> bool {
        let kind = |b: &Board| (b.speed, b.ram, b.disk.sectors, b.has_disk);
        let (before, end) = (kind(&self.cpu.bus), self.kept(high));
        let (mut old, was_high) = (Keeper::writer(Vec::new()), self.is_high());
        self.keep(&mut old, true);
        let mut k = Keeper::reader(state);
        self.keep(&mut k, high);
        let fits = kind(&self.cpu.bus) == before && self.cpu.bus.vga.is_possible() && self.cpu.bus.sound.is_possible(self.rate()) && self.voice.is_possible() && k.is_memory(end);
        if fits {
            k.memory(&mut self.cpu.mem[..end]);
            if high {
                self.cpu.bus.vga.high.fit();
                self.cpu.bus.vga.high.used = true;
            } else {
                self.cpu.bus.vga.high = Default::default();
            }
            if was_high && !high {
                let all = self.kept(true);
                self.cpu.mem[end..all].fill(0);
            }
        } else {
            self.keep(&mut Keeper::reader(&old.written()), true);
        }
        fits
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

    /// What was to be heard since it was asked the last time, for a [`Voice`].
    pub fn events(&mut self) -> &mut Vec<Event> {
        &mut self.cpu.bus.sound.events.0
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

    /// COM1, if it has one. It isn't in what `save` gives.
    pub fn serial(&mut self) -> &mut Option<Box<Serial>> {
        &mut self.cpu.bus.serial
    }

    /// Instructions a second.
    pub fn rate(&self) -> u64 {
        self.cpu.bus.speed * timer::RATE as u64
    }

    /// Of the disk.
    pub fn sectors(&self) -> u32 {
        self.cpu.bus.disk.sectors
    }

    /// The number of instructions at which the picture that runs is complete.
    pub fn picture_ends(&self) -> u64 {
        self.cpu.bus.vga.origin + self.cpu.bus.vga.period
    }

    /// How long a picture of the VGA lasts, in instructions: from the next one on.
    pub fn set_period(&mut self, period: u64) {
        self.cpu.bus.vga.period = period.max(1000);
    }

    /// The colour around the picture.
    pub fn border(&self) -> u32 {
        self.cpu.bus.vga.border()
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
