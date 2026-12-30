//! What can be tried without anybody else's program: small ones, written here in bytes. For the public ones see scripts/fetch-nes-tests.sh.

use luneo_beam_nes::{Config, Gun, HEIGHT, Nes, Region, WIDTH, buttons};

const HEADER: [u8; 16] = *b"NES\x1a\x01\x01\0\0\0\0\0\0\0\0\0\0";
const PAL: Config = Config { region: Region::Pal, famicom: false, all_sprites: false };

/// A cartridge with this program at 0xC000. Its interrupts lead to 0xC100 (picture) and 0xC200.
fn cartridge(mapper: u8, flags: u8, banks: (u8, u8), program: &[u8], nmi: &[u8], irq: &[u8]) -> Vec<u8> {
    let mut file = HEADER.to_vec();
    (file[4], file[5], file[6], file[7]) = (banks.0, banks.1, mapper << 4 | flags, mapper & 0xF0);
    let begin = file.len() + (banks.0 as usize - 1) * 0x4000;
    file.resize(begin, 0);
    // Each bank says its number at its beginning.
    (0..banks.0 as usize - 1).for_each(|i| file[16 + i * 0x4000] = i as u8);
    let mut last = vec![0xEA; 0x4000];
    for (at, part) in [(0, program), (0x100, nmi), (0x200, irq), (0x3FFA, &[0x00, 0xC1, 0x00, 0xC0, 0x00, 0xC2])] {
        last[at..at + part.len()].copy_from_slice(part);
    }
    file.extend(last);
    // Tile n: its first line has the bits of n.
    file.extend((0..banks.1 as usize * 0x2000).map(|i| if i % 16 == 0 { (i / 16) as u8 } else { 0 }));
    file
}

fn start(file: &[u8], config: Config) -> Nes {
    let mut nes = Nes::new(file, config).unwrap();
    nes.set_sound_rate(48_000);
    nes
}

/// `JMP *` at the end.
fn forever(program: &[u8]) -> Vec<u8> {
    let at = 0xC000 + program.len();
    [program, &[0x4C, at as u8, (at >> 8) as u8]].concat()
}

const RTI: &[u8] = &[0x40];
/// Waits for two pauses: the picture unit takes nothing before.
const WARM: &[u8] = &[0x2C, 0x02, 0x20, 0x10, 0xFB, 0x2C, 0x02, 0x20, 0x10, 0xFB];

#[test]
fn damaged_files_are_refused() {
    let good = cartridge(0, 0, (1, 1), &forever(&[]), RTI, RTI);
    assert!(Nes::new(&good, Config::default()).is_ok());
    for size in [0, 3, 15, 16, 17, 0x1000, good.len() - 0x2001] {
        assert!(Nes::new(&good[..size], Config::default()).is_err(), "{size}");
    }
    let why = Nes::new(&cartridge(200, 0, (1, 1), &[], RTI, RTI), Config::default()).err().unwrap();
    assert!(why.contains("mapper 200"), "{why}");
    // Any header at all: refused or running, never a panic.
    for i in 0..4000u32 {
        let mut file = good.clone();
        for (at, seed) in (4..16).zip([7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47]) {
            file[at] = if i.is_multiple_of(seed) { 0 } else { (i.wrapping_mul(0x9E37_79B1u32.wrapping_mul(seed)) >> 21) as u8 };
        }
        (file[4], file[5]) = (file[4] & 3, file[5] & 1);
        if let Ok(mut nes) = Nes::new(&file, Config::default()) {
            for _ in 0..2000 {
                nes.one_instruction();
            }
        }
    }
}

