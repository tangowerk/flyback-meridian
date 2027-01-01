//! The YM2612 (OPN2): six FM channels of four operators, of which the last one can give way to samples. Its operators and timers are those of its sister
//! in `crates/ym2610`; here is what is different, as the manual of the YM2608 and the measurements of Nemesis and others describe it.
//!
//! - It computes its operators one after the other, all first ones, all third ones, all second ones, all fourth ones. Whatever needs the wave of one that
//!   hasn't had its turn yet, or only just, gets that of the sample before.
//! - It has a converter of 9 bits for all channels, which come one after the other: of each only the upper bits are heard.
//! - In the first ones that converter has a gap around zero, which makes quiet tones rough. Later ones have none.
//!
//! One sample takes 144 clocks of the chip, 1008 of the console's.
#![no_std]
#![forbid(unsafe_code)]

use flyback_ym2610::fm::{OPERATOR, Operator, SILENT};
use flyback_ym2610::{Timers, kept};

/// Clocks of the chip for a sample.
pub const CLOCKS: u32 = 144;

/// What a channel gives at most. Six of them and the gap of the converter: less than 1600.
pub const MOST: i32 = 256;

/// Samples for one of the 128 steps of the wobble.
const WOBBLE: [u8; 8] = [108, 77, 71, 67, 62, 44, 8, 5];

/// How far vibrato bends a note: for its eight depths, at each of eight steps of a quarter of its wave, in 1/64 of the upper seven bits of the note's number. Every one of these
/// is a sum of two shifts in the chip, so that small numbers lose what is below.
const BEND: [[u8; 8]; 8] = [
    [0; 8], [0, 0, 0, 0, 16, 16, 16, 16], [0, 0, 0, 16, 16, 16, 32, 32], [0, 0, 16, 16, 32, 32, 48, 48], [0, 0, 16, 32, 32, 32, 48, 64], [0, 0, 32, 48, 64, 64, 80, 96], [0, 0, 32, 48, 64, 64, 80, 96], [0, 0, 32, 48, 64, 64, 80, 96],
];

#[derive(Clone, Copy)]
struct Channel {
    operators: [Operator; 4],
    note: u16,
    /// Registers B0h and B4h: how the operators are connected, sides and wobble.
    way: u8,
    sides: u8,
    /// The first one's last two waves, and the second one's last.
    own: [i32; 2],
    second: i32,
}

kept!(Channel { operators note way sides own second });

#[derive(Clone)]
pub struct Ym2612 {
    channels: [Channel; 6],
    /// The third channel can have a note for each of its first three operators.
    notes: [u16; 3],
    mode: u8,
    /// The upper halves of notes wait until the lower ones come: for all channels, and for those of the third one.
    high: [u8; 2],
    wobble: u8,
    wobble_left: u8,
    wobble_at: u8,
    third: u8,
    count: u32,
    /// Keys that the timer has pressed: for one sample.
    tapped: u8,
    timers: Timers,
    /// The register that is written next, of 512.
    at: u16,
    /// What the sixth channel gives instead of its wave, and whether it does.
    sample: u8,
    samples: bool,
    /// Samples until it says that it is ready.
    busy: u8,
    /// The gap in its converter.
    pub rough: bool,
}

kept!(Ym2612 { channels notes mode high wobble wobble_left wobble_at third count tapped timers at sample samples busy ; rough });

impl Default for Ym2612 {
    fn default() -> Self {
        let channel = Channel { operators: [OPERATOR; 4], note: 0, way: 0, sides: 0xC0, own: [0; 2], second: 0 };
        Self {
            channels: [channel; 6], notes: [0; 3], mode: 0, high: [0; 2], wobble: 0, wobble_left: WOBBLE[0], wobble_at: 0, third: 0, count: 0, tapped: 0, timers: Timers::default(), at: 0, sample: 0x80, samples: false,
            busy: 0, rough: true,
        }
    }
}

impl Ym2612 {
    /// The pin: all registers are empty then.
    pub fn reset(&mut self) {
        *self = Self { rough: self.rough, ..Self::default() };
    }

