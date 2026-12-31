//! Three ways to play the tune, 75 seconds each, to choose from: a drum solo, the theme, a break, the chorus. The melody is ZUN's (see score.rs),
//! drums, bass and sounds are ours.

use alloc::vec::Vec;

use luneo_beam_shadow::synth::{Drum, Kit, Patch, Synth, Wave};

use crate::score::{BAR, CB, CHORUS, Chord, DB, EBM, ON_CHORUS, ON_CHORUS_END, ON_VERSE, VERSE, word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// A club: four on the floor, a bass that rolls between the kicks, a wall of saws in front.
    Club,
    /// Broken beats with ghost notes, a growling bass in long notes, a hollow square.
    Breaks,
    /// Punk on a sound chip: twice as fast on the snare, raw pulses, everything overdriven.
    Punk,
}

/// Who plays: for listening to one of them alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Drums = 1,
    Bass = 2,
    Lead = 4,
    Second = 8,
    Chords = 16,
}

/// Bars: the solo, the theme, the break, the chorus, and a last stroke.
pub const SOLO: usize = 8;
const THEME: usize = 16;
const STOP: usize = 4;
const LAST: usize = SOLO + THEME + STOP + 16;
pub const BARS: usize = LAST + 1;

/// In a sixteenth.
const TICKS: usize = 12;

const LEAD: usize = 0;
const EDGE: usize = 1;
const SECOND: usize = 2;
const BASS: usize = 3;
const SUB: usize = 4;
const CHORDS: usize = 5;
const VOICES: usize = 8;

enum What {
    Note { voice: usize, patch: Patch, key: f32, loud: f32, seconds: f32 },
    Beat(Drum, f32, f32),
}

struct Writer {
    events: Vec<(usize, Group, What)>,
}

/// One bar of drums: a line for each, a sign for each sixteenth. X is an accent, x and o are softer, - is a ghost; F has a grace note before it,
/// r is two strokes, t three.
type Beats = &'static [(Drum, &'static str)];

use Drum::{Boom, Clap, Crash, Floor, Hat, High, Kick, Open, Rise, Snare, Tom};

