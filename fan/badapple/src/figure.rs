//! Who plays: a body with hair, a dress and what she holds. Drawn by us, as solids and cloth; the characters they are after belong to Touhou Project
//! (Team Shanghai Alice), see README.md.

use alloc::vec::Vec;

use luneo_beam_shadow::body::{Joints, Pose};
use luneo_beam_shadow::cloth::{Air, Skirt, Strand};
use luneo_beam_shadow::math::{Dice, Place, TAU, V3, cos, mix, sin, sqrt, v3};
use luneo_beam_shadow::sheet::{Ink, Sheet};
use luneo_beam_shadow::solid::{Blob, Camera, cloth, hull, limb};

use crate::props;

/// In parts of the picture's height of 3: what keeps an arm apart from the dress behind it, about two and a half lines.
const GAP: f32 = 0.013;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Maiden,
    Witch,
    Maid,
    Vampire,
    Gatekeeper,
    Flower,
    Princess,
}

impl Who {
    pub const ALL: [Who; 7] = [Who::Maiden, Who::Witch, Who::Maid, Who::Vampire, Who::Gatekeeper, Who::Flower, Who::Princess];
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Base {
    Head,
    Hips,
}

/// Something that hangs on her: a lock of hair, the end of a bow.
#[derive(Clone, Debug)]
struct Lock {
    base: Base,
    root: V3,
    strand: Strand,
    /// Half as thick as this at its root, in its middle and at its end.
    wide: [f32; 3],
    /// Flat, like a ribbon: drawn as an outline and not as a solid.
    is_front: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sleeve {
    /// Round, at the shoulder.
    Puff,
    /// Of its own, tied below the shoulder, wide at the hand.
    Loose(f32),
    Long,
}

pub struct Figure {
    pub who: Who,
    pub size: f32,
    locks: Vec<Lock>,
    skirt: Skirt,
    /// The lower corner of a wide sleeve.
    cuffs: [Strand; 2],
    sleeve: Sleeve,
    has_apron: bool,
    /// Where a light seam goes round the skirt, in parts of its length from above.
    seam: Option<f32>,
    pub joints: Joints,
    /// What her right hand holds: where its upper end points to. Nothing: she holds nothing.
    pub hold: V3,
    /// Bat wings: 0 folded, 1 spread. The parasol, the fan: closed and open.
    pub open: f32,
    /// So that hair and cloth begin quietly.
    is_new: bool,
}

/// `n` locks around the back of the head, from one ear to the other.
fn back_hair(locks: &mut Vec<Lock>, n: usize, length: f32, wide: f32, stiff: f32, seed: u32) {
    let mut dice = Dice::new(seed);
    for i in 0..n {
        let a = mix(-1.45, 1.45, i as f32 / (n - 1) as f32);
        let out = v3(sin(a), 0.0, -cos(a));
        let long = length * dice.range(0.82, 1.08) * (1.0 - 0.12 * a.abs());
        let points = ((long / 0.075) as usize).clamp(4, 10);
        let wide = wide * dice.range(0.85, 1.15);
        locks.push(Lock {
            base: Base::Head, root: v3(out.x * 0.086, 0.015, out.z * 0.088 - 0.012), strand: Strand::new(points, long, stiff, [out * 0.35 + v3(0.0, -0.8, 0.0), out * 0.16 + v3(0.0, -1.0, 0.0)]),
            wide: [wide, wide * 1.15, 0.002], is_front: false,
        });
    }
}

/// In front of the ears.
fn side_hair(locks: &mut Vec<Lock>, length: f32, wide: f32) {
    for side in [1.0, -1.0] {
        locks.push(Lock {
            base: Base::Head, root: v3(side * 0.094, 0.01, 0.045), strand: Strand::new(5, length, 0.05, [v3(side * 0.25, -1.0, 0.1), v3(side * 0.08, -1.0, 0.0)]), wide: [wide, wide * 1.1, 0.002],
            is_front: true,
        });
    }
}

/// The ends of a bow or a sash.
fn tails(locks: &mut Vec<Lock>, base: Base, root: V3, length: f32, wide: f32) {
    for side in [1.0, -1.0] {
        locks.push(Lock { base, root, strand: Strand::new(6, length, 0.01, [v3(side * 0.7, -0.6, -0.5), v3(side * 0.25, -1.0, -0.2)]), wide: [wide * 0.5, wide * 1.15, 0.006], is_front: false });
    }
}

/// A skirt from the waist down: how long, how far it stands off at the hem.
fn skirt(length: f32, hem: f32, puff: f32, stiff: f32, wide: f32) -> Skirt {
    let rows = 7;
    let profile: Vec<[f32; 3]> = (0..rows).map(|r| {
        let t = r as f32 / (rows - 1) as f32;
        let out = mix(0.084, hem, t) + puff * sin(t * TAU / 2.0);
        [0.10 - 0.02 - length * t, out, out * 0.92 - 0.012 * (1.0 - t)]
    }).collect();
    Skirt::new(32, &profile, stiff, wide).folded(8, 0.11)
}

impl Figure {
    pub fn new(who: Who) -> Self {
        let mut locks = Vec::new();
        let l = &mut locks;
        let (cut, sleeve, has_apron, seam) = match who {
            Who::Maiden => {
                back_hair(l, 11, 0.46, 0.030, 0.012, 1);
                side_hair(l, 0.27, 0.021);
                tails(l, Base::Head, v3(0.0, 0.085, -0.115), 0.34, 0.030);
                (skirt(0.47, 0.30, 0.02, 0.018, 1.5), Sleeve::Loose(0.30), false, Some(0.82))
            }
            Who::Witch => {
                back_hair(l, 11, 0.56, 0.034, 0.012, 2);
                side_hair(l, 0.30, 0.024);
                tails(l, Base::Hips, v3(0.0, 0.10, -0.09), 0.40, 0.030);
                (skirt(0.52, 0.33, 0.05, 0.02, 1.4), Sleeve::Puff, true, None)
            }
            Who::Maid => {
                back_hair(l, 9, 0.17, 0.030, 0.06, 3);
                side_hair(l, 0.23, 0.017);
                tails(l, Base::Hips, v3(0.0, 0.10, -0.09), 0.46, 0.034);
                (skirt(0.36, 0.27, 0.04, 0.03, 1.35), Sleeve::Puff, true, None)
            }
            Who::Vampire => {
                back_hair(l, 9, 0.20, 0.034, 0.05, 4);
                side_hair(l, 0.15, 0.022);
                tails(l, Base::Hips, v3(0.0, 0.08, -0.09), 0.42, 0.036);
                (skirt(0.45, 0.27, 0.05, 0.02, 1.4), Sleeve::Puff, false, Some(0.84))
            }
            Who::Gatekeeper => {
                back_hair(l, 11, 0.36, 0.036, 0.03, 5);
                side_hair(l, 0.26, 0.024);
                (skirt(0.62, 0.33, 0.03, 0.014, 1.5), Sleeve::Long, false, Some(0.88))
            }
            Who::Flower => {
                back_hair(l, 11, 0.24, 0.036, 0.04, 6);
                side_hair(l, 0.18, 0.024);
                (skirt(0.60, 0.29, 0.01, 0.014, 1.5), Sleeve::Long, false, None)
            }
            Who::Princess => {
                back_hair(l, 11, 0.22, 0.036, 0.04, 7);
                side_hair(l, 0.18, 0.024);
                tails(l, Base::Hips, v3(0.0, 0.08, -0.09), 0.62, 0.03);
                (skirt(0.66, 0.27, 0.0, 0.012, 1.5), Sleeve::Loose(0.42), false, Some(0.9))
            }
        };
        let wide = if let Sleeve::Loose(wide) = sleeve { wide } else { 0.1 };
        let cuff = Strand::new(3, wide * 0.62, 0.02, [v3(0.0, 0.3, -0.6), v3(0.0, 0.1, -1.0)]);
        Self {
            who, size: 1.0, locks, skirt: cut, cuffs: [cuff.clone(), cuff], sleeve, has_apron, seam, joints: Joints::new(&Place::HOME, &Pose::STAND, 1.0), hold: V3::ZERO, open: 1.0, is_new: true,
        }
    }

