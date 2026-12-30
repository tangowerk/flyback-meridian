//! Notes, times and levels as the manual gives them.

use luneo_beam_ym2610::Ym2610;
use luneo_beam_ym2610::state::{Keep, Keeper};

const RATE: f64 = 8e6 / 144.0;

fn set(chip: &mut Ym2610, half: u8, all: &[(u8, u8)]) {
    for (at, v) in all {
        chip.write(half * 2, *at);
        chip.write(half * 2 + 1, *v);
    }
}

fn play(chip: &mut Ym2610, samples: usize, rom: &[u8]) -> Vec<[i32; 2]> {
    (0..samples).map(|_| chip.sample(rom, rom)).collect()
}

/// Waves a second, by how often it goes up through the middle.
fn pitch(wave: &[[i32; 2]]) -> f64 {
    let middle = (wave.iter().map(|s| s[0]).max().unwrap() + wave.iter().map(|s| s[0]).min().unwrap()) / 2;
    let up: Vec<usize> = (1..wave.len()).filter(|i| wave[i - 1][0] <= middle && wave[*i][0] > middle).collect();
    (up.len() - 1) as f64 * RATE / (up[up.len() - 1] - up[0]) as f64
}

fn loudest(wave: &[[i32; 2]], side: usize) -> i32 {
    wave.iter().map(|s| s[side].abs()).max().unwrap()
}

/// One sine wave of 440 Hz on the first channel: the fourth operator alone.
const SINE: [(u8, u8); 12] = [(0xB1, 7), (0xB5, 0xC0), (0x31, 1), (0x3D, 1), (0x41, 127), (0x45, 127), (0x49, 127), (0x4D, 0), (0x5D, 31), (0x8D, 15), (0xA5, 0x24), (0xA1, 0x0E)];

#[test]
fn a_note_of_fm() {
    let mut chip = Ym2610::new();
    set(&mut chip, 0, &SINE);
    assert_eq!(loudest(&play(&mut chip, 100, &[]), 0), 0);
    set(&mut chip, 0, &[(0x28, 0xF1)]);
    let wave = play(&mut chip, 55_555, &[]);
    assert!((pitch(&wave) - 440.0).abs() < 0.5, "{}", pitch(&wave));
    assert!((4080..=4096).contains(&loudest(&wave, 0)));
    // 40h more is 48 dB less, and one side can be off.
    set(&mut chip, 0, &[(0x4D, 0x40), (0xB5, 0x40)]);
    let wave = play(&mut chip, 1000, &[]);
    assert_eq!((loudest(&wave, 0), loudest(&wave, 1)), (0, 15));
}

#[test]
fn envelopes_take_their_time() {
    let mut chip = Ym2610::new();
    set(&mut chip, 0, &SINE);
    // Down at rate 2 * 16, and 2 more because of the note's height: 6 steps in 8 * 8 * 3 samples.
    set(&mut chip, 0, &[(0x8D, 0xFF), (0x6D, 16), (0x28, 0xF1)]);
    let wave = play(&mut chip, 60_000, &[]);
    let end = wave.iter().rposition(|s| s[0] != 0).unwrap();
    // Nothing is left of it after 72 dB, 768 steps.
    let want = 768 * 32;
    assert!((want - 200..want + 200).contains(&end), "{end}");
    // Let go with the highest rate: at once, with the lowest: not yet.
    for (rate, quiet) in [(15, true), (0, false)] {
        set(&mut chip, 0, &[(0x28, 0x01), (0x6D, 0), (0x8D, rate), (0x28, 0xF1)]);
        play(&mut chip, 1000, &[]);
        set(&mut chip, 0, &[(0x28, 0x01)]);
        play(&mut chip, 1000, &[]);
        assert_eq!(loudest(&play(&mut chip, 1000, &[]), 0) < 10, quiet);
    }
}

#[test]
fn one_operator_shifts_another() {
    let wave = |way, quiet| {
        let mut chip = Ym2610::new();
        set(&mut chip, 0, &SINE);
        // The third one, with twice the note, goes into the fourth.
        set(&mut chip, 0, &[(0xB1, way), (0x35, 2), (0x45, quiet), (0x55, 31), (0x85, 15), (0x28, 0xF1)]);
        play(&mut chip, 2000, &[])
    };
    assert_eq!(wave(4, 127), wave(7, 127));
    assert_ne!(wave(4, 20), wave(4, 127));
    // Heard for itself: both waves are there, and together no louder than one channel can be.
    assert_ne!(wave(7, 0), wave(7, 127));
    assert_eq!(loudest(&wave(7, 0), 0), 4096);
}

#[test]
fn square_waves_and_noise() {
    let mut chip = Ym2610::new();
    // 125000 / 284 = 440.1 Hz.
    set(&mut chip, 0, &[(0, 0x1C), (1, 1), (7, 0x3E), (8, 15)]);
    let wave = play(&mut chip, 55_555, &[]);
    assert!((pitch(&wave) - 440.1).abs() < 0.5, "{}", pitch(&wave));
    assert!((3000..3100).contains(&loudest(&wave, 0)));
    // The envelope up and down: 32 steps each way, one takes 8 * 256 clocks of 2 MHz.
    set(&mut chip, 0, &[(7, 0x3F), (8, 0x10), (11, 0), (12, 1), (13, 14)]);
    let wave = play(&mut chip, 55_555, &[]);
    assert!((pitch(&wave) - 2e6 / (64.0 * 8.0 * 256.0)).abs() < 0.3, "{}", pitch(&wave));
    // Noise is as often high as low.
    set(&mut chip, 0, &[(6, 31), (7, 0x37), (8, 15)]);
    let wave = play(&mut chip, 55_555, &[]);
    let high = wave.iter().filter(|s| s[0] > 1500).count();
    assert!((25_000..31_000).contains(&high), "{high}");
    chip.write(0, 7);
    assert_eq!(chip.read(1), 0x37);
}

