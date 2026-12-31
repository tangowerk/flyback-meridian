//! The music. The melody is "Bad Apple!!" by ZUN (Team Shanghai Alice), from the game Lotus Land Story of 1998: it isn't ours, and not under the
//! licence of this program. Harmony, bass, drums, the riff between the verses and all sounds are our own arrangement, written for this play: no
//! recording and no arrangement of anybody else is used, and no file.
//!
//! Punk on a sound chip: raw pulses, a bass that gallops, everything overdriven, and it begins with the drums alone.

use alloc::vec::Vec;

use luneo_beam_shadow::math::{exp, floor};
use luneo_beam_shadow::synth::{Drum, Kit, Patch, Synth, Wave};

/// Beats a minute, bars in all, and sixteenths in a bar.
pub const TEMPO: f32 = 138.0;
pub const BARS: usize = 126;
pub const STEPS: usize = 16;
/// Seconds of a bar.
pub const BAR: f32 = 240.0 / TEMPO;
/// In a sixteenth: a grace note is a little before its beat.
const TICKS: usize = 12;

const VERSE: [&str; 8] = [
    "eb4 f4 gb4 ab4 bb4:4 eb5 db5", "bb4:4 eb4:4 bb4 ab4 gb4 f4", "eb4 f4 gb4 ab4 bb4:4 ab4 gb4", "f4 eb4 f4 gb4 f4 eb4 d4 f4",
    "eb4 f4 gb4 ab4 bb4:4 eb5 db5", "bb4:4 eb4:4 bb4 ab4 gb4 f4", "eb4 f4 gb4 ab4 bb4:4 ab4 gb4", "f4:4 gb4:4 ab4:4 bb4:4",
];
const CHORUS: [&str; 16] = [
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:4 db4 eb4", "f4 gb4 ab4 bb4 eb4:4 ab4 bb4",
    "db5 eb5 bb4 ab4 bb4:4 ab4 bb4", "db5 eb5 bb4 ab4 bb4:4 eb5 f5", "gb5 f5 eb5 db5 bb4:4 ab4 bb4", "ab4 gb4 f4 db4 eb4:8",
];
/// Ours: the riff between the verses, and what the machine plays.
const RIFF: [&str; 4] = ["eb5:3 bb4:3 gb4:4 ab4:3 bb4:3", "db5:3 ab4:3 f4:4 gb4:3 ab4:3", "eb5:3 bb4:3 gb4:4 bb4:3 eb5:3", "f5:3 eb5:3 db5:4 bb4:3 ab4:3"];
const MACHINE: [&str; 4] = ["eb4:3 eb4:3 gb4:2 f4:3 db4:3 eb4:2", "eb4:3 eb4:3 ab4:2 gb4:3 f4:3 db4:2", "gb4:3 gb4:3 bb4:2 ab4:3 f4:3 gb4:2", "ab4:3 ab4:3 db5:2 bb4:3 ab4:3 f4:2"];
const CLIMB: [&str; 2] = ["eb4:3 gb4:3 bb4:2 f4:3 ab4:3 db5:2", "gb4:3 bb4:3 eb5:2 ab4:3 db5:3 f5:2"];

/// Chords, lowest note first, and the bass below them.
type Chord = [f32; 4];
const EBM: Chord = [51.0, 54.0, 58.0, 39.0];
const CB: Chord = [51.0, 54.0, 59.0, 35.0];
const DB: Chord = [49.0, 53.0, 56.0, 37.0];
const GB: Chord = [49.0, 54.0, 58.0, 42.0];
const ABM: Chord = [51.0, 56.0, 59.0, 44.0];
const BB: Chord = [50.0, 53.0, 58.0, 34.0];

const ON_VERSE: [Chord; 8] = [EBM, GB, CB, BB, EBM, GB, CB, DB];
/// Not the chords that are known from the arrangement everybody has heard: ours go down from the major key and come back by the dominant.
const ON_CHORUS: [Chord; 4] = [GB, EBM, ABM, BB];
const ON_CHORUS_END: [Chord; 4] = [GB, ABM, CB, EBM];
const ON_RIFF: [Chord; 4] = [EBM, DB, CB, DB];
const ON_MACHINE: [Chord; 4] = [EBM, EBM, CB, DB];

