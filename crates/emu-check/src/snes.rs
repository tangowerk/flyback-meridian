//! Cartridges of our own for the Super Nintendo. One program in all of them: it fills the chips' memories from the ROM, gives the sound chip a program, and then counts
//! its pictures, shows what both controllers say in the colour behind everything and moves the picture by it. What is different are the registers and what is in the memories.
//!
//! There is no assembler for its processors where this is built, so the instructions are written as their bytes, with their names beside.

use alloc::{vec, vec::Vec};

/// Of a bank of the ROM, which is seen from 0x8000 on.
const BANK: usize = 0x8000;
/// Where in the ROM: the picture's memory (two banks), and the small ones in one.
const VRAM: usize = BANK;
const COLOURS: usize = 3 * BANK;
const OBJECTS: usize = COLOURS + 0x200;
const SOUND: usize = COLOURS + 0x800;
/// Tables for the lines, in the first bank so that no bank has to be said twice.
const TABLES: usize = 0x4000;
/// What a second processor does.
const SECOND: usize = 0x3F00;

/// In the console's memory: pictures, and what both controllers say. The battery keeps how often it was started and how many pictures there were.
pub const PICTURES: usize = 0x7E_0010;
pub const HELD: usize = 0x7E_0012;
pub const STARTS: usize = 0x70_0000;

/// What a cartridge is to do.
#[derive(Default)]
struct Scene {
    pal: bool,
    registers: Vec<(u8, u8)>,
    vram: Vec<u8>,
    colours: Vec<u16>,
    objects: Vec<u8>,
    /// For the channels from 1 on: how, to which register, and the table.
    lines: Vec<(u8, u8, Vec<u8>)>,
    /// Voices that sound, and whether there is an echo.
    voices: u8,
    /// An interrupt in every line, in its middle, and something to compute all the time.
    busy: bool,
    /// One with a chip that multiplies.
    chip: bool,
    /// One with a second processor.
    second: bool,
    /// One with a chip for pictures, which only counts here.
    drawn: bool,
}

struct Code(Vec<u8>);

impl Code {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend(bytes);
    }

    fn here(&self) -> usize {
        self.0.len()
    }

    /// A branch back to `to`.
    fn back(&mut self, op: u8, to: usize) {
        let far = to as isize - (self.0.len() as isize + 2);
        self.put(&[op, i8::try_from(far).expect("near") as u8]);
    }

    /// lda #value / sta register
    fn set(&mut self, register: u16, value: u8) {
        let [low, high] = register.to_le_bytes();
        self.put(&[0xA9, value, 0x8D, low, high]);
    }

    /// `size` bytes of the ROM through channel 0 to a register of the chips at 0x2100: `how` 1 for two registers, 0 for one.
    fn move_to(&mut self, how: u8, register: u8, from: usize, size: usize) {
        let [low, high] = ((from % BANK + BANK) as u16).to_le_bytes();
        let [few, many] = (size as u16).to_le_bytes();
        for (at, value) in [(0x4300, how), (0x4301, register), (0x4302, low), (0x4303, high), (0x4304, (from / BANK) as u8), (0x4305, few), (0x4306, many), (0x420B, 1)] {
            self.set(at, value);
        }
    }
}

