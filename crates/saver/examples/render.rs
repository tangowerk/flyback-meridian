//! Renders some pictures of each saver to `DIR/NAME-FRAME.ppm`, and tells how long one takes: render DIR [WIDTH HEIGHT]
use luneo_beam_saver::{Moment, Saver, Stage, Time};

fn main() -> std::io::Result<()> {
    let mut words = std::env::args().skip(1);
    let dir = words.next().expect("render DIR [WIDTH HEIGHT]");
    let mut size = || words.next().and_then(|w| w.parse().ok());
    let (width, height) = (size().unwrap_or(720), size().unwrap_or(576));
    for saver in [Saver::Stars, Saver::Plasma, Saver::Bars, Saver::Name, Saver::Lines, Saver::Clock] {
        let mut stage = Stage::new(saver, 7);
        let mut pixels = vec![0u32; width * height];
        let start = std::time::Instant::now();
        let mut draw = |frame: u32, pixels: &mut [u32]| {
            stage.begin((width, height), &Moment { frame, left: None, time: Some(Time { minutes: 1258 + (frame / 3000) as u16, ms: (frame % 3000 * 20) as u16 }) });
            pixels.chunks_mut(width).enumerate().for_each(|(y, line)| stage.draw(y, line));
        };
        (0..200).for_each(|frame| draw(frame * 31, &mut pixels));
        println!("{}: {} us a picture", saver.name(), start.elapsed().as_micros() / 200);
        for frame in [20, 700, 1900, 3022, 4000] {
            draw(frame, &mut pixels);
            let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
            file.extend(pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(format!("{dir}/{}-{frame}.ppm", saver.name()), file)?;
        }
    }
    Ok(())
}