/// Parts of the play, and the bar each begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Drums alone.
    Solo,
    Verse,
    /// The riff, and two bars in which all stops and gathers.
    Riff,
    Chorus,
    /// Riff and drums take turns.
    Duel,
    Second,
    Double,
    /// The machine plays by itself.
    Machine,
    Last,
    End,
}

pub const PARTS: [(usize, Part); 10] = [
    (0, Part::Solo), (8, Part::Verse), (24, Part::Riff), (32, Part::Chorus), (48, Part::Duel), (56, Part::Second), (72, Part::Double), (88, Part::Machine), (104, Part::Last), (120, Part::End),
];

/// The part a bar belongs to, and how many bars of it are over.
pub fn part_of(bar: usize) -> (Part, usize) {
    let (from, part) = PARTS.iter().rev().find(|p| p.0 <= bar).copied().unwrap_or(PARTS[0]);
    (part, bar - from)
}

// Who has which voice.
const LEAD: usize = 0;
const EDGE: usize = 1;
const SECOND: usize = 2;
const BASS: usize = 3;
const SUB: usize = 4;
const CHORDS: usize = 5;
const RUN: usize = 7;
const VOICES: usize = 8;

const RAW: Patch = Patch {
    wave: Wave::Pulse(0.25, 0.0, 0.0), level: 0.56, attack: 0.0005, decay: 0.10, sustain: 0.72, release: 0.02, cutoff: 15_000.0, thin: 1100.0, bend: 12.0, slide: 0.005, vibrato: 0.28, wait: 0.10, echo: 0.10, room: 0.02, ..Patch::PLAIN
};
const THIN_RAW: Patch = Patch { wave: Wave::Pulse(0.125, 0.0, 0.0), level: 0.15, bend: 0.0, ..RAW };
const BELOW: Patch = Patch { level: 0.13, side: 0.45, bend: 0.0, ..RAW };
/// A chord note by note, as home computers played it.
const RUNS: Patch = Patch { wave: Wave::Pulse(0.25, 0.0, 0.0), level: 0.10, side: -0.45, decay: 0.05, sustain: 0.3, bend: 0.0, vibrato: 0.0, echo: 0.2, ..RAW };
const PICKED: Patch = Patch {
    wave: Wave::Pulse(0.5, 0.0, 0.0), level: 0.17, attack: 0.0005, decay: 0.09, sustain: 0.6, release: 0.012, cutoff: 1300.0, sweep: 1.4, fall: 0.03, dull: 0.6, drive: 3.6, thin: 45.0, duck: 0.45, ..Patch::PLAIN
};
const DEEP: Patch = Patch { wave: Wave::Triangle, level: 0.27, attack: 0.002, decay: 0.2, sustain: 0.95, release: 0.02, cutoff: 150.0, duck: 0.85, ..Patch::PLAIN };
/// A fifth, overdriven: a guitar out of two pulses.
const GUITAR: Patch = Patch {
    wave: Wave::Pulse(0.44, 0.0, 0.0), level: 0.115, attack: 0.001, decay: 0.12, sustain: 0.75, release: 0.02, cutoff: 1500.0, sweep: 0.7, fall: 0.03, dull: 0.8, beside: 7.02, drive: 4.5, thin: 170.0, duck: 0.35, ..Patch::PLAIN
};
const GUITARS: [Patch; 2] = [Patch { side: -0.7, ..GUITAR }, Patch { side: 0.7, wave: Wave::Pulse(0.36, 0.0, 0.0), ..GUITAR }];

/// The drums of a punk: a kick with a click, a snare with a lot of skin.
const PUNK: Kit = Kit { kick: [58.0, 0.12, 1.4, 2.6], snare: [178.0, 0.045, 0.095, 3.0], hat: [4800.0, 0.018, 0.06], loud: [0.70, 0.36, 0.13, 0.12, 0.36, 0.14, 0.20, 0.42, 0.40], duck: [0.8, 0.06] };
/// How far all of it is driven into the limiter, and how loud it is after that.
const DRIVEN: f32 = 0.50;
const LOUD: f32 = 0.822;

/// One bar of drums: a line for each, a sign for each sixteenth. X is an accent, x and o are softer, - is a ghost; F has a grace note before it,
/// r is two strokes.
type Beats = &'static [(Drum, &'static str)];

use Drum::{Boom, Crash, Floor, Hat, High, Kick, Open, Rise, Snare, Tom};

