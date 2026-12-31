//! A boot ROM and three disks of our own, since Commodore's Kickstart isn't free. The ROM reads the first track of the disk as a
//! Kickstart does, starts what is on it, and can do nothing else. The program shows whatever the ports and the keyboard say.
//!
//! There is no assembler for the 68000 where this is built, so the instructions are written as their words, with their names beside.

use alloc::{vec, vec::Vec};

use luneo_beam_a500::{DISK_SIZE, floppy::{TRACK, encode}, medium::TRACK_DATA};

const ROM_SIZE: usize = 0x4_0000;
const ROM: u32 = 0xFC_0000;
/// Where the raw track goes, the sectors, and the picture.
const RAW: u32 = 0x1_0000;
const SECTORS: u32 = 0x2_0000;
const PLANES: u32 = 0x3_0000;
/// Bytes of a plane.
const PLANE: u32 = 40 * 256;
/// The code begins behind the head of the first block.
const HEAD: usize = 12;

const PORT_A: u32 = 0xBF_E001;
const DRIVE: u32 = 0xBF_D100;
const KEY: u32 = 0xBF_EC01;
const KEY_CONTROL: u32 = 0xBF_EE01;
const KEY_FLAGS: u32 = 0xBF_ED01;

pub(crate) const BRA: u16 = 0x6000;
pub(crate) const BNE: u16 = 0x6600;
pub(crate) const BEQ: u16 = 0x6700;

pub(crate) enum Part {
    Relative,
    Long,
    High,
    Low,
}

