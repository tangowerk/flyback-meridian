//! What is heard of the [`Event`]s. It has a time of its own that never stops: while the machine waits for the card, notes go on. It needs nothing of
//! the machine, so another processor can do it.

use alloc::{sync::Arc, vec::Vec};

use luneo_beam_opl3::{Opl3, RATE};
use luneo_beam_pc486::kept;

use crate::sound::{CHIP, Event, Events, LEVEL, MUSIC, SPEAKER, VOICE};

const SECOND: u64 = 1_000_000_000;
/// Later than it happened: the machine notices only every 200 µs what was played by DMA.
const LATE: u64 = 250_000;
/// Samples of the chip that one of ours is made of, and how finely their distance is divided.
const TAPS: usize = 16;
const PARTS: usize = 256;
/// Volume: 1.0.
const ONE: i32 = 1 << 12;
/// How loud each of them is at most, so that all together seldom are too loud.
const LOUDEST: [f32; 2] = [0.75, 1.25];
const SPEAKER_LOUD: i32 = 5000;

/// From the chip's samples to ours, for one rate.
struct Filter {
    rate: u32,
    taps: Vec<[i16; TAPS]>,
}

impl Filter {
    fn new(rate: u32) -> Self {
        // A little below the lower half of both.
        let cut = 0.93 * rate.min(RATE) as f32 / RATE as f32;
        let pi = core::f32::consts::PI;
        let taps = (0..PARTS).map(|part| {
            let mut taps = [0f32; TAPS];
            for (i, tap) in taps.iter_mut().enumerate() {
                let x = i as f32 - (TAPS / 2 - 1) as f32 - part as f32 / PARTS as f32;
                let wave = if x == 0.0 { cut } else { libm::sinf(pi * x * cut) / (pi * x) };
                let y = pi * x / (TAPS / 2) as f32;
                *tap = wave * (0.42 + 0.5 * libm::cosf(y) + 0.08 * libm::cosf(2.0 * y));
            }
            let sum: f32 = taps.iter().sum();
            taps.map(|t| libm::roundf(t / sum * 16384.0) as i16)
        });
        Self { rate, taps: taps.collect() }
    }
}

#[derive(Clone)]
pub struct Voice {
    chip: Opl3,
    /// Still to come, in our time: ns.
    events: Events,
    now: u64,
    /// When the next sample of the chip begins, and what is left of the division.
    next: u64,
    rest: u64,
    level: [i32; 2],
    volumes: [[i32; 2]; 2],
    /// The speaker: what it does, since or until when, and how long a round is.
    wave: u8,
    since: i64,
    length: u32,
    /// The last samples of the chip, and where the next one goes.
    old: [[i32; 2]; TAPS],
    at: u8,
    /// What doesn't move isn't heard: that much goes away, in 1/4096.
    still: [i32; 2],
    filter: Option<Arc<Filter>>,
}

kept!(Voice { chip events now next rest level volumes wave since length old at still; filter });

/// 0 to 62, in steps of 2 dB.
fn volume(n: u32, loudest: f32) -> i32 {
    if n <= 31 { 0 } else { (libm::powf(10.0, (n.min(62) as f32 - 62.0) / 10.0) * loudest * ONE as f32) as i32 }
}

impl Default for Voice {
    fn default() -> Self {
        Self::new()
    }
}

impl Voice {
    pub fn new() -> Self {
        Self {
            chip: Opl3::new(), events: Events::default(), now: 0, next: 0, rest: 0, level: [0; 2], volumes: LOUDEST.map(|l| [volume(62, l); 2]), wave: 0, since: 0, length: 0, old: [[0; 2]; TAPS], at: 0,
            still: [0; 2], filter: None,
        }
    }

