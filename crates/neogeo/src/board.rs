//! Everything the 68000 sees, and the half that makes the sound with its own processor.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use luneo_beam_a500::cpu::Bus;
use luneo_beam_ym2610::state::{Keep, Keeper};
use luneo_beam_ym2610::{Ym2610, kept};
use luneo_beam_z80::{self as z80, Z80};

use crate::cart::Cart;
use crate::clock::Clock;
use crate::extra::Extra;
use crate::video::{Change, Chips, Job, LINES, Video};

/// Clocks of the 68000 for a line.
pub const LINE: u64 = 768;
/// Without a sign of life for so long the board starts anew: 0.135 s.
const PATIENCE: u64 = 1_622_015;
/// Clocks of the Z80 for a sample.
const SAMPLE: u32 = 72;

/// The files of the system itself.
#[derive(Clone, Default)]
pub struct Bios {
    /// 128 KB or more.
    pub program: Vec<u16>,
    /// Which lines of a sprite are left when it is made smaller.
    pub rows: Vec<u8>,
    pub letters: Vec<u8>,
    /// The Z80's before a cartridge has the sound. Needn't be there.
    pub sound: Vec<u8>,
}

/// The half that makes the sound.
#[derive(Clone)]
pub struct Sound {
    cpu: Z80,
    chip: Ym2610,
    ram: Vec<u8>,
    /// Which 2, 4, 8 and 16 KB of its program are seen from F000h, E000h, C000h and 8000h on.
    banks: [u8; 4],
    command: u8,
    answer: u8,
    /// An order waits, and whether it interrupts at once.
    waits: bool,
    may: bool,
    own: bool,
    /// Clocks of the 68000 up to which it is through, and clocks until the next sample.
    done: u64,
    sample: i32,
    /// What comes out, left and right, 55,555 a second.
    pub out: Vec<[i16; 2]>,
}

impl Keep for Sound {
    fn keep(&mut self, k: &mut Keeper) {
        let mut cpu = self.cpu.to_bytes();
        k.bytes(&mut cpu);
        self.cpu = Z80::from_bytes(&cpu);
        self.keep_rest(k);
    }
}

impl Sound {
    fn keep_rest(&mut self, k: &mut Keeper) {
        let Self { cpu: _, chip, ram, banks, command, answer, waits, may, own, done, sample, out: _ } = self;
        for part in [chip as &mut dyn Keep, ram, banks, command, answer, waits, may, own, done, sample] {
            part.keep(k);
        }
    }
}

/// The processor's surroundings while it runs.
struct Around<'a> {
    chip: &'a mut Ym2610,
    ram: &'a mut [u8],
    banks: &'a mut [u8; 4],
    program: &'a [u8],
    command: u8,
    answer: &'a mut u8,
    waits: &'a mut bool,
    may: &'a mut bool,
}

impl z80::Bus for Around<'_> {
    fn read(&mut self, at: u16) -> u8 {
        let at = at as usize;
        let bank = |i: usize, bits: usize| (self.banks[i] as usize) << bits | at & ((1 << bits) - 1);
        let at = match at >> 11 {
            0..0x10 => at,
            0x10..0x18 => bank(3, 14),
            0x18..0x1C => bank(2, 13),
            0x1C..0x1E => bank(1, 12),
            0x1E => bank(0, 11),
            _ => return self.ram[at & 0x7FF],
        };
        self.program.get(at).or_else(|| self.program.get(at % self.program.len().max(1))).copied().unwrap_or(0xFF)
    }

    fn write(&mut self, at: u16, value: u8) {
        if at >= 0xF800 {
            self.ram[at as usize & 0x7FF] = value;
        }
    }

    fn input(&mut self, port: u16) -> u8 {
        match port & 0x0C {
            0x00 => {
                *self.waits = false;
                self.command
            }
            0x04 => self.chip.read(port as u8 & 3),
            0x08 => {
                self.banks[port as usize & 3] = (port >> 8) as u8;
                0
            }
            _ => 0xFF,
        }
    }

    fn output(&mut self, port: u16, value: u8) {
        match port & 0x0C {
            0x00 => *self.waits = false,
            0x04 => self.chip.write(port as u8 & 3, value),
            0x08 => *self.may = port & 0x10 == 0,
            _ => *self.answer = value,
        }
    }
}

