//! Renders the start screen to `DIR/WIDTHxHEIGHT-FRAME.ppm` and the music to `DIR/tune.wav`: render DIR
use luneo_beam_intro::{Music, Scene, Sound, Spectrum};

fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("render DIR");
    let start = std::time::Instant::now();
    let mut count = 0;
    // The bars at a few moments of the music.
    let (mut tune, mut spectrum) = (Box::new(Music::new()), Box::new(Spectrum::new()));
    tune.restart();
    let sounds: Vec<Sound> = (0..1400)
        .map(|_| {
            (0..960).for_each(|_| spectrum.push(tune.sample()));
            Sound { levels: tune.levels(), bars: spectrum.look() }
        })
        .collect();
    println!("1400 frames of sound in {} ms", start.elapsed().as_millis());
    for (width, height) in [(720, 576), (256, 240), (1280, 720)] {
        for frame in [10, 35, 60, 90, 200, 285, 700, 1310] {
            let mut pixels = vec![0u32; width * height];
            Scene::new((width, height), frame, frame, sounds[frame as usize]).draw(0, pixels.chunks_mut(width));
            let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
            file.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(format!("{dir}/{width}x{height}-{frame}.ppm"), file)?;
            count += 1;
        }
    }
    println!("{} us per frame with writing", start.elapsed().as_micros() / count);

    let mut tune = Box::new(Music::new());
    tune.restart();
    let start = std::time::Instant::now();
    let samples: Vec<u8> = (0..48_000 * 180).flat_map(|_| tune.sample()).flat_map(i16::to_le_bytes).collect();
    println!("180 s of music in {} ms", start.elapsed().as_millis());
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(192_000u32.to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    std::fs::write(format!("{dir}/tune.wav"), wav)
}
