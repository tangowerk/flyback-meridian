//! What is seen.

use alloc::{format, vec::Vec};

use crate::canvas::{Canvas, HEIGHT, Ramp, WHITE, WIDTH, far, hue, mix, part, ramp};
use crate::math::{ONE, PX, cos, length, sin};
use crate::world::*;
use crate::{BEST, DEMO, Game, NAME, TITLE, logo};

/// Of each kind, by number; the last one is the spark.
const COLOURS: [u32; 5] = [0x10_D8FF, 0xFF_D010, 0xFF_2010, 0xB0_30FF, 0xFF_9030];
/// The tail from its fresh end on.
const TAIL: [u32; 6] = [0xFF_F0B0, 0xFF_B030, 0xFF_5040, 0xE0_3090, 0x80_30D0, 0x20_2890];
const RED: u32 = 0xFF_3020;

/// Of a level: its border and its ground.
fn theme(level: i32) -> u32 {
    // Pure blue is dark on a tube.
    mix(hue([150, 190, 110, 215, 85, 170][(level - 1).rem_euclid(6) as usize]), WHITE, 45)
}

/// Stars that move against the spark, in two depths.
fn sky(c: &mut Canvas, x: i32, y: i32, time: i32) {
    let mut n = 0x1234_5679u32;
    for i in 0..46 {
        let at = |n: u32, size: usize| ((n >> 8) % (size as u32 * 256)) as i32;
        let (px, py) = (at(crate::math::random(&mut n) << 8, WIDTH), at(crate::math::random(&mut n) << 8, HEIGHT));
        let deep = if i % 3 == 0 { 10 } else { 22 };
        let wrap = |v: i32, size: usize| v.rem_euclid(size as i32 * PX);
        let light = 70 + 40 * sin(time * 300 + i * 9000) / ONE;
        c.glow(wrap(px - x / deep - time * (30 / deep), WIDTH), wrap(py - y / deep, HEIGHT), if i % 3 == 0 { 3 } else { 2 }, part(0x90_A0FF, light * 2));
    }
}

/// Dots on the ground. A shock moves them, and the spark lights them.
fn ground(c: &mut Canvas, colour: u32, waves: &[Wave], lamp: Option<(i32, i32)>) {
    let [left, top, right, bottom] = FIELD;
    for row in 0..(bottom - top) / 15 {
        for column in 0..(right - left) / 15 {
            let (mut x, mut y) = ((left + 11 + column * 15) * PX, (top + 10 + row * 15) * PX);
            let mut light = 44;
            for w in waves {
                let (dx, dy) = (x - w.x, y - w.y);
                let l = length(dx, dy).max(1);
                let off = 22 - (l / PX - w.age * 5).abs();
                if off > 0 {
                    let push = off * (60 - w.age) / 60;
                    (x, y) = (x + dx / 16 * push * 10 / (l / 16 + 1), y + dy / 16 * push * 10 / (l / 16 + 1));
                    light += push * 12;
                }
            }
            if let Some((lx, ly)) = lamp {
                light += (60 - length(x - lx, y - ly) / PX).max(0) * 2;
            }
            c.glow(x, y, 2, part(mix(colour, WHITE, (light - 60).clamp(0, 128)), light * 2));
        }
    }
}

