//! What they wear on their heads and hold in their hands. Each has a place: its y is the way up, or along the handle.

use alloc::vec::Vec;

use luneo_beam_shadow::curve::between;
use luneo_beam_shadow::math::{Place, TAU, V3, cos, mix, sin, v3};
use luneo_beam_shadow::sheet::Sheet;
use luneo_beam_shadow::solid::{Blob, Camera, cloth, hull, limb, turned};

fn rod(sheet: &mut Sheet, camera: &Camera, place: &Place, from: f32, to: f32, r: f32, more: f32) {
    limb(sheet, camera, &[(place.point(v3(0.0, from, 0.0)), r), (place.point(v3(0.0, to, 0.0)), r)], more);
}

/// Two loops and a knot, seen from behind her; `r`: how far a loop reaches.
pub fn bow(sheet: &mut Sheet, camera: &Camera, place: &Place, r: f32) {
    for side in [1.0f32, -1.0] {
        // The outline of a loop, and the same a little behind, so that it isn't gone from the side.
        let loop_ = [(0.0, 0.09), (0.40, 0.33), (0.98, 0.72), (1.13, 0.56), (1.02, 0.20), (1.10, -0.16), (0.45, -0.10)];
        let mut rows = Vec::with_capacity(28);
        for z in [0.10f32, -0.16] {
            rows.extend(loop_.map(|(x, y)| place.point(v3(side * x * r, y * r, z * r * (0.3 + x)))));
        }
        let (front, back) = rows.split_at(7);
        for i in 1..6 {
            camera.flat(sheet, &[front[0], front[i], front[i + 1]]);
            camera.flat(sheet, &[back[0], back[i], back[i + 1]]);
        }
        cloth(sheet, camera, &rows, 7, true);
    }
    hull(sheet, camera, &[Blob::ball(place.at, r * 0.16)], 0.0);
}

/// A brim that isn't quite flat, and a point that has a bend.
pub fn witch_hat(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    brim(sheet, camera, place, 0.27 * s, 0.05 * s);
    let at = |x: f32, y: f32, z: f32, r: f32| Blob { at: place.point(v3(x, y, z) * s), axes: [place.x * (r * s), place.y * (0.01 * s), place.z * (r * s)] };
    let cone = [at(0.0, 0.0, 0.0, 0.128), at(0.0, 0.10, -0.008, 0.093), at(0.006, 0.19, -0.03, 0.058), at(0.02, 0.265, -0.07, 0.030), at(0.045, 0.31, -0.125, 0.004)];
    for pair in cone.windows(2) {
        hull(sheet, camera, pair, 0.0);
    }
}

pub fn sun_hat(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    brim(sheet, camera, place, 0.25 * s, 0.035 * s);
    turned(sheet, camera, place, &[(0.0, 0.122 * s), (0.045 * s, 0.118 * s), (0.085 * s, 0.098 * s), (0.105 * s, 0.05 * s)]);
}

fn brim(sheet: &mut Sheet, camera: &Camera, place: &Place, r: f32, wave: f32) {
    const N: usize = 28;
    let mut points = Vec::with_capacity(3 * N);
    for (share, thick) in [(0.42, 0.004), (0.78, 0.0), (1.0, -0.002)] {
        points.extend((0..N).map(|i| {
            let a = i as f32 / N as f32 * TAU;
            let y = share * share * (wave * (0.45 * cos(2.0 * a) - 0.55) + 0.2 * wave * sin(3.0 * a + 1.0)) + thick;
            place.point(v3(sin(a) * r * share, y, cos(a) * r * share))
        }));
    }
    cloth(sheet, camera, &points, N, true);
    // From the side it still has an edge.
    let points: Vec<V3> = points[2 * N..].iter().flat_map(|p| [*p]).chain(points[2 * N..].iter().map(|p| *p + place.y * 0.007)).collect();
    cloth(sheet, camera, &points, N, true);
}

/// A light line round the foot of a hat, where it is seen.
pub fn hat_band(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    const N: usize = 24;
    let to_us = place.back(camera.place.at - place.at);
    let at = |i: usize, y: f32, r: f32| {
        let a = i as f32 / N as f32 * TAU;
        (v3(sin(a), 0.0, cos(a)), place.point(v3(sin(a) * r, y, cos(a) * r) * s))
    };
    for i in 0..N {
        let ((n, a), (_, b), (_, c), (_, d)) = (at(i, 0.016, 0.123), at(i + 1, 0.016, 0.123), at(i + 1, 0.034, 0.117), at(i, 0.034, 0.117));
        if n.dot(to_us) > 0.02 {
            camera.flat(sheet, &[a, b, c, d]);
        }
    }
}

