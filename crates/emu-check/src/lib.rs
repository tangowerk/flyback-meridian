//! Fixed scenarios and what comes out of them: hashes of picture, sound and memory. expected.txt has those of the
//! original badline (scripts/badline-hashes.sh); our copy without the standard library has to give the same on the PC
//! (tests/same.rs) and on the Pi's processor (bare/, scripts/emu-qemu-test.py). All programs and ROMs in it are free: ours
//! (c64/*.asm), and `heavy` is badline's (MIT OR Apache-2.0).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod amiga;
pub mod ipf;
pub mod mac;
pub mod megadrive;
pub mod neogeo;
pub mod snes;
pub mod songs;

mod cipher;

use alloc::{boxed::Box, vec, vec::Vec};

use badline_core::c64::sid::SidModel;
use badline_core::c64::vic::VicModel;
use badline_core::c64::{C64, Roms as CoreRoms};
use badline_core::media::d64;
use flyback_emu::{Emulator, Input, Machine, Pad, Progress, Roms, System};

pub const KERNAL: &[u8] = include_bytes!("../c64/kernal.bin");
pub const DOS: &[u8] = include_bytes!("../c64/dos.bin");
/// Shows both joysticks at $0600 and $0601, the number of pictures at $0608, the keyboard from $0610.
pub const PROBE: &[u8] = include_bytes!("../c64/probe.prg");
/// The border is red as long as the fire button is down, two pictures later: to see how long that takes.
pub const LAG: &[u8] = include_bytes!("../c64/lag.prg");
const HEAVY: &[u8] = include_bytes!("../c64/heavy.prg");
/// Another cartridge for the machine: what is never used is different.
fn nes_of_its_own() -> Vec<u8> {
    let mut file = NES_PROBE.to_vec();
    file[16 + 0x3F00] ^= 1;
    file
}

/// Shows both controllers, counts its starts and pictures in the memory with the battery.
pub const NES_PROBE: &[u8] = include_bytes!("../nes/probe.nes");
pub const NES_LAG: &[u8] = include_bytes!("../nes/lag.nes");
pub use flyback_spectrum::{Model, made as spectrum};
pub const A2600_PROBE: &[u8] = include_bytes!("../../a2600/programs/probe.bin");
pub const A2600_HEAVY: &[u8] = include_bytes!("../../a2600/programs/heavy.bin");

const NES_HEAVY: &[u8] = include_bytes!("../nes/heavy.nes");
/// A ROM of our own for the machine, and cartridges: crates/vectrex/tests/programs.
const VECTREX_ROM: &[u8] = include_bytes!("../../vectrex/programs/rom.bin");
/// Shows stick and buttons, counts pictures.
const VECTREX_PROBE: &[u8] = include_bytes!("../../vectrex/programs/probe.bin");
const VECTREX_HEAVY: &[u8] = include_bytes!("../../vectrex/programs/heavy.bin");

/// One of 64 KB, the same program in both halves, but only the upper one has the wave that it plays.
fn two_banks() -> Vec<u8> {
    let mut half = include_bytes!("../../vectrex/programs/banked.bin").to_vec();
    half.resize(0x8000, 0xFF);
    let mut all = [&half[..], &half].concat();
    all[0x4000..0x4040].fill(0);
    all[0xC000..0xC020].fill(0x60);
    all[0xC020..0xC040].fill(0xA0);
    all
}
/// Where HEAVY begins.
const HEAVY_START: u16 = 2061;

const JPEG: &[u8] = include_bytes!("../../pictures/tests/files/progressive.jpg");

