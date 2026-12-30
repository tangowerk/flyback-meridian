//! What it costs to go back in a game: `states FILE [ROM-DIR] [SECONDS]`. How large a mark is, how much of it changes, and how long the machine
//! takes to make one and to go back to it, on this computer.

use std::{env, fs, time::Instant};

use luneo_beam_emu::{Emulator, Input, Pad, Progress, Roms, System, rewind::Ring};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(file) = args.first() else { return eprintln!("states FILE [ROM-DIR] [SECONDS]") };
    let mut roms = Roms::default();
    for f in args.get(1).into_iter().flat_map(|dir| fs::read_dir(dir).unwrap()).flatten() {
        if let (Some(name), Ok(data)) = (f.file_name().to_str(), fs::read(f.path())) {
            roms.add(name, &data);
        }
    }
    let pictures = 50 * args.get(2).map_or(20, |s| s.parse().unwrap());
    let mut e = Emulator::load(System::of_file(file).unwrap(), file, &fs::read(file).unwrap(), &roms, 48_000, None).unwrap_or_else(|e| panic!("{e}"));
    let mut sound = Vec::new();
    while *e.progress() == Progress::Starting {
        e.run_frame(&Input::default(), &mut sound);
    }
    for every in [1, 2, 4] {
        let (mut ring, mut first) = (Ring::new(64 << 20), Vec::new());
        let [mut run, mut mark, mut back] = [0; 3];
        let timed = |sum: &mut u128, work: &mut dyn FnMut()| {
            let start = Instant::now();
            work();
            *sum += start.elapsed().as_micros();
        };
        for i in 0..pictures {
            let input = Input { pads: [Pad([Pad::FIRE, Pad::RIGHT, Pad(0), Pad::UP][i as usize / 25 % 4].0); 2], ..Input::default() };
            sound.clear();
            timed(&mut run, &mut || e.run_frame(&input, &mut sound));
            if i % every != 0 {
                continue;
            }
            let mut can = true;
            timed(&mut mark, &mut || can = ring.mark(every, |out| e.mark(out)));
            if !can {
                return println!("no marks; a state has {} KB", e.save_state().len() >> 10);
            }
        }
        let marks = ring.len() as u128;
        let (bytes, pictures) = (ring.bytes(), pictures as u128);
        while !ring.is_empty() {
            timed(&mut back, &mut || e.back_to(ring.back(1).unwrap().0).unwrap());
        }
        e.mark(&mut first);
        println!(
            "every {every}: {} KB, a step {} bytes, 30 s {} KB; a picture {} us, a mark {} us, going back {} us",
            first.len() >> 10, bytes as u128 / marks, (bytes as u128 * 1500 / pictures) >> 10, run / pictures, mark / marks, back / marks
        );
    }
}