/// Folded cloth across the hair, from ear to ear.
pub fn head_dress(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    for i in 0..9 {
        let a = mix(-1.15, 1.15, i as f32 / 8.0);
        hull(sheet, camera, &[Blob::ball(place.point(v3(sin(a) * 0.118, cos(a) * 0.128, 0.02) * s), 0.019 * s)], 0.0);
    }
}

pub fn head_dress_line(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    let points: Vec<(V3, f32)> = (0..13).map(|i| {
        let a = mix(-1.05, 1.05, i as f32 / 12.0);
        (place.point(v3(sin(a) * 0.105, cos(a) * 0.112, 0.055) * s), 0.0055 * s)
    }).collect();
    limb(sheet, camera, &points, 0.0);
}

/// Soft, with a frill around it.
pub fn cap(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32) {
    let egg = |at: V3, r: V3| Blob::egg(place, at * s, r * s);
    hull(sheet, camera, &[egg(v3(0.0, 0.055, -0.01), v3(0.135, 0.062, 0.13)), egg(v3(0.0, 0.0, 0.0), v3(0.118, 0.01, 0.12))], 0.0);
    for i in 0..18 {
        let a = i as f32 / 18.0 * TAU;
        hull(sheet, camera, &[egg(v3(sin(a) * 0.128, -0.008, cos(a) * 0.13), v3(0.026, 0.018, 0.026))], 0.0);
    }
    bow(sheet, camera, &place.moved(v3(0.125, 0.02, 0.0) * s).yaw(TAU / 4.0), 0.055 * s);
}

/// From between her shoulders: three long fingers with skin between them. `open`: from folded to spread, more is a beat upwards.
pub fn bat_wings(sheet: &mut Sheet, camera: &Camera, chest: &Place, open: f32, s: f32) {
    for side in [1.0f32, -1.0] {
        let root = chest.point(v3(side * 0.03, -0.05, -0.07) * s);
        // In the plane of the wing: out and up, a little backwards.
        let back = mix(-1.3, -0.32, open.min(1.0));
        let out = chest.turn(v3(side * cos(back), 0.0, sin(back)));
        let at = |x: f32, y: f32| root + (out * x + chest.y * y) * s;
        let lift = mix(-0.35, 0.0, open.min(1.0)) + (open - 1.0).max(0.0);
        let turn = |a: f32, r: f32| at(cos(a + lift) * r, sin(a + lift) * r);
        let wide = mix(0.45, 1.0, open.min(1.0));
        let wrist = turn(0.85, 0.40 * mix(0.8, 1.0, open));
        let tips = [turn(0.98 * wide, 0.60 + 0.18 * wide), turn(0.42 * wide, 0.80 * mix(0.6, 1.0, wide)), turn(-0.10 * wide, 0.70 * mix(0.6, 1.0, wide)), turn(-0.62 * wide, 0.42)];
        limb(sheet, camera, &[(root, 0.016 * s), (wrist, 0.012 * s), (tips[0], 0.002 * s)], 0.0);
        limb(sheet, camera, &[(wrist, 0.010 * s), (tips[1], 0.002 * s)], 0.0);
        limb(sheet, camera, &[(wrist, 0.009 * s), (tips[2], 0.002 * s)], 0.0);
        // The skin hangs in an arc between two fingers.
        let inner = root;
        let edges = [tips[0], tips[1], tips[2], tips[3]];
        for pair in edges.windows(2) {
            let low = pair[0].mix(pair[1], 0.5).mix(wrist.mix(inner, 0.4), 0.30);
            let mut last = pair[0];
            for k in 1..=8 {
                let t = k as f32 / 8.0;
                let next = pair[0].mix(low, t).mix(low.mix(pair[1], t), t);
                camera.flat(sheet, &[wrist, last, next]);
                last = next;
            }
        }
        camera.flat(sheet, &[wrist, tips[3], inner]);
        camera.flat(sheet, &[root, wrist, tips[3]]);
        limb(sheet, camera, &[(root, 0.012 * s), (tips[3], 0.002 * s)], 0.0);
    }
}

