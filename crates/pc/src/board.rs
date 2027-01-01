//! What is around the processor: which address and which port belongs to whom, and who has to be looked after next.

use alloc::{boxed::Box, vec::Vec};

use flyback_pc486::{Bus, Map, Planes, kept};

use crate::clock::{self, Clock};
use crate::disk::Disk;
use crate::dma::Dma;
use crate::high;
use crate::interrupts::Interrupts;
use crate::keyboard::Keyboard;
use crate::serial::{self, Serial};
use crate::sound::Sound;
use crate::timer::{Timer, Wave};
use crate::vga::Vga;
use crate::{Config, ROMS};

/// How long the processor works at most before somebody looks at the devices, in ticks of the timer: some 200 µs.
const STEP: u64 = 240;

#[derive(Clone)]
pub struct Board {
    /// Instructions for a tick.
    pub speed: u64,
    pub ram: u32,
    pub interrupts: Interrupts,
    timer: Timer,
    pub dma: Dma,
    pub keyboard: Keyboard,
    pub clock: Clock,
    pub disk: Disk,
    pub has_disk: bool,
    pub vga: Vga,
    pub sound: Sound,
    /// Port 61h: the gate of the third counter, and whether the speaker hears it.
    speaker: u8,
    fast_a20: bool,
    reset: bool,
    pub said: Option<Vec<u8>>,
    pub serial: Option<Box<Serial>>,
}

kept!(Board { speed ram interrupts timer dma keyboard clock disk has_disk vga sound speaker fast_a20 reset; said serial });

impl Board {
    pub fn new(config: &Config, ram: usize) -> Self {
        let speed = config.speed.0.max(1) as u64;
        let mut clock = Clock::new(config.date);
        let kb = |kb: usize| [kb as u8, (kb >> 8) as u8];
        let above = kb((ram >> 10) - 1024);
        // Equipment: a coprocessor, a mouse. Memory below and above 1 MB. The first disk to start from is the hard disk.
        clock.memory[0x14] = 6;
        clock.memory[0x15..0x17].copy_from_slice(&kb(640));
        clock.memory[0x17..0x19].copy_from_slice(&above);
        clock.memory[0x30..0x32].copy_from_slice(&above);
        clock.memory[0x3D] = 2;
        if config.sectors > 0 {
            clock.memory[0x12] = 0xF0;
        }
        let period = config.speed.rate() * 1000 / config.pictures.max(1) as u64;
        Self {
            speed,
            ram: ram as u32,
            interrupts: Interrupts::default(),
            timer: Timer::default(),
            dma: Dma::default(),
            keyboard: Keyboard::default(),
            clock,
            disk: Disk::new(config.sectors),
            has_disk: config.sectors > 0,
            // A write some 80 ns, a read 250.
            vga: Vga::new(ram, 0xA_0000, period, [speed.div_ceil(10), speed.div_ceil(3)]),
            sound: Sound::new(config.speed.rate()),
            speaker: 0,
            fast_a20: false,
            reset: false,
            said: None,
            serial: config.modem.then(|| Box::new(Serial::new(config.speed.rate()))),
        }
    }

    pub fn micros(&self, now: u64) -> u64 {
        // The ticks first: 2^64 of these are far away.
        now / self.speed * 1_000_000 / crate::timer::RATE as u64
    }

    fn clock_now(&self, now: u64) -> u64 {
        now / self.speed * clock::RATE as u64 / crate::timer::RATE as u64
    }

    pub fn a20(&self) -> bool {
        self.keyboard.a20 || self.fast_a20
    }

    pub fn take_reset(&mut self) -> bool {
        core::mem::take(&mut self.reset) | core::mem::take(&mut self.keyboard.reset)
    }

    /// When somebody has to look at the devices again.
    pub fn next(&self, now: u64) -> u64 {
        let clock = self.clock.next().saturating_mul(crate::timer::RATE as u64) / clock::RATE as u64;
        self.timer.next().min(clock.saturating_add(1)).saturating_mul(self.speed).min(self.sound.next()).min(self.serial.as_ref().map_or(u64::MAX, |s| s.next())).clamp(now + 1, now + STEP * self.speed)
    }