/// Words, and places in them that have names.
pub(crate) struct Code {
    base: u32,
    words: Vec<u16>,
    marks: Vec<(&'static str, u32)>,
    open: Vec<(usize, &'static str, Part)>,
}

impl Code {
    pub(crate) fn new(base: u32) -> Self {
        Self { base, words: Vec::new(), marks: Vec::new(), open: Vec::new() }
    }

    pub(crate) fn here(&self) -> u32 {
        self.base + 2 * self.words.len() as u32
    }

    pub(crate) fn mark(&mut self, name: &'static str) {
        self.marks.push((name, self.here()));
    }

    pub(crate) fn w(&mut self, words: &[u16]) {
        self.words.extend(words);
    }

    pub(crate) fn at(&mut self, address: u32) {
        self.w(&[(address >> 16) as u16, address as u16]);
    }

    pub(crate) fn at_mark(&self, name: &str) -> u32 {
        self.marks.iter().find(|m| m.0 == name).unwrap_or_else(|| panic!("no mark {name}")).1
    }

    /// The address of a mark, or a half of it.
    pub(crate) fn of(&mut self, name: &'static str, part: Part) {
        self.open.push((self.words.len(), name, part));
        self.w(&[0, 0][..if matches!(self.open.last(), Some((.., Part::Long))) { 2 } else { 1 }]);
    }

    pub(crate) fn branch(&mut self, op: u16, to: &'static str) {
        self.w(&[op]);
        self.of(to, Part::Relative);
    }

    /// dbra dn,to
    pub(crate) fn repeat(&mut self, n: u16, to: &'static str) {
        self.branch(0x51C8 | n, to);
    }

    /// move.w #value,register(a5)
    pub(crate) fn set(&mut self, register: u16, value: u16) {
        self.w(&[0x3B7C, value, register]);
    }

    /// move.b #value,address
    pub(crate) fn byte(&mut self, address: u32, value: u8) {
        self.w(&[0x13FC, value.into()]);
        self.at(address);
    }

    /// btst #bit,address: BNE goes if it is set.
    pub(crate) fn test(&mut self, address: u32, bit: u16) {
        self.w(&[0x0839, bit]);
        self.at(address);
    }

    /// lea address,an
    pub(crate) fn lea(&mut self, n: u16, address: u32) {
        self.w(&[0x41F9 | n << 9]);
        self.at(address);
    }

    pub(crate) fn bytes(mut self) -> Vec<u8> {
        for (i, name, part) in core::mem::take(&mut self.open) {
            let to = self.at_mark(name);
            match part {
                Part::Relative => self.words[i] = (to.wrapping_sub(self.base + 2 * i as u32)) as u16,
                Part::Long => (self.words[i], self.words[i + 1]) = ((to >> 16) as u16, to as u16),
                Part::High => self.words[i] = (to >> 16) as u16,
                Part::Low => self.words[i] = to as u16,
            }
        }
        self.words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }
}

/// Two long words of MFM at (a0) and in d1's place become one in d0: `second` is the instruction that reads d1.
fn decode(c: &mut Code, second: u16) {
    c.w(&[0x2018, second]); // move.l (a0)+,d0 ; move.l (an)+,d1
    c.w(&[0x0280, 0x5555, 0x5555, 0x0281, 0x5555, 0x5555]); // andi.l #$55555555,d0 and d1
    c.w(&[0xD080, 0x8081]); // add.l d0,d0 ; or.l d1,d0
}

pub fn rom() -> Vec<u8> {
    let mut c = Code::new(ROM);
    c.at(0x4_0000); // stack
    c.at(ROM + 8);
    c.lea(5, 0xDF_F000);
    // No interrupts, no DMA, and the memory in the place of the ROM.
    [0x09A, 0x09C, 0x096].into_iter().for_each(|r| c.set(r, 0x7FFF));
    c.byte(0xBF_E201, 3);
    c.byte(PORT_A, 2);
    c.set(0x180, 0x888);
    // The motor follows when the drive is selected.
    [(0xBF_D300, 0xFF), (DRIVE, 0x7F), (DRIVE, 0x77)].into_iter().for_each(|(at, value)| c.byte(at, value));
    c.mark("ready");
    c.test(PORT_A, 5);
    c.branch(BNE, "ready");
    c.mark("home");
    c.test(PORT_A, 4);
    c.branch(BEQ, "track");
    c.byte(DRIVE, 0x76);
    c.byte(DRIVE, 0x77);
    c.w(&[0x3E3C, 3000]); // move.w #3000,d7
    c.mark("slowly");
    c.repeat(7, "slowly");
    c.branch(BRA, "home");

    c.mark("track");
    c.set(0x07E, 0x4489);
    c.set(0x09E, 0x7FFF);
    c.set(0x09E, 0x8500);
    c.w(&[0x2B7C]); // move.l #RAW,DSKPT(a5)
    c.at(RAW);
    c.w(&[0x020]);
    c.set(0x096, 0x8210);
    c.set(0x09C, 0x0002);
    [0x4000, 0x9900, 0x9900].into_iter().for_each(|v| c.set(0x024, v));
    c.mark("reads");
    c.w(&[0x082D, 1, 0x01F]); // btst #1,INTREQR+1(a5)
    c.branch(BEQ, "reads");
    c.set(0x024, 0x4000);
    c.lea(0, RAW);
    c.w(&[0x7E0A]); // moveq #10,d7
    c.mark("sector");
    c.w(&[0x0C58, 0x4489]); // cmpi.w #$4489,(a0)+
    c.branch(BNE, "sector");
    c.w(&[0x0C50, 0x4489]); // cmpi.w #$4489,(a0)
    c.branch(BEQ, "sector");
    decode(&mut c, 0x2218); // d0: $FF, track, sector, how many until the gap
    c.w(&[0x0240, 0xFF00, 0xD040]); // andi.w #$FF00,d0 ; add.w d0,d0
    c.lea(1, SECTORS);
    c.w(&[0xD2C0]); // adda.w d0,a1
    c.w(&[0x41E8, 48, 0x45E8, 512]); // lea 48(a0),a0 ; lea 512(a0),a2
    c.w(&[0x7C7F]); // moveq #127,d6
    c.mark("long");
    decode(&mut c, 0x221A);
    c.w(&[0x22C0]); // move.l d0,(a1)+
    c.repeat(6, "long");
    c.w(&[0x204A]); // movea.l a2,a0
    c.repeat(7, "sector");
    // Motor off.
    [0xFF, 0xF7, 0xFF].into_iter().for_each(|v| c.byte(DRIVE, v));
    c.w(&[0x0CB9, 0x444F, 0x5300]); // cmpi.l #"DOS",SECTORS
    c.at(SECTORS);
    c.branch(BNE, "bad");
    c.w(&[0x4EF9]); // jmp
    c.at(SECTORS + HEAD as u32);
    c.mark("bad");
    c.set(0x180, 0xF00);
    c.mark("end");
    c.branch(BRA, "end");
    let mut rom = c.bytes();
    rom.resize(ROM_SIZE, 0xFF);
    rom
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// All chips have as much to do as there is time for.
    Heavy,
    /// Writes the first track, which the ROM has read, to the other side of the disk.
    Writes,
}

/// Rounds of [`hard_disk_user`], and the sectors that each writes and reads.
pub const ROUNDS: u32 = 120;
pub const WRITES: u32 = 8;
pub const READS: u32 = 32;
/// Its places on the hard disk are below this.
pub const SECTORS_USED: u32 = 0x2000;

/// A hard disk for it: numbers that say where they are, and nothing that looks like a file system.
pub fn hard_disk() -> Vec<u8> {
    let sectors = SECTORS_USED + READS + 100;
    (0..sectors * 128).flat_map(|i| (i ^ 0x5A5A_0000).to_be_bytes()).collect()
}

/// Does the same without an Amiga: the sum at the end.
pub fn after_hard_disk_user(image: &mut [u8]) -> u32 {
    after_rounds(image, ROUNDS)
}

/// The first of its rounds.
pub fn after_rounds(image: &mut [u8], rounds: u32) -> u32 {
    let mut sum = 0u32;
    for round in 0..rounds {
        let place = |factor: u32| (round * factor % SECTORS_USED) as usize * 512;
        for long in image[place(1237)..][..WRITES as usize * 512].as_chunks_mut::<4>().0 {
            sum += 1;
            *long = sum.to_be_bytes();
        }
        sum = image[place(3571)..][..READS as usize * 512].as_chunks::<4>().0.iter().fold(sum, |s, l| s.wrapping_add(u32::from_be_bytes(*l)));
    }
    sum
}

/// A disk whose program finds our hard disk controller, and then does in each round: 8 sectors full of numbers written, 32 others read and added
/// up. The sum is in d4, the round in d5, and at the end d5 is [`ROUNDS`]. What went wrong is in d3.
pub fn hard_disk_user() -> Vec<u8> {
    const CARD: u32 = 0xE9_0000;
    const REQUEST: u32 = 0x5_0000;
    const DATA: u32 = 0x6_0000;
    let mut c = Code::new(SECTORS + HEAD as u32);
    c.w(&[0x7600, 0x7800, 0x7A00]); // moveq #0,d3 ; moveq #0,d4 ; moveq #0,d5
    // Zorro II, a ROM, 64 KB; then it gets its address, the lower half first.
    c.w(&[0x3039]); // move.w $E80000,d0
    c.at(0xE8_0000);
    c.w(&[0x0240, 0xF000, 0x0C40, 0xD000]); // andi.w #$F000,d0 ; cmpi.w #$D000,d0
    c.branch(BNE, "bad");
    c.byte(0xE8_004A, 0x90);
    c.byte(0xE8_0048, 0xE0);
    c.w(&[0x0C79, 0x9000]); // cmpi.w #$9000,ROM
    c.at(CARD + 0x1000);
    c.branch(BNE, "bad");

    c.mark("round");
    c.lea(0, DATA);
    c.w(&[0x3E3C, (WRITES * 128 - 1) as u16]); // move.w #longs,d7
    c.mark("fill");
    c.w(&[0x5284, 0x20C4]); // addq.l #1,d4 ; move.l d4,(a0)+
    c.repeat(7, "fill");
    for (command, factor, sectors) in [(3u16, 1237u16, WRITES), (2, 3571, READS)] {
        c.w(&[0x2005, 0xC0FC, factor]); // move.l d5,d0 ; mulu #factor,d0
        c.w(&[0x0280, 0, (SECTORS_USED - 1) as u16, 0x7209, 0xE3A8]); // andi.l #sectors-1,d0 ; moveq #9,d1 ; lsl.l d1,d0
        c.lea(0, REQUEST);
        c.w(&[0x2140, 44]); // move.l d0,44(a0)
        c.w(&[0x317C, command, 28]); // move.w #command,28(a0)
        c.w(&[0x217C]); // move.l #length,36(a0)
        c.at(sectors * 512);
        c.w(&[36, 0x217C]); // move.l #DATA,40(a0)
        c.at(DATA);
        c.w(&[40, 0x23C8]); // move.l a0,CARD+$4000
        c.at(CARD + 0x4000);
        c.mark(["waits", "waits too"][(command == 2) as usize]);
        c.w(&[0x4A79]); // tst.w CARD+$4004
        c.at(CARD + 0x4004);
        c.branch(0x6B00, ["waits", "waits too"][(command == 2) as usize]); // bmi
        c.w(&[0x8628, 31]); // or.b 31(a0),d3
    }
    c.lea(0, DATA);
    c.w(&[0x3E3C, (READS * 128 - 1) as u16]);
    c.mark("sum");
    c.w(&[0xD898]); // add.l (a0)+,d4
    c.repeat(7, "sum");
    c.w(&[0x3B44, 0x180, 0x5285, 0x0C85, 0, ROUNDS as u16]); // move.w d4,COLOR00(a5) ; addq.l #1,d5 ; cmpi.l #ROUNDS,d5
    c.branch(BNE, "round");
    c.mark("end");
    c.branch(BRA, "end");
    c.mark("bad");
    c.w(&[0x7663]); // moveq #99,d3
    c.branch(BRA, "end");
    bootable(&c.bytes())
}

/// A disk with what ../c64/lag.asm does: the border is red as long as fire is down, two pictures later. So it is in games that show one picture while they
/// draw the next one. It starts with a real Kickstart, too.
pub fn lag() -> Vec<u8> {
    let mut c = Code::new(SECTORS + HEAD as u32);
    c.w(&[0x4BF9]); // lea $DFF000,a5
    c.at(0xDF_F000);
    [(0x09A, 0x7FFF), (0x096, 0x7FFF)].into_iter().for_each(|(r, v)| c.set(r, v));
    c.w(&[0x7800, 0x7A00]); // moveq #0,d4 ; moveq #0,d5
    c.mark("picture");
    c.w(&[0x082D, 5, 0x01F]); // btst #5,INTREQR+1(a5)
    c.branch(BEQ, "picture");
    c.set(0x09C, 0x0020);
    c.w(&[0x3B44, 0x180, 0x3805, 0x7A00]); // move.w d4,COLOR00(a5) ; move.w d5,d4 ; moveq #0,d5
    c.test(PORT_A, 7);
    c.branch(BNE, "picture");
    c.w(&[0x3A3C, 0xF00]); // move.w #$F00,d5
    c.branch(BRA, "picture");
    let mut disk = bootable(&c.bytes());
    // All longs of the first two sectors together, with every carry, are $FFFFFFFF.
    let sum = disk[..1024].as_chunks::<4>().0.iter().fold(0u32, |sum, long| {
        let (sum, carry) = sum.overflowing_add(u32::from_be_bytes(*long));
        sum + carry as u32
    });
    disk[4..8].copy_from_slice(&(!sum).to_be_bytes());
    disk
}

fn bootable(code: &[u8]) -> Vec<u8> {
    let mut disk = vec![0; DISK_SIZE];
    disk[..4].copy_from_slice(b"DOS\0");
    disk[HEAD..][..code.len()].copy_from_slice(code);
    disk
}

/// Where [`caller`] puts what it hears, and before that how the lines of the modem are.
pub const HEARD: u32 = 0x5_0000;

/// A disk whose program dials with a modem at the serial port, 9600 bits, and writes down what comes. What the other side says it says back.
pub fn caller() -> Vec<u8> {
    const LINES: u32 = 0xBF_D000;
    let mut c = Code::new(SECTORS + HEAD as u32);
    // DTR and RTS are outputs, and on.
    c.byte(LINES, 0x3F);
    c.byte(0xBF_D200, 0xC0);
    c.set(0x032, 368);
    c.w(&[0x41F9]); // lea text,a0
    c.of("text", Part::Long);
    c.lea(1, HEARD);
    c.mark("send");
    c.w(&[0x1018]); // move.b (a0)+,d0
    c.branch(BEQ, "hear");
    c.mark("busy");
    c.w(&[0x082D, 5, 0x018]); // btst #5,SERDATR(a5)
    c.branch(BEQ, "busy");
    c.w(&[0x0240, 0x00FF, 0x0040, 0x0100, 0x3B40, 0x030]); // andi.w #$FF,d0 ; ori.w #$100,d0 ; move.w d0,SERDAT(a5)
    c.branch(BRA, "send");
    c.mark("hear");
    c.w(&[0x1239]); // move.b LINES,d1
    c.at(LINES);
    c.w(&[0x13C1]); // move.b d1,address
    c.at(HEARD - 1);
    c.w(&[0x082D, 6, 0x018]); // btst #6,SERDATR(a5)
    c.branch(BEQ, "hear");
    c.w(&[0x302D, 0x018]); // move.w SERDATR(a5),d0
    c.set(0x09C, 0x0800);
    c.w(&[0x12C0]); // move.b d0,(a1)+
    // Without a carrier it would end the call.
    c.test(LINES, 5);
    c.branch(BNE, "hear");
    c.mark("busy too");
    c.w(&[0x082D, 5, 0x018]); // btst #5,SERDATR(a5)
    c.branch(BEQ, "busy too");
    c.w(&[0x0240, 0x00FF, 0x0040, 0x0100, 0x3B40, 0x030]); // as above
    c.branch(BRA, "hear");
    c.mark("text");
    let text = b"ATE0DTbbs.example\r\0";
    c.w(&text.chunks(2).map(|t| u16::from_be_bytes([t[0], t.get(1).copied().unwrap_or(0)])).collect::<Vec<_>>());
    bootable(&c.bytes())
}

/// A disk that starts by itself.
pub fn disk(kind: Kind) -> Vec<u8> {
    let heavy = kind == Kind::Heavy;
    let mut c = Code::new(SECTORS + HEAD as u32);
    let planes = if heavy { 6 } else { 5 };
    c.lea(0, PLANES);
    c.w(&[0x3E3C, (planes * PLANE / 2 - 1) as u16]); // move.w #words,d7
    c.mark("fill");
    c.w(&[0x3007, 0xC0C7, 0x30C0]); // move.w d7,d0 ; mulu d7,d0 ; move.w d0,(a0)+
    c.repeat(7, "fill");
    c.w(&[0x2B7C]); // move.l #copper,COP1LC(a5)
    c.of("copper", Part::Long);
    c.w(&[0x080]);
    c.set(0x088, 0);
    let voices = if heavy { 4 } else { 2 };
    for voice in (0..voices).map(|v| 0x0A0 + 0x10 * v) {
        c.w(&[0x2B7C]); // move.l #sample,AUDxLC(a5)
        c.of("sample", Part::Long);
        c.w(&[voice]);
        c.set(voice + 4, 8);
        c.set(voice + 6, 300);
        c.set(voice + 8, 40);
    }
    c.set(0x096, if heavy { 0x83EF } else { 0x83A3 });
    if kind == Kind::Writes {
        // Motor on, the other side.
        [0x7B, 0x73].into_iter().for_each(|v| c.byte(DRIVE, v));
        c.mark("ready");
        c.test(PORT_A, 5);
        c.branch(BNE, "ready");
        c.w(&[0x2B7C]); // move.l #RAW,DSKPT(a5)
        c.at(RAW);
        c.w(&[0x020]);
        c.set(0x09E, 0x0400);
        c.set(0x096, 0x8010);
        c.set(0x09C, 0x0002);
        // Once around.
        [0x4000, 0xC000 | (TRACK / 2) as u16, 0xC000 | (TRACK / 2) as u16].into_iter().for_each(|v| c.set(0x024, v));
        c.mark("writes");
        c.w(&[0x082D, 1, 0x01F]); // btst #1,INTREQR+1(a5)
        c.branch(BEQ, "writes");
        // The last words are still on their way.
        c.w(&[0x3E3C, 3000]); // move.w #3000,d7
        c.mark("slowly");
        c.repeat(7, "slowly");
        c.set(0x024, 0x4000);
        [0xFF, 0xF7, 0xFF].into_iter().for_each(|v| c.byte(DRIVE, v));
    }
    c.w(&[0x7800, 0x7A00]); // moveq #0,d4 ; moveq #0,d5

    c.mark("picture");
    if heavy {
        // Something for the processor, until the picture is over.
        c.w(&[0xCEC5, 0xDE45, 0x33C7]); // mulu d5,d7 ; add.w d5,d7 ; move.w d7,address
        c.at(SECTORS - 2);
    }
    c.w(&[0x082D, 5, 0x01F]); // btst #5,INTREQR+1(a5)
    c.branch(BEQ, "picture");
    c.set(0x09C, 0x0020);
    c.test(KEY_FLAGS, 3);
    c.branch(BEQ, "no key");
    c.w(&[0x1839]); // move.b KEY,d4
    c.at(KEY);
    c.w(&[0x08F9, 6]); // bset #6,KEY_CONTROL
    c.at(KEY_CONTROL);
    c.w(&[0x7C64]); // moveq #100,d6
    c.mark("heard");
    c.repeat(6, "heard");
    c.w(&[0x08B9, 6]); // bclr #6,KEY_CONTROL
    c.at(KEY_CONTROL);
    c.mark("no key");
    // d0 mouse, d1 joystick, d2 and d3 buttons, d4 the last key, d5 pictures: all of them as dots.
    c.w(&[0x302D, 0x00A, 0x322D, 0x00C, 0x1439]); // move.w JOY0DAT(a5),d0 ; move.w JOY1DAT(a5),d1 ; move.b PORT_A,d2
    c.at(PORT_A);
    c.w(&[0x362D, 0x016, 0x5245]); // move.w POTGOR(a5),d3 ; addq.w #1,d5
    c.lea(0, PLANES + 40 * 100);
    c.w(&[0x30C0, 0x30C1, 0x30C2, 0x30C3, 0x30C4, 0x30C5]); // move.w d0,(a0)+ ... d5
    c.w(&[0x3C04, 0xB146, 0xB346, 0x3B46, 0x182]); // move.w d4,d6 ; eor.w d0,d6 ; eor.w d1,d6 ; move.w d6,COLOR01(a5)
    c.w(&[0x13C0]); // move.b d0,sprite+1
    c.of("place", Part::Long);
    c.w(&[0x3C01, 0x0246, 0x1FF, 0x0646, 0x100, 0x3B46, 0x0A6]); // move.w d1,d6 ; andi.w #$1FF,d6 ; addi.w #$100,d6 ; move.w d6,AUD0PER(a5)
    c.w(&[0x3C04, 0x0246, 0x0FF, 0x0646, 0x100, 0x3B46, 0x0B6]); // the same of d4 for AUD1PER
    if heavy {
        for i in 0..3 {
            c.mark(["blit0", "blit1", "blit2"][i]);
            c.w(&[0x082D, 6, 0x002]); // btst #6,DMACONR(a5)
            c.branch(BNE, ["blit0", "blit1", "blit2"][i]);
            c.set(0x040, 0x3FCA);
            c.set(0x042, 0x3000);
            [(0x044, 0xFFFF), (0x046, 0xFFFF), (0x060, 0), (0x062, 0), (0x064, 0), (0x066, 0)].into_iter().for_each(|(r, v)| c.set(r, v));
            for (register, plane) in [(0x050, 0), (0x04C, 1), (0x048, 2 + i as u32), (0x054, 2 + i as u32)] {
                c.w(&[0x2B7C]); // move.l #plane,BLTxPT(a5)
                c.at(PLANES + plane * PLANE + 40 * 110);
                c.w(&[register]);
            }
            c.set(0x058, 140 << 6 | 20);
        }
    }
    c.branch(BRA, "picture");

    c.mark("sample");
    c.w(&[0x0030, 0x5A6F, 0x7F6F, 0x5A30, 0x00D0, 0xA691, 0x8191, 0xA6D0]);
    c.mark("sprite");
    c.w(&[0x60]);
    // Its horizontal place is the lower byte.
    c.marks.push(("place", c.here() - 1));
    c.w(&[0x7000]);
    (0..16u16).for_each(|i| c.w(&[0xFFFF >> i, 0x8001 | 0x0180 << (i / 4)]));
    c.mark("none");
    c.w(&[0, 0]);
    c.mark("copper");
    for (register, value) in [(0x08E, 0x2C81), (0x090, 0x2CC1), (0x092, 0x38), (0x094, 0xD0), (0x102, 0), (0x104, 0x24), (0x108, 0), (0x10A, 0)] {
        c.w(&[register, value]);
    }
    c.w(&[0x100, if heavy { 0x6A00 } else { 0x5200 }]);
    for i in 0..planes {
        let (register, at) = (0x0E0 + 4 * i as u16, PLANES + i * PLANE);
        c.w(&[register, (at >> 16) as u16, register + 2, at as u16]);
    }
    for i in 0..8 {
        let name = if i == 0 || heavy { "sprite" } else { "none" };
        c.w(&[0x120 + 4 * i]);
        c.of(name, Part::High);
        c.w(&[0x122 + 4 * i]);
        c.of(name, Part::Low);
    }
    // Colour 1 is the program's.
    (0..32).filter(|i| *i != 1).for_each(|i| c.w(&[0x180 + 2 * i, (i * 0x123) & 0xFFF]));
    for line in 0..if heavy { 100 } else { 20 } {
        c.w(&[(0x30 + 2 * line) << 8 | 1, 0xFFFE, 0x180, (line * 0x31) & 0xFFF, 0x1A2, (line * 0x17) & 0xFFF]);
    }
    c.w(&[0xFFFF, 0xFFFE]);
    let code = c.bytes();
    assert!(HEAD + code.len() <= 11 * 512, "more than a track: {}", code.len());
    let mut disk = vec![0; DISK_SIZE];
    disk[..4].copy_from_slice(b"DOS\0");
    disk[HEAD..][..code.len()].copy_from_slice(&code);
    disk
}

/// Where a line of [`laced`] says of which field it is, in the machine's pixels, and in how many lines from its first one.
pub const LACED_MARK: (usize, core::ops::Range<usize>) = (72, 36..60);

/// A disk with a picture of 512 lines out of two fields, for looking at and for tests. On the left lines of single fields, light and dark, on the
/// right flat slopes, which only have small steps if both fields are in their places. A bar goes to the right, a step with each field. On the left
/// edge is a mark: red and the number of the picture in the upper lines, green and the number in the lower ones.
///
/// Fire: whole pictures as long as it is held. To the right: the same for four pictures and not for the next four, again and again.
///
/// It starts from a real Kickstart, too, as all of it is in the first two sectors.
pub fn laced() -> Vec<u8> {
    const LINES: u16 = 512;
    const LACE: u16 = 0x9204;
    const WHOLE: u16 = 0x9200;
    /// The bar and the mark: words for the sprites, made by the program.
    const SPRITES: u32 = PLANES + 80 * LINES as u32;
    const START: u32 = SECTORS + HEAD as u32;
    let mut c = Code::new(START);
    // Wherever it was loaded: everything off, and then to its place.
    c.lea(5, 0xDF_F000);
    [0x09A, 0x09C, 0x096].into_iter().for_each(|r| c.set(r, 0x7FFF));
    let here = c.here() - START;
    c.w(&[0x41FA, (here as u16 + 2).wrapping_neg()]); // lea START(pc),a0
    c.lea(1, START);
    c.w(&[0x303C, (1024 - HEAD as u16) / 2 - 1]); // move.w #words,d0
    c.mark("copy");
    c.w(&[0x32D8]); // move.w (a0)+,(a1)+
    c.repeat(0, "copy");
    c.w(&[0x4EF9]); // jmp
    c.of("begin", Part::Long);
    c.mark("begin");

    c.lea(0, PLANES);
    c.w(&[0x7E00]); // moveq #0,d7
    c.mark("line");
    c.w(&[0x2248, 0x7000, 0x0807, 0]); // movea.l a0,a1 ; moveq #0,d0 ; btst #0,d7
    c.branch(BNE, "dark");
    c.w(&[0x70FF]); // moveq #-1,d0
    c.mark("dark");
    c.w(&[0x7C13]); // moveq #19,d6
    c.mark("stripe");
    c.w(&[0x32C0]); // move.w d0,(a1)+
    c.repeat(6, "stripe");
    c.w(&[0x7C13]);
    c.mark("empty");
    c.w(&[0x4259]); // clr.w (a1)+
    c.repeat(6, "empty");
    c.w(&[0x3007, 0x0240, 63, 0x0C40, 38]); // move.w d7,d0 ; andi.w #63,d0 ; cmpi.w #38,d0
    c.branch(0x6400, "flat"); // bcc
    c.w(&[0x50F0, 41, 0x50F0, 42]); // st 41(a0,d0.w) ; st 42(a0,d0.w)
    c.mark("flat");
    c.w(&[0x41E8, 80, 0x5247, 0x0C47, LINES]); // lea 80(a0),a0 ; addq.w #1,d7 ; cmpi.w #LINES,d7
    c.branch(BNE, "line");
    // The bar, 64 lines of the first colour, and the mark, all of its lines in the second one.
    c.lea(0, SPRITES);
    c.w(&[0x20FC, 0x7000, 0xB000, 0x7E3F]); // move.l #place,(a0)+ ; moveq #63,d7
    c.mark("bar");
    c.w(&[0x20FC, 0xFFFF, 0]); // move.l #$FFFF0000,(a0)+
    c.repeat(7, "bar");
    c.w(&[0x4298]); // clr.l (a0)+
    c.w(&[0x20FC, 0x3C40, 0x5C00, 0x7E1F]);
    c.mark("mark");
    c.w(&[0x20FC, 0, 0xFFFF]);
    c.repeat(7, "mark");
    c.w(&[0x4298, 0x4298]); // the end of it, which is all of the other sprites
    c.w(&[0x2B7C]); // move.l #copper,COP1LC(a5)
    c.of("copper", Part::Long);
    c.w(&[0x080]);
    c.set(0x088, 0);
    c.set(0x096, 0x83A0);
    c.w(&[0x7A00]); // moveq #0,d5

    c.mark("picture");
    c.w(&[0x082D, 5, 0x01F]); // btst #5,INTREQR+1(a5)
    c.branch(BEQ, "picture");
    c.set(0x09C, 0x0020);
    c.w(&[0x5245, 0x3005, 0x0240, 15]); // addq.w #1,d5 ; move.w d5,d0 ; andi.w #15,d0
    // Which field it is says the machine: the long one has the upper lines.
    c.w(&[0x323C, 0, 0x4A6D, 0x004]); // move.w #PLANES,d1 ; tst.w VPOSR(a5)
    c.branch(0x6B00, "upper"); // bmi
    c.w(&[0x0640, 0x0F0u16.wrapping_sub(0xF00), 0x323C, 80]); // addi.w #green - red,d0 ; move.w #PLANES + 80,d1
    c.mark("upper");
    c.w(&[0x0640, 0xF00, 0x33C1]); // addi.w #red,d0 ; move.w d1,plane
    c.of("plane", Part::Long);
    c.w(&[0x3B40, 0x1A4, 0x3B40, 0x088]); // move.w d0,COLOR18(a5) ; move.w d0,COPJMP1(a5)
    c.w(&[0x323C, LACE, 0x342D, 0x00C, 0x0802, 1]); // move.w #LACE,d1 ; move.w JOY1DAT(a5),d2 ; btst #1,d2
    c.branch(BEQ, "steady");
    c.w(&[0x0805, 2]); // btst #2,d5
    c.branch(BEQ, "steady");
    c.w(&[0x323C, WHOLE]);
    c.mark("steady");
    c.test(PORT_A, 7);
    c.branch(BNE, "laced");
    c.w(&[0x323C, WHOLE]);
    c.mark("laced");
    c.w(&[0x3B41, 0x100]); // move.w d1,BPLCON0(a5)
    c.w(&[0x3405, 0x0242, 0x7F, 0x0642, 0x50, 0x13C2]); // move.w d5,d2 ; andi.w #$7F,d2 ; addi.w #$50,d2 ; move.b d2,bar
    c.at(SPRITES + 1);
    c.branch(BRA, "picture");

    c.mark("copper");
    for (register, value) in [(0x08E, 0x2C81), (0x090, 0x2CC1), (0x092, 0x3C), (0x094, 0xD4), (0x102, 0), (0x104, 0x24), (0x108, 80), (0x10A, 80), (0x0E0, (PLANES >> 16) as u16), (0x0E2, 0)] {
        c.w(&[register, value]);
    }
    c.marks.push(("plane", c.here() - 2));
    let (mark, none) = (SPRITES + 4 + 64 * 4 + 4, SPRITES + 4 + 64 * 4 + 4 + 4 + 32 * 4);
    for i in 0..8u16 {
        let at = [SPRITES, mark].get(i as usize).copied().unwrap_or(none);
        c.w(&[0x120 + 4 * i, (at >> 16) as u16, 0x122 + 4 * i, at as u16]);
    }
    [(0x180, 0x003), (0x182, 0xEEE), (0x1A2, 0xFD0)].into_iter().for_each(|(register, value)| c.w(&[register, value]));
    c.w(&[0xFFFF, 0xFFFE]);
    let code = c.bytes();
    assert!(HEAD + code.len() <= 1024, "more than what a Kickstart reads: {}", code.len());
    let mut disk = vec![0; DISK_SIZE];
    disk[..4].copy_from_slice(b"DOS\0");
    disk[HEAD..][..code.len()].copy_from_slice(&code);
    // The sum of all long words, with what is carried over, has all bits then.
    let sum = disk[..1024].as_chunks::<4>().0.iter().fold(0u32, |sum, long| {
        let (sum, over) = sum.overflowing_add(u32::from_be_bytes(*long));
        sum + over as u32
    });
    disk[4..8].copy_from_slice(&(!sum).to_be_bytes());
    disk
}

/// The tracks with something on them as strings of bits, one each: longer than usual, each of another length, and they begin anywhere.
fn tracks(disk: &[u8]) -> Vec<Vec<u8>> {
    let used = disk.iter().rposition(|b| *b != 0).map_or(0, |last| last / TRACK_DATA + 1);
    let mut coded = Vec::new();
    (0..used).map(|track| {
        encode(&disk[track * TRACK_DATA..][..TRACK_DATA], track, &mut coded);
        let mut bits: Vec<u8> = coded.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect();
        // More of the gap, whose end isn't quite right.
        bits.extend((0..700 + 13 * track).map(|i| (i % 2) as u8 ^ 1));
        bits.rotate_left(4001 + 777 * track);
        bits
    }).collect()
}

fn bytes(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |b, (i, bit)| b | bit << (7 - i))).collect()
}

