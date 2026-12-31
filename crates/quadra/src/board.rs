//! What lies where, and who interrupts: everything between the processor and the chips.

use luneo_beam_keep::kept;
use alloc::vec::Vec;

use luneo_beam_m68040::{After, Bus, Map};

use crate::adb::Adb;
use crate::clock::Clock;
use crate::floppy::Floppy;
use crate::scsi::Scsi;
use crate::serial::Serial;
use crate::sound::Sound;
use crate::via::{self, Via};
use crate::video::Video;
use crate::{ROM, TICKS, VRAM};

pub const ROM_AT: u32 = 0x4000_0000;
const VRAM_AT: u32 = 0xF900_0000;
const VIDEO_AT: u32 = 0xF980_0000;
/// Which Macintosh it is: the last long word of the chips' addresses.
const IS_AT: u32 = 0x5FFF_FFFC;
const IS: u32 = 0xA55A_2BAD;
/// The first VIA's input lines that say it as well.
const IS_TOO: u8 = 0x12;

/// Ticks between two pulses of the 60.15 Hz that everything in a Macintosh follows.
const PULSE: u64 = 13_024;

#[derive(Clone)]
pub struct Board {
    /// How much of `mem` is RAM; then come the ROM and the picture's memory.
    ram: u32,
    pub vram: u32,
    /// How many instructions make a tick now, and since when: a tick, and the count at that time.
    per_tick: u64,
    since: (u64, u64),
    /// The ROM lies over the RAM.
    over: bool,
    via1: Via,
    via2: Via,
    pub clock: Clock,
    pub adb: Adb,
    pub video: Video,
    pub sound: Sound,
    pub scsi: Scsi,
    serial: Serial,
    floppy: Floppy,
    memory: [u32; 64],
    glue: [u32; 32],
    pulse: u64,
    second: u64,
    level: u8,
    after: After,
    /// Whoever looks for what is missing: accesses to places where nothing is, with what was written, up to a limit.
    pub strange: Vec<(u32, u8, Option<u32>)>,
}

impl Board {
    pub fn new(ram: u32, per_tick: u64) -> Self {
        Self {
            ram,
            vram: ram + ROM as u32,
            per_tick,
            since: (0, 0),
            over: true,
            via1: Via::default(),
            via2: Via::default(),
            clock: Clock::default(),
            adb: Adb::default(),
            video: Video::default(),
            sound: Sound::default(),
            scsi: Scsi::default(),
            serial: Serial::default(),
            floppy: Floppy::default(),
            memory: [0; 64],
            glue: [0; 32],
            pulse: PULSE,
            second: TICKS,
            level: 0,
            after: After::default(),
            strange: Vec::new(),
        }
    }

    pub fn restart(&mut self, over: bool) {
        self.over = over;
        if over {
            (self.via1, self.via2) = Default::default();
        }
    }

    pub fn per_tick(&self) -> u64 {
        self.per_tick
    }

    /// Another speed from now on.
    pub fn set_per_tick(&mut self, n: u64, count: u64) {
        if n != self.per_tick {
            let now = self.now(count);
            // What was left of this tick is lost.
            (self.per_tick, self.since) = (n, (now, count));
        }
    }

