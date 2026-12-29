//! A frame as the graphics chip of the Raspberry Pi 4 (V3D 4.2) wants it: two control lists. The first one bins: the coordinate shader
//! says where each triangle is, and the chip notes in lists which tiles it touches. The second one renders tile by tile, in memory inside
//! the chip, where the depths stay, and stores only the finished colours.
//!
//! Packets and their bits: Mesa `src/broadcom/cle/v3d_packet.xml`. Which ones there have to be, in which order, and the sizes of the tiles' memory: what
//! Mesa's GL driver (`src/gallium/drivers/v3d/v3dx_draw.c`, `v3dx_rcl.c`, `v3d_job.c`) writes for such a picture, as recorded with tools/scene.
//!
//! Depth is near / distance as a float: 1 at the near plane, 0 far away. So scale and offset are 1 and 0, and more is nearer.

use crate::frame::{CORNER, Frame, How, Screen};
use crate::math::V3;
use crate::mesh::Mesh;
use crate::program::{Name, Program, RECORD};
use alloc::vec::Vec;

/// What the chip has to be told to draw a frame: addresses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Job {
    /// First and behind the last command.
    pub bin: [u32; 2],
    pub render: [u32; 2],
    /// Address and size of the memory for the tiles' lists, and what it can have when it asks for more.
    pub lists: [u32; 2],
    pub more: [u32; 2],
    /// Of the tiles while binning.
    pub state: u32,
    /// So many bytes of the frame's memory were written: they have to leave the CPU's cache.
    pub written: usize,
    pub triangles: usize,
    pub draws: usize,
}

/// Lines of the picture in memory: address and bytes from one to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub address: u32,
    pub pitch: u32,
}

#[derive(Clone, Copy, Debug)]
struct Loaded {
    vertices: u32,
    corners: u32,
    count: usize,
    middle: V3,
    radius: f32,
}

/// What stays in the chip's memory from picture to picture.
#[derive(Debug)]
pub struct Chip {
    /// Of each program, code of fragment, vertex and coordinate shader.
    code: [[u32; 3]; Name::ALL.len()],
    /// What attributes have that a corner doesn't give: 0, 0, 0, 1.
    defaults: u32,
    /// Corners of quads, as triangles.
    quads: u32,
    meshes: Vec<Loaded>,
    base: u32,
    used: usize,
}

/// So many quads have indices; batches of more are divided.
const QUADS: usize = 1024;
/// The chip reads ahead of what it runs.
const BEHIND_CODE: usize = 64;

/// Memory that is filled from the beginning.
struct Writer<'a> {
    memory: &'a mut [u8],
    base: u32,
    at: usize,
    full: bool,
}

impl Writer<'_> {
    fn here(&self) -> u32 {
        self.base + self.at as u32
    }

    fn align(&mut self, to: usize) -> u32 {
        self.at = self.at.next_multiple_of(to);
        self.here()
    }

    fn bytes(&mut self, bytes: &[u8]) {
        match self.memory.get_mut(self.at..self.at + bytes.len()) {
            Some(to) => {
                to.copy_from_slice(bytes);
                self.at += bytes.len();
            }
            None => self.full = true,
        }
    }

    fn word(&mut self, word: u32) {
        self.bytes(&word.to_le_bytes());
    }

    fn packet<const N: usize>(&mut self, code: u8, fields: [Bits; N], len: usize) {
        let all = fields.iter().fold(0u128, |all, &Bits(start, value)| all | u128::from(value) << start);
        self.bytes(&[code]);
        self.bytes(&all.to_le_bytes()[..len]);
    }

    fn plain(&mut self, code: u8) {
        self.bytes(&[code]);
    }
}

/// First bit of a field behind the packet's code, and what is in it.
struct Bits(u32, u64);

fn bits(start: u32, value: impl Into<u64>) -> Bits {
    Bits(start, value.into())
}

fn float(start: u32, value: f32) -> Bits {
    Bits(start, value.to_bits().into())
}

