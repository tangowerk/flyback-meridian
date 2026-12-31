//! Writes made-up transcripts as pictures, as they look on the display: render DIR [MODE ...]
//! With `--exact NAME MODE FILE` only one, pixel by pixel as the receiver has it.

use luneo_beam_home::Limit;
use luneo_beam_proto::{Mode, dither};
use luneo_beam_term::{Screen, sample};
use std::{io::Write, path::Path, sync::Arc};

fn page(name: &str, mode: Mode, large: bool, pointer: Option<(i32, i32)>) -> Vec<u32> {
    let mut screen = Screen::new(mode, large, Arc::default());
    screen.pointer = pointer;
    // Half of it is there, on a slow line.
    screen.limit = (name == "slow").then_some(Limit { block: 1, part: 0, line: 1, letters: 9 });
    screen.show(&sample::transcript(if name == "slow" { "files" } else { name }), 0);
    let mut pixels = vec![0; mode.width() * mode.height()];
    pixels.chunks_mut(mode.width()).enumerate().for_each(|(y, line)| screen.draw(y, line));
    pixels
}

fn save(path: &Path, width: usize, pixels: &[u32]) {
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let mut file = std::fs::File::create(path).expect("a file");
    writeln!(file, "P6\n{width} {}\n255", pixels.len() / width).and_then(|_| file.write_all(&bytes)).expect("written");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [exact, name, mode, file] = &args[..] && exact == "--exact" {
        let mode = Mode::from_name(mode).expect("a mode");
        let mut pixels = page(name, mode, false, None);
        if mode.is_scart() {
            pixels.chunks_mut(mode.width()).enumerate().for_each(|(y, line)| dither(line, y, mode.timing().interlaced));
        }
        return save(Path::new(file), mode.width(), &pixels);
    }
    let dir = Path::new(args.first().expect("a directory"));
    let modes = if args.len() > 1 { &args[1..] } else { &["576i50", "480i60", "288p50", "240p60-320", "240p60-256", "720p50"].map(String::from)[..] };
    for mode in modes {
        let of = Mode::from_name(mode).expect("a mode");
        let (w, h) = (of.width(), of.height());
        // As wide and high as the display makes it, 4:3 or 16:9.
        let tall = 960;
        let wide = if of.is_scart() { tall * 4 / 3 } else { tall * 16 / 9 };
        for large in [false, true] {
            for name in sample::NAMES.into_iter().chain(["slow"]) {
                let pixels = page(name, of, large, (name == "machine").then_some((w as i32 / 2, h as i32 / 3)));
                let out: Vec<u32> = (0..tall * wide).map(|i| pixels[i / wide * h / tall * w + i % wide * w / wide]).collect();
                save(&dir.join(format!("{mode}-{}-{name}.ppm", if large { 40 } else { 80 })), wide, &out);
            }
        }
    }
}
