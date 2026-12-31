//! Clouds of colour: waves that bend each other, and a round of colours through them.

use crate::{Colour, dice, round, wave};
use alloc::vec::Vec;

/// Steps of a turn, and of the round of colours.
const ROUND: usize = 1024;
/// Those that the screen is wide and high: the waves are as long in every mode.
const WIDE: i32 = 1365;
const HIGH: i32 = 1024;

#[derive(Default)]
pub struct Plasma {
    /// Pixels in one of its own, across.
    scale: usize,
    height: i32,
    /// Up to 256.
    sine: Vec<i16>,
    colours: Vec<u32>,
    /// Of each column: where it is, and what it adds in every line.
    columns: Vec<(i16, i16)>,
    ways: [i32; 5],
}

impl Plasma {
    pub fn begin(&mut self, (width, height): (usize, usize), frame: u32, seed: u32, light: f32) {
        if self.sine.is_empty() {
            self.sine.extend((0..ROUND).map(|i| (wave(i as f32 / ROUND as f32) * 256.0) as i16));
        }
        (self.scale, self.height) = ((width / 320).max(1), height as i32);
        for (i, (way, period)) in self.ways.iter_mut().zip([1500, 2100, 1250, 3300, 1900]).enumerate() {
            *way = ((round(frame, period) + dice(seed, i as u32)) * ROUND as f32) as i32;
        }
        self.columns.clear();
        let across = width.div_ceil(self.scale) as i32;
        for x in 0..across {
            let x = x * WIDE / across;
            let own = self.at(x * 3 / 4 + self.ways[0]) + self.at(x / 2 + self.at(x / 3 - self.ways[3]) - self.ways[1]);
            self.columns.push((x as i16, own as i16));
        }
        // Dark between the clouds: a tube that is bright all over for hours gets old, too.
        let turn = round(frame, 7000) + dice(seed, 9);
        self.colours.clear();
        for i in 0..ROUND {
            let at = i as f32 / ROUND as f32;
            let cloud = 0.5 + 0.5 * wave(at * 3.0);
            self.colours.push(Colour::hue(turn + 0.3 * wave(at)).by((0.04 + 0.86 * cloud * cloud) * light).rgb());
        }
    }

    fn at(&self, angle: i32) -> i32 {
        self.sine[angle as usize % ROUND] as i32
    }

    pub fn draw(&self, y: usize, line: &mut [u32]) {
        let (Ok(sine), Ok(colours)) = (<&[i16; ROUND]>::try_from(&self.sine[..]), <&[u32; ROUND]>::try_from(&self.colours[..])) else { return };
        let y = y as i32 * HIGH / self.height;
        let bend = self.at(y / 2 + self.ways[4]) + self.ways[2];
        let own = self.at(y * 2 / 3 - self.ways[2]) + self.at(y + self.at(y / 4 + self.ways[0]) / 2 + self.ways[3]);
        for (to, (x, column)) in line.chunks_mut(self.scale).zip(&self.columns) {
            let across = sine[((*x as i32 + y) / 2 + bend) as usize % ROUND] as i32;
            to.fill(colours[((*column as i32 + own + across) / 2) as usize % ROUND]);
        }
    }
}
