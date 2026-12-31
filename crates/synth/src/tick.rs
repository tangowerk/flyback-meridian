//! What a terminal of the 70s says to each letter.

use crate::parts::{Filter, Noise, Phase, fade, sine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Somebody pressed a key.
    Key,
    /// A letter has come. Spaces say nothing: that is what makes it sound like words.
    Letter(char),
    /// A new line.
    Line,
    /// A text adventure rings, with the high bell or the low one.
    Bell(bool),
}

/// Only one at a time: the next letter cuts off the one before.
#[derive(Clone, Copy)]
pub struct Ticking {
    phase: Phase,
    noise: Noise,
    filter: Filter,
    hz: f32,
    level: f32,
    fall: f32,
    /// How much of it is noise, and where that is.
    rough: f32,
    age: u32,
    /// What is still to be heard of the one before.
    rest: f32,
    last: f32,
}

impl Ticking {
    pub const fn new() -> Self {
        Self { phase: Phase::new(), noise: Noise::new(), filter: Filter::new(), hz: 0.0, level: 0.0, fall: 0.0, rough: 0.0, age: 0, rest: 0.0, last: 0.0 }
    }

    pub fn start(&mut self, tick: Tick) {
        let (hz, level, seconds, rough) = match tick {
            Tick::Key => (620.0, 0.07, 0.014, 0.8),
            Tick::Line => (196.0, 0.09, 0.050, 0.35),
            Tick::Bell(high) => (if high { 1760.0 } else { 440.0 }, 0.2, 0.160, 0.0),
            Tick::Letter(c) if c.is_whitespace() => return,
            Tick::Letter(c) => {
                // Each one has its own pitch, near the others: a word isn't one tone.
                let step = (c as u32 * 7 % 12) as f32;
                (if c.is_ascii_digit() { 1500.0 } else { 1180.0 } + 26.0 * step, 0.055, 0.030, 0.12)
            }
        };
        *self = Self { hz, level, fall: fade(seconds), rough, noise: self.noise, phase: self.phase, filter: Filter::new(), age: 0, rest: self.last, last: self.last };
    }

    pub fn is_silent(&self) -> bool {
        self.level < 1e-4 && self.rest.abs() < 1e-4
    }

    pub fn next(&mut self) -> f32 {
        if self.is_silent() {
            (self.level, self.last) = (0.0, 0.0);
            return 0.0;
        }
        self.phase.go(self.hz);
        let [_, rough, _] = self.filter.go(self.noise.next(), 2600.0, 0.5);
        let rise = if self.age < 24 { self.age as f32 / 24.0 } else { 1.0 };
        self.age = self.age.saturating_add(1);
        self.last = self.level * rise * (sine(self.phase.at()) * (1.0 - self.rough) + rough * self.rough) + self.rest;
        self.level *= self.fall;
        self.rest *= 0.9;
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bell_is_louder_than_a_letter_and_over_soon() {
        for high in [true, false] {
            let mut t = Ticking::new();
            t.start(Tick::Bell(high));
            let peak = (0..2 * 48_000).map(|_| t.next().abs()).fold(0.0, f32::max);
            assert!(t.is_silent() && (0.12..0.25).contains(&peak), "{peak}");
        }
    }

    #[test]
    fn a_letter_is_over_before_the_next_one_and_a_space_is_silent() {
        let mut t = Ticking::new();
        t.start(Tick::Letter(' '));
        assert!(t.is_silent());
        for tick in [Tick::Key, Tick::Letter('a'), Tick::Letter('7'), Tick::Line] {
            t.start(tick);
            let (mut peak, mut before) = (0.0f32, 0.0);
            for _ in 0..48_000 / 10 {
                let s = t.next();
                assert!((s - before).abs() < 0.05, "{tick:?} clicks");
                (peak, before) = (peak.max(s.abs()), s);
            }
            assert!(t.is_silent() && (0.02..0.12).contains(&peak), "{tick:?} {peak}");
        }
    }
}
