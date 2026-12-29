//! Paula's four voices and its serial line. The disk is in floppy.rs.

use alloc::vec::Vec;

use crate::board::{Board, NEVER, Taken, set, slot};
use crate::state::{kept, kept_kinds};

/// Colour clocks per second of a machine for PAL.
pub const CLOCK: u64 = 3_546_895;

/// The states of the manual's diagram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    /// The first word is on its way, then the second one.
    First,
    Second,
    High,
    Low,
}

#[derive(Clone, Debug)]
pub struct Voice {
    /// When the period of this sample is over.
    pub at: u64,
    state: State,
    /// Where the sample begins, and where it is.
    start: u32,
    pt: u32,
    length: u16,
    left: u16,
    period: u16,
    volume: u16,
    volume_now: u16,
    data: u16,
    buffer: u16,
    /// It wants a word, and from the beginning.
    wants: bool,
    again: bool,
    /// The slot of this line is for it.
    granted: bool,
    /// The end of the sample was reached: an interrupt comes with the next one.
    tells: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            at: NEVER,
            state: State::Idle,
            start: 0,
            pt: 0,
            length: 0,
            left: 0,
            period: 0,
            volume: 0,
            volume_now: 0,
            data: 0,
            buffer: 0,
            wants: false,
            again: false,
            granted: false,
            tells: false,
        }
    }
}

/// The voices become samples: each is the mean of its time.
#[derive(Clone, Debug)]
pub struct Mixer {
    pub out: Vec<[i16; 2]>,
    /// 1/65536 colour clocks per sample; 0: no sound.
    step: u64,
    levels: [i32; 4],
    area: [i64; 2],
    /// Up to here it is done, in 1/65536 colour clocks, and there the sample ends.
    done: u64,
    end: u64,
    /// The power light is on: so is the second filter.
    pub filter: bool,
    /// How much of a sample goes through the first one, then the factors of the second one.
    first: f32,
    second: [f32; 4],
    held: [[f32; 3]; 2],
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            out: Vec::new(),
            step: 0,
            levels: [0; 4],
            area: [0; 2],
            done: 0,
            end: 0,
            filter: true,
            first: 1.0,
            second: [0.0; 4],
            held: [[0.0; 3]; 2],
        }
    }
}

impl Mixer {
    pub fn set_rate(&mut self, now: u64, rate: u32) {
        let step = (CLOCK << 16).checked_div(rate as u64).unwrap_or(0);
        if step == self.step {
            // To begin anew would click.
            return;
        }
        self.step = step;
        (self.done, self.end, self.area) = (now << 16, (now << 16) + self.step, [0; 2]);
        self.out.clear();
        if rate > 0 {
            const PI: f32 = core::f32::consts::PI;
            // The machine's own low pass, about 4.9 kHz, and Butterworth at 3.3 kHz.
            let x = 2.0 * PI * 4900.0 / rate as f32;
            self.first = x / (1.0 + x);
            let w = PI * 3275.0 / rate as f32;
            let k = w + w * w * w / 3.0 + 2.0 * w * w * w * w * w / 15.0;
            let norm = 1.0 / (1.0 + k * core::f32::consts::SQRT_2 + k * k);
            self.second = [k * k * norm, 2.0 * (k * k - 1.0) * norm, (1.0 - k * core::f32::consts::SQRT_2 + k * k) * norm, 0.0];
        }
    }

    pub fn is_on(&self) -> bool {
        self.step != 0
    }

    pub fn run(&mut self, now: u64) {
        if self.step == 0 {
            return;
        }
        let to = now << 16;
        // Two voices on each side, 0 and 3 on the left.
        let now = [self.levels[0] + self.levels[3], self.levels[1] + self.levels[2]];
        while self.end <= to {
            let span = (self.end - self.done) as i64;
            let mut sample = [0; 2];
            for side in 0..2 {
                let mean = (self.area[side] + now[side] as i64 * span) / self.step as i64;
                self.area[side] = 0;
                sample[side] = self.filtered(side, mean as f32);
            }
            self.out.push(sample);
            self.done = self.end;
            self.end += self.step;
        }
        let span = (to - self.done) as i64;
        (0..2).for_each(|s| self.area[s] += now[s] as i64 * span);
        self.done = to;
    }

