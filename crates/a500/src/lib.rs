//! An Amiga 500, exact to the colour clock. Plain computation: no clock, no files, nothing unsafe.
//!
//! [`cpu`] has the processor, which knows its bus only as a trait; [`board`] all the rest, with the chips as further parts of the same
//! struct in their own files. A picture is drawn from a log after the machine has run it, by up to three processors ([`denise`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod blitter;
pub mod board;
pub mod cable;
mod cia;
mod copper;
pub mod cpu;
pub mod denise;
pub mod floppy;
pub mod harddisk;
mod ipf;
mod keyboard;
pub mod medium;
pub mod paula;
mod planes;
pub mod state;

pub use board::{Board, Config};
pub use floppy::DISK_SIZE;
pub use medium::Disk;

#[derive(Clone)]
pub struct Amiga {
    pub cpu: cpu::Cpu,
    pub board: Board,
}

impl Amiga {
    pub fn new(config: Config, rom: &[u8]) -> Self {
        let mut amiga = Self { cpu: cpu::Cpu::new(), board: Board::new(config, rom) };
        amiga.cpu.reset(&mut amiga.board);
        amiga
    }

    /// The RESET line, which the keyboard pulls: as long as it is `down` nothing runs, and then it begins as if it had been switched on, but for the
    /// memory: that stays. Call it between two pictures.
    pub fn reset(&mut self, down: bool) {
        self.board.reset_chips();
        self.cpu.reset(&mut self.board);
        self.cpu.halted |= down;
    }

    /// Up to the end of the picture. It is in [`Board::shown`] then.
    pub fn run_picture(&mut self) {
        self.run_from(self.board.pictures);
    }

    /// The same for the picture with this number ([`Board::pictures`] at its beginning). False: it stopped on the way, because it needs the hard
    /// disk ([`Board::asked`]). After the answer it goes on with the same number.
    pub fn run_from(&mut self, now: u32) -> bool {
        while self.board.pictures == now || self.board.h < 0x12 {
            self.cpu.step(&mut self.board);
            if self.board.hard.as_ref().is_some_and(|h| h.waits()) {
                return false;
            }
        }
        let now = self.board.now;
        self.board.mixer.run(now);
        true
    }
}
