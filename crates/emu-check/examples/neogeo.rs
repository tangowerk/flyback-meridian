//! Plays a game for the Neo Geo as the app does: its .zip is read in pieces from its folder.
//! `make FOLDER` writes a board and cartridges of our own instead.
//! `cargo run --release -p luneo-beam-emu-check --example neogeo BOARD.zip GAME.zip SECONDS OUT.ppm`: BOARD.zip has the board's own chips.

use std::io::{Read, Seek, SeekFrom};

use luneo_beam_emu::rewind::Ring;
use luneo_beam_emu::{Core, Emulator, Game, Input, Pad, Progress, Roms, System, Told, Wish};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [make, folder] = &args[..] && make == "make" {
        use luneo_beam_emu_check::neogeo::{board, busy, cartridge, plain};
        let folder = std::path::Path::new(folder);
        std::fs::write(folder.join("board.zip"), board()).unwrap();
        std::fs::write(folder.join("game.zip"), cartridge(plain)).unwrap();
        std::fs::write(folder.join("busy.zip"), busy()).unwrap();
        // Sprites as if they were encrypted.
        std::fs::write(folder.join("locked.zip"), cartridge(|i| (i.wrapping_mul(0x9E37_79B9) >> 13) as u8)).unwrap();
        return;
    }
    let [board, game, seconds, out] = &args[..] else { panic!("BOARD.zip GAME.zip SECONDS OUT.ppm") };
    let path = std::path::Path::new(game);
    let name = path.file_name().unwrap().to_str().unwrap();
    let known = |system| (system == System::NeoGeo).then_some(Core::NEOGEO);
    let load = || Emulator::load_known(known, System::NeoGeo, &Game { name, disks: &[], first: 0, options: &[] }, &Roms::default(), 48_000, None).expect("it starts");
    let answer = |wish: &Wish| match wish {
        Wish::Names => Told::Names(vec![(name.into(), path.metadata().unwrap().len())]),
        Wish::Time => Told::Time { now: 1_735_689_600, zone: 0 },
        Wish::Read { file, from, len } => {
            let from_board = file.starts_with('/');
            let mut data = Vec::new();
            let mut file = std::fs::File::open(if from_board { std::path::Path::new(board) } else { path }).unwrap();
            file.seek(SeekFrom::Start(*from)).unwrap();
            file.take(*len as u64).read_to_end(&mut data).unwrap();
            Told::Read(data)
        }
        _ => panic!("{wish:?}"),
    };
    let ready = |mut e: Emulator| {
        let mut pictures = 0;
        while *e.progress() == Progress::Starting || pictures < 3 {
            e.run_frame(&Input::default(), &mut Vec::new());
            if let Some(wish) = e.wants() {
                e.told(&answer(&wish));
            }
            pictures += 1;
        }
        println!("{:?} after {pictures} pictures", e.progress());
        e
    };
    let begun = std::time::Instant::now();
    let mut e = ready(load());
    println!("{} ms", begun.elapsed().as_millis());
    let press = |n: usize| {
        let mut input = Input::default();
        input.pads[0] = match n % 120 {
            _ if n < 480 => Pad::default(),
            0..8 if n < 14 * 59 => Pad::SELECT,
            40..48 => Pad::START,
            n if n % 20 < 6 && n > 60 => Pad::FIRE,
            _ => Pad::default(),
        };
        input
    };
    let mut sound = Vec::new();
    let end = seconds.parse::<usize>().unwrap() * 59;
    (0..end).for_each(|n| e.run_frame(&press(n), &mut sound));
    println!("{} samples, loudest {}", sound.len(), sound.iter().map(|s| s[0].unsigned_abs()).max().unwrap_or(0));
    let video = e.video();
    let picture = |e: &Emulator| {
        let mut all = vec![0; video.width * video.height];
        e.whole(&mut all, &luneo_beam_emu::Alone);
        all
    };
    let mut file = format!("P6 {} {} 255\n", video.width, video.height).into_bytes();
    file.extend(picture(&e).iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
    std::fs::write(out, file).unwrap();
    // From a state, from a mark, and in a machine that has just been switched on: all go on in the same way.
    let state = e.save_state();
    let mut mark = Vec::new();
    e.mark(&mut mark);
    println!("a state of {} KB, a mark of {}", state.len() >> 10, mark.len() >> 10);
    let on = |e: &mut Emulator| {
        let mut sound = Vec::new();
        (0..200).for_each(|n| e.run_frame(&press(end + n), &mut sound));
        (picture(e), sound)
    };
    let want = on(&mut e);
    e.load_state(&state).unwrap();
    assert!(on(&mut e).0 == want.0, "another picture after a state");
    e.back_to(&mark).unwrap();
    assert!(on(&mut e) == want, "another picture or sound after a mark");
    let mut other = load();
    other.load_state(&state).unwrap();
    let mut other = ready(other);
    // It has gone on a little already.
    other.load_state(&state).unwrap();
    assert!(on(&mut other).0 == want.0, "another picture in another machine");
    println!("states and marks are right");
    // As the guest keeps them, one for two pictures, for two minutes.
    let (mut ring, mut took) = (Ring::new(32 << 20).expect("memory"), [std::time::Duration::ZERO; 3]);
    let pictures = 120 * 59;
    for n in 0..pictures {
        let start = std::time::Instant::now();
        e.run_frame(&press(end + n), &mut Vec::new());
        took[0] += start.elapsed();
        if n % 2 == 0 {
            let start = std::time::Instant::now();
            ring.mark(2, &mut e);
            took[1] += start.elapsed();
        }
    }
    let (marks, bytes, back) = (ring.len(), ring.bytes(), ring.pictures() / 59);
    let start = std::time::Instant::now();
    while !ring.is_empty() {
        ring.back(1, &mut e);
    }
    took[2] = start.elapsed();
    let us = |i: usize, n: usize| took[i].as_micros() / n.max(1) as u128;
    println!("{marks} marks of {} bytes, {back} s back in {} KB; us: a picture {}, a mark {}, going back {}", bytes / marks.max(1), bytes >> 10, us(0, pictures), us(1, pictures / 2), us(2, marks));
}