const CLUB_SOLO: [Beats; 8] = [
    &[(Crash, "X..............."), (Boom, "X..............."), (Kick, "X..x..x...x..x.."), (Snare, "....F.......X..-"), (Floor, "..............xX")],
    &[(Kick, "X..x..x...x....."), (Snare, "....F..-.-..X..."), (High, "........xx......"), (Tom, "..........x..xx."), (Floor, "...............X")],
    &[(Kick, "X..x..x...x..x.."), (Snare, "....F.......X..-"), (Hat, "X-x-X-x-X-x-X-x-"), (Open, "..x...x...x....."), (Floor, "..............xX")],
    &[(Kick, "X...X...X...X.X."), (High, "xoX............."), (Tom, "....xoX........."), (Floor, "........xoX.xxXX"), (Snare, "...F...F...F....")],
    &[(Crash, "X..............."), (Kick, "X...X...X...X..."), (Clap, "....X.......X..."), (Snare, "....X..-....X..-"), (Hat, "x-.xx-.xx-.xx-.x"), (Open, "..X...X...X...X.")],
    &[(Kick, "X...X...X...X.x."), (Clap, "....X.......X..."), (Snare, "....X..x.xo.X.xx"), (Hat, "x-.xx-.xx-.xx-.x"), (Open, "..X...X...X...X."), (Tom, "..........x....."), (Floor, "...........x....")],
    &[(Rise, "x..............."), (Kick, "X.x.X.x.X.x.X.x."), (Snare, "-.-.o.o.o-o-xoxo"), (Hat, "X.X.X.X.X.X.X.X.")],
    &[(Kick, "X.X.X.X.X......."), (Snare, "xxxxrrrrF......."), (Clap, "........X......."), (Crash, "........X......."), (Boom, "........X......."), (Floor, "........X......X"), (Tom, "..............X.")],
];
const BREAK_SOLO: [Beats; 8] = [
    &[(Crash, "X..............."), (Kick, "X..x.....x.x...."), (Snare, "....F.-...-.X.-o"), (Hat, "X.x.X.x.X.x.X.x.")],
    &[(Kick, "X.x..x...x...x.."), (Snare, "....X..-.-..X-.-"), (Hat, "X.x.X.x.X.x.X.x."), (Floor, "..............ox")],
    &[(Kick, "X..x.....x.x...."), (Snare, "....F.-.x.-.X.-o"), (Hat, "X-xxX-xxX-xxX-xx"), (Open, "......x.......x.")],
    &[(Kick, "X..X..X..X..X..."), (Snare, "F--X--X--F--X-X-"), (High, ".xo............."), (Tom, "....xo.xo......."), (Floor, "..........xo.x.X")],
    &[(Crash, "X..............."), (Kick, "X..x..X..x.x..x."), (Snare, "-.-.F-.-x-.-X-.x"), (Hat, "X-xxX-xxX-xxX-xx"), (Open, "......X.......X.")],
    &[(Kick, "X.x.....x..x.x.."), (Snare, "...-X..x-.-xX-rr"), (Hat, "X-xxX-xxX-xxX..."), (Open, "..x.......x.....")],
    &[(Rise, "x..............."), (Kick, "X..X..X..X..X.X."), (Snare, "F-ox-oF-ox-oX-xx"), (High, "........xx......"), (Tom, "..........xx...."), (Floor, "............xxXX")],
    &[(Kick, "X...X.X.X......."), (Snare, "rrrrXrXrF.....rr"), (Crash, "........X......."), (Boom, "........X......."), (Floor, "........X.......")],
];
const PUNK_SOLO: [Beats; 8] = [
    &[(Crash, "X..............."), (Kick, "X...X...X...X..."), (Floor, "X.xxX.xxX.xxX.xx"), (Tom, "....x.......x...")],
    &[(Kick, "X...X...X...X..."), (Floor, "X.xxX.xxX.xx...."), (Tom, "....x..........."), (Snare, "............F.XX")],
    &[(Crash, "X..............."), (Kick, "X...X...X...X..."), (Snare, "..X...X...X...X."), (Hat, "X.x.X.x.X.x.X.x.")],
    &[(Kick, "X...X...X.X.X.X."), (Snare, "..X...X...XxXxXX"), (Hat, "X.x.X.x.........")],
    &[(Crash, "X..X..X........."), (Kick, "X..X..X........."), (Snare, "F..F..F........."), (High, "..........xx...."), (Tom, "............xx.."), (Floor, "..............XX")],
    &[(Crash, "X..X..X........."), (Kick, "X..X..X...X.X.X."), (Snare, "F..F..F........."), (Floor, "..........XxXxXX")],
    &[(Rise, "x..............."), (Kick, "X.X.X.X.X.X.X.X."), (Snare, "-o-o-x-xoxoxxxxx"), (Floor, "X...X...X...X...")],
    &[(Kick, "X.X.X.X.X......."), (Snare, "rrrrrrrrF......."), (Crash, "........X......."), (Boom, "........X......."), (Floor, "X...X...X......."), (Hat, "..........X.X.X.")],
];

const CLUB: Beats = &[(Kick, "X...X...X...X..."), (Clap, "....X.......X..."), (Snare, "....X.......X..."), (Hat, "x-.xx-.xx-.xx-.x"), (Open, "..X...X...X...X.")];
const CLUB_MORE: Beats = &[(Kick, "X...X...X...X..."), (Clap, "....X.......X..."), (Snare, "....X..-.-..X..o"), (Hat, "xo.xxo.xxo.xxo.x"), (Open, "..X...X...X...X.")];
const CLUB_FILL: Beats = &[(Kick, "X...X...X..X...."), (Clap, "....X..........."), (Snare, "....X..x.x..FxXX"), (Hat, "x-.xx-.x........"), (Open, "..X...X........."), (Tom, "..........x....."), (Floor, "...........x....")];
const CLUB_FILL_2: Beats = &[(Kick, "X...X...X...X..."), (Clap, "....X..........."), (Snare, "....X...F......."), (Hat, "x-.xx-.x........"), (Open, "..X...X........."), (High, ".........xx....."), (Tom, "...........xx..."), (Floor, ".............xXX")];

