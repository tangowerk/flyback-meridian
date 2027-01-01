//! Programs of our own for the Mega Drive, for tests and measurements. There is no assembler for its processor here: the instructions stand as numbers, each with its text.

use alloc::{vec, vec::Vec};

use crate::amiga::Code;

/// Where the program is, behind header and vectors.
const START: u32 = 0x200;

fn header(name: &str, region: &[u8; 3]) -> Vec<u8> {
    let mut rom = vec![0; START as usize];
    // Any exception that nobody expects ends in the same loop.
    rom.as_chunks_mut::<4>().0.iter_mut().take(64).for_each(|v| v.copy_from_slice(&START.to_be_bytes()));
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

/// A square for the sprites, 32x32 dots in 16 tiles, by columns: a ring in two colours.
fn ring(laced: bool) -> Vec<u16> {
    let dot = |x: i32, y: i32| {
        let far = (2 * x - 31) * (2 * x - 31) + (2 * y - 31) * (2 * y - 31);
        match far {
            ..200 => 15,
            500..800 => 9,
            800..960 => 15,
            _ => 0,
        }
    };
    // Laced, a tile has 16 lines, as high as 8 of the others.
    let high = if laced { 2 } else { 1 };
    (0..128 * high).flat_map(|i| [0, 4].map(|half| (0..4).fold(0, |all, n| all << 4 | dot(i / 32 / high * 8 + half + n, i % (32 * high) / high)))).collect()
}

/// A picture to look at: 64 colours, the right half of the lower ones in shadow, a grid up to the edges, and a ring for each of both controllers, which moves. The buttons of the first
/// let the small chip sound, those of the second the large one. From ff0000h on it has how many pictures there were, what both controllers say, and how often it was started, which its battery keeps.
pub fn probe(region: &[u8; 3], laced: bool) -> Vec<u8> {
    let mut c = Code::new(START);
    // move.w #$2700,sr; move.l #'SEGA',$a14000, which later consoles want
    c.w(&[0x46FC, 0x2700, 0x23FC, 0x5345, 0x4741, 0xA1, 0x4000]);
    c.lea(5, 0xC0_0000);
    // Laced in 256 dots, otherwise 320 without.
    let width = if laced { 0x0E } else { 0x89 };
    for (n, v) in [(0, 4), (1, 0x14), (2, 0x30), (3, 0), (4, 7), (5, 0x7C), (7, 0), (10, 0xFF), (11, 0), (12, width), (13, 0x3C), (15, 2), (16, 1), (17, 0), (18, 0)] {
        c.register(n, v);
    }
    c.to(To::Tiles(0));
    let lines = if laced { 16 } else { 8 };
    (0..16u16).for_each(|colour| (0..2 * lines).for_each(|_| c.words(&[colour * 0x1111])));
    // The grid.
    c.words(&[0xEEEE, 0xEEEE]);
    (1..lines).for_each(|_| c.words(&[0xE000, 0]));
    c.to(To::Tiles(128 * lines));
    c.words(&ring(laced));
    c.to(To::Colours);
    for i in 0..64u16 {
        let level = i % 8 * 2;
        let (red, green, blue) = [(1, 0, 0), (1, 1, 0), (0, 1, 0), (0, 1, 1), (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 0, 0)][i as usize / 8];
        let colour = if i / 8 == 7 { [0, 0x222, 0x444, 0x666, 0x888, 0xAAA, 0x46E, 0xEEE][i as usize % 8] } else { level * (red | green << 4 | blue << 8) };
        // The first is behind everything, and the grid has one of its own.
        c.words(&[if i == 0 { 0x200 } else if i == 14 { 0x864 } else { colour }]);
    }
    c.to(To::Scroll);
    c.words(&[0, 0]);
    c.to(To::Tiles(0xF000));
    c.words(&[0, 0]);
    c.to(To::Tiles(0xC000));
    let wide = if laced { 32 } else { 40 };
    for (x, y) in (0..32).flat_map(|y| (0..64).map(move |x| (x, y))) {
        let left = (wide - 32) / 2;
        let is_bar = (left..left + 32).contains(&x) && (2..26).contains(&y) && y % 6 != 1;
        // Of four rows two are in front: nothing in front is in shadow.
        let front = if y < 14 || x < wide / 2 { 0x8000 } else { 0 };
        c.words(&[if is_bar { front | ((y - 2) / 6) << 13 | ((x - left) / 2) } else { 0 }]);
    }
    c.to(To::Tiles(0xE000));
    (0..32 * 64).for_each(|i| c.words(&[if i / 64 < 14 || i % 64 < wide / 2 { 0x8010 } else { 0x10 }]));
    c.small(&[0xF3, 0x76]);
    for operator in [0, 4, 8, 12] {
        for (register, v) in [(0x30, 1), (0x40, if operator == 12 { 8 } else { 40 }), (0x50, 0x1F), (0x60, 0), (0x70, 0), (0x80, 0x0F)] {
            c.sound(0, register + operator, v);
        }
    }
    for (register, v) in [(0xB0, 0x20), (0xB4, 0xC0), (0xA4, 0x22), (0xA0, 0x69)] {
        c.sound(0, register, v);
    }
    // move.b #n,$c00011: 440 Hz, and silence for all four.
    [0x8E, 0x0F, 0x9F, 0xBF, 0xDF, 0xFF].into_iter().for_each(|v| c.byte(0xC0_0011, v));
    // addq.b #1,$200001; move.b $200001,$ff0009; clr.l $ff0000
    c.w(&[0x5239, 0x20, 1, 0x13F9, 0x20, 1, 0xFF, 9, 0x42B9, 0xFF, 0]);
    // lea $ff0010,a2; move.l #x y,(a2)+ for both rings
    c.lea(2, 0xFF_0010);
    c.w(&[0x24FC, 0x120, 0x108, 0x24FC, 0xC0, 0xC0]);
    c.register(1, 0x74);
    c.mark("loop");
    // stop #$2300; addq.l #1,$ff0000
    c.w(&[0x4E72, 0x2300, 0x52B9, 0xFF, 0]);
    c.lea(2, 0xFF_0010);
    c.lea(3, 0xFF_0004);
    for (n, port) in [0xA1_0003, 0xA1_0005].into_iter().enumerate() {
        c.lea(0, port);
        c.branch(0x6100, "pad");
        // move.w d0,(a3)+; move.w d0,d5
        c.w(&[0x36C0, 0x3A00]);
        // lsr.w #1,d0; bcc.s over; and add to or take from the place
        c.w(&[0xE248, 0x6404, 0x556A, 2, 0xE248, 0x6404, 0x546A, 2, 0xE248, 0x6402, 0x5552, 0xE248, 0x6402, 0x5452]);
        // andi.l #$01ff01ff,(a2)
        c.w(&[0x0292, 0x1FF, 0x1FF]);
        c.to(To::Tiles(0xF800 + 8 * n as u32));
        // move.w 2(a2),(a5); two words; move.w (a2),(a5); addq.l #4,a2
        c.w(&[0x3AAA, 2]);
        c.words(&[0x0F00 | (1 - n as u16), 0x8020 | (n as u16) << 13]);
        c.w(&[0x3A92, 0x588A]);
        // andi.w #$ff0,d5; beq.s off
        c.w(&[0x0245, 0xFF0]);
        let (off, over) = [("off 0", "over 0"), ("off 1", "over 1")][n];
        c.branch(0x6700, off);
        if n == 0 { c.byte(0xC0_0011, 0x92) } else { c.sound(0, 0x28, 0xF0) }
        c.branch(0x6000, over);
        c.mark(off);
        if n == 0 { c.byte(0xC0_0011, 0x9F) } else { c.sound(0, 0x28, 0) }
        c.mark(over);
    }
    c.branch(0x6000, "loop");
    // d0: what is held at the port (a0), a bit for each: up, down, left, right, B, C, A, Start, Z, Y, X, Mode.
    c.mark("pad");
    // move.b #$40,6(a0); then its line up and down as often as one with six buttons wants it, with time for it
    c.w(&[0x117C, 0x40, 6]);
    let line = |c: &mut Code, v: u16| c.w(&[0x10BC, v, 0x4E71, 0x4E71, 0x4E71]);
    line(&mut c, 0x40);
    // move.b (a0),d0, and so on up to d3
    c.w(&[0x1010]);
    line(&mut c, 0);
    c.w(&[0x1210]);
    [0x40, 0, 0x40, 0].into_iter().for_each(|v| line(&mut c, v));
    c.w(&[0x1410]);
    line(&mut c, 0x40);
    c.w(&[0x1610]);
    // andi.w #$3f,d0; andi.w #$30,d1; lsl.w #2,d1; or.w d1,d0
    c.w(&[0x0240, 0x3F, 0x0241, 0x30, 0xE549, 0x8041]);
    // andi.w #15,d2; bne.s three; andi.w #15,d3; lsl.w #8,d3; or.w d3,d0; bra.s all; three: ori.w #$f00,d0; all: not.w d0; andi.w #$fff,d0; rts
    c.w(&[0x0242, 15, 0x660A, 0x0243, 15, 0xE14B, 0x8043, 0x6004, 0x0040, 0xF00, 0x4640, 0x0240, 0xFFF, 0x4E75]);
    c.mark("picture");
    c.w(&[0x4E73]);
    let picture = c.at_mark("picture");
    let mut rom = rom(if laced { "FLYBACK LACED" } else { "FLYBACK PROBE" }, region, c, [picture; 2]);
    rom[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3F, 0xFF]);
    rom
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
        c.words(&[128 + i / 10 * 28, 0x0F00 | ((i + 1) % 80), (i << 13) | (i * 16), 128 + i % 10 * 32]);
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
            c.sound(0, 0x28, 0xF0 | (4 * half as u8) | i);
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
