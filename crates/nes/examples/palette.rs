//! The colours as numbers, and as a picture if a file is named: `palette [warm] [pal] [FILE.ppm]`.

use luneo_beam_nes::{Region, palette::{Look, colours}};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| args.iter().any(|a| a == word);
    let all = colours(if has("pal") { Region::Pal } else { Region::Ntsc }, if has("warm") { Look::Warm } else { Look::Neutral });
    for row in all.chunks(16).take(4) {
        println!("{}", row.iter().map(|c| format!("{c:06x} ")).collect::<String>());
    }
    if let Some(file) = args.iter().find(|a| a.ends_with(".ppm")) {
        let mut ppm = b"P6 256 512 255\n".to_vec();
        for y in 0..512 {
            for x in 0..256 {
                ppm.extend(&all[y / 16 * 16 + x / 16].to_be_bytes()[1..]);
            }
        }
        std::fs::write(file, ppm).unwrap();
    }
}