const BREAKS: Beats = &[(Kick, "X..x.....x.x...."), (Snare, "....F.-...-.X.-."), (Hat, "X-xxX-xxX-xxX-xx"), (Open, "......x.........")];
const BREAKS_2: Beats = &[(Kick, "X.x..x...x...x.."), (Snare, "....X..-.-..X-.o"), (Hat, "X-xxX-xxX-xxX-xx"), (Open, "..............x.")];
const BREAKS_FILL: Beats = &[(Kick, "X..x..X..X..X..."), (Snare, "....F-.X-.X-Xrxr"), (Hat, "X-xxX-xx........"), (Open, "......x.........")];
const BREAKS_FILL_2: Beats = &[(Kick, "X.x..x..X..X..X."), (Snare, "....X..-F-.F-.Xr"), (Hat, "X-xxX-xx........"), (Tom, "..........x..x.."), (Floor, ".............x.X")];

const PUNK: Beats = &[(Kick, "X...X...X...X..."), (Snare, "..X...X...X...X."), (Hat, "X.x.X.x.X.x.X.x.")];
const PUNK_HALF: Beats = &[(Kick, "X.X..X..X.X..X.."), (Snare, "....F.......F..."), (Crash, "X.......o......."), (Hat, "..X.X.X.X.X.X.X.")];
const PUNK_FILL: Beats = &[(Kick, "X...X...X...X..."), (Snare, "..X...X.F.xXF.XX"), (Hat, "X.x.X.x.........")];
const PUNK_FILL_2: Beats = &[(Kick, "X...X...X.X.X.X."), (Snare, "..X...X.Xx......"), (Hat, "X.x.X.x........."), (Tom, "..........Xx...."), (Floor, "............XxXX")];

const SAWS: Patch = Patch {
    wave: Wave::Saw, level: 0.42, attack: 0.001, decay: 0.16, sustain: 0.66, release: 0.045, cutoff: 9000.0, sweep: 1.2, fall: 0.05, dull: 0.7, beside: 0.13, both: true, drive: 1.3, thin: 420.0, vibrato: 0.18, wait: 0.14, echo: 0.17,
    room: 0.05, duck: 0.10, ..Patch::PLAIN
};
/// The attack of the lead: a short pulse that comes from an octave above, as on a sound chip.
const HARD_EDGE: Patch = Patch {
    wave: Wave::Pulse(0.5, 0.0, 0.0), level: 0.22, attack: 0.0005, decay: 0.09, sustain: 0.35, release: 0.03, cutoff: 11_000.0, bend: 12.0, slide: 0.004, thin: 500.0, ..Patch::PLAIN
};
const SQUARE: Patch = Patch { wave: Wave::Pulse(0.5, 0.06, 0.5), level: 0.35, beside: 0.09, drive: 1.8, cutoff: 7600.0, sweep: 1.6, fall: 0.06, echo: 0.24, ..SAWS };
const RAW: Patch = Patch {
    wave: Wave::Pulse(0.25, 0.0, 0.0), level: 0.36, attack: 0.0005, decay: 0.10, sustain: 0.72, release: 0.02, cutoff: 15_000.0, thin: 380.0, bend: 12.0, slide: 0.005, vibrato: 0.28, wait: 0.10, echo: 0.10, room: 0.02, ..Patch::PLAIN
};
const THIN_RAW: Patch = Patch { wave: Wave::Pulse(0.125, 0.0, 0.0), level: 0.15, bend: 0.0, ..RAW };

const ROLL: Patch = Patch {
    wave: Wave::Saw, level: 0.31, attack: 0.001, decay: 0.07, sustain: 0.55, release: 0.015, cutoff: 520.0, sweep: 2.6, fall: 0.035, dull: 0.34, beside: 0.06, drive: 2.6, thin: 45.0, duck: 0.75, ..Patch::PLAIN
};
const GROWL: Patch = Patch {
    wave: Wave::Saw, level: 0.24, attack: 0.002, decay: 0.3, sustain: 0.85, release: 0.02, cutoff: 400.0, sweep: 2.0, fall: 0.11, dull: 0.42, beside: 0.33, both: true, drive: 3.0, thin: 90.0, duck: 0.70, ..Patch::PLAIN
};
const PICKED: Patch = Patch {
    wave: Wave::Pulse(0.5, 0.0, 0.0), level: 0.27, attack: 0.0005, decay: 0.09, sustain: 0.6, release: 0.012, cutoff: 1300.0, sweep: 1.4, fall: 0.03, dull: 0.6, drive: 3.6, thin: 45.0, duck: 0.45, ..Patch::PLAIN
};
const DEEP: Patch = Patch { wave: Wave::Triangle, level: 0.26, attack: 0.002, decay: 0.2, sustain: 0.95, release: 0.02, cutoff: 260.0, duck: 0.85, ..Patch::PLAIN };

