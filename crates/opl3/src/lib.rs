//! The YMF262, which AdLib and Sound Blaster cards have: 36 operators in 18 channels, each a sine wave (or a piece of one) with an envelope.
//! One modulates the phase of the next one, or both are heard. It makes [`RATE`] samples a second.
//!
//! As in the chip all is done with logarithms: a wave is looked up as an attenuation, the envelope is added, and one table makes a level of it.
#![no_std]
#![forbid(unsafe_code)]

mod tables;

use luneo_beam_pc486::kept;
use tables::{EXP, KSL, MULTIPLE, SINE};

/// Samples a second: 14.318 MHz / 288.
pub const RATE: u32 = 49_716;

/// An envelope that isn't heard.
const SILENT: u16 = 0x1FF;
const ATTACK: u8 = 0;
const DECAY: u8 = 1;
const SUSTAIN: u8 = 2;
const RELEASE: u8 = 3;
/// Reasons for a key to be down: its channel, or the rhythm.
const KEY: u8 = 1;
const DRUM: u8 = 2;

#[derive(Clone, Copy)]
struct Operator {
    /// Registers 20h, 40h, 60h, 80h and E0h.
    regs: [u8; 5],
    /// Of 19 bits, the upper 10 are looked up.
    phase: u32,
    /// Attenuation, 0 to 1FFh in steps of 3/16 dB, and what the envelope does.
    level: u16,
    stage: u8,
    key: u8,
    /// The last two outputs: an operator can modulate itself.
    out: [i16; 2],
    /// Follows from the registers: attenuation that stays, steps of the phase without vibrato, and how much faster high notes are.
    fixed: u16,
    step: u32,
    faster: u8,
}

#[derive(Clone, Copy, Default)]
struct Channel {
    number: u16,
    octave: u8,
    /// Register C0h.
    c0: u8,
}

#[derive(Clone)]
pub struct Opl3 {
    operators: [Operator; 36],
    channels: [Channel; 18],
    /// Pairs of channels with four operators; whether the second half of the registers counts at all; how keys split octaves; register BDh.
    fours: u8,
    new: bool,
    split: bool,
    bd: u8,
    /// Samples so far.
    time: u32,
    /// Every other sample all envelopes move, and how is said by this.
    beats: u64,
    tremolo: u8,
    vibrato: u8,
    noise: u32,
}

kept!(Operator { regs phase level stage key out fixed step faster });
kept!(Channel { number octave c0 });
kept!(Opl3 { operators channels fours new split bd time beats tremolo vibrato noise });

impl Default for Operator {
    fn default() -> Self {
        Self { regs: [0; 5], phase: 0, level: SILENT, stage: RELEASE, key: 0, out: [0; 2], fixed: 0, step: 0, faster: 0 }
    }
}

impl Default for Opl3 {
    fn default() -> Self {
        Self::new()
    }
}

/// The first operator of a channel; the other one is 3 further.
fn first(channel: usize) -> usize {
    channel / 9 * 18 + channel % 9 / 3 * 6 + channel % 3
}

/// Whose operator this is.
fn channel(operator: usize) -> usize {
    operator / 18 * 9 + operator % 18 / 6 * 3 + operator % 3
}

/// What a wave is at this phase (10 bits) when it is attenuated by so much.
fn wave(form: u8, phase: u32, level: u16) -> i16 {
    let at = phase as usize & 0x3FF;
    let quarter = |at: usize| SINE[if at & 0x100 != 0 { !at & 0xFF } else { at & 0xFF }];
    const NOTHING: u16 = 0x1000;
    let second = at & 0x200 != 0;
    let (loss, below) = match form {
        0 => (quarter(at), second),
        1 => (if second { NOTHING } else { quarter(at) }, false),
        2 => (quarter(at), false),
        3 => (if at & 0x100 != 0 { NOTHING } else { quarter(at) }, false),
        // Two in the time of one, and then nothing.
        4 => (if second { NOTHING } else { quarter(at << 1) }, at & 0x300 == 0x100),
        5 => (if second { NOTHING } else { quarter(at << 1) }, false),
        6 => (0, second),
        _ => ((if second { !at & 0x1FF } else { at }) as u16 * 8, second),
    };
    let loss = (loss + level * 8).min(0x1FFF);
    let out = ((EXP[loss as usize & 0xFF] as u32 * 2) >> (loss >> 8)) as i16;
    if below { !out } else { out }
}

