//! The dust that a landing ship blows away over the ground. Nothing is kept from picture to picture: where a puff is follows from the time alone, so every moment can be drawn by
//! itself.

use crate::math::{Place, V3, v3};
use alloc::vec::Vec;

/// Bytes of a puff: place and radius (f32), colour and how much it covers, whether it glows, its piece of the noise, nothing (u8).
pub(super) const PUFF: usize = 24;
pub(super) const PUFFS: usize = 96;
/// Seconds: when the first one starts before the ship stands, until when others follow, and how long each lives.
const FROM: f32 = -2.4;
const UNTIL: f32 = 0.7;
const LIVES: f32 = 3.2;

/// A number from 0 to 1 that looks like any other one.
pub(super) fn chance(i: usize, which: u32) -> f32 {
    let mut n = (i as u32).wrapping_mul(0x9E37_79B9) ^ which.wrapping_mul(0x85EB_CA6B);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / (1 << 24) as f32
}

/// The puffs `since` seconds after the ship stood on the ground at `place`, the farthest from `eye` first.
pub(super) fn puffs(place: V3, since: f32, eye: V3) -> Vec<[u8; PUFF]> {
    let mut all: Vec<(f32, [u8; PUFF])> = (0..PUFFS).filter_map(|i| {
        let born = FROM + (UNTIL - FROM) * i as f32 / PUFFS as f32;
        let age = (since - born) / LIVES;
        if !(0.0..1.0).contains(&age) {
            return None;
        }
        let around = chance(i, 1) * core::f32::consts::TAU;
        // Fast at first, then it stays behind; low, and rising only when it is slow.
        let gone = 1.0 - (1.0 - age) * (1.0 - age);
        let out = 3.0 + (12.0 + 16.0 * chance(i, 2)) * gone;
        let radius = 0.8 + (2.2 + 1.8 * chance(i, 3)) * gone;
        let at = place + v3(libm::cosf(around) * out, 0.35 * radius + 1.6 * chance(i, 4) * age * age, libm::sinf(around) * out);
        // The nearer to the ground the ship is, the more it blows away.
        let much = ((born - FROM) / 1.6).clamp(0.15, 1.0) * (age * 8.0).min(1.0) * (1.0 - age);
        let mut bytes = [0; PUFF];
        for (to, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([at.x, at.y, at.z, radius]) {
            *to = v.to_le_bytes();
        }
        bytes[16..].copy_from_slice(&[150, 138, 122, (much * 150.0) as u8, 0, (chance(i, 5) * 255.0) as u8, (chance(i, 6) * 255.0) as u8, 0]);
        Some(((at - eye).length(), bytes))
    }).collect();
    all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|(_, bytes)| bytes).collect()
}

/// One puff's bytes.
fn puff(at: V3, radius: f32, colour: [f32; 3], much: f32, glows: bool, i: usize) -> [u8; PUFF] {
    let mut bytes = [0; PUFF];
    for (to, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([at.x, at.y, at.z, radius]) {
        *to = v.to_le_bytes();
    }
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    bytes[16..].copy_from_slice(&[byte(colour[0]), byte(colour[1]), byte(colour[2]), byte(much), if glows { 255 } else { 0 }, byte(chance(i, 5)), byte(chance(i, 6)), 0]);
    bytes
}

const FLAMES: usize = 90;
const CLOUDS: usize = 30;

/// Where one of many is on its way that never ends, from 0 to 1, each with a speed of its own.
fn way(i: usize, seconds: f32, speed: f32) -> f32 {
    let t = seconds * speed * (0.8 + 0.4 * chance(i, 8)) + chance(i, 7);
    t - libm::floorf(t)
}

/// Air that glows before and under a ship that comes in fast, and is drawn out behind it.
pub(super) fn fire(all: &mut Vec<[u8; PUFF]>, ship: &Place, seconds: f32, much: f32) {
    if !seconds.is_finite() {
        return;
    }
    all.extend((0..FLAMES).map(|i| {
        let age = way(i, seconds, 2.6);
        let wide = 1.0 + 7.0 * (age * 1.5).min(1.0);
        let at = v3((chance(i, 1) * 2.0 - 1.0) * wide, -1.0 - 1.4 * chance(i, 2) + 2.0 * age * age, -18.5 + 44.0 * age);
        let colour = [1.0, 0.62 - 0.32 * age, 0.40 - 0.32 * age];
        puff(ship.point(at), 0.8 + 1.3 * age, colour, much * 0.34 * (1.0 - age) * (1.0 - age) * (age * 9.0).min(1.0), true, i)
    }));
}

/// Clouds that come from before and pass on all sides, never behind the ship: they come after the picture's edges are smooth, and would give those of the ship steps.
pub(super) fn rush(all: &mut Vec<[u8; PUFF]>, eye: &Place, seconds: f32, much: f32) {
    if !seconds.is_finite() {
        return;
    }
    let mut some: Vec<(f32, [u8; PUFF])> = (0..CLOUDS).map(|i| {
        let age = way(i, seconds, 1.5);
        let (around, off) = (chance(i, 1) * core::f32::consts::TAU, 46.0 + 50.0 * chance(i, 2));
        let far = 115.0 * (1.0 - age) + 8.0;
        let at = v3(libm::cosf(around) * off, libm::sinf(around) * off * 0.8, -far);
        (far, puff(eye.point(at), 20.0 + 16.0 * chance(i, 3), [0.90, 0.94, 1.0], much * 0.75 * (age * 4.0).min(1.0), false, i))
    }).collect();
    some.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    all.extend(some.into_iter().map(|(_, p)| p));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_and_clouds_are_near() {
        let mut all = Vec::new();
        let place = Place::at(v3(500.0, 0.0, 0.0));
        for t in [0.0, 1.37, 100.02, 1e6] {
            fire(&mut all, &place, t, 1.0);
            rush(&mut all, &place, t, 1.0);
        }
        assert_eq!(all.len(), 4 * (FLAMES + CLOUDS));
        assert!(all.iter().all(|b| (f32::from_le_bytes(b[..4].try_into().unwrap()) - 500.0).abs() < 125.0));
        fire(&mut all, &place, f32::NAN, 1.0);
        assert_eq!(all.len(), 4 * (FLAMES + CLOUDS));
    }

    #[test]
    fn dust_comes_and_goes() {
        let count = |since| puffs(v3(100.0, 5.0, 0.0), since, V3::ZERO).len();
        assert!(count(-3.0) == 0 && count(-1.0) > 20 && count(0.3) > 60 && count(4.0) == 0 && count(f32::NAN) == 0);
    }

    #[test]
    fn dust_moves_without_jumps_and_stays_above_the_ground() {
        let at = |b: &[u8; PUFF]| -> [f32; 4] { core::array::from_fn(|i| f32::from_le_bytes(*b.as_chunks().0[i..].first().unwrap())) };
        let all = |since| puffs(V3::ZERO, since, v3(0.0, 2.0, 40.0));
        for step in 0..300 {
            let since = -2.4 + step as f32 * 0.02;
            for b in all(since) {
                let [x, y, z, r] = at(&b);
                assert!(y > 0.0 && r > 0.5 && x * x + z * z < 40.0 * 40.0);
                // The same one a picture later, known by its noise and colour bytes that stay.
                let next = all(since + 0.02).into_iter().find(|n| n[20..] == b[20..] && { let m = at(n); (m[0] - x).abs() + (m[2] - z).abs() < 1.5 });
                assert!(next.is_some() || b[19] < 4, "{since}");
            }
        }
    }
}
