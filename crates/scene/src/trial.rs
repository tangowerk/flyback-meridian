//! Scenes to look at and to measure with, made by code: a ship over a coast at sunset, a planet from space, and sheets of triangles behind
//! each other, for how much the chip can take.

use crate::shapes::{ball, block, circle, column, ground, lid, skin};
use crate::{Builder, Camera, Draw, Frame, How, Light, Lights, Mesh, Place, V3, noise, v3};
use alloc::{vec, vec::Vec};
use core::f32::consts::{PI, TAU};
use libm::{cosf, sinf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Over hills and the coast towards a port.
    Land,
    /// Low over the sea, along the coast.
    Sea,
    /// Down to the port's landing place.
    Port,
    Space,
    /// Sheets of triangles over the whole picture, the farthest first: every pixel is drawn so many times.
    Sheets(usize),
}

pub struct Trial {
    pub kind: Kind,
    pub meshes: Vec<Mesh>,
    draws: Vec<Draw>,
    lights: Lights,
    camera: Camera,
    light: Light,
    ship: usize,
    time: f32,
}

const WHITE: u32 = 0xD8DCE0;
const GREY: u32 = 0x8A929C;
const DARK: u32 = 0x3A4048;
const ORANGE: u32 = 0xE0701C;
const GLASS: u32 = 0x18304A;
const HOT: u32 = 0x9CD0FF;
/// Of the ground around the coast.
const LAND: f32 = 16_000.0;

/// How it is lit in the evening, near the ground.
pub fn evening() -> Light {
    Light {
        to_sun: v3(-0.62, 0.23, -0.75).unit(),
        sunlight: [1.25, 0.86, 0.55],
        skylight: [0.30, 0.34, 0.50],
        zenith: [0.10, 0.17, 0.40],
        away: [0.50, 0.44, 0.52],
        towards: [1.0, 0.66, 0.36],
        haze: 0.000_16,
        thin: 0.000_9,
        halo: 0.7,
        glitter: 0.8,
    }
}

/// Beyond the air: nothing but the sun.
pub fn space() -> Light {
    Light {
        to_sun: v3(-0.62, 0.42, -0.18).unit(),
        sunlight: [1.35, 1.28, 1.18],
        skylight: [0.035, 0.045, 0.07],
        zenith: [0.004, 0.005, 0.014],
        away: [0.004, 0.005, 0.014],
        towards: [0.018, 0.012, 0.03],
        haze: 0.0,
        thin: 0.0,
        halo: 0.0,
        glitter: 0.0,
    }
}

