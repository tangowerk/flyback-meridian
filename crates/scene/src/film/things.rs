//! Buildings, plants, rocks and lamps: which groups of them a picture shows. All things lie in one buffer that never changes; a group is only a first one and a count.

use super::data::{CORNER, word};
use super::program::Name;
use super::stage::{Count, Item};
use crate::math::{Camera, V3, v3};
use alloc::vec::Vec;

const THING: usize = 16;
const GROUP: usize = 20;
const LAMP: usize = 12;
const MOST_MODELS: usize = 64;
const MOST_GROUPS: usize = 8192;
const MOST_THINGS: usize = 1 << 17;
const NONE: u16 = 0xFFFF;
/// No thing is larger, metres.
const REACH: f32 = 130.0;
/// Lamps that are drawn or left out together.
const LAMPS: usize = 64;
/// Of what a size counts: buildings in 1/2, 1, 1/2 m, others in 1/32.
const BUILDING: [f32; 3] = [0.5, 1.0, 0.5];
const OTHER: [f32; 3] = [1.0 / 32.0; 3];

/// Places are bytes from the beginning of the file.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Model {
    corners: usize,
    indices: usize,
    count: u32,
    building: bool,
    /// The atlas' alpha counts.
    leaves: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Group {
    near: u16,
    far: u16,
    change: f32,
    end: f32,
    first: u32,
    count: u32,
    middle: V3,
    radius: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Things {
    models: Vec<Model>,
    /// Those of the same model behind each other, so that they share their state.
    groups: Vec<Group>,
    things: usize,
    lamps: usize,
    /// First, count, middle and radius.
    lights: Vec<(u32, u32, V3, f32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Drawings.
    pub groups: usize,
    pub things: usize,
    pub triangles: usize,
    pub lamps: usize,
}

fn place(bytes: &[u8]) -> Option<V3> {
    let [x, y, z] = [0, 2, 4].map(|at| bytes.get(at..at + 2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]]))));
    Some(v3(x? / 4.0, y? / 8.0, z? / 4.0))
}

/// Middle and radius of a ball around places.
fn ball(places: impl Iterator<Item = V3> + Clone) -> (V3, f32) {
    let [low, high] = places.clone().fold([v3(1e9, 1e9, 1e9), v3(-1e9, -1e9, -1e9)], |[l, h], p| {
        [v3(l.x.min(p.x), l.y.min(p.y), l.z.min(p.z)), v3(h.x.max(p.x), h.y.max(p.y), h.z.max(p.z))]
    });
    let middle = (low + high) * 0.5;
    (middle, places.fold(0.0f32, |r, p| r.max((p - middle).length())))
}

