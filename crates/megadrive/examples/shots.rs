//! Plays files without a screen and writes pictures of them: `cargo run --release -p flyback-megadrive --example shots -- FOLDER PICTURES[,PICTURES…] FILE…`
//! At each of these pictures one is written to FOLDER/NAME-PICTURE.ppm. `KEYS=NUMBER:BUTTONS[:LENGTH],…` presses buttons (hexadecimal, as in pad.rs) from a picture on; `REGION=j|u|e`; `WAV=FILE` keeps the sound.

use std::time::Instant;

use flyback_megadrive::pad::Device;
use flyback_megadrive::{MegaDrive, Region, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(when)) = (args.next(), args.next()) else { return eprintln!("shots FOLDER PICTURES FILE...") };
    let when: Vec<usize> = when.split(',').filter_map(|n| n.parse().ok()).collect();
    let keys: Vec<(usize, u16, usize)> = std::env::var("KEYS").unwrap_or_default().split(',').filter_map(|key| {
        let mut parts = key.split(':');
        Some((parts.next()?.parse().ok()?, u16::from_str_radix(parts.next()?, 16).ok()?, parts.next().and_then(|n| n.parse().ok()).unwrap_or(4)))
    }).collect();
    let region = std::env::var("REGION").ok().and_then(|r| [("j", Region::Japan), ("u", Region::America), ("e", Region::Europe)].into_iter().find(|(n, _)| *n == r)).map(|(_, r)| r);
    let last = when.iter().copied().max().unwrap_or(0);
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let machine = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|data| MegaDrive::new(&data, region));
        let mut machine = match machine {
            Ok(machine) => machine,
            Err(e) => { println!("{name}: {e}"); continue }
        };
        let (start, mut all, mut slowest) = (Instant::now(), Vec::new(), 0);
        for n in 1..=last {
            let held = keys.iter().filter(|(from, _, long)| (*from..from + long).contains(&n)).fold(0, |all, (_, bits, _)| all | bits);
            machine.hold([Device::Six(held), Device::Nothing]);
            let began = Instant::now();
            machine.run_picture(&mut all);
            slowest = slowest.max(began.elapsed().as_micros());
            if when.contains(&n) {
                let height = machine.region().height();
                let mut out = format!("P6\n{} {}\n255\n", 2 * WIDTH, 2 * height).into_bytes();
                for y in 0..2 * height {
                    out.extend(machine.line(y / 2).0.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8].repeat(2)));
                }
                if let Err(e) = std::fs::write(format!("{folder}/{name}-{n:05}.ppm"), out) {
                    eprintln!("{folder}: {e}");
                }
            }
        }
        let us = start.elapsed().as_micros() as f64 / last.max(1) as f64;
        let loudest = all.iter().fold(0, |l: u16, s| l.max(s[0].unsigned_abs()));
        let (region, pc, small) = (machine.region(), machine.cpu.pc, machine.sound_cpu().pc);
        println!("{name}: {region:?}, {us:.0} us a picture (slowest {slowest}), {} samples, loudest {loudest}, pc {pc:06x}, Z80 {small:04x}", all.len() / last.max(1));
        if let Ok(path) = std::env::var("WAV") {
            let (size, rate) = (all.len() as u32 * 4, machine.region().clock() / 1008);
            let mut out = [b"RIFF".as_slice(), &(size + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 2, 0], &rate.to_le_bytes(), &(rate * 4).to_le_bytes(), &[4, 0, 16, 0], b"data", &size.to_le_bytes()].concat();
            out.extend(all.iter().flatten().flat_map(|s| s.to_le_bytes()));
            if let Err(e) = std::fs::write(&path, out) {
                eprintln!("{path}: {e}");
            }
        }
    }
}
