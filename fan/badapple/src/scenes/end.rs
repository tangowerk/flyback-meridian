//! The apple lies in the hand, and it is red. Then the tube goes out, and says whom to thank.

use luneo_beam_shadow::letters::text;
use luneo_beam_shadow::math::{Place, arrive, hit, leave, mix, p2, part, smooth, v3};
use luneo_beam_shadow::sheet::Ink;

use super::apple::{APPLE_Y, PALM, SIZE, close, palm};
use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, moon, petals};

pub struct End;

/// When the picture falls together.
const OFF: f32 = 1.5;

/// Whose this is, on two pages: from when to when, and height, size and words of each line.
type Line = (f32, f32, &'static str);
const THANKS: [(f32, f32, &[Line]); 2] = [
    (1.70, 3.72, &[(0.98, 0.19, "BAD APPLE!!"), (0.60, 0.10, "MUSIC COMPOSED BY"), (0.38, 0.135, "ZUN, TEAM SHANGHAI ALICE"), (0.02, 0.10, "ARRANGEMENT AND PICTURES"), (-0.18, 0.125, "OUR OWN, MADE FOR THIS PLAY"), (-0.42, 0.10, "NO RECORDING OF OTHERS IS USED")]),
    (3.80, 5.86, &[(0.98, 0.10, "WITH THANKS TO"), (0.74, 0.115, "ALSTROEMERIA RECORDS AND NOMICO"), (0.54, 0.10, "WHO MADE THE TUNE FAMOUS"), (0.28, 0.125, "AND ANIRA"), (0.08, 0.10, "WHO SHOWED IT IN SHADOWS"), (-0.24, 0.125, "A FAN WORK, NOT OFFICIAL,"), (-0.44, 0.125, "BASED ON TOUHOU PROJECT")]),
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
            moon(sheet, &frame, p2(0.0, -0.05), 1.25 + 0.05 * hit(now.beat(), 6.0), Ink::Tone(there));
            petals(sheet, &close(frame), now.seconds, 70, v3(2.0, -0.6, 0.2), 0.050);
            let place = Place::at(v3(0.0, APPLE_Y + 0.02, 0.0)).yaw(0.5 + b * 0.35).roll(0.12).pitch(0.22);
            palm(sheet, &camera, PALM, 1.0, Some(&place));
            props::apple(paper.red, &camera, &place, SIZE);
            paper.red.ink(Ink::WHITE);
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
        let camera = close(frame);
        petals(sheet, &camera, now.seconds, 60, v3(0.9, -0.9, 0.2), 0.045);
        sheet.flood(Ink::Veil(0.0, 0.45));
        // Below the words the apple hops on with the beat, on its way to whoever has it next.
        let on = arrive(part(OFF + 0.35, OFF + 0.7, b)) * (1.0 - part(5.80, 5.97, b));
        let t = now.beat();
        let at = v3(mix(-1.75, 1.75, part(OFF + 0.35, 5.9, b)), -1.02 + 0.30 * 4.0 * t * (1.0 - t), 0.0);
        props::apple(sheet, &camera, &Place::at(at).roll(-now.seconds * 6.0).pitch(0.2), 0.26);
        sheet.ink(Ink::Tone(on));
        for (from, to, lines) in THANKS {
            // A line with each sixteenth, so that all of them are there after two beats.
            for (i, (y, high, words)) in lines.iter().enumerate() {
                let from = from + i as f32 * 0.0625;
                let there = smooth(part(from, from + 0.08, b)) * (1.0 - smooth(part(to, to + 0.08, b)));
                if there > 0.0 {
                    text(sheet, &frame, words, p2(0.0, *y), *high, 0.14, |_| 1.0);
                    sheet.ink(Ink::Veil(1.0, there));
                }
            }
        }
    }
}
