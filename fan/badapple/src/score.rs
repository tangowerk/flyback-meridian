//! The music. The melody is "Bad Apple!!" by ZUN (Team Shanghai Alice), from the game Lotus Land Story of 1998: it isn't ours, and not under the
//! licence of this program. Harmony, bass, drums, the hook between the verses and all sounds are our own arrangement, written for this play: no
//! recording and no arrangement of anybody else is used, and no file.

use alloc::{vec, vec::Vec};

use luneo_beam_shadow::math::{exp, mix, part};
use luneo_beam_shadow::synth::{Drum, Patch, Synth, Wave};

/// Beats a minute, bars in all, and sixteenths in a bar.
pub const TEMPO: f32 = 138.0;
pub const BARS: usize = 126;
pub const STEPS: usize = 16;
/// Seconds of a bar.
pub const BAR: f32 = 240.0 / TEMPO;

pub(crate) const VERSE: [&str; 8] = [
    "eb4 f4 gb4 ab4 bb4:4 eb5 db5", "bb4:4 eb4:4 bb4 ab4 gb4 f4", "eb4 f4 gb4 ab4 bb4:4 ab4 gb4", "f4 eb4 f4 gb4 f4 eb4 d4 f4",
    "eb4 f4 gb4 ab4 bb4:4 eb5 db5", "bb4:4 eb4:4 bb4 ab4 gb4 f4", "eb4 f4 gb4 ab4 bb4:4 ab4 gb4", "f4:4 gb4:4 ab4:4 bb4:4",
];
pub(crate) const CHORUS: [&str; 16] = [
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 eb5 f5", "gb5 f5 eb5 db5 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:8",
];
/// Ours: what is played between.
const HOOK: [&str; 4] = ["eb5:3 bb4:3 gb4:4 ab4:3 bb4:3", "db5:3 ab4:3 f4:4 gb4:3 ab4:3", "eb5:3 bb4:3 gb4:4 bb4:3 eb5:3", "f5:3 eb5:3 db5:4 bb4:3 ab4:3"];

/// Chords, lowest note first, and the bass below them.
pub(crate) type Chord = [f32; 4];
pub(crate) const EBM: Chord = [51.0, 54.0, 58.0, 39.0];
pub(crate) const CB: Chord = [51.0, 54.0, 59.0, 35.0];
pub(crate) const DB: Chord = [49.0, 53.0, 56.0, 37.0];
pub(crate) const GB: Chord = [49.0, 54.0, 58.0, 42.0];
pub(crate) const ABM: Chord = [51.0, 56.0, 59.0, 44.0];
pub(crate) const BB: Chord = [50.0, 53.0, 58.0, 34.0];

pub(crate) const ON_VERSE: [Chord; 8] = [EBM, GB, CB, BB, EBM, GB, CB, DB];
/// Not the chords that are known from the arrangement everybody has heard: ours go down from the major key and come back by the dominant.
pub(crate) const ON_CHORUS: [Chord; 4] = [GB, EBM, ABM, BB];
pub(crate) const ON_CHORUS_END: [Chord; 4] = [GB, ABM, CB, EBM];
const ON_HOOK: [Chord; 4] = [EBM, DB, CB, DB];
const ON_BRIDGE: [Chord; 8] = [CB, DB, EBM, GB, ABM, EBM, CB, BB];

/// Parts of the play, and the bar each begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Begin,
    Hook,
    Verse,
    Chorus,
    Break,
    Second,
    Double,
    Bridge,
    Last,
    End,
}

pub const PARTS: [(usize, Part); 10] = [
    (0, Part::Begin), (8, Part::Hook), (16, Part::Verse), (32, Part::Chorus), (48, Part::Break), (56, Part::Second), (72, Part::Double), (88, Part::Bridge), (104, Part::Last), (120, Part::End),
];

/// The part a bar belongs to, and how many bars of it are over.
pub fn part_of(bar: usize) -> (Part, usize) {
    let (from, part) = PARTS.iter().rev().find(|p| p.0 <= bar).copied().unwrap_or(PARTS[0]);
    (part, bar - from)
}

// Who has which voice.
const LEAD: usize = 0;
const SECOND: usize = 1;
const HIGH: usize = 2;
const RUN: usize = 3;
const BASS: usize = 4;
const SUB: usize = 5;
const PAD: usize = 6;
const BELL: usize = 9;
const PICK: usize = 12;
const VOICES: usize = 14;

