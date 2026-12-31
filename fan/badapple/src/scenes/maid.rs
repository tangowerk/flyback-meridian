//! The maid, her knives, and a clock that stands still when she wants it to.

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, cos, floor, hit, leave, mix, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, limb};

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::score::BAR;

pub struct Maid {
    she: Figure,
}

impl Maid {
    pub fn new() -> Self {
        Self { she: Figure::new(Who::Maid) }
    }
}

/// Bars that time stands still: from, to.
const STILL: [(f32, f32); 2] = [(2.0, 4.0), (6.0, 7.0)];

/// The bars of her world for one of ours.
fn hers(b: f32) -> f32 {
    b - STILL.iter().map(|(from, to)| (b - from).clamp(0.0, to - from)).sum::<f32>()
}

/// By her own bars: she throws in every half bar, over her shoulder and down.
const READY: Pose = Pose { twist: -0.80, bow: -0.06, nod: 0.05, look: 0.4, elbows: [0.6, 0.9], hands: [v3(0.40, 0.06, 0.08), v3(-0.32, 0.26, -0.10)], feet: [v3(0.12, 0.0, 0.10), v3(-0.12, 0.0, -0.08)], ..Pose::STAND };
const THROWN: Pose =
    Pose { twist: -0.20, bow: 0.20, lean: 0.12, look: -0.4, elbows: [0.7, 0.6], hands: [v3(0.33, -0.24, -0.14), v3(-0.41, -0.08, 0.06)], feet: [v3(0.14, 0.0, 0.12), v3(-0.14, 0.0, -0.10)], ..Pose::STAND };

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    const KEYS: [(f32, Pose); 12] = [
        (0.0, dance::CURTSY), (0.45, dance::CALM), (0.85, READY), (1.05, THROWN), (1.40, READY), (1.55, THROWN), (1.85, READY), (2.05, THROWN), (2.6, dance::RING), (3.2, READY), (3.55, THROWN), (4.6, dance::CURTSY),
    ];
    let turn = 0.35 + TAU * smooth(part(2.2, 2.9, b)) - 0.35 * smooth(part(3.8, 4.5, b));
    (Place::HOME.yaw(turn), Pose::along(&KEYS, b))
}

/// When a handful of knives leaves her hand, in her bars, and how many.
const THROWS: [(f32, usize); 4] = [(1.0, 9), (1.5, 11), (1.96, 14), (3.5, 16)];

fn knives(sheet: &mut Sheet, camera: &Camera, b: f32) {
    for (n, (from, count)) in THROWS.into_iter().enumerate() {
        let age = (b - from) * BAR;
        if age <= 0.0 {
            continue;
        }
        for i in 0..count {
            let mut dice = Dice::new((n * 100 + i) as u32);
            // A fan of them, towards us and to both sides.
            let a = (i as f32 / (count - 1) as f32 - 0.5) * 2.5 + dice.range(-0.05, 0.05);
            let way = v3(sin(a), dice.range(-0.10, 0.26), cos(a)).unit();
            // Fast out of the hand; and the last ones are caught by the clock right after that.
            let far = 0.30 + age * dice.range(3.2, 4.4);
            let at = v3(-0.05, 1.10, 0.12) + way * far;
            if camera.depth(at) > 0.4 {
                props::knife(sheet, camera, &Place::along(at, way, v3(0.0, 0.0, 1.0)).yaw(age * 9.0 + i as f32), 1.15);
            }
        }
    }
    sheet.ink(Ink::BLACK);
}

