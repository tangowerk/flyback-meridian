//! A drive as WinUAE plays it (driveclick.cpp by James Bagg and Toni Wilen, GPL; written anew here): each step begins the same click anew and cuts what is
//! left of the one before; the motor has a start and then turns, all at the pitch it was recorded with; a disk that went in is heard when it turns first.
//! While the motor and a click are heard together each has half of its loudness.

use super::kinds::{Click, Piece};
use super::{BETWEEN, Doing, PLACE_BITS, Picture, RECORDINGS, TAPS};
use alloc::vec::Vec;

/// Samples a second in its recordings.
pub const RATE: u32 = 44_100;
/// Samples with one scale: two bytes, then so many of 8 bits.
pub const BLOCK: usize = 16;
/// Milliseconds in which a motor that was switched off still turns so fast that it needs no start.
const ROLLS: u64 = 495;
/// `loud` is the recording as it is, `normal` half and `soft` a quarter of it.
const LOWER: [u32; 4] = [0, 2, 1, 0];

impl Piece {
    /// The sample at `at`, with 16 bits (the scale may lead a little beyond them). A ring has no end, all others are silent before and after.
    pub(super) fn at(&self, at: i64, ring: bool) -> i32 {
        let at = if ring { at.rem_euclid(self.len as i64) } else { at };
        if !(0..self.len as i64).contains(&at) {
            return 0;
        }
        let (block, i) = (at as usize / BLOCK, at as usize % BLOCK);
        let block = &RECORDINGS[self.from as usize + block * (BLOCK + 2)..];
        ((u16::from_le_bytes([block[0], block[1]]) as i32 * (block[2 + i] as i8) as i32 + 64) >> 7).clamp(-32768, 32767)
    }
}

/// A piece that is played, and how far it is, with 32 bits below the point.
#[derive(Clone, Copy)]
struct Reel {
    piece: Piece,
    at: u64,
}

impl Reel {
    fn over(piece: Piece) -> Self {
        Self { piece, at: (piece.len as u64) << 32 }
    }

    /// Samples until its end, `pace` of its own with each.
    fn left(&self, pace: u64) -> usize {
        ((self.piece.len as u64) << 32).saturating_sub(self.at).div_ceil(pace) as usize
    }

    /// Adds it to `out`. `samples` is only room for some.
    fn play(&mut self, pace: u64, ring: bool, out: &mut [i32], samples: &mut Vec<i16>) {
        let (first, between) = ((self.at >> 32) as i64, self.at as u32 as u64);
        let most = ((between + out.len() as u64 * pace) >> 32) as i64 + TAPS as i64;
        samples.clear();
        samples.extend((first - 7..first - 7 + most).map(|at| self.piece.at(at, ring) as i16));
        for (i, out) in out.iter_mut().enumerate() {
            let at = between + i as u64 * pace;
            let taps = &BETWEEN[(at as u32 >> (32 - PLACE_BITS)) as usize];
            let Some(around) = samples[(at >> 32) as usize..].first_chunk::<TAPS>() else { break };
            *out += around.iter().zip(taps).map(|(a, b)| *a as i32 * *b as i32).sum::<i32>() >> 15;
        }
        self.at += out.len() as u64 * pace;
        if ring {
            self.at %= (self.piece.len as u64) << 32;
        }
    }
}

/// What the motor is heard with.
#[derive(Clone, Copy, PartialEq)]
enum Motor {
    Off,
    /// The first time since there is another disk.
    Snatches,
    Starts,
    Turns,
}

#[derive(Clone)]
pub struct Voice {
    kind: &'static Click,
    head: u16,
    disk: Option<usize>,
    motor: Motor,
    /// It has turned since the disk went in.
    spun: bool,
    /// Samples since it was switched off.
    rests: u64,
    click: Reel,
    snatch: Reel,
    start: Reel,
    spin: Reel,
}

