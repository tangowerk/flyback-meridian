//! What people hear of a machine's disk drives: motor, steps of the head, a disk that goes in. All of it is calculated, from tones, noise and
//! things that ring when they are hit; there is no recording. One part for all systems: a machine only says what its drives did
//! ([`crate::Machine::drives_did`]), and a kind of drive is a few numbers (`kinds.rs`).
//!
//! It is no part of the emulation: it only adds to the sound, no state knows of it, and after a state was loaded or a stretch without sound it begins
//! anew with what the drives are doing then.

pub mod kinds;

use alloc::vec::Vec;

use crate::{DRIVES, Machine};
use kinds::{Kind, Ring};

/// Of each value of the option `drive-sound`, in 256ths.
const GAINS: [i32; 4] = [0, 420, 900, 2000];
/// No drive tells more of one picture.
const MOST: usize = 64;
/// All drives together stay below this at each of them. Up to half of it nothing is bent.
const LOUDEST: [i32; 4] = [0, 12_000, 17_000, 23_000];
/// States of the filters have so many bits below the point.
const FINE: u32 = 10;
/// The motor's speed and turns are looked at once in so many samples.
const SLOW: usize = 16;
/// What is left of a ring when it is over.
const OVER: i32 = 1 << FINE >> 2;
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

/// A parabola for each half: close enough to a sine. -32768 to 32768.
fn wave(phase: u32) -> i32 {
    let p = phase as i32 >> 16;
    (p * (32768 - p.abs())) >> 13
}

/// The next number of 32 bits, any one but the last.
fn white(seed: &mut u32) -> i32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as i32
}

/// So much further with each sample for so many a second, of the whole circle.
fn pace(hz: u32, rate: u32) -> u32 {
    (((hz as u64) << 32) / rate as u64) as u32
}

/// A filter that rings. What comes out has no constant part.
#[derive(Clone, Copy, Default)]
struct Filter {
    /// 2 pi times its pitch, and what it loses, both per sample and with 16 bits.
    turn: i32,
    loss: i32,
    low: i32,
    band: i32,
    /// What a blow still has for it: within some samples, as nothing hits without yielding a little.
    blow: i32,
}

impl Filter {
    fn tune(&mut self, ring: &Ring, rate: u32) {
        self.turn = (ring.hz as u64 * 411_775 / rate as u64) as i32;
        self.loss = (((2 * 100_000u64) << 16) / (ring.fades as u64 * rate as u64)).min(1 << 16) as i32;
    }

    fn next(&mut self, input: i32) -> i32 {
        self.low += part(self.turn, self.band);
        let now = self.blow >> 3;
        self.blow -= now;
        self.band += part(self.turn, input - self.low) - part(self.loss, self.band) + now;
        self.band
    }

    /// After a blow, without anything else that drives it.
    fn ring(&mut self, out: &mut [i32]) {
        let mut f = *self;
        out.iter_mut().for_each(|out| *out += f.next(0));
        *self = f;
    }

    /// Rests as soon as nothing can be heard: rounding would keep it alive.
    fn rest(&mut self) -> bool {
        let over = self.low.abs() < OVER && self.band.abs() < OVER && self.blow < 8;
        if over {
            (self.low, self.band, self.blow) = (0, 0, 0);
        }
        over
    }
}

/// One drive as it sounds.
#[derive(Clone)]
struct Voice {
    kind: &'static Kind,
    rate: u32,
    head: u16,
    disk: Option<usize>,
    /// Of the motor, 0 to 1 << 24, and what of it is heard already, 1 << 16: it never begins or ends with a jump.
    speed: i32,
    heard: i32,
    turn: u32,
    hum: [u32; 2],
    rush: Filter,
    /// Those of clicks, of bumps, of disks.
    rings: [[Filter; 3]; 3],
    ringing: [bool; 3],
    scratch: i32,
    coil: u8,
    noise: u32,
    /// Samples since the last click.
    since: u32,
}

impl Voice {
    fn new(doing: &Doing, disk: Option<usize>, place: usize) -> Self {
        Self {
            kind: doing.kind, rate: 0, head: doing.head, disk, speed: if doing.motor { 1 << 24 } else { 0 }, heard: 0, turn: (place as u32) << 30, hum: [0; 2],
            rush: Filter::default(), rings: Default::default(), ringing: [false; 3], scratch: 0, coil: 0, noise: 0x1234_5678 + place as u32, since: u32::MAX >> 1,
        }
    }

    fn set_rate(&mut self, rate: u32) {
        if self.rate == rate {
            return;
        }
        self.rate = rate;
        self.rush.tune(&self.kind.rush, rate);
        for (filters, rings) in self.rings.iter_mut().zip([&self.kind.click, &self.kind.bump, &self.kind.clunk]) {
            filters.iter_mut().zip(rings).for_each(|(f, ring)| f.tune(ring, rate));
        }
    }

    fn strike(&mut self, hit: Hit) {
        let kind = self.kind;
        let (which, rings, force) = match hit {
            // The coils of the stepper aren't quite the same: a fast seek growls.
            Hit::Step => (0, &kind.click, [256, 215, 240, 200][self.coil as usize % 4]),
            Hit::Bump => (1, &kind.bump, 256),
            Hit::In => (2, &kind.clunk, 256),
            Hit::Out => (2, &kind.clunk, 128),
        };
        for (f, ring) in self.rings[which].iter_mut().zip(rings) {
            f.blow = (ring.level as i32 * force) << (FINE - 8);
        }
        self.ringing[which] = true;
        if hit == Hit::Step {
            self.coil = self.coil.wrapping_add(1);
            self.scratch = (kind.scratch as i32) << FINE;
        }
    }