const STAB: Patch = Patch {
    wave: Wave::Saw, level: 0.105, attack: 0.001, decay: 0.07, sustain: 0.15, release: 0.03, cutoff: 1700.0, sweep: 1.6, fall: 0.04, dull: 0.5, beside: 0.10, thin: 260.0, echo: 0.10, room: 0.10, duck: 0.6, ..Patch::PLAIN
};
/// A fifth, overdriven: a guitar out of two pulses.
const GUITAR: Patch = Patch {
    wave: Wave::Pulse(0.44, 0.0, 0.0), level: 0.115, attack: 0.001, decay: 0.12, sustain: 0.75, release: 0.02, cutoff: 1500.0, sweep: 0.7, fall: 0.03, dull: 0.8, beside: 7.02, drive: 4.5, thin: 170.0, duck: 0.35, ..Patch::PLAIN
};

/// So many steps of the scale of E flat minor lower.
fn below(key: f32, steps: usize) -> f32 {
    const SCALE: [i32; 7] = [3, 5, 6, 8, 10, 11, 13];
    let all = (0..10).flat_map(|octave| SCALE.map(|k| k + octave * 12));
    let all: Vec<i32> = all.take_while(|k| *k <= key as i32).collect();
    all[all.len() - 1 - steps] as f32
}

impl Writer {
    fn beats(&mut self, bar: usize, beats: Beats, loud: impl Fn(usize) -> f32) {
        for (drum, line) in beats {
            for (step, sign) in line.bytes().enumerate() {
                let at = (bar * 16 + step) * TICKS;
                let by = loud(step);
                let mut hit = |at: usize, loud: f32| self.events.push((at, Group::Drums, What::Beat(*drum, loud * by, 1.0)));
                match sign {
                    b'X' => hit(at, 1.0),
                    b'x' => hit(at, 0.76),
                    b'o' => hit(at, 0.52),
                    b'-' => hit(at, 0.26),
                    b'F' => {
                        hit(at.saturating_sub(2), 0.4);
                        hit(at, 1.0);
                    }
                    b'r' => (0..2).for_each(|i| hit(at + i * TICKS / 2, 0.8 - 0.2 * i as f32)),
                    b't' => (0..3).for_each(|i| hit(at + i * TICKS / 3, 0.8)),
                    _ => {}
                }
            }
        }
    }

    /// `long` in sixteenths.
    fn note(&mut self, group: Group, voice: usize, patch: &Patch, step: usize, long: f32, key: f32, loud: f32) {
        self.events.push((step * TICKS, group, What::Note { voice, patch: *patch, key, loud, seconds: long * BAR / 16.0 }));
    }

    /// Each note of a line of the tune: where it begins, how long it is, its key. `again`: a long one is struck twice.
    fn line(text: &str, again: bool) -> Vec<(usize, usize, f32)> {
        let (mut step, mut all) = (0, Vec::new());
        for w in text.split_whitespace() {
            let (key, long) = word(w);
            if let Some(key) = key {
                if again && long == 4 {
                    all.extend([(step, 2, key), (step + 2, 2, key)]);
                } else {
                    all.push((step, long, key));
                }
            }
            step += long;
        }
        all
    }

