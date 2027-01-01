//! Four channels of four operators: each is a sine wave with an envelope that either shifts the phase of others or is heard.
//! As in the chip all is done with logarithms: what a wave and its envelope take away is added, and one table makes a level of it.

use crate::kept;
use crate::tables::{DETUNE, EXP, SINE};

/// An envelope that isn't heard: 96 dB in 1024 steps.
pub const SILENT: u16 = 0x3FF;
const ATTACK: u8 = 0;
const DECAY: u8 = 1;
const SUSTAIN: u8 = 2;
const RELEASE: u8 = 3;

#[derive(Clone, Copy)]
pub struct Operator {
    /// Registers 30h, 40h, ... 90h.
    pub regs: [u8; 7],
    /// 20 bits, the upper 10 are looked up.
    pub phase: u32,
    pub level: u16,
    stage: u8,
    pub key: bool,
    /// Its envelope is upside down now: only with register 90h.
    turned: bool,
    /// Follow from the registers and the note: steps of the phase, and how much faster the envelope is.
    pub step: u32,
    faster: u8,
}

kept!(Operator { regs phase level stage key turned step faster });

pub const OPERATOR: Operator = Operator { regs: [0; 7], phase: 0, level: SILENT, stage: RELEASE, key: false, turned: false, step: 0, faster: 0 };

/// How high a note is, of 32 steps: its octave and two bits of its number.
fn height(note: u16) -> u8 {
    let (octave, n) = (note >> 11 & 7, note >> 7 & 15);
    // The second one says whether it is in the upper half of its half.
    (octave << 2 | (n >> 3) << 1 | if n >= 8 { (n > 8) as u16 } else { (n == 7) as u16 }) as u8
}

impl Operator {
    /// The step for a note (3 bits octave, 11 bits number), which vibrato may have changed.
    fn step(&self, note: u16, number: u32) -> u32 {
        self.step_of(note, (number << (note >> 11 & 7)) >> 1)
    }

    /// The same for a speed that somebody else has made of the note.
    pub fn step_of(&self, note: u16, base: u32) -> u32 {
        let detune = DETUNE[self.regs[0] as usize >> 4 & 3][height(note) as usize] as u32;
        let base = (if self.regs[0] & 0x40 != 0 { base.wrapping_sub(detune) } else { base + detune }) & 0x1_FFFF;
        match self.regs[0] as u32 & 15 {
            0 => base / 2,
            n => base * n,
        }
    }

    pub fn tune(&mut self, note: u16) {
        self.faster = height(note) >> (3 - (self.regs[2] >> 6));
        self.step = self.step(note, note as u32 & 0x7FF);
    }

    fn turns(&self) -> bool {
        self.regs[6] & 8 != 0
    }

    pub fn press(&mut self) {
        if self.key {
            return;
        }
        (self.key, self.phase, self.turned) = (true, 0, self.regs[6] & 12 == 12);
        self.attack();
    }

    fn attack(&mut self) {
        self.stage = ATTACK;
        if self.rate(self.regs[2] & 31) >= 62 {
            (self.level, self.stage) = (0, DECAY);
        }
    }

    pub fn release(&mut self) {
        if !self.key {
            return;
        }
        (self.key, self.stage) = (false, RELEASE);
        if self.turned {
            (self.level, self.turned) = (0x200u16.wrapping_sub(self.level) & SILENT, false);
        }
    }

    fn rate(&self, r: u8) -> u8 {
        if r == 0 { 0 } else { (2 * r + self.faster).min(63) }
    }

    /// One step of the envelope, every third sample.
    pub fn shape(&mut self, count: u32) {
        let turns = self.turns();
        if turns && self.level >= 0x200 && self.stage != ATTACK {
            self.turn();
        }
        if self.stage == DECAY && self.level >= self.floor() {
            self.stage = SUSTAIN;
        }
        let rate = self.rate(match self.stage {
            ATTACK => self.regs[2] & 31,
            DECAY => self.regs[3] & 31,
            SUSTAIN => self.regs[4] & 31,
            _ => (self.regs[5] & 15) * 2 + 1,
        });
        let shift = 11u32.saturating_sub(rate as u32 / 4);
        if rate < 2 || count & ((1 << shift) - 1) != 0 {
            return;
        }
        // Of eight steps four to eight count; with higher rates all do, and some of them double.
        let bit = |of: [u8; 4]| of[rate as usize & 3] >> (count >> shift & 7) as u8 & 1;
        let by = match rate {
            0..48 => bit([0xAA, 0xBA, 0xEE, 0xFE]) as u16,
            60.. => 8,
            _ => 1 << (rate / 4 - 12 + bit([0, 0x88, 0xAA, 0xEE])),
        };
        if self.stage == ATTACK {
            if rate < 62 {
                self.level = (self.level as i32 + ((!(self.level as i32) * by as i32) >> 4)).max(0) as u16;
            }
            if self.level == 0 {
                self.stage = DECAY;
            }
        } else if !turns {
            self.level = (self.level + by).min(SILENT);
        } else if self.level < 0x200 {
            self.level = (self.level + 4 * by).min(SILENT);
        }
    }