/// An extended ADF. The first tracks are strings of bits, the rest is empty or as usual, in turn.
pub fn extended(disk: &[u8]) -> Vec<u8> {
    let raw = tracks(disk);
    let mut out = b"UAE-1ADF\0\0\0\xA6".to_vec();
    for i in 0..166 {
        let head = raw.get(i).map_or(if i % 2 == 0 { [1, 0, 0] } else { [0, TRACK_DATA, 8 * TRACK_DATA] }, |bits| [1, bits.len().div_ceil(16) * 2, bits.len()]);
        head.iter().for_each(|n| out.extend((*n as u32).to_be_bytes()));
    }
    for i in 0..166 {
        match raw.get(i) {
            Some(bits) => {
                out.extend(bytes(bits));
                out.resize(out.len().next_multiple_of(2), 0);
            }
            None if i % 2 == 0 => {}
            None => out.resize(out.len() + TRACK_DATA, 0),
        }
    }
    out
}

/// The older kind: a track begins behind a sync word and has whole bytes.
pub fn first_extended(disk: &[u8]) -> Vec<u8> {
    let raw: Vec<Vec<u8>> = tracks(disk).iter().map(|bits| {
        let at = bits.windows(16).position(|w| bytes(w) == [0x44, 0x89]).unwrap_or(0);
        let mut turned = bits.clone();
        turned.rotate_left(at + 16);
        turned.truncate((bits.len() - 16) / 8 * 8);
        bytes(&turned)
    }).collect();
    let mut out = b"UAE--ADF".to_vec();
    for i in 0..160 {
        let (sync, size) = raw.get(i).map_or((0, TRACK_DATA), |r| (0x4489, r.len()));
        [sync, size].iter().for_each(|n: &usize| out.extend((*n as u16).to_be_bytes()));
    }
    (0..160).for_each(|i| match raw.get(i) {
        Some(raw) => out.extend(raw),
        None => out.resize(out.len() + TRACK_DATA, 0),
    });
    out
}

