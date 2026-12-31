//! The dancer turns, and each time she is somebody else; black and white change with her.

use alloc::vec::Vec;

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::curve::disc;
use luneo_beam_shadow::math::{Place, TAU, V3, arrive, cos, floor, hit, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::Camera;

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::score::BAR;

/// Who is on in each half bar, and what she does there.
const DANCE: [(Who, Pose); 16] = [
    (Who::Maiden, dance::WIDE), (Who::Witch, dance::LIFT), (Who::Maid, dance::RING), (Who::Vampire, dance::BACK), (Who::Gatekeeper, dance::WIDE), (Who::Flower, dance::BIRD), (Who::Princess, dance::LIFT),
    (Who::Maiden, dance::LEAP), (Who::Maid, dance::BIRD), (Who::Vampire, dance::RING), (Who::Witch, dance::BACK), (Who::Princess, dance::WIDE), (Who::Gatekeeper, dance::LEAP), (Who::Maiden, dance::RING),
    (Who::Flower, dance::LIFT), (Who::Vampire, dance::LEAP),
];

pub struct Spin {
    all: Vec<Figure>,
}

impl Spin {
    pub fn new() -> Self {
        let mut all: Vec<Figure> = Who::ALL.into_iter().map(Figure::new).collect();
        all.iter_mut().for_each(|f| (f.hold, f.open) = (V3::ZERO, 1.0));
        Self { all }
    }

    fn index(half: usize) -> usize {
        DANCE[half.min(15)].0 as usize
    }
}

/// One turn in each half bar: quick at first, and it comes nearly to rest.
fn act(seconds: f32) -> (Place, Pose) {
    let halves = (seconds / BAR * 2.0).max(0.0);
    let n = floor(halves);
    let t = halves - n;
    let turn = (n + 0.80 * arrive(t * 1.25) + 0.20 * t) * TAU + 0.4;
    let pose = |i: f32| DANCE[(i.max(0.0) as usize).min(15)].1;
    // The pose is there when the turn is through.
    let to = pose(n);
    let mut pose = pose(n - 1.0).mix(&to, smooth(part(0.0, 0.42, t)));
    let hop = if to == dance::LEAP { 0.20 } else { 0.05 };
    pose.hip.y += 0.012 * sin(seconds * 12.0);
    let up = part(0.0, 0.85, t);
    (Place::at(v3(0.0, hop * 4.0 * up * (1.0 - up), 0.0)).yaw(turn), pose)
}

impl Scene for Spin {
    fn go(&mut self, from: Now, to: Now) {
        let half = (to.bars * 2.0).max(0.0) as usize;
        let i = Self::index(half);
        let before = (from.bars * 2.0).max(0.0) as usize;
        if before != half {
            self.all[i].jump();
        }
        let air = Air { wind: V3::ZERO, thick: 2.2, pull: 5.0 };
        self.all[i].go(from.seconds, to.seconds, &air, &act);
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let half = (b * 2.0) as usize;
        let t = b * 2.0 - half as f32;
        sheet.flood(Ink::WHITE);
        // Closer from bar to bar, with a step back in the middle.
        let c = if b < 4.0 { part(0.0, 4.0, b) } else { part(4.0, 8.0, b) };
        let far = mix(9.0, 6.4, c) - 0.25 * hit(t, 5.0);
        let angle = 0.25 * sin(b * 0.9);
        let camera = Camera::new(frame, v3(far * sin(angle), mix(0.35, 1.7, if b < 4.0 { c } else { 1.0 - c }), far), v3(0.0, 0.92, 0.0), 11.0, 0.10 * sin(b * 1.3));
        // Rings run away from her feet over the floor.
        for k in 0..3 {
            let age = t + k as f32;
            if (half as f32) < k as f32 {
                break;
            }
            let r = 0.25 + 1.5 * arrive(age / 3.0) + 0.12 * age;
            let wide = 0.05 * (1.0 - age / 3.2).max(0.05);
            ring(sheet, &camera, r, wide);
        }
        sheet.ink(Ink::Tone(0.35));
        self.all[Self::index(half)].draw(sheet, &camera, 0.0, 1.0);
        // With every turn the picture is the other way round, from her out to the borders.
        if half.is_multiple_of(2) && half > 0 {
            // It was dark until now: what isn't reached yet still is.
            sheet.flood(Ink::Flip);
        }
        if half > 0 {
            let r = 3.0 * arrive(part(0.0, 0.34, t)).max(0.02);
            frame.add(sheet, disc(p2(0.0, 0.05), r));
            sheet.ink(Ink::Flip);
        }
    }
}

/// On the floor around her.
fn ring(sheet: &mut Sheet, camera: &Camera, r: f32, wide: f32) {
    const N: usize = 48;
    let at = |i: usize, r: f32| {
        let a = i as f32 / N as f32 * TAU;
        v3(sin(a) * r, 0.0, cos(a) * r)
    };
    for i in 0..N {
        camera.flat(sheet, &[at(i, r), at(i + 1, r), at(i + 1, r + wide), at(i, r + wide)]);
    }
}
