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
    /// A second wave beside the first one, as many half tones away; 0: there is none.
    pub beside: f32,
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
        wave: Wave::Triangle, level: 0.2, side: 0.0, attack: 0.002, decay: 0.2, sustain: 0.6, release: 0.08, cutoff: 12_000.0, sweep: 0.0, fall: 0.2, dull: 0.8, beside: 0.0, vibrato: 0.0, wait: 0.25, bend: 0.0,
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
    phase: [f32; 2],
    slow: f32,
    low: f32,
    band: f32,
    /// Is computed anew every 32 samples.
    step: [f32; 2],
    width: f32,
    /// Of the filter.
    tone: [f32; 3],
}

const QUIET: Voice = Voice {
    patch: Patch::PLAIN, keys: [0.0; CHORD], count: 1, age: 0, until: 0, loud: 0.0, phase: [0.0; 2], slow: 0.0, low: 0.0, band: 0.0, step: [0.0; 2], width: 0.5, tone: [0.0; 3],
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
        self.step = [(hz / rate).min(0.45), if p.beside != 0.0 { (hertz(key + p.beside) / rate).min(0.45) } else { 0.0 }];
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
        for i in 0..if p.beside != 0.0 { 2 } else { 1 } {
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
        if p.beside != 0.0 {
            sum *= 0.6;
        }
        let ([a, b, c], over) = (self.tone, sum - self.low);
        let band = a * self.band + b * over;
        let low = self.low + b * self.band + c * over;
        (self.band, self.low) = (2.0 * band - self.band, 2.0 * low - self.low);
        low * self.loud * p.level
    }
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
    /// The same, not closed.
    Open,
    Clap,
    Crash,
    /// Noise that rises, and one that falls.
    Rise,
    Tom,
}

const DRUMS: usize = 8;

#[derive(Clone, Copy, Debug, Default)]
struct Beat {
    /// Seconds since it began; much for one that is over.
    age: f32,
    loud: f32,
    phase: f32,
    low: f32,
    band: f32,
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
            rate, voices: vec![QUIET; voices], drums: [Beat { age: 99.0, ..Beat::default() }; DRUMS], noise: 0x1234_5678, duck: 0.0, echo: [len(echo), len(echo)], dull: [0.0; 2],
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

    pub fn beat(&mut self, drum: Drum, loud: f32) {
        self.drums[drum as usize] = Beat { loud, ..Beat::default() };
        if drum == Drum::Kick {
            self.duck = 1.0;
        }
    }

    /// Everything falls silent at once.
    pub fn hush(&mut self) {
        let (rate, voices, echo) = (self.rate as u32, self.voices.len(), self.echo[0].line.len() as f32 / self.rate);
        *self = Self { level: self.level, ..Self::new(rate, voices, echo) };
    }

    fn drum(&mut self, which: usize) -> f32 {
        let step = 1.0 / self.rate;
        let noise = random(&mut self.noise);
        let b = &mut self.drums[which];
        let age = b.age;
        b.age += step;
        // What a filter lets through of the noise: low, band, high.
        let mut filter = |hz: f32, dull: f32| {
            // A sine, near enough, as it is asked for with every sample.
            let x = TAU / 2.0 * hz * step;
            let f = 2.0 * (x - x * x * x / 6.0);
            b.low += f * b.band;
            let high = noise - b.low - dull * b.band;
            b.band += f * high;
            [b.low, b.band, high]
        };
        let sound = match which {
            0 => {
                b.phase += (46.0 + 190.0 * exp(-age * 38.0)) * step;
                sine(b.phase) * exp(-age * 9.0) * 1.05 + noise * exp(-age * 400.0) * 0.25
            }
            1 => {
                let [_, band, high] = filter(1900.0, 0.9);
                b.phase += (180.0 + 120.0 * exp(-age * 50.0)) * step;
                (band * 0.6 + high * 0.25) * exp(-age * 17.0) + sine(b.phase) * exp(-age * 24.0) * 0.55
            }
            2 => filter(7000.0, 0.8)[2] * exp(-age * 70.0) * 0.4,
            3 => filter(6500.0, 0.8)[2] * exp(-age * 13.0) * 0.32,
            4 => {
                let burst = if age < 0.03 { exp(-(age % 0.011) * 260.0) } else { exp(-(age - 0.03) * 24.0) };
                filter(1400.0, 0.5)[1] * burst * 0.8
            }
            5 => {
                let [_, band, high] = filter(5200.0, 0.9);
                (high * 0.4 + band * 0.3) * exp(-age * 2.4) * 0.6
            }
            6 => {
                // Two bars long, and then it is over.
                let up = (age / 3.47).min(1.0);
                filter(300.0 * pow(2.0, up * 4.6), 0.35)[1] * up * up * if age > 3.47 { 0.0 } else { 0.35 }
            }
            _ => {
                b.phase += (90.0 + 90.0 * exp(-age * 18.0)) * step;
                sine(b.phase) * exp(-age * 9.0) * 0.8
            }
        };
        sound * b.loud
    }

