//! Sunflowers and a parasol, which is a wheel for whoever looks from above.

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::curve::disc;
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, arrive, cos, drift, hit, leave, mix, p2, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{grass, ground, petals};
use crate::score::BAR;

pub struct Flower {
    she: Figure,
}

impl Flower {
    pub fn new() -> Self {
        Self { she: Figure::new(Who::Flower) }
    }
}

const HOLD: Pose = Pose { elbows: [0.5, 0.6], nod: 0.08, look: 0.2, hands: [v3(0.27, -0.32, 0.02), v3(-0.27, -0.22, 0.10)], ..Pose::STAND };
const PROUD: Pose = Pose { elbows: [1.25, 0.6], nod: -0.15, look: 0.35, lean: 0.05, hands: [v3(0.13, -0.27, 0.02), v3(-0.27, -0.22, 0.10)], ..Pose::STAND };

/// Bars at which the parasol opens, and at which we are above her.
const OPENS: f32 = 1.0;
const ABOVE: f32 = 4.0;

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    const KEYS: [(f32, Pose); 6] = [(0.0, HOLD), (0.8, HOLD), (1.4, PROUD), (2.6, PROUD), (3.4, dance::CURTSY), (4.0, HOLD)];
    let mut pose = Pose::along(&KEYS, b);
    pose.hands[1] = HOLD.hands[1];
    (Place::HOME.yaw(-0.9 + 1.1 * smooth(part(0.0, 1.5, b)) + TAU * smooth(part(1.3, 2.3, b)) + 0.2 * drift(b * 0.4) + TAU * smooth(part(2.4, 3.8, b))), pose)
}

/// Sunflowers in rows to both sides. All look at her, and nod with the beat.
fn field(sheet: &mut Sheet, camera: &Camera, b: f32, is_front: bool) {
    let nod = 0.22 * hit(b * 4.0 % 1.0, 4.0);
    for i in 0..22 {
        let mut dice = Dice::new(i * 3 + 1);
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let z = if is_front { dice.range(0.9, 1.9) } else { dice.range(-2.6, -0.4) };
        let x = side * (if is_front { 0.75 } else { 0.45 } + dice.one() * 1.9);
        if is_front && i > 7 {
            break;
        }
        let high = dice.range(0.55, 1.15) * if is_front { 0.75 } else { 1.0 };
        let sway = 0.08 * drift(b * 0.7 + x) + 0.07 * sin(b * TAU + x * 2.0);
        let head = Place::at(v3(x + sway, high, z)).yaw(-side * 0.45 + 0.3 * drift(i as f32 * 1.7)).pitch(-0.12 + nod);
        props::sunflower(sheet, camera, v3(x, -0.02, z), &head, 1.0);
    }
}

/// Seen from above: wedges, every second one the other way round, and rings that go outwards with the beat.
fn wheel(sheet: &mut Sheet, frame: &Frame, b: f32, large: f32) {
    let turn = b * 0.9 + 0.35 * swing(part(0.0, 0.6, b * 4.0 % 1.0));
    let at = |a: f32, r: f32| p2(sin(a) * r, cos(a) * r);
    const N: usize = 16;
    let step = TAU / N as f32;
    let scallop = |a0: f32, r: f32| (0..=6).map(move |k| k as f32 / 6.0).map(move |t| at(a0 + t * step, r * (1.0 - 0.10 * sin(t * TAU / 2.0))));
    for i in (0..N).step_by(2) {
        let a = turn + i as f32 * step;
        frame.add(sheet, [p2(0.0, 0.0)].into_iter().chain(scallop(a, large)));
    }
    sheet.ink(Ink::Flip);
    // Rings of the same shape: inside of each it is the other way round.
    for k in 0..4 {
        let r = large * ((k as f32 + b * 2.0 % 1.0) / 4.0);
        for i in 0..N {
            frame.add(sheet, [p2(0.0, 0.0)].into_iter().chain(scallop(turn + i as f32 * step, r)));
        }
        sheet.ink(Ink::Flip);
    }
    // The outermost one has left, and a new one begins in the middle: what was dark stays dark.
    if (b * 2.0) as usize % 2 == 1 {
        sheet.flood(Ink::Flip);
    }
    frame.add(sheet, disc(p2(0.0, 0.0), 0.05));
    sheet.ink(Ink::Flip);
}