    fn lead(&mut self, style: Style, bar: usize, text: &str, is_chorus: bool) {
        for (step, long, key) in Self::line(text, style == Style::Punk && is_chorus) {
            let (at, key) = (bar * 16 + step, key + 12.0);
            // On the beat it is struck harder.
            let loud = if step % 4 == 0 { 1.0 } else { 0.88 };
            let held = long as f32 * if long > 2 { 0.86 } else { 0.80 };
            match style {
                Style::Club => {
                    self.note(Group::Lead, LEAD, &SAWS, at, held, key, loud);
                    self.note(Group::Lead, EDGE, &HARD_EDGE, at, held.min(1.6), key, loud);
                }
                Style::Breaks => {
                    self.note(Group::Lead, LEAD, &SQUARE, at, held, key, loud);
                    self.note(Group::Lead, EDGE, &HARD_EDGE, at, held.min(1.2), key, loud * 0.8);
                }
                Style::Punk => {
                    self.note(Group::Lead, LEAD, &RAW, at, held, key, loud);
                    self.note(Group::Lead, EDGE, &THIN_RAW, at, held, key + 12.0, loud);
                }
            }
            if is_chorus {
                let patch = match style {
                    Style::Club => Patch { level: 0.13, side: 0.4, ..SAWS },
                    Style::Breaks => Patch { level: 0.115, side: -0.4, ..SQUARE },
                    Style::Punk => Patch { level: 0.13, side: 0.45, bend: 0.0, ..RAW },
                };
                self.note(Group::Second, SECOND, &patch, at, held, below(key, 2), loud);
            }
        }
    }

    fn bass(&mut self, style: Style, bar: usize, chord: &Chord, n: usize, is_chorus: bool) {
        let root = chord[3];
        let at = bar * 16;
        match style {
            Style::Club => {
                for beat in 0..4 {
                    // Between the kicks; every second bar it turns up at its end.
                    let top = if n % 2 == 1 && beat == 3 { 7.0 } else { 0.0 };
                    for (step, up, loud) in [(1, 0.0, 0.62), (2, if is_chorus { 12.0 } else { 0.0 }, 1.0), (3, top, 0.8)] {
                        self.note(Group::Bass, BASS, &ROLL, at + beat * 4 + step, 0.85, root + up, loud);
                    }
                    self.note(Group::Bass, SUB, &DEEP, at + beat * 4 + 1, 2.7, root, 1.0);
                }
            }
            Style::Breaks => {
                let steps: &[(usize, f32, f32)] = if n.is_multiple_of(2) { &[(0, 2.7, 0.0), (3, 2.7, 0.0), (6, 3.6, 0.0), (10, 0.9, 12.0), (11, 2.6, 0.0), (14, 1.8, -2.0)] } else { &[(0, 1.7, 0.0), (2, 2.7, 0.0), (5, 2.8, 0.0), (8, 0.9, 12.0), (9, 3.5, 0.0), (13, 2.8, 3.0)] };
                for (step, long, up) in steps {
                    let key = if *up == -2.0 { below(root, 1) } else if *up == 3.0 { root + 7.0 } else { root + up };
                    self.note(Group::Bass, BASS, &GROWL, at + step, *long, key + if key < 36.0 { 12.0 } else { 0.0 }, 1.0);
                    self.note(Group::Bass, SUB, &DEEP, at + step, *long, root, 1.0);
                }
            }
            Style::Punk => {
                for i in 0..8 {
                    let up = match (i, n % 4) {
                        (7, 3) => 7.0,
                        (6, 1) => 12.0,
                        _ => 0.0,
                    };
                    self.note(Group::Bass, BASS, &PICKED, at + i * 2, 1.75, root + up, if i % 2 == 0 { 1.0 } else { 0.86 });
                }
            }
        }
    }

    fn chords(&mut self, style: Style, bar: usize, chord: &Chord, is_chorus: bool) {
        let at = bar * 16;
        match style {
            Style::Punk => {
                // In the verse with the hand on the strings, in the chorus they ring.
                let steps: &[(usize, f32)] = if is_chorus { &[(0, 3.6), (4, 1.8), (6, 3.6), (10, 1.8), (12, 3.6)] } else { &[(0, 1.6), (4, 0.7), (6, 0.7), (8, 1.6), (12, 0.7), (14, 0.7)] };
                for (step, long) in steps {
                    for (i, side) in [-0.7, 0.7].into_iter().enumerate() {
                        let patch = Patch { side, wave: Wave::Pulse(0.44 - 0.08 * i as f32, 0.0, 0.0), ..GUITAR };
                        self.note(Group::Chords, CHORDS + i, &patch, at + step, *long, chord[3] + 12.0, 1.0);
                    }
                }
            }
            _ => {
                let steps: &[usize] = if style == Style::Club { &[3, 6, 11, 14] } else { &[2, 5, 11] };
                for step in steps {
                    for (i, side) in [-0.6, 0.0, 0.6].into_iter().enumerate() {
                        self.note(Group::Chords, CHORDS + i, &Patch { side, ..STAB }, at + step, 1.2, chord[i] + 12.0, 1.0);
                    }
                }
            }
        }
    }

