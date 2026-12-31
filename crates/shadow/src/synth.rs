//! A synthesiser after the sound chips of home computers: pulses whose width moves, saws, triangles, noise, a filter that sings, chords as quick
//! runs of notes; and what those chips didn't have: as many voices as wanted, left and right, an echo and a room. All of it is computed, there are
//! no recordings.

use alloc::{vec, vec::Vec};

use crate::math::{TAU, exp, floor, pow, tan};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    /// How much of a turn it is up; how far that moves, and how often in a second.
    Pulse(f32, f32, f32),
    Saw,
    Triangle,
    /// Two sines, one moves the phase of the other: how many times as fast, how far. A bell.
    Bell(f32, f32),
    Noise,
}

/// What a note sounds like. Times in seconds, levels from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub wave: Wave,
    pub level: f32,
    /// -1 left, 1 right.
    pub side: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// The filter: in Hz where it closes, how many octaves above that a note begins, and how quickly it gets there; 1 is dull, near 0 it sings.
    pub cutoff: f32,
    pub sweep: f32,
    pub fall: f32,
    pub dull: f32,
    /// A second wave beside the first one, as many half tones away; 0: there is none. `both`: a third one as far on the other side.
    pub beside: f32,
    pub both: bool,
    /// Overdriven: how far; 0 not at all. With `beside` at 7 it is what a guitar does with a fifth.
    pub drive: f32,
    /// In Hz: what is below is taken away, so that others have room there. 0: nothing.
    pub thin: f32,
    /// In half tones, and after so long.
    pub vibrato: f32,
    pub wait: f32,
    /// From how many half tones away a note comes, and how quickly.
    pub bend: f32,
    pub slide: f32,
    /// How much of it goes into the echo and into the room.
    pub echo: f32,
    pub room: f32,
    /// How far it steps back when the drum beats.
    pub duck: f32,
}

impl Patch {
    pub const PLAIN: Patch = Patch {
        wave: Wave::Triangle, level: 0.2, side: 0.0, attack: 0.002, decay: 0.2, sustain: 0.6, release: 0.08, cutoff: 12_000.0, sweep: 0.0, fall: 0.2, dull: 0.8, beside: 0.0, both: false, drive: 0.0, thin: 0.0, vibrato: 0.0, wait: 0.25, bend: 0.0,
        slide: 0.05, echo: 0.0, room: 0.0, duck: 0.0,
    };
}

/// The frequency of a key, 69 is the A of 440 Hz.
pub fn hertz(key: f32) -> f32 {
    440.0 * pow(2.0, (key - 69.0) / 12.0)
}

/// Notes at the same time in one voice: as the old chips did it, one after the other, so quickly that it is a chord.
pub const CHORD: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Voice {
    patch: Patch,
    keys: [f32; CHORD],
    count: usize,
    /// Samples since it began, and when it is let go.
    age: u32,
    until: u32,
    loud: f32,
    phase: [f32; 3],
    slow: f32,
    low: f32,
    band: f32,
    /// Is computed anew every 32 samples.
    step: [f32; 3],
    width: f32,
    /// Below `thin`: how much of that is followed in a sample, and where it is.
    deep: [f32; 2],
    /// Of the filter.
    tone: [f32; 3],
}

const QUIET: Voice = Voice {
    patch: Patch::PLAIN, keys: [0.0; CHORD], count: 1, age: 0, until: 0, loud: 0.0, phase: [0.0; 3], slow: 0.0, low: 0.0, band: 0.0, step: [0.0; 3], width: 0.5, deep: [0.0; 2], tone: [0.0; 3],
};

/// How often a chord goes on to its next note: once in a picture of 50 a second, as players in home computers did it.
const RUN: u32 = 50;
/// Samples between two looks at everything slow.
const SLOW: u32 = 32;