    /// What has happened since the machine had counted `from` instructions, `speed` a second. It is heard from now on.
    pub fn hear(&mut self, events: &mut Vec<Event>, from: u64, speed: u64) {
        let ns = |n: i64| (n as i128 * SECOND as i128 / speed as i128) as i64;
        for e in events.drain(..) {
            let at = (self.now + LATE).saturating_add_signed(ns(e.at as i64 - from as i64));
            let e = match e.kind & 15 {
                SPEAKER => Event { at, a: ns(e.a as i32 as i64) as i32 as u32, b: ns(e.b as i64) as u32, ..e },
                _ => Event { at, ..e },
            };
            self.events.0.push(e);
        }
        self.events.0.sort_by_key(|e| e.at);
    }

    /// What was read from a state can't take for ever.
    pub(crate) fn is_possible(&self) -> bool {
        let near = |at: u64| at.abs_diff(self.now) < SECOND;
        self.now < 1 << 62 && near(self.next) && self.rest < RATE as u64 && self.at < TAPS as u8 && self.events.0.iter().all(|e| near(e.at)) && self.since.unsigned_abs() < 1 << 62
    }

    fn obey(&mut self, e: Event) {
        match e.kind & 15 {
            CHIP => self.chip.write(e.a as u16, e.b as u8),
            LEVEL => self.level = [e.a as u16 as i16 as i32, e.b as u16 as i16 as i32],
            VOICE => self.volumes[0] = [e.a, e.b].map(|n| volume(n, LOUDEST[0])),
            MUSIC => self.volumes[1] = [e.a, e.b].map(|n| volume(n, LOUDEST[1])),
            _ => (self.wave, self.since, self.length) = (e.kind >> 4, e.at as i64 + e.a as i32 as i64, e.b),
        }
    }

    /// For how much of this time the speaker is up, in ns.
    fn up(&self, from: u64, to: u64) -> u64 {
        match self.wave {
            0 => 0,
            1 => to - from,
            // Nobody hears that, only its middle.
            2 if self.length < 40_000 => (to - from) / 2,
            2 => {
                let (length, half) = (self.length as i64, self.length.div_ceil(2) as i64);
                // Up since the beginning of the wave, until then.
                let sum = |t: u64| {
                    let t = t as i64 - self.since;
                    t.div_euclid(length) * half + t.rem_euclid(length).min(half)
                };
                (sum(to) - sum(from)) as u64
            }
            _ => to.saturating_sub((self.since.max(0) as u64).max(from)),
        }
    }

    /// The next sample of the chip with all else in the same time.
    fn step(&mut self, heard: &mut usize) {
        let from = self.next;
        self.rest += SECOND;
        let to = from + self.rest / RATE as u64;
        self.rest %= RATE as u64;
        self.next = to;
        let (mut now, mut sum, mut up) = (from, [0i64; 2], 0);
        loop {
            let e = self.events.0.get(*heard).copied().filter(|e| e.at < to);
            let until = e.map_or(to, |e| e.at.max(now));
            (0..2).for_each(|i| sum[i] += self.level[i] as i64 * (until - now) as i64);
            up += self.up(now, until);
            now = until;
            let Some(e) = e else { break };
            self.obey(e);
            *heard += 1;
        }
        let long = (to - from) as i64;
        let music = self.chip.sample();
        for i in 0..2 {
            let all = (sum[i] / long) as i32 * self.volumes[0][i] / ONE + music[i] as i32 * self.volumes[1][i] / ONE + (up as i64 * SPEAKER_LOUD as i64 / long) as i32;
            // Some 4 Hz.
            self.still[i] += ((all << 12) - self.still[i]) >> 11;
            self.old[self.at as usize][i] = all - (self.still[i] >> 12);
        }
        self.at = (self.at + 1) % TAPS as u8;
    }

