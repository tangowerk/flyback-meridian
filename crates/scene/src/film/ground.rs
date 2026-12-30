//! The ground: squares of 32 x 32 cells, small ones near the eye and larger ones far away, made of the heights when they are needed and kept as long as there is room.
//! One more row on each side hangs down, so that there is no gap between squares of different size.

use super::data::SIDE;
use super::program::Name;
use super::stage::{Count, Item, Land};
use crate::math::{Camera, V3, v3};
use alloc::vec::Vec;

/// Metres between two heights.
const CELL: usize = 8;
const CELLS: usize = 32;
/// The land's side in metres, and that of a square of the finest level.
const WIDE: usize = SIDE * CELL;
const SQUARE: usize = CELLS * CELL;
/// Sizes there are, each twice as wide as the one before.
const LEVELS: usize = 4;
/// Corners along a side, with the rows that hang down.
const ROW: usize = CELLS + 3;
const CORNERS: usize = ROW * ROW;
pub const INDICES: usize = (ROW - 1) * (ROW - 1) * 6;
/// Bytes of a square's corners.
pub const SLOT: usize = (CORNERS * 8).next_multiple_of(64);
/// Of the finest squares there are so many along a side.
const ACROSS: usize = SIDE / CELLS;
/// A square is divided when it is nearer than so many times its own side.
const DIVIDE: f32 = 1.25;
/// The same at night, when nobody sees it.
const DARK: f32 = DIVIDE * 0.62;
/// Pictures that the chip may still be drawing while the next one is written.
const DRAWING: u32 = 2;