/// A stick with folded paper at its end.
pub fn wand(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32, more: f32) {
    rod(sheet, camera, place, -0.12 * s, 0.42 * s, 0.0075 * s, more);
    if more > 0.0 {
        return;
    }
    for side in [1.0f32, -1.0] {
        let mut at = v3(side * 0.012, 0.40, 0.0);
        for i in 0..4 {
            // Each fold hangs a little further out and lower than the one before.
            let next = at + v3(side * if i % 2 == 0 { 0.062 } else { 0.012 }, -0.052, 0.012);
            let wide = v3(side * 0.012, -0.040, 0.0);
            camera.flat(sheet, &[at, at + v3(side * 0.05, 0.012, 0.0), next + v3(side * 0.028, 0.0, 0.0), next + wide].map(|p| place.point(p * s)));
            at = next;
        }
    }
}

pub fn broom(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32, more: f32) {
    rod(sheet, camera, place, -0.72 * s, 0.62 * s, 0.011 * s, more);
    let at = |x: f32, y: f32, r: f32| Blob { at: place.point(v3(x, y, 0.0) * s), axes: [place.x * (r * s), place.y * (0.012 * s), place.z * (r * s)] };
    hull(sheet, camera, &[at(0.0, -0.68, 0.022), at(0.0, -0.76, 0.048)], more);
    hull(sheet, camera, &[at(0.0, -0.76, 0.048), at(0.0, -0.95, 0.088)], more);
    // Straw: points of different length.
    for i in 0..9 {
        let a = i as f32 * 2.4;
        let (x, z) = (sin(a) * 0.078, cos(a) * 0.078);
        let long = 1.10 + 0.05 * sin(i as f32 * 5.3);
        hull(sheet, camera, &[Blob::ball(place.point(v3(x * 0.8, -0.93, z * 0.8) * s), 0.028 * s), Blob::ball(place.point(v3(x * 1.1, -long, z * 1.1) * s), 0.003 * s)], more);
    }
}

pub fn knife(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32, more: f32) {
    rod(sheet, camera, place, -0.05 * s, 0.045 * s, 0.009 * s, more);
    let p = |x: f32, y: f32, r: f32| Blob::ball(place.point(v3(x, y, 0.0) * s), r * s);
    hull(sheet, camera, &[p(-0.022, 0.05, 0.005), p(0.022, 0.05, 0.005)], more);
    hull(sheet, camera, &[p(-0.012, 0.055, 0.003), p(0.012, 0.055, 0.003), p(0.013, 0.17, 0.003), p(-0.006, 0.225, 0.002)], more);
}

pub fn scythe(sheet: &mut Sheet, camera: &Camera, place: &Place, s: f32, more: f32) {
    rod(sheet, camera, place, -0.70 * s, 0.78 * s, 0.012 * s, more);
    // The blade: between two arcs that meet at its point.
    const N: usize = 14;
    let outer = [v3(0.03, 0.80, 0.0), v3(-0.22, 0.88, 0.0), v3(-0.50, 0.80, 0.0), v3(-0.78, 0.50, 0.0)];
    let inner = [v3(0.02, 0.69, 0.0), v3(-0.22, 0.745, 0.0), v3(-0.48, 0.70, 0.0), v3(-0.78, 0.50, 0.0)];
    let on = |p: &[V3; 4], t: f32| {
        let i = ((t * 3.0) as usize).min(2);
        let at = |k: isize| p[(i as isize + k).clamp(0, 3) as usize];
        place.point(between([at(-1), at(0), at(1), at(2)], t * 3.0 - i as f32) * s)
    };
    let points: Vec<V3> = [&outer, &inner].into_iter().flat_map(|p| (0..=N).map(move |i| on(p, i as f32 / N as f32))).collect();
    cloth(sheet, camera, &points, N + 1, false);
    let edge: Vec<(V3, f32)> = points[..=N].iter().map(|p| (*p, 0.0035 * s)).collect();
    limb(sheet, camera, &edge, more);
    if more > 0.0 {
        let edge: Vec<(V3, f32)> = points[N + 1..].iter().map(|p| (*p, 0.002 * s)).collect();
        limb(sheet, camera, &edge, more);
    }
    limb(sheet, camera, &[(place.point(v3(0.045, 0.74, 0.0) * s), 0.022 * s), (place.point(v3(-0.02, 0.75, 0.0) * s), 0.03 * s)], more);
}

pub const RIBS: usize = 8;

/// `open`: from closed to spread. Its handle is in the hand, its point at 0.9 of a metre.
pub fn parasol(sheet: &mut Sheet, camera: &Camera, place: &Place, open: f32, s: f32, more: f32) {
    rod(sheet, camera, place, -0.10 * s, 0.86 * s, 0.009 * s, more);
    canopy(sheet, camera, place, open, s);
}

