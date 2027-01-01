//! Plays files without a screen and writes pictures of them: `cargo run --release -p luneo-beam-snes --example shots -- FOLDER PICTURES[,PICTURES…] FILE…`
//! At each of these pictures one is written to FOLDER/NAME-PICTURE.ppm. `KEYS=NUMBER:BUTTONS[:LENGTH],…` presses buttons (hexadecimal, as in pad.rs) from a picture on, `RESET=NUMBER,…` the one on the console.

use std::time::Instant;

use luneo_beam_snes::pad::Device;
use luneo_beam_snes::{HEIGHT, Snes, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(when)) = (args.next(), args.next()) else { return eprintln!("shots FOLDER PICTURES FILE...") };
    let when: Vec<usize> = when.split(',').filter_map(|n| n.parse().ok()).collect();
    let keys: Vec<(usize, u16, usize)> = std::env::var("KEYS").unwrap_or_default().split(',').filter_map(|key| {
        let mut parts = key.split(':');
        Some((parts.next()?.parse().ok()?, u16::from_str_radix(parts.next()?, 16).ok()?, parts.next().and_then(|n| n.parse().ok()).unwrap_or(4)))
    }).collect();
    let resets: Vec<usize> = std::env::var("RESET").unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
    let last = when.iter().copied().max().unwrap_or(0);
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(e) => { eprintln!("{path}: {e}"); continue }
        };
        let mut snes = match Snes::new(&data, None) {
            Ok(snes) => snes,
            Err(e) => { println!("{name}: {e}"); continue }
        };
        // The programs of chips are in the folder CHIPS.
        if let (Some((file, _)), Ok(folder)) = (snes.cart().header.chip.file(), std::env::var("CHIPS")) {
            println!("{name}: {file} {}", std::fs::read(format!("{folder}/{file}")).is_ok_and(|p| snes.set_program(&p)));
        }
        let header = &snes.cart().header;
        println!("{name}: {:?} {:?} {:?} {} KB", header.map, header.region, header.chip, header.ram >> 10);
        let (start, mut loudest, mut samples) = (Instant::now(), 0, 0);
        for n in 1..=last {
            if resets.contains(&n) {
                snes.reset();
            }
            let held = keys.iter().filter(|(from, _, long)| (*from..from + long).contains(&n)).fold(0, |all, (_, bits, _)| all | bits);
            snes.hold([Device::Pad(held), Device::Pad(0)]);
            let mut sound = Vec::new();
            snes.run_picture(&mut sound);
            loudest = sound.iter().fold(loudest, |l, s| l.max(s[0].unsigned_abs()));
            samples += sound.len();
            if when.contains(&n) {
                let mut out = format!("P6\n{WIDTH} {}\n255\n", 2 * HEIGHT).into_bytes();
                let mut line = [0; WIDTH];
                for y in 0..2 * HEIGHT {
                    snes.line(y / 2, &mut line);
                    out.extend(line.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
                }
                if let Err(e) = std::fs::write(format!("{folder}/{name}-{n:05}.ppm"), out) {
                    eprintln!("{folder}: {e}");
                }
            }
        }
        let us = start.elapsed().as_micros() as f64 / last.max(1) as f64;
        let (bank, pc) = (snes.cpu.pb, snes.cpu.pc);
        println!("  {us:.0} us a picture, {} samples, loudest {loudest}, pc {bank:02x}{pc:04x}", samples / last.max(1));
    }
}
