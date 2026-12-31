//! All of them run after the apple, over the hills; and in the end they stand there and have it.

use alloc::vec::Vec;

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{Place, TAU, V3, arrive, cos, drift, floor, hit, leave, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::Ink;
use luneo_beam_shadow::solid::Camera;

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{cloud, grass, ground, hills, moon, petals, stars};
use crate::score::BAR;

/// Who runs, a bar each; with the leap at its end she becomes the next.
const RUNNERS: [Who; 10] = [
    Who::Maiden, Who::Witch, Who::Maid, Who::Vampire, Who::Gatekeeper, Who::Flower, Who::Princess, Who::Maiden, Who::Witch, Who::Maiden,
];
/// From here on they stand on the hill.
const HILL: f32 = 10.0;
/// Heights of a person a second.
const SPEED: f32 = 3.1;

pub struct Run {
    /// Those who run, and once more all of them as they stand on the hill.
    all: Vec<Figure>,
    hill: Vec<Figure>,
}

impl Run {
    pub fn new() -> Self {
        Self { all: Who::ALL.into_iter().map(figure).collect(), hill: Vec::new() }
    }
}

fn figure(who: Who) -> Figure {
    let mut she = Figure::new(who);
    (she.hold, she.open) = (V3::ZERO, 0.9);
    she
}

fn runner(b: f32) -> usize {
    RUNNERS[(b.max(0.0) as usize).min(RUNNERS.len() - 1)] as usize
}

/// How high she is above the ground, and how much of it is a leap.
fn leap(b: f32) -> (f32, f32) {
    // It goes over the end of the bar.
    let t = (b + 0.28) % 1.0 / 0.56;
    if t < 1.0 && b > 0.5 { (0.62 * 4.0 * t * (1.0 - t), smooth(part(0.0, 0.22, t)) * (1.0 - smooth(part(0.78, 1.0, t)))) } else { (0.0, 0.0) }
}

fn act(seconds: f32) -> (Place, Pose) {
    let b = seconds / BAR;
    let (up, share) = leap(b);
    let pose = dance::run(b * 4.0 / 2.0).mix(&dance::BOUND, share);
    (Place::at(v3(0.0, up, 0.0)).yaw(TAU / 4.0 + 0.10), pose)
}

/// Seven places on the hill, each with light around it. She with the wings is in the middle and flies: they need the room above the others.
fn spot(i: usize) -> V3 {
    let x = i as f32 - 3.0;
    v3(x * 0.68, if i == 3 { 0.66 } else { -0.050 * x * x }, 0.0)
}

/// How far the hats reach above the middle of the head: there is where the apple goes.
const HIGH: [f32; 7] = [0.30, 0.46, 0.27, 0.28, 0.30, 0.25, 0.28];

/// Which of them has the apple, and when it goes on to the next one: a beat each.
const PASS: f32 = 12.0;

fn act_on_hill(seconds: f32, i: usize) -> (Place, Pose) {
    let b = seconds / BAR;
    let mine = PASS + i as f32 * 0.25;
    // Hands up for the apple, and all together at the end.
    const TAKE: Pose = Pose { elbows: [0.6, 0.6], nod: -0.35, hands: [v3(0.29, 0.31, 0.02), v3(-0.29, 0.31, 0.02)], ..Pose::STAND };
    let own = [dance::LIFT, dance::CALM, dance::CURTSY, dance::RING, dance::UP.mirror(), dance::CALM.mirror(), dance::LIFT.mirror()][i];
    let take = smooth(part(mine - 0.3, mine - 0.05, b)) * (1.0 - smooth(part(mine + 0.15, mine + 0.5, b)));
    let end = smooth(part(14.0, 14.5, b));
    let mut pose = own.mix(&if i < 3 { dance::CALM } else { dance::CALM.mirror() }, smooth(part(11.2, 11.8, b))).mix(&TAKE, take).mix(&[dance::LIFT, dance::UP, dance::UP, dance::RING, dance::UP.mirror(), dance::UP.mirror(), dance::LIFT.mirror()][i], end);
    pose.hip.y += 0.020 * sin(b * TAU * 2.0 + i as f32);
    // They sway with the tune, each a little later than the one beside her.
    pose.lean += 0.10 * sin(b * TAU + i as f32 * 0.7);
    pose.twist += 0.25 * sin(b * TAU + i as f32 * 0.7 + 1.0);
    let turn = 0.30 * sin(b * TAU * 0.5 + i as f32 * 0.9) + (3.0 - i as f32) * 0.08 + TAU * smooth(part(13.9, 14.8, b)) * if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    (Place::at(spot(i)).yaw(turn), pose)
}

impl Scene for Run {
    fn go(&mut self, from: Now, to: Now) {
        let b = to.bars;
        if b < HILL {
            let i = runner(b);
            if runner(from.bars) != i || from.bars < 0.05 {
                self.all[i].jump();
            }
            self.all[i].go(from.seconds, to.seconds, &Air { wind: v3(-SPEED * 0.9, 0.0, 0.0), thick: 3.2, pull: 5.0 }, &act);
        }
        let wind = v3(1.8 + 1.3 * drift(to.seconds * 0.6), 0.1, 0.2);
        let air = Air { wind, ..Air::default() };
        // One after the other gets ready while the last ones run.
        let i = self.hill.len();
        if i < Who::ALL.len() && b > 7.4 + 0.3 * i as f32 {
            let count = if b < HILL { 1 } else { Who::ALL.len() - i };
            (i..i + count).for_each(|i| self.hill.push(figure(Who::ALL[i]).ready(HILL * BAR, &air, &|t| act_on_hill(t, i))));
        }
        if b < HILL {
            return;
        }
        for (i, f) in self.hill.iter_mut().enumerate() {
            f.go(from.seconds, to.seconds, &air, &|t| act_on_hill(t, i));
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let beat = hit(now.beat(), 6.0);
        if b < HILL {
            // Every two bars black and white change, with the leap.
            let is_dark = (b as usize / 2) % 2 == 1;
            let (up, _) = leap(b);
            let camera = Camera::new(frame, v3(0.6 * sin(b * 0.5), 0.75, mix(7.6, 6.4, smooth(b / HILL))), v3(0.28, 0.92 + up * 0.5, 0.0), 7.4, 0.035 * sin(b * TAU));
            let foot = camera.see(v3(0.0, 0.0, 0.0)).map_or(p2(0.0, -1.0), |f| f.0);
            sheet.flood(Ink::WHITE);
            let along = now.seconds * SPEED;
            moon(sheet, &frame, p2(0.85 - 0.12 * b, 0.55), 0.42 + 0.01 * beat, Ink::Tone(0.86));
            for i in 0..3 {
                let x = 3.0 - (along * (0.10 + 0.05 * i as f32) + i as f32 * 2.3) % 6.0;
                cloud(sheet, &frame, p2(x, 0.95 - 0.33 * i as f32), 1.3, i + 90);
                sheet.ink(Ink::Tone(0.92));
            }
            ground(sheet, &frame, Ink::Tone(0.82), |x| foot.y + 0.62 + 0.26 * hills(x * 0.8 + along * 0.12, 2.0));
            ground(sheet, &frame, Ink::Tone(0.62), |x| foot.y + 0.32 + 0.20 * hills(x + along * 0.30, 5.0));
            // Under her feet it is level: she runs on it.
            let field = |x: f32| foot.y - 0.01 + 0.05 * (1.0 - cos((x + along * 0.93) * 1.2)) * part(0.5, 1.6, (x - foot.x).abs());
            ground(sheet, &frame, Ink::BLACK, field);
            grass(sheet, &frame, Ink::BLACK, now.seconds, along * 0.93, 0.13, field);
            self.all[runner(b)].draw(sheet, &camera, 0.0, 1.0);
            // The apple hops on before her, with every beat.
            let t = now.beat();
            let at = v3(1.02 + 0.10 * drift(b), 0.16 + 0.75 * 4.0 * t * (1.0 - t), 0.0);
            props::apple(sheet, &camera, &Place::at(at).roll(-now.seconds * 7.0).pitch(0.2), 0.19);
            sheet.ink(Ink::BLACK);
            petals(sheet, &camera, now.seconds, 40, v3(-3.4, -0.2, 0.1), 0.030);
            if is_dark {
                sheet.flood(Ink::Flip);
            }
            return;
        }
        // Night on the hill, and a moon that rises behind all of them.
        let c = part(HILL, 16.0, b);
        let far = mix(8.4, 12.6, smooth(part(0.0, 0.55, c)));
        let camera = Camera::new(frame, v3(mix(-3.4, 2.2, smooth(c)), 0.6, far - 0.25 * beat), v3(mix(-0.9, 0.0, smooth(part(0.0, 0.5, c))), 0.98, 0.0), 8.6, 0.0);
        stars(sheet, &frame, Ink::Tone(0.8), now.seconds * 1.2, 80, 0.10);
        let foot = camera.see(v3(0.0, 0.0, 0.0)).map_or(p2(0.0, -1.0), |f| f.0);
        moon(sheet, &frame, p2(foot.x * 0.5, mix(-0.55, 0.06, arrive(part(0.0, 0.45, c)))), 1.80 + 0.015 * beat, Ink::WHITE);
        for i in 0..3 {
            let x = (now.seconds * (0.16 + 0.05 * i as f32) + i as f32 * 0.4) % 1.0 * 6.0 - 3.0;
            cloud(sheet, &frame, p2(x, 1.0 - 0.38 * i as f32), 1.7, i + 60);
            sheet.ink(Ink::Veil(0.0, 0.45));
        }
        let scale = 8.6 / far;
        let hill = |x: f32| foot.y - 0.005 - 0.050 * (x - foot.x) * (x - foot.x) / 0.46 / scale;
        // Behind them: before them they would make holes.
        petals(sheet, &camera, now.seconds, 110, v3(2.6, -0.5, 0.3), 0.060);
        for f in &self.hill {
            f.draw(sheet, &camera, 0.0, 1.0);
        }
        ground(sheet, &frame, Ink::BLACK, hill);
        grass(sheet, &frame, Ink::BLACK, now.seconds, 0.0, 0.17, hill);
        // The apple goes from hand to hand, and then up.
        if b >= PASS - 0.5 {
            let n = (b - PASS) * 4.0;
            let hands = |i: usize| self.hill[i].joints.head.at + v3(0.0, HIGH[i], 0.0);
            let at = if n < 0.0 {
                hands(0) + v3(-1.6 * -n / 2.0, 1.0 * -n / 2.0, 0.0)
            } else if n < 6.0 {
                let (i, t) = (floor(n) as usize, n - floor(n));
                hands(i).mix(hands(i + 1), smooth(t)) + v3(0.0, 0.45 * 4.0 * t * (1.0 - t), 0.0)
            } else {
                let t = part(6.0, 11.0, n);
                hands(6).mix(v3(0.0, 2.78, 0.0), smooth(t)) + v3(0.0, 0.35 * sin(t * TAU / 2.0), 0.0)
            };
            props::apple(sheet, &camera, &Place::at(at).roll(b * 5.0).pitch(0.2), 0.17);
            sheet.ink(Ink::BLACK);
        }
        let flash = hit(b - HILL, 6.0);
        if flash > 0.02 {
            sheet.flood(Ink::Veil(1.0, flash * 0.9));
        }
        let dark = leave(part(15.2, 16.0, b));
        if dark > 0.0 {
            sheet.flood(Ink::Veil(0.0, dark));
        }
    }
}