impl Voice {
    /// `old`: its disk has been in for long.
    pub fn new(kind: &'static Click, doing: &Doing, disk: Option<usize>, old: bool) -> Self {
        let motor = if doing.motor { Motor::Turns } else { Motor::Off };
        let [click, snatch, start] = [kind.click, kind.snatch, kind.start].map(Reel::over);
        Self { kind, head: doing.head, disk, motor, spun: old || doing.motor, rests: u64::MAX >> 11, click, snatch, start, spin: Reel { piece: kind.spin, at: 0 } }
    }

    fn switch_motor(&mut self, on: bool, rate: u32) {
        if !on {
            (self.motor, self.rests) = (Motor::Off, 0);
            return;
        }
        if self.rests * 1000 >= ROLLS * rate as u64 {
            self.start.at = 0;
        }
        self.spin.at = 0;
        self.motor = if self.spun { Motor::Starts } else { Motor::Snatches };
        if !self.spun && self.disk.is_some() && self.snatch.left(1 << 32) == 0 {
            self.snatch.at = 0;
        }
    }

    /// One picture with `len` samples.
    pub fn play(&mut self, doing: &mut Doing, disk: Option<usize>, picture: Picture, len: usize, sum: &mut Sum) {
        doing.follow(self.head, picture.ticks, len as u64 * 1_000_000 / picture.rate as u64, self.kind.step);
        self.head = doing.head;
        if disk != self.disk {
            (self.disk, self.spun) = (disk, false);
        }
        if doing.motor != (self.motor != Motor::Off) {
            self.switch_motor(doing.motor, picture.rate);
        }
        let pace = ((RATE as u64) << 32) / picture.rate as u64;
        let mut hits = doing.places(picture.ticks, len).peekable();
        let mut from = 0;
        while from < len {
            while hits.next_if(|(at, _)| *at <= from).is_some() {
                self.click.at = 0;
            }
            if self.motor == Motor::Snatches && self.snatch.left(pace) == 0 {
                (self.motor, self.spun, self.start) = (Motor::Turns, true, Reel::over(self.start.piece));
            } else if self.motor == Motor::Starts && self.start.left(pace) == 0 {
                self.motor = Motor::Turns;
            }
            // Until something begins or ends.
            let mut to = hits.peek().map_or(len, |(at, _)| *at);
            let clicks = self.click.left(pace);
            if clicks > 0 {
                to = to.min(from + clicks);
            }
            let motor = match self.motor {
                Motor::Off => None,
                Motor::Snatches => Some(&mut self.snatch),
                Motor::Starts => Some(&mut self.start),
                Motor::Turns => Some(&mut self.spin),
            };
            let ring = self.motor == Motor::Turns;
            if let Some(reel) = &motor && !ring {
                to = to.min(from + reel.left(pace));
            }
            let heard = motor.is_some() as u32 + (clicks > 0) as u32;
            if heard > 0 {
                sum.begin(len);
                sum.one.clear();
                sum.one.resize(to - from, 0);
                if let Some(reel) = motor {
                    reel.play(pace, ring, &mut sum.one, &mut sum.samples);
                }
                if clicks > 0 {
                    self.click.play(pace, false, &mut sum.one, &mut sum.samples);
                }
                for ((all, drives), one) in sum.all[from..to].iter_mut().zip(&sum.one) {
                    *all += one >> (heard - 1);
                    *drives += 1;
                }
            }
            from = to;
        }
        self.rests = self.rests.saturating_add(len as u64).min(u64::MAX >> 11);
    }
}

/// All drives of this kind together: the mean of those that are heard.
#[derive(Default)]
pub struct Sum {
    all: Vec<(i32, i32)>,
    one: Vec<i32>,
    samples: Vec<i16>,
}

impl Sum {
    fn begin(&mut self, len: usize) {
        self.all.resize(len, (0, 0));
    }

    pub fn add(self, picture: Picture, sound: &mut [[i16; 2]]) {
        for (out, (noise, drives)) in sound.iter_mut().zip(self.all) {
            let noise = (noise / drives.max(1)) >> LOWER[picture.level];
            *out = out.map(|out| (out as i32 + noise).clamp(-32768, 32767) as i16);
        }
    }
}
