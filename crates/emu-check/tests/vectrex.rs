//! The Vectrex as a system, with a ROM and cartridges of our own (crates/vectrex/tests/programs), and with real games if there are some.

use std::path::PathBuf;

use flyback_emu::{Alone, Emulator, Game, Input, Mouse, Pad, Progress, Roms, System, Told, Wish};
use flyback_emu_check::{roms, samples};

const RATE: u32 = 48_000;

fn started(name: &str, data: &[u8], roms: &Roms, set: &[(&str, &str)]) -> Emulator {
    let system = System::Vectrex;
    let mut options: Vec<usize> = system.standard().collect();
    for (name, value) in set {
        let at = system.options().iter().position(|o| o.name == *name).unwrap();
        options[at] = system.options()[at].values.iter().position(|v| v == value).unwrap();
    }
    let disks = [data];
    Emulator::load_game(system, &Game { name, disks: if name.is_empty() { &[] } else { &disks }, first: 0, options: &options }, roms, RATE, None).unwrap()
}

fn picture(e: &Emulator) -> (usize, Vec<u32>) {
    let video = e.video();
    let mut all = vec![1; video.width * video.height];
    e.whole(&mut all, &Alone);
    (video.width, all)
}

/// Left, right, top and bottom of what is lit, in parts of the picture.
fn edges(e: &Emulator) -> [f32; 4] {
    let (width, all) = picture(e);
    let lit: Vec<(usize, usize)> = all.iter().enumerate().filter(|(_, p)| **p >> 8 & 0xFF > 0x60).map(|(i, _)| (i % width, i / width)).collect();
    let (x, y) = (width as f32, (all.len() / width) as f32);
    let of = |v: Option<usize>, of: f32| v.unwrap() as f32 / of;
    [of(lit.iter().map(|p| p.0).min(), x), of(lit.iter().map(|p| p.0).max(), x), of(lit.iter().map(|p| p.1).min(), y), of(lit.iter().map(|p| p.1).max(), y)]
}

fn probe(set: &[(&str, &str)]) -> Emulator {
    let mut e = started("probe.vec", &samples(System::Vectrex)[0].1, &roms(), set);
    (0..40).for_each(|_| e.run_frame(&Input::default(), &mut Vec::new()));
    e
}

/// The same picture at the same place in all modes; on its side the left edge of one is the top of the other.
#[test]
fn modes_and_sides() {
    let upright = edges(&probe(&[]));
    for mode in ["480i60", "288p50", "240p60"] {
        for (a, b) in edges(&probe(&[("mode", mode)])).iter().zip(upright) {
            assert!((a - b).abs() < 0.02, "{mode}: {a} instead of {b}");
        }
    }
    // The glass is 548 of 576 lines high there, and here the picture is as wide as that part of the TV set's width: larger by a quarter.
    let ([left, right, top, bottom], larger) = (upright.map(|v| v - 0.5), 20_500.0 / 16_500.0);
    for (side, wanted) in [("left", [top, bottom, -right, -left]), ("right", [-bottom, -top, left, right])] {
        let is = edges(&probe(&[("top", side)])).map(|v| v - 0.5);
        for (i, (is, was)) in is.iter().zip(wanted).enumerate() {
            // From lines to dots and back: a picture of 4:3.
            let want = was * larger * if i < 2 { 0.75 } else { 4.0 / 3.0 };
            assert!((is - want).abs() < 0.02, "{side} {i}: {is} instead of {want}");
        }
    }
}

/// A foil lets one colour through, and a pen can be seen.
#[test]
fn foils_and_the_pen() {
    let sum = |set: &[(&str, &str)]| picture(&probe(set)).1.iter().fold([0u64; 3], |s, p| [16, 8, 0].map(|b| s[(16 - b) / 8] + (p >> b & 0xFF) as u64));
    let [red, green, blue] = sum(&[]);
    assert!(blue >= green && green > red && red * 2 > blue, "{red} {green} {blue}");
    let [red, green, blue] = sum(&[("foil", "green")]);
    assert!(green > 2 * red && green > blue * 3 / 2, "{red} {green} {blue}");
    let [red, green, blue] = sum(&[("foil", "red")]);
    assert!(red > 2 * green && red > 2 * blue, "{red} {green} {blue}");
    assert_ne!(sum(&[("light-pen", "on")]), sum(&[]));
}