    /// One of its four addresses. Which half a value belongs to was said with its register.
    pub fn write(&mut self, port: u8, v: u8) {
        if port & 1 == 0 {
            self.at = (port as u16 & 2) << 7 | v as u16;
            return;
        }
        self.busy = 2;
        let (half, at) = (self.at as usize >> 8, self.at as u8);
        match (half, at) {
            (0, 0x22) => {
                self.wobble = v;
                if v & 8 == 0 {
                    (self.wobble_at, self.wobble_left) = (0, WOBBLE[v as usize & 7]);
                }
            }
            (0, 0x24) => self.timers.a = self.timers.a & 3 | (v as u16) << 2,
            (0, 0x25) => self.timers.a = self.timers.a & !3 | v as u16 & 3,
            (0, 0x26) => self.timers.b = v,
            (0, 0x27) => {
                self.timers.set_control(v);
                if self.mode != v >> 6 {
                    self.mode = v >> 6;
                    self.tune(2);
                }
            }
            (0, 0x28) => self.keys(v),
            (0, 0x2A) => self.sample = v,
            (0, 0x2B) => self.samples = v & 0x80 != 0,
            (_, 0x30..) => self.write_channel(half, at, v),
            _ => {}
        }
    }

    /// The same at all of its addresses: whether it is busy, and the timers.
    pub fn read(&self) -> u8 {
        self.timers.flags | if self.busy > 0 { 0x80 } else { 0 }
    }

    /// Which of its six channels have a key pressed, in the lowest bits.
    pub fn pressed(&self) -> u8 {
        self.channels.iter().enumerate().fold(0, |all, (i, c)| all | (c.operators.iter().any(|o| o.key) as u8) << i)
    }

    /// The level of its samples, if it plays any.
    pub fn plays(&self) -> Option<u8> {
        self.samples.then_some(self.sample)
    }

    fn channel(half: usize, low: u8) -> Option<usize> {
        (low & 3 != 3).then_some((low as usize & 3) + 3 * half)
    }

    fn write_channel(&mut self, half: usize, at: u8, v: u8) {
        if half == 0 && at & 0xF8 == 0xA8 {
            match at & 7 {
                i @ 0..=2 => self.notes[i as usize] = (self.high[1] as u16) << 8 | v as u16,
                4..=6 => self.high[1] = v & 0x3F,
                _ => {}
            }
            return self.tune(2);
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
            0..3 if channel == 2 && self.mode != 0 => self.notes[[1, 2, 0][operator]],
            _ => self.channels[channel].note,
        }
    }

    fn tune(&mut self, channel: usize) {
        for i in 0..4 {
            let note = self.note(channel, i);
            self.channels[channel].operators[i].tune(note);
        }
    }

    fn keys(&mut self, v: u8) {
        let Some(i) = Self::channel(v as usize >> 2 & 1, v) else { return };
        for (i, operator) in self.channels[i].operators.iter_mut().enumerate() {
            if v & 0x10 << i != 0 { operator.press() } else { operator.release() }
        }
    }

    /// One sample, left and right: see [`MOST`].
    pub fn sample(&mut self) -> [i32; 2] {
        self.busy = self.busy.saturating_sub(1);
        // The first timer presses keys, in one of the third channel's modes.
        if self.timers.step() && self.mode == 2 {
            for (i, operator) in self.channels[2].operators.iter_mut().enumerate().filter(|(_, o)| !o.key) {
                operator.press();
                self.tapped |= 1 << i;
            }
        }
        if self.wobble & 8 != 0 {
            self.wobble_left = self.wobble_left.saturating_sub(1);
            if self.wobble_left == 0 {
                (self.wobble_at, self.wobble_left) = ((self.wobble_at + 1) & 127, WOBBLE[self.wobble as usize & 7]);
            }
        }
        let tapped = core::mem::take(&mut self.tapped);
        self.third += 1;
        let shape = self.third >= 3;
        if shape {
            (self.third, self.count) = (0, self.count.wrapping_add(1));
        }
        let mut sum = [0; 2];
        for i in 0..6 {
            let mut v = self.play(i, shape);
            if i == 5 && self.samples {
                v = (self.sample as i32 - 0x80) * 2;
            }
            let sides = self.channels[i].sides;
            // Its levels lie three steps further apart around zero than anywhere else, also on a side where nothing of the channel is heard.
            let gap = match self.rough {
                true if v >= 0 => 4,
                true => -3,
                false => 0,
            };
            for (side, sum) in sum.iter_mut().enumerate() {
                *sum += gap + if sides << side & 0x80 != 0 { v } else { 0 };
            }
        }
        if tapped != 0 {
            self.channels[2].operators.iter_mut().enumerate().filter(|(i, _)| tapped >> i & 1 != 0).for_each(|(_, o)| o.release());
        }
        sum
    }

