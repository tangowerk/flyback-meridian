//! Solids and the camera that sees their shadows. All of a figure is made of egg shapes, of what lies between two or more of them as if a cloth
//! was drawn tight around them, and of triangles for cloth. Of each only the outline is needed, and that is quick to find: how far does it reach
//! in this direction, and in that one?

use crate::math::{P2, Place, TAU, V3, cos, p2, sin, sqrt, v3};
use crate::sheet::Sheet;

/// Where the picture is, in pixels: it is 4 wide and 3 high, its middle is 0, y goes up. So the shape of a pixel doesn't matter to anybody else.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Everything is moved, turned to the left and made larger after that.
    pub at: P2,
    pub roll: f32,
    pub zoom: f32,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, at: P2::default(), roll: 0.0, zoom: 1.0 }
    }

    pub fn seen(self, at: P2, zoom: f32, roll: f32) -> Self {
        Self { at, zoom, roll, ..self }
    }

    pub fn point(&self, p: P2) -> P2 {
        let p = (p - self.at) * self.zoom;
        let p = if self.roll != 0.0 { p.turn(self.roll) } else { p };
        p2((p.x / 4.0 + 0.5) * self.width as f32, (0.5 - p.y / 3.0) * self.height as f32)
    }

    /// Of the picture, in pixels.
    pub fn rows(&self) -> usize {
        self.height
    }

    /// Where a pixel is: `point` the other way.
    pub fn back(&self, pixel: P2) -> P2 {
        let p = p2((pixel.x / self.width as f32 - 0.5) * 4.0, (0.5 - pixel.y / self.height as f32) * 3.0);
        p.turn(-self.roll) * (1.0 / self.zoom) + self.at
    }

    /// The polygon in pixels goes to the shape that is being made.
    pub fn add(&self, sheet: &mut Sheet, points: impl IntoIterator<Item = P2>) {
        sheet.polygon(points.into_iter().map(|p| self.point(p)));
    }
}

/// A camera at `place.at`, which looks against its z.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub place: Place,
    /// Something one away and one high is so high in the picture, which is 3 high.
    pub lens: f32,
    pub frame: Frame,
}

/// What is nearer isn't seen.
const NEAR: f32 = 0.08;

impl Camera {
    /// From there to `target`, turned to the left by `roll`.
    pub fn new(frame: Frame, at: V3, target: V3, lens: f32, roll: f32) -> Self {
        let z = (at - target).unit();
        let x = V3::UP.cross(z).unit();
        Self { place: Place { x, y: z.cross(x), z, at }.roll(roll), lens, frame }
    }

    /// Where it is in the picture, and how large one is there. `None`: behind the camera, or too near.
    pub fn see(&self, p: V3) -> Option<(P2, f32)> {
        let p = self.place.back(p - self.place.at);
        (p.z < -NEAR).then(|| {
            let size = self.lens / -p.z;
            (p2(p.x * size, p.y * size), size)
        })
    }

    pub fn point(&self, p: V3) -> Option<P2> {
        self.see(p).map(|(p, _)| self.frame.point(p))
    }

    /// How far in front of the camera.
    pub fn depth(&self, p: V3) -> f32 {
        (self.place.at - p).dot(self.place.z)
    }

    /// One flat polygon. Nothing if a part of it is behind the camera.
    pub fn flat(&self, sheet: &mut Sheet, points: &[V3]) {
        if points.iter().all(|p| self.see(*p).is_some()) {
            sheet.polygon(points.iter().filter_map(|p| self.point(*p)));
        }
    }
}

/// An egg shape: its middle and its three half axes. An axis may be nothing: then it is a disc.
#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub at: V3,
    pub axes: [V3; 3],
}

impl Blob {
    pub fn ball(at: V3, r: f32) -> Self {
        Self { at, axes: [v3(r, 0.0, 0.0), v3(0.0, r, 0.0), v3(0.0, 0.0, r)] }
    }

