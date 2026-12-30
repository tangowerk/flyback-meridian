//! A Sound Blaster 16 (port 220h, interrupt 7, DMA 1 and 5) with its OPL3, and the speaker. Here is only what a program sees of them; what is to be
//! heard is written down as [`Event`]s with their time, and `voice.rs` makes sound of these later, perhaps on another processor.

use alloc::vec::Vec;

use luneo_beam_pc486::keep::{Keep, Keeper};
use luneo_beam_pc486::kept;

use crate::dma::Dma;
use crate::interrupts::Interrupts;
use crate::timer::Wave;

/// Unless a program chooses another one. DOSBox has it there, too, and so the settings that come with many games.
const IRQ: u8 = 7;
/// Bits of `asking`: a block of bytes, one of words.
const BYTES: u8 = 1;
const WORDS: u8 = 2;
/// Bits of `Transfer::format`.
const WIDE: u8 = 1;
const STEREO: u8 = 2;
const SIGNED: u8 = 4;
const SILENCE: u8 = 8;
/// It is recorded, or only said to be.
const INPUT: u8 = 16;
/// The two sides take turns, as on the Sound Blaster Pro: the rate counts both.
const TURNS: u8 = 32;
/// The first byte is a level.
const FIRST: u8 = 64;
/// More than this and nobody listens.
const MOST: usize = 1 << 15;

pub const CHIP: u8 = 0;
pub const LEVEL: u8 = 1;
pub const SPEAKER: u8 = 2;
/// Of the voice, and of the chip: 0 to 31 left and right.
pub const VOICE: u8 = 3;
pub const MUSIC: u8 = 4;

/// Something that changes what is heard, at this time.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Event {
    pub at: u64,
    pub kind: u8,
    pub a: u32,
    pub b: u32,
}

kept!(Event { at kind a b });

/// In the order in which they were noticed: what is played by DMA comes a little late.
#[derive(Clone, Default)]
pub struct Events(pub Vec<Event>);

impl Keep for Events {
    fn keep(&mut self, k: &mut Keeper) {
        let n = k.count(self.0.len());
        self.0.resize(n, Event::default());
        self.0.iter_mut().for_each(|e| e.keep(k));
    }
}

/// What the card plays by DMA.
#[derive(Clone, Default)]
struct Transfer {
    on: bool,
    paused: bool,
    again: bool,
    /// Not after this block.
    last: bool,
    format: u8,
    /// Bits for a sample if it is packed: 4, 3 or 2.
    packed: u8,
    rate: u32,
    /// Bytes or words of a block, and what is left of this one.
    block: u32,
    left: u32,
    /// When it began, and samples since then.
    since: u64,
    done: u64,
    /// The last byte that was packed, and how many samples are left in it; the level that these change, and by how much.
    byte: u8,
    parts: u8,
    level: u8,
    step: u8,
}

kept!(Transfer { on paused again last format packed rate block left since done byte parts level step });

#[derive(Clone)]
pub struct Sound {
    /// Instructions a second.
    speed: u64,
    pub events: Events,
    /// Which register of the chip comes next, and its two timers: their numbers, whether they run and since when, and what of them is masked.
    register: u16,
    timers: [u8; 2],
    running: u8,
    since: [u64; 2],
    masked: u8,
    over: u8,
    /// The processor of the card: a command and what belongs to it, and what it has to say.
    command: Vec<u8>,
    says: Vec<u8>,
    resetting: bool,
    speaker: bool,
    test: u8,
    rate: u32,
    size: u32,
    transfer: Transfer,
    asking: u8,
    mixer: [u8; 256],
    mixer_at: u8,
    wave: Wave,
}

kept!(Sound { speed events register timers running since masked over command says resetting speaker test rate size transfer asking mixer mixer_at wave });

/// How many bytes come after a command.
fn more(command: u8) -> usize {
    match command {
        0x10 | 0x38 | 0x40 | 0xE0 | 0xE2 | 0xE4 | 0x04 | 0x05 | 0x0F => 1,
        0x14 | 0x16 | 0x17 | 0x24 | 0x41 | 0x42 | 0x48 | 0x74..=0x77 | 0x80 | 0x0E => 2,
        0xB0..=0xCF => 3,
        _ => 0,
    }
}