impl Operator {
    fn press(&mut self, why: u8, down: bool) {
        self.key = if down { self.key | why } else { self.key & !why };
    }

    /// The key has just gone down. The chip looks once in a sample: up and down again in between is nothing.
    fn is_fresh(&self) -> bool {
        self.key != 0 && self.stage == RELEASE
    }

    /// Nothing is heard, and nothing changes until somebody presses a key.
    fn is_idle(&self) -> bool {
        self.key == 0 && self.level == SILENT
    }

    /// How fast the envelope moves now: 0 to 15 and quarters.
    fn rate(&self) -> (u8, u8) {
        let rate = match if self.is_fresh() { ATTACK } else { self.stage } {
            ATTACK => self.regs[2] >> 4,
            DECAY => self.regs[2] & 15,
            // One that is held stays as it is.
            SUSTAIN if self.regs[0] & 0x20 != 0 => 0,
            _ => self.regs[3] & 15,
        };
        let sum = rate * 4 + self.faster;
        if rate == 0 { (0, 0) } else { ((sum >> 2).min(15), sum & 3) }
    }

    fn envelope(&mut self, beats: u64, odd: bool) {
        let (fresh, (rate, quarter)) = (self.is_fresh(), self.rate());
        // How many times it doubles in a step.
        let shift = match rate {
            0 => 0,
            1..12 => {
                // Slow ones move whenever the counter has enough zeros at its end.
                let zeros = beats.trailing_zeros();
                let sum = if odd && zeros < 13 { rate as u32 + zeros + 1 } else { 0 };
                match sum {
                    12 => 1,
                    13 => quarter >> 1,
                    14 => quarter & 1,
                    _ => 0,
                }
            }
            _ => {
                const MORE: [[u8; 4]; 4] = [[0; 4], [1, 0, 0, 0], [1, 0, 1, 0], [1, 1, 1, 0]];
                match (rate & 3) + MORE[quarter as usize][beats as usize & 3] {
                    0 => odd as u8,
                    n => n.min(3),
                }
            }
        };
        let silent = self.level & 0x1F8 == 0x1F8;
        let mut level = self.level;
        if fresh && rate == 15 {
            level = 0;
        }
        if self.stage != ATTACK && !fresh && silent {
            level = SILENT;
        }
        let mut more = 0;
        match self.stage {
            ATTACK if self.level == 0 => self.stage = DECAY,
            ATTACK => {
                if self.key != 0 && shift > 0 && rate != 15 {
                    more = (!(self.level as i16)) >> (4 - shift);
                }
            }
            DECAY if self.level >> 4 == [self.regs[3] as u16 >> 4, 0x1F][(self.regs[3] >> 4 == 15) as usize] => self.stage = SUSTAIN,
            _ => {
                if !silent && !fresh && shift > 0 {
                    more = 1 << (shift - 1);
                }
            }
        }
        self.level = level.wrapping_add_signed(more) & 0x1FF;
        if fresh {
            self.stage = ATTACK;
        }
        if self.key == 0 {
            self.stage = RELEASE;
        }
    }

    /// The next sample at this phase, modulated by so much.
    fn sound(&mut self, phase: u32, by: i32, level: u16, new: bool) -> i16 {
        let form = self.regs[4] & if new { 7 } else { 3 };
        self.out[1] = self.out[0];
        self.out[0] = wave(form, phase.wrapping_add_signed(by), level);
        self.out[0]
    }
}

impl Opl3 {
    pub fn new() -> Self {
        Self {
            operators: [Operator::default(); 36], channels: [Channel::default(); 18], fours: 0, new: false, split: false, bd: 0, time: 0, beats: 0, tremolo: 0, vibrato: 0,
            noise: 1,
        }
    }

