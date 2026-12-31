//! What moves by itself: hair and ribbons as rows of points, skirts as rings of them. Each point goes on as it did, the air holds it back, the earth
//! pulls, and then the lengths between them are put right.

use alloc::vec::Vec;

use crate::math::{Place, TAU, V3, cos, mix, sin, v3};

/// The air: how fast it goes, and how much of a point's speed it takes in a second.
#[derive(Clone, Copy, Debug)]
pub struct Air {
    pub wind: V3,
    pub thick: f32,
    /// Downwards. On earth it would be 9.8; a play likes it slower.
    pub pull: f32,
}

impl Default for Air {
    fn default() -> Self {
        Self { wind: V3::ZERO, thick: 3.0, pull: 6.0 }
    }
}

impl Air {
    /// Where a point gets to in `h` seconds.
    fn go(&self, p: &mut V3, old: &mut V3, h: f32) {
        let way = *p - *old;
        *old = *p;
        let share = (self.thick * h).min(1.0);
        *p += way + (self.wind * h - way) * share + v3(0.0, -self.pull * h * h, 0.0);
    }
}

/// Things that nothing gets into: from, to, how thick.
pub type Bone = (V3, V3, f32);

fn keep_out(p: &mut V3, bones: &[Bone]) {
    for (a, b, r) in bones {
        let way = *b - *a;
        let along = ((*p - *a).dot(way) / way.dot(way).max(1e-9)).clamp(0.0, 1.0);
        let from = *p - (*a + way * along);
        let far = from.length();
        if far < *r && far > 1e-6 {
            *p += from * ((r - far) / far);
        }
    }
}

/// Hair, a ribbon, the tail of a coat.
#[derive(Clone, Debug)]
pub struct Strand {
    pub points: Vec<V3>,
    old: Vec<V3>,
    /// From one point to the next.
    pub piece: f32,
    /// How much it wants to stay as it grows: 0 is a thread, 1 a wire. Less towards its end.
    pub stiff: f32,
    /// How it grows, in the place of its root: the first and the last direction.
    pub way: [V3; 2],
}

impl Strand {
    pub fn new(points: usize, length: f32, stiff: f32, way: [V3; 2]) -> Self {
        Self { points: alloc::vec![V3::ZERO; points], old: alloc::vec![V3::ZERO; points], piece: length / (points - 1) as f32, stiff, way: way.map(V3::unit) }
    }

    /// Where it would be without earth and air.
    fn grown(&self, root: &Place, i: usize) -> V3 {
        let share = i as f32 / (self.points.len() - 1) as f32;
        root.turn(self.way[0].mix(self.way[1], share).unit()) * self.piece
    }

    /// It is there at once, and hangs still.
    pub fn put(&mut self, root: &Place) {
        self.points[0] = root.at;
        for i in 1..self.points.len() {
            self.points[i] = self.points[i - 1] + self.grown(root, i);
        }
        self.old.copy_from_slice(&self.points);
    }

    pub fn go(&mut self, root: &Place, air: &Air, bones: &[Bone], h: f32) {
        let n = self.points.len();
        self.points[0] = root.at;
        self.old[0] = root.at;
        for i in 1..n {
            air.go(&mut self.points[i], &mut self.old[i], h);
        }
        for i in 1..n {
            let share = 1.0 - (i - 1) as f32 / (n - 1) as f32;
            let to = self.points[i - 1] + self.grown(root, i);
            // The same in a second, however short a step is.
            let pull = 1.0 - libm::expf(-self.stiff * share * share * 60.0 * h);
            self.points[i] = self.points[i].mix(to, pull);
        }
        for _ in 0..2 {
            for i in 1..n {
                let way = self.points[i] - self.points[i - 1];
                let far = way.length().max(1e-6);
                let more = way * ((far - self.piece) / far);
                if i == 1 {
                    self.points[i] = self.points[i] - more;
                } else {
                    self.points[i - 1] += more * 0.4;
                    self.points[i] = self.points[i] - more * 0.6;
                }
            }
        }
        for i in 1..n {
            keep_out(&mut self.points[i], bones);
            let way = self.points[i] - self.points[i - 1];
            self.points[i] = self.points[i - 1] + way.unit() * self.piece;
        }
    }
}

/// A cloth that hangs from a ring: a skirt, a wide sleeve, a cape if the ring isn't closed.
#[derive(Clone, Debug)]
pub struct Skirt {
    pub columns: usize,
    pub rows: usize,
    pub round: bool,
    pub points: Vec<V3>,
    old: Vec<V3>,
    /// As it is cut, in the place of its ring: what hangs under it.
    cut: Vec<V3>,
    /// How much it wants to stay as it is cut, at the hem.
    pub stiff: f32,
    down: Vec<f32>,
    ring: Vec<f32>,
}

impl Skirt {
    /// `profile`: height and half widths of each ring, to the side and to the front, the first one where it is held. `wide`: how much more cloth there is
    /// in a ring than it needs, 1 is none: it falls in folds and flies out when she turns.
    pub fn new(columns: usize, profile: &[[f32; 3]], stiff: f32, wide: f32) -> Self {
        let rows = profile.len();
        let cut: Vec<V3> = profile.iter().flat_map(|[height, x, z]| {
            (0..columns).map(move |c| {
                let a = c as f32 / columns as f32 * TAU;
                v3(sin(a) * x, *height, cos(a) * z)
            })
        }).collect();
        let mut skirt = Self { columns, rows, round: true, points: cut.clone(), old: cut.clone(), cut, stiff, down: Vec::new(), ring: Vec::new() };
        for i in 0..rows * columns {
            let (row, c) = (i / columns, i % columns);
            skirt.down.push(if row == 0 { 0.0 } else { (skirt.cut[i] - skirt.cut[i - columns]).length() });
            let more = mix(1.0, wide, row as f32 / (rows - 1) as f32);
            skirt.ring.push((skirt.cut[i] - skirt.cut[row * columns + (c + 1) % columns]).length() * more);
        }
        skirt
    }

