//! The beginning: a line, a light, an apple that falls into a hand; and the hand that throws it, and the title.

use luneo_beam_shadow::curve::ellipse;
use luneo_beam_shadow::letters::text;
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, arrive, floor, hit, leave, mix, p2, part, sin, smooth, swing, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Camera, Frame};

use crate::play::{Now, Paper, Scene};
use crate::props;
use crate::scenery::{EDGE, cloud, moon, stars};

pub struct Fall;

/// Where the apple is caught, and when.
const CATCH: f32 = 7.0;

/// The wrist of the hand that takes it, and how large that is.
pub(super) const PALM: V3 = v3(0.52, -0.92, 0.0);
pub(super) const APPLE_Y: f32 = -0.44;
const LARGE: f32 = 6.2;

/// With a line of light around it, where dark lies on dark.
fn lit_apple(sheet: &mut Sheet, camera: &Camera, place: &Place, rim: f32) {
    if rim > 0.0 {
        props::apple(sheet, camera, place, SIZE * 1.045);
        sheet.ink(Ink::Tone(rim));
    }
    props::apple(sheet, camera, place, SIZE);
    sheet.ink(Ink::BLACK);
}
pub(super) const SIZE: f32 = 0.66;

/// Its fingers point to the left and a little up, its palm up.
fn wrist(at: V3) -> Place {
    Place { x: v3(0.0, 0.0, -1.0), y: v3(-1.0, 0.0, 0.0), z: v3(0.0, 1.0, 0.0), at }.pitch(0.10).yaw(0.12)
}

/// The thumb of an open hand, which lies before what is in it.
pub(super) fn thumb(sheet: &mut Sheet, camera: &Camera, at: V3, shut: f32, more: f32) {
    props::thumb(sheet, camera, &wrist(at), mix(0.05, 0.42, shut), 1.0, -1.0, LARGE, more);
}

/// An open hand, seen from its thumb's side, with an apple in it: fingers behind that, the thumb in front.
pub(super) fn palm(sheet: &mut Sheet, camera: &Camera, at: V3, shut: f32, apple: Option<(&Place, f32)>) {
    let finger = mix(0.16, 0.50, shut);
    props::hand(sheet, camera, &wrist(at), [finger, finger * 0.98, finger * 0.94, finger * 0.90], mix(1.2, 0.7, shut), -1.0, LARGE, 0.0);
    sheet.ink(Ink::BLACK);
    let mut rim = 0.42;
    if let Some((place, r)) = apple {
        lit_apple(sheet, camera, place, r);
        rim = r;
    }
    thumb(sheet, camera, at, shut, 0.016);
    sheet.ink(Ink::Tone(rim));
    thumb(sheet, camera, at, shut, 0.0);
    sheet.ink(Ink::BLACK);
}

pub(super) fn close(frame: Frame) -> Camera {
    Camera::new(frame, v3(0.0, 0.0, 10.0), v3(0.0, 0.0, 0.0), 10.0, 0.0)
}

impl Scene for Fall {
    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        // A picture tube comes on: a dot, a line, and the line opens.
        let on = b / 0.75;
        if on < 1.0 {
            let wide = arrive(on / 0.4) * EDGE.x;
            let high = mix(0.012, EDGE.y, leave(part(0.4, 1.0, on)));
            frame.add(sheet, ellipse(p2(0.0, 0.0), p2(wide, high * 1.3), 60));
            sheet.ink(Ink::Tone(1.0 - 0.9 * part(0.45, 1.0, on)));
            return;
        }
        // The light from above: it was the whole picture just now.
        let light = 0.10 * (1.0 - part(0.75, 1.6, b)) + 0.0;
        sheet.flood(Ink::Tone(light));
        let narrow = smooth(part(0.75, 2.2, b));
        let (top, foot) = (mix(2.6, 0.30, narrow), mix(3.2, 0.95, narrow));
        for i in 0..9 {
            // Cones in each other, or its border would be a knife.
            let (by, tone) = (1.0 - 0.045 * i as f32, 0.05);
            let sway = 0.03 * sin(now.seconds * 0.7);
            frame.add(sheet, [p2(-top * by, 1.7), p2(top * by, 1.7), p2(foot * by + sway, -1.22), p2(-foot * by + sway, -1.22)]);
            sheet.ink(Ink::Veil(1.0, tone));
        }
        // Dust in it.
        for i in 0..46 {
            let mut dice = Dice::new(i * 31 + 3);
            let y = dice.one() - now.seconds * dice.range(0.01, 0.035);
            let at = p2(dice.range(-0.6, 0.6) + 0.06 * sin(now.seconds * dice.range(0.3, 0.8) + i as f32), (y - floor(y)) * 3.0 - 1.4);
            frame.add(sheet, ellipse(at, p2(0.006, 0.007) * dice.range(0.7, 1.7), 10));
        }
        sheet.ink(Ink::Veil(1.0, 0.55 * narrow));
        frame.add(sheet, ellipse(p2(0.0, -1.22), p2(0.95 * mix(3.0, 1.0, narrow), 0.12), 60));
        sheet.ink(Ink::Veil(1.0, 0.5));

