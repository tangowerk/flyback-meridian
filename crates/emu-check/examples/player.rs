//! Plays a song with the music player: `player FILE DIR SECONDS [PLAN]` writes DIR/sound.wav and a picture of every second (PPM). The other
//! songs in the file's folder are its folder. `player make DIR` writes the songs that the tests use.
//!
//! PLAN: `2:tab,5:right,7:down*3`: from this second on for a tenth of one, `down*3` for three seconds. Keys by name or usage (`2b`).

use luneo_beam_emu::{Emulator, Input, Progress, Roms, System, Told, Wish};
use std::{env, fs, path::Path, time::{Duration, Instant}};

fn key(name: &str) -> u8 {
    match name {
        "right" => 0x4F,
        "left" => 0x50,
        "down" => 0x51,
        "up" => 0x52,
        "ok" => 0x28,
        "space" => 0x2C,
        "tab" => 0x2B,
        "home" => 0x4A,
        "back" => 0x4B,
        "forth" => 0x4E,
        "escape" => 0x29,
        other => u8::from_str_radix(other, 16).expect("a key"),
    }
}

/// What the kernel does with wishes.
fn answer(wish: Wish, folder: &Path) -> Told {
    match wish {
        Wish::Names => {
            let files = fs::read_dir(folder).unwrap().flatten().filter(|f| System::Player.can_load(&f.file_name().to_string_lossy()));
            let mut names: Vec<_> = files.map(|f| (f.file_name().to_string_lossy().into_owned(), f.metadata().unwrap().len())).collect();
            names.sort_by_key(|(n, _)| n.to_lowercase());
            Told::Names(names)
        }
        Wish::Read { file, from, len } => match fs::read(folder.join(&file)) {
            Ok(data) => Told::Read(data.iter().skip(from as usize).take(len).copied().collect()),
            Err(why) => Told::Failed(why.to_string()),
        },
        Wish::Write { .. } | Wish::Journal => Told::Failed("never asked for".into()),
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let [make, dir] = &args[..]
        && make == "make"
    {
        return luneo_beam_emu_check::songs::all().into_iter().for_each(|(name, data)| fs::write(Path::new(dir).join(name), data).unwrap());
    }
    let [file, dir, seconds, plan @ ..] = &args[..] else { return eprintln!("player FILE DIR SECONDS [PLAN]") };
    let (file, dir) = (Path::new(file), Path::new(dir));
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let plan: Vec<(f32, f32, u8)> = plan.iter().flat_map(|p| p.split(',')).map(|step| {
        let (at, what) = step.split_once(':').expect("SECOND:KEY");
        let (what, long) = what.split_once('*').unwrap_or((what, "0.1"));
        (at.parse().unwrap(), long.parse().unwrap(), key(what))
    }).collect();
    let name = file.file_name().unwrap().to_str().unwrap();
    let mut e = Emulator::load(System::of_file(name).expect("a song"), name, &fs::read(file).unwrap(), &Roms::default(), 48_000, None).unwrap();
    let (mut sound, mut times, mut lines) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..(seconds.parse::<f32>().unwrap() * 50.08) as usize {
        let now = i as f32 / 50.08;
        let mut input = Input::default();
        plan.iter().filter(|(at, long, _)| (*at..at + long).contains(&now)).for_each(|p| input.keys.set(p.2, true));
        let begin = Instant::now();
        e.run_frame(&input, &mut sound);
        let ran = begin.elapsed();
        let video = e.video();
        let mut picture = vec![0; video.width * video.height];
        picture.chunks_exact_mut(video.width).enumerate().for_each(|(y, line)| e.line(y, line));
        let took = begin.elapsed();
        times.push(took);
        lines.push(took - ran);
        if let Some(wish) = e.wants() {
            e.told(&answer(wish, folder));
        }
        if i % 50 == 25 {
            let mut out = format!("P6\n{} {}\n255\n", video.width, video.height).into_bytes();
            out.extend(picture.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            fs::write(dir.join(format!("{:04}.ppm", i / 50)), out).unwrap();
        }
        if *e.progress() == Progress::Over {
            println!("over after {now} s");
            break;
        }
    }
    // The middle one, as other programs take their part of the time.
    let middle = |times: &mut Vec<Duration>| {
        times.sort_unstable();
        times[times.len() / 2]
    };
    println!("{:?} per picture, {:?} of it for its lines; state of {} KB", middle(&mut times), middle(&mut lines), e.save_state().len() >> 10);
    let bytes: Vec<u8> = sound.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend([48_000u32, 192_000].map(u32::to_le_bytes).as_flattened());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((bytes.len() as u32).to_le_bytes());
    wav.extend(bytes);
    fs::write(dir.join("sound.wav"), wav).unwrap();
}