    /// The next time she is somewhere else: nothing trails behind her.
    pub fn jump(&mut self) {
        self.is_new = true;
    }

    /// Everything about her hangs as it should at this time. That takes as long as a picture has, so whoever needs many of them asks for one after the other.
    pub fn ready(mut self, at: f32, air: &Air, act: &dyn Fn(f32) -> (Place, Pose)) -> Self {
        self.go(at - 0.001, at, air, act);
        self
    }

    /// Lets time go on from `from` to `to`, in seconds. `act`: where she stands and what she does at a time.
    pub fn go(&mut self, from: f32, to: f32, air: &Air, act: &dyn Fn(f32) -> (Place, Pose)) {
        if self.is_new {
            // A second beforehand, so that all hangs as it should when the curtain opens.
            self.is_new = false;
            self.step(from - 0.6, 0.01, air, act, true);
            (0..30).for_each(|i| self.step(from - 0.6 + i as f32 * 0.02, 0.02, air, act, false));
        }
        let steps = (((to - from) / 0.0105) as usize).clamp(1, 4);
        let h = (to - from) / steps as f32;
        for i in 1..=steps {
            self.step(from + h * i as f32, h, air, act, false);
        }
    }

    fn step(&mut self, t: f32, h: f32, air: &Air, act: &dyn Fn(f32) -> (Place, Pose), is_put: bool) {
        let (place, pose) = act(t);
        let j = Joints::new(&place, &pose, self.size);
        self.joints = j;
        let s = self.size;
        let base = |b: Base| match b {
            Base::Head => j.head,
            Base::Hips => j.hips,
        };
        let trunk = j.trunk();
        for lock in &mut self.locks {
            let root = base(lock.base).moved(lock.root * if lock.base == Base::Head { j.head_size } else { s });
            if is_put { lock.strand.put(&root) } else { lock.strand.go(&root, air, if lock.is_front { &trunk[..1] } else { &trunk }, h) }
        }
        let ring = Place { at: j.hips.at, ..j.hips };
        if is_put { self.skirt.put(&ring) } else { self.skirt.go(&ring, air, &j.legs(), h) }
        for (cuff, hand) in self.cuffs.iter_mut().zip(&j.hands) {
            let root = hand.moved(v3(0.0, -0.01, 0.0) * s);
            if is_put { cuff.put(&root) } else { cuff.go(&root, air, &[], h) }
        }
    }

