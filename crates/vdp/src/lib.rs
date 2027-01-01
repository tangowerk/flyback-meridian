//! Sega's video chip, the 315-5313 of the Mega Drive: two planes that scroll, one of them with a window in front, and 80 sprites; its memory is 64 KB that only it can reach. Whatever a
//! processor wants there waits in a queue of four words until a slot is free ([`times`]), and so does what the chip moves by itself. Its clock is that of the whole console, 53 MHz.
//!
//! It is always as far as somebody has looked ([`Vdp::run`]): in between nobody can tell. A line is drawn when it is through, and as far as the beam is before something changes that is seen.
//!
//! What the chip has of its predecessor in the Master System (mode 4, a port of 8 bits) isn't here yet. It has the same line of slots and the same colours' end: a second `draw`, and ports of its own.
//! The sound of both is in `crates/sn76489`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod draw;
mod memory;
mod sprites;
pub mod times;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use flyback_ym2610::state::{Keep, Keeper};
use times::{EVENTS, Event, KINDS, Kind, LINE};

/// Dots of a line with what is beside the picture, and lines with what is above and below: 240 of them with 60 Hz. A line of 256 dots leaves some at the end.
pub const WIDTH: usize = 346;
pub const HEIGHT: usize = 288;
/// Dots to the left of the picture.
pub const LEFT: usize = 13;

/// Clocks until an interrupt that was just allowed gets to the processor.
const LATE: u64 = 60;

/// Bits of the status.
const QUEUE_EMPTY: u16 = 0x200;
const QUEUE_FULL: u16 = 0x100;
const CALLED: u16 = 0x80;
const TOO_MANY: u16 = 0x40;
const HIT: u16 = 0x20;
const SECOND_FIELD: u16 = 0x10;
const BLANK: u16 = 8;
const GAP: u16 = 4;
const MOVES: u16 = 2;
const PAL: u16 = 1;

/// Where a word goes, by the lower four bits of its order.
const VRAM: u8 = 1;
const CRAM: u8 = 3;
const VSRAM: u8 = 5;

#[derive(Clone, Copy, Default)]
struct Word {
    to: u8,
    at: u32,
    data: u16,
}

/// What the chip moves by itself.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Moves {
    #[default]
    Nothing,
    /// From the processor's memory: it waits until somebody gives the words, [`Vdp::take`].
    Bus,
    /// It fills its memory, as soon as it is told with what.
    FillWaits,
    Fill,
    Copy,
}

/// How the lines of a picture are counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lace {
    No,
    /// Both fields show the same.
    Same,
    /// Twice as many lines.
    Double,
}

pub struct Vdp {
    vram: Box<[u8; 0x1_0000]>,
    cram: [u16; 64],
    vsram: [u16; 40],
    regs: [u8; 32],
    /// The order for the ports: what and where, and whether its second half is missing.
    code: u8,
    at: u32,
    half: bool,
    queue: [Word; 4],
    first: u8,
    waits: u8,
    /// Memory takes and gives a word in two halves: one of them is through.
    begun: bool,
    /// The word that was read in advance; whether it is there, and whether one is wanted.
    ahead: u16,
    is_ahead: bool,
    wants: bool,
    moves: Moves,
    copied: u8,
    /// Both counters as they were when somebody wanted them to stand still.
    still: u16,
    /// Until when the level of its interrupts is still this one.
    late: u64,
    level_before: u8,
    pal: bool,
    called: bool,
    line_called: bool,
    too_many: bool,
    hit: bool,
    second: bool,
    /// Lines until the next call.
    lines_left: u8,
    /// The line, from the first one of the picture on, when it began, the next slot that nobody has looked at, and which event comes next.
    line: u16,
    began: u64,
    slot: u16,
    event: u8,
    /// Of this line, as they were at its beginning.
    wide: bool,
    scroll: [u16; 2],
    /// How far both planes are scrolled down as a whole, read at the same time.
    down: [u16; 2],
    /// Columns of it that are fetched, and dots that are shown.
    fetched: u8,
    shown: i16,
    sprites: sprites::Sprites,
    /// When the interrupt came at the end of the last picture, for the processor of the sound.
    pub called_at: u64,
    /// Pictures that are over, and when the last one was.
    pub pictures: u32,
    pub over_at: u64,