    /// The next sample, left and right.
    pub fn sample(&mut self) -> [f32; 2] {
        const OVER: [f32; DRUMS] = [0.8, 0.5, 0.15, 0.6, 0.4, 2.8, 3.5, 0.8];
        const SIDE: [f32; DRUMS] = [0.0, 0.0, 0.25, 0.25, -0.15, -0.2, 0.0, -0.3];
        const ROOM: [f32; DRUMS] = [0.0, 0.18, 0.03, 0.05, 0.3, 0.2, 0.2, 0.15];
        let (mut out, mut echo, mut room) = ([0.0; 2], [0.0; 2], 0.0);
        self.duck *= 1.0 - 7.5 / self.rate;
        for i in 0..self.voices.len() {
            if self.voices[i].is_silent() {
                continue;
            }
            let sound = self.voices[i].next(self.rate, &mut self.noise);
            let p = &self.voices[i].patch;
            let sound = sound * (1.0 - p.duck * self.duck);
            let both = [sound * (1.0 - p.side.max(0.0)), sound * (1.0 + p.side.min(0.0))];
            (0..2).for_each(|s| (out[s], echo[s]) = (out[s] + both[s], echo[s] + both[s] * p.echo));
            room += sound * p.room;
        }
        for i in 0..DRUMS {
            if self.drums[i].age < OVER[i] {
                let sound = self.drum(i);
                (out[0], out[1]) = (out[0] + sound * (1.0 - SIDE[i].max(0.0)), out[1] + sound * (1.0 + SIDE[i].min(0.0)));
                room += sound * ROOM[i];
            }
        }
        // From one side to the other, each time duller and softer.
        let heard = [self.echo[0].read(), self.echo[1].read()];
        for s in 0..2 {
            self.dull[s] += (heard[1 - s] - self.dull[s]) * 0.35;
            self.echo[s].write(echo[s] + self.dull[s] * 0.42);
            out[s] += heard[s] * (1.0 - 0.25 * self.duck);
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
        // Loud places are rounded off, not cut.
        out.map(|x| {
            let x = (x * self.level * 1.15).clamp(-3.0, 3.0);
            (x * (27.0 + x * x) / (27.0 + 9.0 * x * x)).clamp(-1.0, 1.0)
        })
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
        let loud = Patch { wave: Wave::Pulse(0.5, 0.4, 3.0), level: 0.9, dull: 0.05, cutoff: 900.0, sweep: 4.0, echo: 1.0, room: 1.0, beside: 0.1, vibrato: 1.0, bend: 12.0, ..Patch::PLAIN };
        for n in 0..40 {
            for v in 0..12 {
                s.play(v, &loud, &[40.0 + v as f32 * 5.0, 60.0, 64.0, 67.0], 1.0, 0.1);
            }
            for drum in [Drum::Kick, Drum::Snare, Drum::Hat, Drum::Open, Drum::Clap, Drum::Crash, Drum::Rise, Drum::Tom] {
                s.beat(drum, 1.0);
            }
            let most = run(&mut s, 0.1).iter().fold(0.0f32, |m, v| if v.is_nan() { f32::INFINITY } else { m.max(v.abs()) });
            assert!(most <= 1.0, "{n}: {most}");
        }
        s.hush();
        assert!(run(&mut s, 0.1).iter().all(|v| *v == 0.0));
    }
}
