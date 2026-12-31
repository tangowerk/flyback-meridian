//! All but the processor: the memory and the chips on one bus. [`Board::tick`] is one colour clock, 227 a line, in which one of them
//! may use it. The chips write what is to be seen into a log; `denise.rs` draws from it.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

use crate::blitter::{Blitter, Phase};
use crate::cia::Cia;
use crate::copper::Copper;
use crate::cpu::Bus;
use crate::denise::{Collisions, Event, Log, Look};
use crate::floppy::{Controller, Drive};
use crate::harddisk;
use crate::keyboard::Keyboard;
use crate::cable::Cable;
use crate::paula::{Mixer, Serial, Voice};
use crate::planes::Fetch;
use crate::state::{Keep, Keeper};

pub const CLOCKS: usize = 227;
/// Of a long picture; a short one has one less.
pub const LINES: usize = 313;
pub const NEVER: u64 = u64::MAX;
/// Words of the memory for which is noted together whether they were written.
pub const PAGE: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub chip_kb: usize,
    /// At $C00000, on the chips' bus, too.
    pub slow_kb: usize,
    /// The chips Agnus and Denise are the newer ones.
    pub ecs_agnus: bool,
    pub ecs_denise: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { chip_kb: 512, slow_kb: 512, ecs_agnus: false, ecs_denise: false }
    }
}

/// Who has the bus in this cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Taken {
    #[default]
    Free,
    /// By a slot of the line: its number, see below.
    Slot(u8),
    Copper,
    Blitter,
    Cpu,
    /// By nobody, and yet nobody gets it.
    Blocked,
}

/// What happens at a fixed place of a line.
pub mod slot {
    pub const REFRESH: u8 = 1;
    /// The picture before is complete here, the beam goes back.
    pub const SYNC: u8 = 2;
    /// The sprites see the next line.
    pub const SPRITES: u8 = 3;
    pub const DISK: u8 = 4;
    pub const AUDIO: u8 = 8;
    /// Two for each sprite.
    pub const SPRITE: u8 = 16;
    pub const PLANE: u8 = 32;
    /// The last word of the line: the modulo is added.
    pub const LAST: u8 = 8;
}

/// A write to a register that takes effect later.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Change {
    pub(crate) at: u64,
    pub(crate) reg: u16,
    pub(crate) value: u16,
}

/// The same register for Denise, which is quicker than Agnus.
const FOR_DENISE: u16 = 0x1000;

#[derive(Clone)]
pub struct Board {
    pub config: Config,
    /// Chip memory, then the slow one.
    pub(crate) memory: Vec<u16>,
    /// Which pages of it were written since somebody asked, see [`Amiga::memory`]: not 0 for those.
    pub(crate) touched: Vec<u8>,
    chip_mask: usize,
    rom: Arc<[u16]>,
    /// The ROM is at 0, too.
    overlay: bool,
    /// What was last on the bus: where nothing answers it stays.
    floating: u16,

    /// Colour clocks since it was switched on.
    pub now: u64,
    pub h: usize,
    pub v: usize,
    long: bool,
    laced: bool,
    pub pictures: u32,
    /// The next thing outside of the slots.
    due: u64,
    changes: [Change; 32],
    waiting: usize,

    pub(crate) slots: [u8; CLOCKS + 1],
    fixed: [u8; CLOCKS + 1],
    fixed_for: u16,
    pub(crate) taken: Taken,
    taken_before: Taken,
    /// The processor waits for the third cycle or longer.
    pub(crate) cpu_waits: bool,
    pub dmacon: u16,
    pub(crate) con0: u16,

    pub(crate) fetch: Fetch,
    plane_pt: [u32; 8],
    plane_mod: [i16; 2],
    sprite_pt: [u32; 8],
    sprite_from: [u16; 8],
    sprite_to: [u16; 8],
    sprite_on: [bool; 8],
    pub(crate) copper: Copper,
    pub(crate) blitter: Blitter,

    pub(crate) intreq: u16,
    pub(crate) intena: u16,
    pub(crate) irq_at: [u64; 15],
    /// The level goes to the processor through a chain.
    chain: u32,
    chained: u8,

    pub(crate) adkcon: u16,
    pub(crate) voices: [Voice; 4],
    pub mixer: Mixer,
    pub(crate) serial: Serial,
    /// A modem at the serial port.
    pub cable: Option<Box<Cable>>,
    pub disk: Controller,
    pub drives: [Drive; 2],
    pub cias: [Cia; 2],
    /// The card in the slot at the side.
    pub hard: Option<Box<harddisk::Controller>>,
    line_at: u64,
    pub keyboard: Keyboard,

    /// Counters of the mouse or the switches of a joystick as JOYxDAT shows them.
    pub joy: [u16; 2],
    /// Fire or left button.
    pub fire: [bool; 2],
    /// Right button or second fire.
    pub second: [bool; 2],
    potgo: u16,
    pots: [u8; 4],
    pot_waits: u8,

    pub(crate) look: Look,
    pub(crate) log: Log,
    /// Of the picture that is complete.
    pub shown: Log,
    pub(crate) collisions: Collisions,
}

