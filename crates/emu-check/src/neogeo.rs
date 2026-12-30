//! A board and a cartridge of our own for the Neo Geo, as .zips with a file for each chip.

use alloc::{vec, vec::Vec};

fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, b| (0..8).fold(sum ^ *b as u32, |sum, _| if sum & 1 != 0 { sum >> 1 ^ 0xEDB8_8320 } else { sum >> 1 }))
}

/// A .zip whose files aren't packed.
pub fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut both = Vec::new();
        [20u16, 0, 0, 0, 0].iter().for_each(|n| both.extend(n.to_le_bytes()));
        [crc(data), data.len() as u32, data.len() as u32, name.len() as u32].iter().for_each(|n| both.extend(n.to_le_bytes()));
        list.extend(*b"PK\x01\x02\x14\0");
        list.extend(&both);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(*b"PK\x03\x04");
        out.extend(both);
        out.extend(name.as_bytes());
        out.extend(data);
    }
    let (at, count) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(*b"PK\x05\x06\0\0\0\0");
    [count, count].iter().for_each(|n| out.extend(n.to_le_bytes()));
    [list.len() as u32, at].iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend([0; 2]);
    out
}

/// Words as the chips have them, the lower half first.
fn chip(words: &[u16], size: usize) -> Vec<u8> {
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.resize(size, 0);
    out
}

/// `move.w #value, at`.
fn set(at: u32, value: u16) -> [u16; 4] {
    [0x33FC, value, (at >> 16) as u16, at as u16]
}

/// The board's own chips: its program goes straight into the cartridge.
pub fn board() -> Vec<u8> {
    // Stack, start; from there into the cartridge.
    let program = [&[0x0010, 0xF300, 0x00C0, 0x0010, 0, 0, 0, 0][..], &[0x4EF9, 0x0000, 0x0122]].concat();
    let mut letters = vec![0; 0x2_0000];
    letters[32..64].fill(0x11);
    // Sprites are only used at their full size.
    let mut rows = vec![0; 0x2_0000];
    (0..256).for_each(|i| rows[0xFF00 + i] = i as u8);
    zip(&[("sp-s2.sp1", chip(&program, 0x2_0000)), ("sfix.sfix", letters), ("000-lo.lo", rows)])
}

/// Shows a sprite and a letter on red, notes something with the battery, and counts.
pub fn cartridge(sprites: fn(usize) -> u8) -> Vec<u8> {
    let mut program = vec![0u16; 0x91];
    program[0x80..0x84].copy_from_slice(&[0x4E45, 0x4F2D, 0x4745, 0x4F00]);
    let vram = |at: u16, value: u16| [set(0x3C_0000, at), set(0x3C_0002, value)].concat();
    let writes = [
        // Colours: behind all, of the sprite, of the letter.
        set(0x40_1FFE, 0x4F00).to_vec(), set(0x40_003E, 0x7FFF).to_vec(), set(0x40_0002, 0x20F0).to_vec(),
        vram(0x40, 1), vram(0x41, 0x0100), vram(0x8001, 0x0FFF), vram(0x8401, 20 << 7), vram(0x8201, (512 - 26) << 7 | 1), vram(0x70A4, 1),
        // The battery's memory is locked at first.
        set(0x3A_001C, 0).to_vec(), set(0xD0_0010, 0x1234).to_vec(), set(0x3A_000C, 0).to_vec(), set(0xD0_0012, 0x5678).to_vec(),
    ];
    writes.iter().for_each(|w| program.extend(w));
    // Again and again: a sign of life, and one more.
    program.extend(set(0x30_0000, 0));
    program.extend([0x5279, 0x0010, 0x0000, 0x60F0]);
    let c = |chip: usize| (0..0x1000).map(|i| sprites(2 * i + chip)).collect::<Vec<u8>>();
    // JR to itself.
    zip(&[("999-p1.p1", chip(&program, 0x8_0000)), ("999-s1.s1", vec![0; 0x2_0000]), ("999-m1.m1", vec![0x18, 0xFE]), ("999-c1.c1", c(0)), ("999-c2.c2", c(1)), ("read.me", vec![1; 5])])
}

/// The first sprite is empty, the second one full.
pub fn plain(at: usize) -> u8 {
    if (128..256).contains(&at) { 0xFF } else { 0 }
}