const FLUSH: u8 = 4;
const START_BINNING: u8 = 6;
const END_RENDERING: u8 = 13;
const RETURN: u8 = 18;
const FLUSH_VCD: u8 = 19;
const GENERIC_LIST: u8 = 20;
const IMPLICIT_LIST: u8 = 21;
const SUPERTILE: u8 = 23;
const CLEAR: u8 = 25;
const END_LOADS: u8 = 26;
const END_TILE: u8 = 27;
const STORE: u8 = 29;
const INDEXED: u8 = 32;
const INDICES: u8 = 44;
const INSTANCE: u8 = 54;
const LIST_FORMAT: u8 = 56;
const SHADER: u8 = 64;
const CACHE: u8 = 71;
const NO_FEEDBACK: u8 = 74;
const STENCIL: u8 = 80;
const BLENDS: u8 = 83;
const BLEND: u8 = 84;
const BLEND_COLOUR: u8 = 86;
const WRITE_MASKS: u8 = 87;
const NO_CENTROIDS: u8 = 88;
const SAMPLES: u8 = 91;
const OCCLUSION: u8 = 92;
const CONFIG: u8 = 96;
const FLAT: u8 = 98;
const ALL_PERSPECTIVE: u8 = 99;
const CLIP: u8 = 107;
const OFFSET: u8 = 108;
const CLIP_Z: u8 = 109;
const SCALE_XY: u8 = 110;
const SCALE_Z: u8 = 111;
const LAYERS: u8 = 119;
const BINNING: u8 = 120;
const RENDERING: u8 = 121;
const SUPERTILES: u8 = 122;
const LISTS: u8 = 123;
const TILE: u8 = 124;
const IMPLICIT_TILE: u8 = 125;
const FIRST_BLOCK: u8 = 126;

const TRIANGLES: u32 = 4;
const SIXTEEN_BITS: u32 = 1;
/// Of a list's first block for each tile: 128 bytes, and what the packets call that.
const BLOCK: usize = 128;
const BLOCK_128: u32 = 1;
const STATE: usize = 256;
/// What the chip takes for itself at the start, `v3d_job.c`.
const START: usize = 8192;
const PAGE: usize = 4096;
/// Most supertiles there may be, `V3D_MAX_SUPERTILES`.
const SUPER: usize = 256;

const EQUAL: u32 = 2;
const GEQUAL: u32 = 6;
const KEEP: u32 = 1;
const INCREASE: u32 = 3;
const ONE: u32 = 1;
const ONE_MINUS_ALPHA: u32 = 7;

/// Width and height of a tile: four samples of a pixel need four times the room (`v3d_choose_tile_size`).
fn tile(screen: Screen) -> usize {
    if screen.smooth { 32 } else { 64 }
}

impl Chip {
    /// Writes the programs; `address` is where the chip sees the memory. `None`: too small.
    pub fn new(memory: &mut [u8], address: u32) -> Option<Self> {
        let mut w = Writer { memory, base: address, at: 0, full: false };
        let defaults = w.here();
        for _ in 0..16 {
            [0.0, 0.0, 0.0, 1.0f32].iter().for_each(|v| w.word(v.to_bits()));
        }
        let code = Name::ALL.map(|name| {
            core::array::from_fn(|shader| {
                let at = w.align(64);
                w.bytes(name.program().code(shader));
                at
            })
        });
        w.bytes(&[0; BEHIND_CODE]);
        let quads = w.align(64);
        for i in 0..QUADS as u16 {
            [0, 1, 2, 0, 2, 3].iter().for_each(|c| w.bytes(&(i * 4 + c).to_le_bytes()));
        }
        w.align(64);
        (!w.full).then_some(Self { code, defaults, quads, meshes: Vec::new(), base: address, used: w.at })
    }

    /// Bytes from the beginning that are in use for good.
    pub fn used(&self) -> usize {
        self.used
    }

    /// The same memory as before. Its number for `Draw`, `None`: it doesn't fit any more.
    pub fn load(&mut self, memory: &mut [u8], mesh: &Mesh) -> Option<usize> {
        let mut w = Writer { memory, base: self.base, at: self.used, full: false };
        let vertices = w.here();
        mesh.vertices.iter().for_each(|v| w.bytes(&v.bytes()));
        let corners = w.align(64);
        mesh.corners.iter().flatten().for_each(|c| w.bytes(&c.to_le_bytes()));
        w.align(64);
        if w.full {
            return None;
        }
        self.used = w.at;
        self.meshes.push(Loaded { vertices, corners, count: mesh.corners.len(), middle: mesh.middle, radius: mesh.radius });
        Some(self.meshes.len() - 1)
    }

    /// Forgets the meshes from this number on.
    pub fn unload(&mut self, from: usize) {
        if let Some(first) = self.meshes.get(from) {
            self.used = (first.vertices - self.base) as usize;
        }
        self.meshes.truncate(from);
    }

