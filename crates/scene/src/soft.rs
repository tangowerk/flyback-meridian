//! Draws a frame without the graphics chip: slowly, and as the shaders in shaders/ do it. For looking at scenes on a PC and for tests.

use crate::frame::{How, Kind, SOLID, shade};
use crate::math::{V3, apply};
use crate::{Frame, Light, Mesh, Screen};
use alloc::{vec, vec::Vec};
use libm::{exp2f, powf, sinf, sqrtf};

/// Where the chip takes its four samples of a pixel (Mesa, `v3d_get_sample_position`).
const SAMPLES: [[f32; 2]; 4] = [[0.625, 0.125], [0.125, 0.375], [0.875, 0.625], [0.375, 0.875]];

/// A corner in clip space, and up to eight values that change smoothly between corners.
type Point = ([f32; 4], [f32; 8]);

struct Canvas {
    width: usize,
    height: usize,
    /// Of the pixel, that is looked at.
    sample: [f32; 2],
    colour: Vec<[f32; 3]>,
    depth: Vec<f32>,
    /// A shadow is there already.
    dark: Vec<bool>,
}

/// How a triangle is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Seen from its front only; writes its depth.
    Solid,
    /// The same with the front on the other side.
    Mirrored,
    /// From its front, once at each place, over what is there.
    Shadow,
    /// From both sides, over what is there.
    Light,
}

/// 0x00RRGGBB, line by line.
pub fn draw(meshes: &[Mesh], frame: &Frame, screen: Screen) -> Vec<u32> {
    let samples: &[[f32; 2]] = if screen.smooth { &SAMPLES } else { &[[0.5; 2]] };
    let mut sum = vec![[0.0f32; 3]; screen.width * screen.height];
    for &sample in samples {
        let mut canvas = Canvas { width: screen.width, height: screen.height, sample, colour: vec![[0.0; 3]; sum.len()], depth: vec![0.0; sum.len()], dark: vec![false; sum.len()] };
        canvas.frame(meshes, frame);
        for (sum, c) in sum.iter_mut().zip(&canvas.colour) {
            (0..3).for_each(|i| sum[i] += c[i]);
        }
    }
    sum.iter().map(|c| c.iter().fold(0, |all, v| all << 8 | (v / samples.len() as f32 * 255.0 + 0.5) as u32)).collect()
}

fn mix(a: f32, b: f32, share: f32) -> f32 {
    a + (b - a) * share
}

/// water.frag
fn water(light: &Light, eye: V3, t: f32, v: &[f32; 8]) -> [f32; 4] {
    let to = V3 { x: v[0], y: v[1], z: v[2] };
    let (far, view) = (to.length(), to.unit());
    let (x, y) = (to.x + eye.x, to.z + eye.z);
    let small = 0.045 / (1.0 + far * 0.0012);
    let n = V3 {
        x: (sinf(x * 0.11 + y * 0.05 + t * 1.1) + sinf(x * 0.23 - y * 0.17 + t * 1.7) * 0.7) * small,
        y: 1.0,
        z: (sinf(y * 0.13 - x * 0.06 + t * 1.3) + sinf(y * 0.31 + x * 0.21 + t * 2.1) * 0.6) * small,
    }.unit();
    let mirror = 0.04 + 0.96 * powf(1.0 - (-view.dot(n)).max(0.0), 5.0);
    let spark = powf((view - n * (2.0 * view.dot(n))).dot(light.to_sun).max(0.0), 64.0) * light.glitter;
    let c: [f32; 3] = core::array::from_fn(|i| v[4 + i] * (1.0 - mirror) + light.towards[i] * spark);
    [c[0], c[1], c[2], 1.0 - mirror]
}

