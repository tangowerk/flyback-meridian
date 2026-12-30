//! Points, places and the camera. x is to the right, y up, z towards us, as seen by a camera that hasn't been turned.

use core::ops::{Add, Mul, Neg, Sub};
use libm::{cosf, floorf, sinf, sqrtf, tanf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, by: f32) -> V3 {
        v3(self.x * by, self.y * by, self.z * by)
    }
}

impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        self * -1.0
    }
}

impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub const UP: V3 = v3(0.0, 1.0, 0.0);

    pub fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }

    pub fn length(self) -> f32 {
        sqrtf(self.dot(self))
    }

    /// Of length 1; nothing stays nothing.
    pub fn unit(self) -> V3 {
        let length = self.length();
        if length > 0.0 { self * (1.0 / length) } else { self }
    }

    pub fn mix(self, o: V3, share: f32) -> V3 {
        self + (o - self) * share
    }
}

/// Where something is and how it is turned. It never changes the size: the shaders rely on that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Where its own directions point to.
    pub x: V3,
    pub y: V3,
    pub z: V3,
    pub at: V3,
}

impl Place {
    pub const HOME: Place = Place { x: v3(1.0, 0.0, 0.0), y: V3::UP, z: v3(0.0, 0.0, 1.0), at: V3::ZERO };

    pub const fn at(at: V3) -> Self {
        Place { at, ..Self::HOME }
    }

    /// Its -z points along `forward`, its y as far up as possible, and then it is rolled to the right.
    pub fn along(at: V3, forward: V3, roll: f32) -> Self {
        let z = -forward.unit();
        let x = V3::UP.cross(z).unit();
        let y = z.cross(x);
        let (s, c) = (sinf(roll), cosf(roll));
        Place { x: x * c - y * s, y: y * c + x * s, z, at }
    }

    pub fn turn(&self, v: V3) -> V3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }

    pub fn point(&self, p: V3) -> V3 {
        self.turn(p) + self.at
    }

    /// The other way: directions of the world in its own.
    pub fn back(&self, v: V3) -> V3 {
        v3(self.x.dot(v), self.y.dot(v), self.z.dot(v))
    }
}

impl From<[f32; 3]> for V3 {
    fn from([x, y, z]: [f32; 3]) -> Self {
        v3(x, y, z)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub place: Place,
    /// Half of what it sees upwards and downwards, as a tangent.
    pub tall: f32,
    /// Width of the screen by its height as the eye sees them: 4 / 3, whatever its pixels are.
    pub wide: f32,
    /// Nothing nearer is drawn.
    pub near: f32,
    /// Moves the picture down by this share of its height: for half a line of an interlaced field.
    pub down: f32,
}

impl Camera {
    /// `angle`: from the lower to the upper edge, in radians.
    pub fn new(place: Place, angle: f32, near: f32) -> Self {
        Self { place, tall: tanf(angle * 0.5), wide: 4.0 / 3.0, near, down: 0.0 }
    }

    pub fn looking(from: V3, to: V3, angle: f32, near: f32) -> Self {
        Self::new(Place::along(from, to - from, 0.0), angle, near)
    }

    /// Rows that make clip x and y (downwards, as lines are counted) and the distance along the view from a point of the world.
    pub fn rows(&self) -> [[f32; 4]; 3] {
        let p = &self.place;
        let row = |v: V3| [v.x, v.y, v.z, -v.dot(p.at)];
        let ahead = -p.z;
        [row(p.x * (1.0 / (self.tall * self.wide))), row(ahead * (2.0 * self.down) - p.y * (1.0 / self.tall)), row(ahead)]
    }

    /// Clip x, y, z, w of a point.
    pub fn clip(&self, p: V3) -> [f32; 4] {
        let [x, y, w] = self.rows().map(|r| apply(r, p));
        [x, y, self.near, w]
    }