    pub fn middle(&self) -> V3 {
        self.joints.hips.at.mix(self.joints.chest.at, 0.5)
    }

    fn locks(&self, sheet: &mut Sheet, camera: &Camera, which: &dyn Fn(&Lock) -> bool) {
        for lock in self.locks.iter().filter(|l| which(l)) {
            let n = lock.strand.points.len();
            let balls: Vec<(V3, f32)> = lock.strand.points.iter().enumerate().map(|(i, p)| {
                let t = i as f32 / (n - 1) as f32 * 2.0;
                (*p, if t < 1.0 { mix(lock.wide[0], lock.wide[1], t) } else { mix(lock.wide[1], lock.wide[2], t - 1.0) } * self.size)
            }).collect();
            limb(sheet, camera, &balls, 0.0);
        }
    }

    fn sleeve(&self, sheet: &mut Sheet, camera: &Camera, i: usize, more: f32) {
        let (j, s) = (&self.joints, self.size);
        let (shoulder, elbow, hand) = (j.shoulders[i], j.elbows[i], &j.hands[i]);
        match self.sleeve {
            Sleeve::Puff => {
                let at = shoulder.mix(elbow, 0.22);
                hull(sheet, camera, &[Blob::ball(at, 0.062 * s), Blob::ball(shoulder.mix(elbow, 0.42), 0.046 * s)], more);
            }
            Sleeve::Long => {
                limb(sheet, camera, &[(shoulder, 0.048 * s), (elbow, 0.040 * s), (hand.at.mix(elbow, 0.12), 0.036 * s)], more);
                hull(sheet, camera, &[Blob::ball(hand.at.mix(elbow, 0.2), 0.03 * s), Blob::egg(hand, v3(0.0, -0.012, 0.0) * s, v3(0.044, 0.006, 0.044) * s)], more);
            }
            Sleeve::Loose(_) => {
                let from = shoulder.mix(elbow, 0.55);
                let cuff = &self.cuffs[i].points;
                hull(sheet, camera, &[Blob::ball(from, 0.040 * s), Blob::ball(elbow, 0.044 * s)], more);
                let mouth = Blob::egg(hand, v3(0.0, -0.012, 0.0) * s, v3(0.03, 0.006, 0.045) * s);
                hull(sheet, camera, &[Blob::ball(elbow, 0.044 * s), mouth, Blob::ball(cuff[1], 0.02 * s), Blob::ball(cuff[2], 0.012 * s)], more);
            }
        }
    }