impl Scene for Flower {
    fn go(&mut self, from: Now, to: Now) {
        let b = to.bars;
        self.she.open = 0.02 + 0.98 * swing(part(OPENS, OPENS + 0.28, b)).clamp(0.0, 1.06);
        // Closed it is a stick at her side, then up it goes and over her head; above her it stands straight.
        let up = smooth(part(0.55, 1.0, b));
        let straight = smooth(part(3.0, 3.9, b));
        self.she.hold = v3(-0.25, -0.96, 0.05).mix(v3(0.0, 0.97, -0.25 + 0.20 * straight).mix(v3(0.05, 1.0, 0.0), straight), up).unit();
        if b < ABOVE + 1.0 {
            self.she.go(from.seconds, to.seconds, &Air { wind: v3(0.5 + 0.4 * drift(to.seconds * 0.6), 0.0, 0.1), ..Air::default() }, &act);
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        sheet.flood(Ink::WHITE);
        if b < ABOVE {
            // Up and over her: from the side until we look down on the parasol.
            let rise = leave(part(2.7, ABOVE, b));
            let a = mix(0.03, 1.50, rise);
            let far = mix(mix(8.4, 6.9, smooth(part(0.0, 2.6, b))), 4.0, rise);
            let target = v3(0.0, mix(0.92, 1.7, rise), 0.0);
            let camera = Camera::new(frame, target + v3((mix(-0.75, 0.55, smooth(part(0.0, 3.2, b))) + 0.1 * drift(b * 0.5)) * far * cos(a), sin(a) * far, cos(a) * far), target, mix(7.6, 9.0, rise), 0.0);
            let foot = camera.see(V3::ZERO).map_or(p2(0.0, -4.0), |f| f.0);
            let line = |x: f32| foot.y + 0.03 - 0.02 * x * x - 3.0 * rise;
            // The sun.
            frame.add(sheet, disc(p2(0.95, 0.75 + rise * 2.0), 0.36));
            sheet.ink(Ink::Tone(0.86));
            ground(sheet, &frame, Ink::Tone(0.72), |x| line(x) + 0.20 + 0.05 * sin(x * 1.3 + 1.0));
            field(sheet, &camera, b, false);
            sheet.ink(Ink::Tone(0.35));
            ground(sheet, &frame, Ink::BLACK, line);
            grass(sheet, &frame, Ink::BLACK, now.seconds, 0.0, 0.10 * (1.0 - rise), line);
            self.she.draw(sheet, &camera, 0.0, 1.0);
            field(sheet, &camera, b, true);
            sheet.ink(Ink::BLACK);
            petals(sheet, &camera, now.seconds + 90.0, 80, v3(1.7, -0.45, 0.2), 0.042);
        }
        let open = arrive(part(ABOVE - 0.12, ABOVE + 0.9, b));
        if open > 0.0 {
            if b >= ABOVE {
                sheet.flood(Ink::Tone(1.0));
            }
            let large = mix(0.95, 2.9, open);
            let middle = p2(0.45 * sin(b * 1.3), 0.30 * cos(b * 1.7)) * part(4.5, 6.0, b);
            let seen = frame.seen(p2(0.0, 0.0) - middle, 1.0 + 0.05 * hit(now.beat(), 5.0), 0.0);
            wheel(sheet, &seen, b, large);
            // Sunflowers come up out of its middle, and grow until there is only the next wheel.
            let camera = Camera::new(seen, v3(0.0, 0.0, 10.0), V3::ZERO, 10.0, 0.0);
            for i in 0..3 {
                let t = part(0.0, 1.0, b - 5.0 - i as f32);
                if t > 0.0 && t < 1.0 {
                    let s = 0.9 * swing(part(0.0, 0.2, t)) + 22.0 * leave(part(0.15, 1.0, t));
                    // Its disc is the hole through which one sees the wheel behind.
                    props::rays(sheet, &camera, &Place::HOME.roll(b * 1.5 * if i == 1 { -1.0 } else { 1.0 }), s * 1.06);
                    sheet.ink(Ink::Tone(if i == 1 { 0.0 } else { 1.0 }));
                    props::rays(sheet, &camera, &Place::HOME.roll(b * 1.5 * if i == 1 { -1.0 } else { 1.0 }), s);
                    sheet.ink(Ink::Tone(if i == 1 { 1.0 } else { 0.0 }));
                }
            }
        }
        let out = leave(part(7.7, 8.0, b));
        if out > 0.0 {
            sheet.flood(Ink::Veil(1.0, out));
        }
    }
}
