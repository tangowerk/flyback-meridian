//! Images of the computers that Flyback emulates, as its own emulators make them.

mod common;

use common::{Disk, run};
use flyback_emu::blank_disk;
use flyback_platter::image::{Found, look};
use flyback_systems::System;

fn found(mut image: Vec<u8>) -> Vec<Found> {
    let size = image.len() as u64;
    image.resize(image.len().next_multiple_of(512), 0);
    run(look(&Disk::new(image), size)).unwrap()
}

fn one(image: Vec<u8>) -> (String, String, Option<u64>, String) {
    let all = found(image);
    let [f] = &all[..] else { panic!("{}", all.len()) };
    (f.volume.kind.into(), f.volume.label.clone(), f.volume.free, f.volume.why.clone())
}

#[test]
fn disks_of_home_computers() {
    // The C64 says 664 BLOCKS FREE.
    assert_eq!(one(blank_disk(System::C64, Some("games")).unwrap()), ("1541".into(), "GAMES".into(), Some(664 * 256), String::new()));
    let amiga = blank_disk(System::Amiga, Some("Work")).unwrap();
    let (kind, label, free, why) = one(amiga.clone());
    // All but the two that it starts from, the root and the map.
    assert!(kind.starts_with("Amiga") && label == "Work" && why.is_empty() && free == Some((1760 - 4) * 512), "{kind} {label} {free:?} {why}");
    let mut damaged = amiga.clone();
    damaged[880 * 512 + 20] ^= 1;
    assert!(one(damaged).3.contains("root folder"));

    // A hard disk with two partitions: one is that disk, the other has nothing.
    let mut hard = vec![0; 512 * 22 * 200];
    let mut entry = |at: usize, name: &[u8; 4], words: &[(usize, u32)]| {
        let b = &mut hard[at * 512..][..512];
        b[..4].copy_from_slice(name);
        words.iter().for_each(|(i, w)| b[i * 4..][..4].copy_from_slice(&w.to_be_bytes()));
        let sum = b.as_chunks::<4>().0.iter().fold(0u32, |s, w| s.wrapping_add(u32::from_be_bytes(*w)));
        b[8..12].copy_from_slice(&0u32.wrapping_sub(sum).to_be_bytes());
    };
    entry(1, b"RDSK", &[(7, 3)]);
    let part = |next: u32, name: u32, low: u32, high: u32| [(4, next), (9, name), (32, 16), (33, 128), (35, 2), (36, 1), (37, 11), (38, 2), (41, low), (42, high), (48, 0x444F_5301)];
    entry(3, b"PART", &part(5, 0x0344_4830, 2, 81));
    entry(5, b"PART", &part(u32::MAX, 0x0344_4831, 82, 900));
    hard[2 * 22 * 512..][..amiga.len()].copy_from_slice(&amiga);
    let all = found(hard.clone());
    assert_eq!(all.iter().map(|f| (f.place.as_str(), f.from, f.volume.label.as_str(), f.volume.why.as_str())).collect::<Vec<_>>(), [("DH0", 44, "Work", ""), ("DH1", 82 * 22, "", "it is larger than the disk")]);

    let mut mac = vec![0; 800 << 10];
    let head = &mut mac[1024..];
    head[..2].copy_from_slice(b"BD");
    head[18..24].copy_from_slice(&[0x06, 0x36, 0, 0, 2, 0]);
    head[34..42].copy_from_slice(b"\x01\x00\x05Stuff");
    assert_eq!(one(mac), ("Mac HFS".into(), "Stuff".into(), Some(256 * 512), String::new()));

    // Whatever is changed there: no panic, and it comes to an end.
    let mut seed = 5u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    };
    let c64 = blank_disk(System::C64, Some("x")).unwrap();
    for i in 0..3000 {
        let mut image = [&c64, &amiga, &hard][i % 3].clone();
        let (from, len) = [(357 * 256, 256), (880 * 512, 1024), (512, 5 * 512)][i % 3];
        (0..1 + random(4)).for_each(|_| image[from + random(len)] = random(256) as u8);
        found(image);
    }
}