#[test]
fn pictures_and_sound_have_their_length() {
    let file = cartridge(0, 0, (1, 1), &forever(&[]), RTI, RTI);
    for (config, cycles, samples) in [(Config::default(), 29_780.67, 798.68), (PAL, 33_247.5, 959.87)] {
        let mut nes = start(&file, config);
        let mut sound = Vec::new();
        nes.run_picture(&mut sound);
        let (begin, begun) = (nes.cycle, sound.len());
        for _ in 0..300 {
            nes.run_picture(&mut sound);
        }
        let each = (nes.cycle - begin) as f64 / 300.0;
        assert!((each - cycles).abs() < 0.05, "{each} cycles");
        let each = (sound.len() - begun) as f64 / 300.0;
        assert!((each - samples).abs() < 0.05, "{each} samples");
        assert_eq!(nes.ppu.frame.len(), WIDTH * HEIGHT);
    }
}

#[test]
fn with_a_picture_every_other_one_is_a_dot_shorter() {
    let file = cartridge(0, 0, (1, 1), &forever(&[WARM, &[0xA9, 0x1E, 0x8D, 0x01, 0x20]].concat()), RTI, RTI);
    let mut nes = start(&file, Config::default());
    let mut sound = Vec::new();
    (0..4).for_each(|_| nes.run_picture(&mut sound));
    let begin = nes.cycle;
    (0..600).for_each(|_| nes.run_picture(&mut sound));
    let each = (nes.cycle - begin) as f64 / 600.0;
    assert!((each - 29_780.5).abs() < 0.02, "{each}");
}

#[test]
fn controllers_are_read_bit_by_bit() {
    // Strobe, then eight bits into 0x10, and those of the second one into 0x11.
    let program = [
        0xA9, 0x01, 0x8D, 0x16, 0x40, 0x4A, 0x8D, 0x16, 0x40, 0xA2, 0x08, 0xAD, 0x16, 0x40, 0x4A, 0x26, 0x10, 0xAD, 0x17, 0x40, 0x4A, 0x26, 0x11, 0xCA, 0xD0, 0xF1, 0xAD, 0x16, 0x40, 0x85, 0x12,
    ];
    let mut nes = start(&cartridge(0, 0, (1, 1), &forever(&program), RTI, RTI), Config::default());
    nes.hold([buttons::A | buttons::START | buttons::RIGHT, buttons::B | buttons::UP]);
    nes.run_picture(&mut Vec::new());
    // A comes first.
    assert_eq!([nes.ram[0x10], nes.ram[0x11]], [0b1001_0001, 0b0100_1000]);
    assert_eq!(nes.ram[0x12] & 1, 1, "after the last button it is 1");
}

#[test]
fn a_sprite_on_the_picture_is_noticed() {
    // One sprite with tile 0xFF at line 100, a background of the same tile everywhere: the bit has to come in line 101.
    let program = [
        WARM,
        // Names: all 0xFF.
        &[0xA9, 0x20, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA2, 0x04, 0xA8, 0xA9, 0xFF, 0x8D, 0x07, 0x20, 0x88, 0xD0, 0xFA, 0xCA, 0xD0, 0xF7],
        // The sprite: y 103, tile, no attributes, x 80. (The line that has a pattern is the first one of each tile.)
        &[0xA9, 0x67, 0x8D, 0x00, 0x02, 0xA9, 0xFF, 0x8D, 0x01, 0x02, 0xA9, 0x00, 0x8D, 0x02, 0x02, 0xA9, 0x50, 0x8D, 0x03, 0x02, 0xA9, 0x02, 0x8D, 0x14, 0x40],
        &[0xA9, 0x00, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20, 0x8D, 0x00, 0x20, 0xA9, 0x1E, 0x8D, 0x01, 0x20],
        // Waits until the bit is gone, then until it comes, and counts it.
        &[0x2C, 0x02, 0x20, 0x70, 0xFB, 0x2C, 0x02, 0x20, 0x50, 0xFB, 0xE6, 0x20, 0x4C],
    ].concat();
    let back = 0xC000 + program.len() - 13;
    let program = [&program[..], &[back as u8, (back >> 8) as u8]].concat();
    let mut nes = start(&cartridge(0, 0, (1, 1), &program, RTI, RTI), Config::default());
    (0..20).for_each(|_| nes.run_picture(&mut Vec::new()));
    let was = nes.ram[0x20];
    let mut lines = Vec::new();
    for _ in 0..3 {
        let seen = nes.ram[0x20];
        while nes.ram[0x20] == seen {
            nes.one_instruction();
        }
        lines.push(nes.ppu.line);
    }
    assert!(was > 10 && lines.iter().all(|l| *l == 104), "{was} times, lines {lines:?}");
}

