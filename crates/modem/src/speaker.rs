//! The small speaker of a modem: computes the signals of a [`Course`](crate::Course), sample by sample, as they come out of a telephone line.

use luneo_beam_synth::{Filter, Noise, Phase, RATE, sine};

use crate::course::{Heard, Points, Signal};

/// A sample in microseconds: 125 / 6.
fn micros(samples: u64) -> u64 {
    samples * 125 / 6
}

/// Of the caller, who is near, and of all that comes through the line. An event of Beam has 0.2.
const NEAR: f32 = 0.13;
const FAR: f32 = 0.085;
/// Samples until a signal is there: a jump would be louder than itself.
const RISE: f32 = 1.0 / 48.0;
/// Each of the many tones of V.34 by which a line is measured turns over or not, so that they never come together. From 150 Hz on, 150 apart; those in the
/// middle that are missing there, too, have a 0.
const PROBE: [i8; 25] = [1, -1, 1, 1, 1, 0, 1, 0, 1, 1, -1, 0, 1, 1, -1, 0, 1, -1, 1, -1, -1, -1, -1, 1, 1];

/// One side.
#[derive(Clone, Copy)]
struct Side {
    signal: Signal,
    /// Samples since it began.
    age: u32,
    phase: Phase,
    second: Phase,
    /// The symbol that was, the one that comes, and how far it is from one to the other.
    was: [f32; 2],
    comes: [f32; 2],
    way: f32,
    /// The scrambler, as V.22 has it, and symbols so far.
    bits: u32,
    symbols: u32,
    /// Quarters of a turn.
    turn: u8,
}

impl Side {
    const fn new(bits: u32) -> Self {
        Self { signal: Signal::Silence, age: 0, phase: Phase::new(), second: Phase::new(), was: [0.0; 2], comes: [0.0; 2], way: 1.0, bits, symbols: 0, turn: 0 }
    }

    fn set(&mut self, signal: Signal) {
        if self.signal != signal {
            // The phase goes on: from a tone to the same one nothing is heard.
            *self = Self { phase: self.phase, turn: self.turn, was: [0.0; 2], ..Self::new(self.bits) };
            self.signal = signal;
        }
    }

    /// Ones, scrambled.
    fn bit(&mut self) -> u32 {
        let bit = !(self.bits >> 13 ^ self.bits >> 16) & 1;
        self.bits = self.bits << 1 | bit;
        bit
    }

