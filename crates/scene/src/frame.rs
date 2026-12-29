//! What there is to see in one picture.

use crate::math::{Camera, Place, V3, apply, through};
use alloc::vec::Vec;

/// The picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
    /// Four samples for each pixel: smooth edges.
    pub smooth: bool,
}

/// A mesh at a place.
#[derive(Clone, Copy, Debug)]
pub struct Draw {
    /// Its number in the list of meshes.
    pub mesh: usize,
    pub place: Place,
    pub how: How,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Solid,
    /// Upside down below height 0: what water mirrors. All of it has to be above.
    Mirrored,
    /// Only its shadow, on the plane through a point with this direction upwards; from 0 to 1, how dark. Behind all solid ones in the list.
    Shadow { on: V3, up: V3, dark: f32 },
}

impl Draw {
    pub fn solid(mesh: usize, place: Place) -> Self {
        Self { mesh, place, how: How::Solid }
    }

    /// Where the middle of the mesh is seen, and how far around it.
    pub(crate) fn ball(&self, middle: V3, radius: f32, to_sun: V3) -> (V3, f32) {
        let at = self.place.point(middle);
        match self.how {
            How::Solid => (at, radius),
            How::Mirrored => (V3 { y: -at.y, ..at }, radius),
            How::Shadow { on, up, .. } => {
                let slant = up.dot(to_sun).max(0.02);
                (at - to_sun * (up.dot(at - on) / slant), radius / slant)
            }
        }
    }
}

/// Colours are red, green, blue; 1 is as bright as the screen gets.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub to_sun: V3,
    pub sunlight: [f32; 3],
    /// From above; from below comes nothing.
    pub skylight: [f32; 3],
    /// Straight up, near the horizon away from the sun, and there towards the sun. What is far away fades into the last two.
    pub zenith: [f32; 3],
    pub away: [f32; 3],
    pub towards: [f32; 3],
    /// How thick the haze is, for each unit of distance, and how fast it gets thinner with the height.
    pub haze: f32,
    pub thin: f32,
    /// Around the sun in the sky, and of it on waves.
    pub halo: f32,
    pub glitter: f32,
}

/// What a quad looks like: the shaders of these names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sky,
    Water,
    Air,
    Glow,
}

/// Of a quad, for the chip as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub clip: [f32; 4],
    pub at: [f32; 4],
    pub paint: [u8; 4],
}

pub const CORNER: usize = 36;

impl Corner {
    pub fn bytes(&self) -> [u8; CORNER] {
        let mut out = [0; CORNER];
        for (to, v) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.clip.iter().chain(&self.at)) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        out[32..].copy_from_slice(&self.paint);
        out
    }
}

/// Quads of one kind that follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    pub kind: Kind,
    pub count: usize,
}

/// Quads over the meshes, drawn in this order; what is behind a mesh stays hidden.
#[derive(Clone, Debug, Default)]
pub struct Lights {
    /// Four for each quad, around it.
    pub corners: Vec<Corner>,
    pub batches: Vec<Batch>,
}

fn paint(colour: [f32; 4]) -> [u8; 4] {
    colour.map(|c| (c * 255.0 + 0.5) as u8)
}

impl Lights {
    pub fn clear(&mut self) {
        self.corners.clear();
        self.batches.clear();
    }

    pub fn quad(&mut self, kind: Kind, corners: [Corner; 4]) {
        self.corners.extend(corners);
        match self.batches.last_mut() {
            Some(b) if b.kind == kind => b.count += 1,
            _ => self.batches.push(Batch { kind, count: 1 }),
        }
    }

