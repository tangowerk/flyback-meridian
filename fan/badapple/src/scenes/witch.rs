//! The witch rides through the night: light on dark.

use alloc::vec::Vec;

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, arrive, cos, drift, floor, hit, leave, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};

use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, band, cloud, moon, stars};
use crate::score::BAR;

pub struct Witch {
    she: Figure,
}

impl Witch {
    pub fn new() -> Self {
        let mut she = Figure::new(Who::Witch);
        she.hold = V3::ZERO;
        Self { she }
    }
}

const RIDE: Pose = Pose {
    hip: v3(0.0, 0.80, -0.12), bow: 0.72, nod: -0.62, elbows: [0.5, 0.5], toes: [1.0, 1.15], hands: [v3(0.03, -0.30, 0.24), v3(-0.03, -0.24, 0.32)], feet: [v3(0.09, 0.42, -0.46), v3(-0.08, 0.50, -0.58)], ..Pose::STAND
};

/// Her place, and the broom's, which is one with it: she flies to the right.
fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    let once = TAU * smooth(part(3.55, 4.45, b));
    let at = v3(0.10 * drift(b * 0.35), -0.75 + 0.09 * sin(seconds * 2.1) + 0.05 * drift(b), 0.0);
    // Around the middle between her and the broom, not around the ground.
    let middle = v3(0.0, 0.95, 0.0);
    let place = Place::at(at + middle).yaw(TAU / 4.0 + 0.10 * drift(b * 0.5)).roll(once + 0.14 * drift(b * 0.6 + 2.0)).pitch(0.06 * sin(seconds * 2.1 + 1.0));
    let mut pose = RIDE;
    // She lifts her head and one hand to the hat after the loop.
    let hat = smooth(part(4.7, 5.0, b)) * (1.0 - smooth(part(5.7, 6.1, b)));
    pose = pose.mix(&Pose { bow: 0.25, nod: -0.25, hands: [RIDE.hands[0] + v3(0.0, -0.08, -0.06), v3(-0.12, 0.26, 0.10)], elbows: [0.4, 1.0], ..RIDE }, hat);
    (place.moved(-middle), pose)
}

/// A row of firs and roofs, seen from far. Steps of a grid that goes by.
fn skyline(sheet: &mut Sheet, frame: &Frame, ink: Ink, along: f32, base: f32, large: f32, seed: u32) {
    let step = 0.34 * large;
    let first = floor((along - EDGE.x) / step) as i32 - 1;
    for i in first..first + (2.0 * EDGE.x / step) as i32 + 4 {
        let mut dice = Dice::new((i as u32).wrapping_mul(31) ^ seed);
        let x = i as f32 * step - along + dice.range(-0.1, 0.1) * large;
        let foot = base + 0.10 * large * sin(i as f32 * 0.35 + seed as f32);
        let high = large * dice.range(0.55, 1.0);
        if i.rem_euclid(9) == seed as i32 % 9 {
            // A tower with five roofs.
            for k in 0..5 {
                let (y, w) = (foot + k as f32 * 0.20 * large, large * (0.26 - 0.03 * k as f32));
                frame.add(sheet, [p2(x - w * 0.55, y), p2(x + w * 0.55, y), p2(x + w * 0.5, y + 0.2 * large), p2(x - w * 0.5, y + 0.2 * large)]);
                frame.add(sheet, [p2(x - w * 1.12, y + 0.125 * large), p2(x - w * 0.8, y + 0.13 * large), p2(x + w * 0.8, y + 0.13 * large), p2(x + w * 1.12, y + 0.125 * large), p2(x + w * 0.45, y + 0.21 * large), p2(x - w * 0.45, y + 0.21 * large)]);
            }
            frame.add(sheet, [p2(x - 0.012 * large, foot + large), p2(x + 0.012 * large, foot + large), p2(x, foot + 1.32 * large)]);
        } else {
            for k in 0..4 {
                let (y, w) = (foot + high * (0.10 + 0.20 * k as f32), high * (0.24 - 0.05 * k as f32));
                frame.add(sheet, [p2(x - w, y), p2(x + w, y), p2(x, y + high * 0.36)]);
            }
        }
    }
    let line: Vec<_> = (0..=40).map(|i| (i as f32 / 20.0 - 1.0) * EDGE.x).map(|x| p2(x, base + 0.07 * large + 0.10 * large * sin((x + along) / step * 0.35 + seed as f32))).collect();
    frame.add(sheet, line.into_iter().chain([p2(EDGE.x, -4.0), p2(-EDGE.x, -4.0)]));
    sheet.ink(ink);
}

