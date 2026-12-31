//! What stands and flies around them: moons, hills, petals, stars. All of it is a function of the time, nothing is kept.

use alloc::vec::Vec;

use luneo_beam_shadow::curve::{closed, disc};
use luneo_beam_shadow::math::{Dice, P2, TAU, V3, cos, drift, floor, p2, sin, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};

/// The picture with a bit around it.
pub const EDGE: P2 = p2(2.3, 1.8);

pub fn moon(sheet: &mut Sheet, frame: &Frame, at: P2, r: f32, ink: Ink) {
    frame.add(sheet, disc(at, r));
    sheet.ink(ink);
}

/// Everything below a line; `height` gives it for each x.
pub fn ground(sheet: &mut Sheet, frame: &Frame, ink: Ink, height: impl Fn(f32) -> f32) {
    let line = (0..=48).map(|i| (i as f32 / 24.0 - 1.0) * EDGE.x).map(|x| p2(x, height(x)));
    frame.add(sheet, line.chain([p2(EDGE.x, -4.0), p2(-EDGE.x, -4.0)]));
    sheet.ink(ink);
}

/// Hills that go by: `far` is how much of the way they have gone.
pub fn hills(x: f32, seed: f32) -> f32 {
    0.5 * sin(x * 0.9 + seed) + 0.28 * sin(x * 2.1 + seed * 2.3) + 0.1 * sin(x * 4.7 + seed * 5.1)
}

/// Blades of grass along a line, bent by the wind.
pub fn grass(sheet: &mut Sheet, frame: &Frame, ink: Ink, seconds: f32, along: f32, high: f32, height: impl Fn(f32) -> f32) {
    const STEP: f32 = 0.045;
    let first = floor((along - EDGE.x) / STEP) as i32;
    for i in first..first + (2.0 * EDGE.x / STEP) as i32 + 2 {
        let mut dice = Dice::new(i as u32 ^ 0x5bd1);
        let x = i as f32 * STEP - along + dice.range(-0.02, 0.02);
        let long = high * dice.range(0.35, 1.0);
        let lean = long * (dice.range(-0.35, 0.35) + 0.30 * drift(seconds * 0.4 + x * 0.35) + 0.18);
        let y = height(x) - 0.02;
        frame.add(sheet, [p2(x - 0.010, y), p2(x + lean * 0.35 - 0.007, y + long * 0.55), p2(x + lean, y + long), p2(x + lean * 0.35 + 0.007, y + long * 0.5), p2(x + 0.010, y)]);
    }
    sheet.ink(ink);
}

/// Petals in the wind, light on dark and dark on light. `wind`: how fast they go, in heights of a person a second.
pub fn petals(sheet: &mut Sheet, camera: &Camera, seconds: f32, count: usize, wind: V3, size: f32) {
    // A box around the scene, in which each comes back on the other side.
    const BOX: V3 = v3(5.0, 3.6, 4.0);
    for i in 0..count {
        let mut dice = Dice::new(i as u32 * 7 + 11);
        let own = dice.range(0.7, 1.3);
        let wrap = |from: f32, speed: f32, size: f32| {
            let x = from + seconds * speed * own / size;
            (x - floor(x) - 0.5) * size
        };
        let at = v3(wrap(dice.one(), wind.x, BOX.x), wrap(dice.one(), wind.y, BOX.y) + 0.8, wrap(dice.one(), wind.z, BOX.z));
        let turn = seconds * dice.range(1.5, 4.0) + dice.one() * TAU;
        let at = at + v3(sin(turn * 0.7), 0.5 * cos(turn * 0.9), sin(turn * 0.5)) * 0.10;
        let (x, y) = (v3(cos(turn), sin(turn * 0.6), sin(turn)), v3(-sin(turn * 0.8) * 0.5, cos(turn * 0.8), 0.4));
        let leaf = [(-1.0, 0.0), (-0.5, 0.48), (0.35, 0.5), (0.95, 0.22), (0.72, 0.0), (0.95, -0.22), (0.35, -0.5), (-0.5, -0.48)];
        let leaf = leaf.map(|(a, b)| at + (x * a + y * b) * (size * own));
        camera.flat(sheet, &leaf);
    }
    sheet.ink(Ink::Flip);
}

