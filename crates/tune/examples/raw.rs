//! Plays a song into a file, 16 bits, left and right, 48 kHz: raw SONG OUT SECONDS [WIDTH]
use luneo_beam_tune::{Player, Song};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut song = Song::read(std::fs::read(&args[0]).unwrap()).unwrap();
    while !song.unpack(1 << 18) {}
    println!("{:?} by {:?}: {} channels, {} orders, {} s", song.title, song.tracker, song.channels, song.orders.len(), song.length as f32 / 1e6);
    let mut player = Player::new(Arc::new(song), 48_000);
    if let Some(width) = args.get(3) {
        player.width = width.parse().unwrap();
    }
    let mut sound = vec![[0.0f32; 2]; args[2].parse::<usize>().unwrap() * 48_000];
    let start = std::time::Instant::now();
    player.play(&mut sound, None, false);
    println!("{:?}", start.elapsed());
    let bytes: Vec<u8> = sound.iter().flatten().flat_map(|s| ((s * Player::LOUDNESS * 32767.0) as i16).to_le_bytes()).collect();
    std::fs::write(&args[1], bytes).unwrap();
}