/// Takes the corner off a jump, so that it has nothing above what a sample can hold.
fn corner(at: f32, step: f32) -> f32 {
    if at < step {
        let t = at / step;
        t + t - t * t - 1.0
    } else if at > 1.0 - step {
        let t = (at - 1.0) / step;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

fn sine(turns: f32) -> f32 {
    let x = (turns - floor(turns + 0.5)) * 2.0;
    let y = 4.0 * x * (1.0 - x.abs());
    0.225 * (y * y.abs() - y) + y
}

impl Voice {
    fn is_silent(&self) -> bool {
        self.loud < 1e-4 && self.age > self.until
    }

    fn slow(&mut self, rate: f32) {
        let (p, age) = (&self.patch, self.age as f32 / rate);
        let n = (self.age as f32 / rate * RUN as f32) as usize % self.count;
        let shake = if p.vibrato > 0.0 { ((age - p.wait) * 4.0).clamp(0.0, 1.0) * p.vibrato * sine(age * 5.6) } else { 0.0 };
        let key = self.keys[n] + shake + if p.bend != 0.0 { p.bend * exp(-age / p.slide) } else { 0.0 };
        let hz = hertz(key);
        let beside = |by: f32| if by != 0.0 { (hertz(key + by) / rate).min(0.45) } else { 0.0 };
        self.step = [(hz / rate).min(0.45), beside(p.beside), if p.both { beside(-p.beside) } else { 0.0 }];
        self.deep[0] = (TAU * p.thin / rate).min(0.5);
        if let Wave::Pulse(wide, far, often) = p.wave {
            self.slow += often * SLOW as f32 / rate;
            self.width = (wide + far * sine(self.slow)).clamp(0.06, 0.94);
        }
        let cutoff = p.cutoff * if p.sweep != 0.0 { pow(2.0, p.sweep * exp(-age / p.fall)) } else { 1.0 };
        // (Simper's form of the filter: it stays in its bounds wherever it is set to.)
        let g = tan(TAU / 2.0 * (cutoff / rate).min(0.45));
        let a = 1.0 / (1.0 + g * (g + 2.0 * p.dull.max(0.05)));
        self.tone = [a, g * a, g * g * a];
    }

    fn next(&mut self, rate: f32, noise: &mut u32) -> f32 {
        if self.age.is_multiple_of(SLOW) {
            self.slow(rate);
        }
        let p = &self.patch;
        // Up to full, down to where it stays, and to nothing when it is let go.
        let age = self.age as f32;
        if self.age < self.until {
            if age < p.attack * rate {
                self.loud += (1.0 - self.loud) / (p.attack * rate - age).max(1.0);
            } else {
                self.loud += (p.sustain - self.loud) * (4.0 / (p.decay * rate)).min(1.0);
            }
        } else {
            self.loud -= self.loud * (5.0 / (p.release * rate)).min(1.0);
        }
        self.age += 1;
        let mut sum = 0.0;
        let waves = if p.beside == 0.0 { 1 } else if p.both { 3 } else { 2 };
        for i in 0..waves {
            let step = self.step[i];
            let at = self.phase[i];
            sum += match p.wave {
                Wave::Saw => 2.0 * at - 1.0 - corner(at, step),
                Wave::Pulse(..) => {
                    let other = if at < self.width { at + 1.0 - self.width } else { at - self.width };
                    (if at < self.width { 1.0 } else { -1.0 }) + corner(at, step) - corner(other, step) - (2.0 * self.width - 1.0)
                }
                Wave::Triangle => 1.0 - 4.0 * (at - 0.5).abs(),
                Wave::Bell(times, far) => sine(at + far * self.loud * sine(at * times)),
                Wave::Noise => random(noise),
            };
            let next = at + step;
            // A bell's second sine has to come back to its beginning, too.
            self.phase[i] = if next >= 1.0 { next - 1.0 } else { next };
        }
        sum *= [1.0, 0.6, 0.48][waves - 1];
        let ([a, b, c], over) = (self.tone, sum - self.low);
        let band = a * self.band + b * over;
        let low = self.low + b * self.band + c * over;
        (self.band, self.low) = (2.0 * band - self.band, 2.0 * low - self.low);
        let mut out = if p.drive > 0.0 { bend(low * p.drive) } else { low };
        if p.thin > 0.0 {
            self.deep[1] += (out - self.deep[1]) * self.deep[0];
            out -= self.deep[1];
        }
        out * self.loud * p.level
    }
}

/// Loud places are rounded off, not cut: nearly a hyperbolic tangent.
fn bend(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    (x * (27.0 + x * x) / (27.0 + 9.0 * x * x)).clamp(-1.0, 1.0)
}

fn random(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state as i32 as f32 / 2_147_483_648.0
}

/// Drums are no voices of the others: each of them is there once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drum {
    Kick,
    Snare,
    Hat,
    /// The same, not closed: the closed one ends it.
    Open,
    Clap,
    Crash,
    /// Noise that rises for two bars.
    Rise,
    /// Three of them, from high to deep.
    High,
    Tom,
    Floor,
    /// Something heavy falls, far away.
    Boom,
}

const DRUMS: usize = 11;

/// What the drums of a band are like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kit {
    /// The kick: Hz it ends at, seconds it lasts, how much of a click there is, how hard it is driven.
    pub kick: [f32; 4],
    /// The snare: Hz of its skin, seconds of its skin and of its wires, how hard it is driven.
    pub snare: [f32; 4],
    /// The hats: Hz they begin at, seconds of the closed and of the open one.
    pub hat: [f32; 3],
    /// How loud each of them is: kick, snare, hat, open, clap, crash, rise, toms, boom.
    pub loud: [f32; 9],
    /// How far everything else steps back for the kick, and in how many seconds it comes again.
    pub duck: [f32; 2],
}

