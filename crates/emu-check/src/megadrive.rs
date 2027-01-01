//! Programs of our own for the Mega Drive, for tests and measurements. There is no assembler for its processor here: the instructions stand as numbers, each with its text.

use alloc::{vec, vec::Vec};

use crate::amiga::Code;

/// Where the program is, behind header and vectors.
const START: u32 = 0x200;

fn header(name: &str, region: &[u8; 3]) -> Vec<u8> {
    let mut rom = vec![0; START as usize];
    // Any exception that nobody expects ends in the same loop.
    rom.chunks_exact_mut(4).take(64).for_each(|v| v.copy_from_slice(&START.to_be_bytes()));
    rom[..4].copy_from_slice(&0x00FF_FF00u32.to_be_bytes());
    rom[0x100..0x200].fill(b' ');
    let mut put = |at: usize, text: &[u8]| rom[at..at + text.len()].copy_from_slice(text);
    put(0x100, b"SEGA MEGA DRIVE (C)FLYB 2027.JAN");
    put(0x120, name.as_bytes());
    put(0x150, name.as_bytes());
    put(0x180, b"GM 00000000-00");
    put(0x190, b"J6");
    put(0x1F0, region);
    rom
}

fn rom(name: &str, region: &[u8; 3], code: Code, calls: [u32; 2]) -> Vec<u8> {
    let mut rom = header(name, region);
    rom[0x70..0x74].copy_from_slice(&calls[0].to_be_bytes());
    rom[0x78..0x7C].copy_from_slice(&calls[1].to_be_bytes());
    rom.extend(code.bytes());
    rom.resize(0x2_0000, 0);
    let size = rom.len() as u32 - 1;
    rom[0x1A0..0x1B0].copy_from_slice(&[[0; 4], size.to_be_bytes(), [0, 0xFF, 0, 0], [0, 0xFF, 0xFF, 0xFF]].concat());
    let sum = rom[0x200..].as_chunks::<2>().0.iter().fold(0u16, |sum, w| sum.wrapping_add(u16::from_be_bytes(*w)));
    rom[0x18E..0x190].copy_from_slice(&sum.to_be_bytes());
    rom
}

/// What the chip of the picture is asked for: a place in its memory, its colours or its scroll table.
#[derive(Clone, Copy)]
enum To {
    Tiles(u32),
    Colours,
    Scroll,
}

/// With a5 at its port of data.
trait Video {
    fn register(&mut self, n: u16, v: u8);
    fn to(&mut self, to: To);
    fn words(&mut self, words: &[u16]);
    fn sound(&mut self, half: u32, register: u8, v: u8);
    fn small(&mut self, program: &[u8]);
}

impl Video for Code {
    /// move.w #$8nvv,4(a5)
    fn register(&mut self, n: u16, v: u8) {
        self.set(4, 0x8000 | n << 8 | v as u16);
    }

    /// move.l #order,4(a5)
    fn to(&mut self, to: To) {
        let order = match to {
            To::Tiles(at) => 0x4000_0000 | (at & 0x3FFF) << 16 | at >> 14,
            To::Colours => 0xC000_0000,
            To::Scroll => 0x4000_0010,
        };
        self.w(&[0x2B7C]);
        self.at(order);
        self.w(&[4]);
    }

    /// move.w #word,(a5)
    fn words(&mut self, words: &[u16]) {
        words.iter().for_each(|w| self.w(&[0x3ABC, *w]));
    }

    /// A register of the YM2612, when it is ready: btst #7,$a04000; bne.s back
    fn sound(&mut self, half: u32, register: u8, v: u8) {
        for (at, v) in [(0xA0_4000 + 2 * half, register), (0xA0_4001 + 2 * half, v)] {
            self.w(&[0x0839, 7, 0xA0, 0x4000, 0x66F6]);
            self.byte(at, v);
        }
    }

    /// Stops the Z80, gives it a program and lets it go again: its bus stays ours until `move.w #0,$a11100`.
    fn small(&mut self, program: &[u8]) {
        // move.w #$100,$a11100; move.w #$100,$a11200; back: btst #0,$a11100; bne.s back
        self.w(&[0x33FC, 0x100, 0xA1, 0x1100, 0x33FC, 0x100, 0xA1, 0x1200, 0x0839, 0, 0xA1, 0x1100, 0x66F6]);
        program.iter().enumerate().for_each(|(i, b)| self.byte(0xA0_0000 + i as u32, *b));
    }
}