    /// Where decay ends: 3 dB for each step, the last one is 93 dB.
    fn floor(&self) -> u16 {
        let v = self.regs[5] as u16 >> 4;
        (if v == 15 { 31 } else { v }) << 5
    }

    /// An envelope of register 90h is through: once more, upside down, or it stays.
    fn turn(&mut self) {
        let shape = self.regs[6];
        if shape & 1 != 0 {
            // Stays where the last one ended, or at the other end.
            if self.key {
                self.turned = (shape & 4 != 0) != (shape & 2 != 0);
            }
            if !self.turned {
                self.level = SILENT;
            }
            return;
        }
        if shape & 2 != 0 {
            self.turned = !self.turned;
        } else {
            self.phase = 0;
        }
        if self.key {
            self.attack();
        }
    }

    /// Its wave, 14 bits with a sign. `shift`: of the phase, `quieter`: tremolo.
    pub fn wave(&self, shift: i32, quieter: u16) -> i32 {
        let mut level = if self.turned { 0x200u16.wrapping_sub(self.level) & SILENT } else { self.level };
        level += ((self.regs[1] & 127) as u16) << 3;
        if self.regs[3] & 0x80 != 0 {
            level += quieter;
        }
        if level >= SILENT {
            return 0;
        }
        let phase = ((self.phase >> 10) as i32 + shift) as usize;
        let quarter = if phase & 0x100 != 0 { !phase } else { phase } & 0xFF;
        let less = SINE[quarter] as usize + ((level as usize) << 2);
        let v = (EXP[less & 0xFF] as i32) >> (less >> 8);
        if phase & 0x200 != 0 { -v } else { v }
    }
}

#[derive(Clone, Copy)]
struct Channel {
    operators: [Operator; 4],
    note: u16,
    /// Registers B0h and B4h: how the operators are connected, sides and wobble.
    way: u8,
    sides: u8,
    /// The first one's last two waves, which shift itself.
    own: [i32; 2],
}

kept!(Channel { operators note way sides own });

#[derive(Clone)]
pub(crate) struct Fm {
    channels: [Channel; 4],
    /// The second channel can have a note for each of its first three operators.
    notes: [u16; 3],
    mode: u8,
    /// The upper halves of notes wait until the lower ones come.
    high: [u8; 2],
    wobble: u8,
    wobble_left: u8,
    wobble_at: u8,
    third: u8,
    count: u32,
    /// Keys that the timer has pressed: for one sample.
    tapped: u8,
}

kept!(Fm { channels notes mode high wobble wobble_left wobble_at third count tapped });