impl Kit {
    pub const HARD: Kit = Kit { kick: [57.0, 0.14, 0.9, 2.2], snare: [190.0, 0.040, 0.075, 2.0], hat: [5200.0, 0.020, 0.070], loud: [0.66, 0.46, 0.17, 0.15, 0.36, 0.17, 0.24, 0.42, 0.40], duck: [1.0, 0.10] };
}

/// What fades: how much of it is left, and what is left of that a sample later.
type Fade = [f32; 2];

#[derive(Clone, Copy, Debug, Default)]
struct Beat {
    /// Samples since it began, and after how many it is over.
    age: u32,
    over: u32,
    loud: f32,
    /// How many times as high as usual.
    tune: f32,
    phase: [f32; 2],
    fade: [Fade; 4],
    low: f32,
    band: f32,
    /// Of the filter: how fast it follows.
    pace: f32,
}

#[derive(Clone)]
struct Delay {
    line: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { line: vec![0.0; len.max(1)], at: 0 }
    }

    fn read(&self) -> f32 {
        self.line[self.at]
    }

    fn write(&mut self, sample: f32) {
        self.line[self.at] = sample;
        self.at = if self.at + 1 == self.line.len() { 0 } else { self.at + 1 };
    }
}

pub struct Synth {
    rate: f32,
    voices: Vec<Voice>,
    drums: [Beat; DRUMS],
    noise: u32,
    /// What is loudest just now, how far all steps back for it, and what is still to come.
    peak: f32,
    back: f32,
    ahead: [[f32; 2]; 96],
    ahead_at: usize,
    kit: Kit,
    /// The six bells that make the hats and the crash.
    metal: [f32; 6],
    /// How far everything steps back for the drum: 1 right with it.
    duck: f32,
    echo: [Delay; 2],
    dull: [f32; 2],
    combs: [[Delay; 4]; 2],
    damp: [[f32; 4]; 2],
    passes: [[Delay; 2]; 2],
    /// Of everything.
    pub level: f32,
}

impl Synth {
    /// `echo`: seconds until something is heard again on the other side.
    pub fn new(rate: u32, voices: usize, echo: f32) -> Self {
        let rate = rate as f32;
        let len = |seconds: f32| Delay::new((seconds * rate) as usize);
        let comb = |more: f32| [0.0297, 0.0371, 0.0411, 0.0437].map(|t| len(t + more));
        let pass = |more: f32| [0.0050, 0.0017].map(|t| len(t + more));
        Self {
            rate, voices: vec![QUIET; voices], drums: [Beat::default(); DRUMS], noise: 0x1234_5678, peak: 0.0, back: 1.0, ahead: [[0.0; 2]; 96], ahead_at: 0, kit: Kit::HARD, metal: [0.0; 6], duck: 0.0, echo: [len(echo), len(echo)], dull: [0.0; 2],
            combs: [comb(0.0), comb(0.0007)], damp: [[0.0; 4]; 2], passes: [pass(0.0), pass(0.0003)], level: 1.0,
        }
    }

