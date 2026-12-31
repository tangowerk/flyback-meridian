//! A person: joints, a pose for them, and the solids around them. Lengths are in metres, she is one and a half high, as those are who are drawn so.
//!
//! Her place is on the ground between her feet, and she looks along its z. So its x points to her left: `[left, right]` in all pairs.

use crate::math::{Place, V3, mix, v3};
use crate::sheet::Sheet;
use crate::solid::{Blob, Camera, hull, limb};

/// What she does at one moment. Hands are seen from the middle between the shoulders, as the chest is turned; feet from the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The middle of her hips.
    pub hip: V3,
    /// The hips turn: to her left.
    pub turn: f32,
    /// She bows, leans to her right, and her shoulders turn to her left against the hips.
    pub bow: f32,
    pub lean: f32,
    pub twist: f32,
    /// Of the head against the shoulders: it nods, turns to her left, leans to her right.
    pub nod: f32,
    pub look: f32,
    pub tilt: f32,
    pub hands: [V3; 2],
    /// Where the elbows point to: 0 is down and a little back, 1 is outwards.
    pub elbows: [f32; 2],
    pub feet: [V3; 2],
    /// How far the toes point down.
    pub toes: [f32; 2],
}

pub const HIP: f32 = 0.79;
const THIGH: f32 = 0.375;
const SHIN: f32 = 0.375;
const UPPER: f32 = 0.225;
const FORE: f32 = 0.205;
/// From the hips to the line of the shoulders.
const BACK: f32 = 0.35;
const SHOULDER: f32 = 0.118;
/// Heads are drawn larger than they are.
const HEAD: f32 = 1.14;

impl Pose {
    pub const STAND: Pose = Pose {
        hip: v3(0.0, HIP, 0.0), turn: 0.0, bow: 0.0, lean: 0.0, twist: 0.0, nod: 0.0, look: 0.0, tilt: 0.0, hands: [v3(0.17, -0.40, 0.05), v3(-0.17, -0.40, 0.05)], elbows: [0.2, 0.2],
        feet: [v3(0.06, 0.0, 0.0), v3(-0.06, 0.0, 0.0)], toes: [0.0, 0.0],
    };

    fn each(&self, o: &Pose, mut f: impl FnMut(f32, f32) -> f32) -> Pose {
        let mut v = |a: V3, b: V3| v3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z));
        let (hip, hands, feet) = (v(self.hip, o.hip), [v(self.hands[0], o.hands[0]), v(self.hands[1], o.hands[1])], [v(self.feet[0], o.feet[0]), v(self.feet[1], o.feet[1])]);
        Pose {
            hip, hands, feet, turn: f(self.turn, o.turn), bow: f(self.bow, o.bow), lean: f(self.lean, o.lean), twist: f(self.twist, o.twist), nod: f(self.nod, o.nod), look: f(self.look, o.look),
            tilt: f(self.tilt, o.tilt), elbows: [f(self.elbows[0], o.elbows[0]), f(self.elbows[1], o.elbows[1])], toes: [f(self.toes[0], o.toes[0]), f(self.toes[1], o.toes[1])],
        }
    }

    pub fn mix(&self, o: &Pose, share: f32) -> Pose {
        self.each(o, |a, b| mix(a, b, share))
    }

    /// Left becomes right.
    pub fn mirror(&self) -> Pose {
        let m = |v: V3| v3(-v.x, v.y, v.z);
        let two = |v: [V3; 2]| [m(v[1]), m(v[0])];
        let swap = |v: [f32; 2]| [v[1], v[0]];
        Pose {
            hip: m(self.hip), turn: -self.turn, lean: -self.lean, twist: -self.twist, look: -self.look, tilt: -self.tilt, hands: two(self.hands), feet: two(self.feet), elbows: swap(self.elbows),
            toes: swap(self.toes), ..*self
        }
    }

    /// On a curve through all of these, each with its time, which only grows. Before the first and behind the last one she stands still.
    pub fn along(keys: &[(f32, Pose)], t: f32) -> Pose {
        let next = keys.iter().position(|k| k.0 > t).unwrap_or(keys.len());
        if next == 0 || next == keys.len() {
            return keys[next.max(1) - 1].1;
        }
        let at = |i: usize| &keys[i.min(keys.len() - 1)];
        let (a, b) = (at(next - 1), at(next));
        let (before, after) = (at((next - 1).saturating_sub(1)), at(next + 1));
        let wide = b.0 - a.0;
        let x = (t - a.0) / wide;
        // Speeds at both keys as the neighbours say, for keys at any times; at the ends it rests.
        let rate = |p: &(f32, Pose), q: &(f32, Pose)| {
            let time = q.0 - p.0;
            p.1.each(&q.1, move |p, q| if time > 0.0 { (q - p) / time * wide } else { 0.0 })
        };
        let (from, to) = (rate(before, b), rate(a, after));
        let (from, to) = (if next == 1 { from.each(&from, |_, _| 0.0) } else { from }, if next + 1 >= keys.len() { to.each(&to, |_, _| 0.0) } else { to });
        let (x2, x3) = (x * x, x * x * x);
        let place = a.1.each(&b.1, |a, b| a * (2.0 * x3 - 3.0 * x2 + 1.0) + b * (3.0 * x2 - 2.0 * x3));
        let way = from.each(&to, |a, b| a * (x3 - 2.0 * x2 + x) + b * (x3 - x2));
        place.each(&way, |a, b| a + b)
    }
}

