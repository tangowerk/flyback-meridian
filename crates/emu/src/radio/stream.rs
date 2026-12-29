//! From the bytes of a station to sound: they wait here, so that a line that stalls isn't heard at once.

use alloc::{boxed::Box, string::String, vec, vec::Vec};

use luneo_beam_web::Icy;
use nanomp3_core::{Decoder, MAX_SAMPLES_PER_FRAME};

use crate::drives::{BETWEEN, PLACE_BITS, TAPS};

/// Bytes that wait at most: 16 s of 192 kbit/s.
pub const LIMIT: usize = 384 << 10;
/// Seconds that have to be there before it begins, and once it has run dry.
const START: f32 = 2.0;
const AGAIN: f32 = 4.0;
/// With less than this it plays a thousandth slower, which nobody hears: the clocks of a station and of this device are never quite the same.
const LOW: f32 = 3.0;
/// A frame is only taken for one if the next ones are there, too.
const AHEAD: usize = 4 << 10;
/// Bytes without any sound in them: that is something else.
const JUNK: usize = 256 << 10;

pub struct Stream {
    decoder: Box<Decoder>,
    icy: Option<Icy>,
    coded: Vec<u8>,
    /// What is used up of it.
    used: usize,
    /// At the station's own rate; `at` and `part` (of 1 with 32 bits) are where it is.
    pcm: Vec<[f32; 2]>,
    at: usize,
    part: u32,
    pub hz: u32,
    /// On average.
    pub kbits: f32,
    junk: usize,
    /// It is heard. If not it waits until there is enough.
    pub plays: bool,
    /// How far it is faded in.
    open: f32,
    /// How often it ran dry.
    pub gaps: u32,
}

impl Default for Stream {
    fn default() -> Self {
        // The filter looks at what was before, too.
        Self { decoder: Box::new(Decoder::new()), icy: None, coded: Vec::new(), used: 0, pcm: vec![[0.0; 2]; TAPS], at: TAPS / 2, part: 0, hz: 0, kbits: 0.0, junk: 0, plays: false, open: 0.0, gaps: 0 }
    }
}

impl Stream {
    /// A new line to the same station: what is here is still played.
    pub fn connected(&mut self, metaint: Option<&str>) {
        self.icy = Icy::new(metaint);
    }

    pub fn has_room(&self) -> bool {
        self.coded.len() - self.used < LIMIT
    }

    /// The title, if there is another one.
    pub fn add(&mut self, data: &[u8]) -> Option<String> {
        if self.used > LIMIT / 4 {
            self.coded.drain(..self.used);
            self.used = 0;
        }
        match &mut self.icy {
            Some(icy) => icy.feed(data, &mut self.coded),
            None => {
                self.coded.extend_from_slice(data);
                None
            }
        }
    }

    pub fn seconds(&self) -> f32 {
        let kbits = if self.kbits > 0.0 { self.kbits } else { 128.0 };
        (self.coded.len() - self.used) as f32 / (kbits * 125.0) + if self.hz > 0 { self.pcm.len().saturating_sub(self.at) as f32 / self.hz as f32 } else { 0.0 }
    }

    /// Whatever comes, it isn't MP3.
    pub fn is_junk(&self) -> bool {
        self.junk > JUNK
    }

    /// One frame more. False: there is none.
    fn decode(&mut self, last: bool) -> bool {
        let mut frame = [0.0f32; MAX_SAMPLES_PER_FRAME];
        for _ in 0..6 {
            let coded = &self.coded[self.used..];
            if coded.is_empty() || !last && coded.len() < AHEAD {
                return false;
            }
            let (used, done) = self.decoder.decode(&coded[..coded.len().min(4 * AHEAD)], &mut frame);
            self.used += used.clamp(1, coded.len());
            let Ok(info) = done else {
                // Whatever it begins with, the frames after it may be good.
                self.junk = self.junk.saturating_add(used);
                continue;
            };
            if info.samples_produced == 0 || !(8000..=48_000).contains(&info.sample_rate) {
                continue;
            }
            self.junk = 0;
            self.hz = info.sample_rate;
            let now = info.bitrate as f32;
            self.kbits = if self.kbits == 0.0 { now } else { self.kbits + (now - self.kbits) * 0.02 };
            let channels = info.channels.num() as usize;
            let sound = &frame[..(info.samples_produced * channels).min(frame.len())];
            // Nobody knows what comes out of damaged ones.
            let good = |s: f32| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            self.pcm.extend(sound.chunks_exact(channels).map(|s| [good(s[0]), good(s[channels - 1])]));
            return true;
        }
        false
    }

    /// The next piece at this rate, or silence. `last`: nothing more will come.
    pub fn play(&mut self, out: &mut [[f32; 2]], rate: u32, last: bool) {
        out.fill([0.0; 2]);
        if !self.plays {
            let enough = if self.gaps > 0 { AGAIN } else { START };
            if self.seconds() < enough && self.has_room() && !(last && self.coded.len() > self.used) {
                return;
            }
            (self.plays, self.open) = (true, 0.0);
        }
        if self.hz == 0 && !self.decode(last) {
            // Its beginning may take some looks.
            self.plays = self.hz > 0 || self.coded.len() - self.used > AHEAD;
            return;
        }
        let slow = if !last && self.seconds() < LOW { 0.999 } else { 1.0 };
        let step = (self.hz as f64 / rate.max(1) as f64 * slow * 4_294_967_296.0) as u64;
        let end = self.at + ((self.part as u64 + step * out.len() as u64) >> 32) as usize + TAPS / 2 + 1;
        while self.pcm.len() < end && self.decode(last) {}
        // So many samples are left of it, if it isn't enough.
        let whole = self.pcm.len() >= end;
        let left = if whole { out.len() } else { ((self.pcm.len().saturating_sub(self.at + TAPS / 2 + 1) as u64) << 32).checked_div(step).unwrap_or(0) as usize }.min(out.len());
        for (i, out) in out[..left].iter_mut().enumerate() {
            let near = &self.pcm[self.at + 1 - TAPS / 2..][..TAPS];
            // Between two rows of the table.
            let row = (self.part >> (32 - PLACE_BITS)) as usize;
            let between = (self.part << PLACE_BITS) as f32 / 4_294_967_296.0;
            let sum = |row: &[i16; TAPS]| near.iter().zip(row).fold([0.0f32; 2], |[l, r], (s, t)| [l + s[0] * *t as f32, r + s[1] * *t as f32]);
            let first = sum(&BETWEEN[row]);
            // The row after the last one is the first, a sample later.
            let second = match BETWEEN.get(row + 1) {
                Some(next) => sum(next),
                None => near[TAPS / 2].map(|s| s * 32767.0),
            };
            self.open = if whole { (self.open + 0.002).min(1.0) } else { self.open.min((left - i) as f32 / left as f32) };
            for (c, out) in out.iter_mut().enumerate() {
                *out = (first[c] + (second[c] - first[c]) * between) / 32768.0 * self.open;
            }
            let next = self.part as u64 + step;
            self.part = next as u32;
            self.at += (next >> 32) as usize;
        }
        if !whole {
            self.plays = false;
            self.gaps += !last as u32;
        }
        if self.at > 8192 {
            self.pcm.drain(..self.at - TAPS / 2);
            self.at = TAPS / 2;
        }
    }
}