/// Its face, as large as a house, behind her. `b`: her bars, the hands go with them.
fn clock(sheet: &mut Sheet, camera: &Camera, b: f32, tone: f32) {
    let place = Place::at(v3(0.0, 1.0, -1.6));
    let at = |a: f32, r: f32| place.point(v3(sin(a) * r, cos(a) * r, 0.0));
    let mut band = |from: f32, to: f32, a: f32, b: f32, n: usize| {
        for i in 0..n {
            let (p, q) = (mix(a, b, i as f32 / n as f32), mix(a, b, (i + 1) as f32 / n as f32));
            camera.flat(sheet, &[at(p, from), at(q, from), at(q, to), at(p, to)]);
        }
    };
    band(1.62, 1.70, 0.0, TAU, 72);
    band(1.24, 1.26, 0.0, TAU, 72);
    for i in 0..60 {
        let a = i as f32 / 60.0 * TAU;
        if i % 5 == 0 { band(1.31, 1.56, a - 0.022, a + 0.022, 1) } else { band(1.48, 1.56, a - 0.006, a + 0.006, 1) }
    }
    // Second hand by beats: it jumps, and trembles.
    let beats = b * 4.0;
    let step = floor(beats) + swing(part(0.0, 0.35, beats - floor(beats)));
    for (a, long, wide) in [(step / 12.0 * TAU, 1.42, 0.022), (step / 144.0 * TAU + 5.2, 0.95, 0.045)] {
        let tip = at(a, long);
        let side = v3(cos(a), -sin(a), 0.0) * wide;
        camera.flat(sheet, &[place.at + side, at(a, long * 0.8) + side * 1.4, tip, at(a, long * 0.8) - side * 1.4, place.at - side, at(a + TAU / 2.0, 0.25)]);
    }
    limb(sheet, camera, &[(place.at, 0.07), (place.at, 0.07)], 0.0);
    sheet.ink(Ink::Tone(tone));
}

impl Scene for Maid {
    fn go(&mut self, from: Now, to: Now) {
        let (a, b) = (hers(from.bars) * BAR, hers(to.bars) * BAR);
        self.she.hold = if (0.7..2.0).contains(&hers(to.bars)) || hers(to.bars) > 3.0 { v3(-0.7, 0.7, 0.1) } else { V3::ZERO };
        // While time stands still, nothing of her moves.
        if b > a + 1e-5 || to.seconds < 0.1 {
            self.she.go(a, b.max(a + 1e-3), &Air { wind: v3(0.3, 0.0, 0.0), ..Air::default() }, &act);
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let (b, own) = (now.bars, hers(now.bars));
        // Which of the two times it is that stands still, and how much of it is over.
        let is_still = STILL.iter().any(|(from, to)| (*from..*to).contains(&b));
        let angle = -1.15 + 1.05 * smooth(part(0.0, 2.0, b)) + 2.6 * smooth(part(2.05, 4.0, b)) - TAU * smooth(part(6.0, 7.0, b)) + 3.783 * smooth(part(4.0, 5.6, b)) + 0.5 * smooth(part(7.0, 8.0, b));
        let near = 1.0 + 0.35 * (1.0 - smooth(part(0.0, 1.0, b))) - 0.30 * smooth(part(2.0, 2.6, b)) + 0.30 * smooth(part(3.6, 4.4, b)) - 0.25 * smooth(part(6.0, 6.3, b)) + 0.15 * smooth(part(6.8, 7.4, b));
        let (far, high) = (7.6 * near, mix(0.9, 1.9, smooth(part(2.0, 3.0, b)) * (1.0 - smooth(part(3.4, 4.2, b)))) + 0.9 * smooth(part(6.0, 6.5, b)) * (1.0 - smooth(part(6.6, 7.2, b))));
        let camera = Camera::new(frame, v3(sin(angle) * far, high, cos(angle) * far), v3(0.0, 0.98, 0.0), 8.2 + 0.05 * hit(now.beat(), 6.0), 0.0);
        sheet.flood(Ink::WHITE);
        clock(sheet, &camera, own, 0.50);
        self.she.draw(sheet, &camera, 0.0, 1.0);
        knives(sheet, &camera, own);
        // Time stands still: everything is the other way round, as on a negative.
        if is_still {
            sheet.flood(Ink::Flip);
        }
        for (from, to) in STILL {
            for at in [from, to] {
                let flash = hit(b - at, 9.0);
                if flash > 0.02 {
                    sheet.flood(Ink::Veil(if at == from { 1.0 } else { 0.0 }, flash * 0.8));
                }
            }
        }
        let dark = leave(part(7.7, 8.0, b));
        if dark > 0.0 {
            sheet.flood(Ink::Veil(0.0, dark));
        }
    }
}