pub fn canopy(sheet: &mut Sheet, camera: &Camera, place: &Place, open: f32, s: f32) {
    let r = mix(0.05, 0.52, open);
    let deep = mix(0.55, 0.20, open);
    const PER: usize = 3;
    let mut points = Vec::with_capacity(5 * RIBS * PER);
    for row in 0..5 {
        let t = row as f32 / 4.0;
        for i in 0..RIBS * PER {
            let a = i as f32 / (RIBS * PER) as f32 * TAU;
            // Between two ribs the cloth is flatter, and its edge an arc.
            let sag = 1.0 - 0.10 * t * sin((i % PER) as f32 / PER as f32 * TAU / 2.0);
            let out = r * sin(t * TAU * 0.235) / sin(TAU * 0.235) * sag;
            points.push(place.point(v3(sin(a) * out, 0.84 - deep * (1.0 - cos(t * TAU * 0.235)) / (1.0 - cos(TAU * 0.235)), cos(a) * out) * s));
        }
    }
    cloth(sheet, camera, &points, RIBS * PER, true);
}

/// Light lines along the ribs of an open parasol, for whoever looks onto it or into it.
pub fn ribs(sheet: &mut Sheet, camera: &Camera, place: &Place, open: f32, s: f32, wide: f32) {
    let (r, deep) = (mix(0.05, 0.52, open), mix(0.55, 0.20, open));
    for i in 0..RIBS {
        let a = i as f32 / RIBS as f32 * TAU;
        let points: Vec<(V3, f32)> = (1..=8).map(|k| {
            let t = k as f32 / 8.6 * TAU * 0.235;
            let out = r * sin(t) / sin(TAU * 0.235);
            (place.point(v3(sin(a) * out, 0.845 - deep * (1.0 - cos(t)) / (1.0 - cos(TAU * 0.235)), cos(a) * out) * s), wide * s)
        }).collect();
        limb(sheet, camera, &points, 0.0);
    }
}

/// A folding fan: its leaves turn about the place, in the plane of its x and y.
pub fn fan(sheet: &mut Sheet, camera: &Camera, place: &Place, open: f32, s: f32, more: f32) {
    let wide = mix(0.06, 1.25, open);
    const N: usize = 12;
    let at = |a: f32, r: f32| place.point(v3(sin(a) * r, cos(a) * r, 0.0) * s);
    for i in 0..N {
        let (a, b) = (mix(-wide, wide, i as f32 / N as f32), mix(-wide, wide, (i + 1) as f32 / N as f32));
        let leaf = [at(a, 0.09), at(a, 0.265), at((a + b) / 2.0, 0.272), at(b, 0.265), at(b, 0.09)];
        camera.flat(sheet, &leaf);
        if i % 2 == 0 {
            limb(sheet, camera, &[(at(a, 0.0), 0.003 * s), (at(a, 0.265), 0.003 * s)], more);
        }
    }
    limb(sheet, camera, &[(at(wide, 0.0), 0.005 * s), (at(wide, 0.27), 0.004 * s)], more);
}