    fn point(&mut self, points: Points) -> [f32; 2] {
        const CIRCLE: [[f32; 2]; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
        const LEVELS: [f32; 4] = [-0.95, -0.32, 0.32, 0.95];
        self.symbols = self.symbols.wrapping_add(1);
        match points {
            Points::Turn(quarters) => self.turn = (self.turn + quarters) & 3,
            Points::Swap => self.turn ^= 1,
            Points::Four => self.turn = (self.turn + (self.bit() << 1 | self.bit()) as u8) & 3,
            Points::Sixteen => return core::array::from_fn(|_| LEVELS[(self.bit() << 1 | self.bit()) as usize]),
            Points::Many => return core::array::from_fn(|_| (0..5).fold(0, |n, _| n << 1 | self.bit()) as f32 / 15.5 - 1.0),
        }
        CIRCLE[self.turn as usize & 3]
    }

    fn next(&mut self, noise: &mut Noise) -> f32 {
        let age = self.age;
        self.age = self.age.saturating_add(1);
        let tone = |phase: &mut Phase, hz: u16| {
            phase.go(hz as f32);
            sine(phase.at())
        };
        let seconds = age as f32 / RATE as f32;
        let ticks = age as u64 * 1000 / RATE as u64;
        let raw = match self.signal {
            Signal::Silence => return 0.0,
            Signal::Tone(hz) => tone(&mut self.phase, hz),
            Signal::Two(a, b) => 0.55 * (tone(&mut self.phase, a) + tone(&mut self.second, b)),
            Signal::Turned(hz, every, swells) => {
                let turned = (ticks / every.max(1) as u64) & 1 != 0;
                let loud = if swells { 1.0 + 0.2 * tone(&mut self.second, 15) } else { 1.0 };
                loud * if turned { -tone(&mut self.phase, hz) } else { tone(&mut self.phase, hz) }
            }
            Signal::Shifted(zero, one, data) => {
                self.way += 300.0 / RATE as f32;
                if self.way >= 1.0 {
                    self.way -= 1.0;
                    // A letter has a start and a stop; what is between is anything.
                    self.symbols = (self.symbols + 1) % 10;
                    self.turn = match self.symbols {
                        _ if !data => 1,
                        0 => 0,
                        9 => 1,
                        _ => self.bit() as u8,
                    };
                }
                tone(&mut self.phase, if self.turn & 1 != 0 { one } else { zero })
            }
            Signal::Phases(carrier, baud, points) => {
                self.way += baud as f32 / RATE as f32;
                if self.way >= 1.0 {
                    self.way -= 1.0;
                    self.was = self.comes;
                    self.comes = self.point(points);
                }
                // Not at once, or it would be as wide as the whole line.
                let w = self.way * self.way * (3.0 - 2.0 * self.way);
                let [i, q] = [0, 1].map(|n| self.was[n] + (self.comes[n] - self.was[n]) * w);
                self.phase.go(carrier as f32);
                let turns = self.phase.at();
                let quarter = if turns < 0.75 { turns + 0.25 } else { turns - 0.75 };
                1.2 * (i * sine(quarter) - q * sine(turns))
            }
            Signal::Probe(loud) => {
                self.phase.go(150.0);
                let at = self.phase.at();
                let sum: f32 = PROBE.iter().enumerate().filter(|(_, p)| **p != 0).map(|(n, p)| {
                    let turns = at * (n + 1) as f32 + 0.25;
                    *p as f32 * sine(turns - turns as u32 as f32)
                }).sum();
                sum * if loud { 0.34 } else { 0.19 }
            }
            Signal::Pulses(count) => {
                // The contact opens for 60 ms and closes for 40; each time the line clicks.
                let within = age % (RATE / 10);
                let since = if within < RATE * 6 / 100 { within } else { within - RATE * 6 / 100 };
                if age / (RATE / 10) >= count as u32 { 0.0 } else { knock(since, noise) }
            }
            Signal::Click => knock(age, noise),
        };
        if matches!(self.signal, Signal::Click | Signal::Pulses(_)) { raw } else { raw * (seconds * RATE as f32 * RISE).min(1.0) }
    }
}

/// A relay, `age` samples ago.
fn knock(age: u32, noise: &mut Noise) -> f32 {
    if age > 500 {
        return 0.0;
    }
    let fall = 1.0 / (1.0 + (age as f32 / 40.0) * (age as f32 / 40.0));
    let turns = age as f32 * 950.0 / RATE as f32;
    2.2 * fall * (0.6 * sine(turns - turns as u32 as f32) + 0.4 * noise.next())
}

/// Computes what is [`Heard`]. It needs nothing but that: a copy of it that begins in the middle of a part sounds the same.
#[derive(Clone)]
pub struct Speaker {
    near: Side,
    far: Side,
    noise: Noise,
    above: Filter,
    below: Filter,
    /// The line itself is heard as long as somebody is on it.
    hiss: f32,
}

impl Default for Speaker {
    fn default() -> Self {
        Self::new()
    }
}

impl Speaker {
    pub const fn new() -> Self {
        Self { near: Side::new(0x1_5A5A), far: Side::new(0x0_9C31), noise: Noise::new(), above: Filter::new(), below: Filter::new(), hiss: 0.0 }
    }

    /// The next one of 48000 in a second, about from -0.4 to 0.4. `on`: somebody is on the line.
    pub fn next(&mut self, heard: &Heard, on: bool) -> f32 {
        self.near.set(heard.near);
        self.far.set(heard.far);
        self.hiss += (if on { 0.0035 } else { 0.0 } - self.hiss) * 0.002;
        let sum = NEAR * self.near.next(&mut self.noise) + FAR * self.far.next(&mut self.noise) + self.hiss * self.noise.next();
        // A telephone lets through what a voice needs: 300 to 3400 Hz.
        let [_, _, high] = self.above.go(sum, 260.0, 0.7);
        let [low, ..] = self.below.go(high, 3300.0, 0.6);
        low
    }