    /// The next `time` ns, `rate` samples a second. `first`: how many samples there were in this second, `gone`: ns of it.
    pub fn sound(&mut self, time: u64, rate: u32, first: u64, gone: u64, out: &mut [[i16; 2]]) {
        if !self.filter.as_ref().is_some_and(|f| f.rate == rate) {
            self.filter = Some(Arc::new(Filter::new(rate)));
        }
        let filter = self.filter.clone().expect("made just now");
        let mut heard = 0;
        for (i, out) in (first + 1..).zip(out) {
            let at = self.now + (i * SECOND / rate as u64).saturating_sub(gone);
            while self.next <= at {
                self.step(&mut heard);
            }
            // The last one ends at `next`: this one lies as far before it, in the middle of those that are there.
            let part = ((self.next - at) * RATE as u64 * PARTS as u64 / SECOND) as usize;
            let taps = &filter.taps[(PARTS - 1).saturating_sub(part)];
            let mut sum = [0i32; 2];
            for (tap, old) in taps.iter().zip((0..TAPS).map(|n| self.old[(self.at as usize + n) % TAPS])) {
                (0..2).for_each(|i| sum[i] += (*tap as i32 * (old[i] >> 2)) >> 4);
            }
            *out = sum.map(|s| (s >> 8).clamp(i16::MIN as i32, i16::MAX as i32) as i16);
        }
        self.events.0.drain(..heard);
        self.now += time;
    }

