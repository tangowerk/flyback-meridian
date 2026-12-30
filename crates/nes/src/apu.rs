//! The five voices. They only run when somebody could notice ([`Apu::next`]): from one change of what comes out to the next, and what lies
//! between is left out.

use alloc::vec::Vec;

use crate::Region;
use crate::sound::Sound;
use crate::state::{Keep, Keeper, kept};

/// How long a note is, by the upper five bits of its register.
const LENGTHS: [u8; 32] = [10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30];
/// The eight steps of a pulse, the first one in the lowest bit.
const DUTIES: [u8; 4] = [0b1000_0000, 0b1100_0000, 0b1111_0000, 0b0011_1111];
const NOISES: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
const NOISES_PAL: [u16; 16] = [4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778];
const BITS: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];
const BITS_PAL: [u16; 16] = [398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50];
/// Cycles from the beginning of a round to its steps, for four and for five of them.
const STEPS: [[u32; 6]; 2] = [[7457, 14913, 22371, 29828, 29829, 29830], [7457, 14913, 22371, 29829, 37281, 37282]];
const STEPS_PAL: [[u32; 6]; 2] = [[8313, 16627, 24939, 33252, 33253, 33254], [8313, 16627, 24939, 33253, 41565, 41566]];

/// Never.
const NONE: u64 = u64::MAX;
/// What the mixer makes at its loudest. Two voices of a game are at about a third of it.
const FULL: f32 = 36_000.0;

/// Both pulses together. As with the others the mixer isn't straight.
const PULSES: [i32; 31] = {
    let mut all = [0; 31];
    let mut n = 1;
    while n < 31 {
        all[n] = (95.88 / (8128.0 / n as f32 + 100.0) * FULL) as i32;
        n += 1;
    }
    all
};

#[derive(Clone, Default)]
struct Envelope {
    start: bool,
    /// Also: the note doesn't end.
    again: bool,
    constant: bool,
    volume: u8,
    left: u8,
    decay: u8,
}
kept!(Envelope { start again constant volume left decay });

impl Envelope {
    fn set(&mut self, value: u8) {
        (self.again, self.constant, self.volume) = (value & 0x20 != 0, value & 0x10 != 0, value & 15);
    }

    fn quarter(&mut self) {
        if self.start {
            (self.start, self.decay, self.left) = (false, 15, self.volume);
        } else if self.left > 0 {
            self.left -= 1;
        } else {
            self.left = self.volume;
            if self.decay > 0 {
                self.decay -= 1;
            } else if self.again {
                self.decay = 15;
            }
        }
    }

    fn now(&self) -> u8 {
        if self.constant { self.volume } else { self.decay }
    }
}

#[derive(Clone, Default)]
struct Length {
    on: bool,
    left: u8,
    /// The cycle in which it was counted down last.
    counted: u64,
}
kept!(Length { on left counted });

impl Length {
    fn load(&mut self, value: u8, cycle: u64) {
        // In the very cycle in which it is counted down it doesn't take a new one.
        if self.on && self.counted != cycle {
            self.left = LENGTHS[value as usize >> 3];
        }
    }

    fn half(&mut self, halted: bool, cycle: u64) {
        if self.left > 0 && !halted {
            self.left -= 1;
            self.counted = cycle;
        }
    }