const SOLO: [Beats; 8] = [
    &[(Crash, "X..............."), (Kick, "X...X...X...X..."), (Floor, "X.xxX.xxX.xxX.xx"), (Tom, "....x.......x...")],
    &[(Kick, "X...X...X...X..."), (Floor, "X.xxX.xxX.xx...."), (Tom, "....x..........."), (Snare, "............F.XX")],
    &[(Crash, "X..............."), (Kick, "X...X...X...X..."), (Snare, "..X...X...X...X."), (Hat, "X.x.X.x.X.x.X.x.")],
    &[(Kick, "X...X...X.X.X.X."), (Snare, "..X...X...XxXxXX"), (Hat, "X.x.X.x.........")],
    &[(Crash, "X..X..X........."), (Kick, "X..X..X........."), (Snare, "F..F..F........."), (High, "..........xx...."), (Tom, "............xx.."), (Floor, "..............XX")],
    &[(Crash, "X..X..X........."), (Kick, "X..X..X...X.X.X."), (Snare, "F..F..F........."), (Floor, "..........XxXxXX")],
    &[(Rise, "x..............."), (Kick, "X.X.X.X.X.X.X.X."), (Snare, "-o-o-x-xoxoxxxxx"), (Floor, "X...X...X...X...")],
    &[(Kick, "X.X.X.X.X......."), (Snare, "rrrrrrrrF......."), (Crash, "........X......."), (Boom, "........X......."), (Floor, "X...X...X......."), (Hat, "..........X.X.X.")],
];


const FAST: Beats = &[(Kick, "X...X...X...X..."), (Snare, "..X...X...X...X."), (Hat, "XxxxXxxxXxxxXxxx")];
const BROAD: Beats = &[(Kick, "X.X..X..X.X..X.."), (Snare, "....F.......F..."), (Crash, "X.......o......."), (Hat, "..X.X.X.X.X.X.X.")];
/// The same, and the hats don't close any more.
const WIDE: Beats = &[(Kick, "X...X...X...X..."), (Snare, "..X...X...X...X."), (Hat, "X..xX..xX..xX..x"), (Open, "..X...X...X...X.")];
/// With the riff.
const PUSHED: Beats = &[(Kick, "X..X..X...X..X.."), (Snare, "....F..x....F..-"), (Hat, "XxxxXxxxXxxxXxxx")];
const SKINS: Beats = &[(Kick, "X...X...X...X..."), (Floor, "X.xxX.xxX.xxX.xx"), (Snare, "....X.......X..-"), (Hat, "X.x.X.x.X.x.X.x.")];
const FILLS: [Beats; 6] = [
    &[(Kick, "X...X...X...X..."), (Snare, "..X...X.F.xXF.XX"), (Hat, "X.x.X.x.........")],
    &[(Kick, "X...X...X.X.X.X."), (Snare, "..X...X.Xx......"), (Hat, "X.x.X.x........."), (Tom, "..........Xx...."), (Floor, "............XxXX")],
    &[(Kick, "X...X...X..X..X."), (Snare, "..X...X.F..F..F."), (Hat, "X.x.X.x........."), (Floor, ".........xx.xx.X")],
    &[(Kick, "X...X...X...X..."), (Snare, "..X...X.rrrrX..."), (Hat, "X.x.X.x........."), (High, ".............x.."), (Tom, "..............x."), (Floor, "...............X")],
    &[(Kick, "X.X.X.X.X.X.X.X."), (Snare, "F.xxF.xxF.xxFxXX"), (Hat, "X.x.X.x.X.x.....")],
    &[(Kick, "X..X..X..X..X.X."), (Snare, "F..F..F........."), (High, ".......xx......."), (Tom, ".........xxx...."), (Floor, "............XXXX")],
];
/// All together on the four beats.
const STROKES: Beats = &[(Kick, "X...X...X...X.X."), (Snare, "F...F...F...F.XX"), (Crash, "X...X...X...X..."), (Floor, "..xx..xx..xx....")];
const STOP: Beats = &[(Boom, "X..............."), (Crash, "X..............."), (Kick, "X..........X.X.."), (Snare, "............X.XX")];
const GATHER: Beats = &[(Kick, "X.X.X.X.X......."), (Snare, "xxxxrrrrF......."), (Crash, "........X......."), (Boom, "........X.......")];
const STRUCK: Beats = &[(Kick, "X..............."), (Snare, "F..............."), (Crash, "X..............."), (Boom, "X...............")];

