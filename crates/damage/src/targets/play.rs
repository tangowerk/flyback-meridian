//! Games, disks and states of the emulators. They run as guests: what goes wrong there ends the game, not the system.

#![expect(clippy::single_range_in_vec_init, reason = "parts of files, of which there may be one")]

use super::{Input, KB, MB};
use crate::Target;
use flyback_emu::{Core, Emulator, Game, Input as Hands, Pad, Progress, Roms, System, Told, Wish};
use flyback_emu_check::{amiga, ipf, mac, neogeo, roms, samples};
use std::ops::Range;
use std::sync::LazyLock;

const GUEST: usize = 32 * MB;
/// Of an app that is a file.
const LARGE: usize = 128 * MB;

pub const ALL: &[Target] = &[
    Target { name: "c64", seeds: || seeds(&C64), run: |d| play(&C64, d), longest: 14 * KB, memory: GUEST, cases: 20 },
    Target { name: "nes", seeds: || seeds(&NES), run: |d| play(&NES, d), longest: 9 * KB, memory: GUEST, cases: 60 },
    Target { name: "amiga", seeds: || seeds(&AMIGA), run: |d| play(&AMIGA, d), longest: 9 * KB, memory: GUEST, cases: 20 },
    Target { name: "pc", seeds: || seeds(&PC), run: |d| play(&PC, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "neogeo", seeds: || seeds(&NEOGEO), run: |d| play(&NEOGEO, d), longest: 4 * KB, memory: LARGE, cases: 20 },
    Target { name: "mac", seeds: || seeds(&MAC), run: |d| play(&MAC, d), longest: 4 * KB, memory: LARGE, cases: 20 },
    Target { name: "vectrex", seeds: || seeds(&VECTREX), run: |d| play(&VECTREX, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "a2600", seeds: || seeds(&A2600), run: |d| play(&A2600, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "spectrum", seeds: || seeds(&SPECTRUM), run: |d| play(&SPECTRUM, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "snes", seeds: || seeds(&SNES), run: |d| play(&SNES, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "megadrive", seeds: || seeds(&MEGADRIVE), run: |d| play(&MEGADRIVE, d), longest: 4 * KB, memory: GUEST, cases: 20 },
    Target { name: "player", seeds: || seeds(&PLAYER), run: |d| play(&PLAYER, d), longest: 14 * KB, memory: GUEST, cases: 40 },
];

struct Sample {
    system: System,
    name: &'static str,
    data: Vec<u8>,
    /// This much of it is part of the input: first what says how the rest is laid out.
    parts: Vec<Range<usize>>,
}

fn sample(system: System, name: &'static str, data: Vec<u8>, parts: &[Range<usize>]) -> Sample {
    let mut parts: Vec<_> = parts.iter().map(|p| p.start.min(data.len())..p.end.min(data.len())).collect();
    parts.retain(|p| !p.is_empty());
    Sample { system, name, data, parts }
}

fn all_of(system: System, parts: &[Range<usize>]) -> Vec<Sample> {
    samples(system).into_iter().filter(|s| !s.0.starts_with("heavy")).map(|(name, data)| sample(system, name, data, parts)).collect()
}

const ALL_OF_IT: Range<usize> = 0..12 * KB;

static C64: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    use badline_core::media::crt::{Chip, ChipKind, Crt};
    // The list of files and the map of free blocks are in the middle, and the program is where there was room.
    let mut all: Vec<_> = samples(System::C64).into_iter().take(1).map(|(n, d)| sample(System::C64, n, d, &[ALL_OF_IT])).collect();
    all.push(sample(System::C64, "probe.d64", flyback_emu_check::image(3000), &[0x16500..0x16900, 0x15400..0x16500]));
    for hardware in [0, 5, 19, 32] {
        let chip = |bank| Chip { kind: ChipKind::Rom, bank, load: 0x8000, data: flyback_emu_check::PROBE.iter().copied().chain(std::iter::repeat(0)).take(0x2000).collect() };
        let cartridge = Crt { version: 0x100, hw_type: hardware, hw_subtype: 0, exrom: false, game: true, name: "PROBE".into(), chips: vec![chip(0), chip(1)] };
        all.push(sample(System::C64, "probe.crt", cartridge.to_bytes(), &[0..0x60, 0x2050..0x2070]));
    }
    all
});
static NES: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::Nes, &[0..KB, 0x3F00..0x4010]));
static AMIGA: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    let mut all = all_of(System::Amiga, &[0..3 * KB]);
    all.push(sample(System::Amiga, "first.adf", amiga::first_extended(&amiga::disk(amiga::Kind::Writes)), &[0..KB]));
    all.push(sample(System::Amiga, "caps.ipf", amiga::ipf(&amiga::disk(amiga::Kind::Writes), ipf::CAPS), &[0..3 * KB]));
    all
});
static PC: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::Pc, &[0..KB]));
static NEOGEO: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    let (game, board) = (neogeo::cartridge(neogeo::plain), neogeo::board());
    let end = |d: &[u8]| d.len().saturating_sub(700)..d.len();
    let (a, b) = (end(&game), end(&board));
    vec![sample(System::NeoGeo, "a.zip", game, &[a, 0..400]), sample(System::NeoGeo, "neogeo.zip", board, &[b, 0..400])]
});
static MAC: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    // The program of the ROM is right behind its first two numbers.
    vec![sample(System::Mac, "disk.img", mac::disk(true), &[0..2 * KB]), sample(System::Mac, "quadra800.rom", mac::rom(), &[0..2 * KB])]
});
static A2600: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::A2600, &[0..KB]));
static SPECTRUM: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::Spectrum, &[0..KB]));
// Vectors and header, and the beginning of the program.
static MEGADRIVE: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::MegaDrive, &[0x100..0x200, 0..3 * KB]));
static VECTREX: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::Vectrex, &[0..KB]));
// Its program, and the header at the end of the first bank.
static SNES: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    use flyback_emu_check::snes::{chip, clocked, second};
    let parts = [0x7FB0..0x8000, 0..3 * KB];
    let mut all = all_of(System::Snes, &parts);
    // The other chips, by the bytes in front of the header, for banks, chip, ROM and RAM.
    let with = |sub: u8, how: [u8; 4]| {
        let mut rom = second();
        rom[0x7FBF] = sub;
        rom[0x7FD5..0x7FD9].copy_from_slice(&how);
        rom
    };
    let large = [("cx4.sfc", with(0x10, [0x20, 0xF3, 9, 0])), ("st010.sfc", with(1, [0x30, 0xF6, 9, 2])), ("obc1.sfc", with(0, [0x20, 0x25, 9, 3])), ("sdd1.sfc", with(0, [0x22, 0x45, 9, 3])), ("spc7110.sfc", with(0, [0x2A, 0xF9, 9, 3]))];
    all.extend([("chip.sfc", chip()), ("clock.sfc", clocked())].into_iter().chain(large).map(|(name, rom)| sample(System::Snes, name, rom, &parts)));
    all
});
static PLAYER: LazyLock<Vec<Sample>> = LazyLock::new(|| all_of(System::Player, &[ALL_OF_IT]));

