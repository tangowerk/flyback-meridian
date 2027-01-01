//! Many files, a line for each: whether something is seen and heard, and whether its processor has stopped. `survey PICTURES FILE…`; presses Start and A now and then. The programs of chips are in the folder CHIPS.

use luneo_beam_snes::pad::{Device, buttons};
use luneo_beam_snes::{HEIGHT, Snes, WIDTH};

fn main() {
    let mut args = std::env::args().skip(1);
    let pictures: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(1000);
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Ok(data) = std::fs::read(&path) else { continue };
        let mut snes = match Snes::new(&data, None) {
            Ok(snes) => snes,
            Err(e) => {
                println!("{name} no: {e}");
                continue;
            }
        };
        if let (Some((file, _)), Ok(folder)) = (snes.cart().header.chip.file(), std::env::var("CHIPS")) {
            _ = std::fs::read(format!("{folder}/{file}")).is_ok_and(|p| snes.set_program(&p));
        }
        let (mut most, mut last, mut loudest, mut changes, mut before) = (0, 0, 0, 0, 0u64);
        let start = std::time::Instant::now();
        for n in 1..=pictures {
            let held = if n > 200 && n % 120 < 6 { buttons::START } else if n > 200 && n % 120 > 60 && n % 120 < 66 { buttons::A } else { 0 };
            snes.hold([Device::Pad(held), Device::Pad(0)]);
            let mut sound = Vec::new();
            snes.run_picture(&mut sound);
            loudest = sound.iter().fold(loudest, |l, s| l.max(s[0].unsigned_abs()));
            if n % 50 == 0 {
                let mut colours = std::collections::HashSet::new();
                let (mut line, mut sum) = ([0; WIDTH], 0u64);
                for y in 0..HEIGHT {
                    snes.line(y, &mut line);
                    colours.extend(line);
                    sum = line.iter().fold(sum, |s, c| (s ^ *c as u64).wrapping_mul(0x100_0000_01B3));
                }
                last = colours.len();
                most = most.max(last);
                changes += (sum != before) as u32;
                before = sum;
            }
        }
        let us = start.elapsed().as_micros() as usize / pictures.max(1);
        let header = snes.cart().header.clone();
        let cpu = snes.cpu;
        println!("{name} {:?} {:?} colours {most} last {last} changes {changes} loud {loudest} {us} us{}{} pc {:02x}{:04x}", header.map, header.region, if cpu.stopped { " STOPPED" } else { "" }, if most < 2 { " BLACK" } else { "" }, cpu.pb, cpu.pc);
    }
}
