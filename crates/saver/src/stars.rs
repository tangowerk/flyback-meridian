//! A flight between stars, that turns slowly. Now and then it goes fast for a few seconds.

use crate::{Colour, Pen, WIDE, HIGH, dice, hash, round, wave};

const STARS: u32 = 420;
/// Pictures that a star takes to come by.
const LIFE: f64 = 640.0;
/// So often it goes fast, for so long, and so many lives further than usual.
const EVERY: u32 = 2700;
const FAST: u32 = 340;
const FURTHER: f64 = 3.2;

/// How far it has flown, in lives of a star.
fn way(frame: u32) -> f64 {
    let (times, at) = (frame / EVERY, frame % EVERY);
    let u = at.saturating_sub(EVERY - FAST) as f32 / FAST as f32;
    // Begins and ends without a jolt.
    let more = u - wave(u) / core::f32::consts::TAU;
    frame as f64 / LIFE + (times as f64 + more as f64) * FURTHER
}

pub fn put(frame: u32, seed: u32, pen: &mut Pen) {
    // It doesn't begin with the dark of all stars being far away.
    let frame = frame.wrapping_add(700);
    let (now, before) = (way(frame), way(frame - 2));
    let speed = (now - before) as f32;
    let turn = round(frame, 14_000) + 0.04 * wave(round(frame, 2300));
    let (sin, cos) = (wave(turn), wave(turn + 0.25));
    let middle = (WIDE / 2.0 + 90.0 * wave(round(frame, 3100)), HIGH / 2.0 + 60.0 * wave(round(frame, 4300)));
    for i in 0..STARS {
        let at = now + dice(seed, i) as f64;
        let (life, near) = (at as u32, (at - at as u32 as f64) as f32);
        // Each time it is another one.
        let own = hash(seed ^ life.wrapping_mul(STARS).wrapping_add(i));
        let (x, y) = (dice(own, 1) * 2.0 - 1.0, dice(own, 2) * 2.0 - 1.0);
        let (x, y) = ((x + 0.05 * x.signum()) * 1500.0, (y + 0.05 * y.signum()) * 1300.0);
        let place = |far: f32| {
            let by = 0.3 / far.max(0.02);
            (middle.0 + (x * cos - y * sin) * by, middle.1 + (x * sin + y * cos) * by)
        };
        let far = 1.0 - near;
        let tint = match hash(own) % 8 {
            0 => Colour([1.0, 0.72, 0.42]),
            1 | 2 => Colour([1.0, 0.93, 0.72]),
            3..6 => Colour([0.62, 0.76, 1.0]),
            _ => Colour::WHITE,
        };
        // In a hurry its light is spread over the way.
        let light = (near * 1.5 + 0.12).min(1.0) * (near * 9.0).min(1.0) * (0.45 + 0.55 * (0.012 / speed).min(1.0));
        pen.stroke(place(far + speed), place(far), 1.8 + 4.5 * near, tint.by(light));
    }
}