    fn run_motor(&mut self, around: i32, pitch: [u32; 2], out: &mut [i32]) {
        let (kind, mut rush, mut noise, [mut low, mut high]) = (self.kind, self.rush, self.noise, self.hum);
        let [first, second] = kind.hum.map(|(_, level)| level as i32);
        for out in out {
            let air = part((white(&mut noise) >> 16) * kind.rush.level as i32, 2 << FINE);
            (low, high) = (low.wrapping_add(pitch[0]), high.wrapping_add(pitch[1]));
            let hum = (wave(low) * first + wave(high) * second) >> (15 - FINE);
            *out += part(part(rush.next(air), around) + hum, self.heard);
        }
        (self.rush, self.noise, self.hum) = (rush, noise, [low, high]);
    }

    /// Adds one picture of `ticks` to `out`.
    fn play(&mut self, doing: &mut Doing, disk: Option<usize>, ticks: u32, out: &mut [i32]) {
        let (kind, rate) = (self.kind, self.rate);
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
        let len = out.len();
        let mut hits = doing.hits.iter().map(|(at, hit)| ((*at as u64 * len as u64 / ticks.max(1) as u64) as usize, *hit)).peekable();
        let least = (kind.least as u64 * rate as u64 / 1_000_000) as u32;
        let ramp = |ms: u16| ((1u64 << 24) * 1000 * SLOW as u64 / (ms.max(1) as u64 * rate as u64)) as i32;
        let (up, down) = (ramp(kind.up), ramp(kind.down));
        let steps = kind.hum.map(|(hz, _)| pace(hz as u32, rate));
        let turn = pace(kind.turns as u32, rate) / 60 * SLOW as u32;
        let last = len.saturating_sub(1);
        let depth = if disk.is_some() { kind.sway as i32 } else { 0 };
        let (mut around, mut pitch) = (0, [0; 2]);
        // From one thing that changes to the next: between them nothing is asked for each sample.
        let mut from = 0;
        while from < len {
            while let Some((_, hit)) = hits.next_if(|(at, _)| (*at).min(last) <= from) {
                // Closer together than the mechanics can move they are one.
                if self.since >= least || matches!(hit, Hit::In | Hit::Out) {
                    self.strike(hit);
                    self.since = 0;
                }
            }
            let to = hits.peek().map_or(len, |(at, _)| (*at).min(last)).min((from / SLOW + 1) * SLOW).min(len);
            let out = &mut out[from..to];
            if self.speed > 0 || doing.motor || self.heard > 0 {
                if from % SLOW == 0 {
                    self.speed = if doing.motor { (self.speed + up).min(1 << 24) } else { (self.speed - down).max(0) };
                    let speed = self.speed >> 8;
                    self.heard += (part(speed, speed) - self.heard) >> 5;
                    if self.speed == 0 && self.heard < 1 << 8 {
                        (self.heard, self.rush.low, self.rush.band) = (0, 0, 0);
                    }
                    self.turn = self.turn.wrapping_add(((turn as u64 * speed as u64) >> 16) as u32);
                    // Not a pure one: a disk is never quite even.
                    let sway = (wave(self.turn) * 3 + wave(self.turn.wrapping_mul(2).wrapping_add(1 << 29))) >> 2;
                    around = (1 << 16) + ((sway * depth) >> 7);
                    pitch = steps.map(|step| ((step as u64 * speed as u64) >> 16) as u32);
                }
                self.run_motor(around, pitch, out);
            }
            for (which, rings) in self.rings.iter_mut().enumerate().filter(|(i, _)| self.ringing[*i]) {
                let [low, middle, high] = rings;
                low.ring(out);
                middle.ring(out);
                if which > 0 || self.scratch <= 0 {
                    high.ring(out);
                    continue;
                }
                for out in &mut *out {
                    *out += high.next(part(white(&mut self.noise) >> 15, self.scratch));
                    self.scratch = (self.scratch - (self.scratch >> 6) - 1).max(0);
                }
            }
            self.since = self.since.saturating_add((to - from) as u32);
            from = to;
        }
        for (rings, ringing) in self.rings.iter_mut().zip(&mut self.ringing) {
            // All of them are asked.
            *ringing &= !rings.iter_mut().fold(true, |over, f| f.rest() & over);
        }
    }

    fn is_quiet(&self, doing: &Doing, disk: Option<usize>) -> bool {
        !doing.motor && self.speed == 0 && self.heard == 0 && self.ringing == [false; 3] && doing.hits.is_empty() && doing.head == self.head && disk == self.disk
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
            voice.set_rate(self.rate);
            voice.play(doing, disk, ticks, &mut one);
            let [left, right] = if several { PLACES[place] } else { MIDDLE }.map(|side| side * gain);
            all.iter_mut().zip(&one).for_each(|(all, one)| *all = [all[0] + part(*one, left), all[1] + part(*one, right)]);
        }
        for (out, noise) in sound.iter_mut().zip(all) {
            for (out, noise) in out.iter_mut().zip(noise) {
                *out = out.saturating_add(bend(noise >> FINE, half) as i16);
            }
        }
    }
}

#[cfg(test)]
mod tests;