/// An apple, one across: its place is its middle.
pub fn apple(sheet: &mut Sheet, camera: &Camera, place: &Place, size: f32) {
    // Height and half width from below, and how much the five bumps count there.
    const FORM: [(f32, f32, f32); 12] = [
        (-0.38, 0.03, 0.0), (-0.45, 0.13, 0.030), (-0.44, 0.22, 0.022), (-0.35, 0.335, 0.010), (-0.20, 0.435, 0.0), (0.0, 0.492, 0.0), (0.16, 0.50, 0.0), (0.30, 0.445, 0.006), (0.39, 0.34, 0.016),
        (0.425, 0.23, 0.026), (0.39, 0.12, 0.018), (0.30, 0.03, 0.0),
    ];
    const N: usize = 30;
    // Two rows between each two of them, on a curve.
    let row = |i: usize| {
        let at = |k: isize| FORM[((i / 2) as isize + k).clamp(0, FORM.len() as isize - 1) as usize];
        let p = [at(-1), at(0), at(1), at(2)].map(|(y, r, bump)| v3(r, y, bump));
        between(p, (i % 2) as f32 / 2.0)
    };
    let points: Vec<V3> = (0..2 * FORM.len() - 1).map(row).flat_map(|p| (0..N).map(move |i| {
        let a = i as f32 / N as f32 * TAU;
        let sign = if p.y < 0.0 { -1.0 } else { 1.0 };
        place.point(v3(sin(a) * p.x, p.y + sign * p.z * cos(5.0 * a), cos(a) * p.x) * size)
    })).collect();
    cloth(sheet, camera, &points, N, true);
    let at = |x: f32, y: f32, z: f32| place.point(v3(x, y, z) * size);
    limb(sheet, camera, &[(at(0.0, 0.30, 0.0), 0.018 * size), (at(0.015, 0.46, 0.0), 0.018 * size), (at(0.055, 0.60, 0.0), 0.026 * size)], 0.0);
    // Its leaf.
    let (from, to) = (v3(0.02, 0.47, 0.0), v3(0.40, 0.66, 0.06));
    let leaf: Vec<V3> = [1.0f32, -1.0].into_iter().flat_map(|side| (0..=8).map(move |i| {
        let t = i as f32 / 8.0;
        let p = from.mix(to, t) + v3(0.0, 0.05 * sin(t * TAU / 2.0), 0.0);
        p + v3(-0.35, 0.8, 0.35) * (side * 0.085 * sin(t * TAU / 2.0))
    })).map(|p| place.point(p * size)).collect();
    cloth(sheet, camera, &leaf, 9, false);
}

/// A hand from near: its place is the wrist, y to the fingers, z where the palm looks. `curl`: for each finger, 0 straight, 1 a fist.
/// `side`: 1 a left hand, -1 a right one.
pub fn hand(sheet: &mut Sheet, camera: &Camera, place: &Place, curl: [f32; 4], spread: f32, side: f32, s: f32, more: f32) {
    let ball = |p: &Place, at: V3, r: f32| Blob::ball(p.point(at * s), r * s);
    let wrist = [ball(place, v3(-0.012, 0.0, 0.0), 0.020), ball(place, v3(0.012, 0.0, 0.0), 0.020)];
    let knuckles = [ball(place, v3(0.036, 0.088, 0.0), 0.0125), ball(place, v3(-0.036, 0.078, 0.004), 0.0115)];
    hull(sheet, camera, &[wrist[0], wrist[1], knuckles[0], knuckles[1], ball(place, v3(0.0, 0.094, 0.0), 0.012)], more);
    // The ball of the thumb, and the other side of the palm.
    hull(sheet, camera, &[ball(place, v3(side * 0.018, 0.028, 0.012), 0.018), ball(place, v3(side * -0.02, 0.045, 0.008), 0.016)], more);
    limb(sheet, camera, &[(place.at, 0.0225 * s), (place.point(v3(0.0, -0.10, 0.0) * s), 0.024 * s), (place.point(v3(0.0, -0.26, 0.0) * s), 0.034 * s)], more);
    let mut finger = |root: V3, turn: f32, out: f32, lengths: [f32; 3], r: f32, curl: f32, first: f32| {
        let mut p = place.moved(root * s).yaw(turn).roll(out);
        let mut balls = [(p.at, r * s); 4];
        for (i, long) in lengths.into_iter().enumerate() {
            p = p.pitch(curl * [first, 1.75, 1.1][i]).moved(v3(0.0, long, 0.0) * s);
            balls[i + 1] = (p.at, r * s * [0.92, 0.84, 0.70][i]);
        }
        limb(sheet, camera, &balls, more);
    };
    for (i, (x, y, long)) in [(0.034, 0.090, 0.076), (0.0115, 0.096, 0.085), (-0.0115, 0.093, 0.079), (-0.033, 0.082, 0.062)].into_iter().enumerate() {
        let out = (i as f32 - 1.3) * 0.13 * spread;
        finger(v3(side * x, y, 0.0), 0.0, side * out, [long * 0.46, long * 0.30, long * 0.26], 0.0105 - 0.0006 * i as f32, curl[i], 1.45);
    }
}

/// Its thumb, for when something lies between it and the hand.
pub fn thumb(sheet: &mut Sheet, camera: &Camera, place: &Place, curl: f32, spread: f32, side: f32, s: f32, more: f32) {
    let mut p = place.moved(v3(side * 0.024, 0.022, 0.008) * s).yaw(side * 0.45).roll(-side * (0.18 + 0.30 * spread));
    let mut balls = [(p.at, 0.0150 * s); 4];
    for (i, (long, r)) in [(0.038, 0.0118), (0.030, 0.0104), (0.024, 0.0080)].into_iter().enumerate() {
        p = p.pitch(curl * [0.9, 0.8, 1.0][i]).moved(v3(0.0, long, 0.0) * s);
        balls[i + 1] = (p.at, r * s);
    }
    limb(sheet, camera, &balls, more);
}