    /// The same without a sound: only what is still true afterwards.
    pub fn skip(&mut self, time: u64) {
        self.now += time;
        let heard = self.events.0.iter().take_while(|e| e.at < self.now).count();
        for i in 0..heard {
            self.obey(self.events.0[i]);
        }
        self.events.0.drain(..heard);
        self.next = self.next.max(self.now);
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::dma::Dma;
    use crate::interrupts::Interrupts;
    use crate::sound::Sound;
    use crate::timer::{Timer, Wave};

    /// Instructions for a tick of the timer, and for a second.
    const TICK: u64 = 46;
    const SPEED: u64 = TICK * crate::timer::RATE as u64;
    const PERIOD: u64 = 16_683_333;

    /// Pictures of sound; `step` is what the machine does in the time from .. to.
    fn play(sound: &mut Sound, pictures: u64, mut step: impl FnMut(&mut Sound, u64, u64)) -> Vec<[i16; 2]> {
        let (mut voice, mut all, mut time) = (Voice::new(), Vec::new(), 0);
        for n in 0..pictures {
            let at = |n: u64| n * PERIOD * SPEED / SECOND;
            let samples = |t: u64| t * 48_000 / SECOND;
            let before = all.len();
            all.resize(before + (samples(time + PERIOD) - samples(time)) as usize, [0; 2]);
            voice.sound(PERIOD, 48_000, samples(time), time, &mut all[before..]);
            time = (time + PERIOD) % SECOND;
            step(sound, at(n), at(n + 1));
            voice.hear(&mut sound.events.0, at(n), SPEED);
        }
        all
    }

    /// How much of it is a sine of this frequency, and how much the rest: amplitude and dB.
    fn sine(all: &[[i16; 2]], side: usize, frequency: f64) -> (f64, f64) {
        let part = &all[all.len() / 2..];
        let (mut s, mut c, mut power) = (0.0, 0.0, 0.0);
        for (i, v) in part.iter().enumerate() {
            let (v, x) = (v[side] as f64, i as f64 * frequency / 48_000.0 * core::f64::consts::TAU);
            (s, c, power) = (s + v * libm::sin(x), c + v * libm::cos(x), power + v * v);
        }
        let n = part.len() as f64;
        let good = (s * s + c * c) * 2.0 / (n * n);
        (libm::sqrt(good * 2.0), 10.0 * libm::log10(good / (power / n - good).max(1e-9)))
    }

    #[test]
    fn a_ring_in_memory_is_heard_and_interrupts() {
        let mut mem = vec![0u8; 0x2_0000];
        // 100 rounds of a sine in 2000 bytes: 1102.5 Hz at 22050.
        (0..2000).for_each(|i| mem[0x1_2000 + i] = (128.0 + 100.0 * libm::sin(i as f64 / 20.0 * core::f64::consts::TAU)) as u8);
        let (mut sound, mut dma, mut interrupts) = (Sound::new(SPEED), Dma::default(), Interrupts::default());
        for (port, v) in [(0x0A, 5), (0x0C, 0), (0x0B, 0x59), (2, 0), (2, 0x20), (3, 0xCF), (3, 7), (0x83, 1), (0x0A, 1)] {
            dma.write(port, v);
        }
        for v in [0x41, 0x56, 0x22, 0x48, 0xE7, 3, 0x1C] {
            sound.write(0x22C, v, 0);
        }
        let mut asked = Vec::new();
        let all = play(&mut sound, 60, |sound, from, to| {
            let mut now = from;
            while now < to {
                let next = sound.next();
                now = next.clamp(now + 1, now + 240 * TICK).min(to);
                sound.advance(&mem, 0x2_0000, &mut dma, now);
                sound.asks(&mut interrupts);
                if sound.read(0x22E, now) == 0x7F && now == next {
                    asked.push(now);
                }
            }
        });
        // A block of 1000 bytes is 45.35 ms.
        assert_eq!(asked.len(), 22);
        assert!((0..).zip(&asked).all(|(i, at)| at.abs_diff((i + 1) * 1000 * SPEED / 22050) < 2), "{asked:?}");
        let (loud, clean) = sine(&all, 0, 1102.5);
        assert!((17_000.0..20_000.0).contains(&loud) && clean > 24.0, "{loud} {clean}");
    }

    #[test]
    fn a_note_of_the_chip() {
        let mut sound = Sound::new(SPEED);
        let mut now = 0;
        let mut write = |sound: &mut Sound, register, v| {
            now += 100;
            sound.write_chip(0x388, register, now);
            sound.write_chip(0x389, v, now);
        };
        for (register, v) in [(0x20, 0x21), (0x40, 63), (0x23, 0x21), (0x43, 0), (0x63, 0xF0), (0x83, 0x0F), (0xA0, 0x44), (0xB0, 0x32)] {
            write(&mut sound, register, v);
        }
        let all = play(&mut sound, 60, |_, _, _| {});
        // Number 580 in octave 4.
        let (loud, clean) = sine(&all, 1, 580.0 * RATE as f64 / (1 << 16) as f64);
        assert!((4800.0..5200.0).contains(&loud) && clean > 45.0, "{loud} {clean}");
    }

    #[test]
    fn its_timers_tell_that_it_is_there() {
        let mut sound = Sound::new(SPEED);
        let mut now = 0;
        let mut write = |sound: &mut Sound, register, v| {
            now += 1000;
            sound.write_chip(0x388, register, now);
            sound.write_chip(0x389, v, now);
            now
        };
        write(&mut sound, 4, 0x60);
        let now = write(&mut sound, 4, 0x80);
        assert_eq!(sound.read_chip(0x388, now), 0);
        write(&mut sound, 2, 0xFF);
        let now = write(&mut sound, 4, 0x21);
        assert_eq!((sound.read_chip(0x388, now + SPEED * 79 / 1_000_000), sound.read_chip(0x388, now + SPEED * 81 / 1_000_000)), (0, 0xC0));
    }

    #[test]
    fn the_speaker_has_the_right_pitch() {
        let (mut sound, mut timer) = (Sound::new(SPEED), Timer::default());
        // 1193182 / 1193: 1000.15 Hz.
        for (port, v) in [(0x43, 0xB6), (0x42, 0xA9), (0x42, 4)] {
            timer.write(port, v, 0);
        }
        sound.speaker(timer.wave(0), TICK, 0);
        let all = play(&mut sound, 60, |_, _, _| {});
        let (loud, _) = sine(&all, 0, 1_193_182.0 / 1193.0);
        // 4 / pi of half its height.
        assert!((3000.0..3300.0).contains(&loud), "{loud}");
        assert!(sine(&all, 0, 2.0 * 1_193_182.0 / 1193.0).0 < 20.0 && sine(&all, 0, 3.0 * 1_193_182.0 / 1193.0).0 > 900.0);
        sound.speaker(Wave::Still(false), TICK, 0);
        let all = play(&mut sound, 60, |_, _, _| {});
        assert!(all[40_000..].iter().all(|v| v[0].abs() < 3));
    }
}
