//! A picture from its passes: which there are, what they share, and which numbers their programs get. What there is to draw comes from the caller as `Item`s.

use super::pass::{Commands, Drawing, Mix, Pass, Shape, Sources, reads, state};
use super::program::{Name, Texture};
use super::surface::{Format, Surface};
use crate::list::Writer;
use crate::math::{Camera, Place, V3};
use alloc::vec::Vec;

/// Light, air and colours of a moment. Colours are linear, red, green, blue.
#[derive(Clone, Copy, Debug)]
pub struct Mood {
    pub to_sun: V3,
    pub sun: [f32; 3],
    /// From 0, day, to 1: which of the baked lights of the land.
    pub night: f32,
    pub sky: [f32; 3],
    /// How much of the air's own light there is, 1 by day.
    pub air: f32,
    pub zenith: [f32; 3],
    pub cloud: f32,
    pub sea: [f32; 3],
    /// Of the waves: more is calmer.
    pub calm: f32,
    /// How bright: the ship's lamps, its engines, up to where the sun has come along the ship (metres from its middle to its tail), windows, all lamps, the stars.
    pub glow: [f32; 4],
    /// Light in the windows of the land.
    pub windows: f32,
    pub lamps: f32,
    pub stars: f32,
    /// Exposure, contrast, saturation, bloom.
    pub grade: [f32; 4],
    pub tint: [f32; 3],
    pub streaks: f32,
    /// Colour in what is dark, and 0 is black, 1 all of the picture.
    pub shadows: [f32; 3],
    pub shown: f32,
    /// Cloud before the eye: how much of it, from 0 to 1, how bright, and how much of the evening is in it.
    pub veil: [f32; 3],
    /// The screen only takes the upper six bits of each colour.
    pub six_bits: bool,
}

/// What some of the drawings need besides the mood.
#[derive(Clone, Copy, Debug, Default)]
pub struct Land {
    /// 1 / metres of the four near materials; from where they end, metres.
    pub repeat: [f32; 4],
    pub near: f32,
    /// In space: middle of the world, and its radius; 0: on the ground.
    pub planet: [f32; 4],
    /// At night: with fewer triangles.
    pub dark: bool,
    /// Corner of the finer picture of the land and its side; 0: there is none.
    pub fine: [f32; 3],
}

/// Something to draw.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub name: Name,
    /// Addresses of corners and instances.
    pub corners: u32,
    pub instances: u32,
    /// Of the instances the first one.
    pub first: u32,
    pub count: Count,
    /// Of what one instance's size counts, in metres; and where things end.
    pub unit: [f32; 4],
    pub place: Place,
    pub in_mirror: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Count {
    Plain { corners: u32, instances: u32 },
    /// 16 bit indices at an address, all of them, and what is added to each.
    Indexed { indices: u32, corners: u32, base: u32, instances: u32 },
}

/// Metres around the ship that its map of shadows shows, and how far its shadow falls.
const SHIP: f32 = 45.0;
const FALLS: f32 = 1600.0;
const SHIP_MAP: usize = 512;
/// Of the bloom: half the size each time.
const LEVELS: usize = 4;
/// Brighter light than this blooms.
const BRIGHT: f32 = 1.1;

/// The surfaces for pictures of one size.
#[derive(Clone, Copy, Debug)]
pub struct Surfaces {
    ship_map: Surface,
    mirror: Surface,
    main: Surface,
    soft: Surface,
    down: [Surface; LEVELS],
    up: [Surface; LEVELS - 1],
    streak: Surface,
    /// Bytes from the first address.
    pub size: usize,
}

impl Surfaces {
    /// `address`: a multiple of 4096.
    pub fn new(address: u32, width: usize, height: usize) -> Option<Self> {
        let mut at = address;
        let mut next = |width, height, format| {
            let s = Surface::new(at, width, height, format)?;
            at += s.size() as u32;
            Some(s)
        };
        let ship_map = next(SHIP_MAP, SHIP_MAP, Format::Depth16)?;
        let mirror = next(width / 2, height / 2, Format::Float11)?;
        let main = next(width, height, Format::Float16)?;
        let soft = next(width / 2, height / 2, Format::Float16)?;
        let mut level = |i: usize| next(width >> (2 + i), height >> (2 + i), Format::Float11);
        let down = [level(0)?, level(1)?, level(2)?, level(3)?];
        let up = [level(0)?, level(1)?, level(2)?];
        let streak = level(0)?;
        Some(Self { ship_map, mirror, main, soft, down, up, streak, size: (at - address) as usize })
    }
}

