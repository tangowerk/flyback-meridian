//! Points, turns, and ways to get from one number to another.

use core::ops::{Add, AddAssign, Mul, Neg, Sub};

pub use core::f32::consts::{PI, TAU};
pub use libm::{atan2f as atan2, cosf as cos, expf as exp, floorf as floor, powf as pow, sinf as sin, sqrtf as sqrt, tanf as tan};

/// In the picture: x to the right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P2 {
    pub x: f32,
    pub y: f32,
}

pub const fn p2(x: f32, y: f32) -> P2 {
    P2 { x, y }
}

/// In the scene: x to the right, y up, z towards us.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

macro_rules! vector {
    ($name:ident, $($f:ident)+) => {
        impl Add for $name {
            type Output = $name;
            fn add(self, o: $name) -> $name {
                $name { $($f: self.$f + o.$f),+ }
            }
        }
        impl AddAssign for $name {
            fn add_assign(&mut self, o: $name) {
                *self = *self + o;
            }
        }
        impl Sub for $name {
            type Output = $name;
            fn sub(self, o: $name) -> $name {
                $name { $($f: self.$f - o.$f),+ }
            }
        }
        impl Mul<f32> for $name {
            type Output = $name;
            fn mul(self, by: f32) -> $name {
                $name { $($f: self.$f * by),+ }
            }
        }
        impl Neg for $name {
            type Output = $name;
            fn neg(self) -> $name {
                self * -1.0
            }
        }
        impl $name {
            pub fn dot(self, o: $name) -> f32 {
                0.0 $(+ self.$f * o.$f)+
            }
            pub fn length(self) -> f32 {
                sqrt(self.dot(self))
            }
            /// Of length 1; nothing stays nothing.
            pub fn unit(self) -> $name {
                let length = self.length();
                if length > 1e-9 { self * (1.0 / length) } else { self }
            }
            pub fn mix(self, o: $name, share: f32) -> $name {
                self + (o - self) * share
            }
        }
    };
}
vector!(P2, x y);
vector!(V3, x y z);

impl P2 {
    /// Counterclockwise with y up.
    pub fn turn(self, angle: f32) -> P2 {
        let (s, c) = (sin(angle), cos(angle));
        p2(self.x * c - self.y * s, self.x * s + self.y * c)
    }

    pub fn cross(self, o: P2) -> f32 {
        self.x * o.y - self.y * o.x
    }
}

impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub const UP: V3 = v3(0.0, 1.0, 0.0);

    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }

    /// A direction at a right angle to this one, whichever.
    pub fn aside(self) -> V3 {
        let other = if self.y * self.y < 0.7 * self.dot(self) { V3::UP } else { v3(1.0, 0.0, 0.0) };
        self.cross(other).unit()
    }
}

/// Where something is and where its own directions point to. Its z is where it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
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

    pub fn turn(&self, v: V3) -> V3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }

    pub fn point(&self, p: V3) -> V3 {
        self.turn(p) + self.at
    }

    /// The other way: a direction of the scene in its own.
    pub fn back(&self, v: V3) -> V3 {
        v3(self.x.dot(v), self.y.dot(v), self.z.dot(v))
    }

    /// Something that is at `inner` as this one sees it.
    pub fn with(&self, inner: &Place) -> Place {
        Place { x: self.turn(inner.x), y: self.turn(inner.y), z: self.turn(inner.z), at: self.point(inner.at) }
    }

    /// Moved in its own directions.
    pub fn moved(self, by: V3) -> Place {
        Place { at: self.point(by), ..self }
    }

    /// Turned about its own y: to its left, which is where its x points to.
    pub fn yaw(self, angle: f32) -> Place {
        let (s, c) = (sin(angle), cos(angle));
        Place { x: self.x * c - self.z * s, z: self.z * c + self.x * s, ..self }
    }

    /// About its own x: it bows.
    pub fn pitch(self, angle: f32) -> Place {
        let (s, c) = (sin(angle), cos(angle));
        Place { y: self.y * c + self.z * s, z: self.z * c - self.y * s, ..self }
    }

    /// About its own z: its top goes against its x.
    pub fn roll(self, angle: f32) -> Place {
        let (s, c) = (sin(angle), cos(angle));
        Place { x: self.x * c + self.y * s, y: self.y * c - self.x * s, ..self }
    }

    /// Its y along `up`, its z as near to `ahead` as that lets it.
    pub fn along(at: V3, up: V3, ahead: V3) -> Place {
        let y = up.unit();
        let z = ahead - y * ahead.dot(y);
        let z = if z.length() > 1e-4 { z.unit() } else { y.aside() };
        Place { x: y.cross(z), y, z, at }
    }
}