#[test]
fn boards_switch_their_banks() {
    // Writes 1 to where the board listens and reads the first byte at 0x8000.
    let run = |mapper: u8, program: &[u8]| {
        let mut nes = start(&cartridge(mapper, 0, (4, 1), &forever(program), RTI, RTI), Config::default());
        nes.run_picture(&mut Vec::new());
        nes.ram[0x10]
    };
    let read = [0xAD, 0x00, 0x80, 0x85, 0x10];
    // UNROM.
    assert_eq!(run(2, &[&[0xA9, 0x02, 0x8D, 0x00, 0xC0][..], &read].concat()), 2);
    // MMC1: five bits, the lowest first; before that the reset.
    let mmc1 = [&[0xA9, 0x80, 0x8D, 0x00, 0x80, 0xA9, 0x02, 0x8D, 0x00, 0xE0, 0x4A, 0x8D, 0x00, 0xE0, 0x4A, 0x8D, 0x00, 0xE0, 0x8D, 0x00, 0xE0, 0x8D, 0x00, 0xE0][..], &read].concat();
    assert_eq!(run(1, &mmc1), 2);
    // MMC3: register 6, banks of 8 KB.
    assert_eq!(run(4, &[&[0xA9, 0x06, 0x8D, 0x00, 0x80, 0xA9, 0x04, 0x8D, 0x01, 0x80][..], &read].concat()), 2);
}

#[test]
fn lines_are_counted() {
    // MMC3: an interrupt after 50 lines, with sprites from the upper half of the patterns. It counts, and starts the counter anew.
    let program = [
        WARM,
        // The sound unit is to be quiet.
        &[0xA9, 0x40, 0x8D, 0x17, 0x40],
        &[0xA9, 0x31, 0x8D, 0x00, 0xC0, 0x8D, 0x01, 0xC0, 0x8D, 0x01, 0xE0, 0xA9, 0x88, 0x8D, 0x00, 0x20, 0xA9, 0x1E, 0x8D, 0x01, 0x20, 0x58],
    ].concat();
    let nmi = [0x8D, 0x01, 0xC0, 0x40];
    // It looks at the picture unit: that only computes when somebody does.
    let irq = [0x2C, 0x02, 0x20, 0x8D, 0x00, 0xE0, 0x8D, 0x01, 0xE0, 0xE6, 0x20, 0x40];
    let mut nes = start(&cartridge(4, 0, (2, 1), &forever(&program), &nmi, &irq), Config::default());
    (0..10).for_each(|_| nes.run_picture(&mut Vec::new()));
    let mut lines = Vec::new();
    for _ in 0..4 {
        let seen = nes.ram[0x20];
        while nes.ram[0x20] == seen {
            nes.one_instruction();
        }
        lines.push(nes.ppu.line);
    }
    lines.sort_unstable();
    // The line before the picture counts too, and all of it happens late in a line: whoever looks sees that one or the next.
    assert!(lines.iter().zip([48, 98, 148, 198]).all(|(line, at)| (at..at + 2).contains(line)), "{lines:?}");
}