impl Scene for Witch {
    fn go(&mut self, from: Now, to: Now) {
        // She stands in our picture, so the air goes by.
        let air = Air { wind: v3(-3.6, 0.3 * drift(to.seconds), 0.0), thick: 3.5, pull: 4.5 };
        self.she.go(from.seconds, to.seconds, &air, &act);
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let beat = hit(now.beat(), 6.0);
        let along = now.seconds;
        let come = leave(part(6.0, 7.55, b));
        let shown = frame.seen(p2(0.0, 0.0), 1.0, 0.07 * drift(b * 0.5) + 0.10 * smooth(part(3.4, 4.4, b)));
        stars(sheet, &shown, Ink::WHITE, along * 3.0, 110, 0.22 + 0.5 * smooth(part(5.8, 7.0, b)));
        // The moon stays where it is, so we see how fast she is.
        moon(sheet, &shown, p2(1.05, 0.78), 0.36, Ink::WHITE);
        moon(sheet, &shown, p2(1.20, 0.86), 0.33, Ink::BLACK);
        for i in 0..4 {
            let x = 2.8 - (along * (1.5 + 0.4 * i as f32) + i as f32 * 1.7) % 6.0;
            cloud(sheet, &shown, p2(x, 0.55 - 0.45 * i as f32), 0.9 + 0.2 * i as f32, i + 9);
            sheet.ink(Ink::Tone(0.22 + 0.12 * i as f32));
        }
        let low = -1.02 - 0.5 * smooth(part(2.0, 4.0, b)) + 0.55 * smooth(part(4.6, 6.0, b)) - 2.0 * come;
        skyline(sheet, &shown, Ink::Tone(0.30), along * 0.5, low + 0.25, 0.42, 5);
        skyline(sheet, &shown, Ink::Tone(0.58), along * 1.3, low, 0.72, 2);
        // From the side, a little from below, then from in front of her, until she is over us.
        let round = smooth(part(4.4, 7.0, b));
        let angle = mix(-0.25, 1.32, round) + 0.12 * drift(b * 0.4);
        let far = mix(mix(8.5, 6.2, smooth(part(0.0, 3.0, b))), 1.0, come);
        let target = v3(0.0, 0.10, 0.0);
        let at = target + v3(sin(angle) * far, -0.35 * (1.0 - come) + 0.1 * come, cos(angle) * far);
        // She comes in from the left.
        let enter = -3.2 * (1.0 - arrive(part(0.0, 1.3, b)));
        let camera = Camera::new(frame.seen(p2(-enter, 0.0), 1.0 + 0.008 * beat, 0.0), at, target, 6.6, 0.0);
        let broom = {
            let (place, _) = act(now.seconds);
            Place { at: place.point(v3(0.0, 0.715, 0.0)), x: place.x, y: place.z, z: -place.y }
        };
        props::broom(sheet, &camera, &broom, 1.0);
        sheet.ink(Ink::WHITE);
        self.she.draw(sheet, &camera, 1.0, 0.0);
        // White with the last stroke; and rings for the two notes that lead on.
        let white = part(7.40, 7.5, b);
        if white > 0.0 {
            sheet.flood(Ink::Veil(1.0, white));
        }
        for from in [7.5, 7.75, 7.875] {
            if b >= from {
                band(sheet, &frame, p2(0.0, 0.05), 2.9 * arrive(part(0.0, 0.42, b - from)), 0.22);
            }
        }
    }
}
