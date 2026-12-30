//! One pass: everything that is drawn to one surface, as the two control lists the chip runs for it (see `crate::chip`). Which packets, in which order: what Mesa wrote for
//! such passes, recorded with tools/scene/effects.
//!
//! Depth is near / distance in a scene, so more is nearer; in a map of shadows it grows with the distance from the sun.

use super::program::{ATTRIBUTE, Program, RECORD, Slot};
use super::surface::{Format, Surface};
use crate::list::*;
use alloc::vec::Vec;

/// How what is drawn is put over what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mix {
    /// Hides it.
    Solid,
    /// Light over it: as much of what is there goes as alpha says, but the distance in alpha stays.
    Light,
    /// The colour has been multiplied by its alpha already.
    Over,
}

/// The triangles of a drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// Corners in their order, for each instance.
    Plain { corners: u32, instances: u32, first: u32 },
    /// By 16 bit indices at an address, of which there are `size` bytes; `base` is added to each.
    Indexed { indices: u32, size: u32, corners: u32, base: u32, instances: u32, first: u32 },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Drawing {
    /// Address of the shader state, and how many attributes it has.
    pub state: u32,
    pub flat: u32,
    pub cache: u8,
    pub mix: Mix,
    /// Whether it is compared with the depths that are there, and whether it leaves its own.
    pub deep: bool,
    pub leaves: bool,
    /// Only front faces are seen; upside down they are the other way round.
    pub one_side: bool,
    pub mirrored: bool,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pass<'a> {
    pub target: Surface,
    /// With depths, which only the map of shadows keeps.
    pub deep: bool,
    /// Four samples for each pixel.
    pub smooth: bool,
    pub drawings: &'a [Drawing],
}

/// First and behind the last command for binning and rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Commands {
    pub bin: [u32; 2],
    pub render: [u32; 2],
}

const TRIANGLES: u32 = 4;
const SIXTEEN_BITS: u32 = 1;
/// Of a tile's first block of its list, 128 bytes, and of its state.
const BLOCK: usize = 128;
const BLOCK_128: u32 = 1;
const STATE: usize = 256;
const PAGE: usize = 4096;
/// What the chip takes for itself at the start.
const START: usize = 8192;
/// Most supertiles there may be.
const SUPER: u32 = 256;
const LEQUAL: u32 = 3;
const GEQUAL: u32 = 6;
const ALWAYS: u32 = 7;
const ONE: u32 = 1;
const ONE_MINUS_ALPHA: u32 = 7;
/// Of all four targets: alpha isn't written.
const NOT_ALPHA: u32 = 0x8888;
const NOTHING: u32 = 0xFFFF;
/// Against shadows of a surface on itself: by its slope, and always.
const OFFSET_SLOPE: f32 = 1.5;
const OFFSET_UNITS: f32 = 512.0;

/// 1.0 and others in the format f187: the upper half of a float.
fn half(start: u32, value: f32) -> Bits {
    bits(start, value.to_bits() >> 16)
}