const LEAD_PATCH: Patch = Patch {
    wave: Wave::Pulse(0.42, 0.22, 0.31), level: 0.23, attack: 0.004, decay: 0.35, sustain: 0.62, release: 0.09, cutoff: 6200.0, sweep: 1.0, fall: 0.10, dull: 0.55, vibrato: 0.22, wait: 0.16, bend: -0.7,
    slide: 0.018, echo: 0.26, room: 0.14, duck: 0.12, ..Patch::PLAIN
};
const SECOND_PATCH: Patch = Patch { wave: Wave::Saw, level: 0.13, side: 0.35, beside: 0.11, cutoff: 4800.0, ..LEAD_PATCH };
const HIGH_PATCH: Patch = Patch { wave: Wave::Pulse(0.25, 0.10, 0.4), level: 0.10, side: -0.4, echo: 0.45, ..LEAD_PATCH };
const HOOK_PATCH: Patch = Patch { wave: Wave::Pulse(0.5, 0.30, 0.7), level: 0.27, decay: 0.2, sustain: 0.35, cutoff: 2600.0, sweep: 2.4, dull: 0.35, ..LEAD_PATCH };
/// A chord as home computers played it.
const RUN_PATCH: Patch = Patch {
    wave: Wave::Pulse(0.30, 0.18, 0.23), level: 0.12, side: -0.25, attack: 0.002, decay: 0.12, sustain: 0.35, release: 0.05, cutoff: 7600.0, sweep: 0.0, dull: 0.7, echo: 0.18, room: 0.05, duck: 0.45, ..Patch::PLAIN
};
const PICK_PATCH: Patch = Patch {
    wave: Wave::Pulse(0.18, 0.08, 0.17), level: 0.11, side: 0.45, attack: 0.001, decay: 0.09, sustain: 0.0, release: 0.05, cutoff: 2300.0, sweep: 2.0, fall: 0.06, dull: 0.4, echo: 0.34, room: 0.10, duck: 0.2, ..Patch::PLAIN
};
const BASS_PATCH: Patch = Patch {
    wave: Wave::Saw, level: 0.17, attack: 0.002, decay: 0.16, sustain: 0.55, release: 0.03, cutoff: 340.0, sweep: 3.0, fall: 0.055, dull: 0.38, beside: 0.07, duck: 0.62, ..Patch::PLAIN
};
const SUB_PATCH: Patch = Patch { wave: Wave::Triangle, level: 0.145, attack: 0.004, decay: 0.3, sustain: 0.9, release: 0.04, cutoff: 700.0, duck: 0.85, ..Patch::PLAIN };
const PAD_PATCH: Patch = Patch {
    wave: Wave::Saw, level: 0.062, attack: 0.25, decay: 1.0, sustain: 0.8, release: 0.35, cutoff: 1500.0, dull: 0.7, beside: 0.13, echo: 0.10, room: 0.34, duck: 0.7, ..Patch::PLAIN
};
const BELL_PATCH: Patch = Patch {
    wave: Wave::Bell(3.0, 0.22), level: 0.13, attack: 0.001, decay: 1.1, sustain: 0.0, release: 0.5, cutoff: 9000.0, echo: 0.38, room: 0.32, ..Patch::PLAIN
};

#[derive(Clone, Copy, Debug)]
enum What {
    Note { voice: usize, patch: &'static Patch, keys: [f32; 4], count: usize, loud: f32, seconds: f32, cutoff: f32 },
    Beat(Drum, f32),
}

/// How many sixteenths a word lasts, and its key. `eb4:4`; without a number two of them.
pub(crate) fn word(word: &str) -> (Option<f32>, usize) {
    let (name, long) = word.split_once(':').map_or((word, 2), |(n, l)| (n, l.parse().expect("a length")));
    let name = name.as_bytes();
    if name[0] == b'.' {
        return (None, long);
    }
    let key = [9, 11, 0, 2, 4, 5, 7][(name[0] - b'a') as usize] - (name.len() == 3) as i32;
    let octave = (name[name.len() - 1] - b'0') as i32;
    (Some((key + 12 * (octave + 1)) as f32), long)
}

struct Writer {
    events: Vec<(u32, What)>,
}

impl Writer {
    fn note(&mut self, voice: usize, patch: &'static Patch, bar: usize, step: usize, long: f32, keys: &[f32], loud: f32) {
        let mut own = [0.0; 4];
        own.iter_mut().zip(keys).for_each(|(o, k)| *o = *k);
        self.events.push(((bar * STEPS + step) as u32, What::Note { voice, patch, keys: own, count: keys.len(), loud, seconds: long * BAR / STEPS as f32, cutoff: 1.0 }));
    }