/// 40 long: a slender hull that flies through a ring, which is its wing; its nose is at -z.
pub fn ship() -> Mesh {
    let mut b = Builder::new();
    const POINTS: usize = 12;
    // Along z: half the width, height above and below the middle, how far the middle is lifted.
    const HULL: [[f32; 5]; 13] = [
        [-21.0, 0.25, 0.2, 0.15, -0.5], [-19.5, 0.9, 0.55, 0.4, -0.42], [-17.0, 1.7, 1.0, 0.65, -0.3], [-14.0, 2.4, 1.5, 0.9, -0.15], [-11.0, 2.9, 2.2, 1.1, 0.0],
        [-8.0, 3.2, 2.6, 1.3, 0.0], [-3.0, 3.3, 2.6, 1.5, 0.0], [2.0, 3.1, 2.5, 1.6, 0.0], [6.0, 2.9, 2.4, 1.7, 0.0], [10.0, 2.7, 2.2, 1.7, 0.0], [14.0, 2.3, 1.9, 1.6, 0.0],
        [17.0, 1.9, 1.6, 1.5, 0.0], [18.5, 1.6, 1.4, 1.3, 0.0],
    ];
    let ring = |[z, wide, above, below, lift]: [f32; 5]| -> Vec<V3> {
        (0..POINTS).map(|i| (i as f32 + 0.5) / POINTS as f32 * TAU).map(|a| {
            // Seen from the nose, counterclockwise: from the ship's left, over the top.
            let (s, c) = (sinf(a), cosf(a));
            v3(-c * wide, s * if s > 0.0 { above } else { below } + lift, z)
        }).collect()
    };
    let hull: Vec<Vec<V3>> = HULL.iter().map(|h| ring(*h)).collect();
    skin(&mut b, &hull, false, |r, i| match (r, i) {
        (2..=4, 1..=4) => (GLASS, 0.0),
        (6, _) | (10, _) => (ORANGE, 0.0),
        (_, 6..=11) => (GREY, 0.0),
        (r, 5 | 0) if r % 3 == 1 => (DARK, 0.0),
        _ => (WHITE, 0.0),
    });
    lid(&mut b, &hull[0], WHITE, 0.0);
    // The engine: a throat in the stern, and light in it.
    let stern = |radius: f32, z: f32| -> Vec<V3> { (0..POINTS).map(|i| (i as f32 + 0.5) / POINTS as f32 * TAU).map(|a| v3(-cosf(a) * radius, sinf(a) * radius, z)).collect() };
    skin(&mut b, &[hull[12].clone(), stern(1.3, 19.6), stern(1.05, 19.6), stern(0.85, 18.4)], false, |_, _| (DARK, 0.0));
    let mut fire = stern(0.85, 18.4);
    fire.reverse();
    lid(&mut b, &fire, HOT, 1.0);

    // The ring: a wing bent to an ellipse, thick in front.
    const ROUND: usize = 28;
    let wing: Vec<Vec<V3>> = (0..ROUND).map(|i| i as f32 / ROUND as f32 * TAU).map(|a| {
        let out = v3(cosf(a), sinf(a), 0.0);
        let middle = v3(cosf(a) * 10.5, sinf(a) * 7.0 + 0.4, 0.0);
        // It is swept: its top is farther back than its sides.
        let z = 9.0 + 2.5 * sinf(a) * sinf(a);
        [(-2.6, 0.0), (-1.2, 0.42), (2.4, 0.05), (-0.9, -0.3)].map(|(along, off)| middle + out * off + v3(0.0, 0.0, z + along)).to_vec()
    }).collect();
    skin(&mut b, &wing, true, |r, i| match i {
        0 | 3 if r % 7 == 0 => (ORANGE, 0.0),
        0 | 1 => (WHITE, 0.0),
        _ => (GREY, 0.0),
    });
    // Four struts between them.
    for a in [0.12, PI - 0.12, PI * 0.5, PI * 1.5] {
        let (out, side) = (v3(cosf(a), sinf(a), 0.0), v3(-sinf(a), cosf(a), 0.0));
        let sheet = |far: f32, z: f32, long: f32| [(-long, 0.0), (0.0, -0.22), (long, 0.0), (0.0, 0.22)].map(|(along, off)| out * far + side * off + v3(0.0, 0.0, z + along)).to_vec();
        let far = 1.0 / libm::sqrtf(powi2(cosf(a) / 10.5) + powi2(sinf(a) / 7.0));
        skin(&mut b, &[sheet(far, 9.0 + 2.5 * powi2(sinf(a)), 1.6), sheet(1.2, 8.0, 3.2)], false, |_, _| (DARK, 0.0));
    }
    // Lights at the sides of the ring: green is right.
    for (side, colour) in [(1.0, 0x30FF60), (-1.0, 0xFF3030)] {
        let at = v3(side * 11.0, 0.4, 9.0);
        block(&mut b, at - v3(0.2, 0.2, 0.5), at + v3(0.2, 0.2, 0.5), colour, 1.0);
    }
    b.finish()
}

fn powi2(x: f32) -> f32 {
    x * x
}