    /// All devices up to now, and their lines.
    pub fn advance(&mut self, mem: &[u8], now: u64, coprocessor: bool) {
        self.sound.advance(mem, self.ram, &mut self.dma, now);
        self.sound.asks(&mut self.interrupts);
        let micros = self.micros(now);
        if self.timer.has_risen(now / self.speed) {
            self.interrupts.pulse(0);
        }
        self.keyboard.advance(micros);
        let [key, mouse] = self.keyboard.asks();
        self.interrupts.line(1, key);
        self.interrupts.line(12, mouse);
        let asks = self.clock.has_asked(self.clock_now(now));
        self.interrupts.line(8, asks);
        self.disk.advance(micros);
        self.interrupts.line(14, self.disk.asks());
        if let Some(serial) = &mut self.serial {
            serial.advance(now);
            self.interrupts.line(4, serial.asks());
        }
        if coprocessor {
            self.interrupts.pulse(13);
        }
    }

    fn read_port(&mut self, port: u16, now: u64) -> u8 {
        match port {
            0x00..=0x0F | 0x80..=0x8F | 0xC0..=0xDF => self.dma.read(port),
            0x20 | 0x21 | 0xA0 | 0xA1 => self.interrupts.read(port),
            0x40..=0x43 => self.timer.read(port, now / self.speed),
            0x60 | 0x64 => {
                let v = self.keyboard.read(port, self.micros(now));
                let [key, mouse] = self.keyboard.asks();
                self.interrupts.line(1, key);
                self.interrupts.line(12, mouse);
                v
            }
            0x61 => {
                let tick = now / self.speed;
                // Bit 4 turns over with every refresh of the memory, 15 µs: delays are measured by it.
                self.speaker & 15 | (((tick / 18) & 1) as u8) << 4 | (self.timer.output(2, tick) as u8) << 5
            }
            0x71 => {
                let v = self.clock.read(self.clock_now(now));
                self.interrupts.line(8, false);
                v
            }
            0x92 => (self.fast_a20 as u8) << 1,
            0x1F1..=0x1F7 if self.has_disk => {
                let v = self.disk.read(port & 7, self.micros(now));
                self.interrupts.line(14, self.disk.asks());
                v
            }
            0x3F6 if self.has_disk => self.disk.read(8, self.micros(now)),
            0x220..=0x22F => {
                let v = self.sound.read(port, now);
                self.sound.asks(&mut self.interrupts);
                v
            }
            0x388..=0x38B => self.sound.read_chip(port, now),
            0x3B0..=0x3DF => self.vga.input(port, now),
            serial::PORT..=0x3FF if let Some(serial) = &mut self.serial => {
                let v = serial.read(port, now);
                self.interrupts.line(4, serial.asks());
                v
            }
            0x402 if self.said.is_some() => 0xE9,
            _ => 0xFF,
        }
    }

    /// True: it may interrupt now, or something else is different.
    fn write_port(&mut self, port: u16, v: u8, now: u64) -> bool {
        match port {
            0x00..=0x0F | 0x81..=0x8F | 0xC0..=0xDF => self.dma.write(port, v),
            0x20 | 0x21 | 0xA0 | 0xA1 => {
                self.interrupts.write(port, v);
                return true;
            }
            0x40..=0x43 => {
                self.timer.write(port, v, now / self.speed);
                if port >= 0x42 {
                    self.speak(now);
                }
                return port & 3 == 0;
            }
            0x60 | 0x64 => {
                self.keyboard.write(port, v, self.micros(now));
                return true;
            }
            0x61 => {
                self.speaker = v;
                self.timer.set_gate(v & 1 != 0, now / self.speed);
                self.speak(now);
            }
            0x70 => self.clock.select(v),
            0x71 => {
                self.clock.write(v, self.clock_now(now));
                return true;
            }
            0x92 => {
                self.fast_a20 = v & 2 != 0;
                if !self.fast_a20 {
                    self.keyboard.a20 = false;
                }
                self.reset |= v & 1 != 0;
                return true;
            }
            0xF0 | 0xF1 => self.interrupts.line(13, false),
            0x1F1..=0x1F7 if self.has_disk => {
                self.disk.write(port & 7, v, self.micros(now));
                self.interrupts.line(14, self.disk.asks());
                return port == 0x1F7;
            }
            0x3F6 if self.has_disk => {
                self.disk.write(8, v, self.micros(now));
                return true;
            }
            0x220..=0x22F => {
                self.sound.write(port, v, now);
                self.sound.asks(&mut self.interrupts);
                // It may have to interrupt soon.
                return port == 0x22C;
            }
            0x388..=0x38B => self.sound.write_chip(port, v, now),
            serial::PORT..=0x3FF => {
                if let Some(serial) = &mut self.serial {
                    serial.write(port, v, now);
                    self.interrupts.line(4, serial.asks());
                    return true;
                }
            }
            0x402 => {
                if let Some(said) = &mut self.said {
                    said.push(v);
                }
            }
            _ => {}
        }
        false
    }

