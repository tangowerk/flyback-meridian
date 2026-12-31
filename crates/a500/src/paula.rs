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

/// DMA brings a voice one word per line at most. With a period below 124 (PAL: 123) "the audio DMA will not have had enough time to retrieve the
/// next data sample and the previous sample will be reused" (Hardware Reference Manual, Limitations on Selection of Sampling Period). That it is
/// both bytes of the word that come again and again, and that this goes down to a period of 1, isn't said there: it follows from the manual's
/// diagram of the states, and nobody has compared it with a real one. Up to this period there are four bytes or more in a line; above it walking
/// is as quick.
const SHORT: u16 = 56;

/// A voice that says the same two bytes again and again, without anything else that comes of it: nobody has to walk through its periods.
#[derive(Clone, Copy, Debug, Default)]
struct Wave {
    /// Colour clocks of each byte; 0: there is none.
    period: u64,
    /// When the first one began.
    from: u64,
    levels: [i32; 2],
}

impl Wave {
    /// All levels together from its beginning until then, in the mixer's time.
    fn sum(&self, until: u64) -> i64 {
        let (time, period) = (until - (self.from << 16), self.period << 16);
        let (turns, rest) = (time / (2 * period), (time % (2 * period)) as i64);
        let [a, b] = self.levels.map(i64::from);
        let period = period as i64;
        (a + b) * period * turns as i64 + a * rest.min(period) + b * (rest - period).max(0)
    }
}