#[test]
fn timers() {
    let mut chip = Ym2610::new();
    // 1024 - 1000 samples, and (256 - 254) * 16.
    set(&mut chip, 0, &[(0x24, 250), (0x25, 0), (0x26, 254), (0x27, 0x0F)]);
    let flags = |chip: &mut Ym2610, n| {
        play(chip, n, &[]);
        (chip.read(0), chip.asks())
    };
    assert_eq!(flags(&mut chip, 23), (0, false));
    assert_eq!(flags(&mut chip, 1), (1, true));
    assert_eq!(flags(&mut chip, 8), (3, true));
    set(&mut chip, 0, &[(0x27, 0x3F)]);
    assert_eq!(flags(&mut chip, 15), (0, false));
    assert_eq!(flags(&mut chip, 1), (1, true));
    // Without permission they run unseen.
    set(&mut chip, 0, &[(0x27, 0x33)]);
    assert_eq!(flags(&mut chip, 100), (0, false));
}

#[test]
fn short_samples() {
    // Up seven times, then down as far.
    let mut rom = vec![0u8; 0x400];
    (0x100..0x200).for_each(|i| rom[i] = if i / 8 % 2 == 0 { 0x77 } else { 0xFF });
    let mut chip = Ym2610::new();
    set(&mut chip, 1, &[(1, 0x3F), (0x0A, 0x9F), (0x12, 1), (0x1A, 0), (0x22, 1), (0x2A, 0), (0, 4)]);
    // Two values a byte, three samples each.
    let wave = play(&mut chip, 256 * 6, &rom);
    assert!(loudest(&wave, 0) > 8000 && loudest(&wave, 1) == 0);
    assert_eq!(chip.read(2), 0);
    play(&mut chip, 3, &rom);
    assert_eq!((chip.read(2), chip.sample(&rom, &rom)), (4, [0, 0]));
    // Asked for, the flag goes, and with a mask it doesn't come.
    set(&mut chip, 0, &[(0x1C, 4)]);
    assert_eq!(chip.read(2), 0);
    set(&mut chip, 1, &[(0, 4)]);
    play(&mut chip, 256 * 6 + 6, &rom);
    assert_eq!(chip.read(2), 0);
}

#[test]
fn a_long_sample() {
    let rom: Vec<u8> = (0..0x400).map(|i| if i / 8 % 2 == 0 { 0x33 } else { 0xBB }).collect();
    let mut chip = Ym2610::new();
    // Half speed: 512 bytes are 1024 values, 2048 samples.
    set(&mut chip, 0, &[(0x11, 0x40), (0x12, 1), (0x13, 0), (0x14, 2), (0x15, 0), (0x19, 0), (0x1A, 0x80), (0x1B, 255), (0x10, 0x80)]);
    let wave = play(&mut chip, 2048, &rom);
    assert!(loudest(&wave, 1) > 500 && loudest(&wave, 0) == 0, "{}", loudest(&wave, 1));
    assert_eq!(chip.read(2), 0);
    play(&mut chip, 4, &rom);
    assert_eq!(chip.read(2), 0x80);
    // Again and again.
    set(&mut chip, 0, &[(0x10, 0x90)]);
    play(&mut chip, 5000, &rom);
    assert_eq!(chip.read(2), 0);
    assert!(loudest(&play(&mut chip, 500, &rom), 1) > 500);
}

#[test]
fn goes_on_from_a_state() {
    let rom: Vec<u8> = (0..0x1000).map(|i| ((i * 7) ^ (i >> 3)) as u8).collect();
    let mut chip = Ym2610::new();
    set(&mut chip, 0, &SINE);
    set(&mut chip, 0, &[(0x22, 0x0A), (0xB5, 0xF5), (0x6D, 0x89), (0x9D, 0x0A), (0x28, 0xF1), (0, 99), (7, 0x36), (8, 16), (12, 1), (13, 10), (0x11, 0xC0), (0x15, 9), (0x1A, 0x55), (0x1B, 200), (0x10, 0x90)]);
    set(&mut chip, 1, &[(1, 0x3F), (0x08, 0xDF), (0x28, 8), (0, 1)]);
    play(&mut chip, 1234, &rom);
    let mut out = Keeper::Out(Vec::new());
    chip.keep(&mut out);
    let Keeper::Out(state) = out else { unreachable!() };
    let mut other = Ym2610::new();
    let mut keeper = Keeper::In { rest: &state, bad: false };
    other.keep(&mut keeper);
    assert!(matches!(keeper, Keeper::In { rest: [], bad: false }));
    assert_eq!(play(&mut chip, 3000, &rom), play(&mut other, 3000, &rom));
}