/// Which one, what else happens to it, and its parts.
fn seeds(all: &[Sample]) -> Vec<Vec<u8>> {
    let one = |(i, s): (usize, &Sample)| -> Vec<u8> { [i as u8, 0, 0, 0].into_iter().chain(s.parts.iter().flat_map(|p| s.data[p.clone()].iter().copied())).collect() };
    let mut out: Vec<_> = all.iter().enumerate().map(one).collect();
    // With a damaged state, too.
    for i in 0..all.len() {
        let mut more = out[i].clone();
        (more[1], more[2], more[3]) = (1, 40, 7);
        out.push(more);
    }
    out
}

fn play(all: &[Sample], data: &[u8]) {
    let mut input = Input(data);
    let (which, how, cut, seed) = (input.byte() as usize % all.len(), input.byte(), input.byte(), input.byte());
    let s = &all[which];
    let mut data = s.data.clone();
    for p in &s.parts {
        let new = input.take(p.len());
        data[p.clone()][..new.len()].copy_from_slice(new);
    }
    if how & 2 != 0 {
        data.truncate(data.len() * cut as usize / 256);
    }
    if s.name.ends_with(".ipf") && how & 4 == 0 {
        ipf::mend(&mut data);
    }
    let known = |system| match system {
        System::NeoGeo => Some(Core::NEOGEO),
        System::Mac => Some(Core::MAC),
        _ => flyback_emu::all(system),
    };
    let mut own = Roms::default();
    if s.system == System::Mac {
        own.add("quadra800.rom", if s.name.ends_with(".rom") { &data } else { &all[1].data });
    }
    let roms = if s.system == System::Mac { &own } else { &*ROMS };
    let load = |changes: Option<&[u8]>| {
        let (disks, none) = ([&data[..]], []);
        let name = match s.system {
            System::NeoGeo => "a.zip",
            System::Mac => all[0].name,
            _ => s.name,
        };
        let game = Game { name, disks: if matches!(s.system, System::NeoGeo | System::Mac) { &none } else { &disks }, first: 0, options: &[] };
        Emulator::load_known(known, s.system, &game, roms, 48_000, changes)
    };
    let Ok(mut e) = load(None) else { return };
    let run = |e: &mut Emulator, pictures: usize| {
        let (mut sound, mut line) = (Vec::new(), vec![0; 768]);
        for i in 0..pictures {
            let mut hands = Hands::default();
            hands.pads[0] = Pad(1 << (i % 12));
            sound.clear();
            e.run_frame(&hands, &mut sound);
            let video = e.video();
            assert!((1..=768).contains(&video.width) && (1..=576).contains(&video.height), "{video:?}");
            e.line(i % video.height, &mut line);
            if let Some(wish) = e.wants() {
                e.told(&answer(s, all, &data, wish));
            }
            if let Progress::Failed(why) = e.progress() {
                assert!(!why.is_empty());
                break;
            }
        }
    };
    let pictures = if matches!(s.system, System::NeoGeo | System::Mac) { 45 } else { 20 };
    run(&mut e, pictures);
    let changes = e.save_changes();
    let mut state = e.save_state();
    let done = e.load_state(&state);
    // One whose disk is broken stays as it is.
    assert!(done.is_ok() || matches!(e.progress(), Progress::Failed(_)), "its own state: {done:?}");
    if how & 1 != 0 && !state.is_empty() {
        let mut random = crate::random::Random(seed as u64 * 256 + cut as u64);
        for _ in 0..1 + seed % 8 {
            let near = [state.len(), 64, 1024][random.below(3)].min(state.len());
            state[random.below(near)] = [0, 0xFF, 0x7F, random.number() as u8][random.below(4)];
        }
        if seed & 0x40 != 0 {
            state.truncate(random.below(state.len()));
        }
        _ = e.load_state(&state);
        run(&mut e, 6);
        _ = e.save_state();
    }
    if changes.is_some()
        && let Ok(mut again) = load(changes.as_deref())
    {
        run(&mut again, 2);
    }
}