impl Pass<'_> {
    fn is_map(&self) -> bool {
        self.target.format == Format::Depth16
    }

    /// Of 64 bits for each colour inside the chip instead of 32.
    fn wide(&self) -> bool {
        matches!(self.target.format, Format::Float11 | Format::Float16)
    }

    /// `v3d_choose_tile_size`: samples and wide colours need more of the tile's memory.
    fn tile(&self) -> [u32; 2] {
        match (self.smooth, self.wide()) {
            (false, false) => [64, 64],
            (false, true) => [64, 32],
            (true, false) => [32, 32],
            (true, true) => [32, 16],
        }
    }

    fn tiles(&self) -> [u32; 2] {
        let [w, h] = self.tile();
        [(self.target.width as u32).div_ceil(w), (self.target.height as u32).div_ceil(h)]
    }

    /// Bytes for the state of its tiles, and the least for their lists. Passes run one after the other, so they can share both.
    pub fn needs(&self) -> [usize; 2] {
        let [across, down] = self.tiles();
        let tiles = (across * down) as usize;
        [tiles * STATE, (tiles * BLOCK).next_multiple_of(PAGE) + START]
    }

    /// `lists`: where the tiles' lists will be.
    pub fn write(&self, w: &mut Writer, lists: u32) -> Commands {
        let begin = w.here();
        self.bin(w);
        let end = w.here();
        Commands { bin: [begin, end], render: self.render(w, lists) }
    }

    fn bin(&self, w: &mut Writer) {
        let (width, height, smooth, wide) = (self.target.width as u32, self.target.height as u32, u32::from(self.smooth), u32::from(self.wide()));
        w.packet(LAYERS, [bits(0, 0u32)], 1);
        w.packet(BINNING, [bits(48, height - 1), bits(32, width - 1), bits(14, smooth), bits(12, wide), bits(2, BLOCK_128)], 8);
        w.plain(FLUSH_VCD);
        w.packet(OCCLUSION, [bits(0, 0u32)], 4);
        w.plain(START_BINNING);
        w.packet(CLIP, [bits(48, height), bits(32, width)], 8);
        w.packet(SCALE_XY, [float(32, height as f32 * 128.0), float(0, width as f32 * 128.0)], 8);
        w.packet(SCALE_Z, [float(32, 0.0), float(0, 1.0)], 8);
        w.packet(CLIP_Z, [float(32, 1.0), float(0, 0.0)], 8);
        w.packet(OFFSET, [bits(32, height * 128), bits(0, width * 128)], 8);
        w.packet(BLEND_COLOUR, [bits(0, 0u32)], 8);
        w.plain(ALL_PERSPECTIVE);
        w.plain(NO_CENTROIDS);
        w.packet(NO_FEEDBACK, [bits(0, 0u32)], 1);
        w.packet(SAMPLES, [half(16, 1.0), bits(0, 15u32)], 4);
        if self.is_map() {
            w.packet(DEPTH_OFFSET, [half(16, OFFSET_UNITS), half(0, OFFSET_SLOPE)], 8);
        }
        let (mut last, mut state) = (None, None);
        for d in self.drawings {
            let set = (d.flat, d.cache, d.mix, d.deep, d.leaves, d.one_side, d.mirrored);
            if last != Some(set) {
                last = Some(set);
                self.set(w, d);
            }
            if state != Some(d.state) {
                state = Some(d.state);
                w.packet(SHADER, [bits(0, d.state)], 4);
            }
            match d.shape {
                Shape::Plain { corners, instances: 1, .. } => w.packet(PLAIN, [bits(8, corners), bits(0, TRIANGLES)], 9),
                Shape::Plain { corners, instances, first } => {
                    w.packet(BASE, [bits(32, first), bits(0, 0u32)], 8);
                    w.packet(PLAIN_INSTANCES, [bits(40, instances), bits(8, corners), bits(0, TRIANGLES)], 13);
                }
                Shape::Indexed { indices, size, corners, base, instances, first } => {
                    // It counts only for the next one.
                    if base != 0 || first != 0 {
                        w.packet(BASE, [bits(32, first), bits(0, base)], 8);
                    }
                    w.packet(INDICES, [bits(32, size), bits(0, indices)], 8);
                    match instances {
                        1 => w.packet(INDEXED, [bits(8, corners), bits(6, SIXTEEN_BITS), bits(0, TRIANGLES)], 9),
                        _ => w.packet(INDEXED_INSTANCES, [bits(40, instances), bits(8, corners), bits(6, SIXTEEN_BITS), bits(0, TRIANGLES)], 13),
                    }
                }
            }
        }
        w.plain(FLUSH);
    }

    fn set(&self, w: &mut Writer, d: &Drawing) {
        let (map, deep, leaves, mixes) = (self.is_map(), self.deep && d.deep, u32::from(self.deep && d.leaves), u32::from(d.mix != Mix::Solid));
        let compare = match (deep, map) {
            (false, _) => ALWAYS,
            (true, true) => LEQUAL,
            (true, false) => GEQUAL,
        };
        // Clockwise, because lines are counted downwards.
        w.packet(CONFIG, [
            bits(0, 1u32), bits(1, u32::from(!d.one_side)), bits(2, u32::from(!d.mirrored)), bits(3, u32::from(map)), bits(6, u32::from(self.smooth)), bits(12, compare),
            bits(15, leaves), bits(16, u32::from(deep)), bits(17, leaves), bits(19, mixes),
        ], 3);
        w.packet(BLENDS, [bits(0, mixes)], 1);
        let behind = match d.mix {
            Mix::Solid => None,
            Mix::Light => Some(ONE_MINUS_ALPHA),
            Mix::Over => Some(ONE_MINUS_ALPHA),
        };
        if let Some(behind) = behind {
            w.packet(BLEND, [bits(24, 15u32), bits(20, behind), bits(16, ONE), bits(8, behind), bits(4, ONE)], 4);
        }
        w.packet(WRITE_MASKS, [bits(0, if map { NOTHING } else if d.mix == Mix::Light { NOT_ALPHA } else { 0 })], 4);
        // Those behind the first 24: smooth.
        w.packet(FLAT, [bits(8, d.flat), bits(6, 1u32)], 4);
        w.packet(CACHE, [bits(0, d.cache)], 1);
    }

    fn render(&self, w: &mut Writer, lists: u32) -> [u32; 2] {
        let (width, height, smooth, wide, map) = (self.target.width as u32, self.target.height as u32, u32::from(self.smooth), u32::from(self.wide()), self.is_map());
        // Depths of a scene are cleared early, those of a map with the tile, because they are stored.
        let early = u32::from(self.deep && !map);
        let clear = 1 | (1 - early) << 1;
        let (memory, rows) = self.target.store();
        let each = w.here();
        w.plain(IMPLICIT_TILE);
        w.plain(END_LOADS);
        w.packet(LIST_FORMAT, [bits(0, 2u32)], 1);
        w.packet(INSTANCE, [bits(0, 0u32)], 4);
        w.packet(IMPLICIT_LIST, [bits(0, 0u32)], 1);
        // Red and blue changed over for the screen; four samples become one pixel; 9 is the depth, 0 the colour.
        w.packet(STORE, [
            bits(64, self.target.address), bits(28, rows), bits(20, u32::from(self.target.format == Format::Page)), bits(12, self.target.format.store()), bits(10, smooth),
            bits(4, memory), bits(0, if map { 9u32 } else { 0 }),
        ], 12);
        w.packet(CLEAR, [bits(0, clear)], 1);
        w.plain(END_TILE);
        w.plain(RETURN);
        let behind = w.here();

        let [across, down] = self.tiles();
        let mut group = [1, 1];
        while across.div_ceil(group[0]) * down.div_ceil(group[1]) > SUPER {
            let smaller = usize::from(group[0] >= group[1]);
            group[smaller] += 1;
        }
        let groups = [across.div_ceil(group[0]), down.div_ceil(group[1])];

        let begin = w.here();
        // Depths of 16 bits (2) or as 32 bit floats (0).
        w.packet(RENDERING, [
            bits(51, early), bits(47, if map { 2u32 } else { 0 }), bits(46, u32::from(!self.deep)), bits(45, early), bits(42, smooth), bits(40, wide), bits(24, height), bits(8, width),
            bits(0, 0u32),
        ], 8);
        if !map {
            // Black.
            w.packet(RENDERING, [bits(0, 3u32)], 8);
            if self.wide() {
                w.packet(RENDERING, [bits(0, 4u32)], 8);
            }
        }
        // Half floats (6) of 64 bits, or 8 bits for each colour (2).
        let kind = match (map, self.wide()) {
            (true, _) => 0,
            (_, true) => 6 << 6 | 1 << 4,
            _ => 2u32 << 6,
        };
        w.packet(RENDERING, [bits(0, kind | 1)], 8);
        // Infinitely far.
        w.packet(RENDERING, [float(16, if map { 1.0 } else { 0.0 }), bits(0, 2u32)], 8);
        w.packet(FIRST_BLOCK, [bits(2, 1u32), bits(0, BLOCK_128)], 1);
        w.packet(LISTS, [bits(0, lists)], 4);
        w.packet(SUPERTILES, [bits(44, down), bits(32, across), bits(24, groups[1]), bits(16, groups[0]), bits(8, group[1] - 1), bits(0, group[0] - 1)], 8);
        // The chip needs two empty tiles before it knows the new format (GFXH-1742 in v3dx_rcl.c).
        for i in 0..2 {
            w.packet(TILE, [bits(0, 0u32)], 3);
            w.plain(END_LOADS);
            w.packet(STORE, [bits(0, 8u32)], 12);
            if i == 0 {
                w.packet(CLEAR, [bits(0, clear)], 1);
            }
            w.plain(END_TILE);
        }
        w.plain(FLUSH_VCD);
        w.packet(GENERIC_LIST, [bits(32, behind), bits(0, each)], 8);
        for y in 0..groups[1] {
            for x in 0..groups[0] {
                w.packet(SUPERTILE, [bits(8, y), bits(0, x)], 2);
            }
        }
        w.plain(END_RENDERING);
        let end = w.here();
        // Behind the last command the chip may read on.
        w.bytes(&[0; 64]);
        [begin, end]
    }
}

