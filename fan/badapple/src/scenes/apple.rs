//! The beginning, cut to the drums: a line, a light, an apple that falls into a hand; and the hand that throws it, and the title.

use luneo_beam_shadow::curve::ellipse;
use luneo_beam_shadow::letters::text;
use luneo_beam_shadow::math::{Dice, P2, Place, TAU, V3, arrive, floor, hit, leave, mix, p2, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};
use luneo_beam_shadow::synth::Drum;

use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, band, cloud, falling, half, moon, petals, stars};
use crate::score::struck;

pub struct Fall;

/// Where the apple is caught, and when.
const CATCH: f32 = 7.5;

/// The wrist of the hand that takes it, and how large that is.
pub(super) const PALM: V3 = v3(0.60, -0.92, 0.0);
pub(super) const APPLE_Y: f32 = -0.44;
const LARGE: f32 = 6.2;

pub(super) const SIZE: f32 = 0.66;

/// Its fingers point to the left and a little up, its palm up.
fn wrist(at: V3) -> Place {
    Place { x: v3(0.0, 0.0, -1.0), y: v3(-1.0, 0.0, 0.0), z: v3(0.0, 1.0, 0.0), at }.pitch(0.10).yaw(0.12)
}

/// The thumb of an open hand: on the near side of what is in it, with light between them.
fn thumb(sheet: &mut Sheet, camera: &Camera, at: V3, shut: f32) {
    props::thumb(sheet, camera, &wrist(at), mix(0.55, 1.02, shut), mix(0.05, 0.20, shut), 0.0, -1.0, LARGE);
}

/// An open hand, seen from its thumb's side, with an apple in it that it holds from below: fingers are seen on one side of that, each for itself, the
/// thumb on the other.
pub(super) fn palm(sheet: &mut Sheet, camera: &Camera, at: V3, shut: f32, apple: Option<&Place>) {
    let finger = |i: f32| mix(0.12 + 0.05 * i, 0.17 + 0.075 * i, shut);
    props::hand(sheet, camera, &wrist(at), [finger(0.0), finger(1.0), finger(2.0), finger(3.0)], mix(1.2, 0.7, shut), -1.0, LARGE);
    thumb(sheet, camera, at, shut);
    if let Some(place) = apple {
        props::apple(sheet, camera, place, SIZE);
    }
    sheet.ink(Ink::BLACK);
}

pub(super) fn close(frame: Frame) -> Camera {
    Camera::new(frame, v3(0.0, 0.0, 10.0), v3(0.0, 0.0, 0.0), 10.0, 0.0)
}

/// The three strokes that bars 4 and 5 begin with, and what is seen at each of them: how near, where, how it is turned.
const STROKES: [f32; 3] = [0.0, 0.1875, 0.375];
const NEAR: [(f32, P2, f32); 3] = [(2.5, p2(0.35, -0.10), 0.5), (1.5, p2(-0.45, 0.25), 2.4), (3.6, p2(0.10, 0.35), 4.0)];

/// Which of the three it is, and how long ago it was struck.
fn stroke(since: f32) -> (usize, f32) {
    let i = STROKES.iter().rposition(|s| *s <= since).unwrap_or(0);
    (i, since - STROKES[i])
}

impl Fall {
    /// Said openly, and before anything else; each line comes with a beat.
    fn note(sheet: &mut Sheet, frame: &Frame, b: f32) {
        for (i, (line, y)) in [("A FAN WORK", 0.36), ("BASED ON TOUHOU PROJECT", 0.02), ("NOT OFFICIAL", -0.32)].into_iter().enumerate() {
            let there = swing(part(0.0, 0.12, b - 0.375 - 0.125 * i as f32));
            if there > 0.0 {
                text(sheet, frame, line, p2(0.0, y), 0.15 * there, 0.14, |_| 1.0);
            }
        }
    }