/// Where the hand that strikes the strings comes down, and for how long: damped, ringing, with the riff.
type Hand = &'static [(usize, f32)];
const DAMPED: Hand = &[(0, 1.6), (4, 0.7), (6, 0.7), (8, 1.6), (12, 0.7), (14, 0.7)];
const RINGING: Hand = &[(0, 3.6), (4, 1.8), (6, 3.6), (10, 1.8), (12, 3.6)];
const WITH_RIFF: Hand = &[(0, 2.6), (3, 2.6), (6, 3.6), (10, 2.6), (13, 2.6)];
const EIGHTHS: Hand = &[(0, 1.5), (2, 0.8), (4, 0.8), (6, 1.5), (8, 0.8), (10, 0.8), (12, 1.5), (14, 0.8)];

#[derive(Clone, Copy, Debug)]
enum What {
    Note { voice: usize, patch: &'static Patch, key: f32, loud: f32, seconds: f32 },
    Beat(Drum, f32),
}

/// How a line of the tune is played.
#[derive(Clone, Copy)]
struct Way {
    /// Half tones higher.
    up: f32,
    /// What is long is struck twice.
    again: bool,
    /// The second voice: so many steps of the scale lower; 0: there is none.
    second: usize,
}

const ALONE: Way = Way { up: 0.0, again: false, second: 0 };
const BOTH: Way = Way { up: 0.0, again: true, second: 2 };

/// So many steps of the scale of E flat minor lower.
fn below(key: f32, steps: usize) -> f32 {
    const SCALE: [i32; 7] = [3, 5, 6, 8, 10, 11, 13];
    let all = (0..10).flat_map(|octave| SCALE.map(|k| k + octave * 12));
    let all: Vec<i32> = all.take_while(|k| *k <= key as i32).collect();
    all[all.len() - 1 - steps] as f32
}

/// How many sixteenths a word lasts, and its key. `eb4:4`; without a number two of them.
fn word(word: &str) -> (Option<f32>, usize) {
    let (name, long) = word.split_once(':').map_or((word, 2), |(n, l)| (n, l.parse().expect("a length")));
    let name = name.as_bytes();
    if name[0] == b'.' {
        return (None, long);
    }
    let key = [9, 11, 0, 2, 4, 5, 7][(name[0] - b'a') as usize] - (name.len() == 3) as i32;
    let octave = (name[name.len() - 1] - b'0') as i32;
    (Some((key + 12 * (octave + 1)) as f32), long)
}

/// What a sign in a line of drums stands for: ticks after its sixteenth, and how loud.
fn strokes(sign: u8) -> &'static [(i32, f32)] {
    match sign {
        b'X' => &[(0, 1.0)],
        b'x' => &[(0, 0.76)],
        b'o' => &[(0, 0.52)],
        b'-' => &[(0, 0.26)],
        b'F' => &[(-2, 0.4), (0, 1.0)],
        b'r' => &[(0, 0.8), (TICKS as i32 / 2, 0.6)],
        _ => &[],
    }
}

struct Writer {
    events: Vec<(u32, What)>,
}

impl Writer {
    fn beats(&mut self, bar: usize, beats: Beats) {
        self.beats_at(bar, beats, |_| 1.0);
    }

    fn beats_at(&mut self, bar: usize, beats: Beats, loud: impl Fn(usize) -> f32) {
        for (drum, line) in beats {
            for (step, sign) in line.bytes().enumerate() {
                for (later, by) in strokes(sign) {
                    self.events.push(((((bar * STEPS + step) * TICKS) as i32 + later).max(0) as u32, What::Beat(*drum, by * loud(step))));
                }
            }
        }
    }

    /// `long` in sixteenths.
    fn note(&mut self, voice: usize, patch: &'static Patch, step: usize, long: f32, key: f32, loud: f32) {
        self.events.push(((step * TICKS) as u32, What::Note { voice, patch, key, loud, seconds: long * BAR / STEPS as f32 }));
    }

