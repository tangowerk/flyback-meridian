//! The film's data file (tools/scene/film/pack.py says what is in it). It comes from a card or a disk, so no number in it is believed: what is too large, lies elsewhere or
//! would let the chip read behind the end is refused. What the chip then makes of the pixels can only look wrong.

use super::program::Texture;
use super::things::Things;
use super::words::{self, Line};
use crate::math::{Place, V3, v3};
use alloc::vec::Vec;
use core::ops::Range;

const MAGIC: &[u8] = b"LBFILM01";
const HEAD: usize = 16;
const ENTRY: usize = 48;
const PAGE: usize = 4096;
/// Entries there may be.
const MOST: usize = 64;
const HEIGHTS: u32 = 100;
const SHIP: u32 = 101;
const SCENE: u32 = 102;
const MUSIC: u32 = 103;
const LAND: u32 = 104;
const MODELS: u32 = 105;
const THINGS: u32 = 106;
const LAMPS: u32 = 107;
const WORDS: u32 = 108;
/// Heights along each side of the land.
pub const SIDE: usize = 2048;
/// Bytes of a corner of a mesh.
pub const CORNER: usize = 24;
const PARTS: usize = 16;

/// What a part of the ship does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Body,
    Door,
    Leg,
    Engine,
    /// All of it from far away.
    Far,
}

/// Of a mesh: where its corners and its indices are in the file, and how many indices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    /// Around which point and axis it turns, and by how many degrees while it flies and when it stands.
    turn: [f32; 8],
    pub corners: usize,
    pub indices: usize,
    pub count: usize,
}

/// Where things are in the file, in bytes from its beginning.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    textures: [Option<([u8; 24], usize)>; Texture::ALL.len()],
    /// `SIDE` * `SIDE` of them, i16, 1/8 m.
    pub heights: usize,
    pub ship: Vec<Part>,
    /// Of the scene file and the music: from where to where; empty if there is none.
    pub scene: Range<usize>,
    pub music: Range<usize>,
    /// 1 / metres of the near materials, corner and side of the finer picture; to the sun, its light, that of the sky, and the same for the moon and the night.
    pub land: [f32; 25],
    pub things: Things,
    pub(super) words: Vec<Line>,
}

pub(super) fn word(file: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?))
}

fn bits(state: &[u8; 24], start: usize, size: usize) -> usize {
    (0..size).map(|i| usize::from(state[(start + i) / 8] >> ((start + i) % 8) & 1) << i).sum()
}

/// Whether what the state describes ends within `after` bytes from its largest level, and the smaller ones, which lie before it, within `before`.
fn fits(state: &[u8; 24], before: usize, after: usize) -> bool {
    let [width, height, format, levels, base] = [(58, 14), (72, 14), (100, 7), (120, 4), (124, 4)].map(|(a, n)| bits(state, a, n));
    // Pixels of a block of 256 bytes: bytes for each pixel or block of ASTC, by "Texture Data Formats".
    let (across, down, pixels) = match format {
        0 => (16, 16, [1, 1]),
        2 => (16, 8, [1, 1]),
        18 => (8, 4, [1, 1]),
        66 => (4, 4, [5, 5]),
        68 => (4, 4, [6, 6]),
        71 => (4, 4, [8, 8]),
        _ => return false,
    };
    // The cube is six layers, each as far from the last as its stride says.
    let layers = if bits(state, 86, 14) > 1 { 6 } else { 1 };
    let stride = bits(state, 32, 26) * 64;
    let across = width.div_ceil(pixels[0]).div_ceil(across).next_multiple_of(4);
    let down = height.div_ceil(pixels[1]).div_ceil(down) + bits(state, 128, 4);
    let layer = across * down * 256;
    let smaller = if levels == 0 { 0 } else { layer / 4 };
    let side = width.max(height);
    (1..=4096).contains(&width) && (1..=4096).contains(&height) && base == 0 && levels <= side.ilog2() as usize && smaller <= before + PAGE && stride * (layers - 1) + layer <= after
}

impl Part {
    /// Where it is in the world: `legs` from 0, flying, to 1, all out. The doors open first.
    pub fn place(&self, ship: &Place, legs: f32) -> Place {
        let [px, py, pz, ax, ay, az, flying, landed] = self.turn;
        let (pivot, axis) = (v3(px, py, pz), v3(ax, ay, az));
        if axis.length() < 0.5 {
            return *ship;
        }
        let k = (legs * 2.0 - if self.kind == Kind::Leg { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let (axis, angle) = (axis.unit(), (flying + (landed - flying) * k).to_radians());
        let (s, c) = (libm::sinf(angle), libm::cosf(angle));
        let turned = |v: V3| v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c));
        let [x, y, z] = [v3(1.0, 0.0, 0.0), V3::UP, v3(0.0, 0.0, 1.0)].map(|v| ship.turn(turned(v)));
        Place { x, y, z, at: ship.point(pivot - turned(pivot)) }
    }
}