    /// Registers 0 to FFh, and 100h to 1FFh for the other half.
    pub fn write(&mut self, register: u16, v: u8) {
        let half = (register >> 8 & 1) as usize;
        let at = register as usize & 0xFF;
        match at {
            0x04 if half == 1 => self.fours = v & 0x3F,
            0x05 if half == 1 => self.new = v & 1 != 0,
            0x08 if half == 0 => {
                self.split = v & 0x40 != 0;
                (0..18).for_each(|c| self.settle(c));
            }
            0x20..0xA0 | 0xE0..0x100 => {
                let place = at & 0x1F;
                if place & 7 < 6 && place < 0x18 {
                    let operator = half * 18 + place / 8 * 6 + (place & 7);
                    self.operators[operator].regs[[0, 1, 2, 3, 4, 4, 4][(at >> 5) - 1]] = v;
                    self.settle(channel(operator));
                }
            }
            0xBD if half == 0 => {
                self.bd = v;
                let drums = v & 0x20 != 0;
                for (operator, bit) in [(12, 4), (15, 4), (13, 0), (16, 3), (14, 2), (17, 1)] {
                    self.operators[operator].press(DRUM, drums && v & 1 << bit != 0);
                }
            }
            0xA0..0xA9 | 0xB0..0xB9 => {
                let n = half * 9 + (at & 15);
                // The second of four operators' channels does as the first one says.
                if self.is_second(n) {
                    return;
                }
                let c = &mut self.channels[n];
                if at < 0xB0 {
                    c.number = c.number & 0x300 | v as u16;
                } else {
                    c.number = c.number & 0xFF | (v as u16 & 3) << 8;
                    c.octave = v >> 2 & 7;
                }
                self.settle(n);
                let more = self.is_first(n);
                if more {
                    (self.channels[n + 3].number, self.channels[n + 3].octave) = (self.channels[n].number, self.channels[n].octave);
                    self.settle(n + 3);
                }
                if at >= 0xB0 {
                    for c in [n, n + 3].into_iter().take(1 + more as usize) {
                        [0, 3].into_iter().for_each(|i| self.operators[first(c) + i].press(KEY, v & 0x20 != 0));
                    }
                }
            }
            0xC0..0xC9 => self.channels[half * 9 + (at & 15)].c0 = v,
            _ => {}
        }
    }

    /// Of a pair of channels with four operators.
    fn is_first(&self, channel: usize) -> bool {
        self.new && channel % 9 < 3 && self.fours & 1 << (channel / 9 * 3 + channel % 9) != 0
    }

    fn is_second(&self, channel: usize) -> bool {
        (3..6).contains(&(channel % 9)) && self.is_first(channel - 3)
    }

    /// What follows from the registers of a channel.
    fn settle(&mut self, n: usize) {
        let c = self.channels[n];
        let key = c.octave << 1 | (c.number >> (9 - self.split as u16) & 1) as u8;
        for i in [first(n), first(n) + 3] {
            let o = &mut self.operators[i];
            o.step = step(o.regs[0], c.number, c.octave);
            o.faster = if o.regs[0] & 0x10 != 0 { key } else { key >> 2 };
            let lower = (KSL[c.number as usize >> 6] as i16 * 4 - (8 - c.octave as i16) * 32).max(0) as u16;
            o.fixed = (o.regs[1] as u16 & 0x3F) * 4 + (lower >> [8, 1, 2, 0][o.regs[1] as usize >> 6]);
        }
    }

    /// The number of a note with its vibrato.
    fn trembling(&self, number: u16) -> u16 {
        let mut by = (number >> 7 & 7) as i16;
        match self.vibrato & 3 {
            0 => by = 0,
            1 | 3 => by >>= 1,
            _ => {}
        }
        if self.bd & 0x40 == 0 {
            by >>= 1;
        }
        number.wrapping_add_signed(if self.vibrato & 4 != 0 { -by } else { by })
    }