    /// It is cut in folds: `deep` of its width at the hem goes in and out.
    pub fn folded(mut self, folds: usize, deep: f32) -> Self {
        for (i, p) in self.cut.iter_mut().enumerate() {
            let (row, c) = ((i / self.columns) as f32 / (self.rows - 1) as f32, (i % self.columns) as f32 / self.columns as f32);
            let by = 1.0 + deep * row * cos(c * folds as f32 * TAU);
            *p = v3(p.x * by, p.y, p.z * by);
        }
        self
    }

    pub fn put(&mut self, place: &Place) {
        for (p, cut) in self.points.iter_mut().zip(&self.cut) {
            *p = place.point(*cut);
        }
        self.old.copy_from_slice(&self.points);
    }

    /// `size`: 1 is as it is cut.
    pub fn go(&mut self, place: &Place, air: &Air, bones: &[Bone], h: f32) {
        let (n, columns) = (self.points.len(), self.columns);
        for i in 0..columns {
            self.points[i] = place.point(self.cut[i]);
            self.old[i] = self.points[i];
        }
        let pull = 1.0 - libm::expf(-self.stiff * 60.0 * h);
        for i in columns..n {
            air.go(&mut self.points[i], &mut self.old[i], h);
            // Near the ring it keeps its form.
            let share = 1.0 + 3.0 * (1.0 - (i / columns) as f32 / (self.rows - 1) as f32);
            let to = place.point(self.cut[i]);
            self.points[i] = self.points[i].mix(to, (pull * share).min(1.0));
        }
        for _ in 0..3 {
            for i in columns..n {
                // Down: it doesn't stretch.
                let above = i - columns;
                let way = self.points[i] - self.points[above];
                let far = way.length().max(1e-6);
                let more = way * ((far - self.down[i]) / far);
                if above < columns {
                    self.points[i] = self.points[i] - more;
                } else {
                    self.points[above] += more * 0.4;
                    self.points[i] = self.points[i] - more * 0.6;
                }
                // Around: no further than there is cloth, and not on one heap.
                let next = if i % columns == columns - 1 { i + 1 - columns } else { i + 1 };
                if !self.round && next < i {
                    continue;
                }
                let way = self.points[next] - self.points[i];
                let far = way.length().max(1e-6);
                let want = far.clamp(self.ring[i] * 0.35, self.ring[i]);
                let more = way * (0.5 * (far - want) / far);
                self.points[i] += more;
                self.points[next] = self.points[next] - more;
            }
        }
        for p in &mut self.points[columns..] {
            keep_out(p, bones);
        }
    }

    /// How high and how wide the hem is, for tests and for whoever stands on it.
    pub fn hem(&self) -> &[V3] {
        &self.points[(self.rows - 1) * self.columns..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f32 = 0.01;

    #[test]
    fn a_strand_hangs_down_and_keeps_its_length() {
        let mut s = Strand::new(8, 0.7, 0.0, [v3(1.0, 0.0, 0.0), v3(1.0, 0.0, 0.0)]);
        s.put(&Place::HOME);
        for _ in 0..1000 {
            s.go(&Place::HOME, &Air::default(), &[], H);
        }
        assert!((s.points[7] - v3(0.0, -0.7, 0.0)).length() < 0.05, "{:?}", s.points[7]);
        assert!(s.points.windows(2).all(|p| ((p[1] - p[0]).length() - 0.1).abs() < 1e-3));
        // With wind it goes along with it.
        for _ in 0..500 {
            s.go(&Place::HOME, &Air { wind: v3(4.0, 0.0, 0.0), ..Air::default() }, &[], H);
        }
        assert!(s.points[7].x > 0.3, "{:?}", s.points[7]);
    }

    #[test]
    fn nothing_gets_into_a_leg() {
        let mut s = Strand::new(8, 0.7, 0.0, [v3(1.0, 0.0, 0.0), v3(1.0, 0.0, 0.0)]);
        let leg = [(v3(0.3, -0.2, -1.0), v3(0.3, -0.2, 1.0), 0.1)];
        s.put(&Place::HOME);
        for _ in 0..600 {
            s.go(&Place::HOME, &Air::default(), &leg, H);
            assert!(s.points.iter().all(|p| (v3(p.x, p.y, 0.0) - v3(0.3, -0.2, 0.0)).length() > 0.07));
        }
    }

    #[test]
    fn a_skirt_flies_out_when_she_turns_and_never_explodes() {
        let mut s = Skirt::new(20, &[[0.0, 0.1, 0.1], [-0.12, 0.16, 0.16], [-0.24, 0.22, 0.22], [-0.36, 0.28, 0.28], [-0.48, 0.34, 0.34]], 0.02, 1.5);
        s.put(&Place::HOME);
        let mut angle = 0.0;
        let mut run = |s: &mut Skirt, speed: f32, steps: usize| {
            for _ in 0..steps {
                angle += speed * H;
                s.go(&Place::HOME.yaw(angle), &Air::default(), &[], H);
            }
            let wide = s.hem().iter().map(|p| v3(p.x, 0.0, p.z).length()).fold(0.0, f32::max);
            assert!(s.points.iter().all(|p| p.length() < 0.8), "{wide}");
            wide
        };
        let (still, fast) = (run(&mut s, 0.0, 300), run(&mut s, 14.0, 300));
        assert!(fast > still + 0.08, "{still} {fast}");
        run(&mut s, 400.0, 100);
        assert!(run(&mut s, 0.0, 500) < still + 0.05);
    }
}