    fn lead(&mut self, bar: usize, text: &str, way: Way) {
        let mut step = 0;
        for w in text.split_whitespace() {
            let (key, long) = word(w);
            let begun = step;
            step += long;
            let Some(key) = key else { continue };
            let twice = way.again && long == 4;
            for (step, long) in [(begun, if twice { 2 } else { long }), (begun + 2, 2)].into_iter().take(1 + twice as usize) {
                let at = bar * STEPS + step;
                // On the beat it is struck harder.
                let loud = if step % 4 == 0 { 1.0 } else { 0.88 };
                let held = long as f32 * if long > 2 { 0.86 } else { 0.80 };
                self.note(LEAD, &RAW, at, held, key + 12.0 + way.up, loud);
                self.note(EDGE, &THIN_RAW, at, held, key + 24.0 + way.up, loud);
                if way.second > 0 {
                    self.note(SECOND, &BELOW, at, held, below(key + 12.0, way.second) + way.up, loud);
                }
            }
        }
    }

    /// A gallop: long, short, short. `n`: every second bar it turns up at its end.
    fn bass(&mut self, bar: usize, chord: &Chord, up: f32, n: usize) {
        let root = chord[3];
        // As deep as a loudspeaker goes: between 41 and 73 Hz.
        let deep = if root > 38.0 { root - 12.0 } else { root };
        for (i, (step, long)) in [(0, 1.7), (2, 0.8), (3, 0.8)].into_iter().cycle().take(12).enumerate() {
            let turn = match (i, n % 4) {
                (11, 3) => 7.0,
                (10, 1) => 12.0,
                _ => 0.0,
            };
            let at = bar * STEPS + i / 3 * 4 + step;
            self.note(BASS, &PICKED, at, long, root + turn + up, if step == 0 { 1.0 } else { 0.9 });
            self.note(SUB, &DEEP, at, long, deep + up, 1.0);
        }
    }

    /// One long note, or the same one in sixteenths for a while.
    fn hold(&mut self, bar: usize, chord: &Chord, up: f32, steps: usize) {
        (0..steps).for_each(|step| self.note(BASS, &PICKED, bar * STEPS + step, 0.85, chord[3] + up, 1.0));
    }

    fn chords(&mut self, bar: usize, chord: &Chord, up: f32, hand: Hand) {
        for (step, long) in hand {
            for (i, patch) in GUITARS.iter().enumerate() {
                self.note(CHORDS + i, patch, bar * STEPS + step, *long, chord[3] + 12.0 + up, 1.0);
            }
        }
    }

    /// Sixteenths up and down through the chord.
    fn runs(&mut self, bar: usize, chord: &Chord, up: f32, loud: f32) {
        const WAY: [usize; STEPS] = [0, 1, 2, 3, 4, 3, 2, 1, 0, 2, 1, 3, 2, 4, 3, 5];
        for (step, i) in WAY.into_iter().enumerate() {
            let key = chord[i % 3] + 12.0 * (2 + i / 3) as f32 + up;
            self.note(RUN, &RUNS, bar * STEPS + step, 0.9, key, loud * if step % 4 == 0 { 1.0 } else { 0.8 });
        }
    }

    /// The last stroke of a part.
    fn stroke(&mut self, step: usize, up: f32, long: f32) {
        self.note(BASS, &PICKED, step, long, EBM[3] + up, 1.0);
        self.note(SUB, &DEEP, step, long, EBM[3] - 12.0 + up, 1.0);
        self.note(LEAD, &RAW, step, long, 75.0 + up, 1.0);
        self.note(EDGE, &THIN_RAW, step, long, 87.0 + up, 1.0);
        for (i, patch) in GUITARS.iter().enumerate() {
            self.note(CHORDS + i, patch, step, long, EBM[3] + 12.0 + up, 1.0);
        }
    }

    /// All stops: the lead alone, and a stroke to answer it. Then two beats of rolls, a hole, and the pick-up leads on.
    fn gather(&mut self, bar: usize, n: usize, up: f32) {
        if n == 0 {
            self.beats(bar, STOP);
            self.lead(bar, "eb4 f4 gb4 ab4 bb4:4 .:4", ALONE);
        } else {
            self.beats_at(bar, GATHER, |step| if step < 8 { 0.75 + 0.03 * step as f32 } else { 1.0 });
            self.hold(bar, &BB, up, 8);
            self.lead(bar, ".:12 ab4 bb4", Way { up, ..BOTH });
        }
    }