    fn write(&mut self, style: Style) {
        let (solo, groove, fills): (&[Beats; 8], [Beats; 4], [Beats; 2]) = match style {
            Style::Club => (&CLUB_SOLO, [CLUB, CLUB, CLUB_MORE, CLUB_MORE], [CLUB_FILL, CLUB_FILL_2]),
            Style::Breaks => (&BREAK_SOLO, [BREAKS, BREAKS_2, BREAKS, BREAKS_2], [BREAKS_FILL, BREAKS_FILL_2]),
            Style::Punk => (&PUNK_SOLO, [PUNK, PUNK, PUNK_HALF, PUNK_HALF], [PUNK_FILL, PUNK_FILL_2]),
        };
        for (bar, beats) in solo.iter().enumerate() {
            self.beats(bar, beats, |_| 1.0);
        }
        let play = |w: &mut Self, bar: usize, n: usize, more: usize| {
            let beats = match n % 8 {
                3 => fills[0],
                7 => fills[1],
                _ => groove[more + n % 2],
            };
            w.beats(bar, beats, |_| 1.0);
            if n.is_multiple_of(8) {
                w.beats(bar, &[(Crash, "X...............")], |_| 1.0);
            }
        };
        for n in 0..THEME {
            let (bar, chord) = (SOLO + n, &ON_VERSE[n % 8]);
            self.lead(style, bar, VERSE[n % 8], false);
            self.bass(style, bar, chord, n, false);
            // The chords only come in with the second half.
            if n >= 8 || style == Style::Punk {
                self.chords(style, bar, chord, false);
            }
            play(self, bar, n, if n >= 8 && style == Style::Club { 2 } else { 0 });
        }
        // Everything stops. The lead alone, a stroke to answer it; then it builds up, stops once more, and the pick-up leads into the chorus.
        let bar = SOLO + THEME;
        self.beats(bar, &[(Boom, "X..............."), (Crash, "X..............."), (Kick, "X..............."), (Snare, "............X.X.")], |_| 1.0);
        self.beats(bar + 1, &[(Kick, "X..............."), (Snare, "X.............rr"), (Floor, "X...........xx..")], |_| 1.0);
        self.beats(bar + 2, &[(Rise, "x..............."), (Kick, "X...X...X...X..."), (Snare, "x.x.x.x.x.x.x.x.")], |step| 0.5 + 0.02 * step as f32);
        self.beats(bar + 3, &[(Kick, "X.X.X.X.X......."), (Snare, "xxxxrrrrF......."), (Crash, "........X......."), (Boom, "........X.......")], |step| if step < 8 { 0.75 + 0.03 * step as f32 } else { 1.0 });
        self.lead(style, bar, "eb4 f4 gb4 ab4 .:8", false);
        self.lead(style, bar + 1, ".:4 bb4 eb5 db5 .:6", false);
        for (n, chord) in [CB, DB].iter().enumerate() {
            for step in (0..if n == 0 { 16 } else { 8 }).step_by(2) {
                let patch = match style {
                    Style::Club => ROLL,
                    Style::Breaks => Patch { sustain: 0.6, ..GROWL },
                    Style::Punk => PICKED,
                };
                self.note(Group::Bass, BASS, &patch, (bar + 2 + n) * 16 + step, 1.4, chord[3], 1.0);
            }
        }
        self.lead(style, bar + 3, ".:12 ab4 bb4", true);
        for (n, line) in CHORUS.iter().enumerate() {
            let (bar, chord) = (bar + STOP + n, if n >= 12 { &ON_CHORUS_END[n % 4] } else { &ON_CHORUS[n % 4] });
            self.lead(style, bar, line, true);
            self.bass(style, bar, chord, n, true);
            self.chords(style, bar, chord, true);
            // The punk plays the second half of the chorus broad.
            play(self, bar, n, if n >= 8 || style == Style::Club { 2 } else { 0 });
        }
        self.beats(LAST, &[(Kick, "X..............."), (Snare, "F..............."), (Crash, "X..............."), (Boom, "X...............")], |_| 1.0);
        self.note(Group::Bass, BASS, &if style == Style::Punk { PICKED } else { ROLL }, LAST * 16, 3.0, EBM[3], 1.0);
        self.note(Group::Lead, LEAD, &match style { Style::Club => SAWS, Style::Breaks => SQUARE, Style::Punk => RAW }, LAST * 16, 3.0, 75.0, 1.0);
        self.events.sort_by_key(|e| e.0);
    }
}