static ROMS: LazyLock<Roms> = LazyLock::new(roms);

fn answer(s: &Sample, all: &[Sample], data: &[u8], wish: Wish) -> Told {
    let read = |from: &[u8], at: u64, len: usize| {
        let at = from.len().min(at as usize);
        Told::Read(from[at..from.len().min(at.saturating_add(len))].to_vec())
    };
    // The Neo Geo has two files: one is damaged, the other one whole.
    let file = |name: &str| if s.system != System::NeoGeo || s.name == name { data } else { all.iter().find(|a| a.name == name).map_or(data, |a| &a.data[..]) };
    match wish {
        Wish::Names if s.system == System::Mac => Told::Names(vec![(all[0].name.into(), if s.name.ends_with(".rom") { &all[0].data[..] } else { data }.len() as u64)]),
        Wish::Names => Told::Names(vec![("other.zip".into(), 1), (s.name.into(), data.len() as u64), ("A.ZIP".into(), file("a.zip").len() as u64)]),
        Wish::Read { file: f, from, len } if f == "/roms/neogeo/neogeo.zip" => read(file("neogeo.zip"), from, len),
        Wish::Journal => Told::Journal { size: 8 << 20, whose: 1, seed: 1, note: String::new() },
        Wish::Write { .. } => Told::Written,
        // The Macintosh's disk is damaged or its ROM, and there is no other one.
        Wish::Read { from, len, .. } if s.system == System::Mac => read(if s.name.ends_with(".rom") { &all[0].data } else { data }, from, len),
        Wish::Read { file: f, from, len } if f == "a.zip" || f == s.name => read(file("a.zip"), from, len),
        // A program of the right size for a chip: ours, and behind it what the file says.
        Wish::Read { file: f, from, len } if f.starts_with("/roms/snes/") => {
            let mut program = flyback_emu_check::snes::chip_program();
            if f.contains("/st") {
                program = data.iter().copied().cycle().take(16384 * 3 + 2048 * 2).collect();
            } else {
                program[64..].iter_mut().zip(data).for_each(|(to, b)| *to = *b);
            }
            read(&program, from, len)
        }
        Wish::Time => Told::Time { now: 1_800_000_000, zone: 60 },
        _ => Told::Failed("not here".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_start() {
        for all in [&C64, &NES, &AMIGA, &PC, &NEOGEO, &MAC, &VECTREX, &A2600, &SPECTRUM, &SNES, &PLAYER] {
            for (s, seed) in all.iter().zip(seeds(all)) {
                let begin = std::time::Instant::now();
                let room = if s.system == System::Mac { LARGE } else { GUEST };
                assert!(crate::memory::most(|| play(all, &seed)).1 < room, "{}", s.name);
                eprintln!("{}: {:?}, {} bytes", s.name, begin.elapsed(), seed.len());
            }
        }
    }
}
