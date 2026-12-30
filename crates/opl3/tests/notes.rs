//! The chip as it was when it had been compared with another emulation: single notes were the same sample for sample, channels with random
//! registers nearly.

use luneo_beam_opl3::Opl3;

/// A sum of what is heard while random registers are written, and how loud it was at most.
fn play(second_half: u16, mut random: u32) -> (u32, u16) {
    let mut chip = Opl3::new();
    chip.write(0x105, (second_half > 0) as u8);
    chip.write(0x104, if second_half > 0 { 0x3F } else { 0 });
    let (mut sum, mut loudest) = (0x811C_9DC5u32, 0);
    for _ in 0..400 {
        for _ in 0..8 {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let register = [0x20, 0x40, 0x60, 0x80, 0xA0, 0xB0, 0xC0, 0xE0][random as usize & 7] + (random >> 3 & 0x1F) as u16;
            chip.write(register + (random >> 8) as u16 % (second_half + 1) * 0x100, (random >> 16) as u8);
        }
        for _ in 0..100 {
            let heard = chip.sample();
            loudest = heard.map(i16::unsigned_abs).into_iter().fold(loudest, u16::max);
            heard.into_iter().flat_map(i16::to_le_bytes).for_each(|b| sum = (sum ^ b as u32).wrapping_mul(0x0100_0193));
        }
    }
    (sum, loudest)
}

#[test]
fn it_sounds_as_it_did() {
    let all: Vec<_> = (1..=3).flat_map(|seed| [play(0, seed * 77_777), play(1, seed * 77_777)]).collect();
    assert!(all.iter().all(|(_, loudest)| *loudest > 2000), "{all:?}");
    assert_eq!(all.iter().map(|(sum, _)| *sum).collect::<Vec<_>>(), [2639348237, 1875151034, 742531033, 392148131, 618031061, 2880211569]);
}

#[test]
fn nothing_is_heard_without_a_key() {
    let mut chip = Opl3::new();
    [(0x20, 0x21), (0x40, 0), (0x43, 0), (0xA0, 0x44), (0xB0, 0x12)].into_iter().for_each(|(register, v)| chip.write(register, v));
    assert!((0..1000).all(|_| chip.sample() == [0, 0]));
}
