//! A Macintosh Quadra 800: a 68040 (`crates/m68040`), and around it the chips that its ROM and its systems ask for. Plain computation: no
//! clock, no files; the same input always gives the same.
//!
//! The processor's instructions are the only clock: so many of them make a tick of the VIAs (783360 a second), and all other times are in
//! such ticks. A device lets the processor wait, as the slow buses of a Macintosh do.
//!
//! The ROM is Apple's: it isn't here, the owner of the machine brings it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod adb;
mod board;
mod clock;
mod drive;
mod floppy;
mod scsi;
mod serial;
mod sound;
mod via;
mod video;

use alloc::vec::Vec;
use core::ops::Range;

pub use board::Board;
pub use sound::RATE;
pub use drive::{Asked, Drive};
pub use video::{HEIGHT, WIDTH};
use luneo_beam_keep::{Keep, Keeper};
use luneo_beam_m68040::Cpu;
pub use luneo_beam_m68040::Zone;

/// Ticks of the VIAs in a second.
pub const TICKS: u64 = 783_360;
pub const ROM: usize = 1 << 20;
pub const VRAM: usize = 1 << 20;
/// Numbers of drives. The machine itself has the last one, 7.
pub const DRIVES: usize = 7;

/// Where the ROM's test of the chips is. It counts loops while it waits for interrupts, as many as a processor of 33 MHz does: a faster one
/// has to be so slow there.
const TESTS: core::ops::Range<u32> = 0x4084_6000..0x4084_A000;
const TEST_SPEED: u64 = 28;

#[derive(Clone)]
pub struct Quadra {
    pub cpu: Cpu<Board>,
    per_tick: u64,
}

impl Quadra {
    /// `ram`: a multiple of 8 MB, 8 to 128. `None`: that isn't the ROM.
    pub fn new(rom: &[u8], ram: usize, per_tick: u32) -> Option<Self> {
        if rom.len() != ROM || !(8 << 20..=128 << 20).contains(&ram) || ram & 0x7F_FFFF != 0 {
            return None;
        }
        let per_tick = per_tick.clamp(8, 999);
        let mut mem = alloc::vec![0; ram + ROM + VRAM];
        mem[ram..ram + ROM].copy_from_slice(rom);
        let mut quadra = Self { cpu: Cpu::new(Board::new(ram as u32, per_tick as u64), mem), per_tick: per_tick as u64 };
        quadra.reset();
        Some(quadra)
    }

    /// The switch at its back: off and on again. Memory stays as it is, the ROM looks whether it knows something in there.
    pub fn reset(&mut self) {
        self.cpu.bus.restart(true);
        self.cpu.reset();
        // The ROM lies over the beginning of memory until it is asked at its own place, which it soon does.
        for _ in 0..100_000 {
            if self.cpu.pc() >= board::ROM_AT {
                break;
            }
            self.cpu.step();
        }
        self.cpu.bus.restart(false);
        self.cpu.remap();
    }

    /// Runs for so many ticks.
    pub fn run(&mut self, ticks: u64) {
        self.run_to(self.now() + ticks, true);
    }

    /// What the owner of the machine has brought.
    pub fn rom(&self) -> &[u8] {
        &self.cpu.mem[self.cpu.bus.vram as usize - ROM..][..ROM]
    }

    /// The tick it is at.
    pub fn now(&self) -> u64 {
        self.cpu.bus.now(self.cpu.count)
    }

    /// Runs until that tick. If it isn't `patient` it stops when it asks for something of a disk, and says false.
    pub fn run_to(&mut self, end: u64, patient: bool) -> bool {
        while self.now() < end && !self.cpu.is_halted() {
            if !patient && self.asked().is_some() {
                return false;
            }
            let until = self.cpu.bus.next(end).max(self.cpu.count + 1);
            self.cpu.run(until);
            self.look();
        }
        true
    }

    fn look(&mut self) {
        let speed = if TESTS.contains(&self.cpu.pc()) { self.per_tick.min(TEST_SPEED) } else { self.per_tick };
        self.cpu.bus.set_per_tick(speed, self.cpu.count);
        self.cpu.bus.look(self.cpu.count);
        let level = self.cpu.bus.level();
        self.cpu.set_level(level);
    }

    /// One instruction, for whoever wants to look at each.
    pub fn step(&mut self) {
        self.cpu.step();
        self.look();
    }

