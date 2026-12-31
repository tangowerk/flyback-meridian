//! Outlines and lines in the plane, as curves through points.

use alloc::vec::Vec;

use crate::math::{P2, TAU, cos, p2, sin};

/// A smooth closed curve through these points, with so many pieces between two of them. (Catmull and Rom's.)
pub fn closed(points: &[P2], pieces: usize) -> Vec<P2> {
    let n = points.len();
    let at = |i: usize| points[i % n];
    (0..n).flat_map(|i| (0..pieces).map(move |k| between([at(i + n - 1), at(i), at(i + 1), at(i + 2)], k as f32 / pieces as f32))).collect()
}

/// The same from the first to the last point.
pub fn open(points: &[P2], pieces: usize) -> Vec<P2> {
    let n = points.len();
    let at = |i: isize| points[i.clamp(0, n as isize - 1) as usize];
    let mut all: Vec<P2> = (0..n.saturating_sub(1) as isize)
        .flat_map(|i| (0..pieces).map(move |k| between([at(i - 1), at(i), at(i + 1), at(i + 2)], k as f32 / pieces as f32)))
        .collect();
    all.extend(points.last());
    all
}

/// Between the second and the third of four values, on a curve that goes through all.
pub fn between<T: Copy + core::ops::Add<Output = T> + core::ops::Sub<Output = T> + core::ops::Mul<f32, Output = T>>(p: [T; 4], t: f32) -> T {
    let (a, b, c, d) = (p[0], p[1], p[2], p[3]);
    let (first, second, third) = (c - a, a * 2.0 - b * 5.0 + c * 4.0 - d, (b - c) * 3.0 + d - a);
    b + (first + (second + third * t) * t) * (0.5 * t)
}

/// A line with a width at each of its points, as a closed outline; its ends are cut off.
pub fn stroke(line: &[P2], width: impl Fn(usize) -> f32) -> Vec<P2> {
    let n = line.len();
    let side = |i: usize, sign: f32| {
        let way = (line[(i + 1).min(n - 1)] - line[i.saturating_sub(1)]).unit();
        line[i] + p2(-way.y, way.x) * (sign * 0.5 * width(i))
    };
    (0..n).map(|i| side(i, 1.0)).chain((0..n).rev().map(|i| side(i, -1.0))).collect()
}

pub fn ellipse(at: P2, r: P2, corners: usize) -> impl Iterator<Item = P2> {
    (0..corners).map(move |i| at + p2(r.x * cos(i as f32 / corners as f32 * TAU), r.y * sin(i as f32 / corners as f32 * TAU)))
}

pub fn disc(at: P2, r: f32) -> impl Iterator<Item = P2> {
    ellipse(at, p2(r, r), 72)
}

pub fn block(from: P2, to: P2) -> [P2; 4] {
    [from, p2(to.x, from.y), to, p2(from.x, to.y)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_go_through_their_points() {
        let points = [p2(0.0, 0.0), p2(1.0, 0.0), p2(1.0, 1.0), p2(0.0, 1.0)];
        let c = closed(&points, 8);
        assert_eq!(c.len(), 32);
        assert!((0..4).all(|i| (c[i * 8] - points[i]).length() < 1e-6));
        // Rounder than the square, and as large on each side.
        assert!(c.iter().all(|p| p.x > -0.2 && p.x < 1.2) && c[4].y < -0.05 && (c[4].y + c[20].y - 1.0).abs() < 1e-5);
        let o = open(&points, 8);
        assert_eq!((o.len(), o[0], o[24]), (25, points[0], points[3]));
        let s = stroke(&o, |_| 0.1);
        assert!(s.len() == 50 && ((s[0] - s[49]).length() - 0.1).abs() < 1e-5);
    }
}
