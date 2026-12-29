//! The noise of disk drives as WAV files, to judge it without a Pi: `drives DIR [KICKSTART BASIC,KERNAL,CHARGEN,DOS DISK.adf DISK.d64]`.
//! What the drives of an Amiga did goes into NAME.steps beside them, for tools/drives/reference.py. Without ROMs only what is made up by hand (seek, knock against the stop); with them what the real systems do.

use luneo_beam_emu::drives::{Doings, Mixer, kinds};
use luneo_beam_emu::{Emulator, Game, Input, Progress, Roms, System};
use std::{env, fmt::Write as _, fs, path::Path, sync::LazyLock, time::Instant};

/// Samples a second: 48,000, or what the variable RATE says.
static RATE: LazyLock<u32> = LazyLock::new(|| env::var("RATE").map_or(48_000, |rate| rate.parse().unwrap()));
type Sound = Vec<[i16; 2]>;

fn wav(path: &Path, sound: &Sound) {
    let bytes: Vec<u8> = sound.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend([*RATE, 4 * *RATE].map(u32::to_le_bytes).as_flattened());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((bytes.len() as u32).to_le_bytes());
    wav.extend(bytes);
    fs::write(path, wav).unwrap();
}

/// A line for each drive in each picture: number of the picture, its samples and ticks, which drive, motor, disk, head, and the times of its steps.
fn tell(steps: &mut String, picture: u32, samples: usize, ticks: u32, disk: impl Fn(usize) -> Option<usize>, doings: &Doings) {
    for (place, doing) in doings.0.iter().enumerate() {
        let Some(doing) = doing else { continue };
        write!(steps, "{picture} {samples} {ticks} {place} {} {} {}", doing.motor as u8, disk(place).map_or(-1, |d| d as i32), doing.head).unwrap();
        doing.hits.iter().for_each(|(at, _)| write!(steps, " {at}").unwrap());
        steps.push('\n');
    }
}

/// So many pictures of 20 ms; `each` says what the drives do in one, in microseconds.
fn by_hand(level: usize, pictures: u32, mut each: impl FnMut(u32, &mut Doings)) -> (Sound, String) {
    let mut steps = String::new();
    let mut mixer = Mixer::default();
    mixer.set_level(level);
    mixer.set_rate(*RATE);
    let mut all = Sound::new();
    let mut times = Vec::new();
    for i in 0..pictures {
        let (mut doings, mut sound) = (Doings::default(), vec![[0; 2]; *RATE as usize / 50]);
        each(i, &mut doings);
        tell(&mut steps, i, sound.len(), 20_000, |_| Some(0), &doings);
        let begin = Instant::now();
        mixer.mix(&mut doings, |_| Some(0), 20_000, &mut sound);
        times.push(begin.elapsed());
        all.extend(sound);
    }
    // The middle one, as other programs take their part of the time.
    times.sort_unstable();
    println!("{:?} a picture, 95 of 100 below {:?}", times[times.len() / 2], times[times.len() * 95 / 100]);
    (all, steps)
}

/// Tracks to go to, one after the other, `every` so many microseconds, with a rest between.
fn seek(level: usize, kind: &'static kinds::Kind, every: u32, ways: &[(u16, u16)]) -> (Sound, String) {
    let mut times = Vec::new();
    let mut now = 1_200_000;
    for (from, to) in ways {
        (1..=from.abs_diff(*to)).for_each(|n| { times.push((now, if to > from { from + n } else { from - n })); now += every; });
        now += 400_000;
    }
    by_hand(level, now / 20_000 + 60, |i, doings| {
        let head = times.iter().rfind(|(t, _)| *t / 20_000 <= i).map_or(ways[0].0, |(_, head)| *head);
        let doing = doings.drive(0, kind, i > 10 && i < now / 20_000, head);
        times.iter().filter(|(t, _)| *t / 20_000 == i).for_each(|(t, _)| doing.step(t % 20_000));
    })
}

struct Machine<'a> {
    system: System,
    name: &'a str,
    disks: &'a [&'a [u8]],
    set: &'a [(&'a str, &'a str)],
}