    fn switch(&mut self, on: bool) {
        self.on = on;
        if !on {
            self.left = 0;
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Pulse {
    envelope: Envelope,
    length: Length,
    duty: u8,
    place: u8,
    period: u16,
    /// The cycle of its next step.
    next: u64,
    sweep: u8,
    sweep_left: u8,
    sweep_new: bool,
}
kept!(Pulse { envelope length duty place period next sweep sweep_left sweep_new });

impl Pulse {
    pub fn write(&mut self, register: u16, value: u8, cycle: u64) {
        match register & 3 {
            0 => {
                self.duty = value >> 6;
                self.envelope.set(value);
            }
            1 => (self.sweep, self.sweep_new) = (value, true),
            2 => self.period = self.period & 0x700 | value as u16,
            _ => {
                self.period = self.period & 0xFF | (value as u16 & 7) << 8;
                self.length.load(value, cycle);
                (self.place, self.envelope.start) = (0, true);
            }
        }
    }

    /// Where the sweep leads. The first pulse subtracts one more.
    fn target(&self, first: bool) -> u16 {
        let by = self.period >> (self.sweep & 7);
        if self.sweep & 8 != 0 { self.period.wrapping_sub(by).wrapping_sub(first as u16) & 0xFFF } else { self.period + by }
    }

    fn is_mute(&self, first: bool) -> bool {
        self.period < 8 || self.sweep & 8 == 0 && self.target(first) > 0x7FF
    }

    fn half(&mut self, first: bool, cycle: u64) {
        self.length.half(self.envelope.again, cycle);
        if self.sweep_left == 0 && self.sweep & 0x80 != 0 && self.sweep & 7 != 0 && !self.is_mute(first) {
            self.period = self.target(first);
        }
        if self.sweep_left == 0 || self.sweep_new {
            (self.sweep_left, self.sweep_new) = (self.sweep >> 4 & 7, false);
        } else {
            self.sweep_left -= 1;
        }
    }

    pub fn quarter(&mut self) {
        self.envelope.quarter();
    }

    /// The same without a sweep.
    pub fn half_plain(&mut self, cycle: u64) {
        self.length.half(self.envelope.again, cycle);
    }

    pub fn switch(&mut self, on: bool) {
        self.length.switch(on);
    }

    pub fn is_on(&self) -> bool {
        self.length.left > 0
    }

    pub fn volume(&self) -> u8 {
        if self.length.left > 0 { self.envelope.now() } else { 0 }
    }

    #[inline(always)]
    pub fn level(&self, volume: u8) -> u8 {
        if DUTIES[self.duty as usize & 3] >> (self.place & 7) & 1 != 0 { volume } else { 0 }
    }

    pub fn next(&self) -> u64 {
        self.next
    }

    #[inline(always)]
    pub fn step(&mut self) {
        self.place = self.place.wrapping_add(1) & 7;
        self.next += (self.period as u64 + 1) * 2;
    }

    /// The steps that nobody hears.
    pub fn skip(&mut self, to: u64) {
        if self.next <= to {
            let each = (self.period as u32 + 1) * 2;
            let n = (to - self.next).min(u32::MAX as u64) as u32 / each + 1;
            self.place = (self.place as u32).wrapping_add(n) as u8 & 7;
            self.next += n as u64 * each as u64;
        }
    }
}

#[derive(Clone, Default)]
struct Triangle {
    length: Length,
    again: bool,
    reload: bool,
    from: u8,
    left: u8,
    period: u16,
    place: u8,
    next: u64,
}
kept!(Triangle { length again reload from left period place next });

impl Triangle {
    fn level(&self) -> u8 {
        if self.place < 16 { 15 - self.place } else { self.place - 16 }
    }

    fn is_running(&self) -> bool {
        // So high that only its middle would be heard.
        self.length.left > 0 && self.left > 0 && self.period >= 2
    }

    fn quarter(&mut self) {
        if self.reload {
            self.left = self.from;
        } else if self.left > 0 {
            self.left -= 1;
        }
        self.reload &= self.again;
    }
}

#[derive(Clone, Default)]
struct Noise {
    envelope: Envelope,
    length: Length,
    short: bool,
    rate: u8,
    bits: u16,
    next: u64,
}
kept!(Noise { envelope length short rate bits next });

impl Noise {
    fn volume(&self) -> u8 {
        if self.length.left > 0 { self.envelope.now() } else { 0 }
    }
}

/// Plays samples of one bit from memory, for which it stops the processor.
#[derive(Clone, Default)]
struct Delta {
    irq_on: bool,
    irq: bool,
    again: bool,
    rate: u8,
    level: u8,
    from: u8,
    size: u8,
    /// The byte that comes next, and how many there still are.
    at: u16,
    left: u16,
    next_byte: u8,
    has_byte: bool,
    bits: u8,
    bits_left: u8,
    silent: bool,
    next: u64,
    /// The cycle from which on it wants its next byte.
    wants: u64,
}
kept!(Delta { irq_on irq again rate level from size at left next_byte has_byte bits bits_left silent next wants });

impl Delta {
    fn begin(&mut self) {
        self.at = 0xC000 | (self.from as u16) << 6;
        self.left = (self.size as u16) << 4 | 1;
    }

    fn step(&mut self, period: u16) {
        if !self.silent {
            if self.bits & 1 != 0 {
                if self.level <= 125 {
                    self.level += 2;
                }
            } else if self.level >= 2 {
                self.level -= 2;
            }
            self.bits >>= 1;
        }
        self.bits_left -= 1;
        if self.bits_left == 0 {
            self.bits_left = 8;
            self.silent = !self.has_byte;
            if self.has_byte {
                (self.bits, self.has_byte) = (self.next_byte, false);
                if self.left > 0 {
                    self.wants = self.next;
                }
            }
        }
        self.next += period as u64;
    }
}

#[derive(Clone)]
pub struct Apu {
    pub(crate) sound: Sound,
    pulses: [Pulse; 2],
    triangle: Triangle,
    noise: Noise,
    delta: Delta,
    /// What came out last of the pulses and of the others.
    levels: [i32; 2],
    /// Five steps in a round, and no interrupts.
    five: bool,
    quiet: bool,
    irq: bool,
    step: u8,
    /// The cycle in which the round began, and the one in which it begins anew with these bits; `NONE`: nobody has said so.
    begun: u64,
    anew: u64,
    anew_with: u8,
    /// Up to here it has run.
    cycle: u64,
    pal: bool,
}

impl Keep for Apu {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { sound, pulses, triangle, noise, delta, levels, five, quiet, irq, step, begun, anew, anew_with, cycle, pal: _ } = self;
        macro_rules! all { ($($f:ident)*) => { $($f.keep(k);)* } }
        all!(sound pulses triangle noise delta levels five quiet irq step begun anew anew_with cycle);
        // Whatever is far behind would take forever to follow, and what is far ahead would never come.
        let (now, near) = (*cycle, 100_000);
        let is_far = |at: u64| at.abs_diff(now) > near;
        let bad = now > 1 << 60 || is_far(*begun) || (*anew != NONE && is_far(*anew)) || *step > 5 || pulses.iter().any(|p| is_far(p.next) || p.period > 0xFFF || p.duty > 3)
            || is_far(triangle.next) || is_far(noise.next) || is_far(delta.next) || !(1..=8).contains(&delta.bits_left) || triangle.place > 31 || triangle.period > 0x7FF || noise.rate > 15
            || delta.rate > 15 || delta.level > 127 || levels.iter().any(|l| l.unsigned_abs() > 1 << 16);
        k.refuse_if(bad);
    }
}

impl Apu {
    pub fn new(region: Region, famicom: bool) -> Self {
        let mut new = Self {
            sound: Sound::new(famicom), pulses: Default::default(), triangle: Triangle::default(), noise: Noise { bits: 1, ..Noise::default() },
            delta: Delta { bits_left: 8, silent: true, wants: NONE, next: 1, ..Delta::default() }, levels: [0; 2], five: false, quiet: false, irq: false, step: 0, begun: 0, anew: NONE, anew_with: 0, cycle: 0,
            pal: region == Region::Pal,
        };
        // The triangle stands at its upper end.
        new.levels[1] = new.others();
        new
    }

    /// The button on the console. What was last written about the round is written again.
    pub fn reset(&mut self, cycle: u64) {
        self.write(0x4015, 0, cycle);
        self.irq = false;
        self.delta.irq = false;
        self.anew_with &= 0xC0;
        self.anew = cycle + 2;
    }

    /// Whether it can't be of a machine that is at this cycle.
    pub(crate) fn is_far(&self, cycle: u64) -> bool {
        self.cycle.abs_diff(cycle) > 1 << 17
    }

    pub fn irq(&self) -> bool {
        self.irq || self.delta.irq
    }

    /// Whether the processor has to get it a byte, and from where.
    pub fn wants(&self, cycle: u64) -> bool {
        self.delta.wants <= cycle
    }

    pub fn wanted(&self) -> u16 {
        self.delta.at
    }

    pub fn give(&mut self, byte: u8, _cycle: u64) {
        let d = &mut self.delta;
        d.wants = NONE;
        if d.left == 0 {
            return;
        }
        (d.next_byte, d.has_byte) = (byte, true);
        d.at = d.at.wrapping_add(1) | 0x8000;
        d.left -= 1;
        if d.left == 0 {
            if d.again {
                d.begin();
            } else if d.irq_on {
                d.irq = true;
            }
        }
    }

    fn steps(&self) -> &'static [u32; 6] {
        &(if self.pal { &STEPS_PAL } else { &STEPS })[self.five as usize]
    }

    fn bit_period(&self) -> u16 {
        (if self.pal { &BITS_PAL } else { &BITS })[self.delta.rate as usize & 15]
    }

    /// The cycle in which it interrupts or wants something, at the latest.
    pub fn next(&self) -> u64 {
        let frame = if self.five || self.quiet || self.irq { NONE } else { self.begun + self.steps()[(self.step as usize).max(3)] as u64 };
        let d = &self.delta;
        let empty = if d.has_byte && d.left > 0 { d.next + (d.bits_left as u64 - 1) * self.bit_period() as u64 } else { NONE };
        // Another mode may begin before.
        frame.min(empty).min(d.wants).min(self.anew)
    }

    pub fn read_status(&mut self, cycle: u64) -> u8 {
        self.run(cycle);
        let on = |is: bool, bit: u8| (is as u8) << bit;
        let status = on(self.pulses[0].is_on(), 0) | on(self.pulses[1].is_on(), 1) | on(self.triangle.length.left > 0, 2) | on(self.noise.length.left > 0, 3) | on(self.delta.left > 0, 4)
            | on(self.irq, 6) | on(self.delta.irq, 7);
        self.irq = false;
        status
    }

    pub fn write(&mut self, register: u16, value: u8, cycle: u64) {
        self.run(cycle);
        // How long a note is changes only behind the next cycle's step.
        let lasts = matches!(register, 0x4000 | 0x4003 | 0x4004 | 0x4007 | 0x4008 | 0x400B | 0x400C | 0x400F);
        if lasts && matches!(self.step, 1 | 4) && self.begun + self.steps()[self.step as usize] as u64 == cycle + 1 {
            self.run(cycle + 1);
        }
        // Only there a new length can be lost.
        let counted = if self.cycle > cycle { self.cycle } else { NONE };
        match register {
            0x4000..=0x4003 => self.pulses[0].write(register, value, counted),
            0x4004..=0x4007 => self.pulses[1].write(register, value, counted),
            0x4008 => (self.triangle.again, self.triangle.from) = (value & 0x80 != 0, value & 0x7F),
            0x400A => self.triangle.period = self.triangle.period & 0x700 | value as u16,
            0x400B => {
                let t = &mut self.triangle;
                t.period = t.period & 0xFF | (value as u16 & 7) << 8;
                t.length.load(value, counted);
                t.reload = true;
            }
            0x400C => self.noise.envelope.set(value),
            0x400E => (self.noise.short, self.noise.rate) = (value & 0x80 != 0, value & 15),
            0x400F => {
                self.noise.length.load(value, counted);
                self.noise.envelope.start = true;
            }
            0x4010 => {
                let d = &mut self.delta;
                (d.irq_on, d.again, d.rate) = (value & 0x80 != 0, value & 0x40 != 0, value & 15);
                d.irq &= d.irq_on;
            }
            0x4011 => self.delta.level = value & 0x7F,
            0x4012 => self.delta.from = value,
            0x4013 => self.delta.size = value,
            0x4015 => {
                (0..2).for_each(|i| self.pulses[i].switch(value >> i & 1 != 0));
                self.triangle.length.switch(value & 4 != 0);
                self.noise.length.switch(value & 8 != 0);
                let d = &mut self.delta;
                d.irq = false;
                if value & 0x10 == 0 {
                    (d.left, d.wants) = (0, NONE);
                } else if d.left == 0 {
                    d.begin();
                    if !d.has_byte {
                        d.wants = cycle + if cycle & 1 == 0 { 2 } else { 3 };
                    }
                }
            }
            0x4017 => {
                self.quiet = value & 0x40 != 0;
                self.irq &= !self.quiet;
                (self.anew, self.anew_with) = (cycle + if cycle & 1 == 0 { 3 } else { 4 }, value);
            }
            _ => {}
        }
        self.come_out(cycle);
    }

    fn quarter(&mut self) {
        self.pulses.iter_mut().for_each(Pulse::quarter);
        self.triangle.quarter();
        self.noise.envelope.quarter();
    }

    fn half(&mut self, cycle: u64) {
        self.pulses[0].half(true, cycle);
        self.pulses[1].half(false, cycle);
        self.triangle.length.half(self.triangle.again, cycle);
        self.noise.length.half(self.noise.envelope.again, cycle);
    }

    pub fn run(&mut self, to: u64) {
        if to <= self.cycle {
            return;
        }
        loop {
            let step = self.begun + self.steps()[self.step as usize] as u64;
            let at = step.min(self.anew);
            if at > to {
                break;
            }
            self.voices(at);
            if at == self.anew {
                (self.five, self.begun, self.step, self.anew) = (self.anew_with & 0x80 != 0, at, 0, NONE);
                if self.five {
                    self.quarter();
                    self.half(at);
                }
            } else {
                self.irq |= self.step >= 3 && !self.five && !self.quiet;
                match self.step {
                    0 | 2 => self.quarter(),
                    1 | 4 => {
                        self.quarter();
                        self.half(at);
                    }
                    _ => {}
                }
                self.step += 1;
                if self.step == 6 {
                    (self.step, self.begun) = (0, at);
                }
            }
            self.come_out(at);
        }
        self.voices(to);
        self.cycle = to;
    }

    /// What the triangle, the noise and the samples are together now.
    fn others(&self) -> i32 {
        let noise = if self.noise.bits & 1 == 0 { self.noise.volume() } else { 0 };
        let sum = self.triangle.level() as f32 / 8227.0 + noise as f32 / 12_241.0 + self.delta.level as f32 / 22_638.0;
        (159.79 * sum / (1.0 + 100.0 * sum) * FULL) as i32
    }

    fn set_level(&mut self, which: usize, level: i32, cycle: u64) {
        let by = level - self.levels[which];
        if by != 0 {
            self.levels[which] = level;
            self.sound.add(cycle, by);
        }
    }

    fn pulse_volume(&self, i: usize) -> u8 {
        if self.pulses[i].is_mute(i == 0) { 0 } else { self.pulses[i].volume() }
    }

    /// After something was changed from outside.
    fn come_out(&mut self, cycle: u64) {
        let sum = (0..2).map(|i| self.pulses[i].level(self.pulse_volume(i))).sum::<u8>();
        self.set_level(0, PULSES[sum as usize % 31], cycle);
        self.set_level(1, self.others(), cycle);
    }

    fn voices(&mut self, to: u64) {
        let heard = self.sound.rate() > 0;
        // The pulses: nothing from outside changes until then.
        let volumes = [0, 1].map(|i| if heard { self.pulse_volume(i) } else { 0 });
        (0..2).filter(|i| volumes[*i] == 0).for_each(|i| self.pulses[i].skip(to));
        loop {
            let at = self.pulses[0].next().min(self.pulses[1].next());
            if at > to {
                break;
            }
            self.pulses.iter_mut().filter(|p| p.next() == at).for_each(Pulse::step);
            let sum = self.pulses[0].level(volumes[0]) + self.pulses[1].level(volumes[1]);
            self.set_level(0, PULSES[sum as usize % 31], at);
        }

        let (rate, period) = ((if self.pal { &NOISES_PAL } else { &NOISES })[self.noise.rate as usize & 15] as u64, self.bit_period());
        let (triangle, noise) = (heard && self.triangle.is_running(), heard && self.noise.volume() > 0);
        if !triangle {
            // It stays where it is, and its clock goes on.
            let each = self.triangle.period as u32 + 1;
            if self.triangle.next <= to {
                self.triangle.next += ((to - self.triangle.next) as u32 / each + 1) as u64 * each as u64;
            }
        }
        if !noise && self.noise.next <= to {
            self.noise.next += ((to - self.noise.next) as u32 / rate as u32 + 1) as u64 * rate;
        }
        if self.delta.silent && !self.delta.has_byte && self.delta.next <= to {
            let n = (to - self.delta.next) as u32 / period as u32 + 1;
            self.delta.bits_left = ((self.delta.bits_left as u32 + 7 * (n % 8) + 7) % 8 + 1) as u8;
            self.delta.next += n as u64 * period as u64;
        }
        loop {
            let at = self.triangle.next.min(self.noise.next).min(self.delta.next);
            if at > to {
                break;
            }
            if self.triangle.next == at {
                self.triangle.place = (self.triangle.place + 1) & 31;
                self.triangle.next += self.triangle.period as u64 + 1;
            }
            if self.noise.next == at {
                let bits = self.noise.bits;
                let new = (bits ^ bits >> if self.noise.short { 6 } else { 1 }) & 1;
                self.noise.bits = bits >> 1 | new << 14;
                self.noise.next += rate;
            }
            if self.delta.next == at {
                self.delta.step(period);
            }
            self.set_level(1, self.others(), at);
        }
    }

    /// The sound up to this cycle.
    pub fn take(&mut self, cycle: u64, out: &mut Vec<[i16; 2]>) {
        self.run(cycle);
        self.sound.take(cycle, out);
    }
}