    /// The last one has its filter further open or closed.
    fn open(&mut self, by: f32) {
        if let Some((_, What::Note { cutoff, .. })) = self.events.last_mut() {
            *cutoff = by;
        }
    }

    fn beat(&mut self, bar: usize, step: usize, drum: Drum, loud: f32) {
        self.events.push(((bar * STEPS + step) as u32, What::Beat(drum, loud)));
    }

    /// `slow`: so many times as long, from the beginning of `bar` on.
    fn line(&mut self, voice: usize, patch: &'static Patch, bar: usize, text: &str, up: f32, loud: f32, slow: usize, held: f32) {
        let mut step = 0;
        for w in text.split_whitespace() {
            let (key, long) = word(w);
            if let Some(key) = key {
                self.note(voice, patch, bar, step, (long * slow) as f32 * held, &[key + up], loud);
            }
            step += long * slow;
        }
    }

    /// Four on the floor. `full`: from 0, only the kick, to 3.
    fn drums(&mut self, bar: usize, full: usize, is_last: bool) {
        for step in 0..STEPS {
            if step % 4 == 0 && !(is_last && step == 12) {
                self.beat(bar, step, Drum::Kick, 0.72);
            }
            if full > 0 && step % 8 == 4 {
                self.beat(bar, step, Drum::Snare, 0.62);
                self.beat(bar, step, Drum::Clap, 0.42);
            }
            if full > 1 && step % 4 == 2 {
                self.beat(bar, step, Drum::Open, 0.62);
            }
            if full > 0 && step % 2 == 0 || full > 2 {
                self.beat(bar, step, Drum::Hat, [0.55, 0.25, 0.40, 0.28][step % 4]);
            }
        }
        if is_last {
            for (step, loud) in [(10, 0.35), (12, 0.5), (13, 0.4), (14, 0.6), (15, 0.7)] {
                self.beat(bar, step, Drum::Snare, loud);
            }
            self.beat(bar, 11, Drum::Tom, 0.6);
        }
    }

    fn bass(&mut self, bar: usize, chord: &Chord, up: f32, is_busy: bool) {
        let root = chord[3] + up;
        // Between the beats of the drum, so that both have room.
        let steps: &[(usize, f32, f32)] = if is_busy {
            &[(0, 0.0, 0.8), (2, 12.0, 1.0), (3, 0.0, 0.7), (6, 12.0, 1.0), (7, 0.0, 0.7), (8, 0.0, 0.8), (10, 12.0, 1.0), (11, 0.0, 0.7), (13, 7.0, 0.8), (14, 12.0, 1.0), (15, 10.0, 0.8)]
        } else {
            &[(0, 0.0, 0.9), (3, 0.0, 0.8), (6, 0.0, 0.9), (8, 0.0, 0.7), (11, 0.0, 0.8), (14, 12.0, 0.9)]
        };
        for (step, key, loud) in steps {
            self.note(BASS, &BASS_PATCH, bar, *step, if is_busy { 0.9 } else { 1.7 }, &[root + key], *loud);
        }
        self.note(SUB, &SUB_PATCH, bar, 0, 15.5, &[if root < 36.0 { root + 12.0 } else { root } - 12.0 * (root >= 41.0) as i32 as f32], 1.0);
    }

    fn pad(&mut self, bar: usize, bars: usize, chord: &Chord, up: f32, loud: f32, open: f32) {
        for (i, key) in chord.iter().take(3).enumerate() {
            self.note(PAD + i, &PAD_PATCH, bar, 0, (bars * STEPS) as f32 - 0.5, &[key + 12.0 * (i == 0) as i32 as f32 + up], loud);
            self.open(open);
        }
    }