impl Board {
    /// `rom` in the order of the bytes in the file.
    pub fn new(config: Config, rom: &[u8]) -> Self {
        let words: Vec<u16> = rom.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
        let mut board = Self {
            config,
            memory: vec![0; (config.chip_kb + config.slow_kb) * 512],
            touched: vec![1; ((config.chip_kb + config.slow_kb) * 512).div_ceil(PAGE)],
            chip_mask: config.chip_kb * 512 - 1,
            rom: words.into(),
            overlay: true,
            floating: 0,
            now: 0,
            h: 0,
            v: 0,
            long: true,
            laced: false,
            pictures: 0,
            due: 0,
            changes: [Change::default(); 32],
            waiting: 0,
            slots: [0; CLOCKS + 1],
            fixed: [0; CLOCKS + 1],
            fixed_for: 0,
            taken: Taken::Free,
            taken_before: Taken::Free,
            cpu_waits: false,
            dmacon: 0,
            con0: 0,
            fetch: Fetch::default(),
            plane_pt: [0; 8],
            plane_mod: [0; 2],
            sprite_pt: [0; 8],
            sprite_from: [0; 8],
            sprite_to: [0; 8],
            sprite_on: [false; 8],
            copper: Copper::default(),
            blitter: Blitter::default(),
            intreq: 0,
            intena: 0,
            irq_at: [NEVER; 15],
            chain: 0,
            chained: 0,
            adkcon: 0,
            voices: Default::default(),
            mixer: Mixer::default(),
            serial: Serial::default(),
            cable: None,
            disk: Controller::default(),
            drives: [Drive::new(true), Drive::new(false)],
            cias: [Cia::new(95), Cia::new(210)],
            hard: None,
            line_at: NEVER,
            keyboard: Keyboard::default(),
            joy: [0; 2],
            fire: [false; 2],
            second: [false; 2],
            potgo: 0,
            pots: [0; 4],
            pot_waits: 0,
            look: Look::default(),
            log: Log::new(),
            shown: Log::new(),
            collisions: Collisions::default(),
        };
        board.set_fixed(0);
        board.plan();
        board
    }

    /// As the RESET line does it: the memory stays.
    pub(crate) fn reset_chips(&mut self) {
        let now = self.now;
        self.voices_walk();
        self.cias.iter_mut().for_each(|c| c.reset(now));
        self.overlay = true;
        (self.waiting, self.dmacon, self.intreq, self.intena, self.adkcon) = (0, 0, 0, 0, 0);
        (self.con0, self.laced, self.long) = (0, false, true);
        self.irq_at = [NEVER; 15];
        self.blitter = Blitter::default();
        self.copper = Copper::default();
        self.voices = Default::default();
        self.serial = Serial::default();
        self.cable_hears();
        let fast = self.disk.fast;
        self.disk = Controller::default();
        self.disk.fast = fast;
        for reg in (0x100..=0x106).step_by(2) {
            self.show(reg, 0);
        }
        self.keyboard.restart(now);
        if let Some(hard) = &mut self.hard {
            hard.reset();
        }
        self.dma_changed();
        self.check_level();
    }

    #[inline(always)]
    pub(crate) fn dma(&self, bit: u16) -> bool {
        self.dmacon & (0x200 | bit) == 0x200 | bit
    }

    #[inline(always)]
    pub(crate) fn chip(&self, at: u32) -> u16 {
        self.memory[(at >> 1) as usize & self.chip_mask]
    }

    /// By a chip: what it reads stays on the bus until the next one.
    #[inline(always)]
    pub(crate) fn fetch_chip(&mut self, at: u32) -> u16 {
        self.floating = self.chip(at);
        self.floating
    }

    #[inline(always)]
    pub(crate) fn set_chip(&mut self, at: u32, value: u16) {
        let at = (at >> 1) as usize & self.chip_mask;
        self.store(at, value);
        self.floating = value;
    }

    /// All that is written to the memory comes through here.
    #[inline(always)]
    fn store(&mut self, i: usize, value: u16) {
        self.memory[i] = value;
        self.touched[i / PAGE] = 1;
    }

    pub(crate) fn last_line(&self) -> usize {
        LINES - 2 + self.long as usize
    }

    #[inline(always)]
    pub(crate) fn soon(&mut self, at: u64) {
        self.due = self.due.min(at);
    }

    /// One colour clock.
    #[inline(always)]
    pub fn tick(&mut self) {
        self.now += 1;
        self.h += 1;
        self.taken_before = self.taken;
        self.taken = Taken::Free;
        if self.h == CLOCKS {
            self.next_line();
        }
        if self.now >= self.due {
            self.events();
        }
        let slot = self.slots[self.h];
        if slot != 0 {
            self.in_slot(slot);
        }
        if self.now >= self.copper.at {
            self.copper_step();
        }
        if self.blitter.phase != Phase::Off {
            self.blitter_step();
        }
    }

    #[inline(never)]
    fn events(&mut self) {
        let now = self.now;
        while self.waiting > 0 && self.changes[0].at <= now {
            let Change { reg, value, .. } = self.changes[0];
            self.changes.copy_within(1..self.waiting, 0);
            self.waiting -= 1;
            self.change(reg, value);
        }
        for i in 0..2 {
            if self.cias[i].at <= now && self.cias[i].run(now) {
                self.request([3, 13][i]);
            }
        }
        if self.line_at <= now {
            self.line_at = NEVER;
            self.cias[1].count(now);
        }
        for c in 0..4 {
            if self.voices[c].at <= now {
                self.period_over(c);
            }
        }
        if self.disk.at <= now {
            self.disk_byte();
        }
        if self.serial.at <= now {
            self.serial_step();
        }
        if self.cable.as_ref().is_some_and(|cable| cable.at <= now) {
            self.cable_step();
        }
        if self.keyboard.at <= now {
            self.keyboard_step();
        }
        for i in 0..15 {
            if self.irq_at[i] <= now {
                if i == 1 && self.disk_waits_for_the_picture() {
                    self.irq_at[i] = now + 227;
                    continue;
                }
                self.irq_at[i] = NEVER;
                self.request(i);
            }
        }
        if self.chained > 0 {
            self.chain = self.chain << 8 | self.chain & 0xFF;
            self.chained -= 1;
        }
        self.due = if self.chained > 0 { now + 1 } else { NEVER };
        if self.waiting > 0 {
            self.soon(self.changes[0].at);
        }
        let others = [self.cias[0].at, self.cias[1].at, self.line_at, self.disk.at, self.serial.at, self.keyboard.at, self.cable.as_ref().map_or(NEVER, |cable| cable.at)];
        let all = others.into_iter().chain(self.voices.iter().map(|v| v.at)).chain(self.irq_at);
        self.due = all.fold(self.due, u64::min);
    }