/// Where everything is.
#[derive(Clone, Copy, Debug)]
pub struct Joints {
    pub hips: Place,
    pub chest: Place,
    pub head: Place,
    pub shoulders: [V3; 2],
    pub elbows: [V3; 2],
    /// At the wrist: its y goes on along the arm, its z is where the palm looks.
    pub hands: [Place; 2],
    pub thighs: [V3; 2],
    pub knees: [V3; 2],
    pub ankles: [V3; 2],
    /// Its z points to the toes.
    pub feet: [Place; 2],
    /// Whether she is larger or smaller than usual, and her head, which is larger anyway.
    pub size: f32,
    pub head_size: f32,
}

/// Two bones from `a` to `b`, or as far as they reach: where they meet and where they end. `out`: where the joint wants to be.
fn bend(a: V3, b: V3, first: f32, second: f32, out: V3) -> (V3, V3) {
    let way = b - a;
    let far = way.length().clamp((first - second).abs() + 1e-3, (first + second) * 0.999);
    let along = way.unit();
    let side = (out - along * out.dot(along)).unit();
    let x = (first * first - second * second + far * far) / (2.0 * far);
    let y = libm::sqrtf((first * first - x * x).max(0.0));
    (a + along * x + side * y, a + along * far)
}

impl Joints {
    pub fn new(place: &Place, pose: &Pose, size: f32) -> Self {
        // Everything below is in metres of hers.
        let s = |v: V3| v * size;
        let hips = place.moved(s(pose.hip)).yaw(pose.turn).roll(pose.lean * 0.4).pitch(pose.bow * 0.45);
        // Her back is bent, not broken: the chest begins where the lower back ends.
        let waist = hips.moved(s(v3(0.0, 0.10, 0.0))).yaw(pose.twist).roll(pose.lean * 0.6).pitch(pose.bow * 0.55);
        let chest = waist.moved(s(v3(0.0, BACK - 0.10, 0.0)));
        let neck = chest.moved(s(v3(0.0, 0.03, -0.005)));
        let head = neck.yaw(pose.look).roll(pose.tilt).pitch(pose.nod);
        let head = head.moved(s(v3(0.0, 0.166, 0.012)));
        let mut j = Self {
            hips, chest, head, size, head_size: size * HEAD, shoulders: [V3::ZERO; 2], elbows: [V3::ZERO; 2], hands: [chest; 2], thighs: [V3::ZERO; 2], knees: [V3::ZERO; 2], ankles: [V3::ZERO; 2], feet: [hips; 2],
        };
        for (i, side) in [1.0, -1.0].into_iter().enumerate() {
            // Shoulders go along when an arm is lifted.
            let lift = (pose.hands[i].y * 0.12).clamp(-0.01, 0.045);
            let shoulder = chest.point(s(v3(side * (SHOULDER - lift * 0.4), lift, 0.0)));
            let hand = chest.point(s(pose.hands[i]));
            let e = pose.elbows[i];
            let out = chest.turn(v3(side * (0.25 + e), -1.0 + e, -0.45 - 0.1 * e));
            let (elbow, wrist) = bend(shoulder, hand, UPPER * size, FORE * size, out);
            let arm = (wrist - elbow).unit();
            (j.shoulders[i], j.elbows[i]) = (shoulder, elbow);
            // The palm looks to the body, as an arm hangs.
            j.hands[i] = Place::along(wrist, arm, chest.turn(v3(-side, 0.0, 0.4)));
            let thigh = hips.point(s(v3(side * 0.062, -0.01, 0.0)));
            let foot = place.yaw(pose.turn * 0.5);
            let ankle = place.point(s(pose.feet[i] + v3(0.0, 0.055, 0.0)));
            let (knee, ankle) = bend(thigh, ankle, THIGH * size, SHIN * size, hips.turn(v3(side * 0.12, 0.0, 1.0)));
            (j.thighs[i], j.knees[i], j.ankles[i]) = (thigh, knee, ankle);
            j.feet[i] = Place { at: ankle, ..foot }.yaw(side * 0.2).pitch(pose.toes[i]);
        }
        j
    }

    /// What a skirt can't go through.
    pub fn legs(&self) -> [(V3, V3, f32); 5] {
        let r = 0.062 * self.size;
        [(self.thighs[0], self.knees[0], r), (self.knees[0], self.ankles[0], r * 0.8), (self.thighs[1], self.knees[1], r), (self.knees[1], self.ankles[1], r * 0.8), (self.thighs[0], self.thighs[1], r * 1.2)]
    }

    /// And hair.
    pub fn trunk(&self) -> [(V3, V3, f32); 3] {
        let s = self.size;
        [(self.hips.at, self.chest.at, 0.075 * s), (self.chest.at, self.head.at, 0.05 * s), (self.head.at, self.head.at + self.head.y * (0.01 * s), 0.105 * self.head_size)]
    }