    /// A voice begins with these keys and lets go after so many seconds.
    pub fn play(&mut self, voice: usize, patch: &Patch, keys: &[f32], loud: f32, seconds: f32) {
        let v = &mut self.voices[voice];
        let mut own = [0.0; CHORD];
        own.iter_mut().zip(keys).for_each(|(o, k)| *o = *k);
        // Its waves go on where they are, or it would click.
        *v = Voice { patch: Patch { level: patch.level * loud, ..*patch }, keys: own, count: keys.len().clamp(1, CHORD), age: 0, until: (seconds * self.rate) as u32, ..*v };
    }

    pub fn with(mut self, kit: Kit) -> Self {
        self.kit = kit;
        self
    }

    pub fn beat(&mut self, drum: Drum, loud: f32) {
        self.beat_at(drum, loud, 1.0);
    }

    /// `tune`: how many times as high as usual.
    pub fn beat_at(&mut self, drum: Drum, loud: f32, tune: f32) {
        let (rate, kit) = (self.rate, self.kit);
        let fade = |seconds: f32| [1.0, exp(-1.0 / (seconds * rate))];
        // How long it is, what fades how quickly, and where its filter is.
        let (over, fades, hz) = match drum {
            // Its fall in two steps, its body, its click.
            Drum::Kick => (kit.kick[1] * 6.0, [0.0045, 0.028, kit.kick[1], 0.0016], 0.0),
            // Its fall, its skin, its wires, the stick.
            Drum::Snare => (kit.snare[2] * 6.0, [0.012, kit.snare[1], kit.snare[2], 0.003], 3000.0),
            Drum::Hat => (kit.hat[1] * 7.0, [kit.hat[1], 0.003, 1.0, 1.0], kit.hat[0]),
            Drum::Open => (kit.hat[2] * 6.0, [kit.hat[2], 0.004, 1.0, 1.0], kit.hat[0]),
            Drum::Clap => (0.45, [0.0045, 0.075, 1.0, 1.0], 1500.0),
            Drum::Crash => (3.2, [0.62, 0.05, 1.0, 1.0], 4200.0),
            Drum::Rise => (3.47, [1.0; 4], 0.0),
            Drum::High | Drum::Tom | Drum::Floor => (0.9, [0.030, 0.15, 0.006, 1.0], 0.0),
            Drum::Boom => (2.6, [0.16, 0.55, 0.05, 1.0], 700.0),
        };
        let x = TAU / 2.0 * hz / rate;
        self.drums[drum as usize] = Beat { over: (over * rate) as u32, loud, tune, fade: fades.map(fade), pace: 2.0 * (x - x * x * x / 6.0), ..Beat::default() };
        match drum {
            Drum::Kick => self.duck = self.duck.max(loud.min(1.0)),
            Drum::Snare => self.duck = self.duck.max(0.45 * loud.min(1.0)),
            Drum::Hat => self.drums[Drum::Open as usize].fade[0][1] = fade(0.008)[1],
            _ => {}
        }
    }

    /// Everything falls silent at once.
    pub fn hush(&mut self) {
        let (rate, voices, echo) = (self.rate as u32, self.voices.len(), self.echo[0].line.len() as f32 / self.rate);
        *self = Self { level: self.level, ..Self::new(rate, voices, echo).with(self.kit) };
    }

    /// Six squares that don't fit together: what cymbals are made of in machines.
    fn bells(&mut self) -> f32 {
        const HZ: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
        let mut sum = 0.0;
        for (at, hz) in self.metal.iter_mut().zip(HZ) {
            *at += hz * 1.9 / self.rate;
            *at -= (*at >= 1.0) as i32 as f32;
            sum += if *at < 0.5 { 1.0 } else { -1.0 };
        }
        sum / 6.0
    }