    /// In a place, with its half axes along that one's directions.
    pub fn egg(place: &Place, at: V3, r: V3) -> Self {
        Self { at: place.point(at), axes: [place.x * r.x, place.y * r.y, place.z * r.z] }
    }

    /// Larger all around, about by so much.
    pub fn grown(self, by: f32) -> Self {
        Self { axes: self.axes.map(|a| a + a.unit() * by), ..self }
    }
}

/// A blob as the picture has it.
#[derive(Clone, Copy)]
struct Seen {
    at: P2,
    axes: [P2; 3],
}

const MOST: usize = 72;

/// What a cloth drawn tight around all of these looks like. `more`: larger all around, in parts of the picture's height of 3.
pub fn hull(sheet: &mut Sheet, camera: &Camera, blobs: &[Blob], more: f32) {
    let mut seen = [Seen { at: P2::default(), axes: [P2::default(); 3] }; 8];
    let mut largest = 0.0f32;
    assert!(blobs.len() <= seen.len());
    for (seen, blob) in seen.iter_mut().zip(blobs) {
        let Some((at, size)) = camera.see(blob.at) else { return };
        *seen = Seen { at, axes: blob.axes.map(|a| p2(camera.place.x.dot(a), camera.place.y.dot(a)) * size) };
        largest = seen.axes.iter().fold(largest, |l, a| l.max(a.dot(*a)));
    }
    let seen = &seen[..blobs.len()];
    // So many corners that nobody sees them: they are at most a sixth of a pixel off.
    let pixels = (sqrt(largest) + more) * camera.frame.zoom * camera.frame.height as f32 / 3.0;
    let corners = ((sqrt(pixels) * 5.8) as usize).clamp(8, MOST);
    let step = TAU / corners as f32;
    let (s, c) = (sin(step), cos(step));
    let mut way = p2(1.0, 0.0);
    sheet.polygon((0..corners).map(|_| {
        let d = way;
        way = p2(d.x * c - d.y * s, d.x * s + d.y * c);
        let mut best = (f32::MIN, P2::default());
        for one in seen {
            let parts = one.axes.map(|a| a.dot(d));
            let reach = sqrt(parts.iter().map(|p| p * p).sum::<f32>());
            let far = one.at.dot(d) + reach;
            if far > best.0 {
                let by = if reach > 1e-7 { 1.0 / reach } else { 0.0 };
                best = (far, one.at + (one.axes[0] * parts[0] + one.axes[1] * parts[1] + one.axes[2] * parts[2]) * by);
            }
        }
        camera.frame.point(best.1 + d * more)
    }));
}

/// A limb: balls at its points, and what is between each and the next.
pub fn limb(sheet: &mut Sheet, camera: &Camera, balls: &[(V3, f32)], more: f32) {
    for pair in balls.windows(2) {
        hull(sheet, camera, &[Blob::ball(pair[0].0, pair[0].1), Blob::ball(pair[1].0, pair[1].1)], more);
    }
}

/// A cloth of rows and columns; `round`: the last column is beside the first one.
pub fn cloth(sheet: &mut Sheet, camera: &Camera, points: &[V3], columns: usize, round: bool) {
    let mut seen = [None; 768];
    assert!(points.len() <= seen.len());
    for (seen, p) in seen.iter_mut().zip(points) {
        *seen = camera.point(*p);
    }
    for row in 0..(points.len() / columns).saturating_sub(1) {
        for c in 0..if round { columns } else { columns - 1 } {
            let at = |r: usize, c: usize| seen[(row + r) * columns + c % columns];
            let (Some(a), Some(b), Some(d), Some(e)) = (at(0, c), at(0, c + 1), at(1, c), at(1, c + 1)) else { continue };
            // Two triangles, as a square may be folded.
            sheet.polygon([a, b, e]);
            sheet.polygon([a, e, d]);
        }
    }
}

