//! The film as a kernel uses it: it gets the data file and a room in memory, says where everything goes, and writes what the chip has to do for a picture.

use super::data::{Data, Kind, Part, SIDE};
use super::dust;
use super::night::{self, Moon};
use super::ground::{self, Ground};
use super::pass::Commands;
use super::program::{Name, Texture};
use super::stage::{Count, Item, Land, Mood, Shade, Shot, Stage, Surfaces};
use super::surface::{Format, Surface};
use super::things::Seen;
use crate::list::Writer;
use crate::math::{Camera, Place, V3};
use alloc::vec::Vec;
use core::ops::Range;

const PAGE: usize = 4096;
/// Squares of the ground that are kept.
const SQUARES: usize = 400;
/// For the lists of one picture; there are two, one that is drawn and one that is written.
const PICTURE: usize = 512 << 10;
/// For the lists of tiles: at the start, and what they get when they ask for more.
const LISTS: usize = 6 << 20;
const MORE: usize = 4 << 20;
/// Tiles there are at most, 256 bytes each.
const TILES: usize = 512 << 10;
const STILL: usize = 1024;
/// The chip reads ahead of what it runs.
const BEHIND_CODE: usize = 64;
/// Metres of the sea from the eye to its edge.
const SEA: f32 = 24_000.0;
const SEA_PARTS: usize = 8;

/// Bytes from the beginning of the room.
#[derive(Clone, Copy, Debug, Default)]
struct Plan {
    squares: usize,
    pictures: usize,
    lists: usize,
    tiles: usize,
    end: usize,
}

pub struct Film {
    data: Data,
    ground: Ground,
    code: Vec<[u32; 3]>,
    defaults: u32,
    textures: Vec<u32>,
    surfaces: Surfaces,
    still: Surface,
    plan: Plan,
    /// Addresses of the file and the room, and of what is written once.
    file: u32,
    room: u32,
    indices: u32,
    sea: u32,
    quad: u32,
    stars: u32,
    next: usize,
}

/// One job for the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub commands: Commands,
    pub lists: [u32; 2],
    pub more: [u32; 2],
    pub state: u32,
}

/// What the CPU wrote and the chip has to see: from where in the room, how many bytes.
pub type Written = [(usize, usize); 2];

/// From so many metres on the ship is its simple version.
const FAR: f32 = 260.0;

/// What a moment of the film looks like.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub camera: Camera,
    pub seconds: f32,
    pub mood: Mood,
    pub land: Land,
    pub ship: Option<Place>,
    /// From 0, inside behind their doors, to 1, all out.
    pub legs: f32,
    /// Where the ship lands, and how many seconds ago it did (before that: less than 0).
    pub dust: Option<(V3, f32)>,
    /// Fire around the ship, and clouds that rush past the eye: how much, from 0 to 1.
    pub fire: f32,
    pub rush: f32,
}

