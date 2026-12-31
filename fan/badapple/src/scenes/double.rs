//! Two dancers and a border between black and white, that goes through both of them; then a kaleidoscope, then very many.

use alloc::vec::Vec;

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::curve::disc;
use luneo_beam_shadow::math::{Place, TAU, V3, arrive, cos, floor, hit, mix, p2, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::Ink;
use luneo_beam_shadow::solid::Camera;

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::scenery::{band, half};
use crate::score::BAR;

/// Two bars each: who dances with whom.
const PAIRS: [[Who; 2]; 8] = [
    [Who::Maiden, Who::Witch], [Who::Maid, Who::Vampire], [Who::Gatekeeper, Who::Flower], [Who::Princess, Who::Maiden], [Who::Maiden, Who::Maiden], [Who::Witch, Who::Witch], [Who::Vampire, Who::Vampire], [Who::Maid, Who::Maid],
];

pub struct Double {
    all: Vec<Figure>,
    pair: usize,
    next: Vec<Figure>,
}

impl Double {
    pub fn new() -> Self {
        Self { all: Vec::new(), pair: usize::MAX, next: Vec::new() }
    }
}

const AIR: Air = Air { wind: V3::ZERO, thick: 2.4, pull: 5.0 };

/// Dancer `i` of this pair as she begins.
fn dancer(pair: usize, i: usize) -> Figure {
    let mut she = Figure::new(PAIRS[pair][i]);
    (she.hold, she.open) = (V3::ZERO, 1.0);
    she.ready(pair as f32 * 2.0 * BAR, &AIR, &|t| act(t, i))
}

/// Half as wide as the strip: arms have room in it.
const STRIP: f32 = 0.66;

/// Which part of the scene it is: the two, the kaleidoscope, the many.
const TURNS: f32 = 8.0;
const MANY: f32 = 12.0;

/// Steps by half bars, the same for both.
fn step(b: f32) -> Pose {
    const STEPS: [Pose; 8] = [dance::WIDE, dance::LIFT, dance::BIRD, dance::RING, dance::BACK, dance::LIFT, dance::LOW, dance::RING];
    let halves = b * 2.0;
    let n = floor(halves);
    let at = |i: f32| STEPS[(i as i32).rem_euclid(8) as usize];
    let mut pose = at(n - 1.0).mix(&at(n), smooth(part(0.0, 0.55, halves - n)));
    pose.hip.y += 0.012 * sin(b * TAU * 2.0);
    pose
}

/// Of dancer `i`: she turns about herself, and both about their middle.
/// When they change places, and how long that takes.
const SWAPS: [f32; 5] = [2.5, 4.5, 5.0, 6.5, 7.0];
const SWAP: f32 = 0.46;

/// Who is before the other while they change, and only then.
fn before(b: f32) -> Option<usize> {
    let n = SWAPS.iter().position(|at| (*at..at + SWAP).contains(&b))?;
    // Half a turn each time: once it is the one, and then the other.
    Some(n % 2)
}

fn act(seconds: f32, i: usize) -> (Place, Pose) {
    let b = seconds / BAR;
    if b >= TURNS {
        let turn = 0.35 * sin(b * 1.7) + TAU * (floor(b) + smooth(part(0.45, 1.0, b - floor(b))));
        return (Place::HOME.yaw(turn), step(b));
    }
    let side = if i == 0 { 1.0f32 } else { -1.0 };
    let swaps: f32 = SWAPS.into_iter().map(|at| smooth(part(at, at + SWAP, b))).sum();
    let a = 0.16 * sin(b * 1.2) + TAU / 2.0 * swaps;
    let r = 0.70;
    let at = v3(cos(a) * side * r, 0.0, sin(a) * side * r);
    // Which of them is on the right now, and half turned away from the other: what an arm does is only seen from in front.
    let right = cos(a) * side;
    let pose = step(b);
    // The arm that goes up is the outer one.
    (Place::at(at).yaw(right * 0.42 + TAU * side * smooth(part(1.5, 2.0, b % 2.0))), pose.mix(&pose.mirror(), smooth(part(-0.6, 0.6, right))))
}

impl Scene for Double {
    fn go(&mut self, from: Now, to: Now) {
        let pair = ((to.bars / 2.0) as usize).min(PAIRS.len() - 1);
        if pair != self.pair {
            self.pair = pair;
            self.all = core::mem::take(&mut self.next);
            (self.all.len()..2).for_each(|i| self.all.push(dancer(pair, i)));
        }
        // The next two are ready before it is their turn.
        let i = self.next.len();
        if pair + 1 < PAIRS.len() && i < 2 && to.bars % 2.0 > 1.3 + 0.2 * i as f32 {
            self.next.push(dancer(pair + 1, i));
        }
        // One is enough where there are only copies of her.
        let count = if to.bars < TURNS { 2 } else { 1 };
        for (i, f) in self.all.iter_mut().enumerate().take(count) {
            f.go(from.seconds, to.seconds, &AIR, &|t| act(t, i));
        }
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let beat = hit(now.beat(), 6.0);
        sheet.flood(Ink::WHITE);
        if b < TURNS {
            let camera = Camera::new(frame, v3(0.0, 0.95, mix(8.4, 7.4, smooth(part(0.0, 4.0, b)))), v3(0.0, 0.95, 0.0), 8.6 + 0.08 * beat, 0.0);
            if let Some(i) = before(b) {
                // Two shadows in one place are one that nobody can read. So the nearer one takes a strip of night with her, and is light in it.
                self.all[1 - i].draw(sheet, &camera, 0.0, 1.0);
                let x = camera.see(self.all[i].joints.hips.at).map_or(0.0, |p| p.0.x);
                frame.add(sheet, [p2(x - STRIP, -2.0), p2(x + STRIP, -2.0), p2(x + STRIP, 2.0), p2(x - STRIP, 2.0)]);
                sheet.ink(Ink::BLACK);
                self.all[i].draw(sheet, &camera, 1.0, 0.0);
            } else {
                for f in &self.all {
                    f.draw(sheet, &camera, 0.0, 1.0);
                }
            }
            // The border: first it steps from side to side with the beat, then it turns.
            let beats = now.beats();
            let to = |n: f32| [0.0, 0.62, 0.0, -0.62][(n as i32).rem_euclid(4) as usize];
            let n = floor(beats);
            let x = mix(to(n - 1.0), to(n), swing(part(0.0, 0.5, beats - n))) * (1.0 - smooth(part(3.6, 4.0, b)));
            let angle = TAU / 4.0 + 0.12 * sin(b * 1.6) + TAU * 1.5 * smooth(part(4.0, 6.0, b)) + TAU * 2.0 * smooth(part(6.0, 8.0, b));
            half(sheet, &frame, p2(x, 0.0), angle);
            sheet.ink(Ink::Flip);
            // Discs that take their colour from the other side.
            if b >= 6.0 {
                for k in 0..3 {
                    let r = 2.6 * arrive((b * 2.0 % 1.0 + k as f32) / 3.0);
                    frame.add(sheet, disc(p2(0.0, 0.0), r));
                    sheet.ink(Ink::Flip);
                }
                // The largest has left the picture, a new one begins: what was dark stays dark.
                if (b * 2.0) as usize % 2 == 1 {
                    sheet.flood(Ink::Flip);
                }
            }
        } else if b < MANY {
            // Six of her around the middle, every second one in a mirror, and a wheel of light that turns against them.
            let c = part(TURNS, MANY, b);
            let turn = 0.5 * (b - TURNS) + 0.12 * beat;
            for i in 0..6 {
                let (a, wide) = (i as f32 * TAU / 6.0 - turn * 1.4, TAU / 12.0);
                let at = |a: f32| p2(sin(a), cos(a)) * 4.0;
                frame.add(sheet, [p2(0.0, 0.0), at(a), at(a + wide)]);
            }
            sheet.ink(Ink::Flip);
            let camera = Camera::new(frame, v3(0.0, 0.9, 8.0), v3(0.0, 0.9, 0.0), 5.0, 0.0);
            // Her feet are to the middle, and further away from it when the beat comes.
            let out = 0.92 + 0.10 * beat - 0.25 * sin(c * TAU);
            let large = 0.86 + 0.25 * c;
            let kaleido = |k: usize, p: luneo_beam_shadow::P2| {
                let p = frame.back(p);
                let p = p2(if k.is_multiple_of(2) { p.x } else { -p.x }, p.y + out) * large;
                frame.point(p.turn(k as f32 * TAU / 6.0 + turn))
            };
            self.all[0].shape(sheet, &camera);
            sheet.copies(6, kaleido);
            sheet.ink(Ink::Flip);
            frame.add(sheet, disc(p2(0.0, 0.0), 0.16 + 0.08 * beat));
            sheet.ink(Ink::Flip);
        } else {
            // Rows of her, and we go back and back.
            let c = part(MANY, 16.0, b);
            let zoom = mix(0.95, 0.60, smooth(part(0.0, 0.85, c)));
            let camera = Camera::new(frame, v3(0.0, 0.9, 8.0), v3(0.0, 0.92, 0.0), 6.6, 0.0);
            let is_odd = |x: i32, y: i32| (x + y).rem_euclid(2) == 1;
            let tile = p2(1.40, 1.62);
            let roll = 0.20 * sin(c * 4.0);
            let seen = frame.seen(p2(0.0, 0.0), zoom * (1.0 + 0.03 * beat), roll);
            let slide = |y: i32| ((b - MANY) * 0.35 * if y.rem_euclid(2) == 0 { 1.0 } else { -1.0 }) * smooth(part(13.0, 14.0, b));
            // A board of black and white fields, and in each of them she is what the field isn't.
            let is_other = (floor(b * 2.0) as i32) % 2 == 0;
            // Of her only as many as can be seen: each of them costs time.
            let is_seen = |(x, y): &(i32, i32)| {
                let at = p2((*x as f32 + slide(*y)) * tile.x, *y as f32 * tile.y).turn(roll) * (zoom * 1.03);
                at.x.abs() < 2.0 + 0.62 * zoom && at.y.abs() < 1.5 + 0.86 * zoom
            };
            let spots: Vec<(i32, i32)> = (-3..=3).flat_map(|y| (-5..=5).map(move |x| (x, y))).filter(is_seen).collect();
            for (x, y) in (-5..=5).flat_map(|x| (-3..=3).map(move |y| (x, y))).filter(|(x, y)| is_odd(*x, *y) != is_other) {
                let at = p2((x as f32 + slide(y)) * tile.x, y as f32 * tile.y);
                let (w, h) = (tile.x / 2.0, tile.y / 2.0);
                seen.add(sheet, [at + p2(-w, -h), at + p2(w, -h), at + p2(w, h), at + p2(-w, h)]);
            }
            sheet.ink(Ink::Flip);
            self.all[0].shape(sheet, &camera);
            sheet.copies(spots.len(), |k, p| {
                let p = frame.back(p);
                let (x, y) = spots[k];
                let mirror = if is_odd(x, y) { -1.0 } else { 1.0 };
                seen.point(p2(p.x * mirror * 0.92 + (x as f32 + slide(y)) * tile.x, p.y * 0.92 + y as f32 * tile.y))
            });
            sheet.ink(Ink::Flip);
        }
        // The change from one of the three to the next.
        let flash = [TURNS, MANY].into_iter().filter(|at| b >= *at).map(|at| hit(b - at, 8.0)).fold(0.0, f32::max);
        if flash > 0.02 {
            sheet.flood(Ink::Veil(1.0, flash * 0.8));
        }
        // The last stroke, and what is left of it runs away.
        if b >= 15.5 {
            sheet.flood(Ink::BLACK);
            for from in [15.5, 15.625, 15.75, 15.875] {
                if b >= from {
                    band(sheet, &frame, p2(0.0, 0.0), 2.9 * arrive(part(0.0, 0.5, b - from)), 0.16);
                }
            }
        }
    }
}