    /// How far it has turned: on and on, and each stroke of the drums gives it another push.
    fn turned(b: f32) -> f32 {
        let pushes: f32 = [4.625, 4.6875, 4.75, 4.8125, 4.875, 4.9375, 5.625, 5.6875, 5.75, 5.8125, 5.875, 5.9375].into_iter().map(|at| 0.35 * arrive(part(0.0, 0.08, b - at))).sum();
        b.min(CATCH) * 1.5 + pushes + 3.0 * smooth(part(6.0, CATCH, b))
    }
}

impl Scene for Fall {
    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let camera = close(frame);
        // A picture tube comes on with the first stroke: a line, and the line opens.
        if b < 0.375 {
            let (wide, high) = (arrive(part(0.0, 0.10, b)) * EDGE.x, mix(0.012, EDGE.y, leave(part(0.10, 0.36, b))));
            frame.add(sheet, ellipse(p2(0.0, 0.0), p2(wide, high * 1.3), 60));
            sheet.ink(Ink::WHITE);
            return;
        }
        let snare = hit(struck(b, &[Drum::Snare]), 14.0);
        let all = hit(struck(b, &[Drum::Crash]), 14.0);
        if b < 2.5 {
            // With the second crash light and dark change.
            sheet.flood(Ink::WHITE);
            let kick = hit(struck(b, &[Drum::Kick]), 12.0);
            petals(sheet, &camera, now.seconds * 1.6, 110, v3(0.7, -1.8, 0.2), 0.075);
            sheet.flood(Ink::Veil(1.0, 0.35));
            Self::note(sheet, &frame.seen(p2(0.0, 0.0), 1.0 + 0.035 * kick, 0.0), b);
            sheet.ink(Ink::BLACK);
            if b >= 2.0 {
                sheet.flood(Ink::Flip);
            }
            return;
        }
        let turn = Self::turned(b);
        let place = |at: V3| Place::at(at).yaw(turn * 0.9).roll(0.12 + 0.55 * sin(turn * 0.8) * (1.0 - smooth(part(6.8, CATCH, b)))).pitch(0.25);
        if b < 4.0 {
            // A light from above that looks for it, brighter with each stroke.
            sheet.flood(Ink::BLACK);
            falling(sheet, &frame, now.since(2.5) * 0.9, 60, 0.25);
            let there = arrive(part(2.5, 2.7, b));
            let sway = 0.75 * sin(now.since(2.5) * TAU * 0.75) * (1.0 - 0.6 * part(3.0, 4.0, b));
            for i in 0..5 {
                let by = there * (1.0 - 0.05 * i as f32);
                frame.add(sheet, [p2(-0.22 * by, 1.7), p2(0.22 * by, 1.7), p2(0.95 * by + sway, -1.8), p2(-0.95 * by + sway, -1.8)]);
                sheet.ink(Ink::Veil(1.0, 0.20 + 0.12 * snare));
            }
            let fall = part(2.6, 4.0, b);
            props::apple(sheet, &camera, &place(v3(sway * (1.15 - 1.1 * fall) * 0.5, mix(1.9, 0.0, arrive(fall)) - 0.35 * fall * fall, 0.0)), SIZE);
            sheet.ink(Ink::BLACK);
            return;
        }
        if b < 4.625 || (5.0..5.625).contains(&b) {
            // Three strokes, three pictures, light and dark in turns. The second time it is the hand that waits.
            let (i, age) = stroke(b % 1.0);
            let is_hand = b >= 5.0;
            let is_light = i.is_multiple_of(2) != is_hand;
            sheet.flood(Ink::WHITE);
            falling(sheet, &frame, b * 5.0, 50, 0.9);
            let (large, at, roll) = NEAR[i];
            if is_hand {
                let zoom = [1.15, 1.6, 2.3][i] + 0.6 * age;
                let camera = close(frame.seen(p2(0.15 - 0.1 * i as f32, -0.70 - 0.4 * age), zoom, 0.12 * (i as f32 - 1.0) + 0.3 * age));
                palm(sheet, &camera, PALM, 0.5 - 0.5 * smooth(age * 3.0), None);
            } else {
                let place = Place::at(v3(at.x, at.y - 0.8 * age, 0.0)).roll(roll + 2.0 * age).yaw(roll * 1.7 + age * 5.0).pitch(0.35);
                props::apple(sheet, &camera, &place, large * SIZE * (1.0 + 0.5 * age));
                sheet.ink(Ink::BLACK);
            }
            if !is_light {
                sheet.flood(Ink::Flip);
            }
            return;
        }
        // We fall with it: lines go up, faster and faster, and with every beat a ring runs away from it. Then the hand comes from below.
        let grown = mix(0.95, 3.0, leave(part(6.5, CATCH - 0.05, b)));
        let toms = hit(struck(b, &[Drum::Tom, Drum::High, Drum::Floor]), 14.0);
        let since = now.since(CATCH);
        let given = hit(since, 3.0) * -0.12 * sin((since * 9.0).clamp(0.0, 3.1));
        let y = mix(0.12, APPLE_Y, smooth(part(6.7, CATCH, b))) + given + 0.05 * sin(b * TAU);
        frame.add(sheet, ellipse(p2(0.0, 0.10), p2(grown, grown) * (1.0 + 0.10 * toms.max(snare * 0.6)), 60));
        sheet.ink(Ink::WHITE);
        let way = 3.0 * b + 4.0 * part(5.6, CATCH, b) * part(5.6, CATCH, b) * 1.9 - 2.5 * (b - CATCH).max(0.0);
        falling(sheet, &frame, way, 70, mix(0.5, 1.5, part(5.6, 7.0, b)));
        if b < CATCH {
            // Quarters first, and eighths when the snare gets denser.
            let often = if b < 6.5 { 4.0 } else { 8.0 };
            let age = b * often % 1.0;
            band(sheet, &frame, p2(0.0, y), 0.45 + 2.2 * age, 0.10 * (1.0 - 0.6 * age));
        } else {
            band(sheet, &frame, p2(0.0, y), 3.2 * arrive(part(0.0, 0.30, since)), 0.30);
            // What is left of the bar is counted by the hats.
            let age = since * 8.0 % 1.0;
            band(sheet, &frame, p2(0.0, y), 0.45 + 0.9 * age, 0.05 * (1.0 - age));
        }
        let rise = smooth(part(6.3, CATCH - 0.05, b));
        let shut = swing(part(CATCH - 0.06, CATCH + 0.12, b));
        let place = place(v3(0.0, y, 0.0));
        if rise > 0.0 {
            palm(sheet, &camera, v3(PALM.x, mix(-2.6, PALM.y, rise) + given, PALM.z), shut, Some(&place));
        } else {
            props::apple(sheet, &camera, &place, SIZE);
            sheet.ink(Ink::BLACK);
        }
        if all > 0.05 && b >= CATCH {
            sheet.flood(Ink::Veil(1.0, all * 0.8));
        }
    }
}

