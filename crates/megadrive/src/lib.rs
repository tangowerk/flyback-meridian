//! Sega's Mega Drive, also called Genesis: a 68000 and a Z80, the chip for the picture in `crates/vdp`, and two for the sound in `crates/ym2612` and `crates/sn76489`. Written from what
//! others have measured and published about the console: Kabuto's hardware notes, Nemesis and others on spritesmind.net, and plutiedev.com.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
pub mod cart;
pub mod eeprom;
mod mix;
pub mod pad;

use alloc::{string::String, vec::Vec};

use board::{Board, SAMPLE};
use cart::Cart;
use flyback_a500::cpu::Cpu;
use flyback_ym2610::state::{Keep, Keeper};
pub use flyback_vdp::{HEIGHT, LEFT, Lace, Vdp, WIDTH};
use flyback_sn76489::Sn76489;
use flyback_ym2612::Ym2612;
use pad::Device;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    Japan,
    #[default]
    America,
    Europe,
}

impl Region {
    /// Clocks of the console in a second.
    pub fn clock(self) -> u32 {
        if self == Region::Europe { 53_203_424 } else { 53_693_175 }
    }

    /// Samples of sound in a second: so many in so many.
    pub fn sound(self) -> (u32, u32) {
        (self.clock(), SAMPLE as u32)
    }

    /// Lines that there are to see, with what is above and below the picture.
    pub fn height(self) -> usize {
        if self == Region::Europe { HEIGHT } else { 240 }
    }
}

#[derive(Clone)]
pub struct MegaDrive {
    pub cpu: Cpu,
    board: Board,
    region: Region,
    /// Samples that were given away.
    given: u64,
}