impl Data {
    /// `None`: not such a file, or a damaged one.
    pub fn read(file: &[u8]) -> Option<Self> {
        let count = word(file, 8)? as usize;
        if !file.starts_with(MAGIC) || count > MOST {
            return None;
        }
        let mut out = Self { textures: [None; Texture::ALL.len()], heights: 0, ship: Vec::new(), scene: 0..0, music: 0..0, land: [0.0; 25], things: Things::default(), words: Vec::new() };
        let mut found: [Range<usize>; 3] = [0..0, 0..0, 0..0];
        for i in 0..count {
            let entry = file.get(HEAD + i * ENTRY..HEAD + (i + 1) * ENTRY)?;
            let [number, first, size, level] = [0, 4, 8, 12].map(|at| word(entry, at).unwrap_or(0));
            let (first, size, level) = (first as usize, size as usize, level as usize);
            let content = file.get(first..first.checked_add(size)?)?;
            if !first.is_multiple_of(PAGE) || first == 0 {
                return None;
            }
            match number {
                HEIGHTS if size == SIDE * SIDE * 2 => out.heights = first,
                SHIP => out.ship = parts(content, first)?,
                MODELS | THINGS | LAMPS => found[(number - MODELS) as usize] = first..first + size,
                SCENE => out.scene = first..first + size,
                MUSIC => out.music = first..first + size,
                WORDS => out.words = words::read(content)?,
                LAND => {
                    for (to, bytes) in out.land.iter_mut().zip(content.as_chunks::<4>().0) {
                        *to = Some(f32::from_le_bytes(*bytes)).filter(|v| v.abs() <= 16384.0)?;
                    }
                }
                _ => {
                    let state: [u8; 24] = *entry[16..].first_chunk()?;
                    let to = out.textures.get_mut(number as usize)?;
                    if level > size || !level.is_multiple_of(64) || !fits(&state, level, size - level) {
                        return None;
                    }
                    *to = Some((state, first + level));
                }
            }
        }
        let [models, things, lamps] = found.map(|r| (&file[r.clone()], r.start));
        out.things = Things::read(models, things, lamps)?;
        (out.heights != 0).then_some(out)
    }

    pub fn has(&self, texture: Texture) -> bool {
        self.textures[texture as usize].is_some()
    }

    /// The state of a texture for the chip, when the file lies at `address`.
    pub fn state(&self, texture: Texture, address: u32) -> Option<[u8; 24]> {
        let (mut state, at) = self.textures[texture as usize]?;
        let base = address.checked_add(at as u32)?;
        // The lowest six bits say how it is read.
        let low = state[0] & 63;
        state[..4].copy_from_slice(&base.to_le_bytes());
        state[0] |= low;
        Some(state)
    }
}

/// Bytes about each part before the corners.
const ABOUT: usize = 44;