    fn drum(&mut self, which: usize, metal: f32) -> f32 {
        let step = 1.0 / self.rate;
        let noise = random(&mut self.noise);
        let kit = &self.kit;
        let b = &mut self.drums[which];
        let age = b.age as f32 * step;
        b.age += 1;
        let [e, f, g, h] = b.fade.map(|f| f[0]);
        b.fade.iter_mut().for_each(|f| f[0] *= f[1]);
        // What a filter lets through: low, band, high.
        let mut filter = |sound: f32, pace: f32, dull: f32| {
            b.low += pace * b.band;
            let high = sound - b.low - dull * b.band;
            b.band += pace * high;
            [b.low, b.band, high]
        };
        let mut turn = |i: usize, hz: f32| {
            b.phase[i] += hz * step;
            b.phase[i] -= floor(b.phase[i]);
            sine(b.phase[i])
        };
        let (pace, tune) = (b.pace, b.tune);
        let sound = match which {
            0 => {
                // It strikes from above, and then there is only its body.
                let hz = kit.kick[0] * tune * (1.0 + 7.0 * e + 2.4 * f);
                bend((turn(0, hz) * g + (noise * 0.6 + turn(1, 3100.0)) * h * kit.kick[2]) * kit.kick[3]) * kit.loud[0]
            }
            1 => {
                let skin = turn(0, kit.snare[0] * tune * (1.0 + 0.9 * e)) * 0.9 + turn(1, kit.snare[0] * 1.78 * tune * (1.0 + 0.5 * e)) * 0.45;
                let [_, band, high] = filter(noise, pace, 0.7);
                bend((skin * f + (band * 1.15 + high * 0.35) * g + noise * h * 0.9) * kit.snare[3]) * kit.loud[1]
            }
            2 | 3 => filter(metal * 0.9 + noise * 0.55, pace, 0.9)[2] * (e + 0.5 * f) * if which == 2 { kit.loud[2] } else { kit.loud[3] } * 1.4,
            4 => {
                // Several hands, not quite together.
                let hands = if age < 0.030 { let t = age / 0.010; exp(-(t - floor(t)) * 3.0) } else { f * 1.35 };
                let [_, band, high] = filter(noise, pace, 0.6);
                bend((band * 0.9 + high * 0.15) * hands * 2.4) * kit.loud[4]
            }
            5 => {
                let [_, band, high] = filter(metal * 0.5 + noise * 0.8, pace, 1.0);
                (high * 0.8 + band * 0.3) * (e * 0.6 + f * 0.6) * kit.loud[5]
            }
            6 => {
                // Two bars long, and then it is over.
                let up = (age / 3.47).min(1.0);
                if b.age % SLOW == 1 {
                    let x = TAU / 2.0 * 300.0 * pow(2.0, up * 4.6) * step;
                    b.pace = 2.0 * (x - x * x * x / 6.0);
                }
                filter(noise, pace, 0.35)[1] * up * up * kit.loud[6]
            }
            7..=9 => {
                let hz = [196.0, 138.0, 92.0][which - 7] * tune * (1.0 + 0.85 * e);
                bend((turn(0, hz) * f * 1.1 + turn(1, hz * 1.59) * f * f * 0.3 + noise * g * 0.6) * 1.9) * kit.loud[7]
            }
            _ => {
                let [low, _, _] = filter(noise, pace, 0.9);
                bend((turn(0, 34.0 * (1.0 + 2.4 * e)) * f + low * g * 1.5) * 2.0) * kit.loud[8]
            }
        };
        sound * b.loud
    }