    /// Whether something in this ball could be seen.
    pub fn sees(&self, middle: V3, radius: f32) -> bool {
        let p = self.place.back(middle - self.place.at);
        let far = -p.z;
        let side = |off: f32, tangent: f32| libm::fabsf(off) - far * tangent <= radius * sqrtf(1.0 + tangent * tangent);
        far + radius > self.near && side(p.x, self.tall * self.wide) && side(p.y, self.tall * (1.0 + 2.0 * libm::fabsf(self.down)))
    }
}

pub(crate) fn apply(row: [f32; 4], p: V3) -> f32 {
    row[0] * p.x + row[1] * p.y + row[2] * p.z + row[3]
}

/// The row for points of something at a place.
pub(crate) fn through(row: [f32; 4], place: &Place) -> [f32; 4] {
    let v = v3(row[0], row[1], row[2]);
    [v.dot(place.x), v.dot(place.y), v.dot(place.z), v.dot(place.at) + row[3]]
}

/// Smooth hills between -1 and 1, one for about each unit.
pub fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (floorf(x), floorf(y));
    let (ix, iy) = (fx as i32, fy as i32);
    let at = |dx: i32, dy: i32| {
        let mut h = (ix.wrapping_add(dx) as u32).wrapping_mul(0x9E37_79B1) ^ (iy.wrapping_add(dy) as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
        (h ^ h >> 15) as f32 / 2_147_483_648.0 - 1.0
    };
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(x - fx), ease(y - fy));
    let row = |dy| at(0, dy) * (1.0 - tx) + at(1, dy) * tx;
    row(0) * (1.0 - ty) + row(1) * ty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: V3, b: V3) {
        assert!((a - b).length() < 1e-5, "{a:?} {b:?}");
    }

    #[test]
    fn places_turn_and_turn_back() {
        let p = Place::along(v3(3.0, 1.0, -2.0), v3(1.0, 0.5, 0.25), 0.7);
        for (a, b) in [(p.x, p.y), (p.y, p.z), (p.z, p.x)] {
            assert!(a.dot(b).abs() < 1e-6 && (a.length() - 1.0).abs() < 1e-6);
        }
        close(p.x.cross(p.y), p.z);
        close(p.back(p.turn(v3(1.0, 2.0, 3.0))), v3(1.0, 2.0, 3.0));
        // To the right: its right side goes down.
        assert!(Place::along(V3::ZERO, v3(0.0, 0.0, -1.0), 0.5).x.y < 0.0);
    }

    #[test]
    fn camera_sees_what_is_before_it() {
        let c = Camera::looking(v3(0.0, 0.0, 10.0), V3::ZERO, 1.0, 0.5);
        assert_eq!(c.clip(V3::ZERO)[..2], [0.0, 0.0]);
        let [x, y, _, w] = c.clip(v3(1.0, 1.0, 0.0));
        assert!(x > 0.0 && y < 0.0 && (w - 10.0).abs() < 1e-5);
        // The edge of the picture is where the angle ends.
        let top = c.clip(v3(0.0, 10.0 * tanf(0.5), 0.0));
        assert!((top[1] / top[3] + 1.0).abs() < 1e-5);
        assert!(c.sees(V3::ZERO, 1.0) && !c.sees(v3(0.0, 0.0, 12.0), 1.0) && c.sees(v3(0.0, 6.0, 0.0), 1.0) && !c.sees(v3(0.0, 8.0, 0.0), 1.0));
    }

    #[test]
    fn rows_go_through_places() {
        let (place, c) = (Place::along(v3(3.0, 1.0, -2.0), v3(1.0, 0.5, 0.25), 0.7), Camera::looking(v3(0.0, 5.0, 10.0), V3::ZERO, 1.0, 0.5));
        let p = v3(0.3, -2.0, 4.0);
        for row in c.rows() {
            assert!((apply(through(row, &place), p) - apply(row, place.point(p))).abs() < 1e-4);
        }
    }

    #[test]
    fn noise_is_smooth() {
        for i in 0..1000 {
            let (x, y) = (i as f32 * 0.37 - 100.0, i as f32 * 0.11 - 30.0);
            let n = noise(x, y, 1);
            assert!(n.abs() <= 1.0 && (noise(x + 0.001, y, 1) - n).abs() < 0.01);
        }
    }
}
