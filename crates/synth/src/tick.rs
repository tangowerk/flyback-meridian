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

/// What a letter sounds like, to everybody's own taste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Off,
    /// Short and a little rough, as something that prints.
    Tick,
    /// A pure tone that stands, as of a Morse key.
    Beep,
    /// Hardly a tone, as a relay.
    Click,
}

/// As they are typed, in the order of `Kind::ALL`.
pub const KINDS: [&str; Kind::ALL.len()] = ["off", "tick", "beep", "click"];

impl Kind {
    pub const ALL: [Self; 4] = [Self::Off, Self::Tick, Self::Beep, Self::Click];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manner {
    pub kind: Kind,
    /// Up to 100.
    pub volume: u8,
    /// In Hz, of a letter; each has its own a little above it, but for a beep: a Morse key has only one.
    pub pitch: u16,
}

impl Manner {
    pub const STANDARD: Self = Self { kind: Kind::Tick, volume: 20, pitch: 1200 };
    /// Lowest and highest.
    pub const PITCHES: (u16, u16) = (200, 6000);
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
    /// Of a beep, which doesn't fade.
    key: Option<Key>,
}

/// A Morse key: the tone is as loud all the time, and begins and ends so softly that nothing clicks.
#[derive(Clone, Copy)]
struct Key {
    /// 0 to 1, how far it is on the way to its whole loudness.
    up: f32,
    /// It goes down first: it was still to be heard when the next letter came, and each has a tone of its own.
    dips: bool,
    /// So many samples until it is let go.
    held: u32,
}

impl Key {
    /// Samples of an edge: 4 ms.
    const EDGE: u32 = 192;
    /// With the first edge: with the second one it is over in 28 ms, before the next letter comes at 300 baud.
    const HELD: u32 = 6 * Self::EDGE;

    /// How loud it is now.
    fn next(&mut self) -> f32 {
        self.dips &= self.up > 0.0;
        let rises = !self.dips && self.held > 0;
        if rises {
            self.held -= 1;
        }
        self.up = (self.up + if rises { 1.0 } else { -1.0 } / Self::EDGE as f32).clamp(0.0, 1.0);
        // Half a wave of a cosine.
        0.5 - 0.5 * sine(0.25 + self.up / 2.0)
    }
}

impl Ticking {
    pub const fn new() -> Self {
        Self { phase: Phase::new(), noise: Noise::new(), filter: Filter::new(), hz: 0.0, level: 0.0, fall: 0.0, rough: 0.0, age: 0, rest: 0.0, last: 0.0, key: None }
    }

