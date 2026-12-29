//! An Amiga 500, exact to the colour clock. Plain computation: no clock, no files, nothing unsafe.
//!
//! [`cpu`] has the processor, which knows its bus only as a trait; [`board`] all the rest, with the chips as further parts of the same
//! struct in their own files. A picture is drawn from a log after the machine has run it, by up to three processors ([`denise`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod blank;
mod blitter;
pub mod board;
mod cia;
mod copper;
pub mod cpu;
pub mod denise;
pub mod floppy;
mod keyboard;
pub mod paula;
mod planes;
mod state;

pub use blank::blank_disk;
pub use board::{Board, Config};
pub use floppy::DISK_SIZE;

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

    /// Up to the end of the picture. It is in [`Board::shown`] then.
    pub fn run_picture(&mut self) {
        let now = self.board.pictures;
        while self.board.pictures == now || self.board.h < 0x12 {
            self.cpu.step(&mut self.board);
        }
        let now = self.board.now;
        self.board.mixer.run(now);
    }
}