/// As much at once as a program can want: two planes scrolled by lines and columns, 80 sprites of 32x32 dots, shadow and highlight, an interrupt in every line that changes a colour and a
/// column, 7 KB moved at the end of each picture, a processor that writes to the picture's memory all the time, six channels with vibrato, and a Z80 that plays samples out of the cartridge.
pub fn heavy(region: &[u8; 3]) -> Vec<u8> {
    let mut c = Code::new(START);
    // move.w #$2700,sr; lea $c00000,a5
    c.w(&[0x46FC, 0x2700]);
    c.lea(5, 0xC0_0000);
    for (n, v) in [(0, 0x14), (1, 0x14), (2, 0x30), (3, 0), (4, 7), (5, 0x7C), (7, 0), (10, 0), (11, 7), (12, 0x89), (13, 0x3F), (15, 2), (16, 1), (17, 0), (18, 0)] {
        c.register(n, v);
    }
    // All of its memory gets numbers without order: move.w #$7fff,d1; move.l #1,d0
    c.to(To::Tiles(0));
    c.w(&[0x323C, 0x7FFF, 0x203C, 0, 1]);
    c.mark("fill");
    // mulu #$6255,d0; addi.l #$3619,d0; move.w d0,(a5)
    c.w(&[0xC0FC, 0x6255, 0x0680, 0, 0x3619, 0x3A80]);
    c.repeat(1, "fill");
    c.to(To::Colours);
    (0..64u16).for_each(|i| c.words(&[(i * 0x35B) & 0xEEE]));
    c.to(To::Scroll);
    (0..40u16).for_each(|i| c.words(&[i * 7]));
    c.to(To::Tiles(0xF800));
    for i in 0..80u16 {
        c.words(&[128 + i / 10 * 28, 0x0F00 | (i + 1) % 80, i << 13 | i * 16, 128 + i % 10 * 32]);
    }
    c.small(&[
        0xF3, 0x31, 0x00, 0x20, // di; ld sp,2000h
        0x21, 0x00, 0x60, 0xAF, 0x06, 0x09, 0x77, 0x10, 0xFD, // the first bank: ld hl,6000h; xor a; ld b,9; ld (hl),a; djnz
        0xED, 0x56, 0xFB, 0xC3, 0x40, 0x00, // im 1; ei; jp 40h
    ]);
    for (i, b) in [0xFB, 0xC9].into_iter().enumerate() {
        c.byte(0xA0_0038 + i as u32, b);
    }
    let plays = [
        0x3E, 0x2A, 0x32, 0x00, 0x40, 0x21, 0x00, 0x80, // ld a,2ah; ld (4000h),a; ld hl,8000h
        0x7E, 0x32, 0x01, 0x40, 0x2C, // 48h: ld a,(hl); ld (4001h),a; inc l
        0xE6, 0x0F, 0xF6, 0x90, 0x32, 0x11, 0x7F, // and 15; or 90h; ld (7f11h),a
        0xC5, 0xC1, 0xC3, 0x48, 0x00, // push bc; pop bc; jp 48h
    ];
    plays.into_iter().enumerate().for_each(|(i, b)| c.byte(0xA0_0040 + i as u32, b));
    c.sound(0, 0x22, 0x0F);
    c.sound(0, 0x2B, 0x80);
    for half in 0..2 {
        for i in 0..3 {
            for operator in [0, 4, 8, 12] {
                for (register, v) in [(0x30, 0x31 + operator), (0x40, 0x18), (0x50, 0x1F), (0x60, 0x80), (0x70, 0), (0x80, 0x0F)] {
                    c.sound(half, register + operator + i, v);
                }
            }
            for (register, v) in [(0xB0, 0x2C), (0xB4, 0xF7), (0xA4, 0x22 + i), (0xA0, 0x69)] {
                c.sound(half, register + i, v);
            }
            c.sound(0, 0x28, 0xF0 | 4 * half as u8 | i);
        }
    }
    // The Z80 begins anew: move.w #0,$a11200, some nops, move.w #$100,$a11200 would take the sound with it, so it only goes on.
    c.w(&[0x33FC, 0, 0xA1, 0x1100]);
    c.register(1, 0x74);
    // move.w #$2300,sr
    c.w(&[0x46FC, 0x2300]);
    c.mark("loop");
    c.lea(0, 0xFF_0000);
    c.lea(1, 0xFF_4000);
    // moveq #15,d0
    c.w(&[0x700F]);
    c.mark("copy");
    // move.l (a0)+,(a1)+; add.l d1,d2; move.l (a0)+,d3; eor.w d3,d2; lsr.l #3,d3; move.w d2,(a1)+
    c.w(&[0x22D8, 0xD481, 0x2618, 0xB742, 0xE68B, 0x32C2]);
    c.repeat(0, "copy");
    c.to(To::Tiles(0x6000));
    // move.w (a0)+,(a5), sixteen times
    (0..16).for_each(|_| c.w(&[0x3A98]));
    c.branch(0x6000, "loop");
    c.mark("line");
    c.to(To::Colours);
    // move.w d7,(a5); addq.w #1,d7
    c.w(&[0x3A87, 0x5247]);
    c.to(To::Scroll);
    c.w(&[0x3A87, 0x4E73]);
    c.mark("picture");
    for (n, v) in [(19, 0), (20, 0x0E), (21, 0), (22, 1), (23, 0)] {
        c.register(n, v);
    }
    c.w(&[0x2B7C, 0x4000, 0x0080, 4, 0x4E73]);
    let calls = [c.at_mark("line"), c.at_mark("picture")];
    rom("FLYBACK HEAVY", region, c, calls)
}
