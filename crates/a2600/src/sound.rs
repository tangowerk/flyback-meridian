//! The two voices. Each has a divider, a shift register of five bits that makes noise, and one of four bits whose end is heard. The program says when
//! the second one is moved on, by the first one, and what comes into it.

use crate::state::kept;

#[derive(Clone)]
pub struct Voice {
    pub control: u8,
    pub pitch: u8,
    pub volume: u8,
    count: u8,
    noise: u8,
    pulse: u8,
}
kept!(Voice { control pitch volume count noise pulse });

impl Default for Voice {
    fn default() -> Self {
        Self { control: 0, pitch: 0, volume: 0, count: 0, noise: 1, pulse: 0 }
    }
}

impl Voice {
    /// Twice a line.
    pub fn clock(&mut self) {
        if self.count != self.pitch && self.count < 31 {
            self.count += 1;
            return;
        }
        self.count = 0;
        let (noise, pulse) = (self.noise, self.pulse);
        let moves = match self.control & 3 {
            // Twice in the 31 steps of the noise, once with a 0 and once with a 1 at its end.
            2 => noise & 0x1E == 2,
            3 => noise & 1 != 0,
            _ => true,
        };
        // Both registers in a row are one of nine bits. One that is empty would stay so.
        let into = match self.control {
            8 => (noise ^ pulse) & 1 != 0 || noise == 0 && pulse == 0,
            _ => (noise ^ noise >> 2) & 1 != 0 || noise == 0,
        };
        self.noise = noise >> 1 | (into as u8) << 4;
        if moves {
            let into = match self.control >> 2 {
                0 => self.control == 0 || (pulse ^ pulse >> 1) & 1 != 0 || pulse == 0,
                // Every other time.
                1 => pulse & 8 == 0,
                2 => noise & 1 != 0,
                // Three times so, three times so.
                _ => pulse & 2 == 0 && pulse & 0xE != 4,
            };
            self.pulse = pulse >> 1 | (into as u8) << 3;
        }
    }

    pub fn level(&self) -> u8 {
        if self.pulse & 1 != 0 { self.volume } else { 0 }
    }

    pub fn check(&self) -> bool {
        self.control < 16 && self.pitch < 32 && self.volume < 16 && self.count < 32 && self.noise < 32 && self.pulse < 16
    }
}

/// Both voices pull at one line through resistors, one for each bit: the more there are, the less each of them adds.
pub fn mixed(one: &Voice, other: &Voice) -> i16 {
    let sum = (one.level() + other.level()) as i32;
    // At 30 it is 20000, and half of that at 8.
    (sum * 20_000 * 48 / (30 * (18 + sum))) as i16
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    /// After how many clocks it repeats, and how many of them are high.
    fn period(control: u8) -> (usize, usize) {
        let mut voice = Voice { control, volume: 1, ..Voice::default() };
        let all: Vec<u8> = (0..6000).map(|_| (voice.clock(), voice.level()).1).collect();
        let all = &all[1000..];
        let n = (1..2000).find(|n| all[*n..].iter().zip(all).all(|(a, b)| a == b)).unwrap();
        (n, all[..n].iter().map(|b| *b as usize).sum())
    }

    /// As the handbook and the lists of those who have measured it have them.
    #[test]
    fn what_each_control_sounds_like() {
        let want = vec![(1, 1), (15, 8), (465, 248), (465, 248), (2, 1), (2, 1), (31, 18), (31, 15), (511, 256), (31, 16), (31, 18), (1, 1), (6, 3), (6, 3), (93, 48), (93, 48)];
        let have: Vec<_> = (0..16).map(period).collect();
        for (control, (have, want)) in have.iter().zip(&want).enumerate() {
            assert_eq!(have.0, want.0, "{control}: {have:?} {want:?}");
        }
        assert_eq!((have[4], have[12], have[8]), ((2, 1), (6, 3), (511, 256)));
        assert!(matches!(have[6].1, 13 | 18) && have[10].1 == have[6].1);
    }

    #[test]
    fn a_pitch_divides() {
        let mut voice = Voice { control: 4, pitch: 31, volume: 15, ..Voice::default() };
        let all: Vec<u8> = (0..640).map(|_| (voice.clock(), voice.level()).1).collect();
        // Every 32 clocks, once the first three steps are through its register.
        assert_eq!(all.windows(2).filter(|w| w[0] != w[1]).count(), 17);
        // Lower than where it is: it goes on to its end.
        (voice.pitch, voice.count) = (3, 20);
        (0..12).for_each(|_| voice.clock());
        assert_eq!(voice.count, 0);
    }
}