    /// The next sample, left and right.
    pub fn sample(&mut self) -> [f32; 2] {
        const SIDE: [f32; DRUMS] = [0.0, 0.0, 0.25, 0.25, -0.15, -0.2, 0.0, 0.35, 0.0, -0.35, 0.0];
        const ROOM: [f32; DRUMS] = [0.0, 0.16, 0.02, 0.03, 0.25, 0.15, 0.2, 0.14, 0.14, 0.10, 0.3];
        let (mut out, mut echo, mut room) = ([0.0; 2], [0.0; 2], 0.0);
        self.duck *= 1.0 - 1.0 / (self.kit.duck[1] * self.rate);
        let ducked = self.duck * self.kit.duck[0];
        for i in 0..self.voices.len() {
            if self.voices[i].is_silent() {
                continue;
            }
            let sound = self.voices[i].next(self.rate, &mut self.noise);
            let p = &self.voices[i].patch;
            let sound = sound * (1.0 - p.duck * ducked);
            let both = [sound * (1.0 - p.side.max(0.0)), sound * (1.0 + p.side.min(0.0))];
            (0..2).for_each(|s| (out[s], echo[s]) = (out[s] + both[s], echo[s] + both[s] * p.echo));
            room += sound * p.room;
        }
        let is_on = |b: &Beat| b.age < b.over;
        let metal = if [Drum::Hat, Drum::Open, Drum::Crash].iter().any(|d| is_on(&self.drums[*d as usize])) { self.bells() } else { 0.0 };
        for i in 0..DRUMS {
            if is_on(&self.drums[i]) {
                let sound = self.drum(i, metal);
                (out[0], out[1]) = (out[0] + sound * (1.0 - SIDE[i].max(0.0)), out[1] + sound * (1.0 + SIDE[i].min(0.0)));
                room += sound * ROOM[i];
            }
        }
        // From one side to the other, each time duller and softer.
        let heard = [self.echo[0].read(), self.echo[1].read()];
        for s in 0..2 {
            self.dull[s] += (heard[1 - s] - self.dull[s]) * 0.35;
            self.echo[s].write(echo[s] + self.dull[s] * 0.42);
            out[s] += heard[s] * (1.0 - 0.5 * ducked);
            room += heard[s] * 0.12;
        }
        for s in 0..2 {
            let mut sum = 0.0;
            for (comb, damp) in self.combs[s].iter_mut().zip(&mut self.damp[s]) {
                let heard = comb.read();
                *damp += (heard - *damp) * 0.45;
                comb.write(room + *damp * 0.80);
                sum += heard;
            }
            for pass in &mut self.passes[s] {
                let heard = pass.read();
                let into = sum + heard * 0.5;
                pass.write(into);
                sum = heard - into * 0.5;
            }
            out[s] += sum * 0.22;
        }
        // Dense and still not broken: two thousandths of a second ahead it is known what comes, and the whole steps back in time. What is left is rounded off.
        const MOST: f32 = 0.85;
        const PUSH: f32 = 1.25;
        // A little room above: between two samples a wave is higher than at them.
        const HIGH: f32 = 0.84;
        let out = out.map(|x| x * self.level * 1.15);
        self.peak = (self.peak * (1.0 - 1.0 / (0.050 * self.rate))).max(out[0].abs()).max(out[1].abs());
        self.back += (MOST / self.peak.max(MOST) - self.back) * 0.06;
        let ahead = core::mem::replace(&mut self.ahead[self.ahead_at], out);
        self.ahead_at = (self.ahead_at + 1) % self.ahead.len();
        ahead.map(|x| (bend(x * self.back * PUSH) * (HIGH / bend(MOST * PUSH))).clamp(-1.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 48_000;

    fn run(s: &mut Synth, seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|_| s.sample()[0]).collect()
    }

    /// How much of a frequency there is.
    fn part(sound: &[f32], hz: f32) -> f32 {
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for (i, s) in sound.iter().enumerate() {
            let turn = i as f64 * hz as f64 / RATE as f64 * std::f64::consts::TAU;
            (a, b) = (a + *s as f64 * turn.cos(), b + *s as f64 * turn.sin());
        }
        ((a * a + b * b).sqrt() / sound.len() as f64 * 2.0) as f32
    }

    #[test]
    fn a_note_has_its_height_and_ends() {
        for wave in [Wave::Triangle, Wave::Saw, Wave::Pulse(0.5, 0.0, 0.0), Wave::Bell(3.0, 0.1)] {
            let mut s = Synth::new(RATE as u32, 2, 0.3);
            s.play(1, &Patch { wave, sustain: 1.0, ..Patch::PLAIN }, &[69.0], 1.0, 0.6);
            let sound = run(&mut s, 0.5);
            assert!(part(&sound, 440.0) > 0.05 && part(&sound, 466.0) < 0.01, "{wave:?} {}", part(&sound, 440.0));
            // Nothing beside its own overtones: a saw of 3520 Hz that only jumped would have a lot.
            run(&mut s, 1.0);
            assert!(run(&mut s, 0.1).iter().all(|v| v.abs() < 1e-3), "{wave:?}");
        }
        let mut s = Synth::new(RATE as u32, 1, 0.3);
        s.play(0, &Patch { wave: Wave::Saw, sustain: 1.0, cutoff: 7600.0, ..Patch::PLAIN }, &[105.0], 1.0, 1.0);
        let sound = run(&mut s, 0.5);
        assert!(part(&sound, 3520.0) > 0.05 && [2080.0, 1440.0, 5440.0].iter().all(|hz| part(&sound, *hz) < 0.002));
    }

    #[test]
    fn everything_at_once_stays_within_its_bounds() {
        let mut s = Synth::new(RATE as u32, 12, 0.32);
        let loud = Patch { wave: Wave::Pulse(0.5, 0.4, 3.0), level: 0.9, dull: 0.05, both: true, drive: 4.0, thin: 200.0, cutoff: 900.0, sweep: 4.0, echo: 1.0, room: 1.0, beside: 0.1, vibrato: 1.0, bend: 12.0, ..Patch::PLAIN };
        for n in 0..40 {
            for v in 0..12 {
                s.play(v, &loud, &[40.0 + v as f32 * 5.0, 60.0, 64.0, 67.0], 1.0, 0.1);
            }
            for drum in [Drum::Kick, Drum::Snare, Drum::Hat, Drum::Open, Drum::Clap, Drum::Crash, Drum::Rise, Drum::High, Drum::Tom, Drum::Floor, Drum::Boom] {
                s.beat(drum, 1.0);
            }
            let most = run(&mut s, 0.1).iter().fold(0.0f32, |m, v| if v.is_nan() { f32::INFINITY } else { m.max(v.abs()) });
            assert!(most <= 1.0, "{n}: {most}");
        }
        s.hush();
        assert!(run(&mut s, 0.1).iter().all(|v| *v == 0.0));
    }

    /// How loud it is from one time to another.
    fn loud(sound: &[f32], from: f32, to: f32) -> f32 {
        let sound = &sound[(from * RATE as f32) as usize..(to * RATE as f32) as usize];
        (sound.iter().map(|v| v * v).sum::<f32>() / sound.len() as f32).sqrt()
    }

    #[test]
    fn drums_strike_at_once_and_have_a_body() {
        let hit = |drum: Drum| {
            let mut s = Synth::new(RATE as u32, 1, 0.3);
            s.beat(drum, 1.0);
            run(&mut s, 0.8)
        };
        let kick = hit(Drum::Kick);
        // Full after three thousandths of a second, its body between 45 and 60 Hz, and gone before the next one.
        assert!(kick[..150].iter().fold(0.0f32, |m, v| m.max(v.abs())) > 0.4);
        assert!(part(&kick[4800..14_400], 57.0) > 4.0 * part(&kick[4800..14_400], 120.0));
        assert!(loud(&kick, 0.42, 0.45) < 0.2 * loud(&kick, 0.0, 0.05));
        // The snare is there right away and has wires; three toms go down.
        let snare = hit(Drum::Snare);
        assert!(loud(&snare, 0.0, 0.004) > 0.12 && loud(&snare, 0.3, 0.4) < 0.02);
        let [a, b, c] = [Drum::High, Drum::Tom, Drum::Floor].map(hit);
        assert!(part(&a[4800..], 196.0) > part(&a[4800..], 92.0) && part(&b[4800..], 138.0) > part(&b[4800..], 196.0) && part(&c[4800..], 92.0) > part(&c[4800..], 196.0));
    }

    #[test]
    fn a_closed_hat_ends_the_open_one() {
        let sound = |closes: bool| {
            let mut s = Synth::new(RATE as u32, 1, 0.3);
            s.beat(Drum::Open, 1.0);
            run(&mut s, 0.03);
            if closes {
                s.beat(Drum::Hat, 0.0);
            }
            loud(&run(&mut s, 0.1), 0.05, 0.09)
        };
        assert!(sound(true) < 0.1 * sound(false));
    }

    #[test]
    fn thin_voices_leave_the_depth_to_others() {
        let sound = |thin: f32| {
            let mut s = Synth::new(RATE as u32, 1, 0.3);
            s.play(0, &Patch { wave: Wave::Saw, sustain: 1.0, thin, ..Patch::PLAIN }, &[33.0], 1.0, 1.0);
            let sound = run(&mut s, 0.6);
            [55.0, 1100.0].map(|hz| part(&sound[9600..], hz))
        };
        let ([deep, high], [cut, kept]) = (sound(0.0), sound(400.0));
        assert!(cut < 0.25 * deep && kept > 0.85 * high);
    }
}