    pub fn now(&self, count: u64) -> u64 {
        self.since.0 + (count - self.since.1) / self.per_tick
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    /// The instruction count at which somebody has to look again, at this tick at the latest.
    pub fn next(&self, end: u64) -> u64 {
        let ticks = [self.via1.next(), self.via2.next(), self.adb.next(), self.video.next, self.sound.next(), self.scsi.next(), self.serial.next(), self.pulse, self.second];
        let first = ticks.into_iter().fold(end, u64::min);
        self.since.1.saturating_add(first.saturating_sub(self.since.0).saturating_mul(self.per_tick))
    }

    pub fn look(&mut self, count: u64) {
        let now = self.now(count);
        self.via1.look(now);
        self.via2.look(now);
        if now >= self.pulse {
            self.pulse += ((now - self.pulse) / PULSE + 1) * PULSE;
            self.via1.ifr |= via::CA1;
        }
        if now >= self.second {
            self.second += TICKS;
            self.clock.seconds = self.clock.seconds.wrapping_add(1);
            self.via1.ifr |= via::CA2;
        }
        let sends = self.via1.acr & 0x10 != 0;
        if let Some(shifted) = self.adb.look(now, sends.then_some(self.via1.sr)) {
            if let Some(v) = shifted.0 {
                self.via1.sr = v;
            }
            self.via1.ifr |= via::SHIFT;
        }
        self.video.look(now);
        self.sound.look(now);
        self.scsi.look(now);
        self.serial.look(now);
        self.settle();
    }

    /// Who interrupts now.
    fn settle(&mut self) {
        let slots = self.slots();
        if slots != 0x7F {
            self.via2.ifr |= via::CA1;
        }
        if self.sound.news {
            self.via2.ifr |= via::CB1;
        }
        // As long as they want something: these two are levels, not pulses.
        // Neither is kept: the ROM sees by the request for bytes whether a drive has answered, and System 7.5 never takes the interrupt back.
        self.via2.ifr &= !(via::CA2 | via::CB2);
        self.via2.ifr |= if self.scsi.interrupts() { via::CB2 } else { 0 } | if self.scsi.wants() { via::CA2 } else { 0 };
        self.level = if self.serial.interrupts() { 4 } else if self.via2.interrupts() { 2 } else { self.via1.interrupts() as u8 };
    }

    /// The slots that interrupt, each a line that is low then: the picture's is the seventh.
    fn slots(&self) -> u8 {
        0x7F & !((self.video.interrupts() as u8) << 6)
    }

    fn inputs(&self) -> (u8, u8) {
        (IS_TOO, 0xC0 | (!self.adb.low as u8) << 3 | self.clock.data as u8)
    }

    fn strange(&mut self, at: u32, size: u8, value: Option<u32>) {
        if self.strange.len() < 1000 {
            self.strange.push((at, size, value));
        }
    }

    fn read_byte(&mut self, at: u32, now: u64) -> Option<u8> {
        let a = at & 0x3_FFFF;
        Some(match a {
            0..0x2000 => {
                let (a, b) = self.inputs();
                self.via1.read((at >> 9) as u8, now, a, b)
            }
            0x2000..0x4000 => {
                let slots = self.slots();
                self.via2.read((at >> 9) as u8, now, 0x80 | slots, 0xFF)
            }
            0x4000..0x6000 | 0xC000..0xE000 => self.serial.read((a >> 1) as u8 & 3, now),
            0x1_0000..0x1_0100 => self.scsi.read((a >> 4) as u8, now),
            0x1_4000..0x1_6000 => self.sound.read(a & 0x1FFF, now),
            0x1_E000..0x2_0000 => self.floppy.read((a >> 9) as u8 & 15, now),
            _ => return None,
        })
    }

    fn write_byte(&mut self, at: u32, now: u64, v: u8) -> Option<()> {
        let a = at & 0x3_FFFF;
        match a {
            0..0x2000 => {
                let reg = (at >> 9) as u8 & 15;
                self.via1.write(reg, now, v);
                if matches!(reg, 0 | 2) {
                    let lines = self.via1.port_b(0xFF);
                    self.clock.lines(lines & 1 != 0, lines & 2 != 0, lines & 4 != 0);
                    self.adb.lines(lines >> 4 & 3, now);
                }
            }
            0x2000..0x4000 => self.via2.write((at >> 9) as u8, now, v),
            0x4000..0x6000 | 0xC000..0xE000 => self.serial.write((a >> 1) as u8 & 3, v, now),
            0x1_0000..0x1_0100 => self.scsi.write((a >> 4) as u8, v, now),
            0x1_4000..0x1_6000 => self.sound.write(a & 0x1FFF, v, now),
            0x1_E000..0x2_0000 => self.floppy.write((a >> 9) as u8 & 15, v, now),
            _ => return None,
        }
        Some(())
    }
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        let at = page << 12;
        match at {
            _ if self.over && at < ROM as u32 => Map::Rom(self.ram + at),
            _ if at < self.ram => Map::Ram(at),
            0x4000_0000..0x5000_0000 => Map::Rom(self.ram + (at & (ROM as u32 - 1))),
            _ if at.wrapping_sub(VRAM_AT) < VRAM as u32 => Map::Ram(self.vram + (at - VRAM_AT)),
            _ => Map::Bus,
        }
    }

