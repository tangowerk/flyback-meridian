//! Songs of our own for the music player, made up here: nothing in this project belongs to somebody else.

use alloc::{vec, vec::Vec};

use luneo_beam_tune::make::{Sheet, Voice, cell};
use luneo_beam_tune::{Cell, Loop, SINE};

const ROWS: usize = 64;
/// Root, third and fifth of the chord of every bar, as in an XM: 49 is the C-4.
const CHORDS: [[u8; 3]; 4] = [[46, 49, 53], [42, 46, 49], [37, 41, 44], [44, 48, 51]];
const MELODY: [u8; 32] = [65, 0, 0, 68, 0, 0, 70, 0, 68, 0, 65, 0, 61, 0, 0, 0, 60, 0, 0, 61, 0, 0, 65, 0, 63, 0, 0, 0, 60, 0, 56, 0];

fn noise(count: usize, fall: i32) -> Vec<i16> {
    let mut random = 0x1234_5678u32;
    (0..count as i32)
        .map(|i| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            ((random as i16 as i32 * 3 / 4) * fall / (fall + i)) as i16
        })
        .collect()
}

fn voices() -> Vec<Voice> {
    let pulse = |high: usize| (0..64).map(|i| if i < high { 20_000 } else { -20_000 }).collect();
    let bass = (0..64).map(|i: i32| (SINE[(i * 4) as usize] as i32 * 150 + (32 - i) * 280) as i16).collect();
    // Falls from high to low.
    let (mut at, mut step) = (0u32, 1800u32);
    let kick = (0..4000)
        .map(|i| {
            at += step;
            step = (step * 1999 / 2000).max(150);
            (SINE[(at >> 8 & 255) as usize] as i32 * 250 * (4000 - i) / 4000) as i16
        })
        .collect();
    vec![
        Voice { envelope: vec![(0, 64), (6, 44), (40, 30), (80, 0)], sustain: Some(2), fade: 1500, vibrato: [0, 30, 5, 20], volume: 40, pan: 110, ..Voice::new("a song of our own,", pulse(20), Loop::Forward) },
        Voice { volume: 56, ..Voice::new("made up for the tests", bass, Loop::Forward) },
        Voice { volume: 22, pan: 190, ..Voice::new("of luneo-beam.", pulse(32), Loop::Forward) },
        Voice { wide: true, ..Voice::new("", kick, Loop::None) },
        Voice { volume: 44, pan: 140, ..Voice::new("Every line here is", noise(5000, 900), Loop::None) },
        Voice { volume: 20, pan: 70, relative: 12, ..Voice::new("the name of a sound.", noise(1200, 150), Loop::None) },
    ]
}

/// One pattern of four bars: melody, bass, chords, drums. `part`: how much of it plays.
fn pattern(part: usize) -> Vec<Cell> {
    (0..ROWS)
        .flat_map(|row| {
            let chord = CHORDS[row / 16];
            let melody = match MELODY[row / 2] {
                _ if row % 2 == 1 || part == 0 => cell(0, 0, 0, 0, 0),
                0 if row % 16 > 11 => cell(0, 0, 0, 4, 0x46),
                0 => cell(0, 0, 0, 0, 0),
                note => cell(note, 1, 0, if row % 32 == 6 { 3 } else { 0 }, if row % 32 == 6 { 0x20 } else { 0 }),
            };
            let bass = if row % 2 == 0 { cell(chord[0] - 12 + if row % 4 == 2 { 12 } else { 0 }, 2, 0, 0, 0) } else { cell(0, 0, 0, 10, 4) };
            let third = (chord[1] - chord[0]) << 4 | (chord[2] - chord[0]);
            let chords = if row % 4 == 0 { cell(chord[0] + 12, 3, 0, 0, third) } else { cell(0, 0, 0, 0, third) };
            let drums = match row % 8 {
                0 => cell(37, 4, 0, 0, 0),
                4 => cell(49, 5, 0, 0, 0),
                2 | 6 => cell(61, 6, 0, 0, 0),
                7 if row > 56 => cell(49, 5, 0, 12, 0x18),
                _ => cell(0, 0, 0, 0, 0),
            };
            [melody, bass, chords, if part == 0 && row < 32 { cell(0, 0, 0, 0, 0) } else { drums }]
        })
        .collect()
}

