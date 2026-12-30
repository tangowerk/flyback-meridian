//! A board and a cartridge of our own for the Neo Geo, as .zips with a file for each chip.

use alloc::{vec, vec::Vec};

use crate::amiga::{BEQ, BNE, BRA, Code};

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
    // Which lines of a sprite are left at each size.
    let mut rows = vec![0; 0x2_0000];
    (0..256).for_each(|size| (0..=size).for_each(|i| rows[size << 8 | i] = (i * 256 / (size + 1)) as u8));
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

/// Numbers that look like chance.
fn noise(i: usize) -> u8 {
    ((i as u32 ^ 0x5BD1_E995).wrapping_mul(0x9E37_79B9) >> 19) as u8
}

/// As busy as a game: three layers of columns that move, 96 smaller sprites that bounce off the edges, some of them shrunk, letters, a program that
/// computes and copies until the picture is over, and all voices of the sound. For the profile (scripts/profile.sh) and to measure.
pub fn busy() -> Vec<u8> {
    const BLS: u16 = 0x6300;
    // What bounces, what goes to the video chip of it, and two places to copy between.
    let (objects, sizes, rows, columns, source) = (0x10_1000, 0x10_2000, 0x10_2400, 0x10_2800, 0x10_3000);
    let mut c = Code::new(0x122);
    let absolute = |c: &mut Code, at: u32, value: u16| c.w(&set(at, value));
    c.w(&[0x46FC, 0x2700]); // move.w #$2700,sr
    c.lea(5, 0x3C_0000);
    c.lea(6, 0x10_0000);
    // The first words, the letters and the sound's program are the cartridge's.
    absolute(&mut c, 0x3A_0012, 0);
    absolute(&mut c, 0x3A_001A, 0);
    c.lea(0, 0x40_0000);
    c.w(&[0x3E3C, 0x0FFF, 0x7000]); // move.w #$fff,d7 ; moveq #0,d0
    c.mark("colour");
    c.w(&[0x30C0, 0x0640, 0x1357]); // move.w d0,(a0)+ ; addi.w #$1357,d0
    c.repeat(7, "colour");

    // All tiles: any number, a palette, every fourth in a mirror.
    c.w(&[0x3B7C, 1, 4, 0x3ABC, 0]); // move.w #1,4(a5) ; move.w #0,(a5)
    c.w(&[0x3E3C, 381 * 32, 0x7000]);
    c.mark("tile");
    c.w(&[0x0640, 0x0123, 0x3B40, 2]); // addi.w #$123,d0 ; move.w d0,2(a5)
    c.w(&[0x3200, 0xE949, 0x0241, 0x1F00]); // move.w d0,d1 ; lsl.w #4,d1 ; andi.w #$1f00,d1
    c.w(&[0x7403, 0xC447]); // moveq #3,d2 ; and.w d7,d2
    c.branch(BNE, "as it is");
    c.w(&[0x5241]); // addq.w #1,d1
    c.mark("as it is");
    c.w(&[0x3B41, 2]); // move.w d1,2(a5)
    c.repeat(7, "tile");
    // Letters here and there.
    c.w(&[0x3ABC, 0x7000, 0x3E3C, 40 * 32 - 1]);
    c.mark("letter");
    c.w(&[0x7000, 0x7407, 0xC447]); // moveq #0,d0 ; moveq #7,d2 ; and.w d7,d2
    c.branch(BNE, "none");
    c.w(&[0x3007, 0x0240, 0x003F, 0x0040, 0x2000]); // move.w d7,d0 ; andi.w #$3f,d0 ; ori.w #$2000,d0
    c.mark("none");
    c.w(&[0x3B40, 2]);
    c.repeat(7, "letter");
    // The layers: 21 columns of 16 tiles hang on the first one each.
    for (first, from) in [(1u16, 496u16), (22, 440), (43, 330)] {
        c.w(&[0x3ABC, 0x8200 + first, 0x3B7C, from << 7 | if first == 43 { 8 } else { 16 }, 2, 0x7E13]); // the first one's rows ; moveq #19,d7
        let name = ["first", "second", "third"][first as usize / 21];
        c.mark(name);
        c.w(&[0x3B7C, 0x40, 2]);
        c.repeat(7, name);
        c.w(&[0x3ABC, 0x8000 + first, 0x7E14]); // moveq #20,d7
        let name = ["first size", "second size", "third size"][first as usize / 21];
        c.mark(name);
        c.w(&[0x3B7C, 0x0FFF, 2]);
        c.repeat(7, name);
    }
    // Place, speed and size of each object.
    c.lea(0, objects);
    c.w(&[0x7E5F]); // moveq #95,d7
    c.mark("object");
    c.w(&[0x3007, 0xC0FC, 0x9E37]); // move.w d7,d0 ; mulu #$9e37,d0
    for (and, more) in [(0xFF, false), (0x7F, false), (3, true), (3, true)] {
        c.w(&[0x3200, 0x0241, and]); // move.w d0,d1 ; andi.w #and,d1
        if more {
            c.w(&[0x5241]);
        }
        c.w(&[0x30C1, 0xE688]); // move.w d1,(a0)+ ; lsr.l #3,d0
    }
    c.w(&[0x323C, 0x0FFF, 0x7403, 0xC447]); // move.w #$fff,d1
    c.branch(BNE, "large");
    c.w(&[0x323C, 0x09A0]);
    c.mark("large");
    c.w(&[0x30C1, 0x5C48]); // move.w d1,(a0)+ ; addq.w #6,a0
    c.repeat(7, "object");
    // Something to compute with.
    c.lea(0, source);
    c.w(&[0x3E3C, 0x07FF, 0x203C, 0x1234, 0x5678]); // move.w #$7ff,d7 ; move.l #$12345678,d0
    c.mark("number");
    c.w(&[0xEB98, 0x0680, 0x9E37, 0x79B9, 0x30C0]); // rol.l #5,d0 ; addi.l #$9e3779b9,d0 ; move.w d0,(a0)+
    c.repeat(7, "number");
    // It has asked since it was switched on.
    c.w(&[0x3B7C, 7, 12, 0x46FC, 0x2000]); // move.w #7,12(a5) ; move.w #$2000,sr

    c.mark("main");
    c.w(&[0x4256]); // clr.w (a6)
    c.lea(0, objects);
    c.lea(1, rows);
    c.lea(2, columns);
    c.lea(3, sizes);
    c.w(&[0x7E5F]);
    c.mark("moves");
    c.w(&[0x3010, 0xD068, 4, 0x0C40, 300]); // move.w (a0),d0 ; add.w 4(a0),d0 ; cmpi.w #300,d0
    c.branch(BLS, "in x");
    c.w(&[0x4468, 4, 0xD068, 4]); // neg.w 4(a0) ; add.w 4(a0),d0
    c.mark("in x");
    c.w(&[0x3080, 0x3228, 2, 0xD268, 6, 0x0C41, 208]); // move.w d0,(a0) ; the same with y in d1
    c.branch(BLS, "in y");
    c.w(&[0x4468, 6, 0xD268, 6]);
    c.mark("in y");
    c.w(&[0x3141, 2]); // move.w d1,2(a0)
    c.w(&[0xEF48, 0x34C0]); // lsl.w #7,d0 ; move.w d0,(a2)+
    c.w(&[0x343C, 496, 0x9441, 0xEF4A, 0x0042, 2, 0x32C2]); // move.w #496,d2 ; sub.w d1,d2 ; lsl.w #7,d2 ; ori.w #2,d2 ; move.w d2,(a1)+
    c.w(&[0x36E8, 8, 0x41E8, 16]); // move.w 8(a0),(a3)+ ; lea 16(a0),a0
    c.repeat(7, "moves");
    c.w(&[0x7A02]); // moveq #2,d5
    c.mark("rounds");
    c.branch(0x6100, "work"); // bsr
    c.repeat(5, "rounds");
    c.mark("waits");
    c.w(&[0x4A56]); // tst.w (a6)
    c.branch(BEQ, "waits");
    c.branch(BRA, "main");

    c.mark("work");
    c.lea(0, source);
    c.lea(1, source + 0x1000);
    c.w(&[0x7E0F]);
    c.mark("copies");
    c.w(&[0x4CD8, 0x0C0F, 0x48D1, 0x0C0F, 0x43E9, 24]); // movem.l (a0)+,d0-d3/a2-a3 ; movem.l d0-d3/a2-a3,(a1) ; lea 24(a1),a1
    c.repeat(7, "copies");
    c.w(&[0x7E3F]);
    c.mark("computes");
    c.w(&[0x3007, 0xC0C7, 0x0680, 1, 0x2345, 0x80FC, 37]); // move.w d7,d0 ; mulu d7,d0 ; addi.l #$12345,d0 ; divu #37,d0
    c.w(&[0x4840, 0xE648, 0x48C0, 0xD280, 0xEB99, 0xB340, 0x0F01]); // swap d0 ; lsr.w #3,d0 ; ext.l d0 ; add.l d0,d1 ; rol.l #5,d1 ; eor.w d1,d0 ; btst d7,d1
    c.branch(BEQ, "even");
    c.w(&[0x5210]); // addq.b #1,(a0)
    c.mark("even");
    c.w(&[0x1418, 0xB419]); // move.b (a0)+,d2 ; cmp.b (a1)+,d2
    c.branch(BNE, "other");
    c.w(&[0x5302]); // subq.b #1,d2
    c.mark("other");
    c.repeat(7, "computes");
    // Then a bit of everything that programs are made of, each condition with a branch.
    c.lea(0, source);
    c.lea(1, source + 0x1000);
    c.w(&[0x7E1F, 0x7608]); // moveq #31,d7 ; moveq #8,d3
    c.mark("mixes");
    c.w(&[0x2010, 0x2280, 0x1228, 1, 0x1341, 1, 0x2428, 4, 0x3342, 4]); // move.l (a0),d0 ; d0,(a1) ; move.b 1(a0),d1 ; d1,1(a1) ; move.l 4(a0),d2 ; move.w d2,4(a1)
    c.w(&[0x3030, 0x3006, 0x3380, 0x3006, 0x45E8, 64, 0x3222, 0x3501]); // move.w 6(a0,d3.w),d0 ; d0,6(a1,d3.w) ; lea 64(a0),a2 ; move.w -(a2),d1 ; d1,-(a2)
    c.w(&[0x283C, 0x1234, 0x5678, 0x3839, 0x10, 0x3000, 0x33C4, 0x10, 0x5000]); // move.l #$12345678,d4 ; move.w $103000,d4 ; d4,$105000
    c.w(&[0x4A40, 0x4A10, 0x4A81, 0x4244, 0x4284, 0x4229, 2]); // tst.w d0 ; tst.b (a0) ; tst.l d1 ; clr.w d4 ; clr.l d4 ; clr.b 2(a1)
    c.w(&[0xD050, 0xD280, 0xD200, 0x9240, 0x9280, 0x0640, 77, 0x0440, 5]); // add.w (a0),d0 ; add.l d0,d1 ; add.b ; sub.w ; sub.l ; addi.w #77,d0 ; subi.w #5,d0
    c.w(&[0x588A, 0x5251, 0x5344, 0xD4C3, 0xD5C3, 0x95C3, 0xD151]); // addq.l #4,a2 ; addq.w #1,(a1) ; subq.w #1,d4 ; adda.w d3,a2 ; adda.l ; suba.l ; add.w d0,(a1)
    c.w(&[0xC240, 0x0200, 0x7F, 0x8240, 0x0040, 0x0101, 0xB141, 0x4640, 0x4480]); // and.w d0,d1 ; andi.b #$7f,d0 ; or.w d0,d1 ; ori.w #$101,d0 ; eor.w d0,d1 ; not.w d0 ; neg.l d0
    c.w(&[0x4880, 0x48C0, 0x4840, 0xC141, 0xE348, 0xE580, 0xE840, 0xE088, 0xE258, 0xE768]); // ext ; swap ; exg d0,d1 ; lsl.w #1,d0 ; asl.l #2 ; asr.w #4 ; lsr.l #8 ; ror.w #1 ; lsl.w d3
    c.w(&[0x0800, 3, 0x08D1, 2, 0x0891, 2, 0x08C0, 1, 0xC1C3, 0xC0C3, 0x81C3]); // btst #3,d0 ; bset #2,(a1) ; bclr ; bset #1,d0 ; muls d3,d0 ; mulu ; divs
    c.w(&[0x32BC, 9, 0x3290, 0x2368, 8, 8, 0x45F0, 0x3002, 0x2448]); // move.w #9,(a1) ; (a0),(a1) ; move.l 8(a0),8(a1) ; lea 2(a0,d3.w),a2 ; movea.l a0,a2
    c.w(&[0x4E54, 0xFFF8, 0x4E5C, 0x2F00, 0x201F, 0x48E7, 0xC000, 0x4CDF, 3, 0x303A, 2]); // link a4,#-8 ; unlk ; move.l d0,-(sp) ; (sp)+,d0 ; movem.l ; move.w 2(pc),d0
    c.w(&[0x3010, 0x3228, 2, 0x0C00, 5, 0x0C50, 9, 0xB3C8, 0xB250, 0xB480]); // move.w (a0),d0 ; 2(a0),d1 ; cmpi.b #5,d0 ; cmpi.w #9,(a0) ; cmpa.l a0,a1 ; cmp.w (a0),d1 ; cmp.l d0,d2
    for condition in 2..16 {
        c.w(&[0xB240, 0x6002 | condition << 8, 0x5244]); // cmp.w d0,d1 ; bcc over it ; addq.w #1,d4
    }
    c.w(&[0x57C4, 0x56C4]); // seq d4 ; sne d4
    c.branch(0x6100, "nothing");
    c.w(&[0x41E8, 14, 0x43E9, 14]); // lea 14(a0),a0 ; lea 14(a1),a1
    c.repeat(7, "mixes");
    c.mark("nothing");
    c.w(&[0x4E75]); // rts

    c.mark("picture");
    c.w(&[0x48E7, 0xFFFE]); // movem.l d0-a6,-(sp)
    c.w(&[0x3B7C, 4, 12]);
    absolute(&mut c, 0x30_0000, 0);
    for (table, to, name) in [(rows, 0x8240, "rows"), (columns, 0x8440, "columns"), (sizes, 0x8040, "sizes")] {
        c.lea(0, table);
        c.w(&[0x3ABC, to, 0x7E5F]);
        c.mark(name);
        c.w(&[0x3B58, 2]); // move.w (a0)+,2(a5)
        c.repeat(7, name);
    }
    // The layers move, two of them against each other, and a column gets other tiles.
    c.w(&[0x526E, 2, 0x302E, 2, 0xEF48]); // addq.w #1,2(a6) ; move.w 2(a6),d0 ; lsl.w #7,d0
    c.w(&[0x3ABC, 0x8401, 0x3B40, 2, 0x4440, 0x3ABC, 0x8416, 0x3B40, 2]); // neg.w d0
    c.w(&[0x302E, 2, 0x0240, 0x003F, 0xED48, 0x3A80, 0x7E1F]); // andi.w #$3f,d0 ; lsl.w #6,d0 ; move.w d0,(a5) ; moveq #31,d7
    c.mark("column");
    c.w(&[0xD047, 0x0240, 0x1FFF, 0x3B40, 2]); // add.w d7,d0
    c.repeat(7, "column");
    // An order for the sound, eight times a second.
    c.w(&[0x302E, 2, 0x0240, 7]);
    c.branch(BNE, "quiet");
    c.w(&[0x302E, 2, 0xE648, 0x13C0, 0x0032, 0]); // lsr.w #3,d0 ; move.b d0,$320000
    c.mark("quiet");
    c.w(&[0x3CBC, 1, 0x4CDF, 0x7FFF, 0x4E73]); // move.w #1,(a6) ; movem.l (sp)+,d0-a6 ; rte
    let mut head = Code::new(0);
    head.w(&[0; 0x32]);
    let picture = c.at_mark("picture");
    head.at(picture);
    head.w(&[0; 0x80 - 0x34]);
    head.w(&[0x4E45, 0x4F2D, 0x4745, 0x4F00]);
    head.w(&[0; 0x91 - 0x84]);
    let program: Vec<u16> = head.bytes().into_iter().chain(c.bytes()).collect::<Vec<u8>>().as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect();

    // Tiles without a hole, with one half, with holes everywhere, and empty ones. 64 letters, of which the first is empty.
    // Lines come in pairs, as in no cartridge that is encrypted; a line has four bytes, one for each bit of its dots, and the right half of a tile comes first.
    let sprite = |at: usize| match (at / 128 % 4, at & 3) {
        (0, 0) => 0xFF,
        (0, _) => noise(at & !4),
        (1, 0) if at & 64 == 0 => 0xFF,
        (1, _) if at & 64 == 0 => noise(at & !4),
        (2, _) => noise(at & !4) & noise(at / 8),
        _ => 0,
    };
    let sprites = |chip: usize| (0..0x4_0000).map(|i| sprite(2 * i + chip)).collect::<Vec<u8>>();
    let letters = (0..0x2_0000).map(|i| if (32..64 * 32).contains(&i) { noise(i) & noise(i / 4) } else { 0 }).collect();
    let samples = (0..0x4_0000).map(noise).collect();
    zip(&[("999-p1.p1", chip(&program, 0x8_0000)), ("999-s1.s1", letters), ("999-m1.m1", music()), ("999-v1.v1", samples), ("999-c1.c1", sprites(0)), ("999-c2.c2", sprites(1))])
}