/// With the pen in hand the mouse has the first three buttons, too, and without it none.
#[test]
fn the_pens_buttons() {
    for (set, wanted) in [("on", [4, 1, 2]), ("off", [0; 3])] {
        let mut e = probe(&[("light-pen", set)]);
        let clicks = [Mouse { left: true, ..Mouse::default() }, Mouse { right: true, ..Mouse::default() }, Mouse { middle: true, ..Mouse::default() }];
        for (mouse, wanted) in clicks.into_iter().zip(wanted) {
            (0..4).for_each(|_| e.run_frame(&Input { mouse, ..Input::default() }, &mut Vec::new()));
            // Where our ROM puts them: 0 is pressed.
            let mut seen = [0];
            assert!(e.inside().read("memory", 0xC881, &mut seen).is_ready());
            assert_eq!(!seen[0], wanted, "{set}");
        }
    }
}

/// The film beside a cartridge is asked for by its name, and shown; without it the game goes on. Alone it is no cartridge, and that is said.
#[test]
fn a_film_beside_it() {
    let player = include_bytes!("../../vectrex/programs/film.bin");
    let film: Vec<u8> = (0..200u32).flat_map(|i| {
        let mut piece = vec![1, i as u8, 0, i as u8, 0xE0, 0, 0x40];
        piece.resize(0x600, 0);
        piece
    }).collect();
    let show = |there: bool| {
        let (mut e, mut seen) = (started("Film.vec", player, &roms(), &[]), Vec::new());
        for _ in 0..150 {
            e.run_frame(&Input::default(), &mut Vec::new());
            if let Some(Wish::Read { file, from, len }) = e.wants() {
                assert_eq!(file, "vec.bin");
                let from = film.len().min(from as usize);
                e.told(&if there { Told::Read(film[from..film.len().min(from + len)].to_vec()) } else { Told::Failed("no such file".into()) });
            }
            let mut number = [0];
            assert!(e.inside().read("memory", 0x4001, &mut number).is_ready());
            seen.push(number[0]);
        }
        assert_eq!(*e.progress(), Progress::Running);
        seen.dedup();
        seen
    };
    let seen = show(true);
    assert!(seen.len() > 90 && seen.windows(2).skip(1).all(|n| n[1] == n[0] + 1), "{seen:?}");
    assert_eq!(show(false).len(), 1);
    let disks = [&film[..]];
    let options: Vec<usize> = System::Vectrex.standard().collect();
    let alone = Emulator::load_game(System::Vectrex, &Game { name: "vec.bin", disks: &disks, first: 0, options: &options }, &roms(), RATE, None);
    assert!(alone.err().unwrap().to_string().contains("vec.bin is a film for the one beside it"));
}

fn folder() -> Option<PathBuf> {
    let usual = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/luneo-beam/vectrex"));
    std::env::var_os("FLYBACK_VECTREX").map(PathBuf::from).or_else(usual).filter(|p| p.join("bios").is_dir() && p.join("games").is_dir())
}

/// The first file in it that is a game.
fn unpacked(zip: &[u8]) -> Option<Vec<u8>> {
    let mut look = flyback_zip::Look::new(zip.len() as u64);
    let entries = loop {
        let (at, room) = look.rest();
        let n = room.len();
        room.copy_from_slice(&zip[at as usize..][..n]);
        look.add(n);
        if let Some(entries) = look.poll().ok()? {
            break entries;
        }
    };
    let entry = entries.iter().find(|e| System::Vectrex.can_load(&e.name))?;
    let mut unpack = flyback_zip::Unpack::new(entry, 0x1_0000).ok()?;
    while !unpack.step(zip).ok()? {}
    Some(unpack.finish())
}