    /// The seam of a wide sleeve, a little inside of its mouth.
    fn cuff_line(&self, sheet: &mut Sheet, camera: &Camera, i: usize) {
        if let Sleeve::Loose(_) = self.sleeve {
            let (hand, elbow, cuff) = (self.joints.hands[i].at, self.joints.elbows[i], &self.cuffs[i].points);
            let back = |p: V3, by: f32| p.mix(elbow, by);
            limb(sheet, camera, &[(back(hand, 0.17), 0.0045 * self.size), (back(cuff[2], 0.15), 0.0045 * self.size)], 0.0);
        }
    }

    /// `paper`: what is behind her, for the lines between dark and dark.
    pub fn draw(&self, sheet: &mut Sheet, camera: &Camera, ink: f32, paper: f32) {
        let (j, s) = (&self.joints, self.size);
        let (ink, paper) = (Ink::Tone(ink), Ink::Tone(paper));
        let near = |p: V3| camera.depth(j.chest.at) - camera.depth(p);
        let to_us = (camera.place.at - j.chest.at).unit();
        let faces = j.head.z.dot(to_us);
        // An arm that is in front of her gets a gap around it, and one behind her nothing.
        let is_front = [0, 1].map(|i| near(j.elbows[i].mix(j.hands[i].at, 0.6)) > 0.03 * s);

        if self.who == Who::Vampire {
            props::bat_wings(sheet, camera, &j.chest, self.open, s);
        }
        for i in (0..2).filter(|i| !is_front[*i]) {
            j.arm(sheet, camera, i, 0.0);
            self.sleeve(sheet, camera, i, 0.0);
        }
        if !is_front[1] {
            self.prop(sheet, camera, 0.0);
        }
        sheet.ink(ink);
        let far = if near(j.knees[0]) < near(j.knees[1]) { 0 } else { 1 };
        j.leg(sheet, camera, far, 0.0);
        sheet.ink(ink);
        // The other leg, with a line where both are dark.
        j.leg(sheet, camera, 1 - far, GAP * 0.8);
        sheet.ink(paper);
        j.leg(sheet, camera, 1 - far, 0.0);
        j.leg(sheet, camera, far, 0.0);
        // Only what the gap has cut away of the far one is left out: its knee is under the skirt.
        sheet.ink(ink);
        j.torso(sheet, camera, 0.0);
        cloth(sheet, camera, &self.skirt.points, self.skirt.columns, true);
        if faces >= 0.0 {
            self.locks(sheet, camera, &|l| !l.is_front);
        }
        if self.sleeve == Sleeve::Puff || self.sleeve == Sleeve::Long {
            (0..2).for_each(|i| hull(sheet, camera, &[Blob::ball(j.shoulders[i], 0.045 * s), Blob::ball(j.chest.point(v3(0.0, -0.03, 0.0) * s), 0.05 * s)], 0.0));
        }
        sheet.ink(ink);
        self.trims(sheet, camera, to_us);
        if faces > -0.2 {
            self.outline(sheet, camera);
        }
        sheet.ink(paper);
        if faces < 0.0 {
            self.locks(sheet, camera, &|l| !l.is_front);
        }
        self.head(sheet, camera);
        sheet.ink(ink);
        self.head_lines(sheet, camera, faces);
        sheet.ink(paper);
        for i in (0..2).filter(|i| is_front[*i]) {
            j.arm(sheet, camera, i, GAP);
            self.sleeve(sheet, camera, i, GAP);
            if i == 1 {
                self.prop(sheet, camera, GAP);
            }
            sheet.ink(paper);
            j.arm(sheet, camera, i, 0.0);
            self.sleeve(sheet, camera, i, 0.0);
            if i == 1 {
                self.prop(sheet, camera, 0.0);
            }
            sheet.ink(ink);
            self.cuff_line(sheet, camera, i);
            sheet.ink(paper);
        }
    }

