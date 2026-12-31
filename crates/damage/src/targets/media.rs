//! Pictures and tunes.

use super::{Input, KB, MB};
use crate::Target;
use luneo_beam_pictures::{Decoder, Goal, look};
use luneo_beam_tune::make::{Sheet, Voice, cell};
use luneo_beam_tune::{Loop, Player, Song};
use std::sync::Arc;

pub const ALL: &[Target] = &[
    Target { name: "png", seeds: || pictures(".png"), run: picture, longest: 6 * KB, memory: 8 * MB, cases: 1500 },
    Target { name: "jpeg", seeds: || pictures(".jpg"), run: picture, longest: 6 * KB, memory: 8 * MB, cases: 800 },
    Target { name: "gif", seeds: || pictures(".gif"), run: picture, longest: 6 * KB, memory: 8 * MB, cases: 800 },
    Target { name: "iff-bmp", seeds: || [pictures(".iff"), pictures(".bmp")].concat(), run: picture, longest: 20 * KB, memory: 8 * MB, cases: 1500 },
    Target { name: "tune", seeds: tunes, run: tune, longest: 24 * KB, memory: 40 * MB, cases: 300 },
];

/// The first byte says how large it shall be.
fn pictures(end: &str) -> Vec<Vec<u8>> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../pictures/tests/files");
    let mut all: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.to_string_lossy().ends_with(end)).collect();
    all.sort();
    all.iter().enumerate().map(|(i, p)| [&[i as u8 * 5][..], &std::fs::read(p).unwrap()].concat()).collect()
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ *b as u32, |crc, _| crc >> 1 ^ 0xEDB8_8320 & (crc & 1).wrapping_neg()))
}

fn picture(data: &[u8]) {
    let mut input = Input(data);
    let how = input.byte();
    let mut data = input.0.to_vec();
    if data.starts_with(b"\x89PNG") && how & 0x80 == 0 {
        let mut at = 8;
        while let Some(len) = data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) {
            let Some(end) = at.checked_add(8 + len).filter(|e| *e + 4 <= data.len()) else { break };
            let sum = crc32(&data[at + 4..end]).to_be_bytes();
            data[end..end + 4].copy_from_slice(&sum);
            at = end + 4;
        }
    }
    _ = look(&data);
    let goal = if how & 1 == 0 { Goal::Screen } else { Goal::Fine };
    let Ok(mut decoder) = Decoder::new(Arc::new(data), goal, 3 * MB) else { return };
    for i in 0.. {
        assert!(i < 200_000, "it doesn't end");
        if decoder.step() {
            break;
        }
    }
    if let Ok(p) = decoder.finish() {
        assert!(p.width * p.height == p.pixels.len() && p.width > 0 && p.height > 0);
    }
}

fn tunes() -> Vec<Vec<u8>> {
    let wave = |n: i16| (0..200).map(|i| (i % n - n / 2) * 300).collect::<Vec<i16>>();
    let mut voice = Voice::new("one", wave(20), Loop::Forward);
    (voice.envelope, voice.sustain, voice.fade, voice.vibrato) = (vec![(0, 64), (10, 32), (40, 0)], Some(1), 500, [1, 2, 3, 4]);
    let mut wide = Voice::new("two", wave(50), Loop::PingPong);
    (wide.wide, wide.from) = (true, 40);
    let effects = |from: u8| -> Vec<_> { (0..64u8).map(|i| cell(if i % 3 == 0 { 40 + i % 30 } else { 0 }, i % 3, if i % 5 == 0 { 0x50 + i } else { 0 }, (from + i) % 36, i.wrapping_mul(37))).collect() };
    let sheet = |channels| Sheet { title: "made up", channels, linear: channels == 2, speed: 3, tempo: 125, orders: vec![0, 1, 0], patterns: vec![effects(0), effects(17)], voices: vec![voice.clone(), wide.clone()] };
    vec![sheet(2).xm(), sheet(4).xm(), sheet(4).module(), sheet(4).early()]
}

fn tune(data: &[u8]) {
    let Ok(song) = Song::read(data.to_vec()) else { return };
    let mut player = Player::new(Arc::new(song), 48_000);
    let mut out = vec![[0.0; 2]; 1024];
    for _ in 0..30 {
        player.play(&mut out, None, false);
        assert!(out.iter().flatten().all(|s| s.is_finite()));
    }
    player.seek(1);
    player.skip(48_000 * 20, true);
    _ = (player.now(), player.part(), player.speed());
    player.seek(200);
    player.play(&mut out, None, true);
}