impl Moment {
    /// What the scene file starts from: it only says what is different. The light: direction to the sun, its colour, that of the sky.
    pub fn usual(land: Land, (to_sun, sun, sky): (V3, [f32; 3], [f32; 3])) -> Self {
        let mood = Mood {
            to_sun, sun, night: 0.0, sky, air: 0.5, zenith: [0.07, 0.15, 0.36], cloud: 0.9,
            sea: [0.006, 0.022, 0.03], calm: 5.0, glow: [4.0, 10.0, 1000.0, 0.0], windows: 0.0, lamps: 0.0, stars: 0.0, grade: [0.48, 0.45, 1.12, 0.18], tint: [1.0; 3], streaks: 0.12,
            shadows: [0.0, 0.004, 0.012], shown: 1.0, veil: [0.0; 3], six_bits: false,
        };
        let camera = Camera::looking(V3::ZERO, V3 { x: 0.0, y: 0.0, z: -1.0 }, 0.75, 0.5);
        Self { camera, seconds: 0.0, mood, land, ship: None, legs: 0.0, dust: None, fire: 0.0, rush: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub squares: usize,
    pub made: usize,
    pub missing: usize,
    pub triangles: usize,
    pub things: Seen,
}

impl Film {
    /// Bytes of a room for pictures of this size.
    pub fn needs(width: usize, height: usize) -> Option<usize> {
        let surfaces = Surfaces::new(0, width, height)?;
        // Programs, indices and the like are less than 256 KB.
        Some((256 << 10) + surfaces.size + (STILL * STILL * 2) + SQUARES * ground::SLOT + PICTURE * 2 + LISTS + MORE + TILES + 8 * PAGE)
    }

    /// Both addresses are multiples of 4096. All of the room has to leave the CPU's cache afterwards. `None`: a damaged file, or one without what every picture needs, or too
    /// little room.
    pub fn new(file: &[u8], file_address: u32, room: &mut [u8], room_address: u32, [width, height]: [usize; 2]) -> Option<Self> {
        let data = Data::read(file)?;
        if room.len() < Self::needs(width, height)? || ![Texture::Baked, Texture::Table, Texture::Noise, Texture::Waves, Texture::Around].iter().all(|t| data.has(*t)) {
            return None;
        }
        let mut w = Writer { memory: room, base: room_address, at: 0, full: false };
        let defaults = w.here();
        for _ in 0..16 {
            [0.0, 0.0, 0.0, 1.0f32].iter().for_each(|v| w.word(v.to_bits()));
        }
        let code = Name::ALL.iter().map(|name| core::array::from_fn(|shader| {
            let at = w.align(64);
            w.bytes(name.program().code(shader));
            at
        })).collect();
        w.bytes(&[0; BEHIND_CODE]);
        let indices = w.align(64);
        w.bytes(&ground::indices());
        let sea = w.align(64);
        sea_corners().iter().for_each(|v| w.word(v.to_bits()));
        let quad = w.align(64);
        [-1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0f32].iter().for_each(|v| w.word(v.to_bits()));
        let stars = w.align(64);
        (0..night::STARS).for_each(|i| w.bytes(&night::star(i)));
        let textures = Texture::ALL.iter().map(|&t| {
            let at = w.align(32);
            data.state(t, file_address).map_or(0, |state| {
                w.bytes(&state);
                at
            })
        }).collect();
        let surfaces = Surfaces::new(w.align(PAGE), width, height)?;
        w.at += surfaces.size;
        let still = Surface::new(w.align(PAGE), STILL, STILL, Format::Depth16)?;
        w.at += still.size();
        // Nothing stands anywhere yet: as far from the sun as can be.
        let from = (still.address - room_address) as usize;
        let mut plan = Plan { squares: w.at, ..Plan::default() };
        w.at += SQUARES * ground::SLOT;
        for (to, size) in [(&mut plan.pictures, PICTURE * 2), (&mut plan.tiles, TILES), (&mut plan.lists, LISTS + MORE)] {
            w.align(PAGE);
            *to = w.at;
            w.at += size;
        }
        plan.end = w.at;
        if w.full || plan.end > room.len() {
            return None;
        }
        room[from..from + still.size()].fill(0xFF);
        let heights = file.get(data.heights..data.heights + SIDE * SIDE * 2)?;
        Some(Self { ground: Ground::new(heights, SQUARES), data, code, defaults, textures, surfaces, still, plan, file: file_address, room: room_address, indices, sea, quad, stars, next: 0 })
    }

    pub fn data(&self) -> &Data {
        &self.data
    }

    /// What the land's maker says about its pictures; `near`: how far the near materials reach, metres.
    pub fn land(&self, near: f32) -> Land {
        let [a, b, c, d, x, z, side, ..] = self.data.land;
        Land { repeat: [a, b, c, d], near, dark: false, planet: [0.0; 4], fine: [x, z, side] }
    }

    /// The light in which the land was painted: direction to the sun, its colour, that of the sky. `None`: the file doesn't say.
    pub fn light(&self) -> Option<(V3, [f32; 3], [f32; 3])> {
        let three = |at: usize| [self.data.land[at], self.data.land[at + 1], self.data.land[at + 2]];
        let to_sun = V3::from(three(7));
        (to_sun.length() > 0.1).then(|| (to_sun.unit(), three(10), three(13)))
    }

    /// The same for the night; `None`: there is none.
    pub fn moon(&self) -> Option<Moon> {
        let three = |at: usize| [self.data.land[at], self.data.land[at + 1], self.data.land[at + 2]];
        let to = V3::from(three(16));
        (to.length() > 0.1).then(|| Moon { to: to.unit(), light: three(19), sky: three(22) })
    }

    /// Where in the file the heights are, which the CPU reads for each picture.
    pub fn heights(&self) -> Range<usize> {
        self.data.heights..self.data.heights + SIDE * SIDE * 2
    }

    /// Writes a picture. `page` gets it. The room is the one from before, `heights` that part of the file.
    pub fn write(&mut self, heights: &[u8], room: &mut [u8], moment: &Moment, page: Surface) -> Option<(Vec<Task>, Written, Counts)> {
        if heights.len() != SIDE * SIDE * 2 {
            return None;
        }
        let has = |t| self.data.has(t);
        // Without all that near materials need the baked light alone.
        let near = [Texture::Facing, Texture::Mask, Texture::Near0, Texture::Near1, Texture::Near2, Texture::Near3].into_iter().all(has);
        let night = moment.mood.night > 0.0 && has(Texture::BakedNight) && has(Texture::FineNight);
        // Nobody sees what the ground is made of in the dark.
        let land = Land { dark: moment.mood.night >= 1.0, near: if near && !night { moment.land.near } else { 0.0 }, fine: if has(Texture::Fine) { moment.land.fine } else { [0.0; 3] }, ..moment.land };
        let (slots, rest) = room.split_at_mut(self.plan.pictures);
        let squares = self.plan.squares;
        let space = land.planet[3] > 0.0;
        let slots = slots.get_mut(squares..squares + SQUARES * ground::SLOT)?;
        let seen = if space { ground::Seen::default() } else { self.ground.see(&moment.camera, heights, &land, slots, self.room + squares as u32, self.indices) };

        let mut items = Vec::with_capacity(seen.items.len() + 8);
        let mut casts = Vec::new();
        let ship = moment.ship.filter(|_| [Texture::ShipColour, Texture::ShipBump, Texture::ShipStuff, Texture::ShipGlow].into_iter().all(has));
        // From far away nobody sees what turns.
        let has_far = self.data.ship.iter().any(|p| p.kind == Kind::Far);
        let far = has_far && moment.legs == 0.0 && ship.is_some_and(|s| (s.at - moment.camera.place.at).length() > FAR);
        let shown = |p: &&Part| ship.is_some() && (p.kind == Kind::Far) == far && (p.kind != Kind::Leg || moment.legs > 0.5);
        for part in self.data.ship.iter().filter(shown) {
            let [corners, indices] = [part.corners, part.indices].map(|at| self.file + at as u32);
            let count = Count::Indexed { indices, corners: part.count as u32, base: 0, instances: 1 };
            let item = Item { corners, count, place: ship.map_or(Place::HOME, |s| part.place(&s, moment.legs)), in_mirror: true, ..Item::full(Name::Ship) };
            items.push(item);
            casts.push(Item { name: Name::Cast, ..item });
        }
        let mut lights = Vec::new();
        let known = [Texture::Atlas, Texture::Glow, Texture::Facing].into_iter().all(has) && !space;
        let things = if known { self.data.things.see(&moment.camera, self.file, moment.mood.lamps > 0.0, self.quad, &mut items, &mut lights) } else { Default::default() };
        items.extend(seen.items.iter().map(|&i| match i.name {
            Name::Far if night => Item { name: Name::Dusk, ..i },
            Name::FarFine if night => Item { name: Name::DuskFine, ..i },
            Name::FarEdge if night => Item { name: Name::DuskEdge, ..i },
            _ => i,
        }));
        if space {
            items.push(Item { in_mirror: false, ..Item::full(Name::Planet) });
        } else {
            items.push(Item { corners: self.sea, count: Count::Plain { corners: (SEA_PARTS * SEA_PARTS * 6) as u32, instances: 1 }, in_mirror: false, ..Item::full(Name::Water) });
            items.push(Item::full(Name::Sky));
        }
        if moment.mood.stars > 0.0 {
            let count = Count::Plain { corners: 6, instances: night::STARS as u32 };
            items.push(Item { corners: self.quad, instances: self.stars, count, ..Item::full(Name::Star) });
        }
        items.append(&mut lights);

        let which = self.next;
        self.next = 1 - which;
        let from = self.plan.pictures + which * PICTURE;
        let at = which * PICTURE;
        let mut w = Writer { memory: rest.get_mut(at..at + PICTURE)?, base: self.room + from as u32, at: 0, full: false };
        let eye = &moment.camera.place;
        let mut puffs = moment.dust.map_or(Vec::new(), |(place, since)| dust::puffs(place, since, eye.at));
        if let Some(ship) = ship.filter(|_| moment.fire > 0.0) {
            dust::fire(&mut puffs, &ship, moment.seconds, moment.fire);
        }
        if moment.rush > 0.0 {
            dust::rush(&mut puffs, eye, moment.seconds, moment.rush);
        }
        let first = w.align(64);
        puffs.iter().for_each(|p| w.bytes(p));
        let count = Count::Plain { corners: 6, instances: puffs.len() as u32 };
        let smoke = [Item { corners: self.quad, instances: first, count, ..Item::full(Name::Puff) }];
        let lines: Vec<_> = self.data.words.iter().filter(|_| has(Texture::Words)).filter_map(|l| l.shown(moment.seconds, moment.camera.down)).collect();
        let first = w.align(64);
        lines.iter().for_each(|l| w.bytes(l));
        let count = Count::Plain { corners: 6, instances: lines.len() as u32 };
        let words = [Item { corners: self.quad, instances: first, count, ..Item::full(Name::Letter) }];
        let lists = self.room + self.plan.lists as u32;
        let stage = Stage {
            code: &self.code, defaults: self.defaults, textures: &self.textures, surfaces: self.surfaces, still: self.still, lists, room: [TILES, LISTS],
            still_view: Shade { middle: V3::ZERO, wide: 1000.0, before: 2000.0, behind: 2000.0 },
        };
        let shot = Shot {
            camera: moment.camera, seconds: moment.seconds, mood: moment.mood, land, ship: ship.map_or(V3::ZERO, |s| s.at), casts: &casts, items: &items, smoke: if puffs.is_empty() { &[] } else { &smoke }, words: if lines.is_empty() { &[] } else { &words },
        };
        let passes = stage.write(&mut w, &shot, page)?;
        let tasks = passes.into_iter().map(|(commands, _)| Task {
            commands, lists: [lists, LISTS as u32], more: [lists + LISTS as u32, MORE as u32], state: self.room + self.plan.tiles as u32,
        }).collect();
        let ship_triangles: usize = self.data.ship.iter().filter(shown).map(|p| p.count / 3).sum();
        let counts = Counts { squares: seen.items.len(), made: seen.made, missing: seen.missing, triangles: seen.items.len() * ground::INDICES / 3 + ship_triangles + things.triangles, things };
        // Squares are written rarely and lie anywhere among the slots.
        let squares = if seen.made > 0 { (self.plan.squares, SQUARES * ground::SLOT) } else { (0, 0) };
        Some((tasks, [(from, w.at), squares], counts))
    }
}

/// The sea around the eye: finer near by, because what lies between corners far apart gets inexact.
fn sea_corners() -> Vec<f32> {
    let line = |i: usize| {
        let t = i as f32 / SEA_PARTS as f32 * 2.0 - 1.0;
        t * t * t * SEA
    };
    let mut out = Vec::with_capacity(SEA_PARTS * SEA_PARTS * 12);
    for z in 0..SEA_PARTS {
        for x in 0..SEA_PARTS {
            for (dx, dz) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
                out.extend([line(x + dx), line(z + dz)]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v3;

    /// With the real file, if it has been made here.
    #[test]
    fn a_picture_of_the_real_file() {
        let Ok(file) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/scene/film.bin")) else { return };
        let mut room = vec![0; Film::needs(720, 288).unwrap()];
        let mut film = Film::new(&file, 0x2800_0000, &mut room, 0x3000_0000, [720, 288]).expect("a film");
        let mood = Mood {
            to_sun: v3(-0.8, 0.3, -0.52).unit(), sun: [10.0, 5.3, 2.1], night: 0.0, sky: [0.24, 0.33, 0.52], air: 1.0, zenith: [0.1, 0.2, 0.4], cloud: 1.0, sea: [0.01, 0.03, 0.04],
            calm: 9.0, glow: [1.0; 4], windows: 0.0, lamps: 0.0, stars: 0.0, grade: [0.4, 0.3, 1.2, 0.2], tint: [1.0; 3], streaks: 0.1, shadows: [0.0; 3], shown: 1.0, veil: [0.0; 3], six_bits: false,
        };
        let page = Surface::page(0x3E00_0000, 720, 288, 5760);
        for i in 0..4 {
            let ship = Place::at(v3(2535.0, 335.0, 4240.0));
            let camera = Camera::looking(v3(2600.0 + i as f32 * 40.0, 330.0, 4300.0), v3(-900.0, 260.0, 0.0), 0.75, 0.5);
            let (tasks, written, counts) = film.write(&file[film.heights()], &mut room, &Moment { camera, seconds: i as f32, mood, land: Land::default(), ship: Some(ship), legs: 0.0, dust: Some((ship.at, i as f32 - 1.0)), fire: 0.5, rush: 0.5 }, page).expect("a picture");
            assert_eq!(tasks.len(), 13);
            assert!(counts.missing == 0 && counts.squares > 5 && counts.triangles - counts.things.triangles < 150_000, "{counts:?}");
            assert!(written.iter().all(|(from, len)| from + len <= room.len()) && (i == 0 || counts.made < 20), "{counts:?}");
        }
        assert!(Film::new(&file, 0x2800_0000, &mut room[..1 << 20], 0x3000_0000, [720, 288]).is_none());
    }
}
