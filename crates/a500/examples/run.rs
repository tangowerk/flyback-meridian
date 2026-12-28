//! Runs a machine without a window: `run KICKSTART DISK|- PICTURES OUT.ppm [ocs|ecs|plus]`.

use std::{env, fs, time::Instant};

use luneo_beam_a500::{
    Amiga, Config,
    denise::{HEIGHT, PARTS, WIDTH},
};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let [rom, disk, pictures, out, kind @ ..] = &args[..] else { return eprintln!("run KICKSTART DISK|- PICTURES OUT.ppm [ocs|ecs|plus]") };
    let kind = kind.first().map_or("ocs", |k| k);
    let config = Config { ecs_agnus: kind != "ocs", ecs_denise: kind == "plus", ..Config::default() };
    let mut amiga = Amiga::new(config, &fs::read(rom).unwrap());
    if disk != "-" {
        amiga.board.drives[0].insert(Some(fs::read(disk).unwrap().into()));
    }
    let pictures: u32 = pictures.parse().unwrap();
    let start = Instant::now();
    (0..pictures).for_each(|_| amiga.run_picture());
    let ran = start.elapsed();
    let mut pixels = vec![0u32; WIDTH * HEIGHT];
    let start = Instant::now();
    pixels.chunks_mut(WIDTH * HEIGHT / PARTS).enumerate().for_each(|(i, p)| amiga.board.shown.draw(i, p));
    println!("{:.2} ms a picture, drawing {:.2} ms, pc {:06x}, track {}", ran.as_secs_f64() * 1e3 / pictures as f64, start.elapsed().as_secs_f64() * 1e3, amiga.cpu.pc, amiga.board.drives[0].track());
    let mut ppm = format!("P6 {WIDTH} {HEIGHT} 255\n").into_bytes();
    ppm.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    fs::write(out, ppm).unwrap();
}
