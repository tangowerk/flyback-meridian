//! The shrine maiden on her hill, a moon behind her that is larger than any.

use luneo_beam_shadow::body::Pose;
use luneo_beam_shadow::cloth::Air;
use luneo_beam_shadow::math::{Place, TAU, V3, drift, hit, leave, mix, p2, part, sin, smooth, v3};
use luneo_beam_shadow::sheet::Ink;
use luneo_beam_shadow::solid::Camera;

use crate::dance;
use crate::figure::{Figure, Who};
use crate::play::{Now, Paper, Scene};
use crate::scenery::{grass, ground, moon, petals};

pub struct Maiden {
    she: Figure,
}

impl Maiden {
    pub fn new() -> Self {
        Self { she: Figure::new(Who::Maiden) }
    }
}

/// As she waits: the wand away from her, so that both are to be seen.
const WAITS: Pose = Pose { hands: [v3(0.28, -0.32, -0.04), v3(-0.36, -0.14, 0.02)], elbows: [0.4, 0.5], ..dance::CALM };

/// Where she stands and what she does, by bars.
fn act(b: f32) -> (Place, Pose) {
    const KEYS: [(f32, Pose); 11] = [
        (0.0, WAITS), (0.9, WAITS), (1.5, dance::WIDE), (2.5, dance::LIFT), (3.5, dance::WIDE), (4.25, dance::BACK), (5.0, dance::LIFT), (5.75, dance::RING), (6.5, dance::RING), (7.0, dance::WIDE), (7.6, dance::LOW),
    ];
    let mut pose = Pose::along(&KEYS, b);
    pose.hip.y += 0.006 * sin(b * 9.0);
    // Turns: slowly until the wind comes, then once around quickly, and once more.
    let turn = -1.1 + 1.2 * smooth(part(0.0, 3.0, b)) + TAU * smooth(part(3.4, 4.6, b)) + 2.0 * TAU * smooth(part(5.3, 7.0, b));
    (Place::HOME.yaw(turn), pose)
}

fn wind(b: f32, seconds: f32) -> V3 {
    let gust = 1.4 + 1.4 * smooth(part(1.0, 2.0, b)) + 0.9 * drift(seconds * 0.35);
    v3(1.25 * gust, 0.25 * drift(seconds * 0.5 + 3.0), 0.25)
}

impl Scene for Maiden {
    fn go(&mut self, from: Now, to: Now) {
        let air = Air { wind: wind(to.bars, to.seconds), ..Air::default() };
        // The wand: it follows her hand, and swings with it.
        let b = to.bars;
        self.she.hold = v3(-0.62 + 0.25 * sin(b * 2.4), 0.8, 0.10).unit();
        self.she.go(from.seconds, to.seconds, &air, &|t| act(t / crate::score::BAR));
    }

    fn draw(&self, now: Now, paper: &mut Paper) {
        let (sheet, frame) = (&mut *paper.sheet, paper.frame);
        let b = now.bars;
        // From far to near over four bars, a cut, and near.
        let is_near = b >= 4.0;
        let near = smooth(part(0.0, 3.9, b));
        let beat = hit(now.beat(), 5.0);
        let (at, target, lens) = if is_near {
            let c = part(4.0, 8.0, b);
            (v3(mix(-0.7, 0.9, c), 0.75, 7.0), v3(0.0, mix(1.02, 0.92, c), 0.0), mix(11.0, 9.0, smooth(c)))
        } else {
            (v3(mix(3.6, -0.6, near), 0.45, 9.0), v3(0.0, mix(1.25, 0.95, near), 0.0), mix(5.4, 9.2, near))
        };
        let camera = Camera::new(frame, at, target, lens * (1.0 + 0.006 * beat), mix(-0.05, 0.03, part(0.0, 8.0, b)));
        let foot = camera.see(V3::ZERO).map_or(p2(0.0, 0.0), |f| f.0);
        let (rise, r) = if is_near { (1.12, 1.75) } else { (mix(0.40, 0.85, near), mix(1.0, 1.28, near)) };
        moon(sheet, &frame, foot + p2(-0.05, rise), r, Ink::WHITE);
        // Clouds as thin as breath cross it.
        for i in 0..3 {
            let x = (now.seconds * (0.13 + 0.05 * i as f32) + i as f32 * 0.37) % 1.0 * 5.0 - 2.5;
            crate::scenery::cloud(sheet, &frame, p2(x, foot.y + rise + 0.45 - 0.42 * i as f32), 1.5, i + 40);
            sheet.ink(Ink::Veil(0.0, 0.62 - 0.12 * i as f32));
        }
        let hill = |x: f32| foot.y - 0.012 - 0.10 * (x - foot.x) * (x - foot.x);
        ground(sheet, &frame, Ink::BLACK, hill);
        grass(sheet, &frame, Ink::BLACK, now.seconds, -foot.x, if is_near { 0.20 } else { 0.17 }, hill);
        self.she.draw(sheet, &camera, 0.0, 1.0);
        petals(sheet, &camera, now.seconds, 100, v3(2.4, -0.45, 0.4), 0.044);
        // Down she goes, and the moon goes out.
        let out = leave(part(7.5, 8.0, b));
        if out > 0.0 {
            sheet.flood(Ink::Veil(0.0, out));
        }
    }
}