impl Sound {
    fn new() -> Self {
        Self {
            cpu: Z80::new(), chip: Ym2610::new(), ram: vec![0; 0x800], banks: [0x1E, 0x0E, 6, 2], command: 0, answer: 0, waits: false, may: false, own: true, done: 0, sample: SAMPLE as i32, out: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.cpu.reset();
        (self.chip, self.banks, self.waits, self.may) = (Ym2610::new(), [0x1E, 0x0E, 6, 2], false, false);
    }

    /// Up to this clock of the 68000, which has three for one here.
    fn run(&mut self, to: u64, cart: &Cart, bios: &Bios) {
        let long = if cart.long.is_empty() { &cart.samples } else { &cart.long };
        let program = if self.own && !bios.sound.is_empty() { &bios.sound } else { &cart.sound };
        while self.done < to {
            let mut around = Around { chip: &mut self.chip, ram: &mut self.ram, banks: &mut self.banks, program, command: self.command, answer: &mut self.answer, waits: &mut self.waits, may: &mut self.may };
            let clocks = if *around.waits && *around.may {
                // Once for each order.
                *around.waits = false;
                self.cpu.nmi(&mut around)
            } else {
                let asked = if around.chip.asks() { self.cpu.interrupt(&mut around, 0xFF) } else { None };
                asked.unwrap_or_else(|| self.cpu.step(&mut around))
            };
            self.done += clocks as u64 * 3;
            self.sample -= clocks as i32;
            while self.sample <= 0 {
                self.sample += SAMPLE as i32;
                self.out.push(self.chip.sample(&cart.samples, long).map(|v| v as i16));
            }
        }
    }
}

/// What the players hold, a bit that is set is pressed: up, down, left, right, A, B, C, D.
#[derive(Clone, Copy, Default)]
pub struct Held {
    pub pads: [u8; 2],
    /// Start and select of both, in this order.
    pub buttons: u8,
    /// Both coins and the service button.
    pub coins: u8,
}

#[derive(Clone)]
pub struct Board {
    pub cart: Arc<Cart>,
    pub bios: Arc<Bios>,
    pub video: Video,
    pub sound: Sound,
    pub clock: Clock,
    pub held: Held,
    ram: Vec<u16>,
    /// What a battery keeps: the board's own memory, and the memory card.
    pub battery: Vec<u16>,
    pub card: Vec<u8>,
    pub written: bool,
    /// Clocks since it was switched on.
    pub now: u64,
    pub fed: u64,
    /// Which megabyte of the program is seen from 200000h on.
    bank: u8,
    /// The first 128 bytes come from the cartridge, else from the board.
    vectors: bool,
    locked: bool,
    /// Bit 0: just switched on, 1: the timer, 2: the picture is over.
    asks: u8,
    timer: u32,
    /// When it is over.
    timer_at: u64,
    /// The first clock of this picture.
    pub started: u64,
    extra: Extra,
}

kept!(Board { video sound clock ram battery card now fed bank vectors locked asks timer timer_at started extra ; cart bios held written });

impl Board {
    pub fn new(cart: Arc<Cart>, bios: Arc<Bios>) -> Self {
        let extra = Extra::of(&cart);
        let mut new = Self {
            extra, cart, bios, video: Video::default(), sound: Sound::new(), clock: Clock::default(), held: Held::default(), ram: vec![0; 0x8000], battery: vec![0; 0x8000], card: vec![0xFF; 0x800], written: false, now: 0, fed: 0, bank: 1,
            vectors: false, locked: true, asks: 1, timer: 0, timer_at: u64::MAX, started: 0,
        };
        new.video.renew();
        new
    }

    /// As the button does it: memory stays.
    pub fn reset(&mut self) {
        self.sound.reset();
        (self.fed, self.bank, self.vectors, self.locked, self.asks, self.timer_at) = (self.now, 1, false, true, 1, u64::MAX);
        (self.video.own_letters, self.video.shadow, self.video.bank, self.video.mode, self.sound.own) = (true, false, false, 0, true);
    }

    /// A byte as the processor would read it, where looking changes nothing.
    pub fn peek(&self, at: u32) -> u8 {
        let word = match at >> 20 & 15 {
            0 => self.cart.program.get(at as usize / 2).copied().unwrap_or(0),
            1 => self.ram[at as usize >> 1 & 0x7FFF],
            4..8 => self.video.colour_at(at),
            0xC => self.bios.program.get(at as usize >> 1 & 0xFFFF).copied().unwrap_or(0),
            0xD => self.battery[at as usize >> 1 & 0x7FFF],
            _ => 0,
        };
        if at & 1 == 0 { (word >> 8) as u8 } else { word as u8 }
    }