/// The border burns down with the time, from the middle of the top to both sides.
fn border(c: &mut Canvas, colour: u32, left_over: i32, whole: i32, time: i32) {
    let [left, top, right, bottom] = FIELD;
    let (half, high) = ((right - left) / 2, bottom - top);
    let way = half * 2 + high;
    let burnt = if whole > 0 { way * (whole - left_over.clamp(0, whole)) / whole } else { 0 };
    let hurry = whole > 0 && left_over < whole / 4;
    let ember = if hurry { mix(colour, RED, 160 + 90 * sin(time * 2600) / ONE) } else { colour };
    // Two lines wide and with a soft edge to both sides.
    let mut line = |x: i32, y: i32, wide: i32, high: i32, lit: bool| {
        let colour = if lit { ember } else { part(colour, 46) };
        for (grow, light) in [(0, 200), (1, 60), (3, 26)] {
            let (gx, gy) = if wide > high { (0, grow) } else { (grow, 0) };
            c.fill(x - gx, y - gy, wide + 2 * gx, high + 2 * gy, part(colour, light));
        }
    };
    let leg = |from: i32, long: i32, draw: &mut dyn FnMut(i32, i32, bool)| {
        let gone = (burnt - from).clamp(0, long);
        if gone > 0 {
            draw(0, gone, false);
        }
        if gone < long {
            draw(gone, long - gone, true);
        }
    };
    let middle = left + half;
    for side in [-1, 1] {
        let across = |x: i32, long: i32| if side > 0 { x } else { 2 * middle - x - long };
        leg(0, half, &mut |at, long, lit| line(across(middle + at, long), top, long, 2, lit));
        leg(half, high, &mut |at, long, lit| line(if side > 0 { right } else { left - 2 }, top + at, 2, long, lit));
        leg(half + high, half, &mut |at, long, lit| line(across(right - at - long, long), bottom, long, 2, lit));
    }
    if burnt > 0 && burnt < way {
        for side in [-1, 1] {
            let (x, y) = if burnt < half { (burnt, top + 1) } else if burnt < half + high { (half, top + burnt - half) } else { (way - burnt, bottom + 1) };
            c.glow((middle + side * x) * PX, y * PX, 9, 0xFF_B060);
            c.glow((middle + side * x) * PX, y * PX, 4, WHITE);
        }
    }
}

/// One of the things. `strength`: 256 is all there.
fn thing(c: &mut Canvas, kind: i32, x: i32, y: i32, angle: i32, strength: i32) {
    let colour = COLOURS[(kind & 3) as usize];
    let line = ramp(colour, 15, 88, strength);
    let (s, k) = (sin(angle), cos(angle));
    let turned = move |x: i32, y: i32| (((x * k + y * s) / ONE).abs(), ((y * k - x * s) / ONE).abs());
    c.glow(x, y, 18, part(colour, 60 * strength / 256));
    match kind {
        MOTE => {
            let radius = 84 + 10 * sin(angle * 3) / ONE;
            c.figure(x, y, 11, &line, |x, y| (far(x, y) - radius).abs());
            c.glow(x, y, 4, part(WHITE, 200 * strength / 256));
        }
        DART => {
            let slim = 5 + 2 * sin(angle * 2) / ONE;
            c.figure(x, y, 13, &line, move |x, y| ((x.abs() * 8 / slim + y.abs()) - 112).abs() * 10 / 16);
            c.glow(x, y, 4, part(WHITE, 200 * strength / 256));
        }
        THORN => {
            // Four long points and four short ones, full of light.
            let star = move |x: i32, y: i32| {
                let (a, b) = turned(x, y);
                let long = a.max(b) + a.min(b) * 4;
                let short = (a - b).abs() * 3 + a + b;
                ((long - 150).max(0) / 3).min((short - 150).max(0) / 3)
            };
            c.figure(x, y, 13, &ramp(colour, 12, 70, strength), star);
            c.glow(x, y, 6, part(0xFF_C080, 220 * strength / 256));
        }
        _ => {
            // A square with open corners and nothing in it.
            c.figure(x, y, 16, &line, move |x, y| {
                let (a, b) = turned(x, y);
                (a.max(b) - 118).abs() + (a.min(b) - 64).max(0)
            });
        }
    }
}

fn tail(c: &mut Canvas, points: &[Point], length: i32) {
    let count = points.len() as i32;
    let length = length.max(count).max(1);
    let mut line: Ramp = [0; 64];
    let mut last = points.first().map_or((0, 0), |p| (p.x, p.y));
    for (i, p) in (0..count).rev().zip(points) {
        // `i`: how old it is.
        if i % 4 == 3 || i == count - 1 {
            let place = i * 5 * 256 / length;
            let k = (place / 256).clamp(0, 4) as usize;
            let colour = mix(TAIL[k], TAIL[k + 1], place - k as i32 * 256);
            line = ramp(colour, 22 - 12 * i / length, 86 - 36 * i / length, 256 - 90 * i / length);
        }
        c.line(last, (p.x, p.y), 5, &line);
        last = (p.x, p.y);
    }
}