    pub fn start(&mut self, tick: Tick, manner: Manner) {
        // The bell of a text adventure is no matter of taste.
        if manner.kind == Kind::Off && !matches!(tick, Tick::Bell(_)) {
            return;
        }
        let loud = manner.volume.min(100) as f32 / Manner::STANDARD.volume as f32;
        let (hz, level, seconds, rough) = match tick {
            Tick::Key => (620.0, 0.07 * loud, 0.014, 0.8),
            Tick::Line => (196.0, 0.09 * loud.min(2.5), 0.050, 0.35),
            Tick::Bell(high) => (if high { 1760.0 } else { 440.0 }, 0.2, 0.160, 0.0),
            Tick::Letter(c) if c.is_whitespace() => return,
            Tick::Letter(_) if manner.kind == Kind::Beep => {
                let up = self.key.map_or(0.0, |k| k.up);
                // One that is still on its way down goes on with that, or letters that come fast enough would never be heard.
                let key = Key { up, dips: up > 0.0, held: Key::HELD };
                let rest = if self.key.is_some() { 0.0 } else { self.last };
                *self = Self { hz: manner.pitch.clamp(Manner::PITCHES.0, Manner::PITCHES.1).into(), level: 0.055 * loud, rough: 0.0, rest, key: Some(key), ..*self };
                return;
            }
            Tick::Letter(c) => {
                // Each one has its own pitch, near the others: a word isn't one tone.
                let step = (c as u32 * 7 % 12) as f32;
                let hz = manner.pitch.clamp(Manner::PITCHES.0, Manner::PITCHES.1) as f32 * (if c.is_ascii_digit() { 1.27 } else { 1.0 } + 0.022 * step);
                let (seconds, rough) = match manner.kind {
                    Kind::Click => (0.008, 0.9),
                    _ => (0.030, 0.12),
                };
                (hz, 0.055 * loud, seconds, rough)
            }
        };
        *self = Self { hz, level, fall: fade(seconds), rough, noise: self.noise, phase: self.phase, filter: Filter::new(), age: 0, rest: self.last, last: self.last, key: None };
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
        if let Some(key) = &mut self.key {
            self.last = self.level * key.next() * sine(self.phase.at()) + self.rest;
            self.rest *= 0.9;
            if key.up == 0.0 && key.held == 0 {
                (self.level, self.key) = (0.0, None);
            }
            return self.last;
        }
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
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn a_bell_is_louder_than_a_letter_and_over_soon() {
        for high in [true, false] {
            let mut t = Ticking::new();
            t.start(Tick::Bell(high), Manner { kind: Kind::Off, ..Manner::STANDARD });
            let peak = (0..2 * 48_000).map(|_| t.next().abs()).fold(0.0, f32::max);
            assert!(t.is_silent() && (0.12..0.25).contains(&peak), "{peak}");
        }
    }

    #[test]
    fn a_letter_is_over_before_the_next_one_and_a_space_is_silent() {
        let mut t = Ticking::new();
        t.start(Tick::Letter(' '), Manner::STANDARD);
        assert!(t.is_silent());
        for tick in [Tick::Key, Tick::Letter('a'), Tick::Letter('7'), Tick::Line] {
            t.start(tick, Manner::STANDARD);
            let (mut peak, mut before) = (0.0f32, 0.0);
            for _ in 0..48_000 / 10 {
                let s = t.next();
                assert!((s - before).abs() < 0.05, "{tick:?} clicks");
                (peak, before) = (peak.max(s.abs()), s);
            }
            assert!(t.is_silent() && (0.02..0.12).contains(&peak), "{tick:?} {peak}");
        }
    }

    /// The loudest sample, and how often it goes through zero in the first 20 ms.
    fn heard(manner: Manner) -> (f32, usize) {
        let mut t = Ticking::new();
        t.start(Tick::Letter('a'), manner);
        let all: [f32; 960] = core::array::from_fn(|_| t.next());
        (all.iter().fold(0.0, |m, s| m.max(s.abs())), all.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count())
    }

    #[test]
    fn everybody_has_their_own() {
        let beep = Manner { kind: Kind::Beep, ..Manner::STANDARD };
        let (soft, low) = heard(beep);
        let (loud, _) = heard(Manner { volume: 100, ..beep });
        let (_, high) = heard(Manner { pitch: 2400, ..beep });
        assert!((4.5..5.5).contains(&(loud / soft)) && loud < 0.35, "{soft} {loud}");
        assert!(high.abs_diff(2 * low) <= 2 && low > 40, "{low} {high}");
        assert_eq!(heard(Manner { kind: Kind::Off, ..beep }), (0.0, 0));
        assert_eq!(heard(Manner { volume: 0, ..beep }).0, 0.0);
        // Nothing out of the ordinary, whatever a file says.
        assert!(heard(Manner { volume: 255, pitch: u16::MAX, ..beep }).0 < 0.35);
    }

    /// A Morse key: one tone for all letters, as loud from one edge to the other, and nothing clicks, however fast they come.
    #[test]
    fn a_beep_stands() {
        let beep = Manner { kind: Kind::Beep, ..Manner::STANDARD };
        const MS: usize = 48;
        let all = |every: usize, letters: &str| {
            let mut t = Ticking::new();
            let mut all = Vec::new();
            for c in letters.chars() {
                t.start(Tick::Letter(c), beep);
                all.extend((0..every).map(|_| t.next()));
            }
            // How loud it is, a wave of this pitch at a time.
            let loud: Vec<f32> = all.chunks(40).map(|c| c.iter().fold(0.0, |m, s| s.abs().max(m))).collect();
            assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.055 * 2.0 * 3.15 * 1200.0 / 48_000.0), "{every} clicks");
            (all, loud)
        };
        let (one, loud) = all(50 * MS, "a");
        assert_eq!(one, all(50 * MS, "9").0);
        assert!(loud[5..28].iter().all(|l| (0.053..0.057).contains(l)) && one[29 * MS..].iter().all(|s| *s == 0.0), "{loud:?}");
        // At 300 baud there is silence between two letters, and faster than that each one still has its own beginning.
        assert!(all(33 * MS, "abc").0[30 * MS..32 * MS].iter().all(|s| *s == 0.0));
        let (_, loud) = all(25 * MS, "abcd");
        assert_eq!(loud.windows(2).filter(|w| w[0] >= 0.03 && w[1] < 0.03).count(), 3, "{loud:?}");
        // Faster than two edges, and it can still be heard.
        assert!(all(5 * MS, "abcdefghijkl").1[20..].iter().any(|l| *l > 0.02));
    }
}