/// What stays from picture to picture: addresses.
#[derive(Clone, Copy, Debug)]
pub struct Stage<'a> {
    /// For each program its code: fragment, vertex, coordinate shader.
    pub code: &'a [[u32; 3]],
    pub defaults: u32,
    /// The states of the textures that aren't drawn, in the order of `Texture`.
    pub textures: &'a [u32],
    pub surfaces: Surfaces,
    /// The map of all that stands still, drawn once, and what of the world it shows.
    pub still: Surface,
    pub still_view: Shade,
    /// For the lists of the tiles, and how many bytes there are for the tiles' states and for the lists at the start.
    pub lists: u32,
    pub room: [usize; 2],
}

/// Looks along the light: middle, half of its width, and how deep it goes.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    pub middle: V3,
    pub wide: f32,
    pub before: f32,
    pub behind: f32,
}

type Matrix = [f32; 16];

/// Columns behind each other, from rows.
fn matrix(rows: [[f32; 4]; 4]) -> Matrix {
    core::array::from_fn(|i| rows[i % 4][i / 4])
}

impl Shade {
    /// Clip x, y from -1 to 1 and the depth from 0 to 1, more is farther from the sun; `half`: x and y from 0 to 1, to read the map.
    fn matrix(&self, to_sun: V3, half: bool) -> Matrix {
        let sun = Place::along(self.middle, to_sun, 0.0);
        let row = |v: V3, by: f32, add: f32| [v.x * by, v.y * by, v.z * by, add - v.dot(self.middle) * by];
        let (by, add) = if half { (0.5 / self.wide, 0.5) } else { (1.0 / self.wide, 0.0) };
        let deep = self.before + self.behind;
        matrix([row(sun.x, by, add), row(sun.y, by, add), row(sun.z, 1.0 / deep, self.before / deep), [0.0, 0.0, 0.0, 1.0]])
    }
}

