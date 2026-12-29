//! What people hear of a machine's disk drives: motor, steps of the head, a disk that goes in. All of it is recorded from real drives
//! (`recorded.bin`, whose sources and licenses are in SOURCES.md). One part for all systems: a machine only says what its drives did
//! ([`crate::Machine::drives_did`]) and which kind they are (`kinds.rs`).
//!
//! A step alone and a step in a fast seek don't sound the same, and a seek put together from single steps sounds like a machine gun. So whole seeks
//! are recorded: every step plays the next piece of one, cut where the next step began, and the last one its end. Steps as fast as the recorded ones
//! give the recording again.
//!
//! It is no part of the emulation: it only adds to the sound, no state knows of it, and after a state was loaded or a stretch without sound it begins
//! anew with what the drives are doing then.
//!
//! # How to add a recording
//!
//! 1. Its license has to fit the GPL-3.0. Source, author and license go into SOURCES.md.
//! 2. Cut it in `tools/drives/make.py`: seeks with their steps (or single steps), a ring of whole turns of the motor, and what there is of start, stop,
//!    bump and disks. The tool writes recorded.bin and the places in it, recorded.rs. About 22 KB a second.
//! 3. A `Kind` in kinds.rs names these pieces. What isn't there is [`kinds::Clip::NONE`].
//!
//! A new system takes one of the kinds there are, if the drive was alike.

pub mod kinds;
mod recorded;

use alloc::{vec, vec::Vec};

use crate::{DRIVES, Machine};
use kinds::{Clip, Kind};

static RECORDINGS: &[u8] = include_bytes!("recorded.bin");
/// Samples a second in it.
pub const RECORDED: u32 = 22_050;

/// Of each value of the option `drive-sound`, in 256ths.
const GAINS: [i32; 4] = [0, 420, 900, 2000];
/// No drive tells more of one picture.
const MOST: usize = 64;
/// All drives together stay below this at each of them. Up to half of it nothing is bent.
const LOUDEST: [i32; 4] = [0, 12_000, 17_000, 23_000];
/// The speed of a motor and what comes next are looked at once in so many samples.
const SLOW: usize = 64;
/// Samples in which one piece of a recording gives way to another.
const FADE: u32 = 24;
/// Of the speed of a motor.
const FULL: i32 = 1 << 24;
/// Left and right, in 256ths, of one drive alone and of several: the first one of an Amiga is on the right of its case.
const MIDDLE: [i32; 2] = [256, 256];
const PLACES: [[i32; 2]; DRIVES] = [[170, 256], [256, 170], [120, 256], [256, 120]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Step,
    Bump,
    /// A disk goes in or out.
    In,
    Out,
}

/// One drive in one picture.
#[derive(Clone)]
pub struct Doing {
    kind: &'static Kind,
    motor: bool,
    head: u16,
    hits: Vec<(u32, Hit)>,
}

impl Doing {
    /// The head went to the next place, `at` this time since the picture began, in the ticks of [`crate::Video`]. In the order of their times.
    /// Whoever doesn't know the times leaves it: then the steps are where `head` says, spread as the drive makes them.
    pub fn step(&mut self, at: u32) {
        self.hit(at, Hit::Step);
    }

    /// The head was driven against its stop.
    pub fn bump(&mut self, at: u32) {
        self.hit(at, Hit::Bump);
    }

    fn hit(&mut self, at: u32, hit: Hit) {
        if self.hits.len() < MOST {
            self.hits.push((at, hit));
        }
    }
}

/// What all drives of a machine did in one picture.
#[derive(Clone, Default)]
pub struct Doings([Option<Doing>; DRIVES]);

impl Doings {
    /// There is a drive of this kind in this place, from 0, as in [`Machine::disk`]. Its motor runs or not, and the head is at this step from the
    /// outer stop.
    pub fn drive(&mut self, place: usize, kind: &'static Kind, motor: bool, head: u16) -> &mut Doing {
        self.0[place].insert(Doing { kind, motor, head, hits: Vec::new() })
    }
}

/// A part of 1 with 16 bits.
fn part(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 16) as i32
}