/// The program of the sound chip, from 0x200 on, and its samples: writes a table of registers, then the first voice's tone is what the console says.
fn sound(voices: u8, rich: bool) -> Vec<u8> {
    let mut all = vec![
        0xCD, 0x00, //             mov x, #0
        0xF5, 0x00, 0x03, // 0202  mov a, 0300 + x
        0x68, 0xFF, //             cmp a, #FF
        0xF0, 0x0B, //             beq 0214
        0xC4, 0xF2, 0x3D, //       mov F2, a / inc x
        0xF5, 0x00, 0x03, //       mov a, 0300 + x
        0xC4, 0xF3, 0x3D, //       mov F3, a / inc x
        0x2F, 0xEE, //             bra 0202
        0xE4, 0xF4, // 0214        mov a, F4
        0x8F, 0x03, 0xF2, //       mov F2, #03
        0x28, 0x0F, 0x08, 0x04, // and a, #0F / or a, #04
        0xC4, 0xF3, //             mov F3, a
        0x2F, 0xF3, //             bra 0214
    ];
    all.resize(0x100, 0);
    // Flags (echo off while it is set up), where the samples' list is, noise and modulation none.
    let mut table = vec![0x6C, 0x20, 0x5D, 0x04, 0x3D, if rich { 0x80 } else { 0 }, 0x2D, if rich { 0x04 } else { 0 }, 0x0C, 0x50, 0x1C, 0x50];
    if rich {
        // An echo of 32 ms from 0x6000 on, with a filter.
        table.extend([0x6D, 0x60, 0x7D, 2, 0x0D, 0x40, 0x2C, 0x28, 0x3C, 0xD8, 0x4D, 0x7F, 0x6C, 0x0A]);
        (0..8u8).for_each(|n| table.extend([n << 4 | 15, [0x58, 0x10, 0x0C, 0x08, 0x04, 0, 0, 0xF8][n as usize]]));
    }
    for voice in 0..8u8 {
        let at = voice << 4;
        // Loudness of both sides, tone, sample, envelope: some of each kind.
        table.extend([at, 0x20 + 4 * voice, at | 1, 0x40 - 4 * voice, at | 2, 0x37u8.wrapping_mul(voice), at | 3, 4 + voice, at | 4, voice & 1, at | 5, if voice & 2 == 0 { 0x8A } else { 0 }, at | 6, 0xE0, at | 7, if voice & 4 == 0 { 0x60 } else { 0xCE }]);
    }
    table.extend([0x5C, 0, 0x4C, voices, 0xFF]);
    assert!(table.len() <= 0x100);
    all.extend(table);
    all.resize(0x200, 0);
    // Two samples, both again and again: a square, and one that is made of differences.
    all.extend([0x10, 4, 0x10, 4, 0x20, 4, 0x20, 4]);
    all.resize(0x210, 0);
    all.extend([0xB3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
    all.resize(0x220, 0);
    all.extend([0xB0, 1, 0x23, 0x45, 0x67, 0x76, 0x54, 0x32, 0x10, 0x77, 0xFE, 0xDC, 0xBA, 0x98, 0x89, 0xAB, 0xCD, 0xEF]);
    all
}

fn cartridge(scene: Scene) -> Vec<u8> {
    let mut rom = vec![0xFF; 4 * BANK];
    let vram = &scene.vram[..];
    rom[VRAM..][..vram.len()].copy_from_slice(vram);
    for (i, colour) in scene.colours.iter().enumerate() {
        rom[COLOURS + 2 * i..][..2].copy_from_slice(&colour.to_le_bytes());
    }
    rom[OBJECTS..][..scene.objects.len()].copy_from_slice(&scene.objects);
    let sound = sound(scene.voices, scene.busy);
    rom[SOUND..][..sound.len()].copy_from_slice(&sound);

    let mut c = Code(Vec::new());
    c.put(&[0x78, 0x18, 0xFB, 0xC2, 0x10, 0xE2, 0x20]); // sei / clc / xce / rep #10 / sep #20
    c.put(&[0xA2, 0xFF, 0x1F, 0x9A, 0xA2, 0, 0, 0x86, 0x10, 0x86, 0x12, 0x86, 0x14]); // ldx #1FFF / txs / ldx #0 / stx 10, 12, 14
    c.put(&[0xAF, 0, 0, 0x70, 0x1A, 0x8F, 0, 0, 0x70]); // lda 700000 / inc / sta 700000
    c.set(0x2100, 0x8F);
    c.set(0x4200, 0);
    // All of the picture's registers, those that are written twice, too.
    (0x01..0x34).filter(|r| !matches!(r, 0x04 | 0x18 | 0x19 | 0x22)).for_each(|r| (0..2).for_each(|_| c.set(0x2100 | r, 0)));
    c.set(0x2115, 0x80);
    c.set(0x2116, 0);
    c.set(0x2117, 0);
    c.move_to(1, 0x18, VRAM, BANK);
    c.move_to(1, 0x18, VRAM + BANK, BANK);
    c.set(0x2121, 0);
    c.move_to(0, 0x22, COLOURS, 0x200);
    c.set(0x2102, 0);
    c.set(0x2103, 0);
    c.move_to(0, 0x04, OBJECTS, 0x220);
    scene.registers.iter().for_each(|(r, v)| c.set(0x2100 | *r as u16, *v));

    // The sound chip's program, as its start program wants it.
    let wait = |c: &mut Code, port: u8, value: u8| {
        let top = c.here();
        c.put(&[0xAD, port, 0x21, 0xC9, value]); // lda 2140 / cmp #value
        c.back(0xD0, top); // bne
    };
    wait(&mut c, 0x40, 0xAA);
    wait(&mut c, 0x41, 0xBB);
    c.set(0x2142, 0x00);
    c.set(0x2143, 0x02);
    c.set(0x2141, 1);
    c.set(0x2140, 0xCC);
    wait(&mut c, 0x40, 0xCC);
    c.put(&[0xA2, 0, 0]); // ldx #0
    let next = c.here();
    let [low, high] = ((SOUND % BANK + BANK) as u16).to_le_bytes();
    c.put(&[0xBF, low, high, (SOUND / BANK) as u8, 0x8D, 0x41, 0x21, 0x8A, 0x8D, 0x40, 0x21]); // lda SOUND, x / sta 2141 / txa / sta 2140
    let top = c.here();
    c.put(&[0xCD, 0x40, 0x21]); // cmp 2140
    c.back(0xD0, top);
    let [low, high] = (sound.len() as u16).to_le_bytes();
    c.put(&[0xE8, 0xE0, low, high]); // inx / cpx #size
    c.back(0xD0, next);
    c.set(0x2142, 0x00);
    c.set(0x2143, 0x02);
    c.set(0x2141, 0);
    c.set(0x2140, (sound.len() as u8).wrapping_add(1) | 1);

    let mut at = TABLES;
    for (i, (how, register, table)) in scene.lines.iter().enumerate() {
        rom[at..][..table.len()].copy_from_slice(table);
        let [low, high] = ((at + BANK) as u16).to_le_bytes();
        let channel = 0x4310 + 0x10 * i as u16;
        [*how, *register, low, high, 0].iter().zip(0..).for_each(|(v, n)| c.set(channel + n, *v));
        at += table.len();
    }
    c.set(0x420C, (((1u16 << scene.lines.len()) - 1) << 1) as u8);
    if scene.busy {
        c.set(0x4207, 150);
        c.set(0x4208, 0);
    }
    if scene.chip {
        for byte in CHIP_TOLD {
            let top = c.here();
            c.put(&[0xAF, 0, 0xC0, 0x30]); // lda 30C000
            c.back(0x10, top); // bpl
            c.put(&[0xA9, byte, 0x8F, 0, 0x80, 0x30]); // lda #byte / sta 308000
        }
        for at in 0..2 {
            let top = c.here();
            c.put(&[0xAF, 0, 0xC0, 0x30]);
            c.back(0x10, top);
            c.put(&[0xAF, 0, 0x80, 0x30, 0x85, CHIP_SAID as u8 + at]); // lda 308000 / sta 30
        }
    }
    if scene.second {
        let begin = (SECOND + BANK) as u16;
        c.set(0x2203, begin as u8);
        c.set(0x2204, (begin >> 8) as u8);
        c.set(0x2200, 0);
    }
    if scene.drawn {
        // It runs from its cache, so the console keeps the ROM. R1 = 0100, then for ever: R0 = R0 + 1, the word at R1 = R0.
        c.set(0x3030, 0);
        for (i, byte) in [0xF1, 0x00, 0x01, 0xD0, 0x31, 0x05, 0xFC, 0x01, 1, 1, 1, 1, 1, 1, 1, 1].into_iter().enumerate() {
            c.set(0x3100 + i as u16, byte);
        }
        for (port, value) in [(0x303A, 8), (0x301E, 0), (0x301F, 0)] {
            c.set(port, value);
        }
    }
    c.set(0x2100, 0x0F);
    c.put(&[0xAD, 0x11, 0x42]); // lda 4211
    c.set(0x4200, if scene.busy { 0x91 } else { 0x81 });
    if scene.busy {
        c.put(&[0x58]); // cli
        let top = c.here();
        // rep #20 / lda 20 / adc #3039 / sta 20 / xba / sta 7E2000 / eor 22 / sta 22 / asl / rol 22 / sep #20
        c.put(&[0xC2, 0x20, 0xA5, 0x20, 0x69, 0x39, 0x30, 0x85, 0x20, 0xEB, 0x8F, 0, 0x20, 0x7E, 0x45, 0x22, 0x85, 0x22, 0x0A, 0x26, 0x22, 0xE2, 0x20]);
        c.set(0x4202, 0xB7);
        c.set(0x4203, 0x5D);
        c.back(0x80, top); // bra
    } else {
        let top = c.here();
        c.put(&[0xCB]); // wai
        c.back(0x80, top); // bra
    }

    // Every picture.
    let nmi = c.here() + BANK;
    c.put(&[0xC2, 0x30, 0x48, 0xDA, 0xA5, 0x10, 0x1A, 0x85, 0x10, 0x8F, 2, 0, 0x70, 0xE2, 0x20]); // rep #30 / pha / phx / lda 10 / inc / sta 10 / sta 700002 / sep #20
    c.put(&[0xAD, 0x10, 0x42]); // lda 4210
    let top = c.here();
    c.put(&[0xAD, 0x12, 0x42, 0x4A]); // lda 4212 / lsr
    c.back(0xB0, top); // bcs
    c.put(&[0xAE, 0x18, 0x42, 0x86, 0x12, 0xAE, 0x1A, 0x42, 0x86, 0x14]); // ldx 4218 / stx 12 / ldx 421A / stx 14
    // What the first one holds is the colour, and what the second one holds, and both move the first background. And the tone.
    c.set(0x2121, 0);
    c.put(&[0xA5, 0x12, 0x4D, 0x15, 0, 0x8D, 0x22, 0x21, 0xA5, 0x13, 0x29, 0x7F, 0x8D, 0x22, 0x21]); // lda 12 / eor 15 / sta 2122 / lda 13 / and #7F / sta 2122
    c.put(&[0xA5, 0x13, 0x45, 0x14, 0x4A, 0x18, 0x65, 0x10, 0x8D, 0x0D, 0x21, 0x9C, 0x0D, 0x21]); // lda 13 / eor 14 / lsr / clc / adc 10 / sta 210D / stz 210D
    c.put(&[0xA5, 0x13, 0x8D, 0x40, 0x21]); // lda 13 / sta 2140
    if scene.second || scene.drawn {
        c.put(&[0xC2, 0x20, 0xAD, 0, 0x30, 0x85, CHIP_SAID as u8, 0xAD, 2, 0x30, 0x85, CHIP_SAID as u8 + 2, 0xE2, 0x20]); // rep #20 / lda 3000 / sta 30 / lda 3002 / sta 32 / sep #20
    }
    c.put(&[0xC2, 0x30, 0xFA, 0x68, 0x40]); // rep #30 / plx / pla / rti
    // In the middle of each line: a bit more or less of a colour that is added.
    let irq = c.here() + BANK;
    c.put(&[0xC2, 0x20, 0x48, 0xE2, 0x20, 0xAD, 0x11, 0x42, 0xE6, 0x18, 0xA5, 0x18, 0x29, 0x1F, 0x09, 0x20, 0x8D, 0x32, 0x21, 0xC2, 0x20, 0x68, 0x40]);
    // rep #20 / pha / sep #20 / lda 4211 / inc 18 / lda 18 / and #1F / ora #20 / sta 2132 / rep #20 / pla / rti
    assert!(c.here() < SECOND && at < 0x7FB0);
    rom[..c.here()].copy_from_slice(&c.0);
    if scene.second {
        // Multiplies 1234 by FF00, which is negative, puts the two bytes in the middle where both see them, and counts behind them for ever.
        let mut c = Code(Vec::new());
        for (port, value) in [(0x222A, 0xFF), (0x2250, 0), (0x2251, 0x34), (0x2252, 0x12), (0x2253, 0x00), (0x2254, 0xFF)] {
            c.set(port, value);
        }
        c.put(&[0xAD, 0x07, 0x23, 0x8D, 0, 0x30, 0xAD, 0x08, 0x23, 0x8D, 1, 0x30]); // lda 2307 / sta 3000 / lda 2308 / sta 3001
        let top = c.here();
        c.put(&[0xEE, 2, 0x30]); // inc 3002
        c.back(0xD0, top); // bne
        c.put(&[0xEE, 3, 0x30]); // inc 3003
        c.back(0x80, top); // bra
        rom[SECOND..][..c.here()].copy_from_slice(&c.0);
    }

    let header = &mut rom[0x7FC0..0x8000];
    header[..21].copy_from_slice(b"LUNEO-BEAM TEST      ");
    // 32 KB banks; ROM, RAM and battery; 128 KB and 8 KB; the country.
    header[21..27].copy_from_slice(&[if scene.second { 0x23 } else { 0x20 }, if scene.second { 0x35 } else if scene.drawn { 0x15 } else if scene.chip { 5 } else { 2 }, 7, 3, if scene.pal { 2 } else { 1 }, 0]);
    header[27..32].copy_from_slice(&[0, 0xFF, 0xFF, 0, 0]);
    header[0x2A..0x2C].copy_from_slice(&(nmi as u16).to_le_bytes());
    header[0x2E..0x30].copy_from_slice(&(irq as u16).to_le_bytes());
    header[0x3C..0x3E].copy_from_slice(&(BANK as u16).to_le_bytes());
    let sum = rom.iter().fold(0u16, |sum, b| sum.wrapping_add(*b as u16));
    rom[0x7FDC..0x7FE0].copy_from_slice(&[!sum as u8, (!sum >> 8) as u8, sum as u8, (sum >> 8) as u8]);
    rom
}

/// 256 tiles with so many bits for a dot, all different, with edges and grounds.
fn tiles(bits: usize) -> Vec<u8> {
    let mut all = vec![0; 256 * 8 * bits];
    for tile in 0..256 {
        for y in 0..8 {
            for x in 0..8 {
                let colour = match tile {
                    0 => 0,
                    t if x == y || x + y == t % 15 => t % ((1 << bits) - 1) + 1,
                    t if t & 3 == 1 => 0,
                    t => (t / 4 + x / 4 + y / 4) % (1 << bits),
                };
                for plane in 0..bits {
                    all[tile * 8 * bits + plane / 2 * 16 + 2 * y + plane % 2] |= ((colour >> plane & 1) << (7 - x)) as u8;
                }
            }
        }
    }
    all
}

fn colours() -> Vec<u16> {
    (0..256u32).map(|i| if i == 0 { 0x2000 } else { (i.wrapping_mul(0x9E37_79B1) >> 13) as u16 & 0x7FFF }).collect()
}

/// A map of 32 by 32 tiles.
fn map(tile: impl Fn(usize, usize) -> usize) -> Vec<u8> {
    (0..32 * 32).flat_map(|i| (tile(i % 32, i / 32) as u16).to_le_bytes()).collect()
}

/// Puts something into the picture's memory at a word.
fn place(vram: &mut Vec<u8>, at: usize, what: &[u8]) {
    vram.resize(vram.len().max(2 * at + what.len()), 0);
    vram[2 * at..][..what.len()].copy_from_slice(what);
}

/// Sprites in rows, so many of them, half of them large.
fn sprites(count: usize) -> Vec<u8> {
    let mut all: Vec<u8> = (0..128).flat_map(|i| if i < count { [(i * 37) as u8, (i * 11 % 220) as u8, (i * 3) as u8, (i * 2 % 16 + (i % 4) * 64 + (i % 3) * 16) as u8 & 0xFE] } else { [0, 240, 0, 0] }).collect();
    all.extend([0b1000_1000; 32]);
    all
}

/// Mode 1, one voice: text-like tiles on two backgrounds, a few sprites.
pub fn probe(pal: bool) -> Vec<u8> {
    let mut vram = Vec::new();
    place(&mut vram, 0x0000, &map(|x, y| ((x + y * 16) % 256) | ((y % 8) << 10)));
    place(&mut vram, 0x0400, &map(|x, y| if (x + y) % 5 == 0 { x + 1 } else { 0 }));
    place(&mut vram, 0x1000, &tiles(4));
    place(&mut vram, 0x4000, &tiles(4));
    cartridge(Scene { pal, registers: vec![(0x05, 1), (0x07, 0), (0x08, 4), (0x0B, 0x11), (0x01, 0x02), (0x2C, 0x13)], vram, colours: colours(), objects: sprites(12), voices: 1, ..Scene::default() })
}

/// What the cartridge with a chip tells it, two words, and where it keeps the answer.
const CHIP_TOLD: [u8; 4] = [0x00, 0x40, 0x34, 0x12];
pub const CHIP_SAID: usize = 0x7E_0030;

/// A cartridge with a chip whose program has to come from somewhere else.
pub fn chip() -> Vec<u8> {
    let mut vram = Vec::new();
    place(&mut vram, 0x1000, &tiles(4));
    cartridge(Scene { registers: vec![(0x05, 1), (0x0B, 0x11), (0x2C, 0x01)], vram, colours: colours(), objects: sprites(0), chip: true, ..Scene::default() })
}

/// A cartridge with a clock.
pub fn clocked() -> Vec<u8> {
    let mut rom = second();
    // S-RTC, 8 KB and a battery.
    (rom[0x7FD6], rom[0x7FD8]) = (0x55, 3);
    rom
}

/// A cartridge with a second processor.
pub fn second() -> Vec<u8> {
    let mut vram = Vec::new();
    place(&mut vram, 0x0000, &map(|x, y| (x + y * 32) % 256));
    place(&mut vram, 0x1000, &tiles(4));
    cartridge(Scene { registers: vec![(0x05, 1), (0x07, 0), (0x0B, 0x11), (0x2C, 0x01)], vram, colours: colours(), objects: sprites(0), voices: 1, second: true, ..Scene::default() })
}

/// A cartridge with a chip that computes pictures.
pub fn drawn() -> Vec<u8> {
    let mut vram = Vec::new();
    place(&mut vram, 0x1000, &tiles(4));
    cartridge(Scene { registers: vec![(0x05, 1), (0x0B, 0x11), (0x2C, 0x01)], vram, colours: colours(), objects: sprites(0), voices: 1, drawn: true, ..Scene::default() })
}

/// A program of our own for the chip: again and again it takes two words and answers with the upper half of their product, doubled.
pub fn chip_program() -> Vec<u8> {
    let wait = |at: u32| 2 << 22 | 0x0BE << 13 | at << 2;
    let code = [
        8 << 4,                             // asks
        wait(1),
        9 << 4 | 10,                        // K = DR
        8 << 4,                             // asks
        wait(4),
        9 << 4 | 13,                        // L = DR
        1 << 20 | 3 << 16 | 1 << 4,         // A = 0
        2 << 20 | 1 << 16,                  // A = M
        1 << 4 | 6,                         // DR = A
        wait(9),
        2 << 22 | 0x100 << 13,              // from the top
    ];
    let mut file = vec![0; 2048 * 3 + 1024 * 2];
    code.iter().enumerate().for_each(|(i, op)| file[i * 3..][..3].copy_from_slice(&op.to_le_bytes()[..3]));
    file
}

/// Everything at once: four backgrounds, 128 sprites, windows, colours that are added, seven channels that change registers in every line, an interrupt in every line, eight voices with an echo.
pub fn heavy() -> Vec<u8> {
    let mut vram = Vec::new();
    (0..4).for_each(|n| place(&mut vram, 0x400 * n, &map(|x, y| ((x * (n + 1) + y * 7) % 256) | (((y + n) % 8) << 10) | (x & 1) << 13)));
    place(&mut vram, 0x1000, &tiles(2));
    place(&mut vram, 0x2000, &tiles(4));
    place(&mut vram, 0x4000, &tiles(4));
    let wave = |far: usize, step: usize| {
        let mut table = Vec::new();
        for block in [0xF0u8, 0xF0] {
            table.push(block);
            (0..112).for_each(|i: usize| table.extend([(i * step % far) as u8, (i / 64) as u8]));
        }
        table.push(0);
        table
    };
    let lines = vec![(2, 0x0F, wave(64, 3)), (2, 0x11, wave(200, 5)), (2, 0x13, wave(90, 1)), (1, 0x26, wave(250, 2)), (2, 0x0E, wave(30, 1)), (2, 0x10, wave(16, 7)), (0, 0x05, [vec![0x40, 0, 0x40, 1 | 8, 0x40, 1, 0x40, 0], vec![0]].concat())];
    cartridge(Scene {
        registers: vec![(0x05, 0), (0x07, 0), (0x08, 4), (0x09, 8), (0x0A, 12), (0x0B, 0x11), (0x0C, 0x11), (0x01, 0x62), (0x23, 0x22), (0x25, 0x02), (0x2C, 0x1F), (0x2D, 0x15), (0x2E, 0x01), (0x30, 0x02), (0x31, 0x3F)],
        vram, colours: colours(), objects: sprites(128), lines, voices: 0xFF, busy: true, ..Scene::default()
    })
}

/// 512 dots and both fields of a picture: mode 5.
pub fn laced() -> Vec<u8> {
    let mut vram = Vec::new();
    place(&mut vram, 0x0000, &map(|x, y| ((x * 2 + y * 32) % 256) | ((y % 8) << 10)));
    place(&mut vram, 0x0400, &map(|x, _| x % 2));
    place(&mut vram, 0x1000, &tiles(4));
    place(&mut vram, 0x2000, &tiles(2));
    cartridge(Scene { registers: vec![(0x05, 5), (0x07, 0), (0x08, 4), (0x0B, 0x21), (0x2C, 0x03), (0x2D, 0x03), (0x33, 0x01)], vram, colours: colours(), objects: sprites(0), voices: 3, ..Scene::default() })
}

/// A ground that goes into the distance: mode 7, and the same with 239 lines.
pub fn ground() -> Vec<u8> {
    let mut vram = vec![0; 0x8000];
    for at in 0..0x4000 {
        let (x, y) = (at % 128, at / 128);
        vram[2 * at] = ((x / 2 + y / 2) % 4) as u8;
        vram[2 * at + 1] = if at / 64 < 4 { let (x, y) = (at % 8, at % 64 / 8); (at / 64 * 64 + if x == 0 || y == 0 { 40 } else { 3 }) as u8 + 1 } else { 0 };
    }
    let near = |sign: i32| {
        let mut table = vec![1, 0, 0];
        for block in 0..2 {
            table.push(0xF7);
            (0..119).for_each(|i| table.extend(((sign * 0x1_8000 / (block * 119 + i + 20)) as i16).to_le_bytes()));
        }
        table.push(0);
        table
    };
    cartridge(Scene {
        registers: vec![(0x05, 7), (0x1F, 128), (0x1F, 0), (0x20, 128), (0x20, 0), (0x2C, 0x01), (0x33, 0x04)], vram, colours: colours(), objects: sprites(0), voices: 5,
        lines: vec![(2, 0x1B, near(1)), (2, 0x1E, near(1)), (2, 0x1C, near(0))], ..Scene::default()
    })
}