        let camera = close(frame);
        // It falls slower than an apple does: this is its great moment. Then the hand takes it, and gives way.
        let fall = part(2.6, CATCH, b);
        let given = hit(now.since(CATCH), 3.0) * -0.10 * sin((now.since(CATCH) * 7.0).clamp(0.0, 3.1));
        let y = mix(2.1, APPLE_Y, 0.25 * fall + 0.75 * fall * fall) + given;
        let turn = now.seconds.min(CATCH * crate::score::BAR);
        let place = Place::at(v3(0.0, y, 0.0)).yaw(turn * 0.9).roll(0.75 * sin(turn * 0.8 + 0.6) * (1.0 - smooth(part(5.4, CATCH, b))) + 0.12).pitch(0.25);
        let rise = arrive(part(4.6, 6.4, b));
        let shut = swing(part(CATCH - 0.10, CATCH + 0.22, b));
        if fall > 0.0 && rise > 0.0 {
            palm(sheet, &camera, v3(PALM.x, mix(-2.6, PALM.y, rise) + given, PALM.z), shut, Some((&place, 0.42)));
        } else if fall > 0.0 {
            lit_apple(sheet, &camera, &place, 0.42);
        }
        // Said openly, and before anything else.
        let shown = smooth(part(1.1, 1.6, b)) * (1.0 - smooth(part(3.9, 4.4, b)));
        if shown > 0.0 {
            for (line, y) in [("A FAN WORK", 0.33), ("BASED ON TOUHOU PROJECT", 0.02), ("NOT OFFICIAL", -0.29)] {
                text(sheet, &frame, line, p2(0.0, y), 0.14, 0.13, |_| 1.0);
            }
            sheet.ink(Ink::Veil(1.0, shown));
        }
        let flash = hit(now.since(CATCH), 6.0);
        if flash > 0.01 {
            sheet.flood(Ink::Veil(1.0, flash * 0.9));
        }
        // And the light goes, all at once, before the drums.
        let dark = part(7.75, 7.9, b);
        if dark > 0.0 {
            sheet.flood(Ink::Veil(0.0, dark));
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
            let up = arrive(part(0.5, 3.4, b));
            let climb = up * 9.0;
            for i in 0..9u32 {
                let mut dice = Dice::new(i * 5 + 2);
                let near = dice.range(0.35, 1.0);
                let y = 1.4 + i as f32 * 1.05 - climb * near;
                if y.abs() < 2.4 {
                    cloud(sheet, &frame, p2(dice.range(-1.6, 1.6), y), 0.9 + near, i + 1);
                    sheet.ink(Ink::Tone(1.0 - 0.16 * near));
                }
            }
            // The sky gets dark above the clouds, and there is the moon.
            let night = smooth(part(1.6, 3.0, b));
            sheet.flood(Ink::Veil(0.0, night));
            stars(sheet, &frame, Ink::Veil(1.0, night), 0.4, 70, 0.0);
            moon(sheet, &frame, p2(0.0, mix(6.0, 0.0, arrive(part(1.0, 3.6, b)))), 1.02, Ink::WHITE);
            let dip = -0.22 * smooth(part(0.0, 0.32, b)) + 0.55 * smooth(part(0.32, 0.55, b));
            let gone = part(0.46, 0.60, b);
            // It flies ahead of us, and we come up to it.
            let flown = part(0.5, 3.6, b);
            let y = if flown <= 0.0 { APPLE_Y + dip } else { mix(APPLE_Y + 0.55, 0.0, smooth(flown)) + 0.95 * sin(flown * TAU / 2.0) * (1.0 - flown) };
            let place = Place::at(v3(0.0, y, 0.0)).yaw(6.0 + b * 3.0).pitch(0.25 - flown * TAU * 2.0).roll(0.12);
            let wrist = PALM + v3(0.0, dip - climb * 0.8, 0.0);
            if wrist.y > -3.4 {
                palm(sheet, &camera, wrist, 1.0 - gone, (flown <= 0.0).then_some((&place, 1.0)));
            }
            if flown > 0.0 {
                props::apple(sheet, &camera, &place, mix(SIZE, 0.80, smooth(part(2.4, 3.8, b))));
                sheet.ink(Ink::BLACK);
            }
            return;
        }
        // The title: a letter with each note, black and white change with each bar.
        let n = now.since(4.0);
        let is_dark = (n as i32) % 2 == 0;
        let (ground, ink) = if is_dark { (0.0, 1.0) } else { (1.0, 0.0) };
        sheet.flood(Ink::Tone(ground));
        let shake = hit(now.beat(), 7.0) * 0.012;
        let frame_ = frame.seen(p2(0.0, 0.0), 1.0 + 0.02 * n + shake, 0.0);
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
    }
}