    /// The chord in runs, short and between the beats.
    fn run(&mut self, bar: usize, chord: &Chord, up: f32, steps: &[usize], loud: f32) {
        for step in steps {
            let keys = [chord[0] + 12.0 + up, chord[1] + 12.0 + up, chord[2] + 12.0 + up, chord[0] + 24.0 + up];
            self.note(RUN, &RUN_PATCH, bar, *step, 1.4, &keys, loud);
        }
    }

    /// Sixteenths up and down through the chord.
    fn picks(&mut self, bar: usize, chord: &Chord, up: f32, loud: f32, open: f32) {
        const WAY: [usize; 16] = [0, 1, 2, 3, 4, 3, 2, 1, 0, 2, 1, 3, 2, 4, 3, 5];
        for (step, i) in WAY.into_iter().enumerate() {
            let key = chord[i % 3] + 12.0 * (1 + i / 3) as f32 + up;
            self.note(PICK + step % 2, &PICK_PATCH, bar, step, 1.0, &[key], loud * if step % 4 == 0 { 1.0 } else { 0.75 });
            self.open(open);
        }
    }

    fn write(&mut self, bar: usize) {
        let (part, n) = part_of(bar);
        match part {
            Part::Begin => {
                let chord = &ON_HOOK[n / 2];
                // Dull at first, and then the light comes on.
                self.picks(bar, chord, 0.0, mix(0.7, 1.15, n as f32 / 7.0), mix(0.35, 1.6, n as f32 / 7.0));
                if n % 2 == 0 {
                    self.pad(bar, 2, chord, 0.0, 0.9, mix(0.4, 1.3, n as f32 / 7.0));
                }
                // The first notes of the tune, far away.
                match n {
                    2 => self.line(BELL, &BELL_PATCH, bar, "eb5:4 f5:4 gb5:4 ab5:4", 0.0, 0.7, 1, 2.0),
                    3 => self.line(BELL, &BELL_PATCH, bar, "bb5:8 bb4:8", 0.0, 0.8, 1, 2.0),
                    5 => self.line(BELL, &BELL_PATCH, bar, "eb5:4 f5:4 gb5:4 ab5:4", 0.0, 0.8, 1, 2.0),
                    6 => {
                        self.line(BELL, &BELL_PATCH, bar, "bb5:8 db6:8", 0.0, 0.9, 1, 2.0);
                        self.beat(bar, 0, Drum::Rise, 0.4);
                    }
                    _ => {}
                }
            }
            Part::Hook | Part::Break => {
                let chord = &ON_HOOK[n / 2];
                if n == 0 {
                    self.beat(bar, 0, Drum::Crash, 0.8);
                }
                self.line(LEAD, &HOOK_PATCH, bar, HOOK[n % 4], if part == Part::Break { 0.0 } else { -12.0 }, 1.0, 1, 0.8);
                self.line(HIGH, &HIGH_PATCH, bar, HOOK[n % 4], 12.0, if n >= 4 { 1.0 } else { 0.0 }, 1, 0.8);
                self.bass(bar, chord, 0.0, n >= 4);
                self.run(bar, chord, 0.0, &[2, 5, 10, 13], 1.0);
                self.picks(bar, chord, 0.0, 0.8, 0.9);
                self.drums(bar, if n < 4 && part == Part::Hook { 1 } else { 2 }, n == 7);
                if n % 2 == 0 {
                    self.pad(bar, 2, chord, 0.0, 0.7, 1.0);
                }
            }
            Part::Verse | Part::Second => {
                let (chord, is_second) = (&ON_VERSE[n % 8], part == Part::Second);
                self.line(LEAD, &LEAD_PATCH, bar, VERSE[n % 8], 0.0, 1.0, 1, 0.92);
                if n >= 8 || is_second {
                    self.line(SECOND, &SECOND_PATCH, bar, VERSE[n % 8], if n >= 8 { 0.0 } else { -12.0 }, 1.0, 1, 0.92);
                }
                if n >= 8 && is_second {
                    self.line(HIGH, &HIGH_PATCH, bar, VERSE[n % 8], 12.0, 0.8, 1, 0.8);
                }
                self.bass(bar, chord, 0.0, n >= 8);
                self.run(bar, chord, 0.0, if n >= 8 { &[2, 6, 10, 14] } else { &[2, 10] }, 0.9);
                if n >= 8 || is_second {
                    self.picks(bar, chord, 0.0, 0.7, 1.0);
                }
                self.pad(bar, 1, chord, 0.0, 0.8, 0.9);
                self.drums(bar, if n < 8 && !is_second { 1 } else { 2 }, n % 8 == 7);
                if n % 8 == 0 {
                    self.beat(bar, 0, Drum::Crash, 0.6);
                }
                if n == 14 {
                    self.beat(bar, 0, Drum::Rise, 0.55);
                }
            }
            Part::Chorus | Part::Double | Part::Last => {
                let up = if part == Part::Last { 2.0 } else { 0.0 };
                let chord = if n >= 12 { &ON_CHORUS_END[n % 4] } else { &ON_CHORUS[n % 4] };
                self.line(LEAD, &LEAD_PATCH, bar, CHORUS[n], up, 1.05, 1, 0.92);
                self.line(SECOND, &SECOND_PATCH, bar, CHORUS[n], up - if n % 8 < 4 { 12.0 } else { 0.0 }, 1.1, 1, 0.92);
                if n >= 8 || part != Part::Chorus {
                    self.line(HIGH, &HIGH_PATCH, bar, CHORUS[n], up + 12.0, 0.9, 1, 0.8);
                }
                self.bass(bar, chord, up, true);
                self.run(bar, chord, up, &[0, 3, 6, 8, 11, 14], 0.9);
                self.picks(bar, chord, up, 0.8, 1.4);
                self.pad(bar, 1, chord, up, 1.0, 1.5);
                self.drums(bar, 3, n % 8 == 7);
                if n % 8 == 0 {
                    self.beat(bar, 0, Drum::Crash, 0.85);
                }
                if part == Part::Last && n % 2 == 1 {
                    self.line(BELL, &BELL_PATCH, bar, ".:8 eb6:2 db6:2 bb5:2 ab5:2", up, 0.55, 1, 1.5);
                }
            }
            Part::Bridge => {
                let chord = &ON_BRIDGE[n / 2];
                if n % 2 == 0 {
                    // The verse at half its speed, from a music box, and what it leaves out answers below.
                    self.line(BELL, &BELL_PATCH, bar, VERSE[n / 2], 12.0, 1.3, 2, 1.6);
                    self.line(BELL + 1, &BELL_PATCH, bar, [".:6 bb4:6 gb4:4", ".:6 ab4:6 f4:4"][n / 2 % 2], 0.0, 0.7, 2, 1.6);
                    self.pad(bar, 2, chord, 0.0, 1.7, mix(0.7, 1.8, part_from(n, 6, 16)));
                    self.note(SUB, &SUB_PATCH, bar, 0, 31.0, &[chord[3] + if chord[3] < 36.0 { 12.0 } else { 0.0 }], 0.75);
                }
                self.picks(bar, chord, 0.0, mix(0.5, 1.2, part_from(n, 4, 16)), mix(0.4, 1.5, part_from(n, 4, 16)));
                if n >= 8 {
                    (0..4).for_each(|b| self.beat(bar, b * 4 + 2, Drum::Hat, 0.35));
                    self.beat(bar, 0, Drum::Kick, 0.6);
                    self.beat(bar, 10, Drum::Tom, 0.35);
                }
                if n == 14 {
                    self.beat(bar, 0, Drum::Rise, 0.65);
                }
                if n >= 14 {
                    (0..STEPS).filter(|s| n == 15 || s % 2 == 0).for_each(|s| self.beat(bar, s, Drum::Snare, mix(0.15, 0.6, ((n - 14) * STEPS + s) as f32 / 32.0)));
                }
            }
            Part::End => {
                // The hook once more, from the box, and the last chord stays in the room.
                match n {
                    0 => {
                        self.beat(bar, 0, Drum::Crash, 0.9);
                        self.beat(bar, 0, Drum::Kick, 1.0);
                        self.line(BELL, &BELL_PATCH, bar, "f5:4 g5:4 ab5:4 bb5:4", 0.0, 0.9, 1, 2.0);
                        self.pad(bar, 2, &EBM, 2.0, 1.1, 1.2);
                        self.note(SUB, &SUB_PATCH, bar, 0, 24.0, &[41.0], 0.8);
                    }
                    1 => self.line(BELL, &BELL_PATCH, bar, "c6:8 c5:8", 0.0, 0.8, 1, 2.0),
                    2 => self.line(BELL, &BELL_PATCH, bar, "f5:16", 0.0, 0.7, 1, 2.0),
                    3 => {
                        self.line(BELL, &BELL_PATCH, bar, ".:8 bb4:8", 0.0, 0.55, 1, 2.0);
                        self.pad(bar, 2, &EBM, 2.0, 0.7, 0.8);
                    }
                    _ => {}
                }
            }
        }
    }
}

fn part_from(n: usize, from: usize, to: usize) -> f32 {
    part(from as f32, to as f32, n as f32)
}

/// Plays it: samples come out, one after the other, and it knows where in the play each of them is.
pub struct Band {
    synth: Synth,
    events: Vec<(u32, What)>,
    next: usize,
    /// Samples since the beginning.
    at: u64,
    rate: u32,
}

impl Band {
    pub fn new(rate: u32) -> Self {
        let mut writer = Writer { events: vec![] };
        (0..BARS).for_each(|bar| writer.write(bar));
        writer.events.sort_by_key(|e| e.0);
        // Three sixteenths later it comes back from the other side.
        let mut synth = Synth::new(rate, VOICES, BAR * 3.0 / 16.0);
        synth.level = 0.72;
        Self { synth, events: writer.events, next: 0, at: 0, rate }
    }