    fn write(&mut self, bar: usize) {
        let (part, n) = part_of(bar);
        let crash = |w: &mut Self| w.beats(bar, &[(Crash, "X...............")]);
        // Two strokes in eight bars are fills, each part has its own.
        let groove = |w: &mut Self, beats: Beats, fills: [usize; 2]| {
            w.beats(bar, match n % 8 { 3 => FILLS[fills[0]], 7 => FILLS[fills[1]], _ => beats });
            if n.is_multiple_of(8) {
                crash(w);
            }
        };
        match part {
            Part::Solo => self.beats(bar, SOLO[n]),
            Part::Verse => {
                let chord = &ON_VERSE[n % 8];
                self.lead(bar, VERSE[n % 8], ALONE);
                self.bass(bar, chord, 0.0, n);
                self.chords(bar, chord, 0.0, DAMPED);
                groove(self, FAST, if n < 8 { [0, 1] } else { [2, 3] });
            }
            Part::Riff if n >= 6 => self.gather(bar, n - 6, 0.0),
            Part::Riff => {
                let chord = &ON_RIFF[n % 4];
                self.lead(bar, RIFF[n % 4], if n >= 4 { Way { again: false, ..BOTH } } else { ALONE });
                self.bass(bar, chord, 0.0, n);
                self.chords(bar, chord, 0.0, WITH_RIFF);
                groove(self, PUSHED, [5, 1]);
            }
            Part::Chorus | Part::Double | Part::Last => {
                let up = if part == Part::Last { 2.0 } else { 0.0 };
                let chord = if n >= 12 { &ON_CHORUS_END[n % 4] } else { &ON_CHORUS[n % 4] };
                if part == Part::Double && n == 15 {
                    // Its last note stands, and the drums are alone with it.
                    self.lead(bar, CHORUS[n], BOTH);
                    self.beats(bar, SOLO[7]);
                    self.stroke(bar * STEPS + 8, 0.0, 6.0);
                    return;
                }
                // An octave below for four bars, so that what comes after it is new.
                let is_low = part == Part::Double && n % 8 < 4;
                self.lead(bar, CHORUS[n], Way { up, second: if is_low { 7 } else { 2 }, ..BOTH });
                self.bass(bar, chord, up, n);
                self.chords(bar, chord, up, RINGING);
                if part != Part::Chorus {
                    self.runs(bar, chord, up, if part == Part::Last { 1.0 } else { 0.8 });
                }
                // Broad in its second half, the second time in its first one, and at the end fast all the way.
                let is_broad = match part { Part::Chorus => n >= 8, Part::Double => n < 8, _ => false };
                groove(self, if is_broad { BROAD } else if part == Part::Last && n >= 8 { WIDE } else { FAST }, match part { Part::Chorus => [0, 1], Part::Double => [2, 4], _ => [[5, 3], [4, 1]][n / 8] });
                if part == Part::Last && n % 4 == 0 {
                    crash(self);
                }
            }
            Part::Duel => match n {
                0..=3 | 5 => {
                    let chord = &ON_RIFF[n % 4];
                    self.lead(bar, RIFF[n % 4], Way { again: false, second: 7, ..BOTH });
                    self.bass(bar, chord, 0.0, n);
                    self.chords(bar, chord, 0.0, WITH_RIFF);
                    self.runs(bar, chord, 0.0, 0.8);
                    self.beats(bar, PUSHED);
                    if n % 4 == 0 || n == 5 {
                        crash(self);
                    }
                }
                4 | 6 => {
                    self.beats(bar, SOLO[if n == 4 { 4 } else { 3 }]);
                    self.chords(bar, if n == 4 { &EBM } else { &CB }, 0.0, if n == 4 { &[(0, 2.0), (3, 2.0), (6, 2.0)] } else { EIGHTHS });
                    self.hold(bar, if n == 4 { &EBM } else { &CB }, 0.0, if n == 4 { 8 } else { 16 });
                }
                _ => {
                    self.beats(bar, SOLO[7]);
                    self.hold(bar, &BB, 0.0, 9);
                }
            },
            Part::Second => {
                let chord = &ON_VERSE[n % 8];
                self.lead(bar, VERSE[n % 8], Way { up: if n < 4 { -12.0 } else { 0.0 }, second: if n < 8 { 7 } else { 2 }, again: n >= 8 });
                if n == 15 {
                    self.beats(bar, STROKES);
                    self.chords(bar, chord, 0.0, &[(0, 2.6), (4, 2.6), (8, 2.6), (12, 2.6)]);
                    self.bass(bar, chord, 0.0, n);
                    return;
                }
                self.bass(bar, chord, 0.0, n);
                self.chords(bar, chord, 0.0, if n < 8 { DAMPED } else { EIGHTHS });
                if n >= 8 {
                    self.runs(bar, chord, 0.0, 0.7);
                }
                groove(self, if n < 4 { SKINS } else { FAST }, if n < 8 { [5, 2] } else { [3, 4] });
            }
            Part::Machine => {
                let chord = &ON_MACHINE[n / 2 % 4];
                match n {
                    14 | 15 => return self.gather(bar, n - 14, 2.0),
                    12 | 13 => {
                        // It climbs, and the snare goes with it.
                        self.lead(bar, CLIMB[n - 12], Way { again: false, ..BOTH });
                        self.beats(bar, if n == 12 { &[(Rise, "x..............."), (Kick, "X...X...X...X..."), (Snare, "x.x.x.x.x.x.x.x."), (Hat, "XxxxXxxxXxxxXxxx"), (Floor, "X.xxX.xxX.xxX.xx")] } else { &[(Kick, "X.X.X.X.X.X.X.X."), (Snare, "xxxxxxxxXXXXXXXX"), (Floor, "X...X...X...X...")] });
                    }
                    _ => {
                        if n >= 2 {
                            self.lead(bar, MACHINE[n % 4], Way { again: false, up: if n < 6 { -12.0 } else { 0.0 }, second: if n < 8 { 7 } else { 2 } });
                        }
                        self.beats(bar, if n < 4 { SOLO[n % 2] } else if n % 4 == 3 { FILLS[if n == 7 { 5 } else { 2 }] } else if n < 8 { SKINS } else { FAST });
                        if n % 4 == 0 {
                            crash(self);
                        }
                    }
                }
                self.runs(bar, chord, 0.0, 1.3);
                self.bass(bar, chord, 0.0, n);
                if n >= 2 {
                    self.chords(bar, chord, 0.0, EIGHTHS);
                }
            }
            Part::End => self.end(bar, n),
        }
    }