impl Things {
    /// Each: a part of the file and where it begins. `None`: damaged.
    pub(super) fn read(models: (&[u8], usize), things: (&[u8], usize), lamps: (&[u8], usize)) -> Option<Self> {
        let mut out = Self::default();
        let (bytes, start) = models;
        let count = if bytes.is_empty() { 0 } else { word(bytes, 0)? as usize };
        let mut at = 4;
        for _ in 0..Some(count).filter(|c| *c <= MOST_MODELS)? {
            let [corners, triangles, building] = [0, 4, 8].map(|o| word(bytes, at + o));
            let (corners, triangles) = (corners? as usize, triangles? as usize);
            if corners > 65536 || triangles > 1 << 16 {
                return None;
            }
            let indices = at + 12 + corners * CORNER;
            let own = bytes.get(indices..indices + triangles * 6)?;
            if own.as_chunks::<2>().0.iter().any(|c| usize::from(u16::from_le_bytes(*c)) >= corners) {
                return None;
            }
            out.models.push(Model { corners: start + at + 12, indices: start + indices, count: triangles as u32 * 3, building: building? == 1, leaves: building? == 2 });
            at = indices + triangles * 6;
        }
        let (bytes, start) = things;
        let count = if bytes.is_empty() { 0 } else { word(bytes, 0)? as usize };
        let (heads, all) = match count {
            0 => (&[][..], &[][..]),
            // More of them than there are bytes: damaged.
            1..=MOST_GROUPS => bytes.get(4..)?.split_at_checked(count * GROUP)?,
            _ => return None,
        };
        let all = all.as_chunks::<THING>().0;
        out.things = start + 4 + count * GROUP;
        for g in heads.as_chunks::<GROUP>().0 {
            let [models, change, end, first, count] = [0, 4, 8, 12, 16].map(|o| word(g, o).unwrap_or(0));
            let (near, far) = (models as u16, (models >> 16) as u16);
            let known = |m: u16| usize::from(m) < out.models.len();
            let own = all.get(first as usize..(first as usize).checked_add(count as usize)?)?;
            if !known(near) || (far != NONE && !known(far)) || own.is_empty() || own.len() > MOST_THINGS {
                return None;
            }
            let (middle, radius) = ball(own.iter().map(|t| place(t).unwrap_or(V3::ZERO)));
            let metres = |bits: u32| Some(f32::from_bits(bits)).filter(|v| (0.0..=1e6).contains(v));
            out.groups.push(Group { near, far, change: metres(change)?, end: metres(end)?, first, count, middle, radius });
        }
        out.groups.sort_by(|a, b| (a.near, a.far).cmp(&(b.near, b.far)).then(a.end.total_cmp(&b.end)));
        let (bytes, start) = lamps;
        let count = if bytes.is_empty() { 0 } else { word(bytes, 0)? as usize };
        out.lamps = start + 4;
        let all = bytes.get(4..4 + Some(count).filter(|c| *c <= MOST_THINGS)? * LAMP).unwrap_or(&[]).as_chunks::<LAMP>().0;
        if all.len() != count {
            return None;
        }
        for (i, some) in all.chunks(LAMPS).enumerate() {
            let (middle, radius) = ball(some.iter().map(|l| place(l).unwrap_or(V3::ZERO)));
            out.lights.push(((i * LAMPS) as u32, some.len() as u32, middle, radius));
        }
        Some(out)
    }