fn parts(content: &[u8], first: usize) -> Option<Vec<Part>> {
    let count = word(content, 0)? as usize;
    if count > PARTS {
        return None;
    }
    let mut at = (4 + count * ABOUT).next_multiple_of(64);
    let mut out = Vec::new();
    for i in 0..count {
        let [corners, indices, kind] = [4, 8, 12].map(|o| word(content, i * ABOUT + o));
        let kind = *[Kind::Body, Kind::Door, Kind::Leg, Kind::Engine, Kind::Far].get(kind? as usize)?;
        let mut turn = [0.0; 8];
        for (j, to) in turn.iter_mut().enumerate() {
            *to = Some(f32::from_bits(word(content, i * ABOUT + 16 + j * 4)?)).filter(|v| v.abs() <= 1000.0)?;
        }
        let (corners, count) = (corners? as usize, indices? as usize);
        if corners > 65536 || count > 1 << 20 || !count.is_multiple_of(3) {
            return None;
        }
        let part = Part { kind, turn, corners: first + at, indices: first + at + (corners * CORNER).next_multiple_of(64), count };
        let own = content.get(part.indices - first..part.indices - first + count * 2)?;
        // An index behind the last corner would show the chip something else's memory.
        if own.as_chunks::<2>().0.iter().any(|c| usize::from(u16::from_le_bytes(*c)) >= corners) {
            return None;
        }
        out.push(part);
        at = (part.indices - first + count * 2).next_multiple_of(64);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with heights, a ship of one triangle and a table of 128 x 64 half floats.
    fn file() -> Vec<u8> {
        let mut state = 0u128;
        for (start, value) in [(58, 128u128), (72, 64), (86, 1), (100, 18)] {
            state |= value << start;
        }
        let mut ship = vec![0; 64];
        ship[..16].copy_from_slice(&[1u32, 3, 3, 2].map(u32::to_le_bytes).concat());
        // A leg: a quarter turn around x through (0, 1, 0) while it flies.
        ship[16..48].copy_from_slice(&[0.0f32, 1.0, 0.0, 1.0, 0.0, 0.0, 90.0, 0.0].map(f32::to_le_bytes).concat());
        ship.resize(64 + 128, 7);
        ship.extend([0u16, 1, 2].map(u16::to_le_bytes).concat());
        let mut out = MAGIC.to_vec();
        out.extend([3u32, 0].map(u32::to_le_bytes).concat());
        let mut body = Vec::new();
        for (number, content) in [(HEIGHTS, vec![0; SIDE * SIDE * 2]), (SHIP, ship), (Texture::Table as u32, vec![0; 65536])] {
            out.extend([number, (PAGE + body.len()) as u32, content.len() as u32, 0].map(u32::to_le_bytes).concat());
            out.extend(state.to_le_bytes());
            out.extend([0; 16]);
            body.extend(&content);
            body.resize(body.len().next_multiple_of(PAGE), 0);
        }
        out.resize(PAGE, 0);
        out.extend(body);
        out
    }

    #[test]
    fn legs_turn_around_their_axis() {
        let leg = Data::read(&file()).unwrap().ship[0];
        let ship = Place::at(v3(10.0, 20.0, 30.0));
        let foot = v3(0.0, -2.0, 0.0);
        let near = |a: V3, b: V3| (a - b).length() < 1e-3;
        assert!(near(leg.place(&ship, 1.0).point(foot), v3(10.0, 18.0, 30.0)));
        // Three metres below the axis: folded they are three metres before it. While the doors open it hasn't moved.
        for legs in [0.0, 0.5] {
            assert!(near(leg.place(&ship, legs).point(foot), v3(10.0, 21.0, 27.0)), "{:?}", leg.place(&ship, legs).point(foot));
        }
    }

    #[test]
    fn a_good_file_is_read() {
        let data = Data::read(&file()).unwrap();
        assert!(data.has(Texture::Table) && !data.has(Texture::Baked) && data.ship.len() == 1 && data.ship[0].count == 3);
        let state = data.state(Texture::Table, 0x2800_0000).unwrap();
        assert_eq!(u32::from_le_bytes(state[..4].try_into().unwrap()) % 4096, 0);
        assert!(u32::from_le_bytes(state[..4].try_into().unwrap()) > 0x2800_0000);
    }

    #[test]
    fn a_damaged_one_never_panics_and_never_points_outside() {
        let good = file();
        assert!(Data::read(&good[..good.len() - PAGE]).is_none() && Data::read(&good[..20]).is_none() && Data::read(&[]).is_none());
        // Every byte of the head and of the ship's, with some other values.
        let ship = Data::read(&good).unwrap().ship[0];
        for at in (0..HEAD + 3 * ENTRY).chain(ship.corners - 64..ship.corners).chain(ship.indices..ship.indices + 6) {
            for with in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] = with;
                let Some(data) = Data::read(&bad) else { continue };
                assert!(data.heights + SIDE * SIDE * 2 <= bad.len());
                assert!(data.ship.iter().all(|p| p.indices + p.count * 2 <= bad.len() && p.corners < p.indices));
                assert!(data.textures.iter().flatten().all(|(_, at)| *at < bad.len()));
            }
        }
    }

    #[test]
    fn a_texture_larger_than_its_bytes_is_refused() {
        let mut bad = file();
        // Width 4096 instead of 128, in the third entry's state.
        let at = HEAD + 2 * ENTRY + 16;
        let state = u128::from_le_bytes(bad[at..at + 16].try_into().unwrap()) & !(0x3FFF << 58) | 4096 << 58;
        bad[at..at + 16].copy_from_slice(&state.to_le_bytes());
        assert!(Data::read(&bad).is_none());
    }

    /// The real one, if it has been made here: not in the repository.
    #[test]
    fn the_tool_makes_what_is_read() {
        let Ok(file) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/scene/film.bin")) else { return };
        let data = Data::read(&file).expect("a good file");
        assert!([Texture::Baked, Texture::Around, Texture::Table, Texture::Noise, Texture::Waves, Texture::ShipColour].iter().all(|t| data.has(*t)) && !data.ship.is_empty());
    }
}