    pub fn leg(&self, sheet: &mut Sheet, camera: &Camera, i: usize, more: f32) {
        let s = self.size;
        let (thigh, knee, ankle) = (self.thighs[i], self.knees[i], self.ankles[i]);
        let calf = knee.mix(ankle, 0.3) - self.feet[i].z * (0.012 * s);
        limb(sheet, camera, &[(thigh, 0.068 * s), (thigh.mix(knee, 0.5), 0.052 * s), (knee, 0.037 * s), (calf, 0.038 * s), (ankle, 0.022 * s)], more);
        let foot = &self.feet[i];
        let at = |y: f32, z: f32, r: f32| Blob::ball(foot.point(v3(0.0, y, z) * s), r * s);
        hull(sheet, camera, &[at(-0.028, -0.022, 0.026), at(0.0, 0.0, 0.026), at(-0.036, 0.07, 0.019)], more);
        hull(sheet, camera, &[at(-0.036, 0.07, 0.019), at(-0.040, 0.115, 0.013)], more);
    }

    pub fn arm(&self, sheet: &mut Sheet, camera: &Camera, i: usize, more: f32) {
        let s = self.size;
        let (shoulder, elbow, wrist) = (self.shoulders[i], self.elbows[i], self.hands[i].at);
        limb(sheet, camera, &[(shoulder, 0.036 * s), (elbow, 0.026 * s), (elbow.mix(wrist, 0.35), 0.026 * s), (wrist, 0.016 * s)], more);
        self.hand(sheet, camera, i, more);
    }

    /// Small: as a hand looks from some metres away.
    pub fn hand(&self, sheet: &mut Sheet, camera: &Camera, i: usize, more: f32) {
        let (s, hand) = (self.size, &self.hands[i]);
        let side = if i == 0 { 1.0 } else { -1.0 };
        let palm = Blob::egg(hand, v3(0.0, 0.035, 0.0) * s, v3(0.012, 0.03, 0.024) * s);
        hull(sheet, camera, &[Blob::ball(hand.at, 0.016 * s), palm], more);
        hull(sheet, camera, &[palm, Blob::ball(hand.point(v3(-0.004 * side, 0.085, 0.004) * s), 0.008 * s)], more);
        let thumb = [(hand.point(v3(0.0, 0.02, 0.018) * s), 0.009 * s), (hand.point(v3(0.0, 0.055, 0.042) * s), 0.006 * s)];
        limb(sheet, camera, &thumb, more);
    }

    /// Hips, waist, chest and neck.
    pub fn torso(&self, sheet: &mut Sheet, camera: &Camera, more: f32) {
        let s = self.size;
        let egg = |p: &Place, y: f32, z: f32, r: V3| Blob::egg(p, v3(0.0, y, z) * s, r * s);
        let hips = egg(&self.hips, 0.0, -0.005, v3(0.118, 0.075, 0.085));
        let waist = egg(&self.chest, -0.215, 0.0, v3(0.076, 0.04, 0.058));
        let chest = egg(&self.chest, -0.085, 0.012, v3(0.098, 0.07, 0.074));
        let top = egg(&self.chest, -0.012, -0.004, v3(0.105, 0.03, 0.045));
        for pair in [[hips, waist], [waist, chest], [chest, top]] {
            hull(sheet, camera, &pair, more);
        }
        let neck = self.head.point(v3(0.0, -0.08, -0.015) * self.head_size);
        hull(sheet, camera, &[top, Blob::ball(self.chest.point(v3(0.0, 0.03, -0.01) * s), 0.034 * s)], more);
        limb(sheet, camera, &[(self.chest.point(v3(0.0, 0.02, -0.008) * s), 0.034 * s), (neck, 0.03 * s)], more);
    }

    /// The head without hair: a forehead, a small nose, a chin.
    pub fn face(&self, sheet: &mut Sheet, camera: &Camera, more: f32) {
        let (s, head) = (self.head_size, &self.head);
        let egg = |at: V3, r: V3| Blob::egg(head, at * s, r * s);
        let skull = egg(v3(0.0, 0.018, -0.008), v3(0.098, 0.1, 0.106));
        let cheeks = egg(v3(0.0, -0.035, 0.03), v3(0.078, 0.045, 0.06));
        let chin = egg(v3(0.0, -0.103, 0.066), v3(0.014, 0.012, 0.014));
        hull(sheet, camera, &[skull, cheeks], more);
        hull(sheet, camera, &[cheeks, chin], more);
        let nose = |y: f32, z: f32, r: f32| egg(v3(0.0, y, z), v3(r, r, r));
        hull(sheet, camera, &[nose(-0.01, 0.086, 0.012), nose(-0.048, 0.104, 0.005), nose(-0.06, 0.082, 0.01)], more);
        // Lips: hardly there, and yet it isn't a face without.
        hull(sheet, camera, &[nose(-0.072, 0.086, 0.007), nose(-0.066, 0.078, 0.012), nose(-0.09, 0.076, 0.01)], more);
    }
}