    /// What `camera` sees, when the file lies at `address`. `quad`: two triangles for a lamp.
    pub(super) fn see(&self, camera: &Camera, address: u32, with_lamps: bool, quad: u32, solid: &mut Vec<Item>, lights: &mut Vec<Item>) -> Seen {
        let mut seen = Seen::default();
        let instances = address + self.things as u32;
        // First all near ones of a model, then all far ones: neighbours in the list share their state.
        for far in [false, true] {
            for g in &self.groups {
                let away = ((g.middle - camera.place.at).length() - g.radius).max(0.0);
                if away > g.end || (g.far != NONE && away > g.change) != far || !camera.sees(g.middle, g.radius + REACH) {
                    continue;
                }
                let m = self.models[usize::from(if far { g.far } else { g.near })];
                let [x, y, z] = if m.building { BUILDING } else { OTHER };
                (seen.things, seen.triangles) = (seen.things + g.count as usize, seen.triangles + (g.count * m.count / 3) as usize);
                // What follows right behind the last ones and looks the same is one drawing with them.
                if let Some(Item { first, unit, count: Count::Indexed { indices, instances, .. }, .. }) = solid.last_mut()
                    && (*indices, unit[3], *first + *instances) == (address + m.indices as u32, g.end.max(1.0), g.first)
                {
                    *instances += g.count;
                    continue;
                }
                solid.push(Item {
                    corners: address + m.corners as u32, instances, first: g.first, unit: [x, y, z, g.end.max(1.0)], in_mirror: m.building,
                    count: Count::Indexed { indices: address + m.indices as u32, corners: m.count, base: 0, instances: g.count },
                    ..Item::full(if m.building { Name::Building } else if m.leaves { Name::Leaves } else { Name::Plant })
                });
                seen.groups += 1;
            }
        }
        for &(first, count, ..) in self.lights.iter().filter(|l| with_lamps && camera.sees(l.2, l.3 + 30.0)) {
            lights.push(Item { corners: quad, instances: address + self.lamps as u32, first, count: Count::Plain { corners: 6, instances: count }, in_mirror: true, ..Item::full(Name::Lamp) });
            seen.lamps += count as usize;
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> [Vec<u8>; 3] {
        let model = |building: u32| {
            let mut m = [3u32, 1, building].map(u32::to_le_bytes).concat();
            m.extend(vec![0; 3 * CORNER]);
            m.extend([0u16, 1, 2].map(u16::to_le_bytes).concat());
            m
        };
        let models = [2u32.to_le_bytes().to_vec(), model(1), model(2)].concat();
        let group = |near: u16, far: u16, change: f32, first: u32, count: u32| {
            [&near.to_le_bytes()[..], &far.to_le_bytes(), &change.to_le_bytes(), &2000f32.to_le_bytes(), &first.to_le_bytes(), &count.to_le_bytes()].concat()
        };
        let thing = |x: i16, z: i16| [[x * 4, 80, z * 4, 0].map(i16::to_le_bytes).concat(), vec![20; 8]].concat();
        let things = [2u32.to_le_bytes().to_vec(), group(1, 0, 110.0, 0, 2), group(0, NONE, 0.0, 2, 1), thing(0, -500), thing(20, -520), thing(0, -900)].concat();
        let lamps = [1u32.to_le_bytes().to_vec(), [0i16, 80, -400].map(i16::to_le_bytes).concat(), vec![9; 6]].concat();
        [models, things, lamps]
    }

    fn read([m, t, l]: &[Vec<u8>; 3]) -> Option<Things> {
        Things::read((m, 4096), (t, 8192), (l, 12288))
    }

    #[test]
    fn groups_are_seen_by_place_and_distance() {
        let things = read(&files()).unwrap();
        let look = |from: V3, to: V3| {
            let (mut solid, mut lights) = (Vec::new(), Vec::new());
            let seen = things.see(&Camera::looking(from, to, 0.8, 0.5), 0x3000_0000, true, 0, &mut solid, &mut lights);
            (seen, solid)
        };
        let (seen, solid) = look(v3(0.0, 20.0, 0.0), v3(0.0, 10.0, -500.0));
        assert_eq!((seen.groups, seen.things, seen.lamps), (2, 3, 1));
        // The plants are far: the other model, which here is the building's.
        assert!(solid.iter().any(|i| i.first == 0 && i.name == Name::Building) && solid.iter().all(|i| i.instances == 0x3000_0000 + 8192 + 4 + 40));
        assert_eq!(look(v3(0.0, 20.0, 0.0), v3(0.0, 10.0, 500.0)).0.groups, 0);
        assert!(look(v3(0.0, 20.0, -440.0), v3(0.0, 10.0, -900.0)).1.iter().any(|i| i.name == Name::Leaves));
        assert_eq!(look(v3(0.0, 20.0, 5000.0), v3(0.0, 10.0, 0.0)).0.groups, 0);
    }

    #[test]
    fn neighbours_that_look_the_same_are_one_drawing() {
        let [models, mut things, lamps] = files();
        // The second group now has the model the first one shows from afar, the same end, and its thing lies right behind.
        things[4 + GROUP..4 + GROUP + 4].copy_from_slice(&[1, 0, 0, 0]);
        let t = Things::read((&models, 4096), (&things, 8192), (&lamps, 12288)).unwrap();
        let (mut solid, mut lights) = (Vec::new(), Vec::new());
        let seen = t.see(&Camera::looking(v3(0.0, 20.0, 0.0), v3(0.0, 10.0, -500.0), 0.8, 0.5), 0, false, 0, &mut solid, &mut lights);
        assert_eq!((seen.groups, seen.things, solid.len()), (1, 3, 1));
        assert!(matches!(solid[0].count, Count::Indexed { instances: 3, .. }));
    }

    #[test]
    fn a_damaged_file_never_panics_and_points_nowhere_else() {
        let good = files();
        for which in 0..3 {
            for at in 0..good[which].len() {
                for with in [0, 1, 0x7F, 0x80, 0xFF] {
                    let mut bad = good.clone();
                    bad[which][at] = with;
                    let Some(t) = read(&bad) else { continue };
                    let count = (bad[1].len() - (t.things - 8192)) / THING;
                    assert!(t.groups.iter().all(|g| (g.first + g.count) as usize <= count && usize::from(g.near) < t.models.len()));
                    assert!(t.models.iter().all(|m| m.indices - 4096 + m.count as usize * 2 <= bad[0].len()));
                    let mut out = (Vec::new(), Vec::new());
                    t.see(&Camera::looking(V3::ZERO, v3(0.0, 0.0, -9.0), 0.8, 0.5), 0, true, 0, &mut out.0, &mut out.1);
                }
                let mut short = good.clone();
                short[which].truncate(at);
                let _ = read(&short);
            }
        }
    }
}