    /// Whether a colour is seen where the beam is while it is written, as the real one has it.
    pub dots: bool,

    // All below follows from the rest, or is only looked at.
    /// Dots of both planes: colour, palette, and whether it is in front. 16 more on the left for the first column.
    planes: [[u8; 384]; 2],
    /// Normal, dark, bright.
    colours: [u32; 192],
    pub frame: Vec<u32>,
    /// For each line of the frame whether it has 320 dots.
    pub wides: [bool; HEIGHT],
    /// The time of the next event.
    next: u64,
}

impl Clone for Vdp {
    fn clone(&self) -> Self {
        Self { vram: self.vram.clone(), frame: self.frame.clone(), sprites: self.sprites.clone(), ..*self }
    }
}

impl Keep for Vdp {
    fn keep(&mut self, k: &mut Keeper) {
        let Self {
            vram, cram, vsram, regs, code, at, half, queue, first, waits, begun, ahead, is_ahead, wants, moves, copied, still, late, level_before, pal, called, line_called, too_many, hit, second, lines_left, line, began, slot, event, wide, scroll, down, fetched, shown,
            sprites, called_at, pictures, over_at, planes: _, colours: _, frame: _, wides: _, next: _, dots: _,
        } = self;
        k.bytes(&mut vram[..]);
        for word in queue {
            let Word { to, at, data } = word;
            [to as &mut dyn Keep, at, data].into_iter().for_each(|p| p.keep(k));
        }
        let mut kind = [Moves::Nothing, Moves::Bus, Moves::FillWaits, Moves::Fill, Moves::Copy].iter().position(|m| m == moves).unwrap_or(0) as u8;
        for part in [
            &mut kind as &mut dyn Keep, cram, vsram, regs, code, at, half, first, waits, begun, ahead, is_ahead, wants, copied, still, late, level_before, pal, called, line_called, too_many, hit, second, lines_left, line, began, slot, event, wide, scroll, down, fetched, shown, sprites,
            called_at, pictures, over_at,
        ] {
            part.keep(k);
        }
        *moves = [Moves::Nothing, Moves::Bus, Moves::FillWaits, Moves::Fill, Moves::Copy].get(kind as usize).copied().unwrap_or_default();
        k.refuse_if(kind > 4 || *first > 3 || *waits > 4 || *event > 6 || *slot > 211 || *line > 313 || *fetched > 21 || !(-(LEFT as i16)..=WIDTH as i16).contains(shown) || *at > 0x1_FFFF);
    }
}

impl Vdp {
    pub fn new(pal: bool) -> Self {
        // Behind the first line without a picture, so that the first picture is a whole one.
        let mut new = Self {
            vram: memory::empty(), cram: [0; 64], vsram: [0; 40], regs: [0; 32], code: 0, at: 0, half: false, queue: [Word::default(); 4], first: 0, waits: 0, begun: false, ahead: 0, is_ahead: false, wants: false, moves: Moves::Nothing, copied: 0, still: 0, late: 0, level_before: 0, pal,
            called: false, line_called: false, too_many: false, hit: false, second: false, lines_left: 0, line: 225, began: 0, slot: 0, event: 0, wide: false, scroll: [0; 2], down: [0; 2], fetched: 0, shown: -(LEFT as i16), sprites: sprites::Sprites::default(),
            called_at: 0, pictures: 0, over_at: 0, planes: [[0; 384]; 2], colours: [0; 192], frame: vec![0; WIDTH * HEIGHT], wides: [false; HEIGHT], next: 0, dots: true,
        };
        new.renew();
        new
    }

    /// The pin: memories stay, and time goes on.
    pub fn reset(&mut self) {
        (self.regs, self.code, self.at, self.half, self.waits, self.begun, self.moves, self.wants, self.called, self.line_called) = ([0; 32], 0, 0, false, 0, false, Moves::Nothing, false, false, false);
    }

    /// After a state was loaded: what follows from it.
    pub fn renew(&mut self) {
        // Of a damaged state: nothing that is added to them goes over.
        [&mut self.began, &mut self.called_at, &mut self.over_at, &mut self.late].into_iter().for_each(|t| *t = (*t).min(1 << 61));
        (0..64).for_each(|i| self.set_colours(i));
        self.slot = self.slot.min(self.kind().slots);
        self.next = self.time_of_next();
    }