/// Where a program and what it reads lie.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sources<'a> {
    /// Its code: fragment, vertex, coordinate shader.
    pub code: [u32; 3],
    /// 0, 0, 0, 1: what attributes have that a corner doesn't give.
    pub defaults: u32,
    pub corners: u32,
    pub instances: u32,
    /// For each read of a texture the addresses of its state and of how it is read.
    pub reads: &'a [[u32; 2]],
    /// In the order of the program's names, without the four about the screen.
    pub numbers: &'a [f32],
}

/// Uniforms and shader state of a drawing on a target; the answer is what `Drawing::state` wants.
pub(super) fn state(w: &mut Writer, program: Program, target: &Surface, from: &Sources) -> u32 {
    debug_assert_eq!(from.numbers.len(), program.numbers());
    let on_screen = [target.width as f32 * 128.0, target.height as f32 * 128.0, 1.0, 0.0];
    let value = |slot| match slot {
        Slot::Number(n) => from.numbers.get(n).or_else(|| on_screen.get(n.wrapping_sub(from.numbers.len()))).map_or(0, |v| v.to_bits()),
        Slot::State(n) => from.reads.get(n).map_or(0, |r| r[0]),
        Slot::Sampler(n) => from.reads.get(n).map_or(0, |r| r[1]),
    };
    let uniforms: [u32; 3] = core::array::from_fn(|shader| {
        let at = w.align(4);
        program.uniforms(shader, value).for_each(|word| w.word(word));
        // So that also a shader without any has some.
        w.word(0);
        at
    });
    let at = w.align(32);
    let (head, attributes) = program.record().split_at(RECORD);
    let words = |bytes: &'static [u8]| bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b));
    for (i, word) in words(head).enumerate() {
        w.word(match i {
            2 => from.defaults,
            // The lowest three bits are about threads.
            3 | 5 | 7 => from.code[(i - 3) / 2] | word,
            4 | 6 | 8 => uniforms[(i - 4) / 2],
            _ => word,
        });
    }
    for record in attributes.as_chunks::<ATTRIBUTE>().0 {
        for (i, word) in words(record).enumerate() {
            w.word(match (i, word >> 28) {
                (0, 0) => from.corners + word,
                (0, 1) => from.instances + (word & 0xFFF_FFFF),
                (0, _) => from.defaults,
                _ => word,
            });
        }
    }
    at | program.attributes() as u32
}