/// Height of the ground; the sea is at 0. The port lies on a plain at 0, 0.
pub fn height(x: f32, z: f32) -> f32 {
    let mut sum = 0.0f32;
    let (mut size, mut much) = (3600.0, 1.0);
    for i in 0..5 {
        let n = noise(x / size, z / size, 7 + i);
        // Ridges: sharp above, and only high ones have small ones on them.
        sum += (1.0 - libm::fabsf(n)) * much * if i == 0 { 1.0 } else { (sum * 0.8).min(1.0) };
        size *= 0.47;
        much *= 0.46;
    }
    let mountains = (sum - 0.95) * 1500.0;
    // The coast: sea to the left and in front.
    let coast = (x + 0.35 * z) / 5200.0 + noise(x / 2100.0, z / 2100.0, 3) * 0.42 + 0.22;
    let land = mountains * (coast * 1.7).clamp(0.0, 1.0) + coast * 160.0;
    let near = 1.0 - ((libm::sqrtf(x * x + z * z) - 380.0) / 900.0).clamp(0.0, 1.0);
    let flat = near * near * (3.0 - 2.0 * near);
    (land * (1.0 - flat) + 24.0 * flat).max(0.0)
}

/// The sea isn't part of it.
fn soil(corners: [V3; 3]) -> Option<(u32, f32)> {
    if corners.iter().all(|c| c.y <= 0.0) {
        return None;
    }
    let middle = (corners[0] + corners[1] + corners[2]) * (1.0 / 3.0);
    let steep = 1.0 - (corners[1] - corners[0]).cross(corners[2] - corners[0]).unit().y;
    let spot = noise(middle.x / 90.0, middle.z / 90.0, 11) * 0.5 + 0.5;
    let shades = |a: [f32; 3], b: [f32; 3]| (0..3).fold(0, |all, i| all << 8 | ((a[i] + (b[i] - a[i]) * spot) * 255.0) as u32);
    let colour = match middle.y {
        y if y < 14.0 => shades([0.72, 0.64, 0.46], [0.78, 0.70, 0.52]),
        y if y > 900.0 + spot * 260.0 && steep < 0.45 => shades([0.90, 0.92, 0.96], [0.97, 0.98, 1.0]),
        y if steep > 0.24 || y > 760.0 => shades([0.40, 0.35, 0.32], [0.50, 0.44, 0.38]),
        _ => shades([0.20, 0.36, 0.13], [0.34, 0.46, 0.18]),
    };
    Some((colour, 0.0))
}

fn port() -> Mesh {
    let mut b = Builder::new();
    let ground = 24.0;
    column(&mut b, v3(0.0, ground - 6.0, 0.0), [64.0, 60.0], 8.0, 32, 0x70747C);
    column(&mut b, v3(0.0, ground + 2.0, 0.0), [36.0, 36.0], 0.4, 32, 0xB0A890);
    for p in circle(v3(0.0, ground + 2.0, 0.0), 54.0, 16) {
        block(&mut b, p - v3(0.8, 0.0, 0.8), p + v3(0.8, 1.6, 0.8), 0xFFD890, 1.0);
    }
    let tower = v3(120.0, ground - 4.0, -60.0);
    column(&mut b, tower, [12.0, 7.0], 70.0, 12, 0xA0A4AC);
    column(&mut b, tower + V3::UP * 70.0, [16.0, 18.0], 7.0, 12, 0xFFE0A0);
    column(&mut b, tower + V3::UP * 77.0, [18.0, 6.0], 6.0, 12, 0x60646C);
    for i in 0..60 {
        let (a, far) = (i as f32 * 2.4, 170.0 + (i * 37 % 23) as f32 * 11.0);
        let foot = v3(cosf(a) * far + 60.0, ground - 6.0, sinf(a) * far - 60.0);
        let (wide, tall) = (8.0 + (i * 7 % 5) as f32 * 3.0, 14.0 + (i * 13 % 11) as f32 * 7.0);
        block(&mut b, foot, foot + v3(wide, tall + 6.0, wide), 0x787880 + (i as u32 % 4) * 0x0A0806, 0.0);
        // A row of windows.
        block(&mut b, foot + v3(-0.2, tall * 0.7, -0.2), foot + v3(wide + 0.2, tall * 0.7 + 2.0, wide + 0.2), 0xFFC870, 0.8);
    }
    b.finish()
}