/// 16 bit indices, the same for all squares.
pub fn indices() -> Vec<u8> {
    let mut out = Vec::with_capacity(INDICES * 2);
    for z in 0..ROW - 1 {
        for x in 0..ROW - 1 {
            let [a, b] = [z * ROW + x, (z + 1) * ROW + x];
            // Counterclockwise from above; z is to the south.
            [a, b, b + 1, a, b + 1, a + 1].iter().for_each(|i| out.extend((*i as u16).to_le_bytes()));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Square {
    level: usize,
    x: usize,
    z: usize,
}

impl Square {
    fn side(&self) -> usize {
        SQUARE << self.level
    }

    /// Its corner in the north-west, in metres.
    fn corner(&self) -> [f32; 2] {
        [self.x, self.z].map(|i| (i * self.side()) as f32 - (WIDE / 2) as f32)
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    square: Square,
    used: u32,
}

/// What is to be drawn of the land in a picture, near squares first.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub items: Vec<Item>,
    /// Squares that had to be made for it, and those there was no room for.
    pub made: usize,
    pub missing: usize,
}

pub struct Ground {
    /// Lowest and highest of each of the finest squares, then of the larger ones, in 1/8 m.
    bounds: [Vec<[i16; 2]>; LEVELS],
    slots: Vec<Option<Slot>>,
    picture: u32,
}

/// One height; behind the edge it goes on as at the edge.
fn height(heights: &[u8], x: usize, z: usize) -> i16 {
    let at = (z.min(SIDE - 1) * SIDE + x.min(SIDE - 1)) * 2;
    heights.get(at..at + 2).map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
}

impl Ground {
    /// `heights`: as the data file has them; `slots`: how many squares there is room for.
    pub fn new(heights: &[u8], slots: usize) -> Self {
        let mut bounds: [Vec<[i16; 2]>; LEVELS] = Default::default();
        for i in 0..ACROSS * ACROSS {
            let (x, z) = (i % ACROSS * CELLS, i / ACROSS * CELLS);
            let own = (0..=CELLS).flat_map(|dz| (0..=CELLS).map(move |dx| (x + dx, z + dz))).map(|(x, z)| height(heights, x, z));
            bounds[0].push(own.fold([i16::MAX, i16::MIN], |[low, high], h| [low.min(h), high.max(h)]));
        }
        for level in 1..LEVELS {
            let (across, below) = (ACROSS >> level, ACROSS >> (level - 1));
            let next = (0..across * across).map(|i| {
                let at = i / across * 2 * below + i % across * 2;
                [at, at + 1, at + below, at + below + 1].iter().map(|&j| bounds[level - 1][j]).fold([i16::MAX, i16::MIN], |[l, h], [a, b]| [l.min(a), h.max(b)])
            }).collect();
            bounds[level] = next;
        }
        Self { bounds, slots: (0..slots).map(|_| None).collect(), picture: 0 }
    }

    /// The nearest and the farthest height of a square, and the middle and radius of a ball around it.
    fn ball(&self, s: Square) -> (V3, f32, [f32; 2]) {
        let [low, high] = self.bounds[s.level][s.z * (ACROSS >> s.level) + s.x].map(|h| f32::from(h) / 8.0);
        let ([x, z], half, tall) = (s.corner(), s.side() as f32 / 2.0, (high - low) / 2.0);
        (v3(x + half, (low + high) / 2.0, z + half), libm::sqrtf(2.0 * half * half + tall * tall), [low, high])
    }

    /// Metres from a point to the box around a square.
    fn far(&self, s: Square, from: V3) -> f32 {
        let (middle, _, [low, high]) = self.ball(s);
        let half = s.side() as f32 / 2.0;
        let out = |d: f32, half: f32| (libm::fabsf(d) - half).max(0.0);
        v3(out(from.x - middle.x, half), out(from.y - middle.y, (high - low) / 2.0), out(from.z - middle.z, half)).length()
    }

    /// What `camera` sees. New squares are written to `memory`, the slots, which the chip sees at `address`; `indices`: where those are. `land`: as for the shot, but
    /// `near` 0 if there are no near materials.
    pub fn see(&mut self, camera: &Camera, heights: &[u8], land: &Land, memory: &mut [u8], address: u32, indices: u32) -> Seen {
        self.picture = self.picture.wrapping_add(1);
        let eye = camera.place.at;
        let mut found: Vec<(f32, Square)> = Vec::new();
        let top = LEVELS - 1;
        let mut open: Vec<Square> = (0..(ACROSS >> top) * (ACROSS >> top)).map(|i| Square { level: top, x: i % (ACROSS >> top), z: i / (ACROSS >> top) }).collect();
        while let Some(s) = open.pop() {
            let (middle, radius, [_, high]) = self.ball(s);
            // Deep under the sea there is nothing to see.
            if high < -1.0 || !camera.sees(middle, radius) {
                continue;
            }
            let far = self.far(s, eye);
            if s.level > 0 && far < if land.dark { DARK } else { DIVIDE } * s.side() as f32 {
                open.extend((0..4).map(|i| Square { level: s.level - 1, x: s.x * 2 + i % 2, z: s.z * 2 + i / 2 }));
            } else {
                found.push((far, s));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Seen::default();
        for (far, s) in found {
            let Some((slot, new)) = self.slot(s) else {
                out.missing += 1;
                continue;
            };
            if new {
                let Some(to) = memory.get_mut(slot * SLOT..(slot + 1) * SLOT) else {
                    self.slots[slot] = None;
                    out.missing += 1;
                    continue;
                };
                write(to, heights, s);
                out.made += 1;
            }
            out.items.push(Item {
                corners: address + (slot * SLOT) as u32, count: Count::Indexed { indices, corners: INDICES as u32, base: 0, instances: 1 }, in_mirror: true,
                ..Item::full(name(s, land, far < land.near))
            });
        }
        out
    }

    /// Where a square lies, or may lie from now on: then `true`.
    fn slot(&mut self, square: Square) -> Option<(usize, bool)> {
        let now = self.picture;
        if let Some(i) = self.slots.iter().position(|s| s.is_some_and(|s| s.square == square)) {
            self.slots[i] = Some(Slot { square, used: now });
            return Some((i, false));
        }
        // An empty one, or the one that wasn't needed for the longest time.
        let age = |s: &Option<Slot>| s.map_or(u32::MAX, |s| now.wrapping_sub(s.used));
        let (i, oldest) = self.slots.iter().map(age).enumerate().max_by_key(|(_, a)| *a)?;
        if oldest <= DRAWING {
            return None;
        }
        self.slots[i] = Some(Slot { square, used: now });
        Some((i, true))
    }
}

/// Which program a square needs: with near materials or without, with the finer picture, or at its edge with both.
fn name(s: Square, land: &Land, near: bool) -> Name {
    let ([x, z], side, [fx, fz, wide]) = (s.corner(), s.side() as f32, land.fine);
    let edge = SQUARE as f32;
    let within = |by: f32| x >= fx + by && z >= fz + by && x + side <= fx + wide - by && z + side <= fz + wide - by;
    let touches = wide > 0.0 && x < fx + wide && x + side > fx && z < fz + wide && z + side > fz;
    match (near, touches, touches && within(edge)) {
        (false, false, _) => Name::Far,
        (false, _, true) => Name::FarFine,
        (false, ..) => Name::FarEdge,
        (true, false, _) => Name::Near,
        (true, _, true) => Name::NearFine,
        (true, ..) => Name::NearEdge,
    }
}

/// Corners of a square: x, y in 1/8 m, z, 1.
fn write(to: &mut [u8], heights: &[u8], s: Square) {
    let step = 1 << s.level;
    let [left, top] = s.corner();
    // As deep as the ground can differ between two sizes of squares.
    let hang = (step * CELL * 8) as i16;
    for (i, corner) in to.as_chunks_mut::<8>().0.iter_mut().take(CORNERS).enumerate() {
        let [cx, cz] = [i % ROW, i / ROW].map(|c| c.saturating_sub(1).min(CELLS));
        let outer = [i % ROW, i / ROW].iter().any(|&c| c == 0 || c == ROW - 1);
        let h = height(heights, (s.x * CELLS + cx) * step, (s.z * CELLS + cz) * step);
        let place = [left as i16 + (cx * step * CELL) as i16, if outer { h.saturating_sub(hang) } else { h }, top as i16 + (cz * step * CELL) as i16, 1];
        corner.as_chunks_mut::<2>().0.iter_mut().zip(place).for_each(|(o, v)| *o = v.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hills, with sea in the west.
    fn heights() -> Vec<u8> {
        (0..SIDE * SIDE).flat_map(|i| {
            let (x, z) = ((i % SIDE) as f32, (i / SIDE) as f32);
            let h = (x - 600.0) * 0.6 + 200.0 * libm::sinf(x * 0.02) * libm::cosf(z * 0.017);
            ((h.clamp(-90.0, 3000.0) * 8.0) as i16).to_le_bytes()
        }).collect()
    }

    fn look(from: V3, to: V3) -> Camera {
        Camera::looking(from, to, 0.75, 0.5)
    }

    #[test]
    fn squares_cover_what_is_seen_once() {
        let heights = heights();
        let mut ground = Ground::new(&heights, 400);
        let mut memory = vec![0; 400 * SLOT];
        for (from, to) in [(v3(-5000.0, 300.0, 0.0), v3(0.0, 200.0, 0.0)), (v3(2000.0, 1800.0, 900.0), v3(8000.0, 900.0, -3000.0)), (v3(0.0, 420.0, 0.0), v3(-3000.0, 0.0, 2000.0))] {
            let seen = ground.see(&look(from, to), &heights, &Land::default(), &mut memory, 0, 0);
            let triangles = seen.items.len() * INDICES / 3;
            assert!(seen.missing == 0 && triangles <= 100_000, "{triangles} triangles, {} missing", seen.missing);
            let mut squares: Vec<Square> = ground.slots.iter().flatten().filter(|s| s.used == ground.picture).map(|s| s.square).collect();
            assert_eq!(squares.len(), seen.items.len());
            squares.sort_by_key(|s| s.level);
            for (i, a) in squares.iter().enumerate() {
                assert!(squares[i + 1..].iter().all(|b| (a.x >> (b.level - a.level), a.z >> (b.level - a.level)) != (b.x, b.z)), "one lies in another");
            }
        }
    }

    #[test]
    fn squares_are_kept_and_never_taken_from_a_picture_that_is_drawn() {
        let heights = heights();
        let mut ground = Ground::new(&heights, 400);
        let mut memory = vec![0; 400 * SLOT];
        let camera = look(v3(0.0, 500.0, 0.0), v3(4000.0, 300.0, 0.0));
        let first = ground.see(&camera, &heights, &Land::default(), &mut memory, 0, 0);
        let again = ground.see(&camera, &heights, &Land::default(), &mut memory, 0, 0);
        assert!(first.made == first.items.len() && again.made == 0 && again.items.len() == first.items.len());
        // Room for only a few: the others are missing, and nothing is written twice.
        let mut small = Ground::new(&heights, 5);
        let seen = small.see(&camera, &heights, &Land::default(), &mut memory, 0, 0);
        assert!(seen.items.len() == 5 && seen.missing == first.items.len() - 5);
        let back = small.see(&look(v3(0.0, 500.0, 0.0), v3(-4000.0, 300.0, 0.0)), &heights, &Land::default(), &mut memory, 0, 0);
        assert_eq!(back.made, 0);
    }

    #[test]
    fn neighbours_meet_and_edges_hang_down() {
        let heights = heights();
        let [mut a, mut b] = [vec![0; SLOT], vec![0; SLOT]];
        write(&mut a, &heights, Square { level: 1, x: 20, z: 9 });
        write(&mut b, &heights, Square { level: 1, x: 21, z: 9 });
        let corner = |m: &[u8], x: usize, z: usize| -> [i16; 4] { core::array::from_fn(|i| i16::from_le_bytes([m[(z * ROW + x) * 8 + i * 2], m[(z * ROW + x) * 8 + i * 2 + 1]])) };
        for z in 1..=CELLS + 1 {
            assert_eq!(corner(&a, CELLS + 1, z), corner(&b, 1, z));
            assert!(corner(&a, CELLS + 2, z)[1] < corner(&a, CELLS + 1, z)[1]);
        }
        assert!(indices().as_chunks::<2>().0.iter().all(|i| usize::from(u16::from_le_bytes(*i)) < CORNERS) && indices().len() == INDICES * 2);
    }

    #[test]
    fn each_square_gets_its_program() {
        let land = Land { fine: [0.0, -2048.0, 4096.0], ..Land::default() };
        let at = |x: i32, z: i32| Square { level: 0, x: (x / 256 + 32) as usize, z: (z / 256 + 32) as usize };
        assert_eq!([(-512, 0), (0, 0), (256, 0), (1024, -2048), (4096, 0)].map(|(x, z)| name(at(x, z), &land, false)), [Name::Far, Name::FarEdge, Name::FarFine, Name::FarEdge, Name::Far]);
        assert_eq!(name(at(1024, 0), &land, true), Name::NearFine);
        assert_eq!(name(at(1024, 0), &Land::default(), true), Name::Near);
    }
}