    /// The next sample, left and right.
    pub fn sample(&mut self) -> [i16; 2] {
        let odd = self.time & 1 != 0;
        let drums = self.bd & 0x20 != 0;
        let mut sum = [0i32; 2];
        // How loud the tremolo is now, for those that want it.
        let half = if self.tremolo < 105 { self.tremolo } else { 210 - self.tremolo } as u16;
        let tremolo = half >> if self.bd & 0x80 != 0 { 2 } else { 4 };
        // The drums hear the phases of two others, as they were.
        let (hat, cymbal) = (self.operators[13].phase >> 9, self.operators[17].phase >> 9);
        let bit = |v: u32, n: u32| v >> n & 1;
        let ring = (bit(hat, 2) ^ bit(hat, 7)) | (bit(hat, 3) ^ bit(cymbal, 5)) | (bit(cymbal, 3) ^ bit(cymbal, 5));
        for n in 0..18 {
            let a = first(n);
            let rhythm = drums && (6..9).contains(&n);
            let second = self.is_second(n);
            let asleep = |n: usize| [first(n), first(n) + 3].iter().all(|i| self.operators[*i].is_idle());
            if !rhythm && asleep(n) && !(second && !asleep(n - 3)) {
                [a, a + 3].into_iter().for_each(|i| self.operators[i].out = [0; 2]);
                continue;
            }
            let c = self.channels[n];
            let mut phases = [0; 2];
            let mut levels = [0; 2];
            for (i, at) in [a, a + 3].into_iter().enumerate() {
                let vibrato = self.operators[at].regs[0] & 0x40 != 0;
                let step = if vibrato { step(self.operators[at].regs[0], self.trembling(c.number), c.octave) } else { self.operators[at].step };
                let o = &mut self.operators[at];
                levels[i] = (o.level + o.fixed + if o.regs[0] & 0x80 != 0 { tremolo } else { 0 }).min(0x3FF);
                // The envelope hears of a key before the phase does.
                let fresh = o.is_fresh();
                o.envelope(self.beats, odd);
                phases[i] = o.phase >> 9;
                if fresh {
                    o.phase = 0;
                }
                o.phase = o.phase.wrapping_add(step) & 0x7_FFFF;
            }
            let (new, random) = (self.new, self.noise);
            let last = if second { [first(n - 3), first(n - 3) + 3].map(|i| self.operators[i].out[0] as i32) } else { [0; 2] };
            let feedback = c.c0 >> 1 & 7;
            let was = self.operators[a].out;
            let itself = if feedback == 0 { 0 } else { (was[0] as i32 + was[1] as i32) >> (9 - feedback) };
            let four = self.is_first(n);
            // Whether the first one is heard by itself instead of changing the second one.
            let alone = c.c0 & 1 != 0;
            let mut sound = |i: usize, phase: u32, by: i32| self.operators[a + 3 * i].sound(phase, by, levels[i], new) as i32;
            let out = if rhythm && n > 6 {
                // Hat and snare drum, or tom and cymbal: each by itself, and twice as loud.
                let noise = |at: u32| random >> at & 1;
                let [p, q] = match n {
                    7 => [ring << 9 | if ring ^ noise(13) != 0 { 0xD0 } else { 0x34 }, bit(hat, 8) << 9 | (bit(hat, 8) ^ noise(16)) << 8],
                    _ => [phases[0], ring << 9 | 0x80],
                };
                2 * (sound(0, p, 0) + sound(1, q, 0))
            } else if second {
                // Four operators: each of the two channels says for its own whether there is a chain or not.
                let (one, two, before) = (last[0], last[1], self.channels[n - 3].c0 & 1 != 0);
                let three = sound(0, phases[0], if alone && !before { 0 } else { two });
                let four = sound(1, phases[1], if alone && before { 0 } else { three });
                four + if before { one } else { 0 } + if alone { if before { three } else { two } } else { 0 }
            } else {
                let one = sound(0, phases[0], itself);
                let two = sound(1, phases[1], if alone { 0 } else { one });
                match () {
                    _ if rhythm => 2 * two,
                    // The second channel says what is heard of them.
                    _ if four => 0,
                    _ if alone => one + two,
                    _ => two,
                }
            };
            for (side, sum) in sum.iter_mut().enumerate() {
                if !self.new || c.c0 & 0x10 << side != 0 {
                    *sum += out;
                }
            }
        }
        self.advance();
        sum.map(|s| s.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
    }

    /// All that goes on whether anything is heard or not.
    fn advance(&mut self) {
        if self.time & 0x3F == 0x3F {
            self.tremolo = (self.tremolo + 1) % 210;
        }
        if self.time & 0x3FF == 0x3FF {
            self.vibrato = (self.vibrato + 1) & 7;
        }
        // It moves with every operator.
        for _ in 0..36 {
            self.noise = self.noise >> 1 | ((self.noise >> 14 ^ self.noise) & 1) << 22;
        }
        self.beats += (self.time & 1) as u64;
        self.time = self.time.wrapping_add(1);
    }
}

/// How far the phase goes in a sample.
fn step(flags: u8, number: u16, octave: u8) -> u32 {
    (((number as u32) << octave >> 1) * MULTIPLE[flags as usize & 15] as u32) >> 1
}