    fn filtered(&mut self, side: usize, x: f32) -> i16 {
        let h = &mut self.held[side];
        h[0] += (x - h[0]) * self.first;
        let mut y = h[0];
        let [b, a1, a2, _] = self.second;
        // It goes on in silence, so that switching it doesn't click.
        let through = b * y + h[1];
        h[1] = 2.0 * b * y - a1 * through + h[2];
        h[2] = b * y - a2 * through;
        if self.filter {
            y = through;
        }
        // Two voices at most: 2 * 128 * 64 = 16384.
        (y * 1.9).clamp(-32768.0, 32767.0) as i16
    }
}

impl Board {
    fn voice_dma(&self, c: usize) -> bool {
        self.adk_dma() & (0x200 | 1 << c) == 0x200 | 1 << c
    }

    /// Paula sees the DMA bits earlier than Agnus.
    fn adk_dma(&self) -> u16 {
        self.serial.dma
    }

    pub(crate) fn voices_enabled(&mut self, value: u16) {
        let before: [bool; 4] = core::array::from_fn(|c| self.voice_dma(c));
        self.serial.dma = set(self.serial.dma, value) & 0x7FF;
        for (c, before) in before.into_iter().enumerate() {
            match (before, self.voice_dma(c), self.voices[c].state) {
                (false, true, State::Idle) => self.voice_starts(c),
                (true, false, State::First | State::Second) => self.voices[c].state = State::Idle,
                _ => {}
            }
        }
    }

    fn voice_starts(&mut self, c: usize) {
        let v = &mut self.voices[c];
        v.left = v.length;
        v.wants = true;
        v.state = State::First;
        self.voice_tells(c);
    }

    fn voice_tells(&mut self, c: usize) {
        if core::mem::take(&mut self.voices[c].tells) {
            self.request_at(7 + c, self.now + 1);
        }
    }

    /// At the beginning of a line Agnus hears what the voices want.
    pub(crate) fn voice_line(&mut self, c: usize) {
        let v = &mut self.voices[c];
        v.granted |= core::mem::take(&mut v.wants);
        if core::mem::take(&mut v.again) {
            v.pt = v.start;
        }
    }

    pub(crate) fn voice_slot(&mut self, c: usize) {
        if core::mem::take(&mut self.voices[c].granted) {
            self.taken = Taken::Slot(slot::AUDIO + c as u8);
            let value = self.fetch_chip(self.voices[c].pt);
            self.voices[c].pt = self.voices[c].pt.wrapping_add(2);
            self.voice_word(c, value);
        }
    }

    /// AUDxDAT, by DMA or the processor.
    fn voice_word(&mut self, c: usize, value: u16) {
        self.voices[c].data = value;
        if self.voice_dma(c) {
            match self.voices[c].state {
                State::Idle => self.voice_starts(c),
                State::First => {
                    let v = &mut self.voices[c];
                    (v.wants, v.again, v.state) = (true, true, State::Second);
                    if v.left != 1 {
                        v.left = v.left.wrapping_sub(1);
                    }
                    self.request_at(7 + c, self.now + 1);
                }
                State::Second => {
                    self.voice_high(c);
                    self.voices[c].wants |= self.voice_next(c);
                }
                _ => {
                    let v = &mut self.voices[c];
                    if v.left != 1 {
                        v.left = v.left.wrapping_sub(1);
                    } else {
                        (v.left, v.again, v.tells) = (v.length, true, true);
                    }
                }
            }
        } else if self.voices[c].state == State::Idle && self.intreq >> (7 + c) & 1 == 0 {
            self.voice_high(c);
            self.request_at(7 + c, self.now + 1);
        }
    }

    /// It modulates the volume or the period of the next voice.
    fn modulates(&self, c: usize) -> (bool, bool) {
        (self.adkcon >> c & 1 != 0, self.adkcon >> (4 + c) & 1 != 0)
    }

    /// The next word is needed after the first byte already.
    fn voice_next(&self, c: usize) -> bool {
        let (volume, period) = self.modulates(c);
        volume || !period
    }

    fn voice_period(&mut self, c: usize) {
        let period = self.voices[c].period;
        self.voices[c].at = self.now + if period == 0 { 0x1_0000 } else { period as u64 };
        self.soon(self.voices[c].at);
    }