/// Filled line by line, as a tube does it, with a bright bar that runs through.
fn ring(c: &mut Canvas, ring: &Ring) {
    let left = GLOW - ring.age;
    let light = 200 * left * left / (GLOW * GLOW);
    let colour = if ring.broken != 0 { COLOURS[HOLLOW as usize] } else { hue(96 + ring.age * 3) };
    let (min, max) = ring.points.iter().fold((i32::MAX, 0), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let (min, max) = ((min / PX).max(0), (max / PX).min(HEIGHT as i32 - 1));
    let bar = min + (max - min + 40) * ring.age / 16;
    let mut ends: Vec<i32> = Vec::new();
    for y in min..=max {
        let at = y * PX + PX / 2;
        ends.clear();
        let mut b = ring.points[ring.points.len() - 1];
        for &a in &ring.points {
            if (a.y > at) != (b.y > at) {
                // In order from the left; there are few.
                let x = (a.x + ((b.x - a.x) as i64 * (at - a.y) as i64 / (b.y - a.y) as i64) as i32) / PX;
                let place = ends.iter().position(|e| *e > x).unwrap_or(ends.len());
                ends.insert(place, x);
            }
            b = a;
        }
        let run = (24 - (y - bar).abs() * 2).max(0) * 7;
        let row = light * if y % 2 == 0 { 200 } else { 120 } / 256 + run;
        // A broken one has holes.
        if ring.broken != 0 && (y + ring.age) % 6 < 3 {
            continue;
        }
        for pair in ends.as_chunks::<2>().0 {
            c.fill(pair[0], y, pair[1] - pair[0], 1, part(colour, row));
        }
    }
    let edge = ramp(mix(colour, WHITE, 100), 26, 90, 256 * left / GLOW);
    let ends = ring.points.iter().zip(ring.points.iter().cycle().skip(1));
    ends.for_each(|(a, b)| c.line((a.x, a.y), (b.x, b.y), 5, &edge));
}

fn hero(c: &mut Canvas, n: &Plain, time: i32) {
    // It blinks as long as nothing hurts it, slowly enough for the eyes.
    let light = if n.safe > 0 { 190 + 66 * sin(time * 4000) / ONE } else { 256 };
    c.glow(n.x, n.y, if n.dash > 0 { 34 } else { 24 }, part(0xFF_9030, light * 150 / 256));
    c.glow(n.x, n.y, 9, part(0xFF_F0C0, light));
    c.glow(n.x, n.y, 5, WHITE);
    if n.charge >= CHARGE {
        // Ready to dash.
        let halo = ramp(0xFF_B040, 6, 40, 130 * light / 256);
        c.figure(n.x, n.y, 12, &halo, |x, y| (far(x, y) - 140).abs());
    }
    if n.safe > 0 {
        let halo = ramp(0x60_C0FF, 14, 70, (n.safe * 4).min(200));
        c.figure(n.x, n.y, 15, &halo, |x, y| (far(x, y) - 176).abs());
    }
}

fn field(c: &mut Canvas, w: &World, time: i32) {
    let n = &w.now;
    let colour = theme(n.level);
    c.shift = if matches!(n.phase, DEAD | OVER) && n.ticks < 24 {
        let far = (24 - n.ticks) * PX / 6;
        (sin(n.ticks * 17000) * far / ONE, sin(n.ticks * 23000) * far / ONE)
    } else {
        (0, 0)
    };
    let alive = matches!(n.phase, PLAY | CLEAR);
    sky(c, n.x, n.y, time);
    // First what doesn't add up.
    tail(c, &w.tail, n.length);
    ground(c, colour, &w.waves, alive.then_some((n.x, n.y)));
    w.rings.iter().for_each(|r| ring(c, r));
    border(c, colour, n.time, if n.phase == CLEAR { 0 } else { n.whole }, time);
    for t in &w.things {
        if t.age < 0 {
            continue;
        }
        // At the end they step back behind the words.
        let there = (t.age * 256 / ARRIVE).min(if n.phase == OVER { (256 - n.ticks * 4).max(110) } else { 256 });
        thing(c, t.kind, t.x, t.y, t.angle, there * there / 256);
        if t.age < ARRIVE {
            // A ring that closes says where it will be.
            let radius = (ARRIVE - t.age) * 4;
            let halo = ramp(COLOURS[(t.kind & 3) as usize], 8, 50, 170);
            c.figure(t.x, t.y, 15, &halo, |x, y| (far(x, y) - radius).abs());
        }
    }
    for s in &w.sparks {
        let colour = COLOURS[s.kind.clamp(0, 4) as usize];
        c.glow(s.x, s.y, 5, part(colour, s.life * 9));
        c.glow(s.x, s.y, 2, part(WHITE, s.life * 8));
    }
    if alive {
        hero(c, n, time);
    }
    for l in &w.labels {
        let light = ((LABEL - l.age) * 12).min(256);
        let (x, y) = (l.x / PX, l.y / PX - 8 - l.age / 4);
        let (text, size, colour) = match l.value {
            SAYS_BROKEN => ("BROKEN".into(), 2, 0xD0_60FF),
            SAYS_LIFE => ("EXTRA LIFE".into(), 2, 0x60_FF90),
            SAYS_SWEEP => ("CLEAN SWEEP 1000".into(), 2, 0xFF_E060),
            v => (format!("{v}"), if v >= 160 { 3 } else { 2 }, if l.age % 8 < 4 { 0xFF_FFFF } else { 0xFF_E060 }),
        };
        let half = text.len() as i32 * 8;
        let x = x.clamp(26 + half, WIDTH as i32 - 26 - half);
        c.sign(&text, x - half, y.clamp(40, 188), size, part(colour, light), part(mix(colour, 0xFF_6020, 110), light));
    }
}

fn head(c: &mut Canvas, game: &Game) {
    let n = &game.world.now;
    c.shift = (0, 0);
    c.text(&format!("{}", n.score), 24, 17, 2, WHITE, 0x40_C0FF);
    c.centred(&format!("NIGHT {}", n.level), 176, 17, 1, 0xD0_E0FF, theme(n.level));
    for i in 0..n.lives.min(6) {
        let x = (290 - i * 15) * PX;
        c.glow(x, 24 * PX, 8, 0xC0_5010);
        c.glow(x, 24 * PX, 4, 0xFF_F0C0);
    }
}

/// `n` letters in the middle, larger than all else.
fn banner(c: &mut Canvas, text: &str, y: i32, age: i32, last: i32, top: u32, bottom: u32) {
    let light = (age * 20).min((last - age) * 16).clamp(0, 256);
    c.centred(text, 160, y, 3, part(top, light), part(bottom, light));
}

/// Under the title, one after the other.
fn page(c: &mut Canvas, game: &Game) {
    let time = game.ticks;
    let (at, which) = (time % 420, time / 420 % 2);
    let light = (at * 12).min((420 - at) * 12).clamp(0, 256);
    let ink = part(0xC0_D0FF, light);
    let dim = part(0x70_90E0, light);
    if which == 0 {
        for (kind, x, word) in [(MOTE, 44, ""), (DART, 68, "RING THEM"), (THORN, 196, "DODGE")] {
            thing(c, kind, x * PX, 160 * PX, time * 500, light);
            c.text(word, x + 18, 152, 1, ink, dim);
        }
        thing(c, HOLLOW, 56 * PX, 182 * PX, time * 380, light);
        c.text("NEVER RING THIS", 86, 174, 1, ink, dim);
    } else {
        c.centred("STEER  ARROWS OR STICK", 160, 148, 1, ink, dim);
        c.centred("DASH  OK, SPACE OR BUTTON", 160, 166, 1, ink, dim);
        c.centred("MORE IN ONE RING: FAR MORE POINTS", 160, 184, 1, part(0xFF_E080, light), part(0xFF_9030, light));
    }
}

fn title(c: &mut Canvas, game: &Game) {
    let time = game.ticks;
    let round = |a: i32| (160 * PX + sin(time * 70 + a) * 90 / ONE * PX, 100 * PX + cos(time * 110 + a) * 40 / ONE * PX);
    let (x, y) = round(0);
    sky(c, x, y, time);
    logo::draw(c, 38, 105, time * 6, time);
    if time > 110 {
        page(c, game);
    }
    let best = game.table.entry(0);
    c.centred(&format!("BEST {} {}", best.score, best.text()), 160, 15, 1, 0xFF_E080, 0xFF_7020);
    // From dark to bright and back, no hard blinking.
    let light = 150 + 100 * sin(time * 900) / ONE;
    c.centred("PRESS OK TO PLAY", 160, 206, 1, part(WHITE, light), part(0x40_FFC0, light));
}

fn table(c: &mut Canvas, game: &Game, mark: Option<usize>) {
    c.centred("BRIGHTEST NIGHTS", 160, 17, 2, 0xFF_F0A0, 0xFF_6020);
    for i in 0..crate::PLACES {
        let e = game.table.entry(i);
        // They come in one after the other.
        let light = ((game.ticks - i as i32 * 6) * 16).clamp(0, 256);
        let mine = mark == Some(i);
        let colour = if mine { mix(WHITE, 0xFF_C040, 128 + 120 * sin(game.ticks * 1500) / ONE) } else { hue(118 + i as i32 * 14) };
        let (top, bottom) = (part(mix(colour, WHITE, 130), light), part(colour, light));
        let y = 42 + i as i32 * 19;
        c.text(&format!("{}", i + 1), 38, y, 2, top, bottom);
        c.text(e.text(), 74, y, 2, top, bottom);
        let score = format!("{}", e.score);
        c.text(&score, 228 - 16 * score.len() as i32, y, 2, top, bottom);
        c.text(&format!("N{}", e.level), 250, y, 1, top, bottom);
    }
}

fn enter_name(c: &mut Canvas, game: &Game) {
    let place = game.place.clamp(0, crate::PLACES as i32 - 1) as usize;
    table(c, game, Some(place));
    // The letter that is being chosen.
    let y = 42 + place as i32 * 19;
    let x = 74 + 16 * game.letter.clamp(0, 2);
    let light = 170 + 80 * sin(game.ticks * 1800) / ONE;
    c.fill(x, y + 17, 15, 3, part(WHITE, light));
    c.glow((x + 8) * PX, (y + 8) * PX, 20, part(0x40_80FF, light));
    c.centred("UP AND DOWN: LETTER   OK: NEXT", 160, 204, 1, 0xC0_D0FF, 0x70_90E0);
}

/// All of it.
pub fn draw(c: &mut Canvas, game: &Game) {
    c.pixels.fill(0);
    c.shift = (0, 0);
    match game.mode {
        TITLE => title(c, game),
        BEST => {
            sky(c, game.ticks * 40, 0, game.ticks);
            table(c, game, None);
        }
        NAME => {
            sky(c, game.ticks * 40, 0, game.ticks);
            enter_name(c, game);
        }
        _ => {
            let w = &game.world;
            let n = &w.now;
            field(c, w, game.ticks);
            head(c, game);
            if n.phase == PLAY && n.ticks < 80 && n.rings == 0 && n.time > n.whole - 80 {
                banner(c, &format!("NIGHT {}", n.level), 80, n.ticks, 80, WHITE, theme(n.level));
            }
            if n.phase == CLEAR {
                banner(c, "ALL CAUGHT", 84, n.ticks, 110, 0xFF_FFFF, 0x30_FFA0);
            }
            if n.phase == OVER {
                banner(c, "GAME OVER", 104, n.ticks, 1000, 0xFF_E0C0, RED);
                let light = (n.ticks * 10 - 300).clamp(0, 256);
                c.centred(&format!("MOST IN ONE RING: {}", n.best), 160, 146, 1, part(WHITE, light), part(0x60_A0FF, light));
            } else if n.phase == PLAY && n.time < 0 && n.time > -110 {
                banner(c, "TOO LATE!", 84, -n.time, 110, 0xFF_E060, RED);
            }
            if game.mode == DEMO {
                let light = 130 + 90 * sin(game.ticks * 900) / ONE;
                c.centred("PRESS OK TO PLAY", 160, 200, 1, part(WHITE, light), part(0x40_FFC0, light));
            }
        }
    }
    debug_assert!(c.pixels.iter().all(|p| p >> 24 == 0));
}
