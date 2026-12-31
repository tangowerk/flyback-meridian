//! What the start screen comes to on the line, and how long packing and sealing take on this computer:
//! `cargo run --release -p luneo-beam-record --example measure`.

use luneo_beam_intro::{Music, Scene, Sound, Spectrum};
use luneo_beam_proto::{Mode, dither};
use luneo_beam_record::{PIECE, Packer, SECRET, Sealer};
use std::time::{Duration, Instant};

fn main() {
    println!("mode        pixels  KB a picture (largest)  Mbit/s  packing ns a pixel  sealing ns a byte");
    for name in ["480p60", "576p50", "576i50", "288p50", "720p60"] {
        let mode = Mode::from_name(name).unwrap();
        let (width, height, interlaced) = (mode.width(), mode.height(), mode.timing().interlaced);
        let (mut music, mut spectrum) = (Box::new(Music::new()), Box::new(Spectrum::new()));
        music.restart();
        let mut before = vec![0; width * height];
        let mut page = vec![0; width * height];
        let mut sealer = Sealer::new(&[7; SECRET]);
        let (mut packing, mut sealing, mut bytes, mut largest, mut pixels) = (Duration::ZERO, Duration::ZERO, 0, 0, 0);
        // A tenth of the first 30 seconds, but in a row: what counts is the difference from one to the next.
        let hz = 1_000_000_000 / mode.period_ns();
        let mut count = 0;
        for second in 0..30 {
            for n in 0..hz {
                for _ in 0..48_000 / hz {
                    spectrum.push(music.sample());
                }
                let sound = Sound { levels: music.levels(), bars: spectrum.look() };
                if n > hz / 10 {
                    continue;
                }
                let frame = (second * hz + n) as u32;
                let mut scene = Scene::new((width, height), frame, frame, sound);
                for (y, line) in page.chunks_mut(width).enumerate() {
                    scene.draw(y, std::iter::once(&mut *line));
                    if mode.is_scart() {
                        dither(line, y, interlaced);
                    }
                }
                let (mut packer, mut data) = (Packer::default(), Vec::new());
                let (first, step) = if interlaced { (frame as usize % 2, 2) } else { (0, 1) };
                let begin = Instant::now();
                for y in (first..height).step_by(step) {
                    packer.line(&page[y * width..][..width], &mut before[y * width..][..width], &mut data);
                }
                packer.flush(&mut data);
                packing += begin.elapsed();
                let begin = Instant::now();
                let mut sealed = Vec::new();
                data.chunks(PIECE).for_each(|c| sealer.seal(c, &mut sealed));
                sealing += begin.elapsed();
                if n > 0 {
                    (bytes, largest, count) = (bytes + data.len(), largest.max(data.len()), count + 1);
                }
                pixels += width * height / step;
            }
        }
        let each = bytes / count;
        println!("{name:<10} {:>7}  {:>6} ({:>4})  {:>12}  {:>18.2}  {:>17.2}", width * height, each >> 10, largest >> 10, each as u64 * 8 * hz / 1_000_000, packing.as_nanos() as f64 / pixels as f64, sealing.as_nanos() as f64 / bytes as f64);
    }
}
