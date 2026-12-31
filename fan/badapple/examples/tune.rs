//! The music as a WAV file: tune FILE.
fn main() {
    let mut band = badapple::score::Band::new(48_000);
    let n = (badapple::score::BAR * badapple::score::BARS as f32 * 48_000.0) as usize;
    let begun = std::time::Instant::now();
    let data: Vec<u8> = (0..n).flat_map(|_| band.sample()).flat_map(i16::to_le_bytes).collect();
    println!("{:.2} s for {:.1} s of music", begun.elapsed().as_secs_f32(), n as f32 / 48_000.0);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\0\xee\x02\0\x04\0\x10\0data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(std::env::args().nth(1).expect("a file"), wav).unwrap();
}