    fn play(&mut self, i: usize, shape: bool) -> i32 {
        let (count, wobbles) = (self.count, self.wobble & 8 != 0);
        if self.channels[i].operators.iter().all(|o| !o.key && o.level >= SILENT) {
            (self.channels[i].own, self.channels[i].second) = ([0; 2], 0);
            return 0;
        }
        let bend = if wobbles { self.channels[i].sides & 7 } else { 0 };
        for o in 0..4 {
            let step = if bend != 0 { self.bent(i, o, bend) } else { self.channels[i].operators[o].step };
            let operator = &mut self.channels[i].operators[o];
            if shape {
                operator.shape(count);
            }
            operator.phase = operator.phase.wrapping_add(step) & 0xF_FFFF;
        }
        let quieter = match self.channels[i].sides >> 4 & 3 {
            n @ 1.. if wobbles => {
                // It starts at its quietest.
                let at = if self.wobble_at < 64 { 63 - self.wobble_at } else { self.wobble_at - 64 } as u16;
                (2 * at) >> [0, 3, 1, 0][n as usize]
            }
            _ => 0,
        };
        let channel = &mut self.channels[i];
        let back = match channel.way >> 3 & 7 {
            0 => 0,
            n => (channel.own[0] + channel.own[1]) >> (10 - n),
        };
        let [a, b, c, d] = &channel.operators;
        let (before, second) = (channel.own[1], channel.second);
        let first = a.wave(back, quieter);
        channel.own = [before, first];
        let wave = |o: &Operator, by: i32| o.wave(by >> 1, quieter);
        // The third one has its turn right behind the first and before the second: it gets their last waves. So does the fourth of the second.
        let (two, heard): (i32, [i32; 4]) = match channel.way & 7 {
            0 => (wave(b, first), [wave(d, wave(c, second)), 0, 0, 0]),
            1 => (wave(b, 0), [wave(d, wave(c, before + second)), 0, 0, 0]),
            2 => (wave(b, 0), [wave(d, first + wave(c, second)), 0, 0, 0]),
            3 => (wave(b, first), [wave(d, second + wave(c, 0)), 0, 0, 0]),
            4 => {
                let two = wave(b, first);
                (two, [two, wave(d, wave(c, 0)), 0, 0])
            }
            5 => {
                let two = wave(b, first);
                (two, [two, wave(c, before), wave(d, first), 0])
            }
            6 => {
                let two = wave(b, first);
                (two, [two, wave(c, 0), wave(d, 0), 0])
            }
            _ => {
                let two = wave(b, 0);
                (two, [first, two, wave(c, 0), wave(d, 0)])
            }
        };
        channel.second = two;
        heard.iter().map(|v| v >> 5).sum::<i32>().clamp(-MOST, MOST - 1)
    }