/// A butterfly: `flap` from -1, wings down, to 1, wings up.
pub fn butterfly(sheet: &mut Sheet, camera: &Camera, place: &Place, flap: f32, s: f32) {
    for side in [1.0f32, -1.0] {
        let a = flap * 1.15;
        let out = place.x * (side * cos(a)) + place.y * sin(a);
        let at = |x: f32, z: f32| place.at + (out * x + place.z * z) * s;
        for wing in [&[(0.0, 0.1), (0.35, 0.75), (0.85, 1.0), (1.0, 0.72), (0.82, 0.25), (0.45, 0.0), (0.0, -0.05)][..], &[(0.0, 0.0), (0.45, -0.02), (0.72, -0.30), (0.62, -0.72), (0.42, -0.62), (0.30, -0.95), (0.10, -0.45)]] {
            let points: Vec<V3> = wing.iter().map(|(x, z)| at(*x, *z)).collect();
            camera.flat(sheet, &points);
        }
    }
    limb(sheet, camera, &[(place.at + place.z * (0.35 * s), 0.05 * s), (place.at - place.z * (0.45 * s), 0.03 * s)], 0.0);
}

/// A bat in the plane of the picture.
pub fn bat(sheet: &mut Sheet, camera: &Camera, place: &Place, flap: f32, s: f32) {
    for side in [1.0f32, -1.0] {
        let lift = |x: f32| flap * x * (0.75 - 0.35 * x);
        let at = |x: f32, y: f32| place.point(v3(side * x, y + lift(x), 0.0) * s);
        let wing = [(0.0, 0.10), (0.30, 0.22), (0.48, 0.42), (0.95, 0.16), (1.12, -0.12), (0.86, -0.06), (0.72, -0.24), (0.50, -0.08), (0.34, -0.26), (0.14, -0.10), (0.0, -0.22)];
        // From its shoulder: every piece is seen from there.
        for i in 0..wing.len() - 1 {
            camera.flat(sheet, &[at(0.10, 0.02), at(wing[i].0, wing[i].1), at(wing[i + 1].0, wing[i + 1].1)]);
        }
        camera.flat(sheet, &[at(0.02, 0.10), at(0.10, 0.30), at(0.12, 0.06)]);
    }
    hull(sheet, camera, &[Blob::ball(place.point(v3(0.0, 0.10, 0.0) * s), 0.11 * s), Blob::ball(place.point(v3(0.0, -0.16, 0.0) * s), 0.06 * s)], 0.0);
}

/// A sunflower: its foot, its head and where that looks.
pub fn sunflower(sheet: &mut Sheet, camera: &Camera, foot: V3, head: &Place, s: f32) {
    let bend = foot.mix(head.at, 0.6) + v3(0.0, 0.12 * s, 0.0);
    limb(sheet, camera, &[(foot, 0.014 * s), (bend, 0.012 * s), (head.at - head.z * (0.03 * s), 0.010 * s)], 0.0);
    for (t, side) in [(0.30, 1.0f32), (0.45, -1.0)] {
        let from = foot.mix(bend, t);
        let tip = from + (head.x * (side * 0.26) + v3(0.0, 0.05, 0.0)) * s;
        camera.flat(sheet, &[from, from.mix(tip, 0.45) + v3(0.0, 0.07 * s, 0.0), tip, from.mix(tip, 0.55) - v3(0.0, 0.05 * s, 0.0)]);
    }
    hull(sheet, camera, &[Blob::egg(head, V3::ZERO, v3(0.105, 0.105, 0.03) * s)], 0.0);
    rays(sheet, camera, head, s);
}

/// The petals of a sunflower.
pub fn rays(sheet: &mut Sheet, camera: &Camera, head: &Place, s: f32) {
    const PETALS: usize = 17;
    for i in 0..PETALS {
        let a = i as f32 / PETALS as f32 * TAU;
        let at = |a: f32, r: f32| head.point(v3(sin(a) * r, cos(a) * r, 0.02 - r * 0.15) * s);
        camera.flat(sheet, &[at(a - 0.13, 0.095), at(a - 0.15, 0.15), at(a, 0.215), at(a + 0.15, 0.15), at(a + 0.13, 0.095)]);
    }
}
