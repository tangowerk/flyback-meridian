//! Shapes to build with. All are seen from outside, and all sizes are units of the world.

use crate::{Builder, V3, v3};
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;
use libm::{cosf, sinf};

/// A skin over rings of points, from the first to the last; each ring counterclockwise as seen from the side where the first one is.
/// `paint` gets the number of the ring before a facet and that of the point.
pub fn skin(b: &mut Builder, rings: &[Vec<V3>], closed: bool, paint: impl Fn(usize, usize) -> (u32, f32)) {
    let last = if closed { rings.len() } else { rings.len().saturating_sub(1) };
    for r in 0..last {
        let (one, two) = (&rings[r], &rings[(r + 1) % rings.len()]);
        for i in 0..one.len() {
            let j = (i + 1) % one.len();
            let (colour, shine) = paint(r, i);
            b.quad([one[i], two[i], two[j], one[j]], colour, shine);
        }
    }
}

/// Closes a ring, counterclockwise as seen from outside.
pub fn lid(b: &mut Builder, ring: &[V3], colour: u32, shine: f32) {
    let middle = ring.iter().fold(V3::ZERO, |sum, &p| sum + p) * (1.0 / ring.len() as f32);
    for i in 0..ring.len() {
        b.triangle([middle, ring[i], ring[(i + 1) % ring.len()]], colour, shine);
    }
}

/// A box from its lowest corner to its highest.
pub fn block(b: &mut Builder, low: V3, high: V3, colour: u32, shine: f32) {
    let ring = |y: f32| vec![v3(low.x, y, high.z), v3(high.x, y, high.z), v3(high.x, y, low.z), v3(low.x, y, low.z)];
    skin(b, &[ring(high.y), ring(low.y)], false, |_, _| (colour, shine));
    lid(b, &ring(high.y), colour, shine);
}

/// Points of a circle around the y axis, counterclockwise from above.
pub fn circle(middle: V3, radius: f32, points: usize) -> Vec<V3> {
    (0..points).map(|i| i as f32 / points as f32 * TAU).map(|a| middle + v3(cosf(a), 0.0, -sinf(a)) * radius).collect()
}

/// Upright, with a lid.
pub fn column(b: &mut Builder, foot: V3, radius: [f32; 2], height: f32, points: usize, colour: u32) {
    let top = circle(foot + V3::UP * height, radius[1], points);
    skin(b, &[top.clone(), circle(foot, radius[0], points)], false, |_, _| (colour, 0.0));
    lid(b, &top, colour, 0.0);
}

/// A ball of facets that are all about as large: a solid of 20, each divided `times` times into four. `shape` gives the place of a direction,
/// `paint` the colour of a facet by its corners.
pub fn ball(b: &mut Builder, times: u32, shape: impl Fn(V3) -> V3, paint: impl Fn([V3; 3]) -> (u32, f32)) {
    const G: f32 = core::f32::consts::GOLDEN_RATIO;
    let corners = [
        v3(-1.0, G, 0.0), v3(1.0, G, 0.0), v3(-1.0, -G, 0.0), v3(1.0, -G, 0.0), v3(0.0, -1.0, G), v3(0.0, 1.0, G),
        v3(0.0, -1.0, -G), v3(0.0, 1.0, -G), v3(G, 0.0, -1.0), v3(G, 0.0, 1.0), v3(-G, 0.0, -1.0), v3(-G, 0.0, 1.0),
    ];
    const FACETS: [[usize; 3]; 20] = [
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    let mut facets: Vec<[V3; 3]> = FACETS.iter().map(|f| f.map(|i| corners[i].unit())).collect();
    for _ in 0..times {
        facets = facets.iter().flat_map(|&[a, b, c]| {
            let (ab, bc, ca) = ((a + b).unit(), (b + c).unit(), (c + a).unit());
            [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
        }).collect();
    }
    for f in facets {
        let placed = f.map(&shape);
        let (colour, shine) = paint(placed);
        b.triangle(placed, colour, shine);
    }
}

/// Ground over the square from `low` (x and z) with sides of `size`, divided into `cells` by `cells`. `shape` gives the height at x and z, `paint` `None`
/// where nothing is.
pub fn ground(b: &mut Builder, low: [f32; 2], size: f32, cells: usize, shape: impl Fn(f32, f32) -> f32, paint: impl Fn([V3; 3]) -> Option<(u32, f32)>) {
    // Neighbours have to come to the very same numbers: from whole steps, never by adding.
    let step = size / cells as f32;
    let heights: Vec<V3> = (0..=cells).flat_map(|j| (0..=cells).map(move |i| (low[0] + i as f32 * step, low[1] + j as f32 * step))).map(|(x, z)| v3(x, shape(x, z), z)).collect();
    let at = |i: usize, j: usize| heights[j * (cells + 1) + i];
    for j in 0..cells {
        for i in 0..cells {
            let [p, q, r, s] = [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)];
            // The fold goes this way and that way, or all hills would have the same grain.
            let two = if (i + j) % 2 == 0 { [[p, q, r], [p, r, s]] } else { [[q, r, s], [q, s, p]] };
            for t in two {
                if let Some((colour, shine)) = paint(t) {
                    b.triangle(t, colour, shine);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mesh;

    /// Six times the volume: positive if all facets are turned outwards.
    fn volume(mesh: &Mesh) -> f32 {
        mesh.corners.iter().map(|c| c.map(|c| mesh.vertices[c as usize].place)).map(|[a, b, c]| a.dot(b.cross(c))).sum()
    }

    fn built(make: impl Fn(&mut Builder)) -> Mesh {
        let mut b = Builder::new();
        make(&mut b);
        b.finish()
    }

    #[test]
    fn all_are_seen_from_outside() {
        let ball = built(|b| ball(b, 3, |v| v * 2.0, |_| (0, 0.0)));
        assert_eq!(ball.corners.len(), 20 * 64);
        assert!((volume(&ball) / 6.0 - 33.5).abs() < 1.0, "{}", volume(&ball) / 6.0);
        // Without a floor, seen from it.
        assert_eq!((volume(&built(|b| block(b, V3::ZERO, v3(2.0, 3.0, 4.0), 0, 0.0))) / 6.0).round(), 24.0);
        let column = volume(&built(|b| column(b, V3::ZERO, [1.0, 1.0], 2.0, 32, 0))) / 6.0;
        assert!((column - core::f32::consts::TAU).abs() < 0.1, "{column}");
        let ground = built(|b| ground(b, [0.0, 0.0], 8.0, 8, |x, z| (x * z) * 0.01, |_| Some((0, 0.0))));
        assert!(ground.corners.len() == 128 && ground.vertices.iter().all(|v| v.facing[1] >= 0));
        assert!(ground.corners.iter().all(|c| ground.vertices[c[2] as usize].facing[1] > 100));
    }
}