pub struct Throw;

impl Scene for Throw {
    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        let camera = close(frame);
        if b < 4.0 {
            // White, a dark hand. Two beats to swing, then up it goes and we with it.
            sheet.flood(Ink::WHITE);
            let up = 0.6 * arrive(part(0.5, 3.4, b)) + 0.4 * part(0.5, 4.0, b);
            let climb = up * 14.0;
            for i in 0..14u32 {
                let mut dice = Dice::new(i * 5 + 2);
                let near = dice.range(0.35, 1.0);
                let y = 1.4 + i as f32 * 1.05 - climb * near;
                if y.abs() < 2.4 {
                    cloud(sheet, &frame, p2(dice.range(-1.6, 1.6), y), 0.9 + near, i + 1);
                    sheet.ink(Ink::Tone(1.0 - 0.55 * near));
                }
            }
            // The sky gets dark above the clouds, and there is the moon.
            let night = smooth(part(1.6, 3.2, b));
            for i in 0..4 {
                let y = mix(1.6, -2.0, night) - 0.09 * i as f32;
                frame.add(sheet, [p2(-EDGE.x, y), p2(EDGE.x, y), p2(EDGE.x, 9.0), p2(-EDGE.x, 9.0)]);
                sheet.ink(Ink::Veil(0.0, [0.35, 0.5, 0.7, 1.0][3 - i]));
            }
            stars(sheet, &frame, Ink::Veil(1.0, night), 0.4, 50, 0.0);
            falling(sheet, &frame, -climb * 0.45, 60, 0.6);
            moon(sheet, &frame, p2(0.0, mix(6.0, 0.0, arrive(part(1.0, 3.6, b)))), 1.02, Ink::WHITE);
            let dip = -0.22 * smooth(part(0.0, 0.32, b)) + 0.55 * smooth(part(0.32, 0.55, b));
            let gone = part(0.46, 0.60, b);
            // It flies ahead of us, and we come up to it.
            let flown = part(0.5, 3.6, b);
            let y = if flown <= 0.0 { APPLE_Y + dip } else { mix(APPLE_Y + 0.55, 0.0, smooth(flown)) + 0.95 * sin(flown * TAU / 2.0) * (1.0 - flown) };
            let place = Place::at(v3(0.0, y, 0.0)).yaw(6.0 + b * 3.0).pitch(0.25 - flown * TAU * 4.0).roll(0.12);
            let wrist = PALM + v3(0.0, dip - climb * 0.8, 0.0);
            if wrist.y > -3.4 {
                palm(sheet, &camera, wrist, 1.0 - gone, (flown <= 0.0).then_some(&place));
            }
            if flown > 0.0 {
                props::apple(sheet, &camera, &place, mix(SIZE, 0.80, smooth(part(2.4, 3.8, b))));
                sheet.ink(Ink::BLACK);
            }
            return;
        }
        // The title: a letter with each note. A line turns through the picture, and what it has passed is the other way round.
        let n = now.since(4.0);
        let (ground, ink) = (0.0, 1.0);
        sheet.flood(Ink::Tone(ground));
        let shake = hit(now.beat(), 7.0) * 0.012;
        let frame_ = frame.seen(p2(0.0, 0.0), 1.0 + 0.02 * n + shake, 0.05 * sin(n * TAU / 2.0));
        falling(sheet, &frame, -10.0 - now.seconds * 0.8, 40, 0.5);
        moon(sheet, &frame_, p2(0.0, 0.0), 1.02 + shake * 2.0, Ink::Tone(ink));
        // The apple turns in front of it, and grows until there is nothing else.
        let grow = 1.0 + 7.0 * leave(part(3.0, 4.0, n)) * part(3.0, 4.0, n);
        let place = Place::at(v3(0.0, -0.02, 0.0)).yaw(now.seconds * 2.2).pitch(0.22).roll(0.10 * sin(now.seconds * 2.0));
        props::apple(sheet, &Camera { frame: frame_, ..camera }, &place, 0.80 * grow);
        sheet.ink(Ink::Tone(ground));
        // On both sides of the moon's edge it is to be read.
        let away = leave(part(3.1, 3.7, n));
        let letter = |first: usize| move |i: usize| swing(part(0.0, 0.10, n - (first + i) as f32 * 0.125)) * (1.0 - away);
        text(sheet, &frame_, "BAD", p2(0.0, 0.98), 0.60, 0.21, letter(0));
        text(sheet, &frame_, "APPLE!!", p2(0.0, -0.98), 0.60, 0.21, letter(4));
        sheet.ink(Ink::Flip);
        half(sheet, &frame, p2(0.0, 0.0), n * TAU * 0.5 + 0.35 * floor(n * 2.0) - 0.35 * (1.0 - arrive(part(0.0, 0.25, n * 2.0 % 1.0))));
        sheet.ink(Ink::Flip);
    }
}
