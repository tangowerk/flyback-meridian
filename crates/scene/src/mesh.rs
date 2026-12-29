//! Meshes of facets. All of a triangle that has one value for its whole area (its colour, where it faces) is with its last corner, and
//! the chip takes it from there; the other corners only give places. So corners can be shared, and there is about one for each triangle.

use crate::math::V3;
use alloc::{collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub place: V3,
    /// Direction, 127 is 1, and how much it shines by itself.
    pub facing: [i8; 4],
    /// Red, green, blue, nothing.
    pub paint: [u8; 4],
}

/// Bytes of a corner for the chip.
pub const VERTEX: usize = 20;

impl Vertex {
    pub fn bytes(&self) -> [u8; VERTEX] {
        let mut out = [0; VERTEX];
        for (to, v) in out.as_chunks_mut::<4>().0.iter_mut().zip([self.place.x, self.place.y, self.place.z]) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        out[12..16].copy_from_slice(&self.facing.map(|f| f as u8));
        out[16..].copy_from_slice(&self.paint);
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Three for each triangle, counterclockwise as seen from outside.
    pub corners: Vec<[u16; 3]>,
    /// A ball around all of it.
    pub middle: V3,
    pub radius: f32,
}

#[derive(Default)]
pub struct Builder {
    mesh: Mesh,
    /// By place: the corners there, and whether each has a triangle already.
    there: BTreeMap<[u32; 3], Vec<(u16, bool)>>,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn triangles(&self) -> usize {
        self.mesh.corners.len()
    }

    /// No more than this many corners fit into a mesh. A triangle needs at most three.
    pub fn is_full(&self) -> bool {
        self.mesh.vertices.len() + 3 > 1 << 16
    }

    /// Counterclockwise from outside; `shine` from 0, lit by the sun, to 1, a light. One without an area is left out.
    pub fn triangle(&mut self, corners: [V3; 3], colour: u32, shine: f32) {
        let [a, b, c] = corners;
        let facing = (b - a).cross(c - a);
        if facing.length() <= 1e-12 || self.is_full() {
            return;
        }
        let facing = facing.unit() * 127.0;
        let of = |at: V3| Vertex {
            place: at,
            facing: [facing.x, facing.y, facing.z, shine.clamp(0.0, 1.0) * 127.0].map(|f| libm::roundf(f) as i8),
            paint: [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8, 0],
        };
        // -0 is the same place as 0.
        let keys = corners.map(|p| [p.x, p.y, p.z].map(|v| (v + 0.0).to_bits()));
        let free = |k: &[u32; 3]| self.there.get(k).and_then(|l| l.iter().position(|&(_, taken)| !taken));
        // The corner whose values it can have goes last.
        let (own, spare) = (0..3).find_map(|i| Some((i, Some(free(&keys[i])?)))).unwrap_or_else(|| ((0..3).find(|&i| !self.there.contains_key(&keys[i])).unwrap_or(0), None));
        let mut index = [0; 3];
        for (n, slot) in index.iter_mut().enumerate() {
            let i = (own + 1 + n) % 3;
            let list = self.there.entry(keys[i]).or_default();
            *slot = match (i == own, spare, list.last()) {
                (true, Some(at), _) => {
                    list[at].1 = true;
                    self.mesh.vertices[list[at].0 as usize] = of(corners[i]);
                    list[at].0
                }
                (false, _, Some(&(there, _))) => there,
                (own, ..) => {
                    let new = self.mesh.vertices.len() as u16;
                    self.mesh.vertices.push(of(corners[i]));
                    list.push((new, own));
                    new
                }
            };
        }
        self.mesh.corners.push(index);
    }

    /// Corners one after the other around it, counterclockwise from outside.
    pub fn quad(&mut self, [a, b, c, d]: [V3; 4], colour: u32, shine: f32) {
        self.triangle([a, b, c], colour, shine);
        self.triangle([a, c, d], colour, shine);
    }

    pub fn finish(self) -> Mesh {
        let mut mesh = self.mesh;
        let (mut low, mut high) = (V3 { x: f32::MAX, y: f32::MAX, z: f32::MAX }, V3 { x: f32::MIN, y: f32::MIN, z: f32::MIN });
        for Vertex { place: p, .. } in &mesh.vertices {
            low = V3 { x: low.x.min(p.x), y: low.y.min(p.y), z: low.z.min(p.z) };
            high = V3 { x: high.x.max(p.x), y: high.y.max(p.y), z: high.z.max(p.z) };
        }
        if !mesh.vertices.is_empty() {
            mesh.middle = low.mix(high, 0.5);
            mesh.radius = mesh.vertices.iter().map(|v| (v.place - mesh.middle).length()).fold(0.0, f32::max);
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;

    #[test]
    fn every_triangle_has_its_own_last_corner() {
        let mut b = Builder::new();
        let at = |x: usize, y: usize| v3(x as f32, 0.0, -(y as f32));
        for y in 0..20 {
            for x in 0..20 {
                b.quad([at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)], (y * 20 + x) as u32, 0.0);
            }
        }
        let mesh = b.finish();
        assert_eq!(mesh.corners.len(), 800);
        let mut last: Vec<_> = mesh.corners.iter().map(|c| c[2]).collect();
        last.sort();
        last.dedup();
        assert_eq!(last.len(), 800);
        assert!(mesh.vertices.len() < 900, "{}", mesh.vertices.len());
        for (i, c) in mesh.corners.iter().enumerate() {
            let [a, b, d] = c.map(|c| mesh.vertices[c as usize].place);
            assert!((b - a).cross(d - a).y > 0.0);
            let v = mesh.vertices[c[2] as usize];
            assert_eq!((v.facing, v.paint), ([0, 127, 0, 0], [0, ((i / 2) >> 8) as u8, (i / 2) as u8, 0]));
        }
        assert!((mesh.middle - v3(10.0, 0.0, -10.0)).length() < 1e-4 && (mesh.radius - 14.142).abs() < 0.01);
    }

    #[test]
    fn nothing_without_an_area() {
        let mut b = Builder::new();
        b.triangle([V3::ZERO, V3::UP, V3::UP * 2.0], 0, 0.0);
        assert!(b.triangles() == 0 && b.finish().vertices.is_empty());
    }
}