/// Numbers of the programs by their names.
struct Numbers(Vec<(&'static str, Matrix)>);

impl Numbers {
    fn set(&mut self, name: &'static str, values: &[f32]) {
        let mut all = [0.0; 16];
        all.iter_mut().zip(values).for_each(|(a, v)| *a = *v);
        match self.0.iter_mut().find(|(n, _)| *n == name) {
            Some((_, to)) => *to = all,
            None => self.0.push((name, all)),
        }
    }

    fn of(&self, name: Name) -> Vec<f32> {
        let mut out = Vec::new();
        for (wanted, count) in name.program().names() {
            let found = self.0.iter().find(|(n, _)| *n == wanted);
            debug_assert!(found.is_some(), "{name:?} wants {wanted}");
            out.extend((0..count).map(|i| found.map_or(0.0, |(_, v)| v[i])));
        }
        out
    }
}

/// Of a program: how it mixes, whether depths count, whether it leaves its own, whether one side is enough.
fn how(name: Name) -> (Mix, bool, bool, bool) {
    match name {
        Name::Lamp | Name::Star => (Mix::Light, true, false, false),
        Name::Puff | Name::Letter => (Mix::Over, false, false, false),
        Name::Sky | Name::Planet | Name::Water => (Mix::Solid, true, name == Name::Water, false),
        Name::Leaves | Name::Cast | Name::Still => (Mix::Solid, true, true, false),
        Name::Down | Name::Up | Name::Streak | Name::Last | Name::Veiled => (Mix::Solid, false, false, false),
        _ => (Mix::Solid, true, true, true),
    }
}

fn shape(item: &Item) -> Shape {
    match item.count {
        Count::Plain { corners, instances } => Shape::Plain { corners, instances, first: item.first },
        Count::Indexed { indices, corners, base, instances } => Shape::Indexed { indices, size: corners * 2, corners, base, instances, first: item.first },
    }
}

struct Writing<'a, 'b> {
    stage: &'a Stage<'a>,
    w: &'a mut Writer<'b>,
    /// States of the surfaces that are drawn and read, by texture.
    drawn: Vec<(Texture, u32)>,
    numbers: Numbers,
}

impl Writing<'_, '_> {
    fn put(&mut self, surface: &Surface) -> u32 {
        let at = self.w.align(32);
        self.w.bytes(&surface.state());
        at
    }

    fn reads(&mut self, texture: Texture, state: u32) {
        self.drawn.retain(|(t, _)| *t != texture);
        self.drawn.push((texture, state));
    }

    fn drawing(&mut self, target: &Surface, item: &Item, mirrored: bool) -> Drawing {
        self.numbers.set("unit", &item.unit);
        let p = &item.place;
        self.numbers.set("put", &matrix([[p.x.x, p.y.x, p.z.x, p.at.x], [p.x.y, p.y.y, p.z.y, p.at.y], [p.x.z, p.y.z, p.z.z, p.at.z], [0.0, 0.0, 0.0, 1.0]]));
        let program = item.name.program();
        let (textures, drawn) = (self.stage.textures, &self.drawn);
        let read = reads(self.w, program, |t| drawn.iter().find(|(d, _)| *d == t).map_or_else(|| textures.get(t as usize).copied().unwrap_or(0), |(_, s)| *s));
        let numbers = self.numbers.of(item.name);
        let from = Sources {
            code: self.stage.code[item.name as usize], defaults: self.stage.defaults, corners: item.corners, instances: item.instances, reads: &read, numbers: &numbers,
        };
        let (mix, deep, leaves, one_side) = how(item.name);
        let shape = shape(item);
        Drawing { state: state(self.w, program, target, &from), flat: program.flat(), cache: program.cache(), mix, deep, leaves, one_side, mirrored, shape }
    }

    fn pass<'i>(&mut self, target: Surface, deep: bool, smooth: bool, mirrored: bool, items: impl Iterator<Item = &'i Item>) -> Commands {
        let mut drawings: Vec<Drawing> = Vec::new();
        let mut before: Option<&Item> = None;
        for item in items {
            // Things of one model differ only in which of them and how many: they share the state.
            let same = item.first != 0 || before.is_some_and(|b| b.first != 0);
            let shared = before.filter(|b| same && (b.name, b.corners, b.instances, b.unit) == (item.name, item.corners, item.instances, item.unit)).and(drawings.last().copied());
            drawings.push(match shared {
                Some(d) => Drawing { shape: shape(item), ..d },
                None => self.drawing(&target, item, mirrored),
            });
            before = Some(item);
        }
        let pass = Pass { target, deep, smooth, drawings: &drawings };
        // Too many tiles for the memory: then there is no picture, instead of one that writes over something else.
        self.w.full |= pass.needs().iter().zip(self.stage.room).any(|(needs, has)| *needs > has);
        pass.write(self.w, self.stage.lists)
    }

    /// One triangle over all of the target.
    fn full(&mut self, target: Surface, name: Name) -> Commands {
        self.pass(target, false, false, false, [Item::full(name)].iter())
    }
}

impl Item {
    pub fn full(name: Name) -> Self {
        Self { name, corners: 0, instances: 0, first: 0, count: Count::Plain { corners: 3, instances: 1 }, unit: [0.0; 4], place: Place::HOME, in_mirror: name == Name::Sky }
    }
}

/// What a picture is made of.
#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    pub camera: Camera,
    pub seconds: f32,
    pub mood: Mood,
    pub land: Land,
    /// Where the ship is, for its shadow, and its corners without anything else.
    pub ship: V3,
    pub casts: &'a [Item],
    /// Near things first; then water, sky, and light over all.
    pub items: &'a [Item],
    pub smoke: &'a [Item],
    /// Lettering, over all.
    pub words: &'a [Item],
}

/// More than any picture has.
pub const PASSES: usize = 16;

