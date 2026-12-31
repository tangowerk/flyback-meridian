//! The time in strokes of light that wander over the screen so slowly that one doesn't see it. When a digit changes, its stroke bends into the next.

use crate::{Colour, HIGH, Pen, Time, WIDE, round, wave};

const POINTS: usize = 16;
type Digit = [(i8, i8); POINTS];
/// How wide and high they are, and the units of the screen in one of theirs.
const CELL: (f32, f32) = (20.0, 32.0);
const SIZE: f32 = 5.6;
/// So long a digit takes to change.
const CHANGE_MS: f32 = 900.0;

/// One stroke each, all of as many points.
static DIGITS: [Digit; 10] = [
    [(10, 0), (4, 2), (1, 7), (0, 12), (0, 20), (1, 25), (4, 30), (10, 32), (16, 30), (19, 25), (20, 20), (20, 12), (19, 7), (16, 2), (12, 0), (10, 0)],
    [(4, 7), (6, 6), (8, 4), (10, 2), (12, 0), (12, 3), (12, 6), (12, 9), (12, 12), (12, 15), (12, 18), (12, 21), (12, 24), (12, 27), (12, 30), (12, 32)],
    [(1, 8), (2, 4), (5, 1), (10, 0), (15, 1), (18, 4), (19, 8), (18, 12), (15, 16), (11, 20), (7, 24), (3, 28), (0, 32), (7, 32), (14, 32), (20, 32)],
    [(1, 5), (4, 1), (10, 0), (15, 1), (18, 4), (18, 9), (15, 13), (8, 15), (14, 16), (18, 19), (20, 23), (19, 28), (15, 31), (10, 32), (4, 31), (0, 27)],
    [(20, 22), (15, 22), (10, 22), (5, 22), (0, 22), (4, 16), (8, 10), (12, 4), (15, 0), (15, 5), (15, 10), (15, 15), (15, 20), (15, 24), (15, 28), (15, 32)],
    [(18, 0), (13, 0), (8, 0), (3, 0), (2, 5), (1, 10), (1, 14), (5, 12), (10, 11), (15, 13), (19, 17), (20, 22), (18, 27), (14, 31), (8, 32), (0, 29)],
    [(16, 1), (11, 3), (6, 7), (2, 13), (0, 19), (0, 24), (2, 29), (6, 32), (11, 32), (16, 30), (20, 25), (20, 20), (17, 15), (11, 13), (5, 15), (1, 20)],
    [(0, 0), (4, 0), (8, 0), (12, 0), (16, 0), (20, 0), (18, 4), (16, 8), (14, 12), (12, 16), (11, 19), (10, 22), (9, 25), (8, 28), (7, 30), (7, 32)],
    [(10, 15), (4, 12), (2, 7), (5, 2), (10, 0), (15, 2), (18, 7), (16, 12), (3, 19), (0, 25), (4, 30), (10, 32), (16, 30), (20, 25), (17, 19), (10, 15)],
    [(4, 31), (9, 29), (14, 25), (18, 19), (20, 13), (20, 8), (18, 3), (14, 0), (9, 0), (3, 2), (0, 7), (0, 12), (3, 17), (9, 19), (15, 17), (19, 12)],
];
/// Nobody has told the time.
static NONE: Digit = [(3, 16), (4, 16), (5, 16), (6, 16), (7, 16), (8, 16), (9, 16), (10, 16), (11, 16), (12, 16), (13, 16), (14, 16), (15, 16), (16, 16), (17, 16), (17, 16)];

fn digits(minutes: u16) -> [&'static Digit; 4] {
    let (h, m) = (minutes as usize / 60 % 24, minutes as usize % 60);
    [h / 10, h % 10, m / 10, m % 10].map(|d| &DIGITS[d])
}

pub fn put(frame: u32, seed: u32, time: Option<Time>, pen: &mut Pen) {
    let frame = frame.wrapping_add(seed % 100_000);
    let (now, before, ms) = match time {
        Some(t) => (digits(t.minutes), digits((t.minutes + 24 * 60 - 1) % (24 * 60)), t.ms as f32),
        None => ([&NONE; 4], [&NONE; 4], round(frame, 3000) * 60_000.0),
    };
    // Slowly at first and at the end.
    let u = (ms / CHANGE_MS).min(1.0);
    let done = u * u * (3.0 - 2.0 * u);
    const GAP: f32 = 9.0;
    const DOTS: f32 = 13.0;
    let width = (4.0 * CELL.0 + 2.0 * GAP + 2.0 * DOTS) * SIZE;
    let middle = (WIDE / 2.0 + (WIDE / 2.0 - width / 2.0 - 40.0) * wave(round(frame, 26_000)), HIGH / 2.0 + 235.0 * wave(round(frame, 15_100)));
    let corner = (middle.0 - width / 2.0, middle.1 - CELL.1 * SIZE / 2.0);
    let colour = Colour::hue(round(frame, 60_000) + 0.08).to(Colour::WHITE, 0.2).by(0.85);
    let mut glow = |from: (f32, f32), to: (f32, f32), light: f32| {
        pen.stroke(from, to, 26.0, colour.by(0.2 * light));
        pen.stroke(from, to, 7.5, colour.by(light));
    };
    for (i, (now, before)) in now.into_iter().zip(before).enumerate() {
        let left = [0.0, CELL.0 + GAP, 2.0 * CELL.0 + GAP + 2.0 * DOTS, 3.0 * CELL.0 + 2.0 * GAP + 2.0 * DOTS][i];
        let point = |n: usize| {
            let of = |a: i8, b: i8| a as f32 + (b as f32 - a as f32) * done;
            (corner.0 + (left + of(before[n].0, now[n].0)) * SIZE, corner.1 + of(before[n].1, now[n].1) * SIZE)
        };
        (1..POINTS).for_each(|n| glow(point(n - 1), point(n), 1.0));
    }
    // The dots breathe with the seconds.
    let beat = 0.55 + 0.45 * wave(ms / 1000.0 + 0.25);
    for y in [10.0, 22.0] {
        let at = (middle.0, corner.1 + y * SIZE);
        glow(at, at, beat);
    }
    // And below, how much of the minute has gone.
    let y = corner.1 + (CELL.1 + 9.0) * SIZE;
    let tip = corner.0 + width * ms / 60_000.0;
    pen.stroke((corner.0, y), (tip, y), 4.0, colour.by(0.35));
    pen.stroke((tip, y), (tip, y), 11.0, colour);
}