    #[inline]
    fn kind(&self) -> &'static Kind {
        &KINDS[self.wide as usize]
    }

    #[inline]
    fn time_of_next(&self) -> u64 {
        let kind = self.kind();
        self.began + kind.clocks[kind.at[self.event as usize % 7] as usize] as u64
    }

    fn time(&self, slot: u16) -> u64 {
        self.began + self.kind().clocks[slot.min(211) as usize] as u64
    }

    /// Lines that the program fills: 224 or 240.
    pub fn height(&self) -> u16 {
        if self.regs[1] & 8 != 0 { 240 } else { 224 }
    }

    pub fn lace(&self) -> Lace {
        match self.regs[12] >> 1 & 3 {
            1 => Lace::Same,
            3 => Lace::Double,
            _ => Lace::No,
        }
    }

    /// The last picture was the second one of two that belong together.
    pub fn is_second(&self) -> bool {
        self.second
    }

    /// Lines of the picture under way, with those that nobody sees. With two fields one has a line more than the other: half a line each.
    fn lines(&self) -> u16 {
        match (self.pal, self.lace() == Lace::No) {
            (true, true) => 313,
            (true, false) => 313 - self.second as u16,
            (false, true) => 262,
            (false, false) => 262 + !self.second as u16,
        }
    }

    /// Clocks of a picture, and of the two fields together.
    pub fn clocks_of_two(&self) -> u32 {
        let lines = match (self.pal, self.lace() == Lace::No) {
            (true, true) => 626,
            (true, false) => 625,
            (false, true) => 524,
            (false, false) => 525,
        };
        lines * LINE
    }

    #[inline]
    fn is_on(&self) -> bool {
        self.regs[1] & 0x40 != 0
    }

    /// Of the line itself, and of the tail that belongs to the next one: whether the memory has nothing to fetch.
    #[inline]
    fn blank(&self) -> [bool; 2] {
        let (line, last, height) = (self.line, self.lines() - 1, self.height());
        let off = !self.is_on();
        [off || line >= height && line != last, off || line + 1 >= height && line + 1 < last]
    }

    /// When the level of its interrupts may change next without anybody doing anything.
    #[inline(always)]
    pub fn wakes(&self) -> u64 {
        self.next
    }

    /// The level of its interrupts. Right after one was allowed it is still what it was: the processor does one more instruction then.
    #[inline(always)]
    pub fn level(&self, now: u64) -> u8 {
        if now < self.late { self.level_before } else { self.level_now() }
    }

    #[inline(always)]
    fn level_now(&self) -> u8 {
        if self.called && self.regs[1] & 0x20 != 0 {
            6
        } else if self.line_called && self.regs[0] & 0x10 != 0 {
            4
        } else {
            0
        }
    }

    /// The processor has taken an interrupt. The chip isn't told which one: it forgets the highest that is allowed by now.
    pub fn acknowledge(&mut self) {
        if self.called && self.regs[1] & 0x20 != 0 { self.called = false } else { self.line_called = false }
    }

    /// Something waits for a free slot.
    #[inline]
    fn is_busy(&self) -> bool {
        self.waits > 0 || self.wants || matches!(self.moves, Moves::Fill | Moves::Copy)
    }

    /// Goes on up to this clock.
    #[inline]
    pub fn run(&mut self, now: u64) {
        if self.is_busy() {
            self.run_busy(now);
        } else {
            while self.next <= now {
                self.happen();
            }
        }
    }

    fn run_busy(&mut self, now: u64) {
        while self.is_busy() {
            let free = self.kind().next(self.slot, self.blank());
            if free < self.kind().at[self.event as usize % 7] {
                if self.time(free) > now {
                    return;
                }
                self.slot = free + 1;
                self.access();
            } else if self.next <= now {
                self.happen();
            } else {
                return;
            }
        }
        while self.next <= now {
            self.happen();
        }
    }

    /// Up to the next free slot, and uses it. When it is over.
    fn wait(&mut self) -> u64 {
        loop {
            let free = self.kind().next(self.slot, self.blank());
            if free < self.kind().at[self.event as usize % 7] {
                self.slot = free + 1;
                self.access();
                return self.time(free + 1);
            }
            self.happen();
        }
    }

    /// Something new waits from now on: slots that are over don't count any more.
    fn catch_up(&mut self, now: u64) {
        let slot = self.kind().slot(now.saturating_sub(self.began) as u32) + 1;
        self.slot = self.slot.max(slot);
    }

    #[inline(never)]
    fn happen(&mut self) {
        let kind = self.kind();
        let event = EVENTS[self.event as usize % 7];
        self.slot = self.slot.max(kind.at[self.event as usize % 7]);
        self.event += 1;
        match event {
            Event::Begin => self.begin(),
            Event::Blank => {
                if self.line == self.height() {
                    self.called = true;
                    self.called_at = self.next;
                    self.second = self.lace() != Lace::No && !self.second;
                }
            }
            Event::Fetched => self.fetch_sprites(),
            Event::Count => {
                // The step to line 0 counts already: with 1 in the register the first one comes as line 1 begins.
                if self.line >= self.height() && self.line + 1 < self.lines() {
                    self.lines_left = self.regs[10];
                } else if self.lines_left == 0 {
                    (self.lines_left, self.line_called) = (self.regs[10], true);
                } else {
                    self.lines_left -= 1;
                }
            }
            Event::Shown => {
                self.show(WIDTH as i32 - LEFT as i32);
                if self.line + 1 == self.height() {
                    (self.pictures, self.over_at) = (self.pictures.wrapping_add(1), self.next);
                }
            }
            Event::Sprites => self.draw_sprites(),
            Event::Over => {
                self.began += LINE as u64;
                self.line = if self.line + 1 >= self.lines() { 0 } else { self.line + 1 };
                (self.slot, self.event) = (0, 0);
                self.wide = self.regs[12] & 1 != 0;
            }
        }
        self.next = self.time_of_next();
    }

    /// The number of the line as sprites and planes see it: -1 for the one before the first.
    fn row(&self, line: u16) -> Option<i32> {
        let lines = self.lines();
        let line = line % lines;
        if line < self.height() { Some(line as i32) } else { (line + 1 == lines).then_some(-1) }
    }

    /// How the processor sees where the beam is: down and across.
    pub fn counters(&mut self, now: u64) -> u16 {
        if self.regs[0] & 2 != 0 {
            return self.still;
        }
        self.run(now);
        let kind = self.kind();
        let slot = kind.slot(now.saturating_sub(self.began) as u32);
        let mut line = if slot >= kind.at[3] { self.line + 1 } else { self.line };
        if line >= self.lines() {
            line = 0;
        }
        // It jumps so that the last one before the picture is always 1FFh.
        let last = match (self.pal, self.height()) {
            (true, 224) => 0x102,
            (true, _) => 0x10A,
            (false, _) => 0xEA,
        };
        let line = if line > last { 0x200 - (self.lines() - line) } else { line };
        let down = match self.lace() {
            Lace::No => line,
            Lace::Same => line & 0xFE | line >> 8 & 1,
            Lace::Double => line << 1 & 0xFE | line >> 7 & 1,
        };
        (down & 0xFF) << 8 | kind.counter(slot) as u16
    }

    /// Without looking: nothing is forgotten by it.
    pub fn status(&self, now: u64) -> u16 {
        let kind = self.kind();
        let slot = kind.slot(now.saturating_sub(self.began) as u32);
        let next = self.line + (slot >= kind.at[3]) as u16;
        let blank = !self.is_on() || next >= self.height() && next + 1 < self.lines();
        let flags = [
            (self.waits == 0, QUEUE_EMPTY), (self.waits == 4, QUEUE_FULL), (self.called, CALLED), (self.too_many, TOO_MANY), (self.hit, HIT), (self.second, SECOND_FIELD), (blank, BLANK), (slot < kind.gap[0] || slot >= kind.gap[1], GAP),
            (self.moves != Moves::Nothing, MOVES), (self.pal, PAL),
        ];
        flags.iter().filter(|(is, _)| *is).fold(0, |all, (_, bit)| all | bit)
    }

    /// The same for the processor: its order has to begin anew, and two of the flags are gone.
    pub fn read_status(&mut self, now: u64) -> u16 {
        self.run(now);
        let status = self.status(now);
        (self.half, self.too_many, self.hit) = (false, false, false);
        status
    }

    /// A word of an order, or a register.
    pub fn control(&mut self, now: u64, v: u16) {
        self.run(now);
        if core::mem::take(&mut self.half) {
            self.code = self.code & 3 | (v >> 2) as u8 & 0x3C;
            self.at = self.at & 0x3FFF | (v as u32 & 7) << 14;
            if self.code & 0x20 == 0 || self.regs[1] & 0x10 == 0 {
                self.code &= 0x1F;
                (self.wants, self.is_ahead, self.begun) = (self.code & 1 == 0, false, self.begun && self.waits > 0);
                self.catch_up(now);
                return;
            }
            self.moves = match self.regs[23] >> 6 {
                2 => Moves::FillWaits,
                3 => Moves::Copy,
                _ => Moves::Bus,
            };
            self.wants = false;
            self.catch_up(now);
            return;
        }
        // The address goes straight to where it is counted.
        (self.code, self.at) = (self.code & 0x3C | (v >> 14) as u8, self.at & 0x1_C000 | v as u32 & 0x3FFF);
        if v & 0xC000 == 0x8000 {
            self.set_register(now, (v >> 8) as u8 & 0x1F, v as u8);
        } else {
            // What is still to be read ahead isn't any more: it would count this address up before its other half is there.
            (self.half, self.wants) = (true, false);
        }
    }

    pub fn register(&self, i: usize) -> u8 {
        self.regs[i & 31]
    }

    fn set_register(&mut self, now: u64, i: u8, v: u8) {
        // Without the bit for this mode the chip knows only the registers of its predecessor.
        if i > 23 || i > 10 && self.regs[1] & 4 == 0 {
            return;
        }
        let old = self.regs[i as usize];
        if old == v {
            return;
        }
        let slot = self.kind().slot(now.saturating_sub(self.began) as u32);
        if i == 0 && old & 2 == 0 {
            self.still = self.counters(now);
        }
        match i {
            10 | 15 | 19..=23 => {}
            // What is behind everything, and whether anything is there, is seen at once.
            1 | 7 => {
                self.fetch(slot);
                self.show(self.kind().dot(slot));
                if i == 1 && (old ^ v) & 0x40 != 0 {
                    self.sprites.switched(v & 0x40 != 0, slot, self.kind());
                }
            }
            12 => {
                self.fetch(slot);
                self.show(self.kind().dot(slot));
            }
            _ => self.fetch(slot),
        }
        let before = self.level(now);
        self.regs[i as usize] = v;
        if self.level_now() > before {
            (self.late, self.level_before) = (now + LATE, before);
        }
    }

    /// A word for the port of the data. When the processor can go on.
    pub fn write(&mut self, now: u64, v: u16) -> u64 {
        self.run(now);
        self.half = false;
        let mut then = now;
        while self.waits >= 4 {
            then = self.wait();
        }
        self.catch_up(then);
        self.push(v);
        then
    }

    #[inline]
    fn push(&mut self, data: u16) {
        self.queue[(self.first + self.waits) as usize & 3] = Word { to: self.code & 15, at: self.at, data };
        self.waits += 1;
        self.at = (self.at + self.regs[15] as u32) & 0x1_FFFF;
    }

    /// A word from the port of the data, and when it is there.
    pub fn read(&mut self, now: u64) -> (u16, u64) {
        self.run(now);
        self.half = false;
        let mut then = now;
        // Whoever has ordered to write and reads hangs the real one. This one gives what is there.
        while !self.is_ahead && self.wants {
            then = self.wait();
        }
        let v = self.ahead;
        if self.code & 1 == 0 {
            (self.is_ahead, self.wants) = (false, true);
            self.catch_up(then);
        }
        (v, then)
    }

    /// Whether it wants words from the processor's memory now.
    #[inline]
    pub fn wants_bus(&self) -> bool {
        self.moves == Moves::Bus
    }

    fn length(&self) -> u32 {
        match u16::from_le_bytes([self.regs[19], self.regs[20]]) as u32 {
            0 => 0x1_0000,
            n => n,
        }
    }

    /// One less. False: that was the last one.
    fn one_less(&mut self) -> bool {
        let left = u16::from_le_bytes([self.regs[19], self.regs[20]]).wrapping_sub(1);
        [self.regs[19], self.regs[20]] = left.to_le_bytes();
        left != 0
    }

    fn next_source(&mut self) -> u32 {
        let low = u16::from_le_bytes([self.regs[21], self.regs[22]]);
        // The upper part stays: it goes round within 128 KB.
        [self.regs[21], self.regs[22]] = low.wrapping_add(1).to_le_bytes();
        low as u32
    }

    /// Takes them, while the processor stands still: one for each slot as long as there is room in the queue, and none for two whenever the memory is refreshed. When the processor has its bus back.
    pub fn take(&mut self, now: u64, mut word: impl FnMut(u32) -> u16) -> u64 {
        self.run(now);
        self.catch_up(now);
        let bank = (self.regs[23] as u32 & 0x7F) << 17;
        let mut pause = 0;
        loop {
            while self.slot >= self.kind().at[self.event as usize % 7] {
                self.happen();
            }
            let (kind, slot) = (self.kind(), self.slot);
            self.slot += 1;
            if self.waits > 0 && kind.next(slot, self.blank()) == slot {
                self.access();
            }
            if kind.refresh[slot as usize] {
                pause = 2;
            }
            if pause > 0 {
                pause -= 1;
            } else if self.waits < 4 {
                let from = bank | self.next_source() << 1;
                self.push(word(from));
                if !self.one_less() {
                    self.moves = Moves::Nothing;
                    self.code &= 0x1F;
                    return self.time(slot + 1);
                }
            }
        }
    }

    /// How many words [`Vdp::take`] will take.
    pub fn takes(&self) -> u32 {
        self.length()
    }

    /// In a slot that is free.
    fn access(&mut self) {
        if self.waits > 0 {
            let word = self.queue[self.first as usize & 3];
            // A word for the large memory goes there in two halves.
            if word.to == VRAM && self.regs[1] & 0x80 == 0 && !self.begun {
                self.begun = true;
                return;
            }
            self.begun = false;
            self.put(word);
            (self.first, self.waits) = ((self.first + 1) & 3, self.waits - 1);
            if self.moves == Moves::FillWaits {
                self.moves = Moves::Fill;
            }
            return;
        }
        match self.moves {
            Moves::Fill => self.fill(),
            Moves::Copy => self.copy(),
            _ if self.wants => {
                if self.code & 15 == 0 && !self.begun {
                    self.begun = true;
                    return;
                }
                self.ahead = self.get();
                (self.begun, self.wants, self.is_ahead) = (false, false, true);
                self.at = (self.at + self.regs[15] as u32) & 0x1_FFFF;
            }
            _ => {}
        }
    }

    fn fill(&mut self) {
        match self.code & 15 {
            VRAM => {
                // The upper half of the word that came last.
                let last = self.queue[self.first.wrapping_sub(1) as usize & 3].data;
                self.put_byte(self.at as usize ^ 1, (last >> 8) as u8);
            }
            // Here it takes the one that will be written over next.
            to => self.put(Word { to, at: self.at, data: self.queue[self.first as usize & 3].data }),
        }
        self.at = (self.at + self.regs[15] as u32) & 0x1_FFFF;
        self.next_source();
        if !self.one_less() {
            (self.moves, self.code) = (Moves::Nothing, self.code & 0x1F);
        }
    }

    fn copy(&mut self) {
        if !self.begun {
            self.copied = self.vram[u16::from_le_bytes([self.regs[21], self.regs[22]]) as usize ^ 1];
            self.begun = true;
            return;
        }
        self.begun = false;
        self.put_byte(self.at as usize ^ 1, self.copied);
        self.next_source();
        self.at = (self.at + self.regs[15] as u32) & 0x1_FFFF;
        if !self.one_less() {
            (self.moves, self.code) = (Moves::Nothing, self.code & 0x1F);
        }
    }

    /// Where in the line the next slot is: for changes that are made in it.
    fn here(&self) -> u16 {
        self.slot.saturating_sub(1)
    }
}
