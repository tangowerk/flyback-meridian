//! Files for tests, with programs of our own (programs/): a ROM in place of the real one, tapes and snapshots. Nothing of it is in an app.

use alloc::{vec, vec::Vec};

use crate::{Model, PAGE};

pub const PROBE: &[u8] = include_bytes!("../programs/probe.bin");
pub const HEAVY: &[u8] = include_bytes!("../programs/heavy.bin");
/// Where both lie.
pub const START: u16 = 0x8000;

/// For a 48K, or both halves for a 128K.
pub fn rom(model: Model) -> Vec<u8> {
    let mut one = include_bytes!("../programs/rom.bin").to_vec();
    one.resize(PAGE, 0xFF);
    if model == Model::K128 { [&one[..], &one].concat() } else { one }
}

/// A block as it is on a tape: its first byte, what is in it, and the sum.
pub fn block(flag: u8, data: &[u8]) -> Vec<u8> {
    let sum = data.iter().fold(flag, |all, b| all ^ b);
    [&[flag], data, &[sum]].concat()
}

/// The one in front of a program, as the ROM has them; `fast` is a word that it doesn't use, and ours does.
fn header(size: usize, fast: u16) -> Vec<u8> {
    let mut all = b"\x03PROGRAM   ".to_vec();
    [size as u16, START, fast].iter().for_each(|n| all.extend(n.to_le_bytes()));
    block(0, &all)
}

pub fn tap(program: &[u8]) -> Vec<u8> {
    [header(program.len(), 0), block(0xFF, program)].iter().flat_map(|b| [&(b.len() as u16).to_le_bytes()[..], b].concat()).collect()
}

pub fn tzx(blocks: &[Vec<u8>]) -> Vec<u8> {
    [&b"ZXTape!\x1a\x01\x14"[..], &blocks.concat()].concat()
}

/// A block of the usual speed in a TZX.
pub fn usual(data: &[u8]) -> Vec<u8> {
    [&[0x10, 232, 3][..], &(data.len() as u16).to_le_bytes(), data].concat()
}

/// A faster one, with times of its own.
pub fn turbo(data: &[u8]) -> Vec<u8> {
    let mut all = vec![0x11];
    [1500u16, 300, 300, 500, 1000, 2000].iter().for_each(|n| all.extend(n.to_le_bytes()));
    all.extend([8, 232, 3]);
    all.extend(&(data.len() as u32).to_le_bytes()[..3]);
    all.extend(data);
    all
}

/// A program behind a loader of its own, in the words of a TZX: one block of the ROM's kind, one that is faster.
pub fn fast_tape(program: &[u8]) -> Vec<u8> {
    tzx(&[usual(&header(program.len(), 30)), turbo(&block(0xFF, program))])
}

/// A snapshot of the third version in which this program is about to start, with interrupts off.
pub fn z80(model: Model, program: &[u8]) -> Vec<u8> {
    let mut all = vec![0; 30];
    (all[8], all[9], all[10], all[29]) = (0xFF, 0x8F, 0x3F, 0x41);
    all.extend([54, 0]);
    let mut more = [0; 54];
    (more[0], more[1]) = (START as u8, (START >> 8) as u8);
    (more[2], more[3]) = if model == Model::K128 { (4, 0x10) } else { (0, 0) };
    all.extend(more);
    let pages: &[(u8, bool)] = if model == Model::K128 { &[(3, false), (4, false), (5, true), (6, false), (7, false), (8, false), (9, false), (10, false)] } else { &[(4, true), (5, false), (8, false)] };
    for (number, has_it) in pages {
        let mut packed = Vec::new();
        let mut left = PAGE;
        if *has_it {
            // None of ours has ED twice.
            packed.extend(program);
            left -= program.len();
        }
        while left > 0 {
            let now = left.min(255);
            packed.extend([0xED, 0xED, now as u8, 0]);
            left -= now;
        }
        all.extend((packed.len() as u16).to_le_bytes());
        all.push(*number);
        all.extend(packed);
    }
    all
}

/// The smaller kind for a 48K: where it goes on lies on its stack.
pub fn sna(program: &[u8]) -> Vec<u8> {
    let mut all = vec![0; 27 + 3 * PAGE];
    (all[23], all[24], all[25], all[26]) = (0xF0, 0x8F, 1, 2);
    let ram = &mut all[27..];
    ram[PAGE..][..program.len()].copy_from_slice(program);
    ram[0x4FF0..][..2].copy_from_slice(&START.to_le_bytes());
    all
}