    /// Nothing is left of what was.
    pub fn is_silent(&self) -> bool {
        self.near.signal == Signal::Silence && self.far.signal == Signal::Silence && self.hiss < 1e-4
    }
}

/// A call that is only to be heard, with nobody's commands: for whoever dials without a modem.
pub struct Playing {
    pub course: crate::Course,
    speaker: Speaker,
    samples: u64,
    heard: Heard,
    loud: f32,
}

impl Playing {
    pub fn new(course: crate::Course, loud: f32) -> Self {
        Self { course, speaker: Speaker::new(), samples: 0, heard: Heard::default(), loud }
    }

    /// Microseconds of the course that were heard.
    pub fn now(&self) -> u64 {
        micros(self.samples)
    }

    /// The course has changed.
    pub fn changed(&mut self) {
        self.heard.until = 0;
    }
}

impl luneo_beam_synth::Voice for Playing {
    fn next(&mut self) -> Option<f32> {
        let now = self.now();
        let ends = self.course.ends_at();
        if ends.is_some_and(|e| now >= e + 40_000) {
            return None;
        }
        if now >= self.heard.until {
            self.heard = self.course.at(now);
        }
        self.samples += 1;
        Some(self.speaker.next(&self.heard, ends.is_none_or(|e| now < e)) * self.loud)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Course, Met};
    use luneo_beam_synth::Voice;
    use std::vec::Vec;

    fn sound(signal: Signal, seconds: f32) -> Vec<f32> {
        let (mut s, heard) = (Speaker::new(), Heard { far: signal, from: 0, until: u64::MAX, near: Signal::Silence });
        (0..(seconds * 48_000.0) as usize).map(|_| s.next(&heard, true)).collect()
    }

    /// How much of this frequency is in it.
    fn power(all: &[f32], hz: f64) -> f64 {
        let (mut i, mut q) = (0.0, 0.0);
        for (n, s) in all.iter().enumerate() {
            let at = core::f64::consts::TAU * hz * n as f64 / 48_000.0;
            i += *s as f64 * at.cos();
            q += *s as f64 * at.sin();
        }
        (i * i + q * q).sqrt() / all.len() as f64
    }

    #[test]
    fn each_signal_is_where_it_belongs() {
        let has = |signal, there: &[f64], not: &[f64]| {
            let all = sound(signal, 0.5);
            let least = there.iter().map(|hz| power(&all, *hz)).fold(f64::MAX, f64::min);
            let most = not.iter().map(|hz| power(&all, *hz)).fold(0.0, f64::max);
            assert!(least > 6.0 * most && least > 0.004, "{signal:?}: {least} {most}");
        };
        has(Signal::Tone(425), &[425.0], &[350.0, 900.0, 2100.0]);
        has(Signal::Two(770, 1336), &[770.0, 1336.0], &[697.0, 852.0, 1209.0, 1477.0]);
        // Unscrambled ones of V.22 are 2250 and 2850 Hz, the changes of V.32 are 600 and 3000 without 1800.
        has(Signal::Phases(2400, 600, Points::Turn(3)), &[2250.0], &[2400.0, 1200.0]);
        has(Signal::Phases(1800, 2400, Points::Turn(2)), &[600.0, 3000.0], &[1800.0, 1200.0]);
        has(Signal::Phases(1800, 2400, Points::Turn(0)), &[1800.0], &[600.0, 3000.0]);
        has(Signal::Shifted(1850, 1650, false), &[1650.0], &[1850.0, 980.0]);
        has(Signal::Probe(true), &[1050.0, 1500.0, 2100.0], &[900.0, 1200.0, 1800.0, 2400.0]);
    }

    #[test]
    fn a_whole_call_is_never_too_loud_and_ends() {
        for speed in crate::SPEEDS {
            let mut course = Course::new("555 0199", false, speed);
            course.tell(Met::Up, 0);
            let mut p = Playing::new(course, 1.0);
            let all: Vec<f32> = core::iter::from_fn(|| p.next()).collect();
            let peak = all.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!((0.1..0.6).contains(&peak), "{speed}: {peak}");
            assert!((all.len() as u64 * 125 / 6).abs_diff(course.ends_at().unwrap()) < 60_000);
            // Data is noise: no part of it repeats, and there is no pause.
            let end = &all[all.len() - 48_000 / 4..all.len() - 48_000 / 20];
            assert!(end.chunks(480).all(|c| c.iter().any(|s| s.abs() > 0.01)), "{speed}");
        }
    }
}
