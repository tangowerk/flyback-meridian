//! An arcade board whose games are cartridges, and which people had at home, too: a 68000 with 12 MHz, a Z80 with 4 MHz for the sound of a YM2610, and
//! a video chip that knows nothing but sprites. Program and pictures of the board itself come from its ROMs, which aren't here.
//!
//! Lines are drawn when they begin, the processors take turns, and the sound's half is always as far as somebody looks at it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod board;
pub mod cart;
pub mod clock;
pub mod extra;
pub mod video;

use alloc::sync::Arc;
use alloc::vec::Vec;

use board::{Bios, Board, Held, LINE};
use cart::Cart;
use luneo_beam_a500::cpu::Cpu;
use luneo_beam_ym2610::state::{Keep, Keeper};
use video::{BLANK, LINES};

pub use video::{HEIGHT, WIDTH};

/// A picture takes so many ticks of the clock of its dots, 59.185 a second.
pub const CLOCK: u32 = 6_000_000;
pub const TICKS: u32 = 384 * LINES as u32;
/// Samples a second: this divided by that.
pub const SOUND: (u32, u32) = (8_000_000, luneo_beam_ym2610::CLOCKS);

/// More than there are processors, for some lines take longer than others.
const PARTS: usize = 7;

#[derive(Clone)]
pub struct NeoGeo {
    cpu: Cpu,
    pub board: Board,
}

impl NeoGeo {
    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }
}

impl NeoGeo {
    pub fn new(cart: Arc<Cart>, bios: Arc<Bios>) -> Self {
        let mut new = Self { cpu: Cpu::new(), board: Board::new(cart, bios) };
        new.cpu.reset(&mut new.board);
        new
    }

    pub fn reset(&mut self) {
        self.board.reset();
        self.cpu.reset(&mut self.board);
    }

    /// Runs one picture. Its sound is in `board.sound.out` then, behind what is there.
    pub fn run_picture(&mut self, held: Held) {
        self.run_picture_with(held, &mut |jobs| jobs.iter_mut().for_each(|job| job()));
    }

    /// The same, `work` does some jobs at once, in any order.
    pub fn run_picture_with(&mut self, held: Held, work: &mut dyn FnMut(&mut [video::Job])) {
        self.board.held = held;
        self.board.started = self.board.now - self.board.now.wrapping_sub(self.board.started) % (LINE * LINES as u64);
        let started = self.board.started;
        for line in 0..LINES {
            if line == BLANK {
                self.board.draw(PARTS, work);
                self.board.picture_is_over();
            }
            self.board.video.due = line + 1;
            let end = started + (line as u64 + 1) * LINE;
            while self.board.now < end {
                self.cpu.step(&mut self.board);
            }
            self.board.clock.pass(LINE as u32);
        }
        (self.board.video.drawn, self.board.video.due) = (0, 0);
        // The next one begins here, some clocks ago.
        self.board.started = started + LINE * LINES as u64;
        self.board.hear();
        if self.board.has_died() {
            self.reset();
        }
    }

    /// Behind what is in `out`. Nothing changes in it.
    pub fn save(&mut self, out: Vec<u8>) -> Vec<u8> {
        let mut k = Keeper::Out(out);
        k.bytes(&mut self.cpu.to_bytes());
        self.board.keep(&mut k);
        match k {
            Keeper::Out(out) => out,
            Keeper::In { .. } => Vec::new(),
        }
    }

    /// The same machine as it was then.
    pub fn restored(&self, state: &[u8]) -> Option<Self> {
        let (cpu, size) = Cpu::from_bytes(state)?;
        let mut new = Self { cpu, board: self.board.clone() };
        let mut k = Keeper::In { rest: &state[size..], bad: false };
        new.board.keep(&mut k);
        new.board.video.renew();
        matches!(k, Keeper::In { rest: [], bad: false }).then_some(new)
    }

    /// The same at its place, quicker: what it shows stays until the next picture. False: that is none, and this isn't a machine any more.
    pub fn back_to(&mut self, state: &[u8]) -> bool {
        let Some((cpu, size)) = Cpu::from_bytes(state) else { return false };
        self.cpu = cpu;
        let mut k = Keeper::In { rest: &state[size..], bad: false };
        self.board.keep(&mut k);
        self.board.video.renew();
        matches!(k, Keeper::In { rest: [], bad: false })
    }
}