impl Stage<'_> {
    /// Writes the picture's passes in their order; whoever runs them waits for each. `None`: the memory is too small.
    pub(crate) fn write(&self, w: &mut Writer, shot: &Shot, page: Surface) -> Option<Vec<(Commands, Surface)>> {
        let s = &self.surfaces;
        let mut out = Vec::with_capacity(PASSES);
        let mut k = Writing { stage: self, w, drawn: Vec::new(), numbers: Numbers(Vec::new()) };
        numbers(&mut k.numbers, shot, &self.still_view);
        for (texture, surface) in [(Texture::NearShadow, &s.ship_map), (Texture::FarShadow, &self.still), (Texture::Mirrored, &s.mirror), (Texture::Soft, &s.soft), (Texture::Streaks, &s.streak)] {
            let state = k.put(surface);
            k.reads(texture, state);
        }
        let main = k.put(&s.main);
        let down = s.down.map(|d| k.put(&d));
        let up = s.up.map(|u| k.put(&u));

        k.numbers.set("onto", &ship_shade(shot.ship).matrix(shot.mood.to_sun, false));
        out.push((k.pass(s.ship_map, true, false, false, shot.casts.iter()), s.ship_map));

        let picture = |k: &mut Writing, target: &Surface, turned: f32| {
            k.numbers.set("turned", &[0.0, turned]);
            k.numbers.set("size", &[1.0 / target.width as f32, 1.0 / target.height as f32, 1.0 / shot.camera.tall]);
        };
        picture(&mut k, &s.mirror, -1.0);
        out.push((k.pass(s.mirror, true, false, true, shot.items.iter().filter(|i| i.in_mirror)), s.mirror));
        picture(&mut k, &s.main, 1.0);
        out.push((k.pass(s.main, true, true, false, shot.items.iter()), s.main));
        k.reads(Texture::Scene, main);
        picture(&mut k, &s.soft, 1.0);
        out.push((k.pass(s.soft, false, false, false, shot.smoke.iter()), s.soft));

        let step = |k: &mut Writing, from: &Surface, by: [f32; 2], more: [f32; 2]| k.numbers.set("step_", &[by[0] / from.width as f32, by[1] / from.height as f32, more[0], more[1]]);
        for i in 0..LEVELS {
            // The first one skips three of four pixels' lines, but reads them between two each.
            step(&mut k, if i == 0 { &s.main } else { &s.down[i - 1] }, [1.0, 1.0], if i == 0 { [BRIGHT, 1.0] } else { [0.0; 2] });
            k.reads(Texture::Scene, if i == 0 { main } else { down[i - 1] });
            out.push((k.full(s.down[i], Name::Down), s.down[i]));
        }
        step(&mut k, &s.down[0], [2.0, 0.0], [0.72, 0.16]);
        k.reads(Texture::Scene, down[0]);
        out.push((k.full(s.streak, Name::Streak), s.streak));
        for i in (0..LEVELS - 1).rev() {
            let (from, at) = if i == LEVELS - 2 { (&s.down[LEVELS - 1], down[LEVELS - 1]) } else { (&s.up[i + 1], up[i + 1]) };
            step(&mut k, from, [1.0, 1.0], [0.9, 0.0]);
            k.reads(Texture::Scene, at);
            k.reads(Texture::Bloom, down[i]);
            out.push((k.full(s.up[i], Name::Up), s.up[i]));
        }
        k.reads(Texture::Scene, main);
        k.reads(Texture::Bloom, up[0]);
        out.push((k.pass(page, false, false, false, [Item::full(if shot.mood.veil[0] > 0.0 { Name::Veiled } else { Name::Last })].iter().chain(shot.words)), page));
        (!k.w.full).then_some(out)
    }

    /// The map of all that stands still: only again when the sun has moved. For the city, which comes with the new land.
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn write_still(&self, w: &mut Writer, to_sun: V3, things: &[Item]) -> Option<Commands> {
        let mut k = Writing { stage: self, w, drawn: Vec::new(), numbers: Numbers(Vec::new()) };
        k.numbers.set("onto", &self.still_view.matrix(to_sun, false));
        let commands = k.pass(self.still, true, false, false, things.iter());
        (!k.w.full).then_some(commands)
    }
}

fn ship_shade(at: V3) -> Shade {
    Shade { middle: at, wide: SHIP, before: SHIP, behind: FALLS }
}

