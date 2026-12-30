//! One picture of each game, side by side, to see at a glance which don't start: `sheet OUT.ppm SECONDS FILE...`. Start and A are pressed now and then; a name that
//! has "(Europe)" gets a PAL console. Says which are not loaded, have stopped, show one colour only, or are silent.

use std::{env, fs, sync::Mutex, sync::atomic::{AtomicUsize, Ordering}, time::Instant};

use luneo_beam_nes::{Config, Nes, Region, buttons, palette};

const ACROSS: usize = 12;

fn play(file: &str, seconds: u32) -> (Vec<u32>, String) {
    let name = file.rsplit('/').next().unwrap();
    let region = if ["(Europe)", "(Spain)", "(Australia)", "(Germany)"].iter().any(|r| name.contains(r)) { Region::Pal } else { Region::Ntsc };
    let mut nes = match Nes::new(&fs::read(file).unwrap(), Config { region, ..Config::default() }) {
        Ok(nes) => nes,
        Err(why) => return (vec![0xFF_0000; 256 * 240], format!("NOT LOADED {name}: {why}")),
    };
    nes.set_sound_rate(48_000);
    let (mut sound, mut loudest, mut many) = (Vec::new(), 0, 0);
    let (begin, mut longest) = (Instant::now(), 0.0f64);
    let pictures = seconds * 60;
    for i in 0..pictures {
        // Not at the end: a menu or the game itself is to be seen.
        let held = match i % 180 {
            100..105 => buttons::START,
            160..165 if i > pictures / 2 => buttons::A,
            _ if i > pictures * 3 / 4 => buttons::RIGHT,
            _ => 0,
        };
        nes.hold([held, 0]);
        sound.clear();
        let begin = Instant::now();
        nes.run_picture(&mut sound);
        longest = longest.max(begin.elapsed().as_secs_f64());
        loudest = loudest.max(sound.iter().map(|s| s[0].unsigned_abs()).max().unwrap_or(0));
        many = many.max({
            let mut seen = [false; 512];
            nes.ppu.frame.iter().for_each(|p| seen[*p as usize & 511] = true);
            seen.iter().filter(|s| **s).count()
        });
    }
    let each = begin.elapsed().as_secs_f64() / pictures as f64;
    let colours = palette::colours(region, palette::Look::Neutral);
    let mut now = nes.ppu.frame.clone();
    now.sort_unstable();
    now.dedup();
    let odd = if nes.cpu.jammed { "STOPPED" } else if many < 2 { "NOTHING" } else if now.len() < 2 { "black" } else if loudest < 100 { "silent" } else { "" };
    (nes.ppu.frame.iter().map(|p| colours[*p as usize & 511]).collect(), format!("{odd:8} {name}: mapper {}, {:.2} ms, longest {:.2}, loudest {loudest}", nes.cart.header.mapper, each * 1e3, longest * 1e3))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let [out, seconds, files @ ..] = &args[..] else { return eprintln!("sheet OUT.ppm SECONDS FILE...") };
    let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![(Vec::new(), String::new()); files.len()]));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(file) = files.get(i) else { break };
                    let done = std::panic::catch_unwind(|| play(file, seconds.parse().unwrap())).unwrap_or_else(|_| (vec![0xFF00FF; 256 * 240], format!("PANIC    {file}")));
                    all.lock().unwrap()[i] = done;
                }
            });
        }
    });
    let all = all.into_inner().unwrap();
    let rows = files.len().div_ceil(ACROSS);
    let mut ppm = format!("P6 {} {} 255\n", ACROSS * 128, rows * 120).into_bytes();
    for y in 0..rows * 120 {
        for x in 0..ACROSS * 128 {
            let colour = all.get(y / 120 * ACROSS + x / 128).map_or(0, |(picture, _)| picture[y % 120 * 2 * 256 + x % 128 * 2]);
            ppm.extend(&colour.to_be_bytes()[1..]);
        }
    }
    fs::write(out, ppm).unwrap();
    all.iter().enumerate().for_each(|(i, (_, says))| println!("{:2}/{:2} {says}", i / ACROSS + 1, i % ACROSS + 1));
}