/// Sampler states and texture states of a program's reads, written once; `address` says where the state of a texture is.
pub(super) fn reads(w: &mut Writer, program: Program, address: impl Fn(super::Texture) -> u32) -> Vec<[u32; 2]> {
    program.reads().map(|(texture, sampler)| {
        let at = w.align(32);
        w.bytes(sampler);
        [address(texture), at]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::super::program::Name;
    use super::*;

    /// Bytes of a packet with its code, by `v3d_packet.xml`.
    fn len(code: u8) -> usize {
        match code {
            FLUSH | START_BINNING | END_RENDERING | RETURN | FLUSH_VCD | END_LOADS | END_TILE | NO_CENTROIDS | ALL_PERSPECTIVE | IMPLICIT_TILE => 1,
            IMPLICIT_LIST | CLEAR | LIST_FORMAT | CACHE | NO_FEEDBACK | BLENDS | LAYERS | FIRST_BLOCK => 2,
            SUPERTILE => 3,
            CONFIG | TILE => 4,
            INSTANCE | SHADER | BLEND | WRITE_MASKS | SAMPLES | OCCLUSION | FLAT | LISTS => 5,
            GENERIC_LIST | INDICES | BLEND_COLOUR | CLIP | OFFSET | CLIP_Z | SCALE_XY | SCALE_Z | BINNING | RENDERING | SUPERTILES | BASE | DEPTH_OFFSET => 9,
            INDEXED | PLAIN => 10,
            STORE => 13,
            INDEXED_INSTANCES | PLAIN_INSTANCES => 14,
            _ => panic!("no packet {code}"),
        }
    }

    fn packets(memory: &[u8], [from, to]: [u32; 2]) -> Vec<&[u8]> {
        let (mut at, mut out) = (from as usize, Vec::new());
        while at < to as usize {
            let n = len(memory[at]);
            out.push(&memory[at..at + n]);
            at += n;
        }
        assert_eq!(at, to as usize, "ends with a packet");
        out
    }

    fn number(packet: &[u8], start: usize, size: usize) -> u32 {
        (0..size).map(|i| u32::from(packet[1 + (start + i) / 8] >> ((start + i) % 8) & 1) << i).sum()
    }

    fn drawing(shape: Shape) -> Drawing {
        Drawing { state: 0x1000 | 1, flat: 0, cache: 0x44, mix: Mix::Solid, deep: true, leaves: true, one_side: true, mirrored: false, shape }
    }

    /// Tiles and supertiles, format, memory order and rows of the store: as recorded from Mesa for the same passes.
    #[test]
    fn passes_are_as_mesa_makes_them() {
        for (width, height, format, deep, smooth, tiles, groups, store) in [
            (512, 512, Format::Depth16, true, false, [8, 8], [8, 8], [9, 5, 42, 64]), (720, 288, Format::Float16, true, true, [23, 18], [23, 9], [0, 4, 18, 72]),
            (180, 72, Format::Float11, false, false, [3, 3], [3, 3], [0, 4, 8, 9]),
        ] {
            let target = Surface::new(0x2A80_7000, width, height, format).unwrap();
            let drawings = [
                drawing(Shape::Indexed { indices: 0x5000, size: 600, corners: 300, base: 0, instances: 1, first: 0 }), drawing(Shape::Indexed { indices: 0x5000, size: 600, corners: 300, base: 1225, instances: 1, first: 0 }),
                drawing(Shape::Indexed { indices: 0x5000, size: 600, corners: 300, base: 0, instances: 1500, first: 7 }), Drawing { mix: Mix::Light, leaves: false, ..drawing(Shape::Plain { corners: 6, instances: 900, first: 0 }) },
            ];
            let mut memory = vec![0; 1 << 16];
            let mut w = Writer { memory: &mut memory, base: 0, at: 0, full: false };
            let commands = Pass { target, deep, smooth, drawings: &drawings }.write(&mut w, 0x2B03_6000);
            assert!(!w.full);
            let bin = packets(&memory, commands.bin);
            let count = |code: u8| bin.iter().filter(|p| p[0] == code).count();
            assert_eq!([count(INDEXED), count(BASE), count(INDEXED_INSTANCES), count(PLAIN_INSTANCES), count(CONFIG), count(SHADER)], [2, 3, 1, 1, 2, 1]);
            assert_eq!((count(DEPTH_OFFSET), bin.last().unwrap()[0]), (usize::from(format == Format::Depth16), FLUSH));
            let render = packets(&memory, commands.render);
            let supertiles = render.iter().find(|p| p[0] == SUPERTILES).unwrap();
            assert_eq!([number(supertiles, 32, 12), number(supertiles, 44, 12)], tiles);
            assert_eq!([number(supertiles, 16, 8), number(supertiles, 24, 8)], groups);
            assert_eq!(render.iter().filter(|p| p[0] == SUPERTILE).count() as u32, groups[0] * groups[1]);
            assert_eq!(render.iter().find(|p| p[0] == LISTS).unwrap()[1..], 0x2B03_6000u32.to_le_bytes());
            let generic = render.iter().find(|p| p[0] == GENERIC_LIST).unwrap();
            let each = packets(&memory, [number(generic, 0, 32), number(generic, 32, 32)]);
            let stored = each.iter().find(|p| p[0] == STORE).unwrap();
            assert_eq!([number(stored, 0, 4), number(stored, 4, 3), number(stored, 12, 6), number(stored, 28, 20)], store);
            assert_eq!(number(stored, 64, 32), 0x2A80_7000);
        }
    }

    #[test]
    fn states_point_to_what_they_need() {
        for &name in Name::ALL {
            let program = name.program();
            let mut memory = vec![0; 1 << 14];
            let mut w = Writer { memory: &mut memory, base: 0x2000_0000, at: 0, full: false };
            let read = reads(&mut w, program, |t| 0x2700_0000 + t as u32 * 32);
            let numbers = vec![1.5; program.numbers()];
            let from = Sources { code: [0x2100_0000, 0x2200_0000, 0x2300_0000], defaults: 0x2400_0000, corners: 0x2500_0000, instances: 0x2600_0000, reads: &read, numbers: &numbers };
            let target = Surface::new(0, 720, 288, Format::Float16).unwrap();
            let at = state(&mut w, program, &target, &from);
            assert!(!w.full, "{name:?}");
            assert_eq!((at & 31) as usize, program.attributes());
            let start = (at & !31) as usize - 0x2000_0000;
            let word = |i: usize| u32::from_le_bytes(memory[start + i * 4..][..4].try_into().unwrap());
            assert_eq!([word(2), word(3) & !7, word(5) & !7, word(7) & !7], [0x2400_0000, 0x2100_0000, 0x2200_0000, 0x2300_0000]);
            for i in 0..program.attributes() {
                assert!(matches!(word(9 + i * 4) >> 24, 0x24..=0x26), "{name:?}");
            }
        }
    }
}