/// The next number of 32 bits, any one but the last.
fn any(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// 8 bits as `pack` in tools/drives/make.py made them of 16.
const fn unpack(byte: u8) -> i16 {
    let v = (((((byte & 15) as i16) << 1) | 33) << (byte >> 4 & 7)) - 33;
    (if byte & 0x80 != 0 { -v } else { v }) * 4
}

static UNPACKED: [i16; 256] = {
    let (mut all, mut i) = ([0; 256], 0);
    while i < all.len() {
        all[i] = unpack(i as u8);
        i += 1;
    }
    all
};

/// From the rate of the recordings to any higher one: for each of 128 places between two samples what the 16 around it count.
static BETWEEN: [[i16; TAPS]; 1 << PLACE_BITS] = between();
const TAPS: usize = 16;
const PLACE_BITS: u32 = 7;

const fn cos(x: f64) -> f64 {
    // -pi to pi is all that is asked for.
    let (mut sum, mut term, mut n) = (1.0, 1.0, 1);
    while n < 14 {
        term *= -x * x / ((2 * n - 1) * 2 * n) as f64;
        sum += term;
        n += 1;
    }
    sum
}

const fn between() -> [[i16; TAPS]; 1 << PLACE_BITS] {
    use core::f64::consts::PI;
    let (mut all, mut place) = ([[0; TAPS]; 1 << PLACE_BITS], 0);
    while place < all.len() {
        let (mut taps, mut sum, mut i) = ([0.0; TAPS], 0.0, 0);
        while i < TAPS {
            let x = i as f64 - 7.0 - place as f64 / all.len() as f64;
            // sin(pi x) / (pi x), in a Blackman window.
            let mut turn = x;
            while turn > 1.0 {
                turn -= 2.0;
            }
            while turn < -1.0 {
                turn += 2.0;
            }
            let sinc = if x == 0.0 { 1.0 } else { sin(PI * turn) / (PI * x) };
            let window = if x.abs() >= 8.0 { 0.0 } else { 0.42 + 0.5 * cos(PI * x / 8.0) + 0.08 * (2.0 * cos(PI * x / 8.0) * cos(PI * x / 8.0) - 1.0) };
            taps[i] = sinc * window;
            sum += taps[i];
            i += 1;
        }
        i = 0;
        while i < TAPS {
            let v = taps[i] / sum * 32768.0;
            all[place][i] = if v > 32767.0 { 32767 } else { (v + if v < 0.0 { -0.5 } else { 0.5 }) as i16 };
            i += 1;
        }
        place += 1;
    }
    all
}

const fn sin(x: f64) -> f64 {
    let (mut sum, mut term, mut n) = (x, x, 1);
    while n < 14 {
        term *= -x * x / (2 * n * (2 * n + 1)) as f64;
        sum += term;
        n += 1;
    }
    sum
}

/// A piece of the recordings that is being played.
#[derive(Clone, Copy)]
struct Tape {
    clip: Clip,
    /// Where it is, with 16 bits below the point.
    at: u64,
    /// It begins again at its end.
    ring: bool,
    /// Of 1 << 16, how loud now, how much louder with each sample, up to 1 << 16 or down to 0.
    heard: i32,
    fade: i32,
    /// Of the whole piece, in 256ths.
    level: i32,
}

impl Tape {
    const NONE: Tape = Tape { clip: Clip::NONE, at: 0, ring: false, heard: 0, fade: 0, level: 0 };

    /// From a place in the piece on, there in full after `edge` samples.
    fn new(clip: Clip, from: u32, level: i32, edge: u32) -> Self {
        let fade = (1 << 16) / edge.max(1) as i32;
        Self { clip, at: (from as u64) << 16, ring: false, heard: fade, fade, level: ((clip.peak as i64 * level as i64) >> 8) as i32 }
    }

    fn is_over(&self) -> bool {
        self.at >> 16 >= self.clip.len as u64
    }

    /// Adds it to `out`, `speed` samples of 1 << 16 with each.
    fn play(&mut self, speed: u32, out: &mut [i32]) {
        let data = &RECORDINGS[self.clip.from as usize..][..self.clip.len as usize];
        if data.is_empty() || speed == 0 {
            return;
        }
        let whole = speed == 1 << 16;
        for out in out {
            let i = (self.at >> 16) as usize;
            if i >= data.len() {
                return;
            }
            let mut now = UNPACKED[data[i] as usize] as i32;
            if !whole {
                let next = data.get(i + 1).unwrap_or(&data[0]);
                now += ((UNPACKED[*next as usize] as i32 - now) * (self.at as u32 >> 2 & 0x3FFF) as i32) >> 14;
            }
            *out += part(part(now, self.level), self.heard);
            self.heard += self.fade;
            if self.heard >= 1 << 16 {
                (self.heard, self.fade) = (1 << 16, 0);
            } else if self.heard <= 0 {
                *self = Self::NONE;
                return;
            }
            self.at += speed as u64;
            if self.ring && self.is_over() {
                self.at -= (data.len() as u64) << 16;
            }
        }
    }
}

/// One after the other: what was before fades out meanwhile.
#[derive(Clone, Copy)]
struct Player {
    now: Tape,
    before: Tape,
}

impl Player {
    const NONE: Player = Player { now: Tape::NONE, before: Tape::NONE };

    fn change(&mut self, to: Tape, fade: u32) {
        self.before = core::mem::replace(&mut self.now, to);
        self.before.fade = -(1 << 16) / fade as i32;
        // Both together are 1 from the first sample on.
        self.before.heard += self.before.fade;
    }

    fn play(&mut self, speed: u32, out: &mut [i32]) {
        self.now.play(speed, out);
        self.before.play(speed, out);
    }

    fn is_over(&self) -> bool {
        self.now.is_over() && self.before.is_over()
    }
}

/// The step that is heard: which of the seeks, which step of it, and the 256ths of samples until it is over.
#[derive(Clone, Copy, Default)]
struct Step {
    seek: usize,
    number: u32,
    left: Option<u32>,
}

/// One drive as it sounds.
#[derive(Clone)]
struct Voice {
    kind: &'static Kind,
    head: u16,
    disk: Option<usize>,
    steps: Player,
    step: Step,
    motor: Player,
    runs: bool,
    /// Of the motor, up to 1 << 24, if there is no recording of its start or stop.
    speed: i32,
    disks: Player,
    seed: u32,
    /// Samples of the recordings since the last step.
    since: u32,
    /// The last samples of the picture before, and how far between two of them it ended, of 1 << 32.
    last: [i16; TAPS],
    between: u32,
}

impl Voice {
    fn new(doing: &Doing, disk: Option<usize>, place: usize) -> Self {
        let kind = doing.kind;
        let mut voice = Self {
            kind, head: doing.head, disk, steps: Player::NONE, step: Step::default(), motor: Player::NONE, runs: doing.motor, speed: 0, disks: Player::NONE,
            seed: 0x1234_5678 + place as u32, since: u32::MAX >> 1, last: [0; TAPS], between: 0,
        };
        if doing.motor {
            voice.speed = FULL;
            // Not two drives in step.
            voice.motor.now = voice.turning(kind.run.len / DRIVES as u32 * place as u32, 1000);
        }
        voice
    }

    fn turning(&self, from: u32, edge: u32) -> Tape {
        Tape { ring: true, ..Tape::new(self.kind.run, from, self.kind.levels[1] as i32, edge) }
    }

    fn switch_motor(&mut self, on: bool) {
        let level = self.kind.levels[1] as i32;
        self.runs = on;
        match (on, self.kind.up.len > 0, self.kind.down.len > 0) {
            (true, true, _) => {
                self.motor.change(Tape::new(self.kind.up, 0, level, 1), 200);
                self.speed = FULL;
            }
            // The ring gets faster or slower by itself.
            (true, false, _) if self.speed == 0 => self.motor.now = self.turning(0, 1),
            (false, _, true) => self.motor.change(Tape::new(self.kind.down, 0, level, 200), 200),
            _ => {}
        }
    }

    /// Plays the motor. `each`: samples until its speed is looked at again.
    fn run_motor(&mut self, out: &mut [i32]) {
        let (kind, mut out) = (self.kind, out);
        if kind.up.len == 0 {
            let ramp = |ms: u16| (FULL as i64 * 1000 * SLOW as i64 / (ms.max(1) as i64 * RECORDED as i64)) as i32;
            self.speed = if self.runs { (self.speed + ramp(kind.ramp.0)).min(FULL) } else { (self.speed - ramp(kind.ramp.1)).max(0) };
            if self.speed == 0 {
                self.motor = Player::NONE;
                return;
            }
            // Softer, too.
            let (speed, full) = (self.speed >> 8, self.motor.now.level);
            self.motor.now.level = part(full, speed);
            self.motor.play(((1 << 14) + speed - (speed >> 2)) as u32, out);
            self.motor.now.level = full;
            return;
        }
        // From the start into the ring without a seam.
        if self.runs && !self.motor.now.ring {
            let left = (self.motor.now.clip.len as usize).saturating_sub((self.motor.now.at >> 16) as usize);
            if left <= out.len() {
                let start;
                (start, out) = out.split_at_mut(left);
                self.motor.play(1 << 16, start);
                self.motor.now = self.turning(0, 1);
            }
        }
        self.motor.play(1 << 16, out);
    }

    fn strike(&mut self, hit: Hit) {
        let kind = self.kind;
        let any = any(&mut self.seed);
        match hit {
            Hit::Step if !kind.steps.is_empty() => {
                // The next one of the seek that is on, or another one from its beginning.
                let step = &mut self.step;
                let goes_on = step.left.is_some() || self.since < kind.steps[step.seek].step >> 7;
                let all = kind.steps[step.seek].steps;
                if goes_on && all > 1 {
                    // At the end back into its middle, not always to the same step.
                    step.number = if step.number + 1 < all { step.number + 1 } else { 4 + any % (all / 2).max(1) };
                } else {
                    let (which, all) = (any as usize >> 8, kind.steps.len());
                    step.seek = match kind.places as usize {
                        0 => which % all,
                        // Those of the tracks around it, not always the same.
                        places => (self.head as usize * all / places + (which % 4 / 3)).min(all - 1),
                    };
                    step.number = 0;
                }
                let seek = &kind.steps[step.seek];
                step.left = (seek.step > 0).then_some(seek.step);
                // Some a little louder than others, up to 1 dB.
                let level = (kind.levels[0] as i32 * (240 + (any >> 24 & 31) as i32)) >> 8;
                self.steps.change(Tape::new(seek.clip, (step.number * seek.step) >> 8, level, kind.edge as u32), FADE);
            }
            Hit::Step => {}
            Hit::Bump => {
                self.step.left = None;
                self.steps.change(Tape::new(kind.bump, 0, kind.levels[0] as i32, 1), FADE);
            }
            Hit::In => self.disks.change(Tape::new(kind.inwards, 0, kind.levels[2] as i32, 1), FADE),
            Hit::Out => self.disks.change(Tape::new(kind.outwards, 0, kind.levels[2] as i32, 1), FADE),
        }
    }

    /// No step has followed: the last one dies away.
    fn end_step(&mut self) {
        self.step.left = None;
        // After a single one that of any seek will do.
        let seek = if self.step.number == 0 { any(&mut self.seed) as usize % self.kind.steps.len() } else { self.step.seek };
        self.steps.change(Tape::new(self.kind.steps[seek].end, 0, self.kind.levels[0] as i32, FADE), FADE);
    }

    /// One picture of `ticks` with `out.len()` samples, `rate` a second.
    fn play(&mut self, doing: &mut Doing, disk: Option<usize>, ticks: u32, rate: u32, out: &mut [i32]) {
        let kind = self.kind;
        let away = doing.head.abs_diff(self.head) as u32;
        if doing.hits.is_empty() && away > 0 {
            // As many as the drive can do, one after the other from the beginning on.
            let all = (out.len() as u64 * 1_000_000 / rate as u64 / kind.step as u64).max(1) as u32;
            let steps = away.min(all).min(MOST as u32);
            (0..steps).for_each(|i| doing.step((i as u64 * ticks as u64 / steps as u64) as u32));
        }
        if disk != self.disk {
            doing.hits.insert(0, (0, if disk.is_some() { Hit::In } else { Hit::Out }));
        }
        (self.head, self.disk) = (doing.head, disk);
        if doing.motor != self.runs {
            self.switch_motor(doing.motor);
        }
        // As many samples of the recordings as this picture needs, after the last ones of the one before.
        let pace = ((RECORDED as u64) << 32) / rate as u64;
        let end = self.between as u64 + out.len() as u64 * pace;
        let len = (end >> 32) as usize;
        let mut all = vec![0; len];
        let mut hits = doing.hits.iter().map(|(at, hit)| ((*at as u64 * len as u64 / ticks.max(1) as u64) as usize, *hit)).peekable();
        let least = (kind.least as u64 * RECORDED as u64 / 1_000_000) as u32;
        let mut from = 0;
        while from < len {
            while let Some((_, hit)) = hits.next_if(|(at, _)| (*at).min(len - 1) <= from) {
                // Closer together than the mechanics can move they are one.
                if self.since >= least || matches!(hit, Hit::In | Hit::Out) {
                    self.strike(hit);
                    if matches!(hit, Hit::Step | Hit::Bump) {
                        self.since = 0;
                    }
                }
            }
            let mut to = hits.peek().map_or(len, |(at, _)| (*at).min(len - 1)).min((from / SLOW + 1) * SLOW).min(len);
            if let Some(left) = self.step.left {
                // The next one of a seek may come in the same moment: it goes on then. A little later is soon enough.
                let left = left as usize >> 8;
                if left == 0 {
                    self.end_step();
                } else {
                    to = to.min(from + left);
                }
            }
            let part = &mut all[from..to];
            self.steps.play(1 << 16, part);
            self.disks.play(1 << 16, part);
            self.step.left = self.step.left.map(|left| left.saturating_sub((part.len() as u32) << 8));
            self.since = self.since.saturating_add(part.len() as u32);
            from = to;
        }
        if self.speed > 0 || self.runs {
            all.chunks_mut(SLOW).for_each(|part| self.run_motor(part));
        }
        let mut samples = Vec::with_capacity(TAPS + len);
        samples.extend_from_slice(&self.last);
        samples.extend(all.iter().map(|v| (*v).clamp(-32768, 32767) as i16));
        for (i, out) in out.iter_mut().enumerate() {
            let at = self.between as u64 + i as u64 * pace;
            let taps = &BETWEEN[(at as u32 >> (32 - PLACE_BITS)) as usize];
            let Some(around) = samples[(at >> 32) as usize..].first_chunk::<TAPS>() else { break };
            *out = around.iter().zip(taps).map(|(a, b)| *a as i32 * *b as i32).sum::<i32>() >> 15;
        }
        self.between = end as u32;
        self.last.copy_from_slice(&samples[samples.len() - TAPS..]);
        if self.motor.is_over() && !self.runs {
            self.speed = 0;
        }
    }

    fn is_quiet(&self, doing: &Doing, disk: Option<usize>) -> bool {
        let over = self.steps.is_over() && self.disks.is_over() && self.motor.is_over() && self.step.left.is_none() && self.last == [0; TAPS];
        over && !doing.motor && !self.runs && doing.hits.is_empty() && doing.head == self.head && disk == self.disk
    }
}

/// Bent softly to stay below twice `half`.
fn bend(v: i32, half: i32) -> i32 {
    let over = v.abs() - half;
    if over <= 0 { v } else { (half + (over as i64 * half as i64 / (over as i64 + half as i64)) as i32) * v.signum() }
}

/// All drives of a machine.
#[derive(Clone, Default)]
pub struct Mixer {
    level: usize,
    rate: u32,
    /// `None`: there is none, or nobody knows yet what it was doing before.
    voices: [Option<Voice>; DRIVES],
}

impl Mixer {
    /// One of the values of the option.
    pub fn set_level(&mut self, level: usize) {
        self.level = level.min(GAINS.len() - 1);
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    /// The machine isn't where it was.
    pub fn forget(&mut self) {
        self.voices = Default::default();
    }

    /// Adds what is heard of its drives to the sound of the picture that the machine has just made.
    pub fn add(&mut self, machine: &mut dyn Machine, sound: &mut [[i16; 2]]) {
        if self.level == 0 || self.rate == 0 || sound.is_empty() {
            return self.forget();
        }
        let mut doings = Doings::default();
        machine.drives_did(&mut doings);
        let ticks = machine.video().ticks;
        self.mix(&mut doings, |place| machine.disk(place), ticks, sound);
    }

    /// The same with what somebody else knows of the drives, and of the disk in each.
    pub fn mix(&mut self, doings: &mut Doings, disk: impl Fn(usize) -> Option<usize>, ticks: u32, sound: &mut [[i16; 2]]) {
        // More than a second is no picture: a machine in trouble, and what it left of its memory isn't enough for as much again.
        if sound.len() > self.rate as usize {
            return self.forget();
        }
        let several = doings.0.iter().flatten().count() > 1;
        let (gain, half) = (GAINS[self.level], LOUDEST[self.level] / 2);
        let (mut all, mut one) = (Vec::new(), Vec::new());
        for (place, (doing, voice)) in doings.0.iter_mut().zip(&mut self.voices).enumerate() {
            let Some(doing) = doing else {
                *voice = None;
                continue;
            };
            let disk = disk(place);
            let voice = voice.get_or_insert_with(|| {
                // What it did before the first look is over.
                doing.hits.clear();
                Voice::new(doing, disk, place)
            });
            if voice.is_quiet(doing, disk) {
                continue;
            }
            all.resize(sound.len(), [0; 2]);
            one.clear();
            one.resize(sound.len(), 0);
            voice.play(doing, disk, ticks, self.rate, &mut one);
            let [left, right] = if several { PLACES[place] } else { MIDDLE }.map(|side| side * gain);
            all.iter_mut().zip(&one).for_each(|(all, one)| *all = [all[0] + part(*one, left), all[1] + part(*one, right)]);
        }
        for (out, noise) in sound.iter_mut().zip(all) {
            for (out, noise) in out.iter_mut().zip(noise) {
                *out = out.saturating_add(bend(noise, half) as i16);
            }
        }
    }
}

#[cfg(test)]
mod tests;