    fn sample_of(&self, step: u32) -> u64 {
        (step as f64 * BAR as f64 / STEPS as f64 * self.rate as f64) as u64
    }

    /// Goes on from there; what began before isn't heard.
    pub fn seek(&mut self, seconds: f32) {
        self.at = (seconds as f64 * self.rate as f64) as u64;
        self.next = self.events.iter().position(|e| self.sample_of(e.0) >= self.at).unwrap_or(self.events.len());
        self.synth.hush();
    }

    pub fn sample(&mut self) -> [i16; 2] {
        while self.next < self.events.len() && self.sample_of(self.events[self.next].0) <= self.at {
            match self.events[self.next].1 {
                What::Note { voice, patch, keys, count, loud, seconds, cutoff } if loud > 0.0 => {
                    let patch = Patch { cutoff: patch.cutoff * cutoff, ..*patch };
                    self.synth.play(voice, &patch, &keys[..count], loud, seconds);
                }
                What::Note { .. } => {}
                What::Beat(drum, loud) => self.synth.beat(drum, loud),
            }
            self.next += 1;
        }
        self.at += 1;
        self.synth.sample().map(|s| (s * 32_000.0) as i16)
    }
}

/// How strong the beat is at a time, 1 right on it: for whatever moves with it.
pub fn beat(seconds: f32, quick: f32) -> f32 {
    let beats = seconds * TEMPO / 60.0;
    exp(-(beats - luneo_beam_shadow::math::floor(beats)) * quick)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bars_are_full() {
        for line in VERSE.iter().chain(&CHORUS).chain(&HOOK) {
            let words: Vec<_> = line.split_whitespace().map(word).collect();
            assert_eq!(words.iter().map(|w| w.1).sum::<usize>(), STEPS, "{line}");
            assert!(words.iter().all(|w| w.0.is_some_and(|k| (60.0..=79.0).contains(&k))), "{line}");
        }
        assert_eq!((word("eb4").0, word("a4").0, word("cb5").0, word("bb3:4")), (Some(63.0), Some(69.0), Some(71.0), (Some(58.0), 4)));
        assert_eq!((part_of(0), part_of(39), part_of(123)), ((Part::Begin, 0), (Part::Chorus, 7), (Part::End, 3)));
    }

    #[test]
    fn it_plays_the_same_from_anywhere_and_ends_quietly() {
        let mut band = Band::new(48_000);
        assert!(band.events.windows(2).all(|e| e[0].0 <= e[1].0) && band.events.len() > 4000);
        band.seek(BAR * 40.0);
        let (from, loud) = (band.next, (0..48_000).map(|_| band.sample()[0].unsigned_abs()).max().unwrap());
        assert!(band.next > from + 20 && (8_000..32_001).contains(&loud), "{loud}");
        band.seek(BAR * BARS as f32 - 0.2);
        assert!((0..4800).all(|_| band.sample()[0].unsigned_abs() < 600));
    }
}
