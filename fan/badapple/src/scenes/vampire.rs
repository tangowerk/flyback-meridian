//! Wings before the moon, and then there is nobody, only bats.

use luneo_beam_shadow::body::{HIP, Pose};
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{Dice, Place, TAU, arrive, cos, drift, hit, leave, mix, p2, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::Camera;

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{cloud, moon, stars};
use crate::score::BAR;

pub struct Vampire {
    she: Figure,
}

impl Vampire {
    pub fn new() -> Self {
        Self { she: Figure::new(Who::Vampire) }
    }
}

/// When she falls apart.
const APART: f32 = 5.0;

/// Hands crossed on her breast, feet together: folded.
const FOLDED: Pose =
    Pose { nod: 0.55, bow: 0.15, elbows: [0.2, 0.2], toes: [1.1, 1.1], hands: [v3(-0.05, -0.12, 0.13), v3(0.05, -0.14, 0.14)], feet: [v3(0.03, 0.04, 0.0), v3(-0.03, 0.02, -0.03)], ..Pose::STAND };
const OPEN: Pose = Pose { nod: -0.35, bow: -0.12, elbows: [0.7, 0.7], toes: [1.1, 1.2], hands: [v3(0.29, -0.33, 0.03), v3(-0.29, -0.32, 0.03)], feet: [v3(0.03, 0.06, 0.02), v3(-0.05, 0.22, -0.10)], ..Pose::STAND };
const POINT: Pose = Pose { hip: v3(0.0, HIP, 0.0), nod: -0.05, look: -0.5, twist: 0.25, elbows: [0.9, 0.5], toes: [1.1, 1.2], hands: [v3(0.29, -0.33, 0.0), v3(-0.20, 0.40, 0.04)], feet: [v3(0.04, 0.14, 0.04), v3(-0.04, 0.0, -0.06)], ..Pose::STAND };

/// How far her wings are open: once with a bang, and then a stroke with every second beat.
fn wings(b: f32) -> f32 {
    let open = swing(part(1.0, 1.35, b));
    open * (0.86 + 0.16 * sin(b * TAU * 2.0) * smooth(part(1.6, 2.2, b)))
}

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    const KEYS: [(f32, Pose); 8] = [(0.0, FOLDED), (0.9, FOLDED), (1.3, OPEN), (2.6, OPEN), (3.1, POINT), (4.1, POINT), (4.4, dance::RING), (4.95, OPEN)];
    let up = 0.10 + 0.28 * smooth(part(1.0, 2.5, b)) - 0.05 * cos(b * TAU * 2.0) * smooth(part(1.6, 2.2, b)) + 0.04 * drift(seconds * 0.7);
    let turn = 0.12 * drift(seconds * 0.4) - 0.45 * smooth(part(2.6, 3.4, b)) + (TAU + 0.45) * smooth(part(3.9, 4.9, b));
    (Place::at(v3(0.0, up, 0.0)).yaw(turn), Pose::along(&KEYS, b))
}

/// All of them come from where she was, circle, and in the end they are everywhere.
fn bats(sheet: &mut Sheet, camera: &Camera, b: f32) {
    let age = b - APART;
    let burst = arrive(part(0.0, 1.1, age));
    let last = leave(part(1.4, 2.6, age));
    for i in 0..86 {
        let mut dice = Dice::new(i * 5 + 3);
        // Within her outline first: more of them at the skirt and the wings.
        let from = v3(dice.range(-1.0, 1.0) * dice.range(0.15, 0.55), dice.range(0.35, 1.75), dice.range(-0.1, 0.1));
        let (a, r) = (dice.one() * TAU + age * dice.range(0.8, 1.7), dice.range(0.7, 2.3));
        let round = v3(cos(a) * r, 1.0 + dice.range(-0.75, 0.75) + 0.35 * sin(a * 1.3) + 0.4 * age, sin(a) * r * 0.8);
        let at = from.mix(round, burst);
        // They come at us, one after the other.
        let to_us = leave((last * dice.range(1.0, 2.2)).min(1.0));
        let at = at.mix(camera.place.at + v3(dice.range(-0.55, 0.55), dice.range(-0.40, 0.40), -1.0), to_us);
        let flap = sin(age * BAR * dice.range(26.0, 36.0) + dice.one() * TAU);
        let s = 0.17 * dice.range(0.7, 1.3) * (0.4 + 0.6 * part(0.0, 0.12, age));
        props::bat(sheet, camera, &Place::at(at).roll(0.5 * sin(a)), flap, s);
    }
    sheet.ink(Ink::BLACK);
}

