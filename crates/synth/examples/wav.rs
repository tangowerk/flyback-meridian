//! Writes every sound as a WAV file: `cargo run -p luneo-beam-synth --example wav -- DIR`.

use luneo_beam_synth::{Desk, Event, RATE, Tick};
use std::{fs, path::Path};

fn write(dir: &Path, name: &str, samples: &[i16]) {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut file = Vec::from(*b"RIFF");
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(*b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    // Plain numbers, one channel.
    file.extend([1, 0, 1, 0]);
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend([2, 0, 16, 0]);
    file.extend(*b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    println!("{name}.wav: {:.2} s, peak {} %", samples.len() as f32 / RATE as f32, peak as u32 * 100 / 32767);
    fs::write(dir.join(name).with_extension("wav"), file).expect("write the file");
}

/// So many samples of what the desk has now.
fn run(desk: &mut Desk, seconds: f32) -> Vec<i16> {
    (0..(seconds * RATE as f32) as usize).map(|_| desk.sample()).collect()
}

fn main() {
    let dir = std::env::args().nth(1).expect("a folder for the files");
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).expect("make the folder");
    let mut all = Vec::new();
    for event in Event::ALL {
        let mut desk = Desk::new();
        desk.tell(event);
        let mut samples = Vec::new();
        while !desk.is_silent() {
            samples.push(desk.sample());
        }
        samples.extend([0; RATE as usize / 10]);
        write(dir, event.name(), &samples);
        all.extend(samples);
        all.extend([0; RATE as usize / 2]);
    }
    write(dir, "all", &all);
    let text = "luneo-beam. 8 files, 3 folders\nGALAGA.D64    174848\nNOTES.TXT        812\nGOOD EVENING.\n";
    for baud in [300, 1200, 2400] {
        let mut desk = Desk::new();
        let mut samples = Vec::new();
        for c in "ls -l".chars() {
            desk.tick(Tick::Key);
            samples.extend(run(&mut desk, if c == ' ' { 0.21 } else { 0.14 }));
        }
        samples.extend(run(&mut desk, 0.3));
        // No more than so many in a second: beyond that it would be one tone.
        let every = (baud as usize / 10).div_ceil(40);
        for (i, c) in text.chars().enumerate() {
            match c {
                '\n' => desk.tick(Tick::Line),
                c if i % every == 0 => desk.tick(Tick::Letter(c)),
                _ => (),
            }
            samples.extend(run(&mut desk, 10.0 / baud as f32));
        }
        samples.extend(run(&mut desk, 0.2));
        write(dir, &format!("terminal-{baud}"), &samples);
    }
}
