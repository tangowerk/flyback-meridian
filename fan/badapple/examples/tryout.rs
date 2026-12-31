//! One of the three ways to play the tune as a WAV file: tryout FILE club|breaks|punk LEVEL [GROUPS], LEVEL 1 as loud as the others. Groups: 1 drums, 2 bass, 4 lead, 8 second, 16 chords.
use badapple::{score::BAR, tryout::*};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let style = match &*args[1] {
        "club" => Style::Club,
        "breaks" => Style::Breaks,
        _ => Style::Punk,
    };
    let mut band = Trial::new(style, 48_000, args.get(3).map_or(31, |g| g.parse().unwrap()), args[2].parse().unwrap());
    let n = (BAR * BARS as f32 * 48_000.0) as usize;
    let begun = std::time::Instant::now();
    let data: Vec<u8> = (0..n).flat_map(|_| band.sample()).flat_map(|s| ((s * 32_000.0) as i16).to_le_bytes()).collect();
    eprintln!("{:.2} s for {:.1} s of music", begun.elapsed().as_secs_f32(), n as f32 / 48_000.0);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\0\xee\x02\0\x04\0\x10\0data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(&args[0], wav).unwrap();
}