    /// Writes all that the chip needs for a frame to `memory`, which it sees at `address`, a multiple of 4096. `None`: too small.
    pub fn build(&self, memory: &mut [u8], address: u32, frame: &Frame, screen: Screen, target: Target) -> Option<Job> {
        let end = memory.len();
        let mut job = Job::default();
        let mut w = Writer { memory, base: address, at: 0, full: false };
        let states = self.states(&mut w, frame, screen, &mut job);
        job.bin[0] = w.here();
        self.bin(&mut w, &states, screen);
        job.bin[1] = w.here();
        let lists_at = render(&mut w, screen, target, &mut job);
        job.written = w.at;

        let across = screen.width.div_ceil(tile(screen)) * screen.height.div_ceil(tile(screen));
        job.state = w.align(PAGE);
        w.at += across * STATE;
        let lists = w.align(PAGE);
        w.at += (across * BLOCK).next_multiple_of(PAGE) + START;
        job.lists = [lists, w.here() - lists];
        // The chip asks for more long before it needs it, and waits: better it has much from the start. A quarter stays for asking.
        let room = end.checked_sub(w.at)? / PAGE * PAGE;
        let first = room / 4 * 3 / PAGE * PAGE;
        job.lists[1] += first as u32;
        job.more = [w.here() + first as u32, (room - first) as u32];
        if w.full {
            return None;
        }
        // Only now it is known where they are.
        w.memory.get_mut(lists_at..lists_at + 4)?.copy_from_slice(&lists.to_le_bytes());
        Some(job)
    }

    /// Shader state and uniforms of everything that is drawn.
    fn states(&self, w: &mut Writer, frame: &Frame, screen: Screen, job: &mut Job) -> Vec<State> {
        let on_screen = [screen.width as f32 * 128.0, screen.height as f32 * 128.0, 1.0, 0.0];
        let mut states = Vec::new();
        let mut numbers = Vec::new();
        let rows = frame.camera.rows();
        for draw in frame.draws {
            let Some(mesh) = self.meshes.get(draw.mesh).filter(|m| {
                let (middle, radius) = draw.ball(m.middle, m.radius, frame.light.to_sun);
                m.count > 0 && frame.camera.sees(middle, radius)
            }) else { continue };
            numbers.clear();
            let name = match draw.how {
                How::Shadow { on, up, dark } => {
                    numbers.extend(frame.light.shade(&frame.camera, &rows, &draw.place, on, up, dark));
                    Name::Shade
                }
                how => {
                    numbers.extend(frame.light.solid(&frame.camera, &rows, &draw.place, how == How::Mirrored));
                    Name::Solid
                }
            };
            numbers.extend(on_screen);
            let mut state = self.state(w, name, &numbers, mesh.vertices, mesh.corners, mesh.count, mesh.count * 3 * 2);
            state.mirrored = draw.how == How::Mirrored;
            states.push(state);
            job.triangles += mesh.count;
            job.draws += 1;
        }
        let mut corners = w.align(64);
        frame.lights.corners.iter().for_each(|c| w.bytes(&c.bytes()));
        for batch in &frame.lights.batches {
            let name = Name::of(batch.kind);
            numbers.clear();
            match name {
                Name::Sky => numbers.extend(frame.light.sky()),
                Name::Water => numbers.extend(frame.light.water(&frame.camera, frame.time)),
                _ => {}
            }
            numbers.extend(on_screen);
            let mut left = batch.count;
            while left > 0 {
                let count = left.min(QUADS);
                states.push(self.state(w, name, &numbers, corners, self.quads, count * 2, QUADS * 12));
                corners += (count * 4 * CORNER) as u32;
                left -= count;
            }
            job.triangles += batch.count * 2;
        }
        states
    }

    #[expect(clippy::too_many_arguments)]
    fn state(&self, w: &mut Writer, name: Name, numbers: &[f32], vertices: u32, indices: u32, count: usize, size: usize) -> State {
        let program: Program = name.program();
        debug_assert_eq!(numbers.len(), program.numbers());
        let uniforms: [u32; 3] = core::array::from_fn(|shader| {
            let at = w.align(4);
            program.uniforms(shader, numbers).for_each(|word| w.word(word));
            // So that also a shader without any has some.
            w.word(0);
            at
        });
        let at = w.align(32);
        let (head, attributes) = program.record().split_at(RECORD);
        for (i, word) in head.as_chunks::<4>().0.iter().enumerate() {
            let word = u32::from_le_bytes(*word);
            w.word(match i {
                2 => self.defaults,
                // The lowest three bits are about threads.
                3 | 5 | 7 => self.code[name as usize][(i - 3) / 2] | word,
                4 | 6 | 8 => uniforms[(i - 4) / 2],
                _ => word,
            });
        }
        for (i, word) in attributes.as_chunks::<4>().0.iter().enumerate() {
            let word = u32::from_le_bytes(*word);
            w.word(if i % 4 == 0 { vertices + word } else { word });
        }
        State { name, at, attributes: program.attributes() as u32, indices, count, size, mirrored: false }
    }