    /// All of her in one ink, without a line inside.
    pub fn shade(&self, sheet: &mut Sheet, camera: &Camera, ink: Ink) {
        self.shape(sheet, camera);
        sheet.ink(ink);
    }

    /// The same without the ink, for whoever wants more of her.
    pub fn shape(&self, sheet: &mut Sheet, camera: &Camera) {
        let (j, s) = (&self.joints, self.size);
        if self.who == Who::Vampire {
            props::bat_wings(sheet, camera, &j.chest, self.open, s);
        }
        for i in 0..2 {
            j.arm(sheet, camera, i, 0.0);
            self.sleeve(sheet, camera, i, 0.0);
            j.leg(sheet, camera, i, 0.0);
        }
        self.prop(sheet, camera, 0.0);
        j.torso(sheet, camera, 0.0);
        cloth(sheet, camera, &self.skirt.points, self.skirt.columns, true);
        self.locks(sheet, camera, &|l| !l.is_front);
        self.head(sheet, camera);
    }

    fn prop(&self, sheet: &mut Sheet, camera: &Camera, more: f32) {
        if self.hold == V3::ZERO {
            return;
        }
        let j = &self.joints;
        let at = j.hands[1].point(v3(0.012, 0.045, 0.012) * self.size);
        let place = Place::along(at, self.hold, j.chest.z);
        match self.who {
            Who::Maiden => props::wand(sheet, camera, &place, self.size, more),
            Who::Witch => props::broom(sheet, camera, &place, self.size, more),
            Who::Maid => props::knife(sheet, camera, &place, self.size, more),
            Who::Gatekeeper => props::scythe(sheet, camera, &place, self.size, more),
            Who::Flower => props::parasol(sheet, camera, &place, self.open, self.size, more),
            Who::Princess => props::fan(sheet, camera, &place, self.open, self.size, more),
            Who::Vampire => {}
        }
    }

    /// Light on dark: the apron, and seams.
    fn trims(&self, sheet: &mut Sheet, camera: &Camera, to_us: V3) {
        let (columns, points) = (self.skirt.columns, &self.skirt.points);
        let on = |row: f32, c: usize| {
            let (r, part) = ((row as usize).min(self.skirt.rows - 2), row - (row as usize).min(self.skirt.rows - 2) as f32);
            points[r * columns + c % columns].mix(points[(r + 1) * columns + c % columns], part)
        };
        // Which side of the cloth is seen: only its outside has something on it.
        let is_outside = |a: V3, b: V3, c: V3| (b - a).cross(c - a).dot(to_us) > 0.0;
        let mut strip = |c: usize, from: [f32; 2], to: [f32; 2]| {
            let (a, b, d, e) = (on(from[0], c), on(from[1], c + 1), on(to[0], c), on(to[1], c + 1));
            // It goes round to her left, from above to below: seen from outside a, d, b turn to the left.
            if is_outside(a, d, b) && is_outside(b, d, e) {
                camera.flat(sheet, &[a, b, e]);
                camera.flat(sheet, &[a, e, d]);
            }
        };
        let last = (self.skirt.rows - 1) as f32;
        if let Some(seam) = self.seam {
            for c in 0..columns {
                strip(c, [seam * last; 2], [seam * last + 0.24; 2]);
            }
        }
        if self.has_apron {
            // Round at its lower corners.
            let deep = |c: i32| last * (0.80 - 0.05 * (c * c) as f32 / 6.0);
            for c in -5i32..5 {
                strip((c + columns as i32) as usize, [0.35; 2], [deep(c), deep(c + 1)]);
            }
        }
    }