    /// Only into its memory.
    pub fn poke(&mut self, at: u32, value: u8) {
        if at >> 20 == 1 {
            let (word, lanes) = (&mut self.ram[at as usize >> 1 & 0x7FFF], if at & 1 == 0 { 0xFF00 } else { 0x00FF });
            *word = *word & !lanes | (value as u16 * 0x101) & lanes;
        }
    }

    pub fn has_died(&self) -> bool {
        self.now - self.fed > PATIENCE
    }

    pub fn hear(&mut self) {
        self.sound.run(self.now, &self.cart, &self.bios);
    }

    /// Bits of the timer that say when it begins anew: 5 as soon as it is set, 6 when a picture is over, 7 when it is over itself.
    fn start_timer(&mut self, why: u16) {
        if self.video.mode & why != 0 {
            self.timer_at = self.now + (self.timer as u64 + 1) * 2;
        }
    }

    pub fn picture_is_over(&mut self) {
        self.asks |= 4;
        self.start_timer(0x40);
        self.video.next();
    }

    #[cold]
    fn timer_is_over(&mut self) {
        if self.video.mode & 0x10 != 0 {
            self.asks |= 2;
        }
        self.timer_at = if self.video.mode & 0x80 != 0 { self.timer_at + (self.timer as u64 + 1) * 2 } else { u64::MAX };
    }

    /// The line that the video chip tells: it counts from 0F8h to 1FFh.
    fn line(&self) -> u16 {
        let line = ((self.now - self.started) / LINE) as u16 % LINES as u16 + 0x100;
        if line >= 0x200 { line - LINES as u16 } else { line }
    }

    fn program(&self, at: usize) -> u16 {
        self.cart.program.get(at / 2).copied().unwrap_or(0xFFFF)
    }

    /// Where it isn't always the cartridge's program that is read.
    #[inline(never)]
    fn read_start(&mut self, at: u32) -> u16 {
        match at {
            ..0x80 if !self.vectors => self.bios.program.get(at as usize / 2).copied().unwrap_or(0xFFFF),
            _ => self.extra.read(at).unwrap_or_else(|| self.program(at as usize)),
        }
    }

    #[inline(never)]
    fn read_elsewhere(&mut self, at: u32) -> u16 {
        let both = |v: u8| v as u16 * 0x101;
        match at >> 16 {
            0x20..0x30 => {
                if let Some(word) = self.extra.read(at) {
                    return word;
                }
                let bank = (self.bank as usize) << 20;
                // A small one has nothing there but its first megabyte again.
                let from = if bank < self.cart.program.len() * 2 { bank } else { 0 };
                self.program(from | at as usize & 0xF_FFFF)
            }
            0x30 | 0x31 => (!self.held.pads[0] as u16) << 8 | 0xFF,
            0x32 | 0x33 => {
                self.hear();
                let low = !self.held.coins & 7 | 0x38 | self.clock.read() << 6;
                (self.sound.answer as u16) << 8 | low as u16
            }
            0x34..0x38 => (!self.held.pads[1] as u16) << 8 | 0xFF,
            // Two memory cards could be in, and one is; it is an arcade board.
            0x38..0x3A => ((!self.held.buttons & 15 | 0x80) as u16) << 8 | 0xFF,
            0x3C..0x3E => match at & 6 {
                6 => self.line() << 7 | self.video.animation() as u16,
                register => self.video.read(register == 4),
            },
            0x40..0x80 => self.video.colour_at(at),
            0x80..0xC0 => 0xFF00 | self.card[at as usize >> 1 & 0x7FF] as u16,
            0xC0..0xD0 => self.bios.program.get(at as usize >> 1 & (self.bios.program.len().next_power_of_two() - 1)).copied().unwrap_or(0xFFFF),
            0xD0..0xE0 => self.battery[at as usize >> 1 & 0x7FFF],
            _ => both(0xFF),
        }
    }

    /// The lines that are due.
    pub fn draw(&mut self, parts: usize, work: &mut dyn FnMut(&mut [Job])) {
        let letters = if self.video.own_letters || self.cart.fix.is_empty() { &self.bios.letters } else { &self.cart.fix };
        self.video.draw(Chips { sprites: &self.cart.sprites, letters, rows: &self.bios.rows }, parts, work);
    }