/// The voices become samples: each is the mean of its time.
#[derive(Clone, Debug)]
pub struct Mixer {
    pub out: Vec<[i16; 2]>,
    /// 1/65536 colour clocks per sample; 0: no sound.
    step: u64,
    levels: [i32; 4],
    /// Instead of a level.
    waves: [Wave; 4],
    /// How many there are.
    waving: u8,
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
            waves: [Wave::default(); 4],
            waving: 0,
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
        while self.end <= to {
            let more = self.since(self.end);
            let mut sample = [0; 2];
            for side in 0..2 {
                let mean = (self.area[side] + more[side]) / self.step as i64;
                self.area[side] = 0;
                sample[side] = self.filtered(side, mean as f32);
            }
            self.out.push(sample);
            self.done = self.end;
            self.end += self.step;
        }
        let more = self.since(to);
        (0..2).for_each(|s| self.area[s] += more[s]);
        self.done = to;
    }

    /// What is heard on each side from `done` until then. Two voices on each, 0 and 3 on the left.
    #[inline(always)]
    fn since(&self, until: u64) -> [i64; 2] {
        let (span, l) = ((until - self.done) as i64, &self.levels);
        let steady = [(l[0] + l[3]) as i64 * span, (l[1] + l[2]) as i64 * span];
        if self.waving == 0 { steady } else { self.waves_since(until, steady) }
    }

    #[inline(never)]
    fn waves_since(&self, until: u64, mut all: [i64; 2]) -> [i64; 2] {
        for (c, wave) in self.waves.iter().enumerate().filter(|(_, w)| w.period != 0) {
            // Voices 0 and 3 are left.
            all[[0, 1, 1, 0][c]] += wave.sum(until) - wave.sum(self.done);
        }
        all
    }

    /// The power light. What was heard until now went through the filter as it was: whoever walks has said so already.
    pub fn set_filter(&mut self, now: u64, on: bool) {
        if on != self.filter && self.waving > 0 {
            self.run(now);
        }
        self.filter = on;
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

    /// It only repeats itself from here on: this byte has just begun, and all it could tell or change is told and changed.
    #[inline(never)]
    fn voice_repeats(&mut self, c: usize) {
        if self.voices[c].period > SHORT {
            return;
        }
        let v = &self.voices[c];
        let (volume, period) = self.modulates(c);
        let same = |n: usize| c == 3 || match n {
            0 => self.voices[c + 1].volume == (v.data & 0x7F).min(64),
            _ => self.voices[c + 1].period == v.data,
        };
        let steady = (1..=SHORT).contains(&v.period) && self.voice_dma(c) && v.wants && !v.tells && v.volume_now == v.volume
            && (volume || v.buffer == v.data) && (!volume || same(0)) && (!period || same(1));
        #[cfg(test)]
        let steady = steady && !tests::WALKS.get();
        if steady {
            let mut levels = [(v.buffer >> 8) as u8, v.buffer as u8].map(|b| self.voice_volume(c) * b as i8 as i32);
            if v.state == State::Low {
                levels.swap(0, 1);
            }
            self.mixer.waves[c] = Wave { period: v.period as u64, from: self.now, levels };
            self.mixer.levels[c] = 0;
            self.mixer.waving += 1;
            self.voices[c].at = NEVER;
        }
    }

    /// Somebody changes something about this voice: here it is as if it had walked all the time, up to and with this colour clock.
    #[inline(always)]
    fn voice_walks(&mut self, c: usize, until: u64) {
        if self.mixer.waves[c].period != 0 {
            self.wave_ends(c, until);
        }
    }

    #[inline(never)]
    fn wave_ends(&mut self, c: usize, until: u64) {
        self.mixer.run(self.now);
        let wave = core::mem::take(&mut self.mixer.waves[c]);
        self.mixer.waving -= 1;
        let bytes = (until - wave.from) / wave.period;
        let last = wave.from + bytes * wave.period;
        self.mixer.levels[c] = wave.levels[bytes as usize & 1];
        // It wants a word at every other byte, as it did at the first one; who modulates both at each.
        let wanted = if self.modulates(c) == (true, true) { last } else { last - (bytes & 1) * wave.period };
        let line = self.now - self.h as u64;
        let v = &mut self.voices[c];
        if bytes & 1 != 0 {
            v.state = if v.state == State::High { State::Low } else { State::High };
        }
        v.wants = wanted >= line;
        v.at = last + wave.period;
        let at = v.at;
        self.soon(at);
    }

    #[inline(never)]
    pub(crate) fn voices_walk(&mut self) {
        (0..4).for_each(|c| self.voice_walks(c, self.now));
    }

    pub(crate) fn voices_enabled(&mut self, value: u16) {
        self.voices_walk();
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
        // One that repeats itself has said so in every line.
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
        self.voice_walks(c, self.now);
        self.next_walks(c, self.now);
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
        self.mixer.levels[c] = byte as i8 as i32 * self.voice_volume(c);
    }

    fn voice_volume(&self, c: usize) -> i32 {
        // Who modulates isn't heard.
        if self.modulates(c) == (false, false) { self.voices[c].volume_now as i32 } else { 0 }
    }

    /// The one that this one modulates.
    fn next_walks(&mut self, c: usize, until: u64) {
        if c < 3 && self.modulates(c) != (false, false) {
            self.voice_walks(c + 1, until);
        }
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
        // Its own byte that may begin right now comes behind this one.
        self.next_walks(c, self.now - 1);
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
            if !self.voice_next(c) {
                self.voice_repeats(c);
            }
        } else if self.voices[c].state == State::Low && (dma || self.intreq >> (7 + c) & 1 == 0) {
            self.voice_high(c);
            if self.voice_next(c) {
                self.voice_word_over(c, dma);
                self.voice_repeats(c);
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
        if matches!(reg & 14, 6 | 8) {
            // Also the one that would write there again.
            (c.saturating_sub(1)..=c).for_each(|c| self.voice_walks(c, self.now));
        }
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

/// The serial port. What it sends goes to the modem, if there is one (`cable.rs`), and takes its time in any case.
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
        self.cable_sends(self.serial.next.map(|word| word as u8));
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
        (self.intreq >> 11 & 1) << 14 | (self.serial.next.is_none() as u16) << 13 | (!self.serial.busy as u16) << 12 | 1 << 11 | self.cable.as_ref().map_or(0, |cable| cable.data)
    }
}

kept_kinds!(State { Idle First Second High Low });
kept!(Voice { at state start pt length left period volume volume_now data buffer wants again granted tells });
kept!(Mixer { step levels area done end filter first second held; out waves waving });
kept!(Serial { at period next busy dma; sent });

#[cfg(test)]
mod tests {
    extern crate std;
    use core::cell::Cell;
    use std::{format, vec::Vec};

    use crate::board::Board;
    use crate::{Amiga, Config};

    std::thread_local! {
        /// Every period one after the other, to compare.
        pub static WALKS: Cell<bool> = const { Cell::new(false) };
    }

    fn random(mut n: u64) -> impl FnMut(u32) -> u32 {
        move |most| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (n >> 33) as u32 % most
        }
    }

    struct Played {
        sound: Vec<[i16; 2]>,
        /// When they came.
        interrupts: Vec<(u64, u16)>,
        /// The voices at the end.
        voices: std::string::String,
        /// How many waves there were at the ends of the lines.
        waves: usize,
    }

    fn play(walks: bool, seed: u64, clocks: usize, program: impl Fn(&mut Board, &mut dyn FnMut(u32) -> u32, usize)) -> Played {
        WALKS.set(walks);
        let mut amiga = Amiga::new(Config::default(), &[0; 0x40000]);
        let (board, mut next) = (&mut amiga.board, random(seed));
        (0..0x1000).for_each(|at| board.set_chip(2 * at, next(0x1_0000) as u16));
        board.mixer.set_rate(0, 48_000);
        let (mut interrupts, mut before, mut waves) = (Vec::new(), 0, 0);
        for clock in 0..clocks {
            program(board, &mut next, clock);
            board.tick();
            if board.intreq != before {
                before = board.intreq;
                interrupts.push((board.now, before));
            }
            waves += (board.h == 0) as usize * board.mixer.waves.iter().filter(|w| w.period != 0).count();
        }
        board.voices_walk();
        board.mixer.run(board.now);
        let voices = format!("{:?} {:?} {:?} {}", board.voices, board.mixer.levels, board.mixer.area, board.mixer.done);
        Played { sound: core::mem::take(&mut board.mixer.out), interrupts, voices, waves }
    }

    fn same(seed: u64, clocks: usize, name: &str, program: impl Fn(&mut Board, &mut dyn FnMut(u32) -> u32, usize)) -> usize {
        let (long, short) = (play(true, seed, clocks, &program), play(false, seed, clocks, &program));
        assert_eq!(long.waves, 0);
        assert!(long.sound == short.sound, "{name}: other sound from sample {:?} on", long.sound.iter().zip(&short.sound).position(|(a, b)| a != b));
        assert!(long.interrupts == short.interrupts, "{name}: other interrupts from {:?} on", long.interrupts.iter().zip(&short.interrupts).find(|(a, b)| a != b));
        assert_eq!(long.voices, short.voices, "{name}");
        short.waves
    }

    fn starts(board: &mut Board, c: u16, period: u16, length: u16, volume: u16) {
        for (reg, value) in [(0, 0), (2, 0x100 * c), (4, length), (6, period), (8, volume)] {
            board.set(0xA0 + 16 * c + reg, value);
        }
    }

    #[test]
    fn short_periods_sound_as_if_walked_through() {
        for period in 0..=200 {
            for adkcon in [0, 0x01, 0x10, 0x11, 0x22, 0x77, 0xFF] {
                for volume in [0, 64] {
                    let waves = same(period as u64, 6000, &format!("period {period}, ADKCON {adkcon:x}, volume {volume}"), |board, _, clock| match clock {
                        0 => {
                            (0..4).for_each(|c| starts(board, c, period + c / 2 * 3, [1, 2, 7, 0][c as usize], volume));
                            board.set(0x09E, 0x8000 | adkcon);
                            board.set(0x096, 0x820F);
                        }
                        // In the middle of a line: the period, the volume, and who is heard at all.
                        2000 => board.set(0x0A6, period / 2 + 1),
                        2411 => board.set(0x0B8, 17),
                        3003 => board.set(0x096, 0x0002),
                        3500 => board.set(0x096, 0x8002),
                        4001 => board.set(0x09E, 0x8000 | adkcon << 1 & 0xFF),
                        4500 => board.set(0x0AA, 0x1234),
                        5000 => board.set(0x096, 0x000F),
                        _ => {}
                    });
                    assert!(waves > 0 || adkcon != 0 || !(1..=super::SHORT).contains(&period), "{period}: nobody was quick");
                }
            }
        }
    }

    #[test]
    fn words_from_the_processor_are_said_once() {
        for period in 1..=200 {
            same(period as u64, 3000, &format!("{period}"), |board, next, clock| {
                if clock == 0 {
                    (0..4).for_each(|c| starts(board, c, period, 1, 50));
                }
                if clock % 90 == 7 {
                    board.set(0x0AA + 16 * next(4) as u16, next(0x1_0000) as u16);
                }
                if clock % 130 == 11 {
                    board.set(0x09C, 0x0780);
                }
            });
        }
    }

    /// `FUZZ=300` looks longer.
    #[test]
    fn whatever_is_written_sounds_as_if_walked_through() {
        let rounds = std::env::var("FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(150);
        let mut waves = 0;
        for seed in 0..rounds {
            // How many clocks between two of them.
            let often = [9, 60, 300, 1500][seed as usize % 4];
            waves += same(seed, 40_000, &format!("seed {seed}"), |board, next, clock| {
                if clock == 0 {
                    board.set(0x096, 0x820F);
                }
                if next(often) == 0 {
                    let bits = 1 << next(8);
                    let (reg, value) = match next(20) {
                        0 => (0x096, 0x8200 | next(16) as u16),
                        1 => (0x096, next(16) as u16),
                        2 => (0x09E, bits),
                        3 => (0x09E, 0x8000 | bits),
                        4 => (0x09E, 0x00FF),
                        5 => (0x09C, 0x0780),
                        6 => (0x0AA + 16 * next(4) as u16, next(0x1_0000) as u16),
                        7..11 => (0x0A8 + 16 * next(4) as u16, next(80) as u16),
                        11..13 => (0x0A4 + 16 * next(4) as u16, next(4) as u16),
                        13..15 => (0x0A2 + 16 * next(4) as u16, next(0x1000) as u16),
                        _ => (0x0A6 + 16 * next(4) as u16, [1, 2 + next(8), next(60), next(250)][next(4) as usize] as u16),
                    };
                    board.set(reg, value);
                }
            });
        }
        assert!(waves > 1000, "{waves}");
    }
}