/// Samples for one of the 128 steps of the wobble.
const WOBBLE: [u8; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

impl Fm {
    pub(crate) fn new() -> Self {
        let channel = Channel { operators: [OPERATOR; 4], note: 0, way: 0, sides: 0xC0, own: [0; 2] };
        Self { channels: [channel; 4], notes: [0; 3], mode: 0, high: [0; 2], wobble: 0, wobble_left: 1, wobble_at: 0, third: 0, count: 0, tapped: 0 }
    }

    /// Each half has room for three channels, of which this chip lacks the first.
    fn channel(half: usize, low: u8) -> Option<usize> {
        [None, Some(0), Some(1), None][low as usize & 3].map(|i| i + 2 * half)
    }

    pub(crate) fn write(&mut self, half: usize, at: u8, v: u8) {
        if half == 0 && at & 0xF8 == 0xA8 {
            match at & 7 {
                i @ 0..=2 => self.notes[i as usize] = (self.high[1] as u16) << 8 | v as u16,
                4..=6 => self.high[1] = v & 0x3F,
                _ => {}
            }
            return self.tune(1);
        }
        let Some(i) = Self::channel(half, at) else { return };
        let channel = &mut self.channels[i];
        match at {
            0x30..=0x9F => {
                // The second and the third are the other way round.
                let operator = [0, 2, 1, 3][at as usize >> 2 & 3];
                channel.operators[operator].regs[at as usize / 16 - 3] = v;
            }
            0xA0..=0xA3 => channel.note = (self.high[0] as u16) << 8 | v as u16,
            0xA4..=0xA7 => return self.high[0] = v & 0x3F,
            0xB0..=0xB3 => return channel.way = v,
            0xB4..=0xB7 => return channel.sides = v,
            _ => return,
        }
        self.tune(i);
    }

    fn note(&self, channel: usize, operator: usize) -> u16 {
        match operator {
            0..3 if channel == 1 && self.mode != 0 => self.notes[[1, 2, 0][operator]],
            _ => self.channels[channel].note,
        }
    }

    pub fn tune(&mut self, channel: usize) {
        for i in 0..4 {
            let note = self.note(channel, i);
            self.channels[channel].operators[i].tune(note);
        }
    }

    pub(crate) fn set_mode(&mut self, v: u8) {
        if self.mode != v {
            self.mode = v;
            self.tune(1);
        }
    }

    pub(crate) fn set_wobble(&mut self, v: u8) {
        self.wobble = v;
        if v & 8 == 0 {
            (self.wobble_at, self.wobble_left) = (0, WOBBLE[v as usize & 7]);
        }
    }

    pub(crate) fn keys(&mut self, v: u8) {
        let Some(i) = Self::channel(v as usize >> 2 & 1, v) else { return };
        for (i, operator) in self.channels[i].operators.iter_mut().enumerate() {
            if v & 0x10 << i != 0 { operator.press() } else { operator.release() }
        }
    }

    /// The first timer is over: it can press keys.
    pub(crate) fn timer(&mut self) {
        if self.mode == 2 {
            for (i, operator) in self.channels[1].operators.iter_mut().enumerate().filter(|(_, o)| !o.key) {
                operator.press();
                self.tapped |= 1 << i;
            }
        }
    }

    pub(crate) fn sample(&mut self) -> [i32; 2] {
        if self.wobble & 8 != 0 {
            self.wobble_left -= 1;
            if self.wobble_left == 0 {
                (self.wobble_at, self.wobble_left) = ((self.wobble_at + 1) & 127, WOBBLE[self.wobble as usize & 7]);
            }
        }
        let tapped = core::mem::take(&mut self.tapped);
        self.third += 1;
        let shape = self.third == 3;
        if shape {
            (self.third, self.count) = (0, self.count.wrapping_add(1));
        }
        let mut sum = [0; 2];
        for i in 0..4 {
            let v = self.play(i, shape);
            for (side, sum) in sum.iter_mut().enumerate() {
                if self.channels[i].sides << side & 0x80 != 0 {
                    *sum += v / 2;
                }
            }
        }
        self.channels[1].operators.iter_mut().enumerate().filter(|(i, _)| tapped >> i & 1 != 0).for_each(|(_, o)| o.release());
        sum
    }

    fn play(&mut self, i: usize, shape: bool) -> i32 {
        let (count, wobbles) = (self.count, self.wobble & 8 != 0);
        if self.channels[i].operators.iter().all(|o| !o.key && o.level >= SILENT) {
            self.channels[i].own = [0; 2];
            return 0;
        }
        let vibrato = wobbles && self.channels[i].sides & 7 != 0;
        for o in 0..4 {
            let step = if vibrato { self.channels[i].operators[o].step(self.note(i, o), self.swayed(self.note(i, o), self.channels[i].sides & 7)) } else { self.channels[i].operators[o].step };
            let operator = &mut self.channels[i].operators[o];
            if shape {
                operator.shape(count);
            }
            operator.phase = operator.phase.wrapping_add(step) & 0xF_FFFF;
        }
        let channel = &mut self.channels[i];
        let quieter = match channel.sides >> 4 & 3 {
            n @ 1.. if wobbles => {
                // It starts at its quietest.
                let at = if self.wobble_at < 64 { 63 - self.wobble_at } else { self.wobble_at - 64 } as u16;
                (2 * at) >> [0, 3, 1, 0][n as usize]
            }
            _ => 0,
        };
        let back = match channel.way >> 3 & 7 {
            0 => 0,
            n => (channel.own[0] + channel.own[1]) >> (10 - n),
        };
        let [a, b, c, d] = &channel.operators;
        let first = a.wave(back, quieter);
        channel.own = [channel.own[1], first];
        let wave = |o: &Operator, by: i32| o.wave(by >> 1, quieter);
        let v = match channel.way & 7 {
            0 => wave(d, wave(c, wave(b, first))),
            1 => wave(d, wave(c, first + wave(b, 0))),
            2 => wave(d, first + wave(c, wave(b, 0))),
            3 => wave(d, wave(b, first) + wave(c, 0)),
            4 => wave(b, first) + wave(d, wave(c, 0)),
            5 => wave(b, first) + wave(c, first) + wave(d, first),
            6 => wave(b, first) + wave(c, 0) + wave(d, 0),
            _ => first + wave(b, 0) + wave(c, 0) + wave(d, 0),
        };
        v.clamp(-8192, 8191)
    }

    /// The number of a note with vibrato, whose depths are 3.4 to 80 cents.
    fn swayed(&self, note: u16, depth: u8) -> u32 {
        let number = note as u32 & 0x7FF;
        let at = self.wobble_at as u32 >> 2;
        let near = if at & 8 != 0 { 7 - (at & 7) } else { at & 7 };
        // Of 65536: how much more of the number at the utmost step.
        let by = (number * [0, 129, 254, 380, 532, 761, 1532, 3098][depth as usize & 7] / 7 * near) >> 16;
        if at & 16 != 0 { number - by } else { number + by }
    }
}
