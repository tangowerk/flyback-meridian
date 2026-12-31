//! Bars of metal that go round each other. Each line of the picture has one colour, as the home computers did it by changing the colour of the ground
//! while the beam was on its way.

use crate::{Colour, HIGH, round, wave};

const BARS: usize = 11;

#[derive(Clone, Copy, Default)]
struct Bar {
    middle: f32,
    half: f32,
    /// In front are those with more.
    near: f32,
    colour: Option<Colour>,
}

#[derive(Default)]
pub struct Bars {
    bars: [Bar; BARS],
}

impl Bars {
    pub fn begin(&mut self, frame: u32, seed: u32, light: f32) {
        let frame = (frame % (1 << 30)) + seed % 50_000;
        // They come together and part again.
        let apart = 0.075 + 0.03 * wave(round(frame, 2900));
        let high = 250.0 + 70.0 * wave(round(frame, 1700));
        for (i, bar) in self.bars.iter_mut().enumerate() {
            let at = round(frame, 520) + i as f32 * apart;
            let near = wave(at + 0.25);
            let middle = HIGH / 2.0 + high * wave(at) + 50.0 * wave(round(frame, 1130) + i as f32 * 0.03);
            let colour = Colour::hue(round(frame, 5200) + i as f32 / BARS as f32 * 0.8);
            *bar = Bar { middle, half: 36.0 + 15.0 * near, near, colour: Some(colour.by((0.62 + 0.38 * near) * light)) };
        }
        self.bars.sort_unstable_by(|a, b| a.near.total_cmp(&b.near));
    }

    pub fn draw(&self, y: f32, line: &mut [u32]) {
        let mut colour = 0;
        for bar in &self.bars {
            let (Some(own), off) = (bar.colour, (y - bar.middle) / bar.half) else { continue };
            if off.abs() < 1.0 {
                // Round: dark at its edges, and light falls on it from above.
                let round = 1.0 - off * off;
                let shine = 1.0 - (off + 0.3).abs() * 3.2;
                let light = own.0.iter().fold(0.0f32, |a, b| a.max(*b));
                colour = own.by(round * 0.9).to(Colour::WHITE.by(light), shine.max(0.0) * 0.6).rgb();
            }
        }
        line.fill(colour);
    }
}