/// Of radius 1000.
fn planet(times: u32) -> Vec<Mesh> {
    let hills = |v: V3| {
        let n = |f: f32, seed| noise(v.x * f + v.z * f * 0.31, v.y * f + v.z * f * 0.83 + 40.0, seed);
        n(2.1, 1) * 0.6 + n(4.7, 2) * 0.3 + n(11.0, 3) * 0.16
    };
    let mut b = Builder::new();
    ball(&mut b, times, |v| v * (1000.0 + hills(v).max(0.0) * 9.0), |[p, q, r]| {
        let v = (p + q + r).unit();
        let (h, pole) = (hills(v), libm::fabsf(v.y) + noise(v.x * 6.0, v.z * 6.0, 5) * 0.06);
        let colour = match h {
            _ if pole > 0.90 => 0xE8F0F8,
            h if h < 0.0 => if noise(v.x * 14.0, v.y * 14.0 + v.z * 9.0, 9) > 0.0 { 0x143C68 } else { 0x123660 },
            h if h < 0.05 => 0xB09A68,
            h if h > 0.42 => 0x8A7C70,
            _ => if noise(v.x * 9.0, v.y * 9.0 + v.z * 7.0, 6) > 0.0 { 0x4A6C30 } else { 0x7C7440 },
        };
        (colour, 0.0)
    });
    vec![b.finish()]
}

/// A colour that changes slowly, for telling sheets apart.
fn rainbow(i: usize) -> u32 {
    let wave = |shift: f32| ((sinf(i as f32 * 0.7 + shift) * 0.4 + 0.5) * 255.0) as u32;
    wave(0.0) << 16 | wave(2.1) << 8 | wave(4.2)
}

impl Kind {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "land" => Self::Land,
            "sea" => Self::Sea,
            "port" => Self::Port,
            "space" => Self::Space,
            n => Self::Sheets(n.parse().ok()?),
        })
    }

    fn on_ground(self) -> bool {
        matches!(self, Self::Land | Self::Sea | Self::Port)
    }
}

impl Trial {
    /// With about so many triangles in the picture or near it.
    pub fn new(kind: Kind, triangles: usize) -> Self {
        let mut meshes = Vec::new();
        let mut draws = Vec::new();
        let mut camera = Camera::looking(V3::ZERO, v3(0.0, 0.0, -1.0), 0.9, 1.0);
        let light = if kind.on_ground() { evening() } else { space() };
        match kind {
            Kind::Land | Kind::Sea | Kind::Port => {
                let cells = (libm::sqrtf(triangles as f32 / 2.0) as usize).max(16);
                // Pieces of up to 32 by 32: what isn't in the picture is left out piece by piece.
                let pieces = cells.div_ceil(32);
                let size = LAND / pieces as f32;
                for j in 0..pieces {
                    for i in 0..pieces {
                        let mut b = Builder::new();
                        ground(&mut b, [i as f32 * size - LAND * 0.5, j as f32 * size - LAND * 0.5], size, cells / pieces, height, soil);
                        draws.push(Draw::solid(meshes.len(), Place::HOME));
                        meshes.push(b.finish());
                    }
                }
                draws.push(Draw::solid(meshes.len(), Place::HOME));
                meshes.push(port());
            }
            Kind::Space => {
                let times = (1..7).find(|t| 20 * 4usize.pow(*t) >= triangles).unwrap_or(6);
                for mesh in planet(times) {
                    draws.push(Draw::solid(meshes.len(), Place::at(v3(420.0, -1120.0, -1100.0))));
                    meshes.push(mesh);
                }
            }
            Kind::Sheets(count) => {
                let cells = (libm::sqrtf(triangles as f32 / 2.0 / count as f32) as usize).clamp(1, 170);
                let mut b = Builder::new();
                // Upright, as large as the picture at a distance of 10.
                let size = 2.0 * camera.tall * camera.wide * 10.0 * 1.02;
                ground(&mut b, [-size * 0.5, -size * 0.5], size, cells, |_, _| 0.0, |t| Some((rainbow((t[0].x * 5.0) as i32 as usize ^ (t[0].z * 3.0) as i32 as usize), 0.0)));
                meshes.push(b.finish());
                let up = Place { x: v3(1.0, 0.0, 0.0), y: v3(0.0, 0.0, 1.0), z: v3(0.0, -1.0, 0.0), at: V3::ZERO };
                draws.extend((0..count).map(|i| Draw::solid(0, Place { at: v3(0.0, 0.0, -10.0 + (i as f32 - count as f32) * 0.01), ..up })));
                camera.near = 0.5;
            }
        }
        let ship = meshes.len();
        if !matches!(kind, Kind::Sheets(_)) {
            meshes.push(self::ship());
            draws.push(Draw::solid(ship, Place::HOME));
        }
        Self { kind, meshes, draws, lights: Lights::default(), camera, light, ship, time: 0.0 }
    }