/// What a drive that is a little too fast would have heard, twice around: SCP. Every change is a bit off its place.
pub fn scp(disk: &[u8]) -> Vec<u8> {
    const TURNS: usize = 2;
    let raw = tracks(disk);
    let mut out = [b"SCP\x19\x04", &[TURNS as u8, 0, 165, 1, 0, 0, 0, 0, 0, 0, 0][..]].concat();
    out.resize(16 + 168 * 4, 0);
    for (i, bits) in raw.iter().enumerate() {
        let start = out.len() as u32;
        out[16 + 4 * i..][..4].copy_from_slice(&start.to_le_bytes());
        out.extend([b'T', b'R', b'K', i as u8]);
        let (mut changes, mut turn, mut since, mut before, mut n) = (Vec::new(), 0u32, 0, 0, 5u32);
        for (at, bit) in bits.iter().enumerate() {
            since += 78;
            if at + 1 == bits.len() {
                turn += since - before;
            } else if *bit != 0 {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let late = n >> 16 & 15;
                let time = since + late - before;
                (before, since, turn) = (late, 0, turn + time);
                changes.extend((time as u16).to_be_bytes());
            }
        }
        for at in 0..TURNS {
            [turn, changes.len() as u32 / 2, (4 + 12 * TURNS + at * changes.len()) as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
        }
        (0..TURNS).for_each(|_| out.extend(&changes));
    }
    out
}

/// As it was meant to be written: every sector is a block. The first encoder has only a value for the gap behind the last one, the second one
/// says what is before a sector.
pub fn ipf(disk: &[u8], encoder: u32) -> Vec<u8> {
    use crate::ipf::{AMIGA, Block, Part, SPS, Track, write};
    let mut coded = Vec::new();
    let used = disk.iter().rposition(|b| *b != 0).map_or(0, |last| last / TRACK_DATA + 1);
    let tracks: Vec<Track> = (0..used).map(|track| {
        encode(&disk[track * TRACK_DATA..][..TRACK_DATA], track, &mut coded);
        let blocks = coded.as_chunks::<1088>().0.iter().take(11).enumerate().map(|(i, sector)| {
            let plain: Vec<u8> = sector[8..].as_chunks::<2>().0.iter().map(|c| (0..8).fold(0, |b, bit| b << 1 | (u16::from_be_bytes(*c) >> (14 - 2 * bit)) as u8 & 1)).collect();
            let gap = if i == 10 { 4600 + 13 * track } else { 0 };
            let mut parts = vec![Part::Sync(vec![0x44, 0x89, 0x44, 0x89]), Part::Data(plain)];
            if encoder == SPS {
                // The two zeros before the marks are the end of the gap.
                let gap = gap + 32;
                let before = if i == 10 { vec![(vec![0], 8, Some(16))] } else { vec![(vec![0], 8, None)] };
                return Block { parts, gap, after: if i == 10 { vec![(vec![0], 8, None)] } else { Vec::new() }, before, ..Block::default() };
            }
            parts.insert(0, Part::Data(vec![0, 0]));
            Block { parts, gap, ..Block::default() }
        }).collect();
        Track { track, density: 2, start: 4001 + 777 * track, blocks }
    }).collect();
    write(encoder, AMIGA, &tracks)
}
