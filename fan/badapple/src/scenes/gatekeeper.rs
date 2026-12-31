//! The gatekeeper mows, and what falls is the picture: each cut leaves another half of it the other way round.

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{P2, Place, TAU, V3, arrive, drift, hit, leave, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::Ink;
use luneo_beam_shadow::solid::Camera;

use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::scenery::{grass, ground, half, hills, petals};
use crate::score::BAR;

pub struct Gatekeeper {
    she: Figure,
}

impl Gatekeeper {
    pub fn new() -> Self {
        Self { she: Figure::new(Who::Gatekeeper) }
    }
}

/// When she cuts, where the line goes through and how it lies.
const CUTS: [(f32, P2, f32); 9] = [
    (1.0, p2(0.0, 0.0), 0.50), (2.0, p2(0.1, 0.05), -0.65), (3.0, p2(-0.2, 0.0), 1.45), (3.5, p2(0.0, -0.1), 0.10), (4.0, p2(0.1, 0.0), -1.05), (5.0, p2(0.0, 0.1), 0.80), (6.0, p2(-0.1, 0.0), -0.35), (6.5, p2(0.2, 0.0), 1.25),
    (7.0, p2(0.0, 0.0), -0.80),
];

const REST: Pose = Pose { elbows: [0.4, 0.7], look: 0.25, hands: [v3(0.27, -0.33, 0.03), v3(-0.34, -0.12, 0.06)], ..Pose::STAND };
const RAISED: Pose = Pose { twist: -0.70, lean: -0.08, look: 0.5, elbows: [0.7, 0.9], hands: [v3(-0.02, -0.06, 0.30), v3(-0.38, 0.18, 0.02)], feet: [v3(0.12, 0.0, 0.14), v3(-0.14, 0.0, -0.10)], ..Pose::STAND };
const MOWN: Pose = Pose { twist: 0.85, bow: 0.30, lean: 0.10, look: -0.3, elbows: [0.6, 0.6], hands: [v3(0.36, -0.16, 0.02), v3(0.08, -0.16, 0.34)], feet: [v3(0.17, 0.0, 0.10), v3(-0.19, 0.0, -0.10)], ..Pose::STAND };
const OVER: Pose = Pose { bow: -0.15, nod: -0.2, elbows: [0.9, 0.9], hands: [v3(0.31, 0.30, 0.04), v3(-0.31, 0.32, 0.02)], feet: [v3(0.10, 0.0, 0.10), v3(-0.12, 0.0, -0.12)], ..Pose::STAND };

/// The last cut that is over at `b`, and how long; and how long it is until the next.
fn around(b: f32) -> (Option<(usize, f32)>, f32) {
    let last = CUTS.iter().rposition(|c| c.0 <= b);
    let next = CUTS.iter().find(|c| c.0 > b).map_or(9.0, |c| c.0 - b);
    (last.map(|i| (i, b - CUTS[i].0)), next)
}

/// 0: she rests, 1: raised, 2: through.
fn stroke(b: f32) -> f32 {
    let (last, next) = around(b);
    // The blade is through the middle when the beat comes.
    let swing = 1.0 + smooth(part(0.09, -0.10, next)) ;
    let raise = smooth(part(0.42, 0.10, next));
    let after = last.map_or(0.0, |(_, age)| mix(mix(1.5, 2.0, arrive(part(0.0, 0.12, age))), 0.0, smooth(part(0.22, 0.60, age))));
    if next < 0.09 { swing } else { after.max(raise) }
}

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    let s = stroke(b);
    let high = if around(b).0.is_some_and(|(i, _)| i % 3 == 1) { OVER } else { RAISED };
    let pose = if s <= 1.0 { REST.mix(&high, s) } else { high.mix(&MOWN, s - 1.0) };
    let turn = 0.35 + 0.25 * drift(b * 0.3) + TAU * smooth(part(4.1, 4.8, b)) - TAU * smooth(part(7.1, 7.7, b));
    (Place::HOME.yaw(turn), pose)
}