/// Only the drives: the difference to the same machine without them.
fn machine(roms: &Roms, m: &Machine, level: usize, pictures: u32, whole: bool, mut each: impl FnMut(u32, &mut Emulator)) -> (Sound, String) {
    let mut steps = String::new();
    let mut options: Vec<usize> = m.system.standard().collect();
    for (name, value) in m.set {
        let i = m.system.options().iter().position(|o| o.name == *name).unwrap();
        options[i] = m.system.options()[i].values.iter().position(|v| v == value).unwrap();
    }
    let sounds = [0, level].map(|level| {
        let mut e = Emulator::load_game(m.system, &Game { name: m.name, disks: m.disks, first: 0, options: &options }, roms, *RATE, None).unwrap();
        e.set_drive_sound(level);
        let (mut sound, begin) = (Vec::new(), Instant::now());
        for i in 0..pictures {
            each(i, &mut e);
            let before = sound.len();
            e.run_frame(&Input::default(), &mut sound);
            if level == 0 {
                let mut doings = Doings::default();
                e.drives_did(&mut doings);
                tell(&mut steps, i, sound.len() - before, e.video().ticks, |place| e.disk(place), &doings);
            }
        }
        println!("{} at {level}: {:?} a picture, {}", m.name, begin.elapsed() / pictures, if *e.progress() == Progress::Running { "runs" } else { "still starting" });
        sound
    });
    let [off, on] = sounds;
    let sound = if whole { on } else { on.iter().zip(&off).map(|(a, b)| [a[0].saturating_sub(b[0]), a[1].saturating_sub(b[1])]).collect() };
    (sound, steps)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let [dir, files @ ..] = &args[..] else { return eprintln!("drives DIR [KICKSTART C64ROMS DISK.adf DISK.d64]") };
    let dir = Path::new(dir);
    fs::create_dir_all(dir).unwrap();
    for (level, word) in [(1, "soft"), (3, "loud")] {
        let put = |name: &str, (sound, steps): (Sound, String)| {
            wav(&dir.join(format!("{name}-{word}.wav")), &sound);
            if name.starts_with("amiga") {
                fs::write(dir.join(format!("{name}.steps")), steps).unwrap();
            }
        };
        put("amiga-seek", seek(level, &kinds::AMIGA, 4200, &[(0, 79), (79, 40), (40, 41), (41, 42), (42, 43), (43, 0)]));
        put("1541-seek", seek(level, &kinds::C1541, 15_000, &[(0, 34), (34, 36), (36, 38), (38, 68), (68, 0)]));
        let [kickstart, c64, adf, d64] = files else { continue };
        let mut roms = Roms::default();
        for rom in c64.split(',').chain([&kickstart[..]]) {
            assert!(roms.add(Path::new(rom).file_name().unwrap().to_str().unwrap(), &fs::read(rom).unwrap()), "{rom} isn't known");
        }
        let (adf, d64) = (fs::read(adf).unwrap(), fs::read(d64).unwrap());
        let amiga = |set| Machine { system: System::Amiga, name: "a.adf", disks: &[], set };
        let disks = [&adf[..], &adf[..]];
        put("amiga-boot", machine(&roms, &Machine { disks: &disks[..1], ..amiga(&[]) }, level, 1500, true, |_, _| {}));
        put("amiga-boot-fast", machine(&roms, &Machine { disks: &disks[..1], ..amiga(&[("floppy", "fast")]) }, level, 1000, false, |_, _| {}));
        put("amiga-empty", machine(&roms, &Machine { disks: &disks[..1], ..amiga(&[]) }, level, 1000, false, |i, e| if i == 0 { assert!(e.insert(0, None)) }));
        put("amiga-two", machine(&roms, &Machine { disks: &disks, ..amiga(&[("drives", "2")]) }, level, 1000, false, |i, e| if i == 0 { assert!(e.insert(0, None)) }));
        put("c64-load", machine(&roms, &Machine { system: System::C64, name: "a.d64", disks: &[&d64], set: &[] }, level, 1500, false, |_, _| {}));
        // A disk that can't be read where its directory begins: DOS drives the head against the stop and tries again.
        let mut damaged = d64.clone();
        damaged.resize(683 * 256, 0);
        damaged.extend((0..683).map(|sector| if sector == 357 { 3 } else { 1 }));
        put("c64-bump", machine(&roms, &Machine { system: System::C64, name: "a.d64", disks: &[&damaged], set: &[] }, level, 1000, false, |_, _| {}));
    }
}
