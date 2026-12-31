//! What they do: poses, and how one leads to the next. Our own choreography.

use luneo_beam_shadow::body::{HIP, Pose};
use luneo_beam_shadow::math::{V3, v3};

/// Hands and feet of a pose that begins from standing.
const fn pose(hands: [V3; 2], feet: [V3; 2]) -> Pose {
    Pose { hands, feet, ..Pose::STAND }
}

const L: V3 = Pose::STAND.feet[0];
const R: V3 = Pose::STAND.feet[1];

/// Calm: one hand on the heart.
pub const CALM: Pose = Pose { elbows: [0.3, 0.45], nod: 0.12, ..pose([v3(0.18, -0.38, 0.07), v3(-0.02, -0.10, 0.12)], [L, R]) };
/// The right arm up and out, the left one down behind her.
pub const LIFT: Pose = Pose { nod: -0.18, look: -0.35, lean: -0.08, elbows: [0.4, 0.9], ..pose([v3(0.34, -0.22, -0.12), v3(-0.30, 0.30, 0.12)], [L, v3(-0.09, 0.0, 0.03)]) };
/// Both arms wide.
pub const WIDE: Pose = Pose { elbows: [0.8, 0.8], nod: -0.10, ..pose([v3(0.43, 0.02, 0.04), v3(-0.43, 0.05, 0.04)], [v3(0.05, 0.0, 0.05), v3(-0.05, 0.0, -0.05)]) };
/// Arms as a ring above her head, on the toes of one foot.
pub const RING: Pose = Pose {
    hip: v3(0.0, HIP + 0.045, 0.0), elbows: [1.2, 1.2], toes: [0.75, 0.9], ..pose([v3(0.10, 0.37, 0.10), v3(-0.10, 0.37, 0.10)], [v3(0.01, 0.07, 0.0), v3(-0.07, 0.24, 0.05)])
};
/// One leg far behind her, leaning forward, arms like wings.
pub const BIRD: Pose = Pose {
    hip: v3(0.0, HIP + 0.01, 0.0), bow: 0.75, nod: -0.55, elbows: [0.7, 0.7], toes: [0.1, 1.3], ..pose([v3(0.40, 0.10, 0.18), v3(-0.38, 0.12, 0.05)], [v3(0.01, 0.0, 0.0), v3(-0.05, 0.62, -0.62)])
};
/// Deep, one leg out to the side.
pub const LOW: Pose = Pose {
    hip: v3(0.10, 0.46, -0.02), bow: 0.35, lean: 0.25, elbows: [0.5, 0.9], nod: 0.1, look: -0.4, ..pose([v3(0.32, -0.20, 0.20), v3(-0.36, 0.22, 0.06)], [v3(0.14, 0.0, 0.10), v3(-0.60, 0.0, 0.05)])
};
/// A jump: legs apart, arms up.
pub const LEAP: Pose = Pose {
    hip: v3(0.0, HIP + 0.02, 0.0), bow: 0.12, nod: -0.2, elbows: [0.8, 0.8], toes: [0.9, 1.1], ..pose([v3(0.26, 0.30, 0.16), v3(-0.36, 0.12, -0.10)], [v3(0.05, 0.38, 0.58), v3(-0.05, 0.42, -0.58)])
};
/// Bent back, one arm trailing.
pub const BACK: Pose = Pose { bow: -0.42, nod: -0.35, elbows: [0.8, 0.9], ..pose([v3(0.30, 0.22, -0.12), v3(-0.36, 0.05, 0.16)], [v3(0.05, 0.0, 0.10), v3(-0.06, 0.0, -0.16)]) };
/// A curtsy, skirt in both hands.
pub const CURTSY: Pose = Pose {
    hip: v3(0.0, 0.66, -0.03), bow: 0.38, nod: 0.35, elbows: [0.7, 0.7], toes: [0.0, 0.7], ..pose([v3(0.33, -0.30, 0.02), v3(-0.33, -0.30, 0.02)], [v3(0.03, 0.0, 0.08), v3(-0.08, 0.05, -0.22)])
};

/// Running, by how many steps she has done: one is both feet.
pub fn run(steps: f32) -> Pose {
    use luneo_beam_shadow::math::{TAU, cos, sin};
    let a = steps * TAU;
    let foot = |a: f32, x: f32| {
        // On the ground it goes back, and in the air it comes round, higher behind her than in front.
        let (s, c) = (sin(a), cos(a));
        let up = (-c).max(0.0);
        (v3(x, 0.02 + 0.30 * up * (1.0 - 0.45 * s) + if s < 0.0 { 0.12 * s * s } else { 0.0 }, 0.34 * s + 0.02), 0.15 + 0.8 * (-s).max(0.0) * (0.4 + up))
    };
    let (left, right) = (foot(a, 0.045), foot(a + TAU / 2.0, -0.045));
    let arm = |a: f32, x: f32| v3(x * (1.0 - 0.25 * sin(a).max(0.0)), -0.20 + 0.10 * sin(a), 0.10 + 0.24 * sin(a));
    Pose {
        hip: v3(0.0, HIP - 0.05 + 0.035 * cos(2.0 * a + 0.6), 0.0), bow: 0.30, twist: 0.22 * sin(a + TAU / 2.0), nod: -0.22, elbows: [0.25, 0.25], toes: [left.1, right.1], hands: [arm(a + TAU / 2.0, 0.20), arm(a, -0.20)],
        feet: [left.0, right.0], ..Pose::STAND
    }
}
