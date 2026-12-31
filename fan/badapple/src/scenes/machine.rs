//! The machine plays by itself, and shows what only it can: the princess in the lines of a vector screen, then the maiden out of the letters of a
//! home computer.

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::look::{Kind, Look};
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, arrive, cos, drift, floor, hit, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, band, falling, moon};
use crate::score::BAR;

pub struct Machine {
    princess: Figure,
    maiden: Figure,
}

impl Machine {
    pub fn new() -> Self {
        let mut maiden = Figure::new(Who::Maiden);
        maiden.hold = V3::ZERO;
        Self { princess: Figure::new(Who::Princess), maiden }
    }
}

const SHY: Pose = Pose { elbows: [0.3, 0.6], nod: 0.15, look: 0.3, hands: [v3(0.28, -0.31, 0.02), v3(-0.30, -0.10, 0.08)], ..Pose::STAND };
const OUT: Pose = Pose { elbows: [0.6, 0.7], nod: -0.12, look: -0.4, lean: -0.05, hands: [v3(0.40, -0.02, 0.04), v3(-0.41, 0.08, 0.04)], feet: [v3(0.05, 0.0, 0.05), v3(-0.10, 0.0, -0.05)], ..Pose::STAND };
const HIGH: Pose = Pose { elbows: [0.6, 1.0], nod: -0.25, hands: [v3(0.33, -0.24, 0.0), v3(-0.33, 0.30, 0.0)], feet: [v3(0.03, 0.0, 0.05), v3(-0.07, 0.0, -0.08)], ..Pose::STAND };

/// The screens change here.
const LINES: f32 = 0.0;
const LETTERS: f32 = 8.0;
const PAPER: f32 = 14.0;
/// Here everything stops for a stroke, and here it gathers.
const GATHER: f32 = 15.0;

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    const KEYS: [(f32, Pose); 8] = [(0.0, SHY), (0.7, SHY), (1.5, OUT), (2.5, HIGH), (3.5, OUT), (4.5, SHY), (5.5, HIGH), (7.0, OUT)];
    (Place::HOME.yaw(-0.5 + 0.9 * smooth(part(0.0, 1.6, b)) + TAU * smooth(part(2.0, 3.6, b)) + TAU * smooth(part(4.6, 6.4, b)) - 0.4 * smooth(part(6.6, 7.6, b))), Pose::along(&KEYS, b))
}

/// The maiden in the snow: she looks up, stretches out a hand, turns.
fn act_in_snow(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR - LETTERS;
    const KEYS: [(f32, Pose); 8] = [(0.0, dance::WIDE), (1.0, dance::LIFT), (2.0, dance::WIDE), (3.0, dance::LIFT), (3.7, dance::WIDE), (4.6, dance::BACK), (5.6, dance::RING), (6.8, dance::RING)];
    (Place::HOME.yaw(0.3 + TAU * smooth(part(0.9, 2.3, b)) + TAU * smooth(part(3.0, 4.6, b)) + 2.0 * TAU * smooth(part(5.0, 7.4, b)) - 0.3 * smooth(part(5.4, 7.0, b))), Pose::along(&KEYS, b))
}

fn butterflies(sheet: &mut Sheet, camera: &Camera, b: f32) {
    for i in 0..12 {
        let mut dice = Dice::new(i * 17 + 2);
        // They come one after the other out of the fan's side and go round her upwards.
        let age = b - 1.2 - i as f32 * 0.25;
        if age <= 0.0 {
            continue;
        }
        let a = age * dice.range(0.9, 1.5) + dice.one() * TAU;
        let r = mix(0.3, dice.range(0.7, 1.35), arrive(part(0.0, 1.5, age)));
        let at = v3(cos(a) * r, 1.05 + dice.range(-0.45, 0.45) + 0.22 * drift(age * 1.2 + i as f32), sin(a) * r);
        let place = Place::at(at).yaw(-a + 0.4 * drift(age)).pitch(-0.75);
        let flap = 0.25 + 0.75 * sin(age * BAR * dice.range(9.0, 13.0));
        props::butterfly(sheet, camera, &place, flap, 0.20 * arrive(part(0.0, 0.4, age)) * dice.range(0.8, 1.3));
    }
}

fn snow(sheet: &mut Sheet, frame: &Frame, seconds: f32, count: usize, size: f32) {
    for i in 0..count {
        let mut dice = Dice::new(i as u32 * 19 + 7);
        let near = dice.range(0.3, 1.0);
        let y = dice.one() - seconds * near * 0.55;
        let x = (dice.one() - 0.5) * 2.0 * EDGE.x + 0.12 * drift(seconds * 0.5 + i as f32);
        let at = p2(x, (y - floor(y) - 0.5) * 2.0 * EDGE.y);
        let r = size * near;
        frame.add(sheet, (0..6).map(|k| at + p2(sin(k as f32 * TAU / 6.0), cos(k as f32 * TAU / 6.0)) * r));
    }
}