pub struct Trial {
    synth: Synth,
    events: Vec<(usize, Group, What)>,
    next: usize,
    at: u64,
    rate: f64,
    who: usize,
}

impl Trial {
    /// `who`: the groups that are heard, added up. `level`: 1 is as loud as the others.
    pub fn new(style: Style, rate: u32, who: usize, level: f32) -> Self {
        let mut writer = Writer { events: Vec::new() };
        writer.write(style);
        // All three equally loud: -10.6 LUFS.
        let (own, kit) = match style {
            Style::Club => (0.630, Kit::HARD),
            Style::Breaks => (0.598, Kit { kick: [57.0, 0.075, 1.1, 2.0], snare: [212.0, 0.05, 0.095, 2.4], hat: [7000.0, 0.020, 0.075], duck: [0.9, 0.08], ..Kit::HARD }),
            Style::Punk => (0.473, Kit { kick: [60.0, 0.060, 1.4, 2.6], snare: [178.0, 0.06, 0.115, 3.0], hat: [6400.0, 0.024, 0.10], duck: [0.8, 0.06], ..Kit::HARD }),
        };
        let mut synth = Synth::new(rate, VOICES, BAR * 3.0 / 16.0).with(kit);
        synth.level = own * level;
        Self { synth, events: writer.events, next: 0, at: 0, rate: rate as f64, who }
    }

    pub fn sample(&mut self) -> [f32; 2] {
        while let Some((tick, group, what)) = self.events.get(self.next) {
            if (*tick as f64 / (16 * TICKS) as f64 * BAR as f64 * self.rate) as u64 > self.at {
                break;
            }
            let is_heard = self.who & *group as usize != 0;
            match what {
                What::Note { voice, patch, key, loud, seconds } if is_heard => self.synth.play(*voice, patch, &[*key], *loud, *seconds),
                What::Beat(drum, loud, tune) if is_heard => self.synth.beat_at(*drum, *loud, *tune),
                _ => {}
            }
            self.next += 1;
        }
        self.at += 1;
        self.synth.sample()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_drums_is_a_bar() {
        let grooves = [CLUB, CLUB_MORE, CLUB_FILL, CLUB_FILL_2, BREAKS, BREAKS_2, BREAKS_FILL, BREAKS_FILL_2, PUNK, PUNK_HALF, PUNK_FILL, PUNK_FILL_2];
        for (drum, line) in [CLUB_SOLO, BREAK_SOLO, PUNK_SOLO].iter().flatten().chain(&grooves).copied().flatten() {
            assert!(line.len() == 16 && line.bytes().all(|b| b"Xxo-Frt.".contains(&b)), "{drum:?} {line}");
        }
    }

    #[test]
    fn a_solo_of_drums_and_then_the_theme() {
        for style in [Style::Club, Style::Breaks, Style::Punk] {
            let loud = |who: usize, from: f32, to: f32| {
                let mut band = Trial::new(style, 12_000, who, 1.0);
                let mut at = |bar: f32| (0..(bar * BAR * 12_000.0) as usize).map(|_| band.sample()[0]).fold(0.0f32, |m, v| m.max(v.abs()));
                at(from);
                at(to - from)
            };
            assert!(loud(Group::Drums as usize, 0.0, 0.1) > 0.2 && loud(31 - Group::Drums as usize, 0.0, 7.9) < 1e-3, "{style:?}");
            assert!(loud(Group::Lead as usize, 8.0, 8.5) > 0.1, "{style:?}");
        }
    }
}