    /// The step of an operator's phase with vibrato.
    fn bent(&self, channel: usize, operator: usize, depth: u8) -> u32 {
        let note = self.note(channel, operator);
        let (number, upper) = (note as u32 & 0x7FF, note as u32 >> 4 & 0x7F);
        let at = self.wobble_at >> 2;
        let near = if at & 8 != 0 { 7 - (at & 7) } else { at & 7 };
        let part = BEND[depth as usize & 7][near as usize] as u32;
        // 64, 32 and 16 of 64 are shifts by 0, 1 and 2.
        let mut by = (0..3).filter(|n| part & 64 >> n != 0).map(|n| upper >> n).sum::<u32>();
        by = (by << depth.saturating_sub(5)) >> 2;
        let bent = if at & 16 != 0 { (2 * number).wrapping_sub(by) } else { 2 * number + by } & 0xFFF;
        self.channels[channel].operators[operator].step_of(note, (bent << (note >> 11 & 7)) >> 2)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;

    fn set(chip: &mut Ym2612, half: u8, at: u8, v: u8) {
        chip.write(2 * half, at);
        chip.write(2 * half + 1, v);
    }

    /// A sine of its fourth operator alone.
    fn plain(chip: &mut Ym2612, half: u8, low: u8) {
        for (at, v) in [(0x30, 1), (0x40, 127), (0x50, 31), (0x60, 0), (0x70, 0), (0x80, 0x0F)] {
            (0..4).for_each(|o| set(chip, half, at + 4 * o + low, v));
        }
        set(chip, half, 0x4C + low, 0);
        set(chip, half, 0xB0 + low, 7);
        set(chip, half, 0xB4 + low, 0xC0);
        set(chip, half, 0xA4 + low, 0x22);
        set(chip, half, 0xA0 + low, 0x69);
        set(chip, 0, 0x28, 0xF0 | half << 2 | low);
    }

    /// How often it goes up through zero.
    fn rises(v: &[i32]) -> usize {
        v.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count()
    }

    #[test]
    fn every_channel_has_its_tone() {
        for (half, low) in (0..2).flat_map(|h| (0..3).map(move |l| (h, l))) {
            let mut chip = Ym2612 { rough: false, ..Ym2612::default() };
            plain(&mut chip, half, low);
            let out: Vec<i32> = (0..53_267).map(|_| chip.sample()[0]).collect();
            // 617 in octave 4 is 440 Hz less a little (manual: 144 * 440 * 2^20 / 7.67 MHz / 2^3 = 1083 for half a step).
            let hz = 617.0 * 8.0 / (1u32 << 20) as f64 * 53_267.0;
            assert!((rises(&out) as f64 - hz).abs() < 2.0, "{} {hz}", rises(&out));
            assert_eq!((out.iter().max(), out.iter().min()), (Some(&255), Some(&-256)));
        }
    }

    #[test]
    fn samples_take_the_sixth_channel() {
        let mut chip = Ym2612 { rough: false, ..Ym2612::default() };
        plain(&mut chip, 1, 2);
        set(&mut chip, 0, 0x2B, 0x80);
        set(&mut chip, 0, 0x2A, 0xFF);
        set(&mut chip, 1, 0xB6, 0x80);
        assert_eq!(chip.sample(), [254, 0]);
        chip.rough = true;
        // The other channels are at zero, which is on the upper side.
        assert_eq!(chip.sample(), [254 + 24, 24]);
        set(&mut chip, 0, 0x2A, 0x7F);
        assert_eq!(chip.sample(), [-2 - 3 + 20, 17]);
    }

    #[test]
    fn timers_and_their_flags() {
        let mut chip = Ym2612::default();
        for (at, v) in [(0x24, 0xFF), (0x25, 0), (0x26, 0xFF), (0x27, 0x0F)] {
            set(&mut chip, 0, at, v);
        }
        let first = |chip: &mut Ym2612, bit: u8| (1..1000).find(|_| {
            chip.sample();
            chip.read() & bit != 0
        });
        assert_eq!(first(&mut chip, 1), Some(4));
        assert_eq!(first(&mut chip, 2), Some(12));
        set(&mut chip, 0, 0x27, 0x3F);
        assert_eq!(chip.read() & 3, 0);
    }

    #[test]
    fn vibrato_is_as_deep_as_the_manual_says() {
        // Cents, of a high number: small ones lose some.
        for (depth, cents) in [(1, 3.4), (2, 6.7), (3, 10.0), (4, 14.0), (5, 20.0), (6, 40.0), (7, 80.0)] {
            let mut chip = Ym2612::default();
            plain(&mut chip, 0, 0);
            set(&mut chip, 0, 0xA4, 0x27);
            set(&mut chip, 0, 0xA0, 0);
            chip.wobble_at = 7 << 2;
            let (usual, most) = (chip.channels[0].operators[3].step, chip.bent(0, 3, depth));
            let found = 1200.0 * (most as f64 / usual as f64).log2();
            assert!((found - cents).abs() < cents * 0.1 + 0.3, "{depth}: {found}");
        }
    }
}