    /// Behind everything.
    pub fn sky(&mut self, camera: &Camera) {
        let p = &camera.place;
        self.quad(Kind::Sky, [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
            let view = p.x * (x * camera.tall * camera.wide) - p.y * ((y - 2.0 * camera.down) * camera.tall) - p.z;
            Corner { clip: [x, y, 0.0, 1.0], at: [view.x, view.y, view.z, 0.0], paint: [0; 4] }
        }));
    }

    /// The sea at height 0, `reach` far. Behind the sky and before all other light. What it mirrors are the sky and what is `Mirrored`.
    pub fn water(&mut self, camera: &Camera, reach: f32, deep: [f32; 3]) {
        let eye = camera.place.at;
        // Not one large quad: numbers between corners that are far apart get inexact.
        const PARTS: i32 = 4;
        let step = reach / PARTS as f32;
        for i in -PARTS..PARTS {
            for j in -PARTS..PARTS {
                let corner = |i: i32, j: i32| V3 { x: eye.x + i as f32 * step, y: 0.0, z: eye.z + j as f32 * step };
                if !camera.sees(corner(i, j).mix(corner(i + 1, j + 1), 0.5), step * 0.71) {
                    continue;
                }
                self.quad(Kind::Water, [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| {
                    let (p, [r, g, b]) = (corner(i, j), deep);
                    let view = p - eye;
                    Corner { clip: camera.clip(p), at: [view.x, view.y, view.z, 0.0], paint: paint([r, g, b, 1.0]) }
                }));
            }
        }
    }

    /// A disc that always faces us, across the line from us to its middle. `at` gives the third and fourth value of its corners, `colour` gets their direction from the middle.
    #[expect(clippy::too_many_arguments)]
    fn disc(&mut self, camera: &Camera, kind: Kind, middle: V3, radius: f32, reach: f32, at: [f32; 2], colour: impl Fn(V3) -> [f32; 4]) {
        // Partly behind us it would be turned inside out.
        if !camera.sees(middle, radius * reach) || camera.clip(middle)[3] < camera.near {
            return;
        }
        let away = (middle - camera.place.at).unit();
        let right = away.cross(camera.place.y).unit();
        let up = right.cross(away);
        self.quad(kind, [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
            let to = right * x + up * y;
            Corner { clip: camera.clip(middle + to * (radius * reach)), at: [x * reach, y * reach, at[0], at[1]], paint: paint(colour(to.unit())) }
        }));
    }

    /// Light around a point: soft, and in it a disc whose radius is the share `core` of the whole. `cover`: how much of what is
    /// behind it goes, 0 for light, more for dust.
    pub fn glow(&mut self, camera: &Camera, middle: V3, radius: f32, core: f32, colour: [f32; 3], cover: f32) {
        let [r, g, b] = colour;
        self.disc(camera, Kind::Glow, middle, radius, 1.0, [core * core, if core > 0.0 { 12.0 / (core * core).max(0.02) } else { 0.0 }], |_| [r, g, b, cover]);
    }

    /// The air of a planet, brighter where the sun is; `depth`: after this share of the radius it has half as much.
    pub fn air(&mut self, camera: &Camera, middle: V3, radius: f32, depth: f32, to_sun: V3, colour: [f32; 3]) {
        let [r, g, b] = colour;
        // What we see of it ends before its middle, and so looks larger than a disc there.
        let far = (middle - camera.place.at).length();
        let edge = radius / libm::sqrtf((1.0 - radius * radius / (far * far)).max(0.01));
        let light = |to: V3| (0.5 + 0.75 * to.dot(to_sun)).clamp(0.02, 1.0);
        self.disc(camera, Kind::Air, middle, edge, 1.0 + 6.0 * depth, [1.0 / depth, 0.35 / depth], |to| [r, g, b, light(to)]);
    }

    /// A star, far away and `size` of the picture's height large.
    pub fn star(&mut self, camera: &Camera, towards: V3, size: f32, colour: [f32; 3]) {
        const FAR: f32 = 1000.0;
        let far = FAR * camera.near;
        let before = self.corners.len();
        self.glow(camera, camera.place.at + towards * far, size * camera.tall * far, 0.0, colour, 0.0);
        // Behind everything.
        self.corners[before..].iter_mut().for_each(|c| c.clip[2] = 0.0);
    }
}

pub struct Frame<'a> {
    pub camera: Camera,
    /// In seconds, for waves.
    pub time: f32,
    pub light: Light,
    /// Best the nearest first: what is hidden then costs little.
    pub draws: &'a [Draw],
    pub lights: &'a Lights,
}

/// What the shaders solid.vert and solid.frag are told, in the order of their uniforms.
pub(crate) const SOLID: usize = 37;
/// And shade.vert, sky.frag, water.frag.
pub(crate) const SHADE: usize = 14;
pub(crate) const SKY: usize = 13;
pub(crate) const WATER: usize = 10;

fn all<const N: usize>(parts: &[&[f32]]) -> [f32; N] {
    let mut out = [0.0; N];
    out.iter_mut().zip(parts.iter().copied().flatten()).for_each(|(to, v)| *to = *v);
    out
}

impl Light {
    pub(crate) fn solid(&self, camera: &Camera, rows: &[[f32; 4]; 3], place: &Place, mirrored: bool) -> [f32; SOLID] {
        // The world upside down looks like the right one from an eye below the water.
        let turned = if mirrored { -1.0 } else { 1.0 };
        let from = V3 { y: camera.place.at.y * turned, ..camera.place.at };
        let (eye, sun) = (place.back(from - place.at), place.back(self.to_sun));
        let [x, y, w] = rows.map(|[x, y, z, w]| through([x, y * turned, z, w], place));
        let up = [place.x.y, place.y.y, place.z.y, place.at.y];
        all(&[
            &x, &y, &w, &up, &[eye.x, eye.y, eye.z, self.thin], &[sun.x, sun.y, sun.z, self.haze],
            &self.sunlight, &self.skylight, &[camera.near], &self.away, &self.towards,
        ])
    }

