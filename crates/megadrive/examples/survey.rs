//! Many files, a line for each: whether something is seen and heard, and where its processors are. `survey PICTURES FILE…`; presses Start, A and C now and then. With `SHOTS=FOLDER` a picture of each,
//! with `AT=NUMBER,…` of these pictures, half as large.

use flyback_megadrive::pad::{Device, buttons};
use flyback_megadrive::{MegaDrive, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let pictures: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(1000);
    let shots = std::env::var("SHOTS").ok();
    let at: Vec<usize> = std::env::var("AT").unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Ok(data) = std::fs::read(&path) else { continue };
        let mut machine = match MegaDrive::new(&data, None) {
            Ok(machine) => machine,
            Err(e) => {
                println!("{name} no: {e}");
                continue;
            }
        };
        let (mut most, mut last, mut loudest, mut changes, mut before, mut slowest) = (0, 0, 0, 0, 0u64, 0);
        let start = std::time::Instant::now();
        for n in 1..=pictures {
            let held = match n % 120 {
                0..6 if n > 200 => buttons::START,
                40..46 if n > 400 => buttons::A,
                80..86 if n > 400 => buttons::C,
                _ => 0,
            };
            machine.hold([Device::Six(held), Device::Nothing]);
            let mut sound = Vec::new();
            let began = std::time::Instant::now();
            machine.run_picture(&mut sound);
            slowest = slowest.max(began.elapsed().as_micros());
            loudest = sound.iter().fold(loudest, |l, s| l.max(s[0].unsigned_abs()));
            let height = machine.region().height();
            if n % 50 == 0 {
                let mut colours = std::collections::HashSet::new();
                let mut sum = 0u64;
                for y in 0..height {
                    let line = machine.line(y).0;
                    colours.extend(line.iter().copied());
                    sum = line.iter().fold(sum, |s, c| (s ^ *c as u64).wrapping_mul(0x100_0000_01B3));
                }
                last = colours.len();
                most = most.max(last);
                changes += (sum != before) as u32;
                before = sum;
            }
            if let Some(folder) = shots.as_ref().filter(|_| at.contains(&n)) {
                let mut out = format!("P6\n{} {}\n255\n", WIDTH / 2, height / 2).into_bytes();
                for y in (0..height).step_by(2) {
                    out.extend(machine.line(y).0.iter().step_by(2).flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]));
                }
                _ = std::fs::write(format!("{folder}/{name}-{n:05}.ppm"), out);
            }
        }
        let us = start.elapsed().as_micros() as usize / pictures.max(1);
        let (region, kept) = (machine.region(), machine.battery().len());
        let (pc, small) = (machine.cpu.pc, machine.sound_pc());
        println!("{name} {region:?} kept {kept} colours {most} last {last} changes {changes} loud {loudest} {us} us slowest {slowest}{}{} pc {pc:06x} {small:04x}", if machine.cpu.halted { " HALTED" } else { "" }, if most < 2 { " BLACK" } else { "" });
    }
}