impl Scene for Gatekeeper {
    fn go(&mut self, from: Now, to: Now) {
        let s = stroke(to.bars);
        let (rest, up, through) = (v3(-0.25, 1.0, 0.1), v3(-0.75, 0.75, -0.25), v3(0.85, -0.10, 0.55));
        // Over her head it goes, and down on the other side.
        let hold = if s <= 1.0 { rest.mix(up, s) } else { up.mix(v3(0.0, 0.55, 0.9), ((s - 1.0) * 2.0).min(1.0)).mix(through, ((s - 1.0) * 2.0 - 1.0).max(0.0)) };
        let (place, _) = act(to.seconds);
        self.she.hold = (place.point(hold) - place.at).unit();
        self.she.go(from.seconds, to.seconds, &Air { wind: v3(0.9 + 0.5 * drift(to.seconds * 0.5), 0.0, 0.2), ..Air::default() }, &act);
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, b) = (&mut *paper.sheet, now.bars);
        let (last, _) = around(b);
        // A cut goes through the camera, too.
        let push = last.map_or(0.0, |(i, age)| hit(age, 6.0) * if i % 2 == 0 { 1.0 } else { -1.0 });
        let frame = paper.frame.seen(p2(0.0, 0.0), 1.0 + 0.05 * push.abs(), 0.05 * push);
        let c = part(0.0, 8.0, b);
        let far = mix(8.6, 6.6, smooth(part(0.0, 4.0, b))) + 1.6 * smooth(part(4.0, 5.0, b)) * (1.0 - smooth(part(5.6, 6.8, b)));
        let camera = Camera::new(frame, v3(mix(-2.6, 2.6, c), 0.60, far), v3(0.0, 0.98, 0.0), 8.0, 0.0);
        sheet.flood(Ink::WHITE);
        let foot = camera.see(V3::ZERO).map_or(p2(0.0, 0.0), |f| f.0);
        let along = c * 2.4;
        ground(sheet, &frame, Ink::Tone(0.80), |x| foot.y + 0.42 + 0.20 * hills(x * 0.8 + along, 1.0));
        ground(sheet, &frame, Ink::Tone(0.58), |x| foot.y + 0.18 + 0.14 * hills(x + along * 1.8, 4.0));
        let field = |x: f32| foot.y - 0.01 + 0.03 * sin(x * 1.7 + along * 3.0);
        ground(sheet, &frame, Ink::BLACK, field);
        grass(sheet, &frame, Ink::BLACK, now.seconds, along * 3.0, 0.34, field);
        self.she.draw(sheet, &camera, 0.0, 1.0);
        petals(sheet, &camera, now.seconds + 40.0, 70, v3(2.0, -0.35, 0.3), 0.036);
        let frame = paper.frame;
        if let Some((i, _)) = last {
            // The last three of them hold.
            for (n, cut) in CUTS.iter().enumerate().take(i + 1).skip((i + 1).saturating_sub(3)) {
                let age = b - cut.0;
                let turned = cut.2 + 0.10 * age;
                half(sheet, &frame, cut.1, turned);
                sheet.ink(Ink::Flip);
                // The blade's way: a line that closes from its ends.
                let wide = 0.10 * hit(age, 9.0);
                if n == i && wide > 0.002 {
                    let (way, side) = (p2(luneo_beam_shadow::math::cos(turned), sin(turned)), p2(-sin(turned), luneo_beam_shadow::math::cos(turned)));
                    let long = 3.2;
                    frame.add(sheet, [cut.1 - way * long, cut.1 + side * wide, cut.1 + way * long, cut.1 - side * wide]);
                    sheet.ink(Ink::WHITE);
                }
            }
        }
        let out = leave(part(7.6, 8.0, b));
        if out > 0.0 {
            sheet.flood(Ink::Veil(1.0, out));
        }
    }
}