    /// The riff once more, a stroke when the tube goes off, and the drums go on below the names.
    fn end(&mut self, bar: usize, n: usize) {
        let up = 2.0;
        let chord = &ON_RIFF[n % 4];
        match n {
            0 => {
                self.lead(bar, RIFF[0], Way { up, again: false, second: 2 });
                self.bass(bar, chord, up, n);
                self.chords(bar, chord, up, WITH_RIFF);
                self.runs(bar, chord, up, 1.0);
                self.beats(bar, PUSHED);
                self.beats(bar, &[(Crash, "X...............")]);
            }
            1 => {
                self.lead(bar, "f5:3 eb5:3 db5:2", Way { up, again: false, second: 2 });
                self.hold(bar, chord, up, 8);
                self.chords(bar, chord, up, &[(0, 2.6), (3, 2.6), (6, 1.8)]);
                self.beats(bar, SOLO[7]);
                self.stroke(bar * STEPS + 8, up, 5.0);
            }
            2..=4 => {
                self.lead(bar, if n == 4 { "f5:3 eb5:3 db5:4 f5:3 db5:3" } else { RIFF[n - 2] }, Way { up: up - 12.0, again: false, second: 7 });
                self.bass(bar, chord, up, n);
                self.chords(bar, chord, up, DAMPED);
                self.beats(bar, if n == 4 { FILLS[4] } else { SKINS });
            }
            _ => {
                self.beats(bar, STRUCK);
                self.stroke(bar * STEPS, up, 3.0);
            }
        }
    }
}

/// Bars since one of these drums was struck hard in the solo that all begins with; much, if it wasn't yet.
pub fn struck(bars: f32, drums: &[Drum]) -> f32 {
    let steps = floor(bars * STEPS as f32 + 1e-3) as i32;
    let is_hit = |step: i32| SOLO.get(step as usize / STEPS).is_some_and(|b| b.iter().any(|(d, line)| drums.contains(d) && b"XF".contains(&line.as_bytes()[step as usize % STEPS])));
    // The one that comes with bar 8 is the first of the tune.
    let hit = |step: i32| step == 8 * STEPS as i32 || is_hit(step);
    (0..=steps).rev().take(2 * STEPS).find(|s| hit(*s)).map_or(9.0, |s| bars - s as f32 / STEPS as f32)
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
        let mut writer = Writer { events: Vec::new() };
        (0..BARS).for_each(|bar| writer.write(bar));
        writer.events.sort_by_key(|e| e.0);
        // Three sixteenths later it comes back from the other side.
        let mut synth = Synth::new(rate, VOICES, BAR * 3.0 / 16.0).with(PUNK);
        synth.level = DRIVEN;
        Self { synth, events: writer.events, next: 0, at: 0, rate }
    }

    fn sample_of(&self, tick: u32) -> u64 {
        (tick as f64 / (STEPS * TICKS) as f64 * BAR as f64 * self.rate as f64) as u64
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
                What::Note { voice, patch, key, loud, seconds } => self.synth.play(voice, patch, &[key], loud, seconds),
                What::Beat(drum, loud) => self.synth.beat(drum, loud),
            }
            self.next += 1;
        }
        self.at += 1;
        self.synth.sample().map(|s| (s * LOUD * 32_000.0) as i16)
    }
}