impl Canvas {
    fn frame(&mut self, meshes: &[Mesh], frame: &Frame) {
        let (rows, light) = (frame.camera.rows(), &frame.light);
        for draw in frame.draws {
            let mesh = &meshes[draw.mesh];
            if let How::Shadow { on, up, dark } = draw.how {
                let u = light.shade(&frame.camera, &rows, &draw.place, on, up, dark);
                let row = |i: usize, p: V3| apply([u[i], u[i + 1], u[i + 2], u[i + 3]], p);
                for corners in &mesh.corners {
                    let points = corners.map(|c| mesh.vertices[c as usize].place).map(|p| ([row(0, p), row(4, p), u[12], row(8, p)], [0.0; 8]));
                    self.triangle(points, Way::Shadow, |_| [0.0, 0.0, 0.0, dark]);
                }
                continue;
            }
            let mirrored = draw.how == How::Mirrored;
            let numbers: [f32; SOLID] = light.solid(&frame.camera, &rows, &draw.place, mirrored);
            let shaded: Vec<_> = mesh.vertices.iter().map(|v| shade(&numbers, v)).collect();
            for corners in &mesh.corners {
                let of = corners.map(|c| &shaded[c as usize]);
                let flat = of[2].colour;
                let points = of.map(|s| (s.clip, [s.haze[0], s.haze[1], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]));
                self.triangle(points, if mirrored { Way::Mirrored } else { Way::Solid }, |v| {
                    let c: [f32; 3] = core::array::from_fn(|i| mix(flat[i], mix(light.away[i], light.towards[i], v[1]), v[0]));
                    [c[0], c[1], c[2], 1.0]
                });
            }
        }
        let mut corners = frame.lights.corners.as_chunks::<4>().0.iter();
        for batch in &frame.lights.batches {
            for quad in corners.by_ref().take(batch.count) {
                let point = |i: usize| {
                    let c = &quad[i];
                    let paint = c.paint.map(|p| p as f32 / 255.0);
                    (c.clip, [c.at[0], c.at[1], c.at[2], c.at[3], paint[0], paint[1], paint[2], paint[3]])
                };
                for three in [[0, 1, 2], [0, 2, 3]] {
                    let sun = light.to_sun;
                    self.triangle(three.map(point), Way::Light, |v| match batch.kind {
                        Kind::Glow => {
                            let r = v[0] * v[0] + v[1] * v[1];
                            let soft = (1.0 - r).max(0.0);
                            let s = soft * soft * soft * soft + ((v[2] - r) * v[3]).clamp(0.0, 1.0);
                            [v[4] * s, v[5] * s, v[6] * s, v[7] * s]
                        }
                        Kind::Air => {
                            let r = sqrtf(v[0] * v[0] + v[1] * v[1]) - 1.0;
                            let thick = exp2f(if r > 0.0 { -r * v[2] } else { r * v[3] }) * v[7];
                            [v[4] * thick, v[5] * thick, v[6] * thick, thick * 0.6]
                        }
                        Kind::Water => water(light, frame.camera.place.at, frame.time, v),
                        Kind::Sky => {
                            let view = V3 { x: v[0], y: libm::fabsf(v[1]), z: v[2] }.unit();
                            let to = view.dot(sun).max(0.0);
                            let low = 1.0 - view.y;
                            let (to, low) = (to * to, low * low);
                            let glow = powf(to, 32.0);
                            let c: [f32; 3] = core::array::from_fn(|i| {
                                let horizon = mix(light.away[i], light.towards[i], to * to);
                                mix(light.zenith[i], horizon, low * low) + light.towards[i] * glow * light.halo + v[4 + i]
                            });
                            [c[0], c[1], c[2], 1.0]
                        }
                    });
                }
            }
        }
    }

    fn triangle(&mut self, points: [Point; 3], way: Way, colour: impl Fn(&[f32; 8]) -> [f32; 4]) {
        // What is nearer than the near plane is cut off: there may be a fourth corner then.
        let mut cut: Vec<Point> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (&points[i], &points[(i + 1) % 3]);
            let (da, db) = (a.0[3] - a.0[2], b.0[3] - b.0[2]);
            if da >= 0.0 {
                cut.push(*a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                cut.push((core::array::from_fn(|i| mix(a.0[i], b.0[i], t)), core::array::from_fn(|i| mix(a.1[i], b.1[i], t))));
            }
        }
        for i in 2..cut.len() {
            self.fill([&cut[0], &cut[i - 1], &cut[i]], way, &colour);
        }
    }

    fn fill(&mut self, points: [&Point; 3], way: Way, colour: &impl Fn(&[f32; 8]) -> [f32; 4]) {
        let (w, h) = (self.width as f32, self.height as f32);
        // x and y in pixels, depth, 1 / w.
        let on = points.map(|(c, _)| [(c[0] / c[3] + 1.0) * 0.5 * w, (c[1] / c[3] + 1.0) * 0.5 * h, c[2] / c[3], 1.0 / c[3]]);
        let edge = |a: &[f32; 4], b: &[f32; 4], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let area = edge(&on[0], &on[1], on[2][0], on[2][1]);
        // Counterclockwise for us is the other way round with lines that are counted downwards.
        let front = way == Way::Light || (area < 0.0) != (way == Way::Mirrored);
        if area == 0.0 || !area.is_finite() || !front {
            return;
        }
        let solid = matches!(way, Way::Solid | Way::Mirrored);
        let range = |i: usize, most: usize| {
            let (low, high) = on.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[i]), h.max(p[i])));
            (low.max(0.0) as usize)..((high.max(0.0) as usize + 1).min(most))
        };
        for y in range(1, self.height) {
            for x in range(0, self.width) {
                let (px, py) = (x as f32 + self.sample[0], y as f32 + self.sample[1]);
                let part = [edge(&on[1], &on[2], px, py) / area, edge(&on[2], &on[0], px, py) / area, edge(&on[0], &on[1], px, py) / area];
                if part.iter().any(|p| *p < 0.0) {
                    continue;
                }
                let of = |i: usize| part[0] * on[0][i] + part[1] * on[1][i] + part[2] * on[2][i];
                let (depth, at) = (of(2), y * self.width + x);
                if depth < self.depth[at] || (way == Way::Shadow && core::mem::replace(&mut self.dark[at], true)) {
                    continue;
                }
                let near = 1.0 / of(3);
                let values = core::array::from_fn(|i| (0..3).map(|k| part[k] * on[k][3] * points[k].1[i]).sum::<f32>() * near);
                let c = colour(&values);
                let under = self.colour[at];
                if solid {
                    self.depth[at] = depth;
                }
                self.colour[at] = core::array::from_fn(|i| {
                    let over = c[i].clamp(0.0, 1.0);
                    if solid { over } else { (over + under[i] * (1.0 - c[3].clamp(0.0, 1.0))).min(1.0) }
                });
            }
        }
    }
}
