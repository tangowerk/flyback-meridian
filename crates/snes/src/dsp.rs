//! The S-DSP: eight voices, noise and an echo. One of its samples takes 32 cycles of the SPC700, and in each it does what the timing chart in fullsnes says: so a program
//! that changes a register in the middle of a sample hears the same.

use alloc::vec::Vec;

use crate::state::{Keep, Keeper, kept};

pub type Ram = [u8; 0x1_0000];

// Registers of all voices, and of a voice.
const MVOL: usize = 0x0C;
const EVOL: usize = 0x2C;
const KON: usize = 0x4C;
const KOFF: usize = 0x5C;
const FLG: usize = 0x6C;
const ENDX: usize = 0x7C;
const EFB: usize = 0x0D;
const PMON: usize = 0x2D;
const NON: usize = 0x3D;
const EON: usize = 0x4D;
const DIR: usize = 0x5D;
const ESA: usize = 0x6D;
const EDL: usize = 0x7D;
const FIR: usize = 0x0F;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    #[default]
    Release,
    Attack,
    Decay,
    Sustain,
}

impl Keep for Phase {
    fn keep(&mut self, k: &mut Keeper) {
        let mut n = *self as u8;
        n.keep(k);
        k.refuse_if(n > 3);
        *self = [Phase::Release, Phase::Attack, Phase::Decay, Phase::Sustain][n as usize & 3];
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    /// The last twelve samples, twice in a row: from any place on there are twelve.
    samples: [i16; 24],
    place: u8,
    /// How far it is from the first of these, of 0x1000 parts. From 0x4000 on four new ones are needed.
    far: u16,
    /// The block, and what comes next in it.
    block: u16,
    offset: u8,
    /// Entry in the folder of samples, and what it says.
    entry: u16,
    next: u16,
    level: i32,
    /// The level before it was cut, for the bent line.
    uncut: i32,
    phase: Phase,
    /// Samples until it can be heard, after it was switched on.
    silent: u8,
    // Fetched, for later in the same sample.
    pitch: u16,
    adsr: u8,
    header: u8,
    byte: u8,
    ended: bool,
    out: i32,
    envx: u8,
}
kept!(Voice { samples place far block offset entry next level uncut phase silent pitch adsr header byte ended out envx });

#[derive(Clone)]
pub struct Dsp {
    pub regs: [u8; 128],
    voices: [Voice; 8],
    /// Which of the 32 cycles is the next.
    turn: u8,
    /// Counts down through all periods.
    counter: u16,
    noise: u16,
    // Only looked at in every second sample.
    second: bool,
    new_on: u8,
    on: u8,
    off: u8,
    // Fetched once for all.
    dir: u8,
    esa: u8,
    pmon: u8,
    non: u8,
    eon: u8,
    main: [i32; 2],
    echo: [i32; 2],
    /// The last eight that came from the echo, twice.
    heard: [[i16; 16]; 2],
    newest: u8,
    echo_at: u16,
    offset: u16,
    length: u16,
    back: [i32; 2],
    protected: bool,
}
kept!(Dsp { regs voices turn counter noise second new_on on off dir esa pmon non eon main echo heard newest echo_at offset length back protected });

impl Default for Dsp {
    fn default() -> Self {
        let mut dsp = Self {
            regs: [0; 128],
            voices: Default::default(),
            turn: 0,
            counter: 0,
            noise: 0x4000,
            second: false,
            new_on: 0,
            on: 0,
            off: 0,
            dir: 0,
            esa: 0,
            pmon: 0,
            non: 0,
            eon: 0,
            main: [0; 2],
            echo: [0; 2],
            heard: [[0; 16]; 2],
            newest: 0,
            echo_at: 0,
            offset: 0,
            length: 0,
            back: [0; 2],
            protected: true,
        };
        dsp.regs[FLG] = 0xE0;
        dsp
    }
}

fn cut(n: i32) -> i32 {
    n.clamp(-0x8000, 0x7FFF)
}

fn word(ram: &Ram, at: u16) -> u16 {
    u16::from_le_bytes([ram[at as usize], ram[at.wrapping_add(1) as usize]])
}

impl Dsp {
    pub fn read(&self, at: u8) -> u8 {
        self.regs[at as usize & 0x7F]
    }

