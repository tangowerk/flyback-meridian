//! The name of the system, that bounces off the edges and has another colour each time. If it hits a corner, there are sparks.
//!
//! In large pixels, about 320x240 to 384x288 on every screen, and a whole one a picture: anything else judders.

use crate::{Colour, Pen, WIDE, HIGH, dice, round, wave};

const TEXT: &[u8] = b"FLYBACK";
/// 8x8 dots per letter from the space to the tilde, the left dot in the lowest bit. Public domain: github.com/dhepper/font8x8.
static FONT: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");
/// So deep it stands out of the screen, in dots of its letters.
const DEEP: i32 = 2;
/// What the screen still glows of it: how many pictures ago, and how bright.
const GHOSTS: [(u32, f32); 4] = [(24, 0.07), (18, 0.11), (12, 0.17), (6, 0.27)];
const SPARKS_FOR: u32 = 70;

#[derive(Clone, Copy, Default)]
struct Layer {
    at: (i32, i32),
    colour: u32,
    face: bool,
}

#[derive(Default)]
pub struct Name {
    scale: (usize, usize),
    /// Large pixels in a dot.
    dot: i32,
    layers: [Layer; GHOSTS.len() + DEEP as usize + 1],
    /// The face, from its upper edge to the lower one, and the light that runs over it.
    rows: [u32; 8],
    shine: i32,
    /// Since it hit a corner, and where that is.
    corner: Option<(u32, (f32, f32))>,
}

/// Where it is of this way, how often it was at an end, and since when.
fn bounce(frame: u32, way: i32) -> (i32, u32, u32) {
    let way = way.max(1) as u32;
    let (times, at) = (frame / way, frame % way);
    (if times.is_multiple_of(2) { at } else { way - at } as i32, times, at)
}

impl Name {
    pub fn begin(&mut self, (width, height): (usize, usize), frame: u32, seed: u32, light: f32) {
        self.scale = ((width / 320).max(1), (height / 240).max(1));
        let size = ((width / self.scale.0) as i32, (height / self.scale.1) as i32);
        let dots = TEXT.len() as i32 * 8 - 1;
        self.dot = (size.0 * 9 / 20 / dots).max(1);
        let room = (size.0 - (dots + DEEP) * self.dot, size.1 - (7 + DEEP) * self.dot);
        let from = ((dice(seed, 1) * 5000.0) as u32 + 100, (dice(seed, 2) * 5000.0) as u32 + 100);
        let frame = frame % (1 << 30);
        let hue = |times: u32| times as f32 * 0.29 + dice(seed, 3);
        let at = |ago: u32| {
            let (x, y) = (bounce(frame + from.0 - ago, room.0), bounce(frame + from.1 - ago, room.1));
            ((x.0, y.0), hue((x.1 + y.1) % 1000), (x, y))
        };
        let ((x, y), own, (across, down)) = at(0);
        let colour = Colour::hue(own);
        let deep = |n: i32| Layer { at: (x + n * self.dot, y + n * self.dot), colour: colour.by(0.34 / n as f32 * light).rgb(), face: false };
        let ghosts = GHOSTS.map(|(ago, bright)| {
            let (at, hue, _) = at(ago);
            Layer { at, colour: Colour::hue(hue).by(bright * light).rgb(), face: false }
        });
        self.layers = [ghosts[0], ghosts[1], ghosts[2], ghosts[3], deep(2), deep(1), Layer { at: (x, y), colour: 0, face: true }];
        self.rows = core::array::from_fn(|i| {
            let part = i as f32 / 6.0;
            colour.to(Colour::WHITE, (0.75 - part).max(0.0)).to(Colour::hue(own + 0.12), part * 0.6).by((1.0 - 0.25 * part) * 0.95 * light).rgb()
        });
        self.shine = (round(frame, 330) * 330.0) as i32 * 2 - 60;
        // Both edges at nearly the same time: that is what everybody waits for.
        let corner = (if across.0 > room.0 / 2 { WIDE } else { 0.0 }, if down.0 > room.1 / 2 { HIGH } else { 0.0 });
        self.corner = (across.2.abs_diff(down.2) <= 3 && across.2.max(down.2) < SPARKS_FOR).then_some((across.2.max(down.2), corner));
    }

    #[cfg(test)]
    pub fn has_sparks(&self) -> bool {
        self.corner.is_some()
    }

    pub fn sparks(&self, pen: &mut Pen) {
        let Some((since, (x, y))) = self.corner else { return };
        let (t, rest) = (since as f32, 1.0 - since as f32 / SPARKS_FOR as f32);
        for i in 0..26 {
            // A quarter of a round, into the screen.
            let (angle, speed) = (0.25 * (i as f32 + 0.5) / 26.0, 5.0 + 6.0 * dice(i, 5));
            let (dx, dy) = (if x > 0.0 { -1.0 } else { 1.0 } * wave(angle + 0.25), if y > 0.0 { -1.0 } else { 1.0 } * wave(angle));
            let at = |t: f32| (x + dx * speed * t, y + dy * speed * t + 0.04 * t * t);
            pen.stroke(at((t - 5.0).max(0.0)), at(t), 3.5, Colour::hue(0.08 + dice(i, 7) * 0.15).to(Colour::WHITE, 0.4 * rest).by(rest));
        }
    }

    pub fn draw(&self, y: usize, line: &mut [u32]) {
        let y = (y / self.scale.1) as i32;
        for layer in &self.layers {
            let row = (y - layer.at.1).div_euclid(self.dot);
            if !(0..8).contains(&row) {
                continue;
            }
            for (i, letter) in TEXT.iter().enumerate() {
                let bits = letter.checked_sub(b' ').and_then(|c| FONT.get(c as usize * 8 + row as usize)).copied().unwrap_or(0);
                for column in (0..8).filter(|c| bits >> c & 1 != 0) {
                    let left = layer.at.0 + (i as i32 * 8 + column) * self.dot;
                    for x in left..left + self.dot {
                        let away = (x - layer.at.0 + (y - layer.at.1) / 2 - self.shine).unsigned_abs();
                        let colour = match layer.face {
                            false => layer.colour,
                            true if away < 12 => brighter(self.rows[row as usize], 24 - 2 * away),
                            true => self.rows[row as usize],
                        };
                        let Ok(x) = usize::try_from(x) else { continue };
                        if let Some(to) = line.get_mut(x * self.scale.0..((x + 1) * self.scale.0).min(line.len())) {
                            to.fill(colour);
                        }
                    }
                }
            }
        }
    }
}

/// So many 32nds of the way to white; black stays black, so that all of it can fade.
fn brighter(colour: u32, part: u32) -> u32 {
    let most = [16, 8, 0].iter().fold(0, |most, s| most.max(colour >> s & 255));
    [16, 8, 0].iter().fold(0, |all, s| {
        let c = colour >> s & 255;
        all | (c + (most - c) * part / 32) << s
    })
}