/// Something turned on a lathe: how wide it is at which height, from below, about the y of its place.
pub fn turned(sheet: &mut Sheet, camera: &Camera, place: &Place, profile: &[(f32, f32)]) {
    // Between two discs lies a part of a cone, which is what a cloth around both would be.
    for pair in profile.windows(2) {
        let disc = |(height, r): (f32, f32)| Blob::egg(place, v3(0.0, height, 0.0), v3(r, 0.0, r));
        hull(sheet, camera, &[disc(pair[0]), disc(pair[1])], 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::{Ink, Work};
    use std::{vec, vec::Vec};

    fn camera() -> Camera {
        Camera::new(Frame::new(400, 300), v3(0.0, 0.0, 10.0), V3::ZERO, 10.0, 0.0)
    }

    fn print(make: impl Fn(&mut Sheet)) -> Vec<u8> {
        let mut sheet = Sheet::default();
        make(&mut sheet);
        sheet.ink(Ink::WHITE);
        let mut rows = vec![0; 400 * 300];
        sheet.print(&mut rows, 400, 0, &mut Work::default());
        rows
    }

    fn sum(rows: &[u8]) -> f32 {
        rows.iter().map(|p| *p as f32 / 255.0).sum()
    }

    #[test]
    fn a_ball_is_a_circle_and_a_limb_what_lies_around_two() {
        let c = camera();
        let one = sum(&print(|s| hull(s, &c, &[Blob::ball(V3::ZERO, 0.5)], 0.0)));
        assert!((one - 7854.0).abs() < 60.0, "{one}");
        let two = sum(&print(|s| hull(s, &c, &[Blob::ball(v3(-0.5, 0.0, 0.0), 0.5), Blob::ball(v3(0.5, 0.0, 0.0), 0.5)], 0.0)));
        assert!((two - 17854.0).abs() < 200.0, "{two}");
        let edge = sum(&print(|s| hull(s, &c, &[Blob { at: V3::ZERO, axes: [v3(0.5, 0.0, 0.0), V3::ZERO, v3(0.0, 0.0, 0.5)] }], 0.02)));
        assert!((250.0..460.0).contains(&edge), "a disc from its side is a line: {edge}");
    }

    #[test]
    fn frames_go_there_and_back() {
        let frame = Frame::new(720, 480).seen(p2(0.3, -0.2), 1.7, 0.6);
        let p = p2(0.9, 0.4);
        assert!((frame.back(frame.point(p)) - p).length() < 1e-4);
    }

    #[test]
    fn right_is_right_and_up_is_up() {
        let c = camera();
        let p = c.point(v3(1.0, 1.0, 0.0)).unwrap();
        assert!((p.x - 300.0).abs() < 0.01 && (p.y - 50.0).abs() < 0.01, "{p:?}");
        assert!(c.point(v3(0.0, 0.0, 11.0)).is_none() && (c.depth(V3::ZERO) - 10.0).abs() < 1e-5);
        let turned = Camera::new(c.frame, v3(0.0, 0.0, 10.0), V3::ZERO, 10.0, 0.3);
        assert!(turned.point(v3(0.0, 1.0, 0.0)).unwrap().x > 200.0, "the camera goes to the left, the scene to the right");
    }

    #[test]
    fn a_folded_cloth_has_no_holes() {
        let c = camera();
        let points: Vec<V3> = (0..5 * 9).map(|i| v3((i % 9) as f32 * 0.2 - 0.8 + if i / 9 % 2 == 0 { 0.0 } else { 0.05 }, 0.5 - (i / 9) as f32 * 0.25, 0.0)).collect();
        let out = print(|s| cloth(s, &c, &points, 9, false));
        assert!((sum(&out) - 16000.0).abs() < 100.0, "{}", sum(&out));
        assert!((110..190).all(|y| (130..270).all(|x| out[y * 400 + x] >= 253)));
    }
}
