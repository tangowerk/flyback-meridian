//! Short signals for what happens: a few notes each, all of the same three waves through the same filter, as the sound chips of the 80s made them.

use crate::parts::{Filter, Noise, Phase, fade, power, square, triangle};

/// What can be heard. The order is that of their importance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Event {
    /// A program ended by a fault.
    Crash,
    /// A controller's battery is nearly empty.
    Battery,
    /// Storage that was in use is gone: pulled out, or the network broke.
    Lost,
    Off,
    Start,
    /// A command failed.
    Error,
    /// Something that took long is finished.
    Done,
    /// A picture or a film is on the card.
    Saved,
    /// Storage came or went as it should.
    DiskIn,
    DiskOut,
    ControllerIn,
    ControllerOut,
}

impl Event {
    pub const ALL: [Self; 12] = [
        Self::Crash, Self::Battery, Self::Lost, Self::Off, Self::Start, Self::Error, Self::Done, Self::Saved, Self::DiskIn, Self::DiskOut, Self::ControllerIn,
        Self::ControllerOut,
    ];

    /// For a person who wants to hear it.
    pub fn name(self) -> &'static str {
        ["crash", "battery", "lost", "off", "start", "error", "done", "saved", "disk-in", "disk-out", "pad-in", "pad-out"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }

    /// It is also heard over a game or music.
    pub fn is_urgent(self) -> bool {
        matches!(self, Self::Crash | Self::Battery | Self::Lost | Self::Off)
    }

    fn notes(self) -> &'static [Note] {
        match self {
            Self::Crash => &CRASH,
            Self::Battery => &BATTERY,
            Self::Lost => &LOST,
            Self::Off => &OFF,
            Self::Start => &START,
            Self::Error => &ERROR,
            Self::Done => &DONE,
            Self::Saved => &SAVED,
            Self::DiskIn => &DISK_IN,
            Self::DiskOut => &DISK_OUT,
            Self::ControllerIn => &PAD_IN,
            Self::ControllerOut => &PAD_OUT,
        }
    }
}

#[derive(Clone, Copy)]
enum Wave {
    Triangle,
    /// Up for this part of a turn.
    Pulse(f32),
    /// A new number with each turn, as the chips did it: a low one is a rumble.
    Noise,
}

/// From `at` on, for `long`, in milliseconds. `hz` and `open`, the filter, go from the first to the second value.
#[derive(Clone, Copy)]
struct Note {
    at: u16,
    long: u16,
    wave: Wave,
    hz: (f32, f32),
    open: (f32, f32),
    loud: f32,
}

const fn note(at: u16, long: u16, wave: Wave, hz: (f32, f32), open: (f32, f32), loud: f32) -> Note {
    Note { at, long, wave, hz, open, loud }
}

/// A plucked one that stays where it is.
const fn pluck(at: u16, long: u16, hz: f32, loud: f32) -> Note {
    note(at, long, Wave::Pulse(0.25), (hz, hz), (hz * 5.0, hz * 1.2), loud)
}

const C5: f32 = 523.3;
const E5: f32 = 659.3;
const G5: f32 = 784.0;
const A5: f32 = 880.0;
const C6: f32 = 1046.5;
const D6: f32 = 1174.7;
const G6: f32 = 1568.0;

const CRASH: [Note; 5] = [
    note(0, 60, Wave::Noise, (16000.0, 9000.0), (7000.0, 4000.0), 0.2),
    note(0, 1500, Wave::Noise, (11000.0, 500.0), (3800.0, 90.0), 0.36),
    note(0, 700, Wave::Triangle, (150.0, 32.0), (900.0, 200.0), 0.3),
    // It falls down once more.
    note(260, 1100, Wave::Noise, (2600.0, 240.0), (1300.0, 110.0), 0.24),
    note(620, 1000, Wave::Noise, (900.0, 150.0), (700.0, 90.0), 0.2),
];
const BATTERY: [Note; 4] = [pluck(0, 130, E5, 0.2), pluck(130, 200, C5, 0.2), pluck(420, 130, E5, 0.2), pluck(550, 260, C5, 0.2)];
const LOST: [Note; 3] = [
    note(0, 520, Wave::Pulse(0.4), (G5, 98.0), (3200.0, 180.0), 0.15),
    note(0, 520, Wave::Pulse(0.3), (G5 * 1.012, 99.5), (3200.0, 180.0), 0.1),
    note(330, 260, Wave::Noise, (3000.0, 500.0), (1500.0, 250.0), 0.14),
];
const OFF: [Note; 4] = [
    pluck(0, 160, C6, 0.16),
    pluck(110, 160, G5, 0.16),
    note(220, 900, Wave::Triangle, (C5, 41.0), (2500.0, 300.0), 0.3),
    note(220, 500, Wave::Noise, (9000.0, 900.0), (2500.0, 200.0), 0.07),
];
const START: [Note; 6] = [
    note(0, 420, Wave::Triangle, (65.4, 261.6), (600.0, 2500.0), 0.24),
    pluck(180, 380, C5, 0.13),
    pluck(270, 380, G5, 0.13),
    pluck(360, 420, C6, 0.13),
    pluck(450, 700, G6, 0.1),
    note(450, 800, Wave::Triangle, (261.6, 261.6), (1800.0, 400.0), 0.2),
];
const ERROR: [Note; 2] = [
    note(0, 80, Wave::Triangle, (196.0, 185.0), (1500.0, 600.0), 0.24),
    note(75, 150, Wave::Triangle, (147.0, 131.0), (1300.0, 300.0), 0.24),
];
const DONE: [Note; 4] = [pluck(0, 160, C5, 0.14), pluck(90, 160, E5, 0.14), pluck(180, 160, G5, 0.14), pluck(270, 520, C6, 0.16)];
/// Two blades of a shutter, and a small bell.
const SAVED: [Note; 4] = [
    note(0, 28, Wave::Noise, (14000.0, 8000.0), (6000.0, 2500.0), 0.26),
    note(70, 45, Wave::Noise, (9000.0, 4000.0), (4500.0, 1200.0), 0.26),
    pluck(150, 90, A5, 0.1),
    pluck(215, 260, D6, 0.12),
];
const DISK_IN: [Note; 3] = [note(0, 25, Wave::Noise, (5000.0, 2000.0), (2500.0, 700.0), 0.2), pluck(25, 120, C5, 0.17), pluck(115, 280, G5, 0.17)];
const DISK_OUT: [Note; 3] = [pluck(0, 120, G5, 0.17), pluck(90, 240, C5, 0.17), note(110, 25, Wave::Noise, (3000.0, 1200.0), (1600.0, 500.0), 0.16)];
const PAD_IN: [Note; 3] = [pluck(0, 80, G5, 0.13), pluck(60, 80, C6, 0.13), pluck(120, 260, G6, 0.13)];
const PAD_OUT: [Note; 3] = [pluck(0, 80, G6, 0.13), pluck(60, 80, C6, 0.13), pluck(120, 220, G5, 0.13)];