    /// A hard disk or a CD-ROM drive with this number, 0 to 6, and so many sectors of 512 bytes. 0: a drive without a disk.
    pub fn attach(&mut self, number: usize, is_cd: bool, sectors: u64) {
        if let Some(place) = self.cpu.bus.scsi.drives.get_mut(number) {
            *place = Some(Drive::new(is_cd, sectors));
        }
    }

    /// Another disk into that drive, or none: 0 sectors.
    pub fn insert(&mut self, number: usize, sectors: u64) {
        if let Some(Some(drive)) = self.cpu.bus.scsi.drives.get_mut(number) {
            drive.insert(sectors);
        }
    }

    /// What the owner of the machine has to read or write, and for which drive. The machine goes on meanwhile.
    pub fn asked(&self) -> Option<(u8, &Asked)> {
        self.cpu.bus.scsi.asked()
    }

    /// What was read, or nothing for something written. `None`: it didn't work.
    pub fn answer(&mut self, data: Option<Vec<u8>>) {
        let now = self.cpu.bus.now(self.cpu.count);
        self.cpu.bus.scsi.answer(data, now);
    }

    /// From now on what runs often is translated, into this memory. The results are the same.
    pub fn translate_into(&mut self, zone: Zone) {
        self.cpu.translate_into(zone);
    }

    /// How fast it is from now on: instructions in a tick.
    pub fn set_speed(&mut self, per_tick: u32) {
        self.per_tick = per_tick.clamp(8, 999) as u64;
    }

    /// The whole machine but for its ROM and the sectors of its disks, behind what is in `out`. False: that would be more than `most` bytes in all,
    /// or than there is room for, and `out` is as before.
    pub fn save(&mut self, out: &mut Vec<u8>, most: usize) -> bool {
        let before = out.len();
        let mut k = Keeper::writer_up_to(core::mem::take(out), most);
        self.keep(&mut k);
        self.memory().for_each(|part| k.filled_memory(&mut self.cpu.mem[part]));
        let fits = k.is_done();
        *out = k.written();
        if !fits {
            out.truncate(before);
        }
        fits
    }

    /// All but the memory.
    fn keep(&mut self, k: &mut Keeper) {
        self.cpu.keep_state(k);
        self.cpu.bus.keep(k);
    }

    /// Of `Cpu::mem` what programs can write to. The large one comes last: what is written then is moved once, and that is little.
    fn memory(&self) -> impl Iterator<Item = Range<usize>> + use<> {
        let vram = self.cpu.bus.vram as usize;
        [vram..vram + VRAM, 0..vram - ROM].into_iter()
    }

    /// Goes on as the one that was saved, if this one has as much memory and that one had these drives, by their numbers: whether each is for CDs, and
    /// the sectors of its disk. False: that isn't one, or a damaged one, and nothing has changed. There is never a second machine: the memory of a small computer may have no room for it.
    pub fn restore(&mut self, state: &[u8], drives: &[Option<(bool, u64)>; DRIVES]) -> bool {
        let vram = self.cpu.bus.vram;
        let mut old = Keeper::writer(Vec::new());
        self.keep(&mut old);
        let mut k = Keeper::reader(state);
        self.keep(&mut k);
        let bus = &self.cpu.bus;
        let fits = bus.vram == vram && bus.scsi.drives.each_ref().map(|d| d.as_ref().map(Drive::kind)) == *drives && bus.is_possible(self.cpu.count) && k.are_filled(self.memory().map(|part| part.len()));
        if fits {
            self.cpu.bus.sound.out.clear();
            self.memory().for_each(|part| k.filled_memory(&mut self.cpu.mem[part]));
        } else {
            self.keep(&mut Keeper::reader(&old.written()));
        }
        fits
    }

    /// Line `y` of the picture, as 0x00RRGGBB. Black where there is none.
    pub fn line(&self, y: usize, out: &mut [u32; WIDTH]) {
        let bus = &self.cpu.bus;
        bus.video.line(&self.cpu.mem[bus.vram as usize..], y, out);
    }

    /// Width, height and all points.
    pub fn picture(&self) -> (usize, usize, Vec<u32>) {
        let mut out = alloc::vec![0; WIDTH * HEIGHT];
        out.as_chunks_mut().0.iter_mut().enumerate().for_each(|(y, line)| self.line(y, line));
        (WIDTH, HEIGHT, out)
    }
}