/// How strong the beat is at a time, 1 right on it: for whatever moves with it.
pub fn beat(seconds: f32, quick: f32) -> f32 {
    let beats = seconds * TEMPO / 60.0;
    exp(-(beats - floor(beats)) * quick)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bars_are_full() {
        for line in VERSE.iter().chain(&CHORUS).chain(&RIFF).chain(&MACHINE).chain(&CLIMB) {
            let words: Vec<_> = line.split_whitespace().map(word).collect();
            assert_eq!(words.iter().map(|w| w.1).sum::<usize>(), STEPS, "{line}");
            assert!(words.iter().all(|w| w.0.is_some_and(|k| (60.0..=79.0).contains(&k))), "{line}");
        }
        for (drum, line) in SOLO.iter().chain(&FILLS).chain(&[FAST, WIDE, BROAD, PUSHED, SKINS, STROKES, STOP, GATHER, STRUCK]).copied().flatten() {
            assert!(line.len() == STEPS && line.bytes().all(|b| b == b'.' || !strokes(b).is_empty()), "{drum:?} {line}");
        }
        assert_eq!((word("eb4").0, word("a4").0, word("cb5").0, word("bb3:4")), (Some(63.0), Some(69.0), Some(71.0), (Some(58.0), 4)));
        assert_eq!((part_of(0), part_of(39), part_of(123)), ((Part::Solo, 0), (Part::Chorus, 7), (Part::End, 3)));
    }

    #[test]
    fn the_second_voice_stays_in_the_scale() {
        // A third below, and an octave below.
        assert_eq!((below(75.0, 2), below(82.0, 2), below(75.0, 7)), (71.0, 78.0, 63.0));
    }

    #[test]
    fn it_begins_with_the_drums_and_knows_when_they_strike() {
        let mut band = Band::new(12_000);
        let mut loud = |bars: f32| (0..(bars * BAR * 12_000.0) as usize).map(|_| band.sample()[0].unsigned_abs()).max().unwrap();
        assert!(loud(0.1) > 6000);
        assert!(!band.events.iter().any(|e| e.0 < (8 * STEPS * TICKS) as u32 && matches!(e.1, What::Note { .. })));
        assert!(struck(0.01, &[Crash]) < 0.02 && (struck(1.0, &[Crash]) - 1.0).abs() < 1e-4 && (struck(1.8, &[Snare]) - 0.05).abs() < 1e-4 && struck(0.5, &[Snare]) > 8.0);
        assert!(struck(8.0, &[Crash]) < 1e-4);
    }

    #[test]
    fn it_never_stands_still_and_ends_quietly() {
        let mut band = Band::new(24_000);
        assert!(band.events.windows(2).all(|e| e[0].0 <= e[1].0) && band.events.len() > 4000);
        // No bar before the last one is much softer than the others: that is what makes it this piece.
        for bar in 0..BARS - 1 {
            let sum: f64 = (0..(BAR * 24_000.0) as usize).map(|_| (band.sample()[0] as f64 / 32_768.0).powi(2)).sum();
            let loud = 10.0 * (sum / (BAR as f64 * 24_000.0)).log10();
            assert!(loud > -19.0, "bar {bar}: {loud:.1} dB");
        }
        band.seek(BAR * 40.0);
        let from = band.next;
        let loud = (0..24_000).map(|_| band.sample()[0].unsigned_abs()).max().unwrap();
        assert!(band.next > from + 20 && (8_000..32_001).contains(&loud), "{loud}");
        band.seek(BAR * BARS as f32 - 0.2);
        assert!((0..2400).all(|_| band.sample()[0].unsigned_abs() < 600));
    }
}