/// All games of a folder with `bios` and `games`, `FLYBACK_VECTREX` or the usual one, with buttons and sticks that are used: none ends, each draws something,
/// and one that goes on from its state is the same. `SHOTS`, a folder, gets pictures, `MODE` says in which mode; `PICTURES`: so many of each.
#[test]
fn real_games() {
    let Some(folder) = folder() else {
        eprintln!("skipped: FLYBACK_VECTREX names no folder with a Vectrex's ROM and games");
        return;
    };
    let mut roms = Roms::default();
    let mut bios: Vec<_> = std::fs::read_dir(folder.join("bios")).unwrap().map(|f| f.unwrap().path()).collect();
    bios.sort();
    roms.add("exec_rom.bin", &std::fs::read(&bios[0]).unwrap());
    let mut files: Vec<_> = std::fs::read_dir(folder.join("games")).unwrap().map(|f| f.unwrap().path()).collect();
    files.sort();
    let mut games: Vec<Vec<u8>> = vec![Vec::new()];
    games.extend(files.iter().map(|f| std::fs::read(f).unwrap()).map(|f| if f.starts_with(b"PK") { unpacked(&f).expect("a game in it") } else { f }));
    let pictures: u32 = std::env::var("PICTURES").ok().and_then(|n| n.parse().ok()).unwrap_or(1200);
    let mut dark = Vec::new();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6);
    let all: Vec<usize> = std::thread::scope(|s| {
        let work: Vec<_> = (0..threads).map(|t| {
            let (games, roms) = (&games, &roms);
            s.spawn(move || (t..games.len()).step_by(threads).filter(|i| !plays(*i, &games[*i], roms, pictures)).collect::<Vec<_>>())
        }).collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    dark.extend(all);
    // Those for the glasses wait for them.
    assert!(dark.len() <= 3, "nothing to be seen of {dark:?}");
}

/// The free games on the card image, by name.
fn homebrew() -> Vec<(String, Vec<u8>)> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../boot/card/games/vectrex/Homebrew");
    let files = [folder.clone(), folder.join("Demos")].into_iter().flat_map(|f| std::fs::read_dir(f).unwrap()).map(|f| f.unwrap().path());
    let mut all: Vec<_> = files.filter(|f| System::Vectrex.can_load(f.to_str().unwrap())).map(|f| (f.file_name().unwrap().to_str().unwrap().to_string(), std::fs::read(&f).unwrap())).collect();
    all.sort();
    assert_eq!(all.len(), 13);
    all
}

/// Beam takes each of them for a cartridge.
#[test]
fn free_games_are_cartridges() {
    homebrew().iter().for_each(|(name, data)| drop(started(name, data, &roms(), &[])));
}

/// And they run, if the ROM of the machine is there: half a minute each, as above.
#[test]
fn free_games_play() {
    let Some(folder) = folder() else {
        eprintln!("skipped: FLYBACK_VECTREX names no folder with a Vectrex's ROM");
        return;
    };
    let mut roms = Roms::default();
    roms.add("exec_rom.bin", &std::fs::read(folder.join("bios/exec_rom.bin")).unwrap());
    let (games, roms) = (&homebrew(), &roms);
    std::thread::scope(|s| {
        for t in 0..6 {
            s.spawn(move || games.iter().enumerate().skip(t).step_by(6).for_each(|(i, (name, data))| assert!(plays(100 + i, data, roms, 1500), "nothing to be seen of {name}")));
        }
    });
}

/// Whether something was to be seen.
fn plays(number: usize, data: &[u8], roms: &Roms, pictures: u32) -> bool {
    let name = if data.is_empty() { "" } else { "a.vec" };
    let mode = std::env::var("MODE").unwrap_or("576i50".into());
    let set = [("mode", &mode[..])];
    let mut e = started(name, data, roms, &set);
    let (mut seen, mut sound) = (false, Vec::new());
    let input = |i: u32| {
        let mut input = Input::default();
        input.pads[0] = Pad(if i % 50 < 8 && i > 300 { 1 << [4, 5, 6, 7][i as usize / 50 % 4] } else { 0 });
        if i > 600 {
            input.sticks[0] = [(100.0 * (i as f32 / 40.0).sin()) as i8, (90.0 * (i as f32 / 77.0).cos()) as i8];
        }
        input
    };
    for i in 0..pictures {
        sound.clear();
        e.run_frame(&input(i), &mut sound);
        assert!(matches!(e.progress(), Progress::Running), "{number}");
        if i % 150 == 149 {
            let (width, all) = picture(&e);
            seen |= all.iter().filter(|p| **p >> 8 & 0xFF > 0x60).count() > 100;
            if let Some(to) = std::env::var_os("SHOTS") {
                let mut out = format!("P6 {width} {} 255\n", all.len() / width).into_bytes();
                all.iter().for_each(|p| out.extend(&p.to_be_bytes()[1..]));
                std::fs::write(PathBuf::from(to).join(format!("{number:02}-{:05}.ppm", i + 1)), out).unwrap();
            }
        }
    }
    let (state, mut other) = (e.save_state(), started(name, data, roms, &set));
    other.load_state(&state).unwrap();
    for i in pictures..pictures + 60 {
        let mut sounds = [Vec::new(), Vec::new()];
        [&mut e, &mut other].into_iter().zip(&mut sounds).for_each(|(e, s)| e.run_frame(&input(i), s));
        assert!(sounds[0].len() == sounds[1].len(), "{number}");
    }
    assert!(picture(&e) == picture(&other) && e.save_state() == other.save_state(), "{number}: another one after its state");
    seen
}