    /// The speaker may do something else now.
    fn speak(&mut self, now: u64) {
        let wave = if self.speaker & 2 != 0 { self.timer.wave(now / self.speed) } else { Wave::Still(false) };
        self.sound.speaker(wave, self.speed, now);
    }

    /// What an access to a port costs: about 0.4 µs, and the data of the disk half of it. A sound card is behind the slow bus: programs measure
    /// with a hundred of these whether its timer of 80 µs runs.
    fn wait(&self, port: u16) -> u64 {
        match port {
            0x1F0 => self.speed / 5,
            0x220..=0x22F | 0x388..=0x38B => self.speed * 3 / 2,
            _ => self.speed / 2,
        }
    }
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        const FIRST: u32 = 0x10_0000 - (ROMS >> 12) as u32;
        match page {
            0..0xA0 => Map::Ram(page << 12),
            0xA0..0xC0 if self.vga.is_plain(page) => Map::Ram(page << 12),
            0xA0..0xC0 => self.high_page(page),
            // The ROM of the graphics card; above it there is room for others and for memory managers.
            0xC0..0xC9 | 0xE0..0x100 => Map::Ram(page << 12),
            0xC9..0xE0 => Map::Bus,
            _ if page < self.ram >> 12 => Map::Ram(page << 12),
            _ if page >= FIRST => Map::Rom(self.ram + high::MEMORY as u32 + ((page - FIRST) << 12)),
            _ => self.high_page(page),
        }
    }

    fn read(&mut self, mem: &mut [u8], at: u32, size: u8, now: &mut u64) -> u32 {
        match at.wrapping_sub(0xA_0000) {
            at @ 0..0x2_0000 => self.vga.read(mem, at, size, now),
            _ => !0,
        }
    }

    fn write(&mut self, mem: &mut [u8], at: u32, size: u8, value: u32, now: &mut u64) {
        if let at @ 0..0x2_0000 = at.wrapping_sub(0xA_0000) {
            self.vga.write(mem, at, size, value, now);
        }
    }

    fn input(&mut self, port: u16, size: u8, now: &mut u64) -> u32 {
        *now += self.wait(port);
        if matches!(port, 0x1CE | 0x1CF) && size == 1 {
            return self.vga.high.input(port) as u32;
        }
        if port == 0x1F0 && size > 0 && self.has_disk {
            self.disk.advance(self.micros(*now));
            return self.disk.read_data(1 << size);
        }
        (0..1u16 << size).fold(0, |v, i| v | (self.read_port(port.wrapping_add(i), *now) as u32) << (8 * i))
    }

    fn is_steady(&self, port: u16) -> bool {
        // Nobody has connected a joystick. Many games ask for one all the time.
        port == 0x201
    }

    fn steady_for(&self, port: u16, now: u64) -> u64 {
        if matches!(port, 0x3BA | 0x3DA) { self.vga.steady_for(port, now) } else { 0 }
    }

    fn planes(&self) -> Option<Planes> {
        self.vga.as_planes()
    }

    fn output(&mut self, mem: &mut [u8], port: u16, size: u8, value: u32, now: &mut u64) -> bool {
        *now += self.wait(port);
        if port == 0x1F0 && size > 0 && self.has_disk {
            self.disk.write_data(value, 1 << size);
            return self.disk.asked().is_some();
        }
        if matches!(port, 0x1CE | 0x1CF) && size == 1 {
            return self.vga.output_high(mem, port, value as u16, *now);
        }
        (0..1u16 << size).fold(false, |look, i| {
            let (port, v) = (port.wrapping_add(i), (value >> (8 * i)) as u8);
            look | if (0x3B0..0x3E0).contains(&port) { self.write_vga(mem, port, v, *now) } else { self.write_port(port, v, *now) }
        })
    }

    fn acknowledge(&mut self) -> u8 {
        self.interrupts.acknowledge()
    }
}

impl Board {
    /// A page of the graphics card's memory, if a large picture is shown.
    fn high_page(&self, page: u32) -> Map {
        self.vga.high.page(page).map_or(Map::Bus, |at| Map::Ram(self.vga.planes as u32 + at))
    }

    fn write_vga(&mut self, mem: &[u8], port: u16, v: u8, now: u64) -> bool {
        if self.vga.is_seen(port, v) {
            self.vga.catch_up(mem, now);
        }
        self.vga.output(port, v);
        self.vga.changed
    }
}
