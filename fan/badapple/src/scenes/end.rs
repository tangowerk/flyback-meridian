//! The apple lies in the hand, and it is red. Then the tube goes out, and says whom to thank.

use luneo_beam_shadow::letters::text;
use luneo_beam_shadow::math::{Place, arrive, leave, mix, p2, part, smooth, v3};
use luneo_beam_shadow::sheet::Ink;

use super::apple::{APPLE_Y, PALM, SIZE, close, palm};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, moon};

pub struct End;

/// When the picture falls together.
const OFF: f32 = 1.5;

/// Whose this is: height, size, words, and the bar each comes with.
const THANKS: [(f32, f32, &str, f32); 8] = [
    (1.02, 0.20, "BAD APPLE!!", 1.85), (0.66, 0.10, "MUSIC AND FIGURES", 2.00), (0.46, 0.125, "ZUN, TEAM SHANGHAI ALICE", 2.05), (0.12, 0.10, "MADE FAMOUS BY", 2.25), (-0.08, 0.125, "ALSTROEMERIA RECORDS, NOMICO", 2.30),
    (-0.28, 0.125, "AND ANIRA'S SHADOW FILM", 2.35), (-0.72, 0.125, "A FAN WORK, NOT OFFICIAL,", 2.60), (-0.92, 0.125, "BASED ON TOUHOU PROJECT", 2.65),
];

impl Scene for End {
    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        if b < OFF + 0.35 {
            // Flat first, then narrow: a line, a dot.
            let (flat, narrow) = (1.0 - arrive(part(OFF, OFF + 0.14, b)), 1.0 - smooth(part(OFF + 0.12, OFF + 0.33, b)));
            if flat <= 0.02 {
                let (x, y) = (mix(0.012, 2.0, narrow), 0.012);
                frame.add(sheet, [p2(-x, -y), p2(x, -y), p2(x, y), p2(-x, y)]);
                sheet.ink(Ink::WHITE);
                return;
            }
            let there = arrive(part(0.0, 0.35, b));
            let camera = close(frame.seen(p2(0.0, 0.0), 1.0 + 0.10 * smooth(part(0.0, OFF, b)), 0.0));
            moon(sheet, &frame, p2(0.0, -0.05), 1.25, Ink::Tone(there));
            let place = Place::at(v3(0.0, APPLE_Y + 0.02, 0.0)).yaw(0.5 + b * 0.35).roll(0.12).pitch(0.22);
            palm(sheet, &camera, PALM, 1.0, Some((&place, 1.0)));
            props::apple(paper.red, &camera, &place, SIZE);
            paper.red.ink(Ink::WHITE);
            // The thumb lies before it.
            super::apple::thumb(paper.red, &camera, PALM, 1.0, 0.016);
            paper.red.ink(Ink::BLACK);
            if flat < 1.0 {
                // What is above and below of what is left.
                for side in [1.0f32, -1.0] {
                    for (sheet, ink) in [(&mut *sheet, Ink::BLACK), (&mut *paper.red, Ink::BLACK)] {
                        let y = 1.6 * flat;
                        frame.add(sheet, [p2(-EDGE.x, side * y), p2(EDGE.x, side * y), p2(EDGE.x, side * 3.0), p2(-EDGE.x, side * 3.0)]);
                        sheet.ink(ink);
                    }
                }
                sheet.flood(Ink::Veil(1.0, 0.8 * leave(1.0 - flat)));
            }
            return;
        }
        for (y, high, words, from) in THANKS {
            let there = smooth(part(from, from + 0.18, b)) * (1.0 - smooth(part(5.80, 5.97, b)));
            if there > 0.0 {
                text(sheet, &frame, words, p2(0.0, y), high, 0.13, |_| 1.0);
                sheet.ink(Ink::Tone(there));
            }
        }
    }
}