impl Transfer {
    fn channels(&self) -> u64 {
        if self.format & STEREO != 0 { 2 } else { 1 }
    }

    /// Samples in a byte or word.
    fn in_one(&self) -> u32 {
        [1, 1, 4, 3, 2][self.packed as usize]
    }

    /// The next sample of a packed byte: the level goes up or down, by more the faster it does.
    fn unpack(&mut self) -> u8 {
        self.parts -= 1;
        // The upper bits come first. Of 3 bits there are two, and one of 2.
        let bits = match self.packed {
            4 => self.byte >> (4 * self.parts) & 15,
            3 if self.parts > 0 => self.byte >> (3 * self.parts - 1) & 7,
            3 => (self.byte & 3) << 1,
            _ => self.byte >> (2 * self.parts) & 3,
        };
        let sign = 1 << (self.packed - 1);
        let (n, most) = ((bits & (sign - 1)) as i32, sign as i32 - 1);
        // Halves of a step are lost in the smallest one.
        let by = match (self.packed, self.step) {
            (_, 0) => n,
            (3, 4) => 5 * (2 * n + 1),
            (_, s) => (2 * n + 1) << (s - 1),
        };
        self.level = (self.level as i32 + if bits & sign != 0 { -by } else { by }).clamp(0, 255) as u8;
        let (up, highest) = match self.packed {
            4 => (n >= 5, 3),
            3 => (n == most, 4),
            _ => (n == most, 5),
        };
        if up {
            self.step = (self.step + 1).min(highest);
        } else if n == 0 {
            self.step = self.step.saturating_sub(1);
        }
        self.level
    }
}

impl Sound {
    pub fn new(speed: u64) -> Self {
        let mut new = Self {
            speed, events: Events::default(), register: 0, timers: [0; 2], running: 0, since: [0; 2], masked: 0, over: 0, command: Vec::new(), says: Vec::new(), resetting: false, speaker: false, test: 0,
            rate: 11_025, size: 0, transfer: Transfer::default(), asking: 0, mixer: [0; 256], mixer_at: 0, wave: Wave::Still(false),
        };
        new.reset_mixer(0);
        new
    }

    fn say(&mut self, at: u64, kind: u8, a: u32, b: u32) {
        if self.events.0.len() >= MOST {
            self.events.0.clear();
        }
        self.events.0.push(Event { at, kind, a, b });
    }

    /// The speaker does something else now.
    /// `tick`: instructions for one of the timer's.
    pub fn speaker(&mut self, wave: Wave, tick: u64, now: u64) {
        if wave != self.wave {
            self.wave = wave;
            let (kind, since, length) = wave.numbers();
            // The time that the wave counts from is before that of the event, or after it if it waits.
            self.say(now, SPEAKER | kind << 4, ((since * tick) as i64 - now as i64) as i32 as u32, length * tick as u32);
        }
    }

    // The chip.

    /// Ports 388h to 38Bh.
    pub fn write_chip(&mut self, port: u16, v: u8, now: u64) {
        if port & 1 == 0 {
            self.register = v as u16 | (port & 2) << 7;
            return;
        }
        match self.register {
            2 | 3 => self.timers[self.register as usize - 2] = v,
            4 if v & 0x80 != 0 => self.over = 0,
            4 => {
                self.settle(now);
                let started = v & 3 & !self.running;
                (0..2).filter(|i| started & 1 << i != 0).for_each(|i| self.since[i] = now);
                (self.running, self.masked) = (v & 3, v >> 5 & 3);
            }
            _ => self.say(now, CHIP, self.register as u32, v as u32),
        }
    }

