//! Two figures of four lines whose corners run into the edges, and what the screen still glows of where they were.

use crate::{Colour, HIGH, Pen, WIDE, dice, round, swing};

const FIGURES: u32 = 2;
const CORNERS: u32 = 4;
const TRAIL: u32 = 10;
/// Pictures from one to the next of a trail.
const APART: u32 = 7;

pub fn put(frame: u32, seed: u32, pen: &mut Pen) {
    // Room for the trail, and for what `dice` adds.
    let frame = (frame % (1 << 30)) + 100_000;
    for figure in 0..FIGURES {
        let corner = |n: u32, frame: u32| {
            let own = figure * 16 + n % CORNERS;
            // No two have the same pace: it takes hours until it looks the same again.
            let path = |k: u32| swing(frame + (dice(seed, own * 4 + k) * 9000.0) as u32, 700 + (dice(seed, own * 4 + k + 2) * 700.0) as u32 * 2);
            (WIDE * (0.03 + 0.94 * path(0)), HIGH * (0.03 + 0.94 * path(1)))
        };
        let hue = round(frame, 4500) + figure as f32 * 0.4 + dice(seed, 99);
        // The oldest first: the figure itself is above all of them.
        for old in (0..TRAIL).rev() {
            let then = frame - old * APART;
            let fresh = 1.0 - old as f32 / TRAIL as f32;
            let colour = Colour::hue(hue - old as f32 * 0.02).by(if old == 0 { 1.0 } else { 0.08 + 0.5 * fresh * fresh });
            for n in 0..CORNERS {
                let (from, to) = (corner(n, then), corner(n + 1, then));
                if old == 0 {
                    pen.stroke(from, to, 12.0, colour.by(0.22));
                    pen.stroke(from, to, 4.2, colour.to(Colour::WHITE, 0.45));
                    // The beam rests where it turns.
                    pen.stroke(from, from, 8.0, colour.to(Colour::WHITE, 0.7));
                } else {
                    pen.stroke(from, to, 3.0, colour);
                }
            }
        }
    }
}
