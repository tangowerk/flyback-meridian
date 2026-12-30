//! Evening and night: how the light changes, and the stars.

use super::stage::Mood;
use crate::math::{V3, v3};

/// The moon: direction to it, its light, and that of the sky at night.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moon {
    pub to: V3,
    pub light: [f32; 3],
    pub sky: [f32; 3],
}

/// Of the air's own light at night, by that of the day: some comes from the moon.
const AIR: f32 = 0.012;

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

/// `night`: 0 as it was, 0.5 the sun is under the horizon, 1 there is only the moon. There is one light for all: between the two, when it gives none, it goes from one to the other.
pub(super) fn evening(mood: &mut Mood, moon: &Moon, night: f32) {
    if night <= 0.0 {
        return;
    }
    let (n, day) = (ease(night), 1.0 - ease(night * 2.0));
    let sunk = V3 { y: mood.to_sun.y + (-0.07 - mood.to_sun.y) * (night * 2.0).min(1.0), ..mood.to_sun };
    mood.to_sun = if night < 0.5 { sunk.unit() } else { (sunk + (moon.to - sunk) * ease((night - 0.5) * 4.0)).unit() };
    // The lower it is, the redder.
    let red = [day, day * libm::powf(day, 0.45), day * day];
    let up = ease((night - 0.75) * 4.0);
    mood.sun = core::array::from_fn(|i| mood.sun[i] * red[i] + moon.light[i] * up);
    mood.sky = mix(mood.sky, moon.sky, n);
    mood.air *= (1.0 - ease(night * 1.25)) * (1.0 - AIR) + AIR;
    // It is multiplied by the air's light.
    mood.zenith = mix(mood.zenith, [0.14, 0.28, 0.75], n);
    mood.sea = mood.sea.map(|c| c * (1.0 - 0.97 * n));
    mood.night = n;
}

pub(super) const STARS: usize = 2200;
/// Bytes: direction and brightness (i16), colour and when it twinkles (u8).
pub(super) const STAR: usize = 12;

/// Star number `i`. Most are faint; four of ten lie in a band across the sky.
pub(super) fn star(i: usize) -> [u8; STAR] {
    let chance = |which: u32| super::dust::chance(i, which + 20);
    let around = chance(1) * core::f32::consts::TAU;
    let (s, c) = (libm::sinf(around), libm::cosf(around));
    let d = if i % 5 < 2 {
        // Around a circle that stands aslant, thinner to its edges.
        let off = (chance(2) + chance(3) + chance(4) - 1.5) * 0.35;
        let (a, b) = (v3(0.62, 0.0, 0.784), v3(-0.55, 0.71, 0.435));
        a * c + b * s + a.cross(b).unit() * off
    } else {
        let y = chance(2);
        let r = libm::sqrtf(1.0 - y * y);
        v3(r * c, y, r * s)
    };
    let d = V3 { y: libm::fabsf(d.y), ..d }.unit();
    let bright = 0.16 + 0.84 * libm::powf(chance(5), if i % 5 < 2 { 14.0 } else { 7.0 });
    let warm = chance(6);
    let mut out = [0; STAR];
    for (to, v) in out.as_chunks_mut::<2>().0.iter_mut().zip([d.x, d.y, d.z, bright]) {
        *to = ((v * 32767.0) as i16).to_le_bytes();
    }
    let part = |v: f32| (v.min(1.0) * 255.0) as u8;
    out[8..].copy_from_slice(&[part(0.72 + 0.4 * warm), part(0.84 + 0.1 * warm), part(1.12 - 0.4 * warm), part(chance(7))]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mood() -> Mood {
        Mood {
            to_sun: v3(-0.80, 0.29, 0.50).unit(), sun: [10.0, 5.3, 2.1], night: 0.0, sky: [0.24, 0.33, 0.52], air: 0.5, zenith: [0.07, 0.15, 0.36], cloud: 1.0, sea: [0.01, 0.03, 0.04],
            calm: 5.0, glow: [1.0; 4], windows: 0.0, lamps: 0.0, stars: 0.0, grade: [0.4, 0.3, 1.2, 0.2], tint: [1.0; 3], streaks: 0.1, shadows: [0.0; 3], shown: 1.0, veil: [0.0; 3], six_bits: false,
        }
    }

    #[test]
    fn evening_comes_without_a_jump() {
        let moon = Moon { to: v3(0.75, 0.42, 0.50).unit(), light: [0.10, 0.13, 0.20], sky: [0.004, 0.006, 0.012] };
        let at = |n: f32| {
            let mut m = mood();
            evening(&mut m, &moon, n);
            m
        };
        assert_eq!(at(0.0).sun, mood().sun);
        assert!(at(0.6).sun.iter().all(|v| *v == 0.0) && at(1.0).sun == moon.light && (at(1.0).to_sun - moon.to).length() < 1e-5);
        for i in 0..1000 {
            let (a, b) = (at(i as f32 / 1000.0), at((i + 1) as f32 / 1000.0));
            assert!((a.to_sun - b.to_sun).length() < 0.02 && (a.sun[0] - b.sun[0]).abs() < 0.05 && (a.air - b.air).abs() < 0.003, "{i}");
        }
    }

    #[test]
    fn stars_are_above_the_horizon() {
        let mut bright = 0;
        for i in 0..STARS {
            let s = star(i);
            let v: [f32; 4] = core::array::from_fn(|k| f32::from(i16::from_le_bytes([s[k * 2], s[k * 2 + 1]])) / 32767.0);
            assert!(v[1] >= 0.0 && ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) - 1.0).abs() < 1e-3 && (0.15..=1.0).contains(&v[3]));
            bright += usize::from(v[3] > 0.7);
        }
        assert!((10..200).contains(&bright), "{bright}");
    }
}