    #[cold]
    #[inline(never)]
    fn next_line(&mut self) {
        self.h = 0;
        let last = self.v == self.last_line();
        self.v = if last { 0 } else { self.v + 1 };
        self.line_at = self.now + 0x66;
        self.soon(self.line_at);
        self.pots_line();
        for c in 0..4 {
            self.voice_line(c);
        }
        if last {
            if self.laced {
                self.long = !self.long;
            }
            self.pictures = self.pictures.wrapping_add(1);
            self.request(5);
            self.copper_restart();
        }
        if self.v == 5 {
            // A little too early: it is late by 84 cycles.
            self.cias[0].count(self.now + 84);
            self.soon(self.cias[0].at);
        }
        self.set_fixed(self.fixed_dma());
        self.plan_line();
    }

    /// Of the disk and the sprites.
    fn fixed_dma(&self) -> u16 {
        let on = if self.dmacon & 0x200 != 0 { self.dmacon & 0x30 } else { 0 };
        if self.v < 25 || self.v >= self.last_line() { on & 0x10 } else { on }
    }

    fn set_fixed(&mut self, dma: u16) {
        if dma == self.fixed_for && self.fixed[1] != 0 {
            return;
        }
        self.fixed_for = dma;
        self.fixed = [0; CLOCKS + 1];
        [1, 3, 5, 0xE2].into_iter().for_each(|h| self.fixed[h] = slot::REFRESH);
        self.fixed[0x12] = slot::SYNC;
        self.fixed[0xE1] = slot::SPRITES;
        (0..4).for_each(|c| self.fixed[0x0D + 2 * c] = slot::AUDIO + c as u8);
        if dma & 0x10 != 0 {
            [7, 9, 11].into_iter().for_each(|h| self.fixed[h] = slot::DISK);
        }
        if dma & 0x20 != 0 {
            (0..16).for_each(|n| self.fixed[0x15 + 2 * n] = slot::SPRITE + n as u8);
        }
        self.fetch.changed = true;
    }

    /// The slots of this line out of what is fixed and the words for the picture, which go first.
    pub(crate) fn plan(&mut self) {
        self.slots = self.fixed;
        let blocked = self.fetch.begins.saturating_sub(!self.config.ecs_agnus as usize);
        for h in 0..CLOCKS {
            if self.fetch.planes[h] != 0 {
                // Without these two the sprites or the log would miss a line.
                if !matches!(self.slots[h], slot::SPRITES | slot::SYNC) {
                    self.slots[h] = self.fetch.planes[h];
                }
            } else if h >= blocked && (slot::SPRITE..slot::PLANE).contains(&self.slots[h]) {
                self.slots[h] = 0;
            }
        }
    }

    #[inline(always)]
    fn in_slot(&mut self, which: u8) {
        if which >= slot::PLANE {
            self.taken = Taken::Slot(slot::PLANE + (which & 7));
            let p = which as usize & 7;
            let at = self.plane_pt[p];
            let value = self.fetch_chip(at);
            let more = if which & slot::LAST != 0 { self.plane_mod[p & 1] as i32 } else { 0 };
            self.plane_pt[p] = at.wrapping_add_signed(2 + more);
            self.show(0x110 + 2 * p as u16, value);
        } else {
            self.in_fixed_slot(which);
        }
    }

    #[inline(never)]
    fn in_fixed_slot(&mut self, which: u8) {
        match which {
            slot::SPRITE.. => {
                let n = (which - slot::SPRITE) as usize / 2;
                let half = which as u16 & 1;
                let control = self.v == self.sprite_to[n] as usize;
                if control {
                    self.sprite_on[n] = false;
                }
                if !control && !self.sprite_on[n] {
                    return;
                }
                self.taken = Taken::Slot(slot::SPRITE + n as u8);
                if !self.dma(0x20) {
                    self.taken = Taken::Blocked;
                    return;
                }
                let value = self.fetch_chip(self.sprite_pt[n]);
                self.sprite_pt[n] = self.sprite_pt[n].wrapping_add(2);
                let reg = 0x140 + 8 * n as u16 + if control { 2 * half } else { 4 + 2 * half };
                if control {
                    self.later(2, reg, value);
                }
                self.show(reg, value);
            }
            slot::AUDIO.. => self.voice_slot((which - slot::AUDIO) as usize),
            slot::DISK => self.disk_slot(),
            slot::REFRESH => self.taken = Taken::Slot(slot::REFRESH),
            slot::SYNC => self.sync(),
            _ => self.sprites_look(),
        }
    }

    /// The beam is at the left again: the log goes on with the next line.
    fn sync(&mut self) {
        if self.v == 0 {
            self.collisions.picture_over(&self.log);
            core::mem::swap(&mut self.log, &mut self.shown);
            self.log.begin(&self.look, self.config.ecs_denise, self.long);
        }
        self.log.line(self.v, &self.look);
    }

    fn sprites_look(&mut self) {
        let v = self.v + 1;
        if v == 25 && self.dma(0x20) {
            self.sprite_to = [25; 8];
        } else if v == self.last_line() {
            self.sprite_on = [false; 8];
        } else {
            (0..8).for_each(|n| self.sprite_sees(n, v));
        }
    }

    fn sprite_sees(&mut self, n: usize, v: usize) {
        if v >= 26 {
            if self.sprite_from[n] as usize == v {
                self.sprite_on[n] = true;
            }
            if self.sprite_to[n] as usize == v {
                self.sprite_on[n] = false;
            }
        }
    }

    /// Denise gets a word.
    #[inline(always)]
    pub(crate) fn show(&mut self, reg: u16, value: u16) {
        self.look.set(reg, value);
        self.log.events.push(Event { h: self.h as u8, reg: (reg >> 1) as u8, value });
    }