fn numbers(n: &mut Numbers, shot: &Shot, still: &Shade) {
    let (c, m, land) = (&shot.camera, &shot.mood, &shot.land);
    let [x, y, w] = c.rows();
    n.set("view", &matrix([x, y, [0.0, 0.0, 0.0, c.near], w]));
    let p = &c.place;
    let (right, up, back) = (p.x * (c.tall * c.wide), p.y * -c.tall, p.y * (2.0 * c.down * c.tall) - p.z);
    n.set("rays", &[right.x, right.y, right.z, 0.0, up.x, up.y, up.z, 0.0, 0.0, 0.0, 0.0, 0.0, back.x, back.y, back.z, 1.0]);
    n.set("near_map", &ship_shade(shot.ship).matrix(m.to_sun, true));
    n.set("far_map", &still.matrix(m.to_sun, true));
    let four = |[a, b, c]: [f32; 3], d: f32| [a, b, c, d];
    n.set("eye", &[p.at.x, p.at.y, p.at.z, shot.seconds]);
    n.set("to_sun", &[m.to_sun.x, m.to_sun.y, m.to_sun.z, 1.0 / (c.tall * c.wide)]);
    n.set("sun", &four(m.sun, m.night));
    n.set("sky", &four(m.sky, m.air));
    n.set("zenith", &four(m.zenith, m.cloud));
    n.set("deep", &four(m.sea, m.calm));
    n.set("planet", &land.planet);
    n.set("glow", &m.glow);
    n.set("burn", &[m.windows]);
    n.set("lamps", &[m.lamps, m.stars]);
    n.set("grade", &m.grade);
    n.set("tint", &four(m.tint, m.streaks));
    n.set("shadows", &four(m.shadows, m.shown));
    n.set("veil", &four(m.veil, 0.0));
    n.set("grain", &if m.six_bits { [252.0 / 255.0, 4.0 / 255.0, -0.5 / 255.0, 0.0] } else { [1.0, 1.0 / 255.0, -0.5 / 255.0, 0.0] });
    n.set("repeat", &land.repeat);
    n.set("fade", &[2.0 / land.near.max(1.0), land.near]);
    let [fx, fz, side] = land.fine;
    // From one picture to the other within the outermost 200 m.
    n.set("finer", &[fx, fz, 1.0 / side.max(1.0), side / 200.0]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v3;

    fn times(m: &Matrix, p: V3) -> [f32; 4] {
        core::array::from_fn(|r| m[r] * p.x + m[4 + r] * p.y + m[8 + r] * p.z + m[12 + r])
    }

    fn mood() -> Mood {
        Mood {
            to_sun: v3(-0.62, 0.28, 0.73).unit(), sun: [10.0, 5.3, 2.1], night: 0.0, sky: [0.24, 0.33, 0.52], air: 1.0, zenith: [0.1, 0.2, 0.4], cloud: 1.0, sea: [0.01, 0.03, 0.04],
            calm: 9.0, glow: [1.0; 4], windows: 0.0, lamps: 1.0, stars: 0.0, grade: [0.4, 0.3, 1.2, 0.2], tint: [1.0; 3], streaks: 0.1, shadows: [0.0; 3], shown: 1.0, veil: [0.0; 3], six_bits: false,
        }
    }

    #[test]
    fn view_and_rays_belong_together() {
        let mut camera = Camera::looking(v3(100.0, 200.0, 300.0), v3(900.0, 50.0, -400.0), 0.9, 0.5);
        camera.down = 0.25 / 288.0;
        let shot = Shot { camera, seconds: 0.0, mood: mood(), land: Land::default(), ship: V3::ZERO, casts: &[], items: &[], smoke: &[], words: &[] };
        let mut n = Numbers(Vec::new());
        numbers(&mut n, &shot, &Shade { middle: V3::ZERO, wide: 1000.0, before: 1000.0, behind: 1000.0 });
        let get = |name: &str| n.0.iter().find(|(m, _)| *m == name).unwrap().1;
        for (x, y) in [(0.0f32, 0.0f32), (0.7, -0.4), (-0.9, 0.8)] {
            // Along the ray of a point of the picture there is what the picture shows at that point.
            let r = get("rays");
            let ray = v3(r[0] * x + r[4] * y + r[12], r[1] * x + r[5] * y + r[13], r[2] * x + r[6] * y + r[14]);
            let clip = times(&get("view"), camera.place.at + ray * 700.0);
            assert!((clip[0] / clip[3] - x).abs() < 1e-3 && (clip[1] / clip[3] - y).abs() < 1e-3, "{x} {y}: {clip:?}");
            assert_eq!(clip[2], 0.5);
        }
    }

    #[test]
    fn maps_of_shadows_get_deeper_away_from_the_sun() {
        let to_sun = mood().to_sun;
        let shade = ship_shade(v3(500.0, 300.0, -200.0));
        let [draws, looks] = [false, true].map(|half| shade.matrix(to_sun, half));
        let under = shade.middle - to_sun * 900.0;
        for p in [shade.middle, under, shade.middle + v3(20.0, 5.0, -10.0)] {
            let (a, b) = (times(&draws, p), times(&looks, p));
            assert!((a[0] * 0.5 + 0.5 - b[0]).abs() < 1e-4 && (a[1] * 0.5 + 0.5 - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4);
            assert!((0.0..=1.0).contains(&b[2]));
        }
        assert!(times(&looks, under)[2] > times(&looks, shade.middle)[2] + 0.5);
        assert!((times(&looks, under)[0] - 0.5).abs() < 1e-3, "its shadow falls straight away from the sun");
    }

    #[test]
    fn a_picture_has_all_its_passes() {
        let surfaces = Surfaces::new(0x2800_0000, 720, 288).unwrap();
        assert!(surfaces.size < 6 << 20, "{}", surfaces.size);
        let still = Surface::new(0x2900_0000, 1024, 1024, Format::Depth16).unwrap();
        let code: Vec<[u32; 3]> = Name::ALL.iter().map(|_| [0x2A00_0000; 3]).collect();
        let stage = Stage {
            code: &code, defaults: 0x2A00_0000, textures: &[0x2B00_0000; Texture::ALL.len()], surfaces, still, lists: 0x2C00_0000, room: [1 << 20; 2],
            still_view: Shade { middle: V3::ZERO, wide: 2000.0, before: 2000.0, behind: 2000.0 },
        };
        let indexed = Count::Indexed { indices: 0x2D00_0000, corners: 6144, base: 0, instances: 1 };
        // Every program that a scene can have.
        let items: Vec<Item> = Name::ALL.iter().filter(|n| !matches!(n, Name::Puff | Name::Cast | Name::Still | Name::Down | Name::Up | Name::Streak | Name::Last | Name::Veiled | Name::Letter))
            .map(|&name| Item { corners: 0x2E00_0000, instances: 0x2F00_0000, count: indexed, in_mirror: true, ..Item::full(name) }).collect();
        let cast = [Item { count: indexed, ..Item::full(Name::Cast) }];
        let smoke = [Item { count: Count::Plain { corners: 6, instances: 300 }, ..Item::full(Name::Puff) }];
        let words = [Item { count: Count::Plain { corners: 6, instances: 9 }, ..Item::full(Name::Letter) }];
        let camera = Camera::looking(v3(0.0, 100.0, 0.0), v3(900.0, 50.0, 0.0), 0.9, 0.5);
        let shot = Shot { camera, seconds: 3.0, mood: mood(), land: Land::default(), ship: V3::ZERO, casts: &cast, items: &items, smoke: &smoke, words: &words };
        let page = Surface::page(0x3E00_0000, 720, 288, 5760);
        let mut memory = vec![0; 1 << 20];
        let mut w = Writer { memory: &mut memory, base: 0x3000_0000, at: 0, full: false };
        let passes = stage.write(&mut w, &shot, page).unwrap();
        // Shadow, mirror, scene, smoke, four down, the streak, three up, the screen.
        assert_eq!(passes.len(), 13);
        assert!(passes.len() <= PASSES && passes.last().unwrap().1 == page);
        assert!(w.at < 128 << 10, "{} bytes", w.at);
        assert!(stage.write_still(&mut w, shot.mood.to_sun, &[Item { count: indexed, ..Item::full(Name::Still) }]).is_some());
        // Too little memory is no panic.
        let mut small = vec![0; 4096];
        assert!(stage.write(&mut Writer { memory: &mut small, base: 0, at: 0, full: false }, &shot, page).is_none());
    }
}