/// `channels`: a multiple of four; the others play the same a bit later and softer.
fn sheet(title: &'static str, channels: usize) -> Sheet {
    let wide = |pattern: Vec<Cell>| -> Vec<Cell> {
        (0..ROWS)
            .flat_map(|row| (0..channels).map(move |c| (row, c)))
            .map(|(row, c)| {
                let late = c / 4 * 3;
                let mut cell = if row >= late { pattern[(row - late) * 4 + c % 4] } else { Cell::default() };
                if c >= 4 && cell.note > 0 && cell.effect == 0 {
                    // Volume, or the panning where there is one.
                    (cell.effect, cell.value) = (12, (30 / (1 + c / 8)) as u8);
                }
                cell
            })
            .collect()
    };
    Sheet { title, channels, linear: true, speed: 6, tempo: 125, orders: vec![0, 1, 1, 2], patterns: vec![wide(pattern(0)), wide(pattern(1)), wide(pattern(2))], voices: voices() }
}

/// For the first Soundtrackers, which had no lower notes than the C-3 here.
fn early() -> Vec<u8> {
    let mut sheet = sheet("Four Old Lamps", 4);
    sheet.patterns.iter_mut().flatten().filter(|c| (1..37).contains(&c.note)).for_each(|c| c.note += 12);
    sheet.early()
}

/// The program in c64/tunes.asm.
const TUNES: &[u8] = include_bytes!("../c64/tunes.bin");

/// What the header of a SID file says of `TUNES`.
#[derive(Clone, Copy)]
pub struct Head {
    pub title: &'static str,
    pub rsid: bool,
    /// Of its entries.
    pub init: u16,
    pub play: u16,
    /// Bits 2 and 3: PAL, NTSC; 4 and 5: 6581, 8580; 6 and 7: the same for the second chip, and 8 and 9 for the third.
    pub flags: u16,
    /// How many there are.
    pub chips: u8,
}

pub const PSID: Head = Head { title: "Three Voices", rsid: false, init: 0x1000, play: 0x1003, flags: 0b01_01_00, chips: 1 };
/// It makes its own interrupt.
pub const RSID: Head = Head { title: "By Itself", rsid: true, init: 0x1006, play: 0, flags: 0b10_01_00, chips: 1 };
/// And samples as well.
pub const SAMPLES: Head = Head { title: "Four Voices", init: 0x1009, ..RSID };
pub const TWO: Head = Head { title: "Six Voices", flags: 0b10_01_01_00, chips: 2, ..PSID };
pub const THREE: Head = Head { title: "Nine Voices", flags: 0b01_10_01_01_00, chips: 3, ..PSID };

/// Three tunes: the second one ends after some notes, the third one goes by the timer.
pub fn sid(head: Head) -> Vec<u8> {
    let mut file = if head.rsid { b"RSID".to_vec() } else { b"PSID".to_vec() };
    // Version, where the data begins, no address: it is in front of the data. Then the entries, how many tunes, and the first.
    for word in [head.chips as u16 + 1, 0x7C, 0, head.init, head.play, 3, 1, 0, if head.rsid { 0 } else { 0b100 }] {
        file.extend(u16::to_be_bytes(word));
    }
    for text in [head.title, "luneo-beam", "2026 for its tests"] {
        file.extend(text.bytes().chain(core::iter::repeat(0)).take(32));
    }
    file.extend(head.flags.to_be_bytes());
    file.extend([0, 0, if head.chips > 1 { 0x42 } else { 0 }, if head.chips > 2 { 0x44 } else { 0 }]);
    file.extend(0x1000u16.to_le_bytes());
    file.extend(&TUNES[..TUNES.len() - 1]);
    file.push(head.chips - 1);
    file
}

/// One of each kind; the last one has every channel there can be.
pub fn all() -> Vec<(&'static str, Vec<u8>)> {
    vec![("probe.xm", sheet("Evening Beam", 8).xm()), ("probe.mod", sheet("Four Lamps", 4).module()), ("eight.mod", sheet("Eight Lamps", 8).module()), ("early.mod", early()), ("probe.sid", sid(PSID)), ("itself.sid", sid(RSID)), ("samples.sid", sid(SAMPLES)), ("two.sid", sid(TWO)), ("three.sid", sid(THREE)), ("heavy.xm", sheet("Thirty-two", 32).xm())]
}