    /// The picture at a time, in seconds.
    pub fn frame(&mut self, time: f32) -> Frame<'_> {
        self.lights.clear();
        self.time = time;
        self.draws.retain(|d| d.how == How::Solid);
        let fly = |at: V3, ahead: V3, roll: f32| Place::along(at, ahead, roll);
        match self.kind {
            Kind::Land | Kind::Sea | Kind::Port => {
                // Over the hills towards the port and past it.
                let path = |t: f32| {
                    let p = v3(1500.0 - t * 130.0, 0.0, 2600.0 - t * 150.0);
                    let x = p.x + sinf(t * 0.25) * 260.0;
                    // Over the hills ahead, too.
                    let ground = (0..8).map(|i| height(x + 60.0 - i as f32 * 60.0, p.z + 100.0 - i as f32 * 70.0)).sum::<f32>() / 8.0;
                    v3(x, 170.0 + 40.0 * sinf(t * 0.4) + ground, p.z)
                };
                let (ship, camera) = match self.kind {
                    Kind::Sea => {
                        let at = v3(-3300.0 + time * 40.0, 30.0 + 6.0 * sinf(time), 2900.0 - time * 110.0);
                        let from = at + v3(-70.0, -14.0 + 4.0 * sinf(time * 0.5), 42.0);
                        (fly(at, v3(0.35, 0.02, -1.0), 0.25 + 0.2 * sinf(time * 0.7)), Camera::looking(from, at + v3(60.0, 22.0, -60.0), 0.95, 1.0))
                    }
                    Kind::Port => {
                        let left = (1.0 - time / 12.0).max(0.0);
                        let at = v3(0.0, 35.0 + 130.0 * left * left, 0.0) + v3(160.0, 0.0, 90.0) * (left * left);
                        (fly(at, v3(-1.0, 0.0, -0.55), left * 0.2), Camera::looking(v3(-98.0, 43.0 + 14.0 * left, -24.0), v3(0.0, 38.0, 0.0).mix(at, 0.7), 0.85, 1.0))
                    }
                    _ => {
                        let (at, next) = (path(time), path(time + 0.5));
                        let from = at + v3(34.0 + 14.0 * sinf(time * 0.3), 13.0, 62.0);
                        (fly(at, next - at, sinf(time * 0.4) * 0.5), Camera::looking(from, at + v3(-20.0, 4.0, -60.0), 0.95, 1.0))
                    }
                };
                let at = ship.at;
                self.camera = camera;
                self.lights.sky(&self.camera);
                self.lights.water(&self.camera, 24_000.0, [0.010, 0.045, 0.075]);
                self.put(ship);
                let sun = self.light.to_sun;
                self.lights.star(&self.camera, sun, 0.55, [0.55, 0.36, 0.18]);
                self.lights.star(&self.camera, sun, 0.10, [1.0, 0.95, 0.80]);
                // Clouds: soft discs in some layers.
                for i in 0..90 {
                    let n = |seed| noise(i as f32 * 1.7 + 0.5, 0.5, seed);
                    let at = v3(n(21) * 9000.0, 1150.0 + n(22) * 90.0 + (i % 3) as f32 * 120.0, n(23) * 9000.0 - 2500.0);
                    self.lights.glow(&self.camera, at, 620.0 + n(24) * 260.0, 0.0, [0.30, 0.24, 0.23], 0.42);
                }
                for p in circle(v3(0.0, 27.0, 0.0), 54.0, 16) {
                    self.lights.glow(&self.camera, p, 9.0, 0.12, [0.9, 0.62, 0.25], 0.0);
                }
                // The nearest first.
                let (eye, meshes) = (self.camera.place.at, &self.meshes);
                self.draws.sort_by(|a, b| {
                    let far = |d: &Draw| (d.place.point(meshes[d.mesh].middle) - eye).length() - meshes[d.mesh].radius;
                    far(a).total_cmp(&far(b))
                });
                // Everything once more upside down, for the water.
                let above: Vec<Draw> = self.draws.iter().map(|d| Draw { how: How::Mirrored, ..*d }).collect();
                self.draws.extend(above);
                // Where the light passes the ship and meets the ground, and how that is inclined there.
                let mut on = at;
                for _ in 0..12 {
                    let below = on.y - height(on.x, on.z);
                    on = on - sun * (below * 0.8 / sun.y);
                }
                let slope = |x: f32, z: f32| (height(on.x + x, on.z + z) - height(on.x - x, on.z - z)) / 40.0;
                let up = v3(-slope(20.0, 0.0), 1.0, -slope(0.0, 20.0)).unit();
                let mut how = How::Shadow { on: v3(on.x, height(on.x, on.z), on.z), up, dark: 0.55 };
                if self.kind == Kind::Port {
                    how = How::Shadow { on: v3(0.0, 26.4, 0.0), up: V3::UP, dark: 0.55 };
                    // Dust, the more the lower it is.
                    let much = (1.0 - (at.y - 35.0) / 60.0).clamp(0.0, 1.0);
                    for i in 0..60 {
                        let n = |seed| noise(i as f32 * 1.7 + 0.5, 0.5, seed);
                        let age = libm::fmodf(time * 0.35 + n(33) + 1.0, 1.0);
                        let (a, far) = (n(31) * TAU, 14.0 + age * 55.0);
                        let c = much * (1.0 - age) * 0.22;
                        self.lights.glow(&self.camera, v3(cosf(a) * far, 30.0 + age * 9.0 * (1.0 + n(32)), sinf(a) * far), 9.0 + age * 16.0, 0.0, [0.80 * c, 0.62 * c, 0.46 * c], c);
                    }
                }
                self.draws.push(Draw { mesh: self.ship, place: ship, how });
            }
            Kind::Space => {
                let ship = fly(v3(-3.0 + time * 1.2, -2.0, -46.0 - time * 1.5), v3(0.62, -0.18, -0.55), 0.35 + sinf(time * 0.5) * 0.2);
                self.camera = Camera::looking(V3::ZERO, v3(0.12, -0.06, -1.0), 0.85, 0.5);
                self.lights.sky(&self.camera);
                for i in 0..700u32 {
                    let n = |k: u32| noise((i * 8 + k) as f32, 0.0, 77) * 0.5 + 0.5;
                    let (y, a) = (n(1) * 2.0 - 1.0, n(2) * TAU);
                    let flat = libm::sqrtf(1.0 - y * y);
                    let bright = 0.25 + 0.75 * n(3) * n(3);
                    self.lights.star(&self.camera, v3(cosf(a) * flat, y, sinf(a) * flat), 0.006 + 0.005 * bright, [bright, bright * (0.8 + 0.2 * n(4)), bright * (0.75 + 0.35 * n(5)).min(1.0)]);
                }
                let sun = self.light.to_sun;
                self.lights.star(&self.camera, sun, 0.9, [0.40, 0.33, 0.24]);
                self.lights.star(&self.camera, sun, 0.10, [1.0, 0.97, 0.88]);
                self.put(ship);
                let planet = self.draws[0].place.at;
                self.lights.air(&self.camera, planet, 1002.0, 0.012, sun, [0.36, 0.62, 1.0]);
            }
            Kind::Sheets(_) => {}
        }
        Frame { camera: self.camera, time: self.time, light: self.light, draws: &self.draws, lights: &self.lights }
    }

    /// The ship, with the light of its engine.
    fn put(&mut self, ship: Place) {
        let number = self.ship;
        self.draws.iter_mut().filter(|d| d.mesh == number).for_each(|d| d.place = ship);
        for (z, radius, much) in [(19.6, 4.5, 0.8), (21.0, 3.6, 0.9), (23.0, 3.2, 0.8), (25.5, 2.8, 0.7), (28.5, 2.4, 0.5), (32.0, 2.0, 0.4)] {
            self.lights.glow(&self.camera, ship.point(v3(0.0, 0.0, z)), radius, if z < 20.0 { 0.25 } else { 0.0 }, [0.35 * much, 0.60 * much, 1.0 * much], 0.0);
        }
        for (side, colour) in [(1.0, [0.1, 0.7, 0.25]), (-1.0, [0.8, 0.12, 0.1])] {
            self.lights.glow(&self.camera, ship.point(v3(side * 11.3, 0.4, 9.0)), 1.6, 0.0, colour, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Screen, chip::{Chip, Target}, soft};

    #[test]
    fn sheets_cover_the_picture() {
        let mut trial = Trial::new(Kind::Sheets(3), 600);
        let screen = Screen { width: 80, height: 60, smooth: false };
        let frame = trial.frame(0.0);
        let draws = frame.draws.len();
        let frame = Frame { ..frame };
        assert_eq!(draws, 3);
        let meshes = Trial::new(Kind::Sheets(3), 600).meshes;
        assert!(soft::draw(&meshes, &frame, screen).iter().all(|p| *p != 0));
    }

    #[test]
    fn ship_is_closed_and_has_some_hundred_facets() {
        let ship = ship();
        assert!((400..1200).contains(&ship.corners.len()), "{}", ship.corners.len());
        assert!(ship.radius < 25.0);
    }

    #[test]
    fn fits_into_the_chips_memory() {
        const BASE: u32 = 0x2000_0000;
        let mut memory = vec![0; 16 << 20];
        for kind in [Kind::Land, Kind::Space, Kind::Sheets(8)] {
            let mut trial = Trial::new(kind, 50_000);
            let mut chip = Chip::new(&mut memory, BASE).unwrap();
            for mesh in &trial.meshes {
                chip.load(&mut memory, mesh).unwrap();
            }
            let start = chip.used().next_multiple_of(4096);
            let frame = trial.frame(3.0);
            for smooth in [false, true] {
                let screen = Screen { width: 720, height: 576, smooth };
                let job = chip.build(&mut memory[start..], BASE + start as u32, &frame, screen, Target { address: 0x3000_0000, pitch: 5760 }).unwrap();
                assert!(job.triangles > 2000 && job.written < 1 << 20, "{kind:?} {job:?}");
                let inside = |a: u32| (BASE + start as u32..=BASE + (16 << 20)).contains(&a);
                assert!([job.bin[0], job.bin[1], job.render[0], job.render[1], job.state, job.lists[0], job.lists[0] + job.lists[1], job.more[0] + job.more[1]].into_iter().all(inside));
                assert!(job.lists[1] > 1 << 20 && job.lists[0].is_multiple_of(4096) && job.more[0].is_multiple_of(4096));
            }
            assert!(chip.build(&mut memory[start..start + 4096], BASE, &frame, Screen { width: 720, height: 576, smooth: false }, Target { address: 0, pitch: 0 }).is_none());
        }
    }
}
