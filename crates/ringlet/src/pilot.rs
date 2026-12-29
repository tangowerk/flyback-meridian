//! Plays by itself, with the same eight directions and the button as people have: for the demonstration, and for tests.

use crate::math::{ONE, PX, cos, length, near, sin, towards};
use crate::world::{ARRIVE, CHARGE, DART, FIELD, FRESH, HOLLOW, MOTE, THORN, Thing, World, within};

/// The direction out of eight that is nearest.
fn eighth(x: i32, y: i32) -> i32 {
    (0..8).map(|i| i * 0x2000).max_by_key(|a| cos(*a) as i64 * x as i64 + sin(*a) as i64 * y as i64).unwrap_or(0)
}

/// How good a ring around this place would be.
fn worth(w: &World, x: i32, y: i32) -> i32 {
    let mut worth = -length(x - w.now.x, y - w.now.y) / PX / 3;
    for t in w.things.iter().filter(|t| t.age >= ARRIVE) {
        worth += match t.kind {
            MOTE if near(t.x, t.y, x, y, 24) => 60,
            DART if near(t.x, t.y, x, y, 20) => 70,
            HOLLOW if near(t.x, t.y, x, y, 44) => -300,
            THORN if near(t.x, t.y, x, y, 40) => -70,
            _ => 0,
        };
    }
    // Stays with what it has begun.
    if near(x, y, w.now.aim_x, w.now.aim_y, 14) { worth + 70 } else { worth }
}

/// The place on the tail that closes a good ring if it goes straight there.
fn way_home(w: &World, aim: &Thing) -> Option<(i32, i32)> {
    let n = w.now;
    let old = w.tail.len().saturating_sub(FRESH);
    let mut best = (70 * PX, None);
    for k in (0..old).step_by(5) {
        let p = w.tail[k];
        let l = length(p.x - n.x, p.y - n.y);
        if l < best.0 && within(&w.tail[k..], aim.x, aim.y) && !w.things.iter().any(|t| t.kind == HOLLOW && within(&w.tail[k..], t.x, t.y)) {
            best = (l, Some((p.x - n.x, p.y - n.y)));
        }
    }
    best.1
}

/// Where to go, and whether to press the button.
pub fn think(w: &mut World) -> (i32, bool) {
    let n = w.now;
    let prey = w.things.iter().filter(|t| t.age >= ARRIVE && matches!(t.kind, MOTE | DART));
    let Some(aim) = prey.max_by_key(|t| worth(w, t.x, t.y)).copied() else { return (n.heading, false) };
    (w.now.aim_x, w.now.aim_y) = (aim.x, aim.y);
    let [left, top, right, bottom] = FIELD;
    // Where it will be, and so that the ring has room.
    let x = (aim.x + aim.vx * 20).clamp((left + 30) * PX, (right - 30) * PX);
    let y = (aim.y + aim.vy * 20).clamp((top + 30) * PX, (bottom - 30) * PX);
    let (dx, dy) = (n.x - x, n.y - y);
    let far = length(dx, dy);
    // Around it the way it is going already.
    let side = if dx as i64 * sin(n.heading) as i64 - dy as i64 * cos(n.heading) as i64 >= 0 { 1 } else { -1 };
    let radius = 24 * PX;
    let (mut gx, mut gy) = if far > radius * 2 {
        let (px, py) = towards(-dy * side, dx * side, radius);
        towards(px - dx, py - dy, ONE)
    } else {
        let (ax, ay) = towards(-dy * side, dx * side, ONE);
        let (rx, ry) = towards(dx, dy, ((radius - far) * 5).clamp(-2 * ONE, 2 * ONE));
        (ax + rx, ay + ry)
    };
    if let Some((hx, hy)) = way_home(w, &aim) {
        (gx, gy) = towards(hx, hy, 3 * ONE / 2);
    }
    let mut afraid = false;
    for t in w.things.iter().filter(|t| t.kind == THORN) {
        let (dx, dy) = (n.x + cos(n.heading) * 12 * PX / ONE - t.x - t.vx * 10, n.y + sin(n.heading) * 12 * PX / ONE - t.y - t.vy * 10);
        let far = length(dx, dy) / PX;
        if far < 32 {
            let (ax, ay) = towards(dx, dy, (32 - far) * ONE / 9);
            (gx, gy) = (gx + ax, gy + ay);
            afraid |= far < 16;
        }
    }
    (eighth(gx, gy), afraid && n.charge == CHARGE && n.safe == 0)
}