    /// Jaw and the locks in front of the ears, for the gap between them and what is behind.
    fn outline(&self, sheet: &mut Sheet, camera: &Camera) {
        self.joints.face(sheet, camera, GAP);
        for lock in self.locks.iter().filter(|l| l.is_front) {
            let n = lock.strand.points.len();
            let balls: Vec<(V3, f32)> = lock.strand.points.iter().enumerate().skip(1).map(|(i, p)| (*p, mix(lock.wide[1], lock.wide[2], i as f32 / (n - 1) as f32) * self.size)).collect();
            limb(sheet, camera, &balls, GAP * 0.8);
        }
    }

    fn head(&self, sheet: &mut Sheet, camera: &Camera) {
        let (j, s, head) = (&self.joints, self.joints.head_size, &self.joints.head);
        let egg = |at: V3, r: V3| Blob::egg(head, at * s, r * s);
        j.face(sheet, camera, 0.0);
        // Hair is larger than the skull; at the back it goes down to the neck.
        let crown = egg(v3(0.0, 0.034, -0.014), v3(0.112, 0.104, 0.118));
        hull(sheet, camera, &[crown], 0.0);
        hull(sheet, camera, &[egg(v3(0.0, 0.01, -0.03), v3(0.108, 0.09, 0.100)), egg(v3(0.0, -0.075, -0.055), v3(0.070, 0.03, 0.045))], 0.0);
        // Over the forehead, in points.
        for (i, (x, long)) in [(-0.075, 0.10), (-0.045, 0.085), (-0.012, 0.095), (0.022, 0.08), (0.05, 0.09), (0.08, 0.105)].into_iter().enumerate() {
            let z = sqrt(0.0125 - x * x) + 0.012;
            let lean = if i % 2 == 0 { 0.012 } else { -0.006 };
            hull(sheet, camera, &[egg(v3(x, 0.075, z - 0.028), v3(0.020, 0.02, 0.016)), egg(v3(x + lean, 0.08 - long, z + 0.004), v3(0.002, 0.002, 0.002))], 0.0);
        }
        self.locks(sheet, camera, &|l| l.is_front);
        match self.who {
            Who::Maiden => {
                props::bow(sheet, camera, &head.moved(v3(0.0, 0.078, -0.105) * s).pitch(0.1), 0.235 * s);
                for lock in self.locks.iter().filter(|l| l.is_front) {
                    // A tube around each of the two locks in front.
                    let p = &lock.strand.points;
                    limb(sheet, camera, &[(p[2], 0.030 * s), (p[3], 0.030 * s)], 0.0);
                }
            }
            Who::Witch => props::witch_hat(sheet, camera, &head.moved(v3(0.0, 0.075, -0.02) * s).pitch(-0.16), s),
            Who::Maid => {
                props::head_dress(sheet, camera, &head.moved(v3(0.0, 0.03, -0.01) * s), s);
                for lock in self.locks.iter().filter(|l| l.is_front) {
                    let p = &lock.strand.points;
                    limb(sheet, camera, &[(p[3], 0.022 * s), (p[4], 0.012 * s)], 0.0);
                }
            }
            Who::Vampire | Who::Princess => props::cap(sheet, camera, &head.moved(v3(0.0, 0.065, -0.02) * s).pitch(-0.2), s),
            Who::Gatekeeper => props::sun_hat(sheet, camera, &head.moved(v3(0.0, 0.08, -0.02) * s).pitch(-0.14), s),
            Who::Flower => {}
        }
    }

    fn head_lines(&self, sheet: &mut Sheet, camera: &Camera, faces: f32) {
        let (s, head) = (self.joints.head_size, &self.joints.head);
        match self.who {
            Who::Witch => props::hat_band(sheet, camera, &head.moved(v3(0.0, 0.075, -0.02) * s).pitch(-0.16), s),
            Who::Maid if faces > 0.2 => props::head_dress_line(sheet, camera, &head.moved(v3(0.0, 0.03, -0.01) * s), s),
            Who::Gatekeeper => props::hat_band(sheet, camera, &head.moved(v3(0.0, 0.08, -0.02) * s).pitch(-0.14), s * 0.98),
            _ => {}
        }
    }
}