/// How long a note takes to be there, in samples: without that it would click.
const RISE: u32 = 72;
/// Notes of one event.
const MOST: usize = 6;

/// One note while it sounds.
#[derive(Clone, Copy, Default)]
struct Sounding {
    phase: Phase,
    noise: Noise,
    held: f32,
    filter: Filter,
    hz: f32,
    /// Of the frequency and of the filter, with each sample.
    glide: f32,
    open: f32,
    close: f32,
    level: f32,
    fall: f32,
}

impl Sounding {
    fn new(n: &Note) -> Self {
        let samples = n.long as f32 * 48.0;
        // The ratio of the two as an even way through the octaves.
        let way = |(from, to): (f32, f32)| power(octaves(to / from) / samples);
        let mut noise = Noise::default();
        // Two at the same time aren't the same one.
        (0..n.at % 97).for_each(|_| _ = noise.next());
        Self { noise, hz: n.hz.0, glide: way(n.hz), open: n.open.0, close: way(n.open), level: n.loud, fall: fade(n.long as f32 / 1000.0), ..Self::default() }
    }

    fn next(&mut self, n: &Note, age: u32) -> f32 {
        let new = self.phase.go(self.hz);
        let raw = match n.wave {
            Wave::Triangle => triangle(self.phase.at()),
            Wave::Pulse(wide) => square(self.phase.at(), wide) + 1.0 - 2.0 * wide,
            Wave::Noise => {
                if new {
                    self.held = self.noise.next();
                }
                self.held
            }
        };
        let [low, ..] = self.filter.go(raw, self.open, 0.45);
        let rise = if age < RISE { age as f32 / RISE as f32 } else { 1.0 };
        let out = low * self.level * rise;
        self.level *= self.fall;
        self.hz *= self.glide;
        self.open *= self.close;
        out
    }
}

/// How many octaves from 1 to this: exact at whole ones, within 0.01 between.
fn octaves(ratio: f32) -> f32 {
    let bits = ratio.max(1e-6).to_bits();
    let part = f32::from_bits(bits & 0x7F_FFFF | 0x3F80_0000) - 1.0;
    ((bits >> 23) as i32 - 127) as f32 + part * (1.3465 - 0.3465 * part)
}

/// An event that is heard just now.
#[derive(Clone, Copy)]
pub struct Playing {
    pub event: Event,
    age: u32,
    notes: [Sounding; MOST],
}

impl Playing {
    pub fn new(event: Event) -> Self {
        let mut notes = [Sounding::default(); MOST];
        event.notes().iter().zip(&mut notes).for_each(|(n, s)| *s = Sounding::new(n));
        Self { event, age: 0, notes }
    }

    pub fn next(&mut self) -> Option<f32> {
        let (mut sum, mut is_over) = (0.0, true);
        for (n, s) in self.event.notes().iter().zip(&mut self.notes) {
            let (from, long) = (n.at as u32 * 48, n.long as u32 * 48);
            if self.age < from + long {
                is_over = false;
                if self.age >= from {
                    sum += s.next(n, self.age - from);
                }
            }
        }
        self.age += 1;
        (!is_over).then_some(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn octaves_and_powers_belong_together() {
        for ratio in [0.05, 0.5, 0.8, 1.0, 1.3, 2.0, 3.0, 40.0] {
            assert!((power(octaves(ratio)) / ratio - 1.0).abs() < 0.01, "{ratio}");
        }
    }

    #[test]
    fn every_event_is_short_not_loud_and_ends_without_a_click() {
        for event in Event::ALL {
            assert_eq!(Event::from_name(event.name()), Some(event));
            assert!(event.notes().len() <= MOST);
            let mut playing = Playing::new(event);
            let all: Vec<f32> = core::iter::from_fn(|| playing.next()).collect();
            let peak = all.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let seconds = all.len() as f32 / 48_000.0;
            let (most, longest) = if event == Event::Crash { (0.75, 1.7) } else { (0.45, 1.3) };
            assert!((0.08..most).contains(&peak), "{event:?} {peak}");
            assert!((0.1..longest).contains(&seconds), "{event:?} {seconds}");
            assert!(all[0].abs() < 0.01 && all[all.len() - 1].abs() < 0.01, "{event:?}");
        }
    }
}