/// Points of light that go by; those that are nearer are larger and faster. `long`: how far each is drawn out.
pub fn stars(sheet: &mut Sheet, frame: &Frame, ink: Ink, along: f32, count: usize, long: f32) {
    for i in 0..count {
        let mut dice = Dice::new(i as u32 * 13 + 5);
        let near = dice.range(0.15, 1.0);
        let x = dice.one() - along * near * 0.25;
        let at = p2((x - floor(x) - 0.5) * 2.0 * EDGE.x, dice.range(-1.5, 1.5));
        let r = 0.004 + 0.011 * near * near;
        if long * near > 0.02 {
            frame.add(sheet, [at + p2(0.0, r * 0.8), at + p2(long * near, 0.0), at - p2(0.0, r * 0.8), at - p2(r * 2.0, 0.0)]);
        } else {
            // Four points, as a star has in a lens.
            frame.add(sheet, (0..8).map(|k| at + p2(sin(k as f32 * TAU / 8.0), cos(k as f32 * TAU / 8.0)) * if k % 2 == 0 { r * 2.2 } else { r * 0.7 }));
        }
    }
    sheet.ink(ink);
}

/// A cloud as they are cut out of paper: a flat foot, round above.
pub fn cloud(sheet: &mut Sheet, frame: &Frame, at: P2, wide: f32, seed: u32) {
    let mut dice = Dice::new(seed);
    let n = 6;
    for i in 0..n {
        let x = (i as f32 + 0.5) / n as f32 - 0.5;
        let r = wide * (0.17 - 0.22 * x * x) * dice.range(0.75, 1.2);
        frame.add(sheet, disc(at + p2(x * wide * 0.86, r * 0.55), r).step_by(2));
    }
    let foot: Vec<P2> = closed(&[p2(-0.56, 0.0), p2(0.0, -0.035), p2(0.56, 0.0), p2(0.0, 0.06)], 6).into_iter().map(|p| at + p * wide).collect();
    frame.add(sheet, foot);
}

/// Half of the picture beyond a line through `at`, on its left side as one looks along `angle`.
pub fn half(sheet: &mut Sheet, frame: &Frame, at: P2, angle: f32) {
    let (way, side) = (p2(cos(angle), sin(angle)) * 9.0, p2(-sin(angle), cos(angle)) * 9.0);
    frame.add(sheet, [at - way, at + way, at + way + side, at - way + side]);
}

/// A ring in which everything is the other way round.
pub fn band(sheet: &mut Sheet, frame: &Frame, at: P2, r: f32, wide: f32) {
    for r in [r + wide, r] {
        if r > 0.0 {
            frame.add(sheet, disc(at, r));
            sheet.ink(Ink::Flip);
        }
    }
}

/// Whoever falls sees this: lines that go up, those that are nearer longer and faster. `way`: how far it was until now, in heights of the picture.
pub fn falling(sheet: &mut Sheet, frame: &Frame, way: f32, count: usize, long: f32) {
    for i in 0..count {
        let mut dice = Dice::new(i as u32 * 23 + 9);
        let near = dice.range(0.3, 1.0);
        let y = dice.one() + way * near;
        let at = p2(dice.range(-1.0, 1.0) * EDGE.x, (y - floor(y) - 0.5) * (2.0 * EDGE.y + long));
        let (w, h) = (0.004 + 0.012 * near * near, long * near * 0.5);
        frame.add(sheet, [at + p2(0.0, h), at + p2(w, 0.0), at - p2(0.0, h), at - p2(w, 0.0)]);
    }
    sheet.ink(Ink::Flip);
}