    pub(crate) fn later(&mut self, clocks: u64, reg: u16, value: u16) {
        let at = self.now + clocks;
        if self.waiting == self.changes.len() {
            // More can't be under way: four clocks at most, a write in each.
            return;
        }
        let place = self.changes[..self.waiting].iter().rposition(|c| c.at <= at).map_or(0, |p| p + 1);
        self.changes.copy_within(place..self.waiting, place + 1);
        self.changes[place] = Change { at, reg, value };
        self.waiting += 1;
        self.soon(at);
    }

    /// An interrupt is asked for now.
    pub(crate) fn request(&mut self, number: usize) {
        self.set_intreq(0x8000 | 1 << number);
    }

    pub(crate) fn request_at(&mut self, number: usize, at: u64) {
        self.irq_at[number] = self.irq_at[number].min(at);
        self.soon(at);
    }

    fn set_intreq(&mut self, value: u16) {
        self.intreq = set(self.intreq, value);
        self.intreq |= (self.cias[0].pulls as u16) << 3 | (self.cias[1].pulls as u16) << 13;
        self.check_level();
        // The program has fetched what came: the next one may come.
        if self.cable.is_some() && value & 0x8800 == 0x800 {
            self.cable_changed();
        }
    }

    fn check_level(&mut self) {
        let on = if self.intena & 0x4000 != 0 { self.intena & self.intreq & 0x3FFF } else { 0 };
        const LEVEL: [u8; 14] = [1, 1, 1, 2, 3, 3, 3, 4, 4, 4, 4, 5, 5, 6];
        let level = if on == 0 { 0 } else { LEVEL[15 - on.leading_zeros() as usize] };
        if self.chain as u8 != level {
            self.chain = self.chain & !0xFF | level as u32;
            self.chained = 4;
            self.soon(self.now);
        }
    }

    pub(crate) fn dma_changed(&mut self) {
        // The slots of this cycle and the next one stay as they were.
        let near = self.h..(self.h + 2).min(CLOCKS);
        let before = self.fixed;
        self.set_fixed(self.fixed_dma());
        self.fixed[near.clone()].copy_from_slice(&before[near]);
        self.fixed_for = u16::MAX;
        self.plan();
    }

    /// The use of a pointer in the cycle before swallows the write to it.
    fn is_swallowed(&self, by: u8) -> bool {
        self.taken_before == Taken::Slot(by)
    }

    /// A write that takes effect now.
    fn change(&mut self, reg: u16, value: u16) {
        fn high(pt: &mut u32, value: u16) {
            *pt = *pt & 0xFFFF | (value as u32) << 16;
        }
        fn low(pt: &mut u32, value: u16) {
            *pt = *pt & !0xFFFF | (value & 0xFFFE) as u32;
        }
        match reg {
            FOR_DENISE.. => self.show(reg & 0x1FE, value),
            0x020 | 0x022 if self.is_swallowed(slot::DISK) => {}
            0x020 => high(&mut self.disk.pt, value),
            0x022 => low(&mut self.disk.pt, value),
            0x040 => self.blitter.con[0] = value,
            0x042 => self.blitter.con[1] = value,
            0x058 => {
                let (width, height) = (value as u32 & 63, value as u32 >> 6);
                self.blit(if width == 0 { 64 } else { width }, if height == 0 { 1024 } else { height });
            }
            0x030 => self.serial_send(value),
            0x05A => self.blitter.con[0] = self.blitter.con[0] & 0xFF00 | value & 0xFF,
            0x05C => self.blitter.size[1] = value as u32 & 0x7FFF,
            0x08E | 0x090 | 0x1E4 => self.set_window(reg, value),
            0x092 | 0x094 => self.set_fetch(reg, value),
            0x096 => {
                let before = self.dmacon;
                self.dmacon = set(before, value) & 0x7FF;
                let on = |all: u16| if all & 0x200 != 0 { all } else { 0 };
                let new = on(before) ^ on(self.dmacon);
                if new & 0x100 != 0 {
                    self.fetch_enabled(self.dma(0x100));
                }
                if new & 0x30 != 0 {
                    self.dma_changed();
                }
            }
            0x09A => {
                self.intena = set(self.intena, value);
                self.check_level();
            }
            0x09C => self.set_intreq(value),
            0x0E0..=0x0FE => {
                let p = (reg as usize - 0xE0) / 4;
                if !self.is_swallowed(slot::PLANE + p as u8) {
                    if reg & 2 == 0 { high(&mut self.plane_pt[p], value) } else { low(&mut self.plane_pt[p], value) }
                }
            }
            0x100 => {
                let before = core::mem::replace(&mut self.con0, value);
                self.laced = value & 4 != 0;
                if (before ^ value) & 0xF050 != 0 {
                    self.fetch_mode();
                }
            }
            0x108 | 0x10A => self.plane_mod[(reg as usize - 0x108) / 2] = (value & 0xFFFE) as i16,
            0x120..=0x13E => {
                let n = (reg as usize - 0x120) / 4;
                if !self.is_swallowed(slot::SPRITE + n as u8) {
                    if reg & 2 == 0 { high(&mut self.sprite_pt[n], value) } else { low(&mut self.sprite_pt[n], value) }
                }
            }
            0x140..=0x17E => {
                let n = (reg as usize - 0x140) / 8;
                if reg & 2 == 0 {
                    self.sprite_from[n] = self.sprite_from[n] & 0x100 | value >> 8;
                } else {
                    let ninth = |bit: u16, tenth: u16| (value >> bit & 1) << 8 | if self.config.ecs_agnus { (value >> tenth & 1) << 9 } else { 0 };
                    self.sprite_from[n] = self.sprite_from[n] & 0xFF | ninth(2, 6);
                    self.sprite_to[n] = value >> 8 | ninth(1, 5);
                }
                self.sprite_sees(n, self.v + (self.h >= 0xE1) as usize);
            }
            _ => {}
        }
    }