    fn bin(&self, w: &mut Writer, states: &[State], screen: Screen) {
        let (width, height, smooth) = (screen.width as u32, screen.height as u32, u32::from(screen.smooth));
        w.packet(LAYERS, [bits(0, 0u32)], 1);
        w.packet(BINNING, [bits(48, height - 1), bits(32, width - 1), bits(14, smooth), bits(2, BLOCK_128)], 8);
        w.plain(FLUSH_VCD);
        w.packet(OCCLUSION, [bits(0, 0u32)], 4);
        w.plain(START_BINNING);
        w.packet(CLIP, [bits(48, height), bits(32, width)], 8);
        w.packet(SCALE_XY, [float(32, height as f32 * 128.0), float(0, width as f32 * 128.0)], 8);
        w.packet(SCALE_Z, [float(32, 0.0), float(0, 1.0)], 8);
        w.packet(CLIP_Z, [float(32, 1.0), float(0, 0.0)], 8);
        w.packet(OFFSET, [bits(32, height * 128), bits(0, width * 128)], 8);
        w.packet(WRITE_MASKS, [bits(0, 0u32)], 4);
        w.packet(BLEND_COLOUR, [bits(0, 0u32)], 8);
        w.plain(ALL_PERSPECTIVE);
        w.plain(NO_CENTROIDS);
        w.packet(NO_FEEDBACK, [bits(0, 0u32)], 1);
        // All four, and 1.0 in the format f187: the upper half of a float.
        w.packet(SAMPLES, [bits(16, 1f32.to_bits() >> 16), bits(0, 15u32)], 4);
        let mut last = None;
        for state in states {
            if last != Some((state.name, state.mirrored)) {
                last = Some((state.name, state.mirrored));
                let program = state.name.program();
                let (solid, shade) = (state.name == Name::Solid, state.name == Name::Shade);
                let (writes, mixes) = (u32::from(solid), u32::from(!solid));
                // Front faces, clockwise because lines are counted downwards; light has no back. Meshes write depths, the others only compare them.
                w.packet(CONFIG, [
                    bits(0, 1u32), bits(1, u32::from(!solid && !shade)), bits(2, u32::from(!state.mirrored)), bits(6, smooth), bits(12, GEQUAL),
                    bits(15, writes), bits(16, 1u32), bits(17, writes), bits(18, u32::from(shade)), bits(19, mixes),
                ], 3);
                if shade {
                    // Front and back; every bit counts. Where it is 0 it gets 1, so that no place gets darker twice.
                    w.packet(STENCIL, [bits(32, 0xFFu32), bits(28, 3u32), bits(25, INCREASE), bits(22, KEEP), bits(19, KEEP), bits(16, EQUAL), bits(8, 0xFFu32), bits(0, 0u32)], 5);
                }
                w.packet(BLENDS, [bits(0, mixes)], 1);
                if !solid {
                    // The colour has been multiplied by its alpha already.
                    let factors = [ONE, ONE_MINUS_ALPHA];
                    w.packet(BLEND, [bits(24, 15u32), bits(20, factors[1]), bits(16, factors[0]), bits(8, factors[1]), bits(4, factors[0])], 4);
                }
                // Those behind the first 24: smooth.
                w.packet(FLAT, [bits(8, program.flat()), bits(6, 1u32)], 4);
                w.packet(CACHE, [bits(0, program.cache())], 1);
            }
            w.packet(SHADER, [bits(0, state.at | state.attributes)], 4);
            w.packet(INDICES, [bits(32, state.size as u32), bits(0, state.indices)], 8);
            w.packet(INDEXED, [bits(8, state.count as u32 * 3), bits(6, SIXTEEN_BITS), bits(0, TRIANGLES)], 9);
        }
        w.plain(FLUSH);
    }
}