    pub fn write(&mut self, at: u8, value: u8) {
        let Some(reg) = self.regs.get_mut(at as usize) else { return };
        *reg = value;
        match at as usize {
            KON => self.new_on = value,
            // Whatever is written: all of them go out.
            ENDX => *reg = 0,
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        self.write(FLG as u8, 0xE0);
        (self.turn, self.second, self.offset) = (0, false, 0);
    }

    /// Goes on by some cycles. What comes out in between is put behind `out`.
    pub fn run(&mut self, ram: &mut Ram, cycles: u32, out: &mut Vec<[i16; 2]>) {
        for _ in 0..cycles {
            let turn = self.turn as usize;
            self.turn = (self.turn + 1) & 31;
            // Voice n has its turns from 3n-6 on.
            match turn {
                0 | 3 | 6 | 9 | 12 | 15 | 18 | 21 => {
                    let v = turn / 3;
                    self.second_half(ram, v);
                    if v > 0 {
                        self.regs[v * 16 - 7] = (self.voices[v - 1].out >> 8) as u8;
                    }
                    let v = (v + 2) & 7;
                    self.voices[v].entry = u16::from_be_bytes([self.dir, 0]).wrapping_add(self.regs[v * 16 + 4] as u16 * 4);
                }
                1 | 4 | 7 | 10 | 13 | 16 | 19 | 22 => {
                    let v = turn / 3;
                    self.right(v);
                    self.look_up(ram, (v + 1) & 7);
                }
                2 | 5 | 8 | 11 | 14 | 17 | 20 => {
                    let v = turn / 3;
                    self.regs[v * 16 + 8] = self.voices[v].envx;
                    self.first_half(ram, v + 1);
                }
                23 => {
                    self.regs[0x78] = self.voices[7].envx;
                    self.newest = (self.newest + 1) & 7;
                    self.echo_at = u16::from_be_bytes([self.esa, 0]).wrapping_add(self.offset);
                    self.hear(ram, 0);
                }
                24 => {
                    self.regs[0x79] = (self.voices[7].out >> 8) as u8;
                    self.hear(ram, 1);
                }
                27 => {
                    let left = self.finish(0);
                    self.main[0] = left;
                }
                28 => {
                    let right = self.finish(1);
                    out.push([self.main[0] as i16, right as i16]);
                    self.main = [0; 2];
                    self.pmon = self.regs[PMON] & 0xFE;
                }
                29 => {
                    (self.non, self.eon, self.dir) = (self.regs[NON], self.regs[EON], self.regs[DIR]);
                    self.protected = self.regs[FLG] & 0x20 != 0;
                }
                30 => {
                    self.keep_echo(ram, 0);
                    if self.offset == 0 {
                        self.length = (self.regs[EDL] as u16 & 15) * 0x800;
                    }
                    self.offset += 4;
                    if self.offset >= self.length {
                        self.offset = 0;
                    }
                    self.esa = self.regs[ESA];
                    self.protected = self.regs[FLG] & 0x20 != 0;
                }
                31 => {
                    self.keep_echo(ram, 1);
                    self.echo = [0; 2];
                    self.counter = self.counter.checked_sub(1).unwrap_or(0x77FF);
                    if self.is_time(self.regs[FLG] & 31) {
                        self.noise = self.noise >> 1 | ((self.noise ^ self.noise >> 1) & 1) << 14;
                    }
                    self.second = !self.second;
                    (self.on, self.off) = (0, 0);
                    if self.second {
                        (self.on, self.off) = (core::mem::take(&mut self.new_on), self.regs[KOFF]);
                    }
                    self.first_half(ram, 0);
                }
                _ => {}
            }
        }
    }

    /// Whether something of this rate happens in this sample.
    #[inline(always)]
    fn is_time(&self, rate: u8) -> bool {
        const PERIODS: [u16; 32] = [
            0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
        ];
        const OFFSETS: [u16; 3] = [536, 0, 1040];
        match rate & 31 {
            0 => false,
            31 => true,
            30 => self.counter & 1 == 0,
            rate => (self.counter + OFFSETS[rate as usize % 3]).is_multiple_of(PERIODS[rate as usize]),
        }
    }

    fn look_up(&mut self, ram: &Ram, v: usize) {
        let voice = &mut self.voices[v];
        voice.next = word(ram, voice.entry.wrapping_add(if voice.silent > 0 { 0 } else { 2 }));
        voice.pitch = self.regs[v * 16 + 2] as u16;
        voice.adsr = self.regs[v * 16 + 5];
    }

    /// Its sample and its level.
    #[inline(always)]
    fn first_half(&mut self, ram: &Ram, v: usize) {
        let regs: &[u8; 16] = self.regs.as_chunks().0[v & 7..].first().unwrap_or(&[0; 16]);
        let (soft_reset, bit) = (self.regs[FLG] & 0x80 != 0, 1u8 << v);
        let before = self.voices[(v + 7) & 7].out;
        let voice = &mut self.voices[v & 7];
        voice.pitch |= (regs[3] as u16 & 0x3F) << 8;
        if self.pmon & bit != 0 {
            let pitch = voice.pitch as i32;
            voice.pitch = (pitch + (((before >> 5) * pitch) >> 10)).clamp(0, 0x7FFF) as u16;
        }
        voice.header = ram[voice.block as usize];
        voice.byte = ram[voice.block.wrapping_add(voice.offset as u16) as usize];
        if voice.silent > 0 {
            if voice.silent == 5 {
                (voice.block, voice.offset, voice.place, voice.header) = (voice.next, 1, 0, 0);
            }
            (voice.level, voice.uncut, voice.pitch) = (0, 0, 0);
            voice.silent -= 1;
            // In three of the five samples it fetches the first twelve.
            voice.far = if voice.silent & 3 != 0 { 0x4000 } else { 0 };
        }
        voice.out = if voice.level == 0 {
            0
        } else {
            let sample = if self.non & bit != 0 { (self.noise << 1) as i16 as i32 } else { voice.between() };
            ((sample * voice.level) >> 11) & !1
        };
        voice.envx = (voice.level >> 4) as u8;
        if soft_reset || voice.header & 3 == 1 {
            (voice.phase, voice.level) = (Phase::Release, 0);
        }
        if self.off & bit != 0 {
            voice.phase = Phase::Release;
        }
        if self.on & bit != 0 {
            (voice.silent, voice.phase) = (5, Phase::Attack);
        }
        if voice.silent > 0 {
            return;
        }
        if voice.phase == Phase::Release {
            voice.level = (voice.level - 8).max(0);
            return;
        }
        let (adsr2, gain) = (regs[6], regs[7]);
        let (level, rate) = voice.change(adsr2, gain);
        if self.is_time(rate) {
            self.voices[v & 7].level = level;
        }
    }

    /// Four more samples if they are needed, and the left side.
    #[inline(always)]
    fn second_half(&mut self, ram: &Ram, v: usize) {
        let voice = &mut self.voices[v & 7];
        if voice.far >= 0x4000 {
            let more = ram[voice.block.wrapping_add(voice.offset as u16 + 1) as usize];
            voice.unpack([voice.byte, more]);
            voice.offset += 2;
            if voice.offset >= 9 {
                voice.offset = 1;
                if voice.header & 1 != 0 {
                    (voice.block, voice.ended) = (voice.next, true);
                } else {
                    voice.block = voice.block.wrapping_add(9);
                }
            }
        }
        voice.far = ((voice.far & 0x3FFF) + voice.pitch).min(0x7FFF);
        self.mix(v, 0);
    }

    fn right(&mut self, v: usize) {
        self.mix(v, 1);
        let voice = &mut self.voices[v & 7];
        if core::mem::take(&mut voice.ended) {
            self.regs[ENDX] |= 1 << v;
        }
        if voice.silent == 5 {
            self.regs[ENDX] &= !(1 << v);
        }
    }

    #[inline(always)]
    fn mix(&mut self, v: usize, side: usize) {
        let out = self.voices[v & 7].out;
        if out == 0 {
            return;
        }
        let loud = (out * self.regs[v * 16 + side] as i8 as i32) >> 7;
        self.main[side] = cut(self.main[side] + loud);
        if self.eon >> v & 1 != 0 {
            self.echo[side] = cut(self.echo[side] + loud);
        }
    }

    /// Fetches what is in the echo.
    fn hear(&mut self, ram: &Ram, side: usize) {
        let sample = word(ram, self.echo_at.wrapping_add(2 * side as u16)) as i16 >> 1;
        let at = self.newest as usize & 7;
        (self.heard[side][at], self.heard[side][at + 8]) = (sample, sample);
    }

    fn finish(&mut self, side: usize) -> i32 {
        let (evol, efb) = (self.regs[EVOL + side * 16] as i8 as i32, self.regs[EFB] as i8 as i32);
        let mut sum = 0;
        if evol | efb != 0 {
            let first = (self.newest as usize & 7) + 1;
            let last = &self.heard[side][first..first + 8];
            for (i, sample) in last.iter().enumerate() {
                let part = (*sample as i32 * self.regs[FIR + 16 * i] as i8 as i32) >> 6;
                // Only the last addition notices that it goes too far.
                sum = if i < 7 { (sum + part) as i16 as i32 } else { cut(sum + part as i16 as i32) & !1 };
            }
        }
        self.back[side] = cut(self.echo[side] + ((sum * efb) >> 7) as i16 as i32) & !1;
        let main = ((self.main[side] * self.regs[MVOL + side * 16] as i8 as i32) >> 7) as i16 as i32;
        if self.regs[FLG] & 0x40 != 0 { 0 } else { cut(main + ((sum * evol) >> 7) as i16 as i32) }
    }

    fn keep_echo(&mut self, ram: &mut Ram, side: usize) {
        if !self.protected {
            let at = self.echo_at.wrapping_add(2 * side as u16);
            let [low, high] = (self.back[side] as u16).to_le_bytes();
            (ram[at as usize], ram[at.wrapping_add(1) as usize]) = (low, high);
        }
    }

    /// How loud each voice is, of 128: for whoever wants to look.
    pub fn levels(&self) -> [u8; 8] {
        core::array::from_fn(|v| self.voices[v].envx)
    }

    /// Nothing in a state may lead outside.
    pub fn is_sound(&self) -> bool {
        let sound = |v: &Voice| v.place < 12 && v.place.is_multiple_of(4) && v.far < 0x8000 && v.offset < 9 && v.silent < 6 && (0..0x800).contains(&v.level) && v.uncut.abs() < 0x1_0000 && v.pitch < 0x8000 && v.out.abs() <= 0x8000;
        let sums = self.main.iter().chain(&self.echo).chain(&self.back).all(|s| s.abs() <= 0x8000);
        self.voices.iter().all(sound) && self.turn < 32 && self.counter < 0x7800 && self.offset < 0x7800 && self.length <= 0x7800 && sums
    }
}

impl Voice {
    /// Between four samples, along a curve like a bell.
    #[inline(always)]
    fn between(&self) -> i32 {
        let i = (self.far >> 4 & 0xFF) as usize;
        let from = (self.place as usize % 12) + (self.far >> 12 & 7) as usize;
        let Some(&[a, b, c, d]) = self.samples.get(from..).and_then(|s| s.first_chunk()) else { return 0 };
        let part = |table: usize, sample: i16| (GAUSS[table & 511] as i32 * sample as i32) >> 11;
        let sum = (part(255 - i, a) + part(511 - i, b) + part(256 + i, c)) as i16 as i32;
        cut(sum + part(i, d)) & !1
    }

