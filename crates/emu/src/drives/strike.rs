//! A drive whose head is heard by strikes: another one from the outer to the inner tracks, none quite like the one before, and one against the stop.

use super::kinds::{Clip, Strike};
use super::{BETWEEN, DRIVES, Doing, Hit, PLACE_BITS, Picture, RECORDINGS, TAPS, part};
use alloc::{vec, vec::Vec};

/// Samples a second in its recordings.
pub const RATE: u32 = 22_050;
/// Of each of `DRIVE_SOUNDS`, in 256ths.
const GAINS: [i32; 4] = [0, 420, 900, 2000];
/// All drives together stay below this at each of them. Up to half of it nothing is bent.
const LOUDEST: [i32; 4] = [0, 12_000, 17_000, 23_000];
/// Samples in which one piece of a recording gives way to another.
const FADE: u32 = 24;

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

/// A piece of the recordings that is being played.
#[derive(Clone, Copy)]
struct Tape {
    clip: Clip,
    /// Where it is.
    at: usize,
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
        Self { clip, at: from as usize, ring: false, heard: fade, fade, level: ((clip.peak as i64 * level as i64) >> 8) as i32 }
    }

    fn is_over(&self) -> bool {
        self.at >= self.clip.len as usize
    }

    /// Adds it to `out`.
    fn play(&mut self, out: &mut [i32]) {
        let data = &RECORDINGS[self.clip.from as usize..][..self.clip.len as usize];
        for out in out {
            let Some(now) = data.get(self.at) else { return };
            *out += part(part(UNPACKED[*now as usize] as i32, self.level), self.heard);
            self.heard += self.fade;
            if self.heard >= 1 << 16 {
                (self.heard, self.fade) = (1 << 16, 0);
            } else if self.heard <= 0 {
                *self = Self::NONE;
                return;
            }
            self.at += 1;
            if self.ring && self.is_over() {
                self.at = 0;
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

    fn play(&mut self, out: &mut [i32]) {
        self.now.play(out);
        self.before.play(out);
    }

    fn is_over(&self) -> bool {
        self.now.is_over() && self.before.is_over()
    }
}

/// One drive as it sounds.
#[derive(Clone)]
pub struct Voice {
    kind: &'static Strike,
    head: u16,
    steps: Player,
    motor: Player,
    runs: bool,
    seed: u32,
    /// Samples of the recordings since the last step.
    since: u32,
    /// The last samples of the picture before, and how far between two of them it ended, of 1 << 32.
    last: [i16; TAPS],
    between: u32,
}

impl Voice {
    pub fn new(kind: &'static Strike, doing: &Doing, place: usize) -> Self {
        let mut voice = Self { kind, head: doing.head, steps: Player::NONE, motor: Player::NONE, runs: doing.motor, seed: 0x1234_5678 + place as u32, since: u32::MAX >> 1, last: [0; TAPS], between: 0 };
        if doing.motor {
            // Not two drives in step.
            voice.motor.now = voice.turning(kind.run.len / DRIVES as u32 * place as u32, 1000);
        }
        voice
    }

    fn turning(&self, from: u32, edge: u32) -> Tape {
        Tape { ring: true, ..Tape::new(self.kind.run, from, self.kind.levels[1], edge) }
    }

    /// Plays the motor; from its start into the ring without a seam.
    fn run_motor(&mut self, mut out: &mut [i32]) {
        if self.runs && !self.motor.now.ring {
            let left = self.motor.now.clip.len as usize - self.motor.now.at;
            if left <= out.len() {
                let start;
                (start, out) = out.split_at_mut(left);
                self.motor.play(start);
                self.motor.now = self.turning(0, 1);
            }
        }
        self.motor.play(out);
    }

    fn strike(&mut self, hit: Hit) {
        let (kind, any) = (self.kind, any(&mut self.seed));
        let tape = match hit {
            Hit::Step => {
                // Those of the tracks around it, not always the same.
                let all = kind.steps.len();
                let step = (self.head as usize * all / kind.places as usize + ((any as usize >> 8) % 4 / 3)).min(all - 1);
                // Some a little louder than others, up to 1 dB.
                Tape::new(kind.steps[step], 0, (kind.levels[0] * (240 + (any >> 24 & 31) as i32)) >> 8, 2)
            }
            Hit::Bump => Tape::new(kind.bump, 0, kind.levels[0], 1),
        };
        self.steps.change(tape, FADE);
    }

    /// One picture with `len` samples.
    pub fn play(&mut self, doing: &mut Doing, picture: Picture, len: usize, sum: &mut Sum) {
        let kind = self.kind;
        doing.follow(self.head, picture.ticks, len as u64 * 1_000_000 / picture.rate as u64, kind.step);
        self.head = doing.head;
        if doing.motor != self.runs {
            self.runs = doing.motor;
            let (clip, edge) = if self.runs { (kind.up, 1) } else { (kind.down, 200) };
            self.motor.change(Tape::new(clip, 0, kind.levels[1], edge), 200);
        }
        if doing.hits.is_empty() && !self.runs && self.steps.is_over() && self.motor.is_over() && self.last == [0; TAPS] {
            return;
        }
        // As many samples of the recordings as this picture needs, after the last ones of the one before.
        let pace = ((RATE as u64) << 32) / picture.rate as u64;
        let end = self.between as u64 + len as u64 * pace;
        let all = (end >> 32) as usize;
        let mut hits = doing.places(picture.ticks, all).peekable();
        let least = (kind.least as u64 * RATE as u64 / 1_000_000) as u32;
        let (mut made, mut from) = (vec![0; all], 0);
        while from < all {
            while let Some((_, hit)) = hits.next_if(|(at, _)| *at <= from) {
                // Closer together than the mechanics can move they are one.
                if self.since >= least {
                    self.strike(hit);
                    self.since = 0;
                }
            }
            let to = hits.peek().map_or(all, |(at, _)| *at);
            self.steps.play(&mut made[from..to]);
            self.since = self.since.saturating_add((to - from) as u32);
            from = to;
        }
        self.run_motor(&mut made);
        let mut samples = Vec::with_capacity(TAPS + all);
        samples.extend_from_slice(&self.last);
        samples.extend(made.iter().map(|v| (*v).clamp(-32768, 32767) as i16));
        sum.0.resize(len, 0);
        for (i, out) in sum.0.iter_mut().enumerate() {
            let at = self.between as u64 + i as u64 * pace;
            let taps = &BETWEEN[(at as u32 >> (32 - PLACE_BITS)) as usize];
            let Some(around) = samples[(at >> 32) as usize..].first_chunk::<TAPS>() else { break };
            *out += part(around.iter().zip(taps).map(|(a, b)| *a as i32 * *b as i32).sum::<i32>() >> 15, 256 * GAINS[picture.level]);
        }
        self.between = end as u32;
        self.last.copy_from_slice(&samples[samples.len() - TAPS..]);
    }
}

/// All drives of this kind together.
#[derive(Default)]
pub struct Sum(Vec<i32>);

impl Sum {
    pub fn add(self, picture: Picture, sound: &mut [[i16; 2]]) {
        let half = LOUDEST[picture.level] / 2;
        for (out, noise) in sound.iter_mut().zip(self.0) {
            *out = out.map(|out| out.saturating_add(bend(noise, half) as i16));
        }
    }
}

/// Bent softly to stay below twice `half`.
fn bend(v: i32, half: i32) -> i32 {
    let over = v.abs() - half;
    if over <= 0 { v } else { (half + (over as i64 * half as i64 / (over as i64 + half as i64)) as i32) * v.signum() }
}