pub const EXPECTED: &str = include_str!("../expected.txt");
type Scenario = (&'static str, fn() -> u64);
pub const SCENARIOS: [Scenario; 12] = [
    ("heavy", heavy),
    ("ntsc", ntsc),
    ("sid-6581", || sid(SidModel::Mos6581)),
    ("sid-8580", || sid(SidModel::Mos8580)),
    ("program", program),
    ("disk", disk),
    ("chacha", cipher::run),
    ("nes", nes),
    ("snes", snes_scenes),
    ("a2600", a2600),
    ("spectrum", zx),
    ("megadrive", mega),
];

/// The hash in expected.txt.
pub fn expected(name: &str) -> Option<u64> {
    EXPECTED.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')).and_then(|h| u64::from_str_radix(h, 16).ok())
}

/// FNV-1a.
pub struct Hash(pub u64);

impl Default for Hash {
    fn default() -> Self {
        Hash(0xcbf2_9ce4_8422_2325)
    }
}

impl Hash {
    pub fn add(&mut self, bytes: impl IntoIterator<Item = u8>) {
        self.0 = bytes.into_iter().fold(self.0, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    }
}

/// Letters that can be told apart, not Commodore's.
fn letters() -> Vec<u8> {
    (0..0x1000u32).map(|i| if i / 8 % 128 == 32 { 0 } else { ((i / 8 + 1).wrapping_mul(0x9e37_79b1) >> (i % 8 * 3)) as u8 }).collect()
}

/// Our free ROMs under the names of the real ones.
pub fn roms() -> Roms {
    let mut roms = Roms::default();
    for (name, data) in [("basic.rom", &[0; 0x2000][..]), ("kernal.rom", KERNAL), ("chargen.rom", &letters()), ("dos1541.rom", DOS), ("vectrex.rom", VECTREX_ROM), ("48.rom", &spectrum::rom(Model::K48)), ("128.rom", &spectrum::rom(Model::K128))] {
        assert!(roms.add(name, data), "{name}");
    }
    roms.put(&System::Amiga.roms()[0], &amiga::rom());
    roms
}

/// A disk with a file of `size` bytes: PROBE and then numbers.
pub fn image(size: usize) -> Vec<u8> {
    let mut file = PROBE.to_vec();
    file.extend((file.len()..size).map(|i| (i * 7 / 8) as u8));
    d64::build("TEST", b"LB", &[("PROBE", &file)]).expect("fits")
}

/// Games of our own for every system, one for each way to load something: tests/every.rs runs them all. The last one is what the
/// system can do at its slowest, if there is such a game.
pub fn samples(system: System) -> Vec<(&'static str, Vec<u8>)> {
    match system {
        System::C64 => vec![("probe.prg", PROBE.to_vec()), ("probe.d64", image(3000)), ("heavy.prg", HEAVY.to_vec())],
        System::Amiga => {
            use amiga::Kind::*;
let mut all: Vec<_> = [("probe.adf", Plain), ("heavy.adf", Heavy), ("writes.adf", Writes)].map(|(name, kind)| (name, amiga::disk(kind))).into();
            all.push(("laced.adf", amiga::laced()));
            all.push(("bits.adf", amiga::extended(&amiga::disk(Writes))));
            all.push(("flux.scp", amiga::scp(&amiga::disk(Plain))));
            all.push(("original.ipf", amiga::ipf(&amiga::disk(Writes), crate::ipf::SPS)));
            all
        },
        System::Pc => vec![("boot.img", pc_disk())],
        System::Nes => vec![("probe.nes", NES_PROBE.to_vec()), ("probe (Europe).nes", nes_of_its_own()), ("heavy.nes", NES_HEAVY.to_vec())],
        // Without a file.
        System::Ringlet | System::Weather => vec![("", Vec::new())],
        System::Radio => vec![("", Vec::new()), ("one.m3u", b"http://radio.example/one.mp3\n".to_vec()), ("two.pls", b"[playlist]\nFile1=http://radio.example/one\nTitle1=One\nFile2=http://radio.example/two\n".to_vec())],
        System::Player => songs::all(),
        System::Viewer => vec![("screen.bmp", bitmap(320, 200)), ("small.jpg", JPEG.to_vec()), ("photo.bmp", bitmap(1500, 1000))],
        // Its games come in pieces, and its program is a file: tests/neogeo.rs.
        System::NeoGeo => Vec::new(),
        // The same, and it needs a ROM: tests/mac.rs.
        System::Mac => Vec::new(),
        // Nothing without its data and the graphics chip: crates/emu/src/meridian.rs.
        System::Meridian => Vec::new(),
        // One that starts without a file, too.
        System::Vectrex => vec![("probe.vec", VECTREX_PROBE.to_vec()), ("", Vec::new()), ("banks.bin", two_banks()), ("heavy.gam", VECTREX_HEAVY.to_vec()), ("memory.vec", include_bytes!("../../vectrex/programs/memory.bin").to_vec())],
        System::Snes => vec![("probe.sfc", snes::probe(false)), ("probe.smc", snes::probe(true)), ("laced.sfc", snes::laced()), ("ground.sfc", snes::ground()), ("heavy.sfc", snes::heavy()), ("second.sfc", snes::second()), ("drawn.sfc", snes::drawn())],
        // The second one is for 50 Hz and has paddles.
        System::A2600 => vec![("probe.a26", A2600_PROBE.to_vec()), ("paddles.bin", include_bytes!("../../a2600/programs/paddles.bin").to_vec()), ("heavy.a26", A2600_HEAVY.to_vec())],
        // Without a file, too. The tapes are loaded first, the second one by a loader of its own.
        System::Spectrum => vec![("", Vec::new()), ("probe.tap", spectrum::tap(spectrum::PROBE)), ("fast (128K).tzx", spectrum::fast_tape(spectrum::PROBE)), ("probe.sna", spectrum::sna(spectrum::PROBE)), ("heavy.z80", spectrum::z80(Model::K128, spectrum::HEAVY))],
        System::MegaDrive => vec![("probe.md", megadrive::probe(b"E  ", false)), ("laced.bin", megadrive::probe(b"U  ", true)), ("heavy.md", megadrive::heavy(b"U  "))],
        System::Story => Vec::new(),
        System::Probe => vec![("one.prb", b"PRB1\x40\x80\xc0\0".to_vec()), ("other.prb", b"PRB1\x20\x10\x80\0".to_vec())],
        _ => Vec::new(),
    }
}

/// A small hard disk with a program in its first sector, that of crates/pc/tests/boot.asm: letters, colours, and it waits for keys.
fn pc_disk() -> Vec<u8> {
    let mut disk = include_bytes!("../../pc/tests/boot.bin").to_vec();
    disk.resize(1 << 20, 0);
    disk
}

/// A picture with a circle, as a BMP.
fn bitmap(width: u32, height: u32) -> Vec<u8> {
    let mut data = b"BM".to_vec();
    [0, 0, 54, 40, width, height, 24 << 16 | 1, 0, 0, 0, 0, 0, 0].iter().for_each(|n: &u32| data.extend(n.to_le_bytes()));
    for y in 0..height {
        for x in 0..width {
            let far = x.abs_diff(width / 2).pow(2) + y.abs_diff(height / 2).pow(2);
            data.extend([(x * 255 / width) as u8, (y * 255 / height) as u8, if far < height * height / 9 { 230 } else { 40 }]);
        }
        data.resize(54 + (data.len() - 54).next_multiple_of(4), 0);
    }
    data
}

/// Picture, sound and memory of `frames` pictures, with a copy that runs ahead and a state on the way.
fn core(mut m: Box<C64>, frames: u32, mut each: impl FnMut(&mut C64, u32)) -> u64 {
    let mut hash = Hash::default();
    for i in 0..frames {
        each(&mut m, i);
        let frame = m.bus.vic.frame;
        while m.bus.vic.frame == frame {
            m.tick();
        }
        m.sync_drives();
        let (middle, side) = m.take_audio_stereo();
        hash.add(middle.iter().chain(&side).flat_map(|s| s.to_bits().to_le_bytes()));
        hash.add(m.bus.vic.last_frame.iter().copied());
        if i == frames / 2 {
            hash.add(m.run_ahead(1).bus.vic.last_frame.iter().copied());
            let state = m.save_state();
            *m = C64::from_state(&state).expect("its own state");
        }
    }
    hash.add(m.bus.ram.iter().copied());
    hash.0
}

fn powered() -> Box<C64> {
    Box::new(C64::new(CoreRoms::new(&[0; 0x2000], KERNAL, &letters()).expect("sizes")))
}

fn heavy_on(model: VicModel) -> u64 {
    let mut m = powered();
    m.set_vic_model(model);
    m.set_audio_rate(48_000);
    m.run_cycles(200_000);
    m.load_prg(HEAVY).expect("fits");
    m.cpu.set_pc(HEAVY_START);
    core(m, 100, |_, _| {})
}

/// Sprites in every line, raster interrupts, three voices, a filter that moves.
fn heavy() -> u64 {
    heavy_on(VicModel::Mos6569)
}

fn ntsc() -> u64 {
    heavy_on(VicModel::Mos6567R8)
}

/// The sound chip alone goes through all it can: every waveform and mix of them, ring, sync, all filters, all of the filter's
/// range. Its tables come from the mathematical functions that differ between machines.
fn sid(model: SidModel) -> u64 {
    let mut m = powered();
    m.set_sid_model(model);
    m.set_audio_rate(44_100);
    m.run_cycles(200_000);
    let mut random = 0x1234_5678u32;
    core(m, 100, |m, i| {
        for step in 0..8 {
            let mut next = || {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                random as u8
            };
            let mut writes = vec![(0xd415, next() & 7), (0xd416, (i * 8 + step) as u8), (0xd417, next()), (0xd418, next() | 8)];
            for voice in [0xd400, 0xd407, 0xd40e] {
                writes.extend((0..4).map(|r| (voice + r, next())));
                writes.extend([(voice + 5, next() & 0x77), (voice + 6, next() | 0x80), (voice + 4, next() & 0xf7 | 1)]);
            }
            for (register, value) in writes {
                badline_core::machine::Machine::poke(m, register, value);
            }
            m.run_cycles(1500);
        }
    })
}

/// Pictures, sound, state and copy as the kernel gets them from crates/emu.
fn emulator(system: System, name: &str, data: &[u8], frames: u32, write: bool) -> u64 {
    let mut e = Emulator::load(system, name, data, &roms(), 48_000, None).expect(name);
    // Not the C64's, and the original has none.
    e.set_drive_sound(0);
    let mut hash = Hash::default();
    let mut sound = Vec::new();
    let mut line = vec![0; e.video().width.max(384)];
    let mut show = |e: &dyn Machine, hash: &mut Hash| {
        for y in 0..e.video().height {
            e.line(y, &mut line);
            hash.add(line.iter().flat_map(|c| c.to_le_bytes()));
        }
    };
    for _ in 0..2000 {
        if *e.progress() != Progress::Starting {
            break;
        }
        e.run_frame(&Input::default(), &mut sound);
        // How long it takes is part of it, all of its pictures would take too long.
        hash.add([1]);
    }
    assert_eq!(*e.progress(), Progress::Running);
    for i in 0..frames {
        let mut input = held(i);
        if write && i / 8 == 3 {
            // PROBE writes to the disk.
            input = Input::default();
            input.keys.set(0x1a, true);
        }
        e.run_frame(&input, &mut sound);
        show(&*e, &mut hash);
        if i % 16 == 8 {
            show(&*e.ahead(2, &input), &mut hash);
            let state = e.save_state();
            e.load_state(&state).expect("its own state");
        }
    }
    hash.add(sound.iter().flatten().flat_map(|s| s.to_le_bytes()));
    hash.add(e.save_changes().iter().flatten().copied());
    hash.0
}

/// Every direction and button in turn, and some keys.
fn held(i: u32) -> Input {
    let mut input = Input { pads: [Pad(1 << (i / 4 % 5)), Pad(1 << (i / 3 % 5))], ..Default::default() };
    input.keys.set(0x04 + (i / 2 % 20) as u8, true);
    input
}

/// Everything on, with interrupts by lines and samples, on one console; the controllers and the memory of the cartridge on the other.
fn nes() -> u64 {
    emulator(System::Nes, "heavy.nes", NES_HEAVY, 60, false) ^ emulator(System::Nes, "probe (Europe).nes", NES_PROBE, 60, false).rotate_left(1)
}

/// Everything that its chips for the picture can do, both halves of pictures, and the two largest chips of cartridges.
/// Everything there is in each line, paddles, and the picture that the joystick moves.
fn a2600() -> u64 {
    [("heavy.a26", A2600_HEAVY), ("probe.a26", A2600_PROBE), ("probe (Europe).a26", A2600_PROBE)].iter().fold(0, |all: u64, (name, data)| all.rotate_left(1) ^ emulator(System::A2600, name, data, 60, false))
}

/// Both machines, tapes of both kinds, and as much as there can be.
fn zx() -> u64 {
    samples(System::Spectrum).iter().fold(0, |all: u64, (name, data)| all.rotate_left(1) ^ emulator(System::Spectrum, name, data, 60, false))
}

fn mega() -> u64 {
    samples(System::MegaDrive).iter().fold(0, |all: u64, (name, data)| all.rotate_left(1) ^ emulator(System::MegaDrive, name, data, 60, false))
}

fn snes_scenes() -> u64 {
    [("heavy.sfc", snes::heavy()), ("laced.sfc", snes::laced()), ("second.sfc", snes::second()), ("drawn.sfc", snes::drawn())].iter().fold(0, |all: u64, (name, data)| all.rotate_left(1) ^ emulator(System::Snes, name, data, 60, false))
}

fn program() -> u64 {
    emulator(System::C64, "PROBE.PRG", PROBE, 48, false)
}

fn disk() -> u64 {
    emulator(System::C64, "probe.d64", &image(3000), 140, true)
}