struct State {
    name: Name,
    at: u32,
    attributes: u32,
    indices: u32,
    /// Triangles, and bytes there are of their indices.
    count: usize,
    size: usize,
    /// Upside down, its front faces are the other way round.
    mirrored: bool,
}

/// The answer is where in the memory the address of the tiles' lists belongs.
fn render(w: &mut Writer, screen: Screen, target: Target, job: &mut Job) -> usize {
    let (width, height, smooth) = (screen.width as u32, screen.height as u32, u32::from(screen.smooth));
    // What every tile does, but for the triangles.
    let each = w.here();
    w.plain(IMPLICIT_TILE);
    w.plain(END_LOADS);
    w.packet(LIST_FORMAT, [bits(0, 2u32)], 1);
    w.packet(INSTANCE, [bits(0, 0u32)], 4);
    w.packet(IMPLICIT_LIST, [bits(0, 0u32)], 1);
    // Lines one after the other (0), as red, green, blue, alpha bytes (27) with red and blue changed over; four samples become one pixel.
    w.packet(STORE, [bits(64, target.address), bits(28, target.pitch), bits(20, 1u32), bits(12, 27u32), bits(10, smooth), bits(0, 0u32)], 12);
    // Not the depths, that happens earlier.
    w.packet(CLEAR, [bits(0, 1u32)], 1);
    w.plain(END_TILE);
    w.plain(RETURN);
    let behind = w.here();

    let size = tile(screen) as u32;
    let (across, down) = (width.div_ceil(size), height.div_ceil(size));
    let mut group = [1, 1];
    while (across.div_ceil(group[0]) * down.div_ceil(group[1])) as usize > SUPER {
        let smaller = usize::from(group[0] >= group[1]);
        group[smaller] += 1;
    }
    let groups = [across.div_ceil(group[0]), down.div_ceil(group[1])];

    job.render[0] = w.here();
    // Depth as a 32 bit float (0), cleared early, more is nearer.
    w.packet(RENDERING, [bits(51, 1u32), bits(45, 1u32), bits(42, smooth), bits(24, height), bits(8, width), bits(0, 0u32)], 8);
    // Black.
    w.packet(RENDERING, [bits(0, 3u32)], 8);
    // One target, 8 bits for each colour (2).
    w.packet(RENDERING, [bits(6, 2u32), bits(0, 1u32)], 8);
    // Depth 0: infinitely far.
    w.packet(RENDERING, [bits(0, 2u32)], 8);
    w.packet(FIRST_BLOCK, [bits(2, 1u32), bits(0, BLOCK_128)], 1);
    let lists_at = w.at + 1;
    w.packet(LISTS, [bits(0, 0u32)], 4);
    w.packet(SUPERTILES, [
        bits(44, down), bits(32, across), bits(24, groups[1]), bits(16, groups[0]), bits(8, group[1] - 1), bits(0, group[0] - 1),
    ], 8);
    // The chip needs two empty tiles before it knows the new format (GFXH-1742 in v3dx_rcl.c).
    for i in 0..2 {
        w.packet(TILE, [bits(0, 0u32)], 3);
        w.plain(END_LOADS);
        w.packet(STORE, [bits(0, 8u32)], 12);
        if i == 0 {
            w.packet(CLEAR, [bits(0, 1u32)], 1);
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
    job.render[1] = w.here();
    // Behind the last command the chip may read on.
    w.bytes(&[0; 64]);
    lists_at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Draw, Kind, Light, Lights, Place, shapes, v3};

    /// Bytes of a packet with its code, by `v3d_packet.xml`.
    fn len(code: u8) -> usize {
        match code {
            FLUSH | START_BINNING | END_RENDERING | RETURN | FLUSH_VCD | END_LOADS | END_TILE | NO_CENTROIDS | ALL_PERSPECTIVE | IMPLICIT_TILE => 1,
            IMPLICIT_LIST | CLEAR | LIST_FORMAT | CACHE | NO_FEEDBACK | BLENDS | LAYERS | FIRST_BLOCK => 2,
            SUPERTILE => 3,
            CONFIG | TILE => 4,
            INSTANCE | SHADER | BLEND | WRITE_MASKS | SAMPLES | OCCLUSION | FLAT | LISTS => 5,
            STENCIL => 6,
            GENERIC_LIST | INDICES | BLEND_COLOUR | CLIP | OFFSET | CLIP_Z | SCALE_XY | SCALE_Z | BINNING | RENDERING | SUPERTILES => 9,
            INDEXED => 10,
            STORE => 13,
            _ => panic!("no packet {code}"),
        }
    }

    fn packets(memory: &[u8], from: u32, to: u32) -> Vec<&[u8]> {
        let (mut at, mut out) = (from as usize, Vec::new());
        while at < to as usize {
            let n = len(memory[at]);
            out.push(&memory[at..at + n]);
            at += n;
        }
        assert_eq!(at, to as usize, "ends with a packet");
        out
    }

    #[test]
    fn lists_are_made_of_whole_packets() {
        let mut memory = vec![0; 2 << 20];
        let mut chip = Chip::new(&mut memory, 0).unwrap();
        let mut b = crate::Builder::new();
        shapes::block(&mut b, v3(-1.0, 0.0, -1.0), v3(1.0, 2.0, 1.0), 0xFFFFFF, 0.0);
        let mesh = chip.load(&mut memory, &b.finish()).unwrap();
        let camera = Camera::looking(v3(0.0, 3.0, 9.0), v3(0.0, 1.0, 0.0), 1.0, 0.1);
        let light = Light {
            to_sun: v3(0.3, 0.8, 0.2).unit(), sunlight: [1.0; 3], skylight: [0.2; 3], zenith: [0.0; 3], away: [0.0; 3], towards: [0.0; 3], haze: 0.0, thin: 0.0, halo: 0.0,
            glitter: 0.0,
        };
        let mut lights = Lights::default();
        lights.sky(&camera);
        lights.water(&camera, 100.0, [0.1; 3]);
        // More than there are indices for.
        (0..QUADS + 5).for_each(|_| lights.glow(&camera, V3::ZERO, 1.0, 0.0, [0.1; 3], 0.0));
        let solid = Draw::solid(mesh, Place::HOME);
        let shadow = How::Shadow { on: V3::ZERO, up: V3::UP, dark: 0.5 };
        let behind = Draw::solid(mesh, Place::at(v3(0.0, 0.0, 50.0)));
        let draws = [solid, behind, Draw { how: How::Mirrored, ..solid }, Draw { how: shadow, ..solid }];
        let frame = Frame { camera, time: 0.0, light, draws: &draws, lights: &lights };
        let start = chip.used().next_multiple_of(PAGE);
        for (screen, tiles) in [(Screen { width: 720, height: 576, smooth: false }, 108), (Screen { width: 720, height: 576, smooth: true }, 207), (Screen { width: 320, height: 256, smooth: false }, 20)] {
            let job = chip.build(&mut memory[start..], start as u32, &frame, screen, Target { address: 0x123_4000, pitch: 5760 }).unwrap();
            assert_eq!((job.draws, job.render[0] > job.bin[1]), (3, true));
            let bin = packets(&memory, job.bin[0], job.bin[1]);
            let count = |code: u8| bin.iter().filter(|p| p[0] == code).count();
            // Three times the mesh, sky, water, and the glow in two parts.
            let water = 1;
            assert_eq!([count(SHADER), count(INDEXED), count(STENCIL), count(CONFIG)], [3 + 1 + water + 2, 3 + 1 + water + 2, 1, 6]);
            assert_eq!(bin.last().unwrap()[0], FLUSH);
            for shader in bin.iter().filter(|p| p[0] == SHADER) {
                let state = u32::from_le_bytes(shader[1..].try_into().unwrap()) & !31;
                assert!(state >= start as u32 && state < job.bin[0]);
            }
            let render = packets(&memory, job.render[0], job.render[1]);
            assert_eq!(render.iter().filter(|p| p[0] == SUPERTILE).count(), tiles);
            let lists = render.iter().find(|p| p[0] == LISTS).unwrap();
            assert_eq!(lists[1..], job.lists[0].to_le_bytes());
            // What each tile does stores to the target.
            let generic = render.iter().find(|p| p[0] == GENERIC_LIST).unwrap();
            let [from, to] = [1, 5].map(|i| u32::from_le_bytes(generic[i..i + 4].try_into().unwrap()));
            let store = *packets(&memory, from, to).iter().find(|p| p[0] == STORE).unwrap();
            assert_eq!(store[9..], 0x123_4000u32.to_le_bytes());
            assert_eq!(u32::from_le_bytes(store[4..8].try_into().unwrap()) >> 4 & 0xF_FFFF, 5760);
        }
        assert!(lights.batches.iter().any(|b| b.kind == Kind::Water));
    }
}