/// The Z80's program for `busy`: every voice of the YM2610 plays, a timer changes what they play, and each order starts a sample.
fn music() -> Vec<u8> {
    // Register and value, of the first half of the chip and of the second one.
    let mut halves = [vec![], vec![]];
    for (half, list) in halves.iter_mut().enumerate() {
        for voice in 1..3u8 {
            for slot in 0..4u8 {
                let at = voice + 4 * slot;
                list.extend([[0x30 + at, 1 + slot], [0x40 + at, if slot == 3 { 8 } else { 32 }], [0x50 + at, 0x1F], [0x60 + at, 8], [0x70 + at, 4], [0x80 + at, 0x26]]);
            }
            list.extend([[0xA4 + voice, 0x22 + voice], [0xA0 + voice, 0x69], [0xB0 + voice, 0x10 | (voice * 2 + half as u8)], [0xB4 + voice, 0xC0]]);
        }
    }
    // The square waves, one with an envelope and one with noise; the long sample, again and again; and timer B.
    halves[0].extend([[0, 0x80], [1, 1], [2, 0x40], [3, 2], [4, 0], [5, 3], [6, 9], [7, 0x18], [8, 12], [9, 16], [10, 9], [11, 0], [12, 8], [13, 14]]);
    halves[0].extend([[0x11, 0xC0], [0x12, 0], [0x13, 0], [0x14, 0xFF], [0x15, 3], [0x19, 0], [0x1A, 0x60], [0x1B, 0x80], [0x10, 0x90]]);
    halves[0].extend([0xF1u8, 0xF2, 0xF5, 0xF6].map(|v| [0x28, v]));
    halves[0].extend([[0x26, 0xE0], [0x27, 0x2A]]);
    // The short ones.
    halves[1].push([1, 0x3F]);
    for voice in 0..6 {
        halves[1].extend([[0x08 + voice, 0xDF], [0x10 + voice, voice * 16], [0x18 + voice, 0], [0x20 + voice, voice * 16 + 15], [0x28 + voice, 0]]);
    }
    let mut code = vec![0; 0x200];
    let mut put = |at: usize, bytes: &[u8]| code[at..at + bytes.len()].copy_from_slice(bytes);
    // di ; im 1 ; ld sp,$ffff ; jp $100
    put(0, &[0xF3, 0xED, 0x56, 0x31, 0xFF, 0xFF, 0xC3, 0x00, 0x01]);
    // The timer: push af ; push hl ; ld a,$27 ; out (4),a ; ld a,$2a ; out (5),a ; ld hl,$f800 ; inc (hl) ; ld a,(hl)
    put(0x38, &[0xF5, 0xE5, 0x3E, 0x27, 0xD3, 0x04, 0x3E, 0x2A, 0xD3, 0x05, 0x21, 0x00, 0xF8, 0x34, 0x7E]);
    // jp $180
    put(0x47, &[0xC3, 0x80, 0x01]);
    // An order: push af ; in a,(0) ; ld ($f801),a ; out ($c),a ; pop af ; retn
    put(0x66, &[0xF5, 0xDB, 0x00, 0x32, 0x01, 0xF8, 0xD3, 0x0C, 0xF1, 0xED, 0x45]);
    // Both lists: ld hl,first ; ld b,n ; loop: ld a,(hl) ; out (4),a ; inc hl ; ld a,(hl) ; out (5),a ; inc hl ; djnz loop
    let (first, second) = (0x200u16, 0x200 + 2 * halves[0].len() as u16);
    for (at, list, n, port) in [(0x100, first, halves[0].len(), 4), (0x110, second, halves[1].len(), 6)] {
        let [low, high] = list.to_le_bytes();
        put(at, &[0x21, low, high, 0x06, n as u8, 0x7E, 0xD3, port, 0x23, 0x7E, 0xD3, port + 1, 0x23, 0x10, 0xF6, 0x00]);
    }
    // xor a ; ld ($f801),a ; out (8),a ; ei
    put(0x120, &[0xAF, 0x32, 0x01, 0xF8, 0xD3, 0x08, 0xFB]);
    // Until there is an order: ld hl,$f900 ; ld b,64 ; loop: ld a,(hl) ; add a,b ; rrca ; xor l ; ld (hl),a ; inc hl ; djnz loop ; ld a,($f801) ; or a ; jr z,$127
    put(0x127, &[0x21, 0x00, 0xF9, 0x06, 0x40, 0x7E, 0x80, 0x0F, 0xAD, 0x77, 0x23, 0x10, 0xF8, 0x3A, 0x01, 0xF8, 0xB7, 0x28, 0xED]);
    // Then its lower bits are the short ones that begin: ld b,a ; xor a ; ld ($f801),a ; out (6),a ; ld a,b ; and $3f ; out (7),a ; jr $127
    put(0x13A, &[0x47, 0xAF, 0x32, 0x01, 0xF8, 0xD3, 0x06, 0x78, 0xE6, 0x3F, 0xD3, 0x07, 0x18, 0xDF]);
    // The timer goes on, a little vibrato: ld l,a ; ld a,$a1 ; out (4),a ; ld a,l ; and $1f ; add a,$60 ; out (5),a
    put(0x180, &[0x6F, 0x3E, 0xA1, 0xD3, 0x04, 0x7D, 0xE6, 0x1F, 0xC6, 0x60, 0xD3, 0x05]);
    // xor a ; out (4),a ; ld a,l ; rlca ; out (5),a ; now and then a key anew: ld a,l ; and $1f ; jr nz,$1a5
    put(0x18C, &[0xAF, 0xD3, 0x04, 0x7D, 0x07, 0xD3, 0x05, 0x7D, 0xE6, 0x1F, 0x20, 0x0D]);
    // ld a,$28 ; out (4),a ; ld a,1 ; out (5),a ; nop ; ld a,$f1 ; out (5),a
    put(0x198, &[0x3E, 0x28, 0xD3, 0x04, 0x3E, 0x01, 0xD3, 0x05, 0x00, 0x3E, 0xF1, 0xD3, 0x05]);
    // pop hl ; pop af ; ei ; ret
    put(0x1A5, &[0xE1, 0xF1, 0xFB, 0xC9]);
    halves.iter().flatten().for_each(|two| code.extend(two));
    code.resize(0x1_0000, 0);
    code
}
