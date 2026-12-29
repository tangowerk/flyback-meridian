//! The name in one line of light, as somebody writes it with a lamp in the dark.

use alloc::vec::Vec;

use crate::canvas::{Canvas, hue, mix, ramp, WHITE};
use crate::math::{ONE, PX, sin};

/// Half units, up is positive: the way of the lamp, in curves through all points.
const NAME: [(i16, i16); 56] = [
    (-6, 4), (0, 6), (6, 19), (7, 24), (10, 20), (16, 20), (18, 16), (17, 6), (20, 0), (26, 3), // r
    (34, 20), (33, 8), (37, 0), (43, 4), // i
    (49, 19), (49, 2), (51, 9), (57, 20), (63, 17), (63, 6), (67, 0), (72, 3), // n
    (82, 18), (76, 20), (71, 11), (75, 2), (82, 6), (86, 19), (87, 0), (85, -18), (78, -24), (74, -17), (82, -5), (92, 4), // g
    (102, 25), (104, 40), (99, 43), (96, 30), (97, 8), (102, 0), (108, 3), // l
    (117, 11), (118, 19), (112, 20), (109, 9), (114, 0), (122, 3), // e
    (131, 20), (135, 36), (133, 22), (133, 6), (138, 0), (144, 3), (150, 10), (156, 14), (163, 13), // t
];
const STEPS: usize = 12;
/// How many points it has.
pub const LENGTH: i32 = ((NAME.len() - 1) * STEPS) as i32;

/// Between `b` and `c`, a curve that also goes through the others.
fn curve(p: [i16; 4], t: i32) -> i32 {
    let [a, b, c, d] = p.map(|v| v as i32 * 64);
    let n = STEPS as i32;
    let cube = -a + 3 * b - 3 * c + d;
    let square = 2 * a - 5 * b + 4 * c - d;
    (2 * b + (c - a) * t / n + square * t * t / (n * n) + cube * t * t * t / (n * n * n)) / 2
}

/// `x`, `y`: where the name begins, on its line. `written`: how many points are there; `time` moves the colours.
pub fn draw(canvas: &mut Canvas, x: i32, y: i32, written: i32, time: i32) {
    let at = |i: i32| {
        let (k, t) = ((i / STEPS as i32) as usize, i % STEPS as i32);
        let p = |j: usize| NAME[j.min(NAME.len() - 1)];
        let four = [p(k.saturating_sub(1)), p(k), p(k + 1), p(k + 2)];
        // 1.5 pixels to a half unit.
        (x * PX + curve(four.map(|p| p.0), t) * 6, y * PX - curve(four.map(|p| p.1), t) * 6)
    };
    let written = written.clamp(0, LENGTH);
    let mut last = Vec::new();
    for i in 0..written {
        let (px, py) = at(i);
        if i % 8 == 0 {
            // A light runs along it.
            let run = ((i - time * 5).rem_euclid(520) - 60).abs();
            let colour = mix(hue(118 + i * 110 / LENGTH + sin(time * 200) * 14 / ONE), WHITE, (60 - run).max(0) * 3);
            canvas.glow(px, py, 16, crate::canvas::part(colour, 34));
            last = Vec::from(ramp(colour, 26, 84, 256));
        }
        if let Some(ramp) = last.first_chunk() {
            canvas.line(at((i - 1).max(0)), (px, py), 6, ramp);
        }
    }
    if written >= LENGTH {
        // What the hand comes back for.
        let gold = ramp(0xFF_C050, 34, 90, 256);
        canvas.dot(x * PX + 36 * 3 * PX / 2, y * PX - 31 * 3 * PX / 2, 7, &gold);
        for i in 0..18 {
            canvas.dot(x * PX + (124 + i) * 3 * PX / 2, y * PX - (26 * 6 + i) * PX / 4, 6, &gold);
        }
    } else if written > 0 {
        let (px, py) = at(written - 1);
        canvas.glow(px, py, 26, 0xFF_D080);
        canvas.glow(px, py, 7, WHITE);
    }
}