impl Scene for Machine {
    fn go(&mut self, from: Now, to: Now) {
        let b = to.bars;
        let air = Air { wind: v3(0.9 + 0.8 * drift(to.seconds * 0.6), 0.05, 0.3), thick: 3.0, pull: 4.0 };
        if b < LETTERS + 1.0 {
            self.princess.open = smooth(part(0.8, 1.3, b)) * (0.94 + 0.06 * sin(b * TAU));
            let (place, _) = act(to.seconds);
            let hold = v3(-0.45 + 0.25 * sin(b * 2.0), 1.0, 0.05);
            self.princess.hold = (place.point(hold) - place.at).unit();
            self.princess.go(from.seconds, to.seconds, &air, &act);
        }
        if b >= LETTERS {
            self.maiden.go(from.seconds, to.seconds, &air, &act_in_snow);
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let rows = paper.frame.rows();
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        const GREEN: Kind = Kind::Glow(0x50_FFA0);
        /// The blue of a computer everybody knows, as our tube shows it.
        const BLUE: [u32; 2] = [0x35_2879, 0x9A_90F0];
        let letters = Kind::Letters(BLUE[0], BLUE[1], (now.beats() * 2.0) as usize);
        let plain = Look::PLAIN.above;
        // Each one comes from above, as the beam draws.
        let border = |from: f32| (rows as f32 * smooth(part(from, from + 0.5, b))) as usize;
        paper.look = if b < 2.0 {
            Look { above: GREEN, below: plain, border: border(LINES) }
        } else if b < PAPER - 1.0 {
            Look { above: letters, below: GREEN, border: border(LETTERS) / 16 * 16 }
        } else {
            Look { above: plain, below: letters, border: border(PAPER) / 16 * 16 }
        };
        if b < LETTERS {
            // The last bar goes near: letters are large.
            let near = smooth(part(6.4, 8.0, b));
            let angle = 0.85 * sin(b * 1.1);
            let far = mix(8.2, 6.6, smooth(part(0.0, 3.0, b))) - 0.25 * hit(now.beat(), 5.0);
            let camera = Camera::new(frame, v3(sin(angle) * far, mix(0.8, 1.2, part(0.0, 8.0, b)), cos(angle) * far), v3(0.0, mix(0.96, 1.12, near), 0.0), mix(8.0, 9.4, near), 0.0);
            let there = smooth(part(0.0, 0.15, b));
            // A floor of lines, as games had it, and a moon.
            moon(sheet, &frame, p2(-0.95 * sin(angle) - 0.35, 0.55), 0.60 + 0.03 * hit(now.beat(), 5.0), Ink::Tone(0.55 * there));
            for k in 0..9 {
                // It comes towards us, a line with each eighth.
                let z = 3.0 - (k as f32 + 1.0 - (b * 8.0) % 1.0) * 1.0;
                camera.flat(sheet, &[v3(-6.0, 0.0, z), v3(6.0, 0.0, z), v3(6.0, 0.0, z - 0.05), v3(-6.0, 0.0, z - 0.05)]);
            }
            for k in -7..=7 {
                let x = k as f32 * 0.7;
                camera.flat(sheet, &[v3(x - 0.012, 0.0, 2.0), v3(x + 0.012, 0.0, 2.0), v3(x + 0.012, 0.0, -6.5), v3(x - 0.012, 0.0, -6.5)]);
            }
            sheet.ink(Ink::Tone(0.8 * there));
            falling(sheet, &frame, -b * 1.6, 26, 0.5);
            self.princess.draw(sheet, &camera, there, 0.0);
            butterflies(sheet, &camera, b);
            sheet.ink(Ink::WHITE);
        } else {
            // In letters she has to be large; as a shadow again there is room around her, and snow.
            let c = b - LETTERS;
            let wide = smooth(part(5.0, 7.0, c));
            let far = 7.5;
            let angle = 0.8 * sin(c * 1.2);
            let camera = Camera::new(frame, v3(sin(angle) * far, 1.0, cos(angle) * far), v3(0.0, mix(mix(1.10, 1.24, smooth(part(1.0, 3.0, c))), 1.05, wide), 0.0), mix(mix(9.6, 13.0, smooth(part(1.0, 3.0, c))), 7.2, wide), 0.0);
            snow(sheet, &frame, now.seconds, mix(44.0, 110.0, wide) as usize, mix(0.085, 0.030, wide));
            sheet.ink(Ink::WHITE);
            let foot = camera.see(V3::ZERO).map_or(p2(0.0, -4.0), |f| f.0);
            crate::scenery::ground(sheet, &frame, Ink::WHITE, |x| foot.y - 0.02 + 0.05 * sin(x * 1.1 + 0.6));
            self.maiden.draw(sheet, &camera, 1.0, 0.0);
        }
        let flash = hit(b - LETTERS, 5.0);
        if b >= LETTERS && flash > 0.02 {
            sheet.flood(Ink::Veil(1.0, flash * 0.5));
        }
        // A stroke, and light and dark change; then the rolls, quicker and quicker, and in the hole after them two rings lead on.
        if (PAPER..GATHER).contains(&b) {
            sheet.flood(Ink::Flip);
        }
        if b >= GATHER {
            for k in 0..3 {
                let age = ((b - GATHER) * 8.0 + k as f32) / 3.0 % 1.0;
                if b < GATHER + 0.5 {
                    band(sheet, &frame, p2(0.0, 0.0), 0.2 + 2.6 * age, 0.14);
                }
            }
            if b >= GATHER + 0.5 {
                sheet.flood(Ink::WHITE);
                for from in [0.5, 0.75, 0.875] {
                    if b >= GATHER + from {
                        band(sheet, &frame, p2(0.0, 0.0), 2.9 * arrive(part(0.0, 0.42, b - GATHER - from)), 0.22);
                    }
                }
            }
        }
    }
}