    fn read(&mut self, _: &mut [u8], at: u32, size: u8, count: &mut u64) -> Option<u32> {
        // A tick for each: the VIAs are as slow as that, the others nearly.
        *count += self.per_tick;
        let now = self.now(*count);
        self.after.away = true;
        let shift = 32 - (8 << size);
        let long = match at {
            // Memory that isn't there: nobody drives the lines.
            0..0x4000_0000 | VRAM_AT..VIDEO_AT => Some(0),
            IS_AT.. if at < 0x6000_0000 => Some(IS << (8 * (at & 3)) >> shift),
            0x5000_0000..0x6000_0000 => match at & 0x3_FFFF {
                a @ 0xE000..0xE100 => Some(self.memory[(a as usize / 4) & 63] << (8 * (at & 3)) >> shift),
                a @ 0x1_8000..0x1_A000 => Some(self.glue[a as usize >> 8 & 31] << (8 * (at & 3)) >> shift),
                0x1_0100..0x1_0200 => {
                    // The fast way: nobody answers when there is nothing to fetch.
                    if !self.scsi.wants() {
                        self.strange(at, size, None);
                        return None;
                    }
                    (0..1 << size).try_fold(0, |v, _| Some(v << 8 | self.scsi.read_fast(now).unwrap_or(0) as u32))
                }
                _ => (0..1 << size).try_fold(0, |v, i| Some(v << 8 | self.read_byte(at + i, now)? as u32)),
            },
            VIDEO_AT..0xF980_1000 => Some(self.video.read(at & 0xFFC) << (8 * (at & 3)) >> shift),
            // Slots without a card.
            _ => return None,
        };
        if long.is_none() {
            self.strange(at, size, None);
        }
        Some(long.unwrap_or(0))
    }

    fn write(&mut self, _: &mut [u8], at: u32, size: u8, value: u32, count: &mut u64) -> Option<()> {
        *count += self.per_tick;
        let now = self.now(*count);
        self.after.away = true;
        let known = match at {
            0..0x5000_0000 | VRAM_AT..VIDEO_AT => Some(()),
            0x5000_0000..0x6000_0000 => match at & 0x3_FFFF {
                a @ 0xE000..0xE100 => {
                    self.memory[(a as usize / 4) & 63] = value;
                    Some(())
                }
                a @ 0x1_8000..0x1_A000 => {
                    self.glue[a as usize >> 8 & 31] = value;
                    Some(())
                }
                0x1_0100..0x1_0200 => {
                    if !self.scsi.wants() {
                        self.strange(at, size, Some(value));
                        return None;
                    }
                    (0..1u32 << size).for_each(|i| {
                        self.scsi.write_fast((value >> (8 * ((1 << size) - 1 - i))) as u8, now);
                    });
                    Some(())
                }
                _ => (0..1u32 << size).try_for_each(|i| self.write_byte(at + i, now, (value >> (8 * ((1 << size) - 1 - i))) as u8)),
            },
            VIDEO_AT..0xF980_1000 => {
                self.video.write(at & 0xFFC, value);
                Some(())
            }
            _ => return None,
        };
        if known.is_none() {
            self.strange(at, size, Some(value));
        }
        Some(())
    }

    fn after(&mut self) -> After {
        self.settle();
        After { level: self.level, away: core::mem::take(&mut self.after.away) }
    }
}

kept!(Board { ram vram per_tick since over via1 via2 clock adb video sound scsi serial floppy memory glue pulse second level; after strange });

impl Board {
    /// After it was read: nothing in it leads out of a table, or into a loop without an end. `count`: of the processor.
    pub fn is_possible(&self, count: u64) -> bool {
        const FAR: u64 = 1 << 56;
        if !(1..1000).contains(&self.per_tick) || count >= FAR || self.since.1 > count || self.since.0 >= FAR {
            return false;
        }
        let now = self.now(count);
        self.adb.is_possible(now) && self.clock.is_possible() && self.video.is_possible() && self.sound.is_possible(now) && self.scsi.is_possible() && self.serial.is_possible() && now < self.second + TICKS
    }
}