pub fn mix(a: f32, b: f32, share: f32) -> f32 {
    a + (b - a) * share
}

/// Where `x` is between two values: 0 before the first, 1 behind the second.
pub fn part(from: f32, to: f32, x: f32) -> f32 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// Begins and ends gently.
pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Begins at full speed and comes to rest.
pub fn arrive(x: f32) -> f32 {
    let left = 1.0 - x.clamp(0.0, 1.0);
    1.0 - left * left * left
}

/// Begins slowly and ends at full speed.
pub fn leave(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x
}

/// Goes a little too far and comes back.
pub fn swing(x: f32) -> f32 {
    let left = x.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.4 * left * left * left + 1.4 * left * left
}

/// 1 right at `at`, then less and less: what a beat does to a picture. `quick`: how much of it is gone in a unit.
pub fn hit(x: f32, quick: f32) -> f32 {
    if x < 0.0 { 0.0 } else { exp(-x * quick) }
}

/// The same numbers each time.
#[derive(Clone, Copy, Debug)]
pub struct Dice(u32);

impl Dice {
    pub const fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) | 1)
    }

    /// From 0 to 1.
    pub fn one(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, from: f32, to: f32) -> f32 {
        mix(from, to, self.one())
    }
}

/// Wind and other things that never repeat to the eye: from -1 to 1, about one wave in a unit.
pub fn drift(x: f32) -> f32 {
    (sin(x * 5.1) + sin(x * 3.17 + 1.3) + 0.6 * sin(x * 8.9 + 4.0)) * 0.385
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V3, b: V3) -> bool {
        (a - b).length() < 1e-5
    }

    #[test]
    fn places_turn_as_said() {
        let p = Place::HOME;
        // Looking at us and turning to its left, it looks to our right.
        assert!(near(p.yaw(PI / 2.0).z, v3(1.0, 0.0, 0.0)));
        assert!(near(p.pitch(PI / 2.0).y, v3(0.0, 0.0, 1.0)));
        assert!(near(p.roll(PI / 2.0).y, v3(-1.0, 0.0, 0.0)));
        for q in [p.yaw(0.7), p.pitch(1.1), p.roll(-0.4).yaw(2.0), Place::along(V3::ZERO, v3(1.0, 2.0, 0.3), v3(0.0, 0.0, 1.0))] {
            assert!(near(q.x.cross(q.y), q.z) && near(q.back(q.turn(v3(1.0, 2.0, 3.0))), v3(1.0, 2.0, 3.0)));
        }
    }

    #[test]
    fn ways_begin_and_end() {
        for f in [smooth, arrive, leave, swing] {
            assert!(f(0.0).abs() < 1e-5 && (f(1.0) - 1.0).abs() < 1e-5 && f(-3.0).abs() < 1e-5);
        }
        assert!(swing(0.7) > 1.0 && (0..1000).all(|i| drift(i as f32 * 0.1).abs() <= 1.01));
        let mut dice = Dice::new(1);
        assert!((0..1000).all(|_| (0.0..1.0).contains(&dice.one())));
    }
}