    /// Two bytes of a block become four samples.
    fn unpack(&mut self, bytes: [u8; 2]) {
        let place = self.place as usize % 12;
        let (mut old, mut older) = (self.samples[place + 11] as i32 >> 1, self.samples[place + 10] as i32 >> 1);
        let (shift, filter) = (self.header >> 4, self.header >> 2 & 3);
        let all = u16::from_be_bytes(bytes);
        for i in 0..4 {
            let nibble = ((all << (4 * i)) as i16 >> 12) as i32;
            let sample = if shift <= 12 { nibble << shift >> 1 } else { nibble >> 3 << 11 };
            let new = sample
                + match filter {
                    0 => 0,
                    1 => old + (-old >> 4),
                    2 => 2 * old + ((-3 * old) >> 5) - older + (older >> 4),
                    _ => 2 * old + ((-13 * old) >> 6) - older + ((3 * older) >> 4),
                };
            // Cut to 16 bits, of which the highest is lost.
            let new = (cut(new) << 1) as i16;
            (older, old) = (old, new as i32 >> 1);
            (self.samples[place + i], self.samples[(place + i + 12) % 24]) = (new, new);
        }
        self.place = ((place + 4) % 12) as u8;
    }

    /// The level that would be next, and at which rate.
    #[inline(always)]
    fn change(&mut self, adsr2: u8, gain: u8) -> (i32, u8) {
        let mut level = self.level;
        let down = |level: i32| level - 1 - ((level - 1) >> 8);
        let (rate, bound);
        if self.adsr & 0x80 != 0 {
            bound = adsr2 >> 5;
            if self.phase == Phase::Attack {
                rate = (self.adsr & 15) * 2 + 1;
                level += if rate == 31 { 0x400 } else { 0x20 };
            } else {
                level = down(level);
                rate = if self.phase == Phase::Decay { (self.adsr >> 4 & 7) * 2 + 16 } else { adsr2 & 31 };
            }
        } else {
            bound = gain >> 5;
            rate = if gain < 0x80 { 31 } else { gain & 31 };
            level = match gain >> 5 {
                0..=3 => gain as i32 * 16,
                4 => level - 0x20,
                5 => down(level),
                6 => level + 0x20,
                // A level below nothing counts as a high one.
                _ => level + if self.uncut as u32 >= 0x600 { 8 } else { 0x20 },
            };
        }
        if self.phase == Phase::Decay && level >> 8 <= bound as i32 {
            self.phase = Phase::Sustain;
        }
        self.uncut = level;
        if !(0..0x800).contains(&level) {
            level = level.clamp(0, 0x7FF);
            if self.phase == Phase::Attack {
                self.phase = Phase::Decay;
            }
        }
        (level, rate)
    }
}

#[rustfmt::skip]
static GAUSS: [i16; 512] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2,
    2, 2, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 9, 9, 10, 10, 10,
    11, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15, 15, 16, 16, 17, 17, 18, 19, 19, 20, 20, 21, 21, 22, 23, 23, 24, 24, 25, 26, 27, 27,
    28, 29, 29, 30, 31, 32, 32, 33, 34, 35, 36, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56,
    58, 59, 60, 61, 62, 64, 65, 66, 67, 69, 70, 71, 73, 74, 76, 77, 78, 80, 81, 83, 84, 86, 87, 89, 90, 92, 94, 95, 97, 99, 100, 102,
    104, 106, 107, 109, 111, 113, 115, 117, 118, 120, 122, 124, 126, 128, 130, 132, 134, 137, 139, 141, 143, 145, 147, 150, 152, 154, 156, 159, 161, 163, 166, 168,
    171, 173, 175, 178, 180, 183, 186, 188, 191, 193, 196, 199, 201, 204, 207, 210, 212, 215, 218, 221, 224, 227, 230, 233, 236, 239, 242, 245, 248, 251, 254, 257,
    260, 263, 267, 270, 273, 276, 280, 283, 286, 290, 293, 297, 300, 304, 307, 311, 314, 318, 321, 325, 328, 332, 336, 339, 343, 347, 351, 354, 358, 362, 366, 370,
    374, 378, 381, 385, 389, 393, 397, 401, 405, 410, 414, 418, 422, 426, 430, 434, 439, 443, 447, 451, 456, 460, 464, 469, 473, 477, 482, 486, 491, 495, 499, 504,
    508, 513, 517, 522, 527, 531, 536, 540, 545, 550, 554, 559, 563, 568, 573, 577, 582, 587, 592, 596, 601, 606, 611, 615, 620, 625, 630, 635, 640, 644, 649, 654,
    659, 664, 669, 674, 678, 683, 688, 693, 698, 703, 708, 713, 718, 723, 728, 732, 737, 742, 747, 752, 757, 762, 767, 772, 777, 782, 787, 792, 797, 802, 806, 811,
    816, 821, 826, 831, 836, 841, 846, 851, 855, 860, 865, 870, 875, 880, 884, 889, 894, 899, 904, 908, 913, 918, 923, 927, 932, 937, 941, 946, 951, 955, 960, 965,
    969, 974, 978, 983, 988, 992, 997, 1001, 1005, 1010, 1014, 1019, 1023, 1027, 1032, 1036, 1040, 1045, 1049, 1053, 1057, 1061, 1066, 1070, 1074, 1078, 1082, 1086, 1090, 1094, 1098, 1102,
    1106, 1109, 1113, 1117, 1121, 1125, 1128, 1132, 1136, 1139, 1143, 1146, 1150, 1153, 1157, 1160, 1164, 1167, 1170, 1174, 1177, 1180, 1183, 1186, 1190, 1193, 1196, 1199, 1202, 1205, 1207, 1210,
    1213, 1216, 1219, 1221, 1224, 1227, 1229, 1232, 1234, 1237, 1239, 1241, 1244, 1246, 1248, 1251, 1253, 1255, 1257, 1259, 1261, 1263, 1265, 1267, 1269, 1270, 1272, 1274, 1275, 1277, 1279, 1280,
    1282, 1283, 1284, 1286, 1287, 1288, 1290, 1291, 1292, 1293, 1294, 1295, 1296, 1297, 1297, 1298, 1299, 1300, 1300, 1301, 1302, 1302, 1303, 1303, 1303, 1304, 1304, 1304, 1304, 1304, 1305, 1305,
];