    /// Before something changes that is seen.
    #[inline]
    fn before(&mut self, change: Change) {
        if self.video.is_seen(change) {
            self.draw(1, &mut |_| ());
        }
    }

    #[inline(never)]
    fn write_elsewhere(&mut self, at: u32, v: u16, lanes: u16) {
        let low = lanes & 0xFF != 0;
        match at >> 16 {
            0x20..0x30 if at & 0xF_FFF0 == 0xF_FFF0 => self.bank = (v as u8 & 7) + 1,
            0x20..0x30 => self.extra.write(at, v, lanes, &self.cart.program),
            0x30 | 0x31 if low && at & 0x80 == 0 => self.fed = self.now,
            0x32 | 0x33 if lanes & 0xFF00 != 0 => {
                self.hear();
                (self.sound.command, self.sound.waits) = ((v >> 8) as u8, true);
            }
            0x38..0x3A if low && at & 0x70 == 0x50 => self.clock.write(v as u8 & 7),
            0x3A..0x3C if low => {
                let is = at & 0x10 != 0;
                match at >> 1 & 7 {
                    0 => self.before(Change::Shadow(is)),
                    5 => self.before(Change::Letters(!is)),
                    7 => self.before(Change::Bank(!is)),
                    _ => {}
                }
                match at >> 1 & 7 {
                    0 => self.video.shadow = is,
                    1 => self.vectors = is,
                    5 => {
                        self.hear();
                        (self.video.own_letters, self.sound.own) = (!is, !is);
                    }
                    6 => self.locked = !is,
                    7 => self.video.bank = !is,
                    _ => {}
                }
            }
            0x3C..0x3E => match at & 14 {
                0 => self.video.set_address(v),
                2 => {
                    self.before(Change::Word(v));
                    self.video.write(v);
                }
                4 => self.video.set_step(v),
                6 => {
                    self.before(Change::Mode(v));
                    self.video.mode = v;
                }
                8 => self.timer = self.timer & 0xFFFF | (v as u32) << 16,
                10 => {
                    self.timer = self.timer & 0xFFFF_0000 | v as u32;
                    self.start_timer(0x20);
                }
                12 => self.asks &= !(v as u8 & 7),
                _ => {}
            },
            0x40..0x80 => {
                self.before(Change::Colour(at, v, lanes));
                self.video.set_colour(at, v, lanes);
            }
            0x80..0xC0 if low => {
                let i = at as usize >> 1 & 0x7FF;
                self.written |= self.card[i] != v as u8;
                self.card[i] = v as u8;
            }
            0xD0..0xE0 if !self.locked => {
                let word = &mut self.battery[at as usize >> 1 & 0x7FFF];
                let new = *word & !lanes | v & lanes;
                self.written |= *word != new;
                *word = new;
            }
            _ => {}
        }
    }
}

impl Bus for Board {
    #[inline(never)]
    fn read(&mut self, at: u32) -> u16 {
        self.now += 4;
        match at >> 20 & 15 {
            0 if at < 0x104 => self.read_start(at),
            0 if at < 0x10_0000 => self.cart.program.get(at as usize / 2).copied().unwrap_or(0xFFFF),
            1 => self.ram[at as usize >> 1 & 0x7FFF],
            _ => self.read_elsewhere(at & 0xFF_FFFF),
        }
    }

    #[inline(never)]
    fn write(&mut self, at: u32, value: u16, lanes: u16) {
        self.now += 4;
        if at >> 20 & 15 == 1 {
            let word = &mut self.ram[at as usize >> 1 & 0x7FFF];
            *word = *word & !lanes | value & lanes;
        } else {
            self.write_elsewhere(at & 0xFF_FFFF, value, lanes);
        }
    }

    #[inline(always)]
    fn idle(&mut self, clocks: u32) {
        self.now += clocks as u64;
    }

    #[inline(always)]
    fn level(&mut self) -> u8 {
        if self.now >= self.timer_at {
            self.timer_is_over();
        }
        // 3, 2, 1 for bits 0, 1, 2.
        [0, 3, 2, 3, 1, 3, 2, 3][self.asks as usize & 7]
    }

    fn acknowledge(&mut self, level: u8) -> u8 {
        self.now += 4;
        24 + level
    }
}