/// Before she wakes they come by, a few at a time, from left to right.
fn swarm(sheet: &mut Sheet, camera: &Camera, seconds: f32) {
    for i in 0..26 {
        let mut dice = Dice::new(i * 7 + 1);
        let way = dice.one() * 5.0 + seconds * dice.range(1.5, 2.6);
        let x = way % 5.0 - 2.5;
        let at = v3(x, 1.12 + dice.range(-0.95, 0.95) + 0.12 * sin(way * 3.0), dice.range(-1.0, 1.0));
        props::bat(sheet, camera, &Place::at(at).roll(0.35 * cos(way * 3.0)), sin(seconds * dice.range(24.0, 32.0) + i as f32), 0.13 * dice.range(0.7, 1.4));
    }
    sheet.ink(Ink::Flip);
}

/// The three strokes of the drums, in bars: with each the picture is the other way round.
const STROKES: [f32; 4] = [4.0, 4.1875, 4.375, 4.625];

impl Scene for Vampire {
    fn go(&mut self, from: Now, to: Now) {
        self.she.open = wings(to.bars).max(0.0);
        if to.bars < APART + 0.1 {
            self.she.go(from.seconds, to.seconds, &Air { wind: v3(0.4, 0.6, 0.0), thick: 2.0, pull: 4.0 }, &act);
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let beat = hit(now.beat(), 6.0);
        // A long way towards her, and round her once she flies.
        let near = smooth(part(0.0, 2.0, b));
        let angle = 0.35 * sin(b * 0.8);
        let far = mix(9.0, 6.8, near) + 0.8 * smooth(part(5.0, 7.0, b));
        let camera = Camera::new(frame, v3(sin(angle) * far, mix(0.7, 0.35, near), cos(angle) * far), v3(0.0, 1.12, 0.0), 8.2 + 0.06 * beat, 0.08 * drift(b * 0.6));
        stars(sheet, &frame, Ink::Tone(0.7), now.seconds * 0.15, 70, 0.0);
        let r = 1.17 + 0.02 * beat + 0.12 * near;
        let at = p2(-0.25 * sin(angle), 0.10);
        // The light around it.
        for i in (1..=5).rev() {
            moon(sheet, &frame, at, r + 0.07 * i as f32, Ink::Veil(1.0, 0.055));
        }
        moon(sheet, &frame, at, r, Ink::WHITE);
        for i in 0..4 {
            let x = (now.seconds * (0.15 + 0.05 * i as f32) + i as f32 * 0.29) % 1.0 * 6.0 - 3.0;
            cloud(sheet, &frame, p2(x, 0.72 - 0.52 * i as f32), 1.7, i + 70);
            sheet.ink(Ink::Veil(0.0, 0.45 + 0.05 * i as f32));
        }
        if b < APART {
            self.she.draw(sheet, &camera, 0.0, 1.0);
        } else {
            bats(sheet, &camera, b);
        }
        if b < 3.2 {
            swarm(sheet, &camera, now.seconds);
        }
        if STROKES.iter().filter(|at| b >= **at).count() % 2 == 1 {
            sheet.flood(Ink::Flip);
        }
        let flash = hit(b - 1.0, 7.0).max(hit(b - APART, 8.0));
        if flash > 0.02 && b >= 1.0 {
            sheet.flood(Ink::Veil(1.0, flash * 0.85));
        }
        let dark = part(7.42, 7.5, b);
        if dark > 0.0 {
            sheet.flood(Ink::Veil(0.0, dark));
        }
        // In the hole after the last stroke the moon comes towards us, and all is light.
        if b >= 7.5 {
            moon(sheet, &frame, p2(0.0, 0.0), 3.0 * leave(part(7.5, 8.0, b)).max(0.10 * swing(part(7.5, 7.56, b))), Ink::WHITE);
        }
    }
}