    /// Along the light onto a plane, a little nearer to us than that.
    pub(crate) fn shade(&self, camera: &Camera, rows: &[[f32; 4]; 3], place: &Place, on: V3, up: V3, dark: f32) -> [f32; SHADE] {
        const NEARER: f32 = 1.002;
        let slant = up.dot(self.to_sun).max(0.02);
        let [x, y, w] = rows.map(|row| {
            // p - sun * (up . (p - on)) / slant, and then the row.
            let v = V3 { x: row[0], y: row[1], z: row[2] };
            let share = v.dot(self.to_sun) / slant;
            let flat = v - up * share;
            through([flat.x, flat.y, flat.z, row[3] + share * up.dot(on)], place)
        });
        all(&[&x, &y, &w, &[camera.near * NEARER, dark]])
    }

    pub(crate) fn sky(&self) -> [f32; SKY] {
        all(&[&[self.to_sun.x, self.to_sun.y, self.to_sun.z, self.halo], &self.zenith, &self.away, &self.towards])
    }

    pub(crate) fn water(&self, camera: &Camera, time: f32) -> [f32; WATER] {
        let eye = camera.place.at;
        all(&[&[self.to_sun.x, self.to_sun.y, self.to_sun.z, self.glitter], &self.towards, &[eye.x, eye.z, time]])
    }
}

/// solid.vert: clip x, y, w, the light on a facet that ends here, and the haze.
pub(crate) struct Shaded {
    pub clip: [f32; 4],
    pub colour: [f32; 3],
    pub haze: [f32; 2],
}

pub(crate) fn shade(u: &[f32; SOLID], v: &crate::Vertex) -> Shaded {
    let row = |i: usize| [u[i], u[i + 1], u[i + 2], u[i + 3]];
    let p = v.place;
    let facing = V3 { x: v.facing[0] as f32, y: v.facing[1] as f32, z: v.facing[2] as f32 } * (1.0 / 127.0);
    let (shine, sun) = (v.facing[3] as f32 / 127.0, V3 { x: u[20], y: u[21], z: u[22] });
    let side = apply([u[12], u[13], u[14], 0.0], facing) * 0.5 + 0.5;
    let direct = facing.dot(sun).max(0.0);
    let colour = core::array::from_fn(|i| {
        let light = u[24 + i] * direct + u[27 + i] * side;
        v.paint[i] as f32 / 255.0 * (light * (1.0 - shine) + 1.5 * shine)
    });
    let view = p - V3 { x: u[16], y: u[17], z: u[18] };
    let far = view.length();
    let towards = (view.dot(sun) / far).max(0.0);
    let height = apply(row(12), p).max(0.0);
    let haze = 1.0 - libm::exp2f(-u[23] * far * libm::exp2f(-u[19] * height));
    Shaded { clip: [apply(row(0), p), apply(row(4), p), u[30], apply(row(8), p)], colour, haze: [haze, towards * towards * towards * towards] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v3;

    #[test]
    fn stars_are_behind_everything_and_change_nothing_else() {
        let camera = Camera::looking(V3::ZERO, v3(0.0, 0.0, -1.0), 1.0, 1.0);
        let mut lights = Lights::default();
        lights.glow(&camera, v3(0.0, 0.0, -900.0), 5.0, 0.0, [1.0; 3], 0.0);
        let before = lights.corners.clone();
        lights.star(&camera, v3(0.0, 0.0, 1.0), 0.01, [1.0; 3]);
        assert_eq!(lights.corners, before);
        lights.star(&camera, v3(0.0, 0.0, -1.0), 0.01, [1.0; 3]);
        assert!(lights.corners.len() == 8 && lights.corners[4..].iter().all(|c| c.clip[2] == 0.0));
        assert_eq!(lights.batches, [Batch { kind: Kind::Glow, count: 2 }]);
    }

    #[test]
    fn shadows_lie_on_their_plane() {
        let light = Light {
            to_sun: v3(0.3, 0.8, 0.2).unit(), sunlight: [1.0; 3], skylight: [0.0; 3], zenith: [0.0; 3], away: [0.0; 3], towards: [0.0; 3], haze: 0.0, thin: 0.0, halo: 0.0,
            glitter: 0.0,
        };
        let camera = Camera::looking(v3(5.0, 9.0, 12.0), V3::ZERO, 1.0, 0.5);
        let place = Place::along(v3(1.0, 6.0, -2.0), v3(0.4, 0.1, -1.0), 0.3);
        let (on, up) = (v3(0.0, 0.5, 0.0), v3(0.1, 1.0, -0.2).unit());
        let u = light.shade(&camera, &camera.rows(), &place, on, up, 0.5);
        let p = v3(0.7, -0.2, 1.5);
        let q = place.point(p);
        let flat = q - light.to_sun * (up.dot(q - on) / up.dot(light.to_sun));
        let want = camera.clip(flat);
        for (i, w) in [(0, want[0]), (4, want[1]), (8, want[3])] {
            assert!((apply([u[i], u[i + 1], u[i + 2], u[i + 3]], p) - w).abs() < 1e-4);
        }
    }
}
