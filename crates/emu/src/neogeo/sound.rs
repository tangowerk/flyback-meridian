//! So many samples a second as a machine makes become as many as are wanted. What is too high for these is taken away, or it would be heard as something else.

use alloc::{boxed::Box, vec::Vec};
use core::f32::consts::PI;

use crate::Error;
use crate::state::Reader;

/// Samples that make one, and places between two of them.
pub const TAPS: usize = 24;
const PLACES: usize = 64;

#[derive(Clone)]
pub struct Rate {
    /// What comes in: samples in so many seconds.
    source: (u32, u32),
    rate: u32,
    table: Box<[[i16; TAPS]; PLACES]>,
    /// How far the next one is behind the first that is kept, of `source.1 * rate` parts of a sample.
    pub at: u32,
    /// What stays the same for long, 2^14 times. Capacitors keep it from the loudspeakers, and the short samples leave much of it.
    still: [i32; 2],
}

impl Rate {
    pub fn new(source: (u32, u32)) -> Self {
        Self { source, rate: 0, table: Box::new([[0; TAPS]; PLACES]), at: 0, still: [0; 2] }
    }

    /// Nothing changes if it is the same as before.
    pub fn set(&mut self, rate: u32) {
        if self.rate == rate || rate == 0 {
            return;
        }
        (self.rate, self.at) = (rate, 0);
        // A bit below half of the lower one of both.
        let cut = (rate as f32 * self.source.1 as f32 / self.source.0 as f32).min(1.0) * 0.92;
        for (place, taps) in self.table.iter_mut().enumerate() {
            let one = |i: usize| {
                let x = i as f32 - (TAPS / 2 - 1) as f32 - place as f32 / PLACES as f32;
                let wave = if x == 0.0 { cut } else { libm::sinf(PI * x * cut) / (PI * x) };
                wave * (0.5 + 0.5 * libm::cosf(PI * x / (TAPS / 2) as f32)).max(0.0)
            };
            let sum: f32 = (0..TAPS).map(one).sum();
            taps.iter_mut().enumerate().for_each(|(i, t)| *t = libm::roundf(one(i) / sum * 16384.0) as i16);
        }
    }

    /// Where it is, for a mark: with what waits in `from`.
    pub fn mark(&self, from: &[[i16; 2]], out: &mut Vec<u8>) {
        // Never more than `TAPS` behind a picture.
        let from = &from[..from.len().min(u8::MAX as usize)];
        out.push(from.len() as u8);
        from.iter().flatten().for_each(|s| out.extend(s.to_le_bytes()));
        out.extend(self.at.to_le_bytes());
        self.still.iter().for_each(|s| out.extend(s.to_le_bytes()));
    }

    pub fn back_to(&mut self, r: &mut Reader, from: &mut Vec<[i16; 2]>) -> Result<(), Error> {
        let count = r.byte()? as usize;
        from.clear();
        from.extend(r.take(4 * count)?.as_chunks::<4>().0.iter().map(|[a, b, c, d]| [i16::from_le_bytes([*a, *b]), i16::from_le_bytes([*c, *d])]));
        // It may have been made at another rate.
        self.at = r.number()? % (self.source.1 * self.rate).max(1);
        self.still = [r.number()? as i32, r.number()? as i32];
        Ok(())
    }

    /// Takes from `from` what is used up.
    pub fn make(&mut self, from: &mut Vec<[i16; 2]>, rate: u32, out: &mut Vec<[i16; 2]>) {
        if rate == 0 {
            from.drain(..from.len().saturating_sub(TAPS));
            return;
        }
        self.set(rate);
        let whole = self.source.1 * rate;
        let mut first = 0;
        while let Some(some) = from.get(first..).and_then(|s| s.first_chunk::<TAPS>()) {
            let taps = &self.table[(self.at as u64 * PLACES as u64 / whole as u64) as usize % PLACES];
            let sum = some.iter().zip(taps).fold([0i32; 2], |sum, (s, t)| [sum[0] + s[0] as i32 * *t as i32, sum[1] + s[1] as i32 * *t as i32]);
            out.push([0, 1].map(|side| {
                let rest = sum[side] - self.still[side];
                // From about 7 Hz on it is heard.
                self.still[side] += rest >> 10;
                (rest >> 14).clamp(-32768, 32767) as i16
            }));
            self.at += self.source.0;
            while self.at >= whole {
                self.at -= whole;
                first += 1;
            }
        }
        from.drain(..first.min(from.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use luneo_beam_neogeo::SOUND;

    /// How loud a tone of this frequency comes out, of 10000, and how many samples there are.
    fn tone(frequency: f32) -> (i16, usize) {
        let whole = SOUND.0 as f32 / SOUND.1 as f32;
        let mut from: Vec<[i16; 2]> = (0..55_555).map(|i| [libm::roundf(10_000.0 * libm::sinf(2.0 * PI * frequency * i as f32 / whole)) as i16, 0]).collect();
        let (mut rate, mut out) = (Rate::new(SOUND), Vec::new());
        rate.make(&mut from, 48_000, &mut out);
        (out[1000..].iter().map(|s| s[0]).max().unwrap(), out.len())
    }

    #[test]
    fn what_can_be_heard_stays() {
        for frequency in [50.0, 1000.0, 10_000.0] {
            let (loud, count) = tone(frequency);
            assert!((9_700..10_300).contains(&loud) && (47_950..48_010).contains(&count), "{frequency}: {loud}, {count}");
        }
        // Nothing but a level that stays goes away within a second.
        let (mut rate, mut out) = (Rate::new(SOUND), Vec::new());
        rate.make(&mut vec![[8_000, -8_000]; 55_555], 48_000, &mut out);
        assert!(out[100][0] > 7_000 && out.last().unwrap().iter().all(|s| s.abs() < 3), "{:?}", out.last());
        assert!(tone(26_500.0).0 < 1_000, "{}", tone(26_500.0).0);
    }
}
