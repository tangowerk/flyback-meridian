//! What people hear of a machine's disk drives: motor, steps of the head, a disk that goes in. All of it is recorded from real drives
//! (`recorded.bin`, whose sources and licenses are in SOURCES.md). One part for all systems: a machine only says what its drives did
//! ([`crate::Machine::drives_did`]) and which kind they are (`kinds.rs`).
//!
//! It is no part of the emulation: it only adds to the sound, no state knows of it, and after a state was loaded or a stretch without sound it begins
//! anew with what the drives are doing then.
//!
//! # How to add a recording
//!
//! 1. Its license has to fit the GPL-3.0. Source, author and license go into SOURCES.md.
//! 2. `tools/drives/make.py` cuts it and writes recorded.bin and the places in it, recorded.rs.
//! 3. A static in kinds.rs names the pieces. There are two ways to play them: `click.rs` has one click, begun anew with each step, and a motor with a
//!    start, as WinUAE does it; `strike.rs` has steps of several places, a head that is driven against its stop, and a motor that also stops.
//!
//! A new system takes one of the kinds there are, if the drive was alike.

mod click;
pub mod kinds;
mod recorded;
mod strike;

use crate::{DRIVES, Machine};
use alloc::vec::Vec;
use kinds::Kind;

static RECORDINGS: &[u8] = include_bytes!("recorded.bin");

/// No drive tells more of one picture.
const MOST: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Step,
    /// Against the stop.
    Bump,
}

/// One drive in one picture.
#[derive(Clone)]
pub struct Doing {
    kind: &'static Kind,
    pub motor: bool,
    pub head: u16,
    pub hits: Vec<(u32, Hit)>,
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

    /// Steps of a drive that only says where its head is: as many from `head` as it can do in `us`, `every` so many, one after the other from the
    /// beginning on.
    fn follow(&mut self, head: u16, ticks: u32, us: u64, every: u32) {
        let away = self.head.abs_diff(head) as u32;
        if self.hits.is_empty() && away > 0 {
            let steps = away.min((us / every as u64).max(1) as u32).min(MOST as u32);
            (0..steps).for_each(|i| self.step((i as u64 * ticks as u64 / steps as u64) as u32));
        }
    }

    /// The steps and bumps, at which of the `len` samples of the picture.
    fn places(&self, ticks: u32, len: usize) -> impl Iterator<Item = (usize, Hit)> {
        self.hits.iter().map(move |(at, hit)| (((*at as u64 * len as u64 / ticks.max(1) as u64) as usize).min(len.saturating_sub(1)), *hit))
    }
}

/// What all drives of a machine did in one picture.
#[derive(Clone, Default)]
pub struct Doings(pub [Option<Doing>; DRIVES]);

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

/// From the rate of the recordings to any higher one: for each of 128 places between two samples what the 16 around it count.
pub(crate) static BETWEEN: [[i16; TAPS]; 1 << PLACE_BITS] = between();
pub(crate) const TAPS: usize = 16;
pub(crate) const PLACE_BITS: u32 = 7;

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

/// The picture that is to be made.
#[derive(Clone, Copy)]
struct Picture {
    ticks: u32,
    rate: u32,
    level: usize,
}

#[derive(Clone)]
enum Voice {
    Click(click::Voice),
    Strike(strike::Voice),
}

/// All drives of a machine.
#[derive(Clone, Default)]
pub struct Mixer {
    level: usize,
    rate: u32,
    /// `None`: there is none, or nobody knows yet what it was doing before.
    voices: [Option<Voice>; DRIVES],
    /// The machine has run before: its disks have been in for long.
    old: bool,
}

impl Mixer {
    /// One of [`luneo_beam_systems::DRIVE_SOUNDS`].
    pub fn set_level(&mut self, level: usize) {
        self.level = level.min(luneo_beam_systems::DRIVE_SOUNDS.len() - 1);
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    /// The machine isn't where it was.
    pub fn forget(&mut self) {
        self.voices = Default::default();
        self.old = true;
    }

    /// Adds what is heard of its drives to the sound of the picture that the machine has just made.
    pub fn add(&mut self, machine: &mut dyn Machine, sound: &mut [[i16; 2]]) {
        if self.level == 0 || self.rate == 0 || sound.is_empty() {
            // Without a rate it is only being started, and its first disk isn't in for long after it.
            let old = self.old || self.rate > 0;
            self.forget();
            self.old = old;
            return;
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
        let picture = Picture { ticks, rate: self.rate, level: self.level };
        let (mut clicks, mut strikes) = (click::Sum::default(), strike::Sum::default());
        for (place, (doing, voice)) in doings.0.iter_mut().zip(&mut self.voices).enumerate() {
            let Some(doing) = doing else {
                *voice = None;
                continue;
            };
            let disk = disk(place);
            let voice = voice.get_or_insert_with(|| {
                // What it did before the first look is over.
                doing.hits.clear();
                match doing.kind {
                    Kind::Click(parts) => Voice::Click(click::Voice::new(parts, doing, disk, self.old)),
                    Kind::Strike(parts) => Voice::Strike(strike::Voice::new(parts, doing, place)),
                }
            });
            match voice {
                Voice::Click(voice) => voice.play(doing, disk, picture, sound.len(), &mut clicks),
                Voice::Strike(voice) => voice.play(doing, picture, sound.len(), &mut strikes),
            }
        }
        clicks.add(picture, sound);
        strikes.add(picture, sound);
    }
}

#[cfg(test)]
mod tests;