#[test]
fn a_state_goes_on_the_same() {
    for (mapper, config) in [(4, Config::default()), (1, PAL), (69, Config::default()), (5, Config::default()), (24, PAL)] {
        // Everything on, and the memory of the cartridge written.
        let program = [WARM, &[0xA9, 0x1E, 0x8D, 0x01, 0x20, 0xA9, 0x0F, 0x8D, 0x15, 0x40, 0xA9, 0xBF, 0x8D, 0x00, 0x40, 0x8D, 0x03, 0x40, 0xEE, 0x00, 0x60, 0xEE, 0x02, 0x40, 0x4C, 0x1C, 0xC0]].concat();
        let mut nes = start(&cartridge(mapper, 2, (2, 1), &program, RTI, RTI), config);
        let mut sound = Vec::new();
        (0..10).for_each(|_| nes.run_picture(&mut sound));
        let state = nes.save();
        let mut other = Nes::new(&cartridge(mapper, 2, (2, 1), &program, RTI, RTI), config).unwrap().restored(&state).unwrap();
        other.set_sound_rate(48_000);
        assert_eq!(other.save(), state, "mapper {mapper}");
        for i in 0..10 {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            nes.run_picture(&mut a);
            other.run_picture(&mut b);
            assert!(a == b && nes.ppu.frame == other.ppu.frame, "mapper {mapper}, picture {i}");
        }
        assert_eq!((nes.cycle, nes.ram), (other.cycle, other.ram));
        for size in [0, 1, 100, state.len() / 2, state.len() - 1] {
            assert!(nes.restored(&state[..size]).is_none(), "cut off after {size}");
        }
        // Nonsense in it may be taken, but does no harm.
        for at in (0..state.len()).step_by(37) {
            let mut bad = state.clone();
            bad[at] ^= 0xFF;
            if let Some(mut nes) = nes.restored(&bad) {
                (0..200).for_each(|_| nes.one_instruction());
            }
        }
    }
}

#[test]
fn the_battery_keeps_what_was_written() {
    let file = |flags| cartridge(0, flags, (1, 1), &forever(&[0xEE, 0x05, 0x60]), RTI, RTI);
    let mut nes = start(&file(2), Config::default());
    assert!(!nes.cart.written);
    nes.run_picture(&mut Vec::new());
    assert!(nes.cart.written && nes.cart.battery()[5] == 1);
    let mut kept = nes.cart.battery().to_vec();
    kept[5] = 41;
    let mut next = start(&file(2), Config::default());
    assert!(!next.cart.set_battery(&kept[1..]) && next.cart.set_battery(&kept));
    next.run_picture(&mut Vec::new());
    assert_eq!(next.cart.battery()[5], 42);
    assert!(start(&file(0), Config::default()).cart.battery().is_empty());
}

#[test]
fn the_gun_sees_what_is_bright_just_after_it_was_drawn() {
    // The backdrop is white below a dark picture: no picture at all but the first colour. Counts in 0x20 how often there was light, in 0x21 how often none.
    let program = |colour: u8| {
        let begin = [WARM, &[0xA9, 0x3F, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, colour, 0x8D, 0x07, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0x8D, 0x06, 0x20, 0xA9, 0x08, 0x8D, 0x01, 0x20]].concat();
        let back = 0xC000 + begin.len() as u16;
        let [low, high] = back.to_le_bytes();
        // LDA $4017, AND #8, BEQ light, INC $21, JMP; light: INC $20, JMP.
        [&begin[..], &[0xAD, 0x17, 0x40, 0x29, 0x08, 0xF0, 0x05, 0xE6, 0x21, 0x4C, low, high, 0xE6, 0x20, 0x4C, low, high]].concat()
    };
    for (colour, seen) in [(0x30, true), (0x0F, false)] {
        let mut nes = start(&cartridge(0, 0, (1, 1), &program(colour), RTI, RTI), Config::default());
        nes.gun = Some(Gun { at: (100, 100), pulled: false });
        (0..5).for_each(|_| nes.run_picture(&mut Vec::new()));
        assert_eq!((nes.ram[0x20] > 0, nes.ram[0x21] > 0), (seen, true), "{colour:x}");
    }
}