    fn voice_level(&mut self, c: usize, byte: u8) {
        self.mixer.run(self.now);
        let (volume, period) = self.modulates(c);
        // Who modulates isn't heard.
        let volume = if volume || period { 0 } else { self.voices[c].volume_now };
        self.mixer.levels[c] = byte as i8 as i32 * volume as i32;
    }

    fn voice_high(&mut self, c: usize) {
        self.voice_period(c);
        let data = self.voices[c].data;
        self.voices[c].volume_now = self.voices[c].volume;
        if self.modulates(c).0 {
            if c < 3 {
                self.voices[c + 1].volume = (data & 0x7F).min(64);
            }
        } else {
            self.voices[c].buffer = data;
        }
        self.voices[c].state = State::High;
        self.voice_level(c, (self.voices[c].buffer >> 8) as u8);
    }

    pub(crate) fn period_over(&mut self, c: usize) {
        let dma = self.voice_dma(c);
        if self.voices[c].state == State::High {
            self.voice_period(c);
            if self.modulates(c).1 {
                if c < 3 {
                    self.voices[c + 1].period = self.voices[c].data;
                }
                self.voice_word_over(c, dma);
            }
            self.voices[c].state = State::Low;
            self.voice_level(c, self.voices[c].buffer as u8);
        } else if self.voices[c].state == State::Low && (dma || self.intreq >> (7 + c) & 1 == 0) {
            self.voice_high(c);
            if self.voice_next(c) {
                self.voice_word_over(c, dma);
            }
        } else {
            (self.voices[c].at, self.voices[c].state) = (NEVER, State::Idle);
        }
    }

    fn voice_word_over(&mut self, c: usize, dma: bool) {
        if dma {
            self.voices[c].wants = true;
            self.voice_tells(c);
        } else {
            self.request_at(7 + c, self.now + 1);
        }
    }

    pub(crate) fn write_voice(&mut self, reg: u16, value: u16) {
        let c = (reg as usize - 0xA0) / 16;
        let v = &mut self.voices[c];
        match reg & 14 {
            0 => v.start = v.start & 0xFFFF | (value as u32) << 16,
            2 => v.start = v.start & !0xFFFF | (value & 0xFFFE) as u32,
            4 => v.length = value,
            6 => v.period = value,
            8 => v.volume = (value & 0x7F).min(64),
            10 => self.voice_word(c, value),
            _ => {}
        }
    }
}

/// The serial port. What it sends comes back to nobody, but in its time.
#[derive(Clone, Debug)]
pub struct Serial {
    pub at: u64,
    pub period: u16,
    next: Option<u16>,
    busy: bool,
    /// What was sent, for tests that talk this way.
    pub sent: Vec<u8>,
    /// Paula's view of DMACON.
    pub dma: u16,
}

impl Default for Serial {
    fn default() -> Self {
        Self { at: NEVER, period: 0, next: None, busy: false, sent: Vec::new(), dma: 0 }
    }
}

impl Board {
    pub(crate) fn serial_send(&mut self, value: u16) {
        // A word without a single bit is none.
        self.serial.next = (value != 0).then_some(value);
        if !self.serial.busy {
            self.serial_step();
        }
    }

    pub(crate) fn serial_step(&mut self) {
        self.serial.at = NEVER;
        self.serial.busy = false;
        if let Some(word) = self.serial.next.take() {
            self.serial.busy = true;
            if self.serial.sent.len() < 4096 {
                self.serial.sent.push(word as u8);
            }
            let bits = 17 - word.leading_zeros() as u64;
            self.serial.at = self.now + bits * ((self.serial.period & 0x7FFF) as u64 + 1);
            self.soon(self.serial.at);
            self.request_at(0, self.now + 2);
        }
    }

    pub(crate) fn serial_status(&self) -> u16 {
        (self.intreq >> 11 & 1) << 14 | (self.serial.next.is_none() as u16) << 13 | (!self.serial.busy as u16) << 12 | 1 << 11
    }
}

kept_kinds!(State { Idle First Second High Low });
kept!(Voice { at state start pt length left period volume volume_now data buffer wants again granted tells });
kept!(Mixer { step levels area done end filter first second held; out });
kept!(Serial { at period next busy dma; sent });