impl MegaDrive {
    /// `region`: `None` as the cartridge says.
    pub fn new(file: &[u8], region: Option<Region>) -> Result<Self, String> {
        let cart = Cart::new(file)?;
        let region = region.unwrap_or(cart.region);
        let mut new = Self { cpu: Cpu::new(), board: Board::new(cart, region), region, given: 0 };
        new.cpu.reset(&mut new.board);
        Ok(new)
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

    pub fn hold(&mut self, devices: [Device; 2]) {
        self.board.ports.iter_mut().zip(devices).for_each(|(port, device)| port.device = device);
    }

    /// The sound as the first consoles have it, or clean.
    pub fn set_dull(&mut self, dull: bool) {
        (self.board.sound.mix.dull, self.board.sound.ym.rough) = (dull, dull);
    }

    /// Whether colours that are written within the picture are seen there as dots, as on the real one.
    pub fn set_dots(&mut self, dots: bool) {
        self.board.vdp.dots = dots;
    }

    /// Runs until the last line of a picture is over, and adds its sound. What is held now counts in the next one.
    pub fn run_picture(&mut self, sound: &mut Vec<[i16; 2]>) {
        let (before, from) = (self.board.vdp.pictures, self.board.now);
        // Two pictures: whatever a program does, one is over by then.
        while self.board.vdp.pictures == before && self.board.now < from + 2_200_000 {
            self.one_instruction();
        }
        let over = self.board.vdp.over_at;
        self.board.catch_up();
        self.board.hear(over);
        // Somebody may have heard further already.
        let (heard, out) = (self.board.heard() / SAMPLE, &mut self.board.sound.out);
        let due = (over / SAMPLE).min(heard).saturating_sub(self.given).min(out.len() as u64);
        sound.extend(out.drain(..due as usize));
        self.given += due;
    }

    #[inline(always)]
    pub fn one_instruction(&mut self) {
        if self.cpu.stopped || self.cpu.halted {
            self.board.wait();
        }
        self.cpu.step(&mut self.board);
    }

    /// Line `y` of `Region::height` as 0x00RRGGBB, `WIDTH` dots, and whether the picture has 320 dots in it and not 256.
    pub fn line(&self, y: usize) -> (&[u32], bool) {
        let y = y.min(HEIGHT - 1);
        (&self.board.vdp.frame[y * WIDTH..][..WIDTH], self.board.vdp.wides[y])
    }

    pub fn vdp(&mut self) -> &mut Vdp {
        &mut self.board.vdp
    }

    pub fn ym(&mut self) -> &mut Ym2612 {
        &mut self.board.sound.ym
    }

    pub fn psg(&mut self) -> &mut Sn76489 {
        &mut self.board.sound.psg
    }

    pub fn sound_cpu(&mut self) -> &mut flyback_z80::Z80 {
        &mut self.board.sound.z80
    }

    pub fn sound_ram(&mut self) -> &mut [u8; 0x2000] {
        &mut self.board.sound.ram
    }

    pub fn ram(&mut self) -> &mut [u16; 0x8000] {
        &mut self.board.ram
    }

    pub fn peek(&self, at: u32) -> u16 {
        self.board.peek(at)
    }

    /// Only into memory.
    pub fn poke(&mut self, at: u32, value: u8) {
        self.board.poke(at, value);
    }

    /// Clocks of two pictures, which aren't equally long when they belong together.
    pub fn clocks_of_two(&self) -> u32 {
        self.board.vdp.clocks_of_two()
    }

    /// How the lines are counted, and whether the last picture was the second of two.
    pub fn lace(&self) -> (Lace, bool) {
        (self.board.vdp.lace(), self.board.vdp.is_second())
    }

    /// Lines above what the program fills, and how many it fills.
    pub fn picture(&self) -> (usize, usize) {
        let lines = self.board.vdp.height() as usize;
        ((self.region.height() - lines) / 2, lines)
    }

    pub fn battery(&self) -> &[u8] {
        self.board.cart.battery()
    }

    pub fn video(&self) -> &Vdp {
        &self.board.vdp
    }

    pub fn sound(&self) -> &Ym2612 {
        &self.board.sound.ym
    }

    pub fn tones(&self) -> &Sn76489 {
        &self.board.sound.psg
    }

    pub fn sound_pc(&self) -> u16 {
        self.board.sound.z80.pc
    }

    /// The colour behind everything.
    pub fn background(&self) -> u16 {
        let vdp = &self.board.vdp;
        vdp.cram()[vdp.register(7) as usize & 63]
    }

    pub fn set_background(&mut self, colour: u16) {
        let at = self.board.vdp.register(7) as usize;
        self.board.vdp.set_cram(at, colour);
    }

    /// The same cartridge in a console of another region, just switched on; or as it is, if it is of this one.
    pub fn of(&self, region: Region) -> Self {
        if region == self.region {
            return self.clone();
        }
        let mut new = Self { cpu: Cpu::new(), board: Board::new(self.board.cart.clone(), region), region, given: 0 };
        (new.board.sound.mix.dull, new.board.sound.ym.rough) = (self.board.sound.mix.dull, self.board.sound.ym.rough);
        new.board.vdp.dots = self.board.vdp.dots;
        new
    }

    /// Clocks since it was switched on.
    pub fn now(&self) -> u64 {
        self.board.now
    }

    fn keep(&mut self, k: &mut Keeper) {
        let mut cpu = self.cpu.to_bytes();
        k.bytes(&mut cpu);
        match Cpu::from_bytes(&cpu) {
            Some((new, _)) => self.cpu = new,
            None => k.refuse_if(true),
        }
        self.board.keep(k);
        self.given.keep(k);
        // Samples that wait: always few.
        let out = &mut self.board.sound.out;
        let mut count = out.len() as u32;
        count.keep(k);
        k.refuse_if(count > 4096);
        out.resize(count.min(4096) as usize, [0; 2]);
        out.iter_mut().for_each(|s| s.keep(k));
    }

    /// Everything but the ROM. No sum and no version: whoever keeps it adds these.
    pub fn save(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(160 << 10);
        self.save_into(&mut out);
        out
    }

    /// The same behind what is there.
    pub fn save_into(&mut self, out: &mut Vec<u8>) {
        let mut k = Keeper::Out(core::mem::take(out));
        self.keep(&mut k);
        if let Keeper::Out(all) = k {
            *out = all;
        }
    }

    /// The same machine as it was when `state` was made; `None` if it isn't one.
    pub fn restored(&self, state: &[u8]) -> Option<Self> {
        let mut new = self.clone();
        let mut k = Keeper::In { rest: state, bad: false };
        new.keep(&mut k);
        matches!(k, Keeper::In { rest: [], bad: false }).then_some(new)
    }
}