    /// Whether a timer has run over since it was started.
    fn settle(&mut self, now: u64) {
        for i in 0..2 {
            // 80 and 320 µs for each step.
            let time = (256 - self.timers[i] as u64) * self.speed * [80, 320][i] / 1_000_000;
            let gone = now.saturating_sub(self.since[i]);
            if self.running & 1 << i != 0 && gone >= time {
                self.since[i] = now - gone % time.max(1);
                // The first timer has the upper bit. Whoever masks it doesn't hear of it.
                self.over |= (0x40 >> i) & !((self.masked & 1) << 5 | (self.masked & 2) << 5);
            }
        }
    }

    pub fn read_chip(&mut self, port: u16, now: u64) -> u8 {
        if port & 3 != 0 {
            return 0xFF;
        }
        self.settle(now);
        self.over | if self.over != 0 { 0x80 } else { 0 }
    }

    // The card.

    /// Ports 220h to 22Fh.
    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        match port & 15 {
            at @ 0..4 => self.write_chip(at, v, now),
            at @ 8..10 => self.write_chip(at - 8, v, now),
            4 => self.mixer_at = v,
            5 => self.write_mixer(v, now),
            6 => {
                if self.resetting && v & 1 == 0 {
                    (self.command, self.says) = (Vec::new(), Vec::from([0xAA]));
                    (self.transfer, self.asking, self.speaker) = (Transfer::default(), 0, false);
                    self.say(now, LEVEL, 0, 0);
                }
                self.resetting = v & 1 != 0;
            }
            12 => {
                self.command.push(v);
                if self.command.len() > more(self.command[0]) {
                    let c = core::mem::take(&mut self.command);
                    self.obey(&c, now);
                }
            }
            _ => {}
        }
    }

    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        match port & 15 {
            at @ 0..4 => self.read_chip(at, now),
            at @ 8..10 => self.read_chip(at - 8, now),
            4 => self.mixer_at,
            5 => match self.mixer_at {
                0x82 => self.asking,
                at => self.mixer[at as usize],
            },
            10 => match self.says.len() {
                0 => 0xFF,
                // The last word stays there.
                1 => self.says.pop().unwrap_or(0xFF),
                _ => self.says.remove(0),
            },
            // It always takes the next byte.
            12 => 0x7F,
            14 => {
                self.asking &= !BYTES;
                0x7F | (!self.says.is_empty() as u8) << 7
            }
            15 => {
                self.asking &= !WORDS;
                0xFF
            }
            _ => 0xFF,
        }
    }

    pub fn asks(&self, interrupts: &mut Interrupts) {
        let line = [9, 5, 7, 10].into_iter().zip(0..).find(|(_, bit)| self.mixer[0x80] & 1 << bit != 0).map_or(IRQ, |(line, _)| line);
        interrupts.line(line, self.asking != 0);
    }

    fn obey(&mut self, c: &[u8], now: u64) {
        let word = |i: usize| c[i] as u32 | (c[i + 1] as u32) << 8;
        let pro = if self.mixer[0x0E] & 2 != 0 { STEREO | TURNS } else { 0 };
        match c[0] {
            0x10 => self.level(now, [(c[1] as i16 - 128) << 8; 2]),
            0x14 => self.begin(now, pro, 0, word(1) + 1, false),
            0x91 => self.begin(now, pro, 0, self.size, false),
            0x1C | 0x90 => self.begin(now, pro, 0, self.size, true),
            0x24 => self.begin(now, INPUT, 0, word(1) + 1, false),
            0x2C | 0x98 => self.begin(now, INPUT, 0, self.size, true),
            0x99 => self.begin(now, INPUT, 0, self.size, false),
            0x20 => self.says.push(0x80),
            // The odd one begins with a level.
            0x16 | 0x17 => self.begin(now, (c[0] & 1) * FIRST, 2, word(1) + 1, false),
            0x74 | 0x75 => self.begin(now, (c[0] & 1) * FIRST, 4, word(1) + 1, false),
            0x76 | 0x77 => self.begin(now, (c[0] & 1) * FIRST, 3, word(1) + 1, false),
            0x1F => self.begin(now, FIRST, 2, self.size, true),
            0x7D => self.begin(now, FIRST, 4, self.size, true),
            0x7F => self.begin(now, FIRST, 3, self.size, true),
            0x40 => self.rate = 1_000_000 / (256 - c[1] as u32),
            0x41 | 0x42 => self.rate = ((c[1] as u32) << 8 | c[2] as u32).clamp(4000, 48_000),
            0x48 => self.size = word(1) + 1,
            0x80 => self.begin(now, SILENCE, 0, word(1) + 1, false),
            0xB0..=0xCF => {
                let bits = [(c[0] < 0xC0, WIDE), (c[1] & 0x20 != 0, STEREO), (c[1] & 0x10 != 0, SIGNED), (c[0] & 8 != 0, INPUT)];
                let format = bits.into_iter().filter(|(set, _)| *set).fold(0, |all, (_, bit)| all | bit);
                self.begin(now, format, 0, word(2) + 1, c[0] & 4 != 0);
            }
            0xD0 | 0xD5 => self.transfer.paused = true,
            0xD4 | 0xD6 if self.transfer.paused => {
                self.transfer.paused = false;
                (self.transfer.since, self.transfer.done) = (now, 0);
            }
            0x45 | 0x47 => self.transfer.last = false,
            0xD9 | 0xDA => self.transfer.last = true,
            0xD1 => self.speaker = true,
            0xD3 => self.speaker = false,
            0xD8 => self.says.push(if self.speaker { 0xFF } else { 0 }),
            0xE0 => self.says.push(!c[1]),
            0xE1 => self.says.extend([4, 5]),
            0xE3 => self.says.extend(b"COPYRIGHT (C) CREATIVE TECHNOLOGY LTD, 1992.\0"),
            0xE4 => self.test = c[1],
            0xE8 => self.says.push(self.test),
            0xF2 => self.asking |= BYTES,
            0xF3 => self.asking |= WORDS,
            0xF8 => self.says.push(0),
            _ => {}
        }
    }

    /// What was read from a state can't end in nonsense.
    pub fn is_possible(&self, speed: u64) -> bool {
        let t = &self.transfer;
        let good = matches!(t.packed, 0 | 2..=4) && t.rate > 0 && t.block > 0 && t.parts <= 4 && t.step <= 5 && t.done < 1 << 36 && t.since < 1 << 60;
        self.speed == speed && (good || !t.on) && t.packed <= 4 && self.command.len() <= 3
    }

    fn level(&mut self, at: u64, level: [i16; 2]) {
        self.say(at, LEVEL, level[0] as u16 as u32, level[1] as u16 as u32);
    }

    fn begin(&mut self, now: u64, format: u8, packed: u8, block: u32, again: bool) {
        let block = block.max(1);
        let rate = if format & TURNS != 0 { self.rate / 2 } else { self.rate };
        self.transfer = Transfer { on: true, again, format, packed, rate: rate.max(1), block, left: block, since: now, level: 0x80, ..Transfer::default() };
    }

    /// The next time that it interrupts, if nobody stops it.
    pub fn next(&self) -> u64 {
        let t = &self.transfer;
        if !t.on || t.paused {
            return !0;
        }
        let samples = (t.left as u64 * t.in_one() as u64 + t.parts as u64).div_ceil(t.channels());
        t.since + ((t.done + samples) * self.speed).div_ceil(t.rate as u64)
    }

    /// What was played up to now.
    pub fn advance(&mut self, mem: &[u8], ram: u32, dma: &mut Dma, now: u64) {
        while self.transfer.on && !self.transfer.paused {
            let t = &self.transfer;
            let at = t.since + (t.done * self.speed).div_ceil(t.rate as u64);
            let ends = t.left == 0 && t.parts == 0;
            if at > now {
                return;
            }
            if ends {
                self.asking |= if t.format & WIDE != 0 { WORDS } else { BYTES };
                let t = &mut self.transfer;
                if !t.again || t.last {
                    t.on = false;
                    return;
                }
                t.left = t.block;
            }
            let mut level = [0i16; 2];
            for level in level.iter_mut().take(self.transfer.channels() as usize) {
                let Some(v) = self.sample(mem, ram, dma) else {
                    // Nobody has given it a channel yet: it waits.
                    (self.transfer.since, self.transfer.done) = (now + self.speed / 10_000, 0);
                    return;
                };
                *level = v;
            }
            if self.transfer.channels() == 1 {
                level[1] = level[0];
            }
            self.transfer.done += 1;
            if self.transfer.format & INPUT == 0 {
                self.level(at, level);
            }
        }
    }

    fn sample(&mut self, mem: &[u8], ram: u32, dma: &mut Dma) -> Option<i16> {
        let t = &mut self.transfer;
        if t.packed > 0 && t.parts > 0 {
            return Some((t.unpack() as i16 - 128) << 8);
        }
        if t.left == 0 {
            return Some(0);
        }
        if t.format & SILENCE != 0 {
            t.left -= 1;
            return Some(0);
        }
        let byte = |at: u32| if at < ram { mem[at as usize] } else { 0xFF };
        let chosen = self.mixer[0x81];
        let first = [0, 1, 3].into_iter().find(|c| chosen & 1 << c != 0).unwrap_or(1);
        let wide = t.format & WIDE != 0;
        let v = match (5..8).find(|c| chosen & 1 << c != 0) {
            Some(channel) if wide => {
                let (at, _) = dma.next(channel)?;
                [byte(at), byte(at + 1)]
            }
            _ if wide => [byte(dma.next(first)?.0), dma.next(first).map_or(0, |(at, _)| byte(at))],
            _ => [0, byte(dma.next(first)?.0)],
        };
        t.left -= 1;
        if t.format & FIRST != 0 {
            t.format &= !FIRST;
            t.level = v[1];
            return Some((t.level as i16 - 128) << 8);
        }
        if t.packed > 0 {
            (t.byte, t.parts) = (v[1], t.in_one() as u8);
            return Some((t.unpack() as i16 - 128) << 8);
        }
        let v = i16::from_le_bytes(v);
        Some(if t.format & SIGNED != 0 { v } else { v ^ i16::MIN })
    }

    // Its mixer.

    fn reset_mixer(&mut self, now: u64) {
        self.mixer = [0; 256];
        // All as loud as it can be. Interrupt 7, channels 1 and 5.
        self.mixer[0x30..0x36].fill(0xF8);
        (self.mixer[0x80], self.mixer[0x81]) = (4, 0x22);
        self.alias();
        self.say_volumes(now);
    }

    /// The registers of the older cards show the same volumes with four bits.
    fn alias(&mut self) {
        for (old, new) in [(0x22, 0x30), (0x04, 0x32), (0x26, 0x34)] {
            self.mixer[old] = self.mixer[new] & 0xF0 | self.mixer[new + 1] >> 4;
        }
    }

    fn say_volumes(&mut self, now: u64) {
        let two = |m: &[u8; 256], at: usize| [m[at] >> 3, m[at + 1] >> 3].map(|v| v as u32);
        let (all, voice, music) = (two(&self.mixer, 0x30), two(&self.mixer, 0x32), two(&self.mixer, 0x34));
        // Two attenuations one behind the other: 62 is as loud as it can be.
        self.say(now, VOICE, all[0] + voice[0], all[1] + voice[1]);
        self.say(now, MUSIC, all[0] + music[0], all[1] + music[1]);
    }

    fn write_mixer(&mut self, v: u8, now: u64) {
        let at = self.mixer_at as usize;
        match at {
            0 => return self.reset_mixer(now),
            0x82 => return,
            _ => self.mixer[at] = v,
        }
        if let Some((_, new)) = [(0x22, 0x30), (0x04, 0x32), (0x26, 0x34)].into_iter().find(|(old, _)| *old == at) {
            // The lowest bit as the upper ones, so that the loudest is the loudest.
            (self.mixer[new], self.mixer[new + 1]) = (v & 0xF0 | (v >> 4 & 1) << 3, v << 4 | (v & 1) << 3);
        }
        self.alias();
        if matches!(at, 0x22 | 0x04 | 0x26 | 0x30..=0x35) {
            self.say_volumes(now);
        }
    }
}