    /// The processor or the copper writes to a register.
    pub(crate) fn write_register(&mut self, reg: u16, value: u16) {
        match reg {
            0x020 | 0x022 | 0x040 | 0x042 | 0x096 | 0x0E0..=0x0FE | 0x108 | 0x10A | 0x120..=0x13E => {
                if reg == 0x096 {
                    self.voices_enabled(value);
                }
                self.later(2, reg, value);
            }
            0x024 => self.set_disk_length(value),
            0x02A => {
                let long = value & 0x8000 != 0;
                if long || self.v != self.last_line() {
                    self.long = long;
                }
            }
            0x030 => self.later(1, reg, value),
            0x032 => {
                self.serial.period = value;
                self.cable_speed();
            }
            0x034 => {
                self.potgo = value;
                if value & 1 != 0 {
                    self.pots = [0; 4];
                    self.pot_waits = 8;
                }
            }
            0x044 | 0x046 => self.blitter.masks[(reg as usize - 0x44) / 2] = value,
            0x048..=0x056 => {
                let pt = &mut self.blitter.pt[[2, 1, 0, 3][(reg as usize - 0x48) / 4]];
                *pt = if reg & 2 == 0 { *pt & 0xFFFF | (value as u32) << 16 } else { *pt & !0xFFFF | (value & 0xFFFE) as u32 };
            }
            0x058 => self.later(1, reg, value),
            0x05A | 0x05C if self.config.ecs_agnus => self.later(2, reg, value),
            0x05E if self.config.ecs_agnus => {
                let (width, height) = (value as u32 & 0x7FF, self.blitter.size[1]);
                self.blit(if width == 0 { 0x800 } else { width }, if height == 0 { 0x8000 } else { height });
            }
            0x060..=0x066 => self.blitter.modulo[[2, 1, 0, 3][(reg as usize - 0x60) / 2]] = (value & 0xFFFE) as i16,
            0x070 => self.blitter.c = value,
            0x072 => self.blitter.write_b(value),
            0x074 => self.blitter.new[0] = value,
            0x07E => self.disk.sync = value,
            0x080..=0x086 => {
                let list = &mut self.copper.lists[(reg as usize - 0x80) / 4];
                *list = if reg & 2 == 0 { *list & 0xFFFF | (value as u32) << 16 } else { *list & !0xFFFF | (value & 0xFFFE) as u32 };
            }
            0x088 | 0x08A => self.copper_jump((reg as usize - 0x88) / 2),
            0x02E => self.copper.may_blit = value & 2 != 0,
            0x08E | 0x090 => {
                self.later(1, FOR_DENISE | reg, value);
                self.later(4, reg, value);
            }
            0x1E4 => {
                if self.config.ecs_denise {
                    self.later(1, FOR_DENISE | reg, value);
                }
                if self.config.ecs_agnus {
                    self.later(4, reg, value);
                }
            }
            0x092 | 0x094 => self.later(4, reg, value & if self.config.ecs_agnus { 0xFE } else { 0xFC }),
            0x098 => {
                self.collide();
                self.show(reg, value);
            }
            0x09A | 0x09C => self.later(1, reg, value),
            0x09E => {
                self.voices_walk();
                self.adkcon = set(self.adkcon, value);
            }
            0x0A0..=0x0DA => self.write_voice(reg, value),
            0x100 => {
                self.later(1, FOR_DENISE | reg, value);
                self.later(4, reg, value);
            }
            0x102..=0x106 => self.later(1, FOR_DENISE | reg, value),
            0x110..=0x11A | 0x144..=0x17E | 0x180..=0x1BE | 0x140 | 0x142 => {
                self.show(reg, value);
                if (0x140..0x180).contains(&reg) && reg & 4 == 0 {
                    self.later(2, reg, value);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn read_register(&mut self, reg: u16) -> u16 {
        let ahead = |b: &Self| {
            // It says where the beam will be in five cycles, except for the line at its beginning.
            let h = b.h + 5;
            if h < CLOCKS {
                (b.v, h)
            } else if h - CLOCKS <= 1 {
                (b.v, h - CLOCKS)
            } else {
                (if b.v == b.last_line() { 0 } else { b.v + 1 }, h - CLOCKS)
            }
        };
        self.floating = match reg {
            0x002 => self.dmacon | (self.blitter.busy as u16) << 14 | (self.blitter.zero as u16) << 13,
            0x004 => (self.long as u16) << 15 | (self.config.ecs_agnus as u16) << 13 | (ahead(self).0 >> 8) as u16,
            0x006 => {
                let (v, h) = ahead(self);
                (v << 8 | h) as u16
            }
            0x00A | 0x00C => self.joy[(reg as usize - 0xA) / 2],
            0x00E => {
                self.collide();
                self.collisions.take()
            }
            0x010 => self.adkcon,
            0x012 | 0x014 => {
                let p = &self.pots[reg as usize - 0x12..][..2];
                u16::from_be_bytes([p[1], p[0]])
            }
            0x016 => {
                // Lines that aren't driven are held up, a button pulls them down.
                let mut lines = 0x5500;
                (0..4).filter(|i| self.potgo >> (9 + 2 * i) & 1 != 0).for_each(|i| lines &= self.potgo | !(1 << (8 + 2 * i)));
                (0..2).filter(|p| self.second[*p]).for_each(|p| lines &= !(0x400 << (4 * p)));
                lines
            }
            0x018 => self.serial_status(),
            0x01A => self.disk_status(),
            0x01C => self.intena,
            0x01E => self.intreq,
            0x07C if self.config.ecs_denise => 0xFFFC,
            0x008 => 0,
            _ => {
                // Reading a register that can only be written writes what is on the bus.
                let value = self.floating;
                self.write_register(reg, value);
                value
            }
        };
        self.floating
    }

    fn pots_line(&mut self) {
        if self.pot_waits > 0 {
            self.pot_waits -= 1;
            self.pots = [0; 4];
        } else {
            self.pots.iter_mut().for_each(|p| *p = p.wrapping_add(1));
        }
    }

    fn cia_pins(&self, cia: usize, port: usize) -> u8 {
        match (cia, port) {
            (0, 0) => (0xC3 | self.drives_say()) & !((self.fire[0] as u8) << 6 | (self.fire[1] as u8) << 7),
            (1, 0) => self.cable_says(),
            _ => 0xFF,
        }
    }

    fn read_cia(&mut self, cia: usize, reg: u8) -> u8 {
        let value = self.cias[cia].read(self.now, reg);
        self.soon(self.cias[cia].at);
        if reg < 2 { self.cias[cia].pins(reg as usize, self.cia_pins(cia, reg as usize)) } else { value }
    }

    fn write_cia(&mut self, cia: usize, reg: u8, value: u8) {
        let sent = self.cias[0].sends();
        self.cias[cia].write(self.now, reg, value);
        self.soon(self.cias[cia].at);
        match (cia, reg) {
            (0, 0 | 2) => {
                let pins = self.cias[0].pins(0, 0xFF);
                self.overlay = pins & 1 != 0;
                self.mixer.set_filter(self.now, pins & 2 == 0);
            }
            (0, 14) if sent && !self.cias[0].sends() => self.keyboard_heard(),
            (1, 0 | 2) => self.cable_hears(),
            (1, 1 | 3) => self.drives_hear(self.cias[1].pins(1, 0xFF)),
            _ => {}
        }
    }

    /// Until the processor may talk to a CIA: their clock is slow.
    fn meet_the_cias(&mut self) {
        let clocks = [6, 5, 4, 3, 7][(self.now % 5) as usize];
        (0..clocks).for_each(|_| self.tick());
    }

    #[inline(always)]
    fn wait_for_the_bus(&mut self) {
        let mut waited = 0;
        while self.taken != Taken::Free {
            self.tick();
            waited += 1;
            self.cpu_waits = waited >= 2;
        }
        self.cpu_waits = false;
        self.taken = Taken::Cpu;
    }

    /// Where memory at this address of the chips' bus is.
    #[inline(always)]
    fn memory_at(&self, at: u32) -> Option<usize> {
        if at < 0x20_0000 {
            Some((at >> 1) as usize & self.chip_mask)
        } else {
            let slow = (at as usize).wrapping_sub(0xC0_0000);
            (slow < self.config.slow_kb * 1024).then_some(self.chip_mask + 1 + slow / 2)
        }
    }

    fn read_elsewhere(&mut self, at: u32) -> u16 {
        match at >> 16 {
            0xA0..=0xBF => {
                self.meet_the_cias();
                let reg = (at >> 8 & 15) as u8;
                let high = if at & 0x2000 == 0 { self.read_cia(1, reg) } else { 0xFF };
                let low = if at & 0x1000 == 0 { self.read_cia(0, reg) } else { 0xFF };
                u16::from_be_bytes([high, low])
            }
            0xC0..=0xD7 | 0xDF => {
                self.wait_for_the_bus();
                self.read_register(at as u16 & 0x1FE)
            }
            // The ROM is there twice.
            0xE0..=0xE7 | 0xF8..=0xFF if !self.rom.is_empty() => self.rom[(at >> 1) as usize % self.rom.len()],
            // Nothing where no card is.
            0xE8..=0xEF => self.read_card(at).unwrap_or(0xFFFF),
            _ => self.floating,
        }
    }

    fn write_elsewhere(&mut self, at: u32, value: u16) {
        match at >> 16 {
            0xA0..=0xBF => {
                self.meet_the_cias();
                let (reg, [high, low]) = ((at >> 8 & 15) as u8, value.to_be_bytes());
                if at & 0x1000 == 0 {
                    self.write_cia(0, reg, low);
                }
                if at & 0x2000 == 0 {
                    self.write_cia(1, reg, high);
                }
            }
            0xC0..=0xD7 | 0xDF => {
                self.wait_for_the_bus();
                self.floating = value;
                self.write_register(at as u16 & 0x1FE, value);
            }
            0xE8..=0xEF => self.write_card(at, value),
            _ => {}
        }
    }

    /// A word without any effect or time, for whoever looks from outside.
    pub fn peek(&self, at: u32) -> u16 {
        match self.memory_at(at) {
            Some(i) => self.memory[i],
            None if at >= 0xF8_0000 && !self.rom.is_empty() => self.rom[(at >> 1) as usize % self.rom.len()],
            None => 0,
        }
    }

    /// What was last written to a register of Denise.
    pub fn shows(&self, reg: u16) -> u16 {
        self.look.get(reg.into())
    }

    /// Writes to a register from outside, at once.
    pub fn set(&mut self, reg: u16, value: u16) {
        if (0x180..0x1C0).contains(&reg) { self.show(reg, value) } else { self.write_register(reg, value) }
    }

    pub fn poke(&mut self, at: u32, value: u16) {
        if let Some(i) = self.memory_at(at) {
            self.store(i, value);
        }
    }
}

/// Registers whose highest bit says whether the others are set or cleared.
pub(crate) fn set(old: u16, value: u16) -> u16 {
    if value & 0x8000 != 0 { old | value & 0x7FFF } else { old & !value }
}

/// The processor's four clocks: the address, the word in the second colour clock at the earliest, and the end.
impl Bus for Board {
    // Not inlined: hundreds of kinds of instructions use them, and the Pi has 48 KB for code that runs often.
    #[inline(never)]
    fn read(&mut self, at: u32) -> u16 {
        self.tick();
        let value = if self.overlay && at < 0x08_0000 {
            self.rom.get((at >> 1) as usize % self.rom.len().max(1)).copied().unwrap_or(0)
        } else if let Some(i) = self.memory_at(at) {
            self.wait_for_the_bus();
            self.floating = self.memory[i];
            self.floating
        } else {
            self.read_elsewhere(at)
        };
        self.tick();
        value
    }

    #[inline(never)]
    fn write(&mut self, at: u32, value: u16, lanes: u16) {
        self.tick();
        if let Some(i) = self.memory_at(at) {
            self.wait_for_the_bus();
            self.floating = value;
            self.store(i, self.memory[i] & !lanes | value & lanes);
        } else {
            self.write_elsewhere(at, value);
        }
        self.tick();
    }

    #[inline(never)]
    fn idle(&mut self, clocks: u32) {
        (0..clocks / 2).for_each(|_| self.tick());
    }

    #[inline(always)]
    fn level(&mut self) -> u8 {
        // One cycle ahead: it is the end of this one that counts.
        (self.chain >> 24) as u8
    }

    fn acknowledge(&mut self, level: u8) -> u8 {
        // A read like any other at the end of the address space: the numbers are the last words of a Kickstart.
        self.idle(4);
        self.rom.len().checked_sub(8).map_or(24 + level, |end| self.rom[end + (level & 7) as usize] as u8)
    }

    fn reset(&mut self) {
        self.reset_chips();
    }
}

impl Board {
    /// All that changes while it runs; one that is forgotten doesn't compile.
    pub(crate) fn keep_chips(&mut self, k: &mut Keeper) {
        self.voices_walk();
        let Self { memory, touched: _, overlay, floating, now, h, v, long, laced, pictures, due, changes, waiting, slots, fixed, fixed_for, taken, taken_before, cpu_waits, dmacon, con0, fetch, plane_pt, plane_mod, sprite_pt, sprite_from, sprite_to, sprite_on, copper, blitter, intreq, intena, irq_at, chain, chained, adkcon, voices, mixer, serial, cable: _, disk, drives, cias, hard, line_at, keyboard, joy, fire, second, potgo, pots, pot_waits, look, log, collisions, config: _, chip_mask: _, rom: _, shown: _ } = self;
        if k.has_memory { k.words(memory); } overlay.keep(k); floating.keep(k); now.keep(k); h.keep(k); v.keep(k); long.keep(k); laced.keep(k); pictures.keep(k); due.keep(k); changes.keep(k); waiting.keep(k); slots.keep(k); fixed.keep(k); fixed_for.keep(k); taken.keep(k); taken_before.keep(k); cpu_waits.keep(k); dmacon.keep(k); con0.keep(k); fetch.keep(k); plane_pt.keep(k); plane_mod.keep(k); sprite_pt.keep(k); sprite_from.keep(k); sprite_to.keep(k); sprite_on.keep(k); copper.keep(k); blitter.keep(k); intreq.keep(k); intena.keep(k); irq_at.keep(k); chain.keep(k); chained.keep(k); adkcon.keep(k); voices.keep(k); mixer.keep(k); serial.keep(k); disk.keep(k); drives.keep(k); cias.keep(k); if let Some(hard) = hard { hard.keep(k) } line_at.keep(k); keyboard.keep(k); joy.keep(k); fire.keep(k); second.keep(k); potgo.keep(k); pots.keep(k); pot_waits.keep(k); look.keep(k); log.keep(k); collisions.keep(k);
    }

    /// Numbers that are used without another look.
    pub(crate) fn lists_fit(&self) -> bool {
        self.waiting <= self.changes.len() && self.disk.fits() && self.keyboard.fits() && self.fetch.fits() && self.log.fits() && self.drives.iter().all(Drive::fits)
    }

    pub(crate) fn memory_size(&self) -> usize {
        2 * self.memory.len()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::cpu::Bus as _;
    use crate::blitter::Phase;
    use crate::denise::{HEIGHT, PARTS, WIDTH};
    use crate::{Amiga, Config};

    /// Programs that don't wait for the blitter change what it does in the middle: it comes to an end all the same.
    #[test]
    fn a_running_blitter_gets_other_orders() {
        let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
        let board = &mut amiga.board;
        board.set(0x096, 0x8240);
        for first in 0..64u16 {
            for then in 0..64u16 {
                for after in 0..24 {
                    for (reg, value) in [(0x040, (first & 15) << 8), (0x042, first >> 4 & 1 | first >> 2 & 8), (0x058, 2 << 6 | 2)] {
                        board.set(reg, value);
                    }
                    (0..after).for_each(|_| board.tick());
                    board.set(0x040, (then & 15) << 8);
                    board.set(0x042, then >> 4 & 1 | then >> 2 & 8);
                    (0..600).for_each(|_| board.tick());
                    assert!(board.blitter.phase == Phase::Off && !board.blitter.busy, "{first:x} {then:x} {after}");
                }
            }
        }
    }

    /// Whatever a program does with the chips. `FUZZ=300` looks longer.
    #[test]
    fn any_numbers_for_the_chips() {
        let rounds = std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(5);
        let mut n = 7u64;
        let mut next = move |most: u32| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) as u32 % most
        };
        let mut picture = std::vec![0; HEIGHT / PARTS * WIDTH];
        for _ in 0..rounds {
            let mut amiga = Amiga::new(Config::default(), &[0x4E; 0x40000]);
            amiga.board.memory.iter_mut().for_each(|w| *w = next(0x1_0000) as u16);
            amiga.board.set(0x096, 0x87FF);
            for _ in 0..60_000 {
                let value = [0, 0xFFFF, 0x7FFF, 0x8000, next(0x1_0000) as u16, 1 << next(16)][next(6) as usize];
                let at = [0xDF_F000 + next(0x100) * 2, 0xBF_D000 + next(0x20) * 0x100, 0xBF_E001 + next(16) * 0x100, next(0x100_0000)][next(4) as usize];
                if next(5) == 0 { _ = amiga.board.read(at & !1) } else { amiga.board.write(at & !1, value, [0xFF, 0xFF00, 0xFFFF][next(3) as usize]) }
                if next(30) == 0 {
                    // Everything stays on.
                    amiga.board.set(0x096, 0x8200 | next(0x800) as u16);
                }
                (0..next(60)).for_each(|_| amiga.board.tick());
                if next(2000) == 0 {
                    (0..PARTS).for_each(|part| amiga.board.shown.draw(part, &mut picture));
                }
            }
        }
    }

    #[test]
    fn buttons_pull_their_lines_down() {
        let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
        let board = &mut amiga.board;
        assert_eq!(board.read_cia(0, 0) & 0xC0, 0xC0);
        board.fire = [true, false];
        assert_eq!(board.read_cia(0, 0) & 0xC0, 0x80);
        board.fire = [false, true];
        assert_eq!(board.read_cia(0, 0) & 0xC0, 0x40);
    }

    /// Some loaders read until the index interrupt and see by the length how long the track is.
    #[test]
    fn a_transfer_at_once_stops_before_an_index_that_is_heard() {
        for heard in [false, true] {
            let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
            let board = &mut amiga.board;
            board.drives[0].insert(Some(std::vec![1; crate::DISK_SIZE].into()));
            board.disk.fast = true;
            for (reg, value) in [(3, 0xFF), (1, 0x7F), (1, 0x77), (13, if heard { 0x90 } else { 0x10 })] {
                board.write_cia(1, reg, value);
            }
            (0..200_000).for_each(|_| board.tick());
            for (reg, value) in [(0x096, 0x8210), (0x020, 0), (0x022, 0x1000), (0x024, 0xA000), (0x024, 0xA000)] {
                board.set(reg, value);
            }
            (0..1000).for_each(|_| board.tick());
            let left = board.disk.length & 0x3FFF;
            if !heard {
                assert_eq!(left, 0);
                continue;
            }
            // Not over the index, and from there on as fast as the disk turns: a word in some 112 cycles.
            assert!(left > 0x2000 - 6334, "{left:x}");
            (0..11_200).for_each(|_| board.tick());
            let more = left - (board.disk.length & 0x3FFF);
            assert!((90..110).contains(&more), "{more}");
        }
    }

    fn with_a_fast_disk() -> Amiga {
        let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
        let board = &mut amiga.board;
        board.drives[0].insert(Some(std::vec![1; crate::DISK_SIZE].into()));
        board.disk.fast = true;
        for (reg, value) in [(3, 0xFF), (1, 0x7F), (1, 0x77)] {
            board.write_cia(1, reg, value);
        }
        for (reg, value) in [(0x096, 0x8210), (0x07E, 0x4489), (0x09E, 0x8400), (0x024, 0x8000)] {
            board.set(reg, value);
        }
        amiga
    }

    /// DSKLEN still has its highest bit from the transfer before: the first write starts one, the second one starts it anew, and nothing is
    /// ready in between.
    #[test]
    fn a_transfer_at_once_is_done_once() {
        let mut amiga = with_a_fast_disk();
        let board = &mut amiga.board;
        for _ in 0..300 {
            for (reg, value) in [(0x020, 0), (0x022, 0x1000), (0x024, 0x821E)] {
                board.set(reg, value);
            }
            (0..6).for_each(|_| board.tick());
            board.set(0x024, 0x821E);
            (0..2000).for_each(|_| board.tick());
            assert_eq!((board.disk.pt, board.disk.length & 0x3FFF), (0x1000 + 2 * 0x21E, 0));
            board.tick();
        }
    }

    /// A loader that reads one sector after the other and works on each for a while.
    #[test]
    fn no_sector_is_missed_after_a_transfer_at_once() {
        for work in [1500, 5000, 20_000, 50_000] {
            let mut amiga = with_a_fast_disk();
            let board = &mut amiga.board;
            let sectors: std::vec::Vec<u32> = (0..23).map(|_| {
                for (reg, value) in [(0x020, 0), (0x022, 0x1000), (0x024, 0x821E), (0x024, 0x821E)] {
                    board.set(reg, value);
                }
                (0..work).for_each(|_| board.tick());
                // Behind the second mark, or behind the first one.
                let at = 0x1000 / 2 + (board.memory[0x1000 / 2] == 0x4489) as usize;
                let odd = (board.memory[at] as u32) << 16 | board.memory[at + 1] as u32;
                let even = (board.memory[at + 2] as u32) << 16 | board.memory[at + 3] as u32;
                ((odd & 0x5555_5555) << 1 | even & 0x5555_5555) >> 8 & 0xFF
            }).collect();
            assert!(sectors.windows(2).all(|w| w[1] == (w[0] + 1) % 11), "{work}: {sectors:?}");
        }
    }

    /// Some loaders count how long a track takes, and read it again if it was there too soon.
    #[test]
    fn a_track_read_again_takes_its_time() {
        let mut amiga = with_a_fast_disk();
        let board = &mut amiga.board;
        let mut left = |pt| {
            for (reg, value) in [(0x020, 0), (0x022, pt), (0x024, 0x99CE), (0x024, 0x99CE)] {
                board.set(reg, value);
            }
            (0..100_000).for_each(|_| board.tick());
            let left = board.disk.length & 0x3FFF;
            (0..800_000).for_each(|_| board.tick());
            assert_eq!(board.disk.length & 0x3FFF, 0);
            left
        };
        assert_eq!(left(0x1000), 0);
        assert!(left(0x1000) > 0x1500 && left(0x1000) > 0x1500);
        assert_eq!(left(0x5000), 0);
    }

    /// Until the interrupt of the picture is over, but not forever.
    #[test]
    fn the_end_of_a_transfer_at_once_waits_for_the_picture() {
        for (taken, least, most) in [(true, 5000, 5300), (false, 20_000, 30_000)] {
            let mut amiga = with_a_fast_disk();
            let board = &mut amiga.board;
            for (reg, value) in [(0x09A, 0xC010), (0x09C, 0x8010), (0x09C, 0x0002), (0x022, 0x1000), (0x024, 0x821E), (0x024, 0x821E)] {
                board.set(reg, value);
            }
            let ends = (0..60_000).find(|i| {
                if *i == 5000 && taken {
                    board.set(0x09C, 0x0010);
                }
                board.tick();
                board.intreq & 2 != 0
            });
            assert!(ends.is_some_and(|n| (least..most).contains(&n)), "{ends:?}");
        }
    }
}
