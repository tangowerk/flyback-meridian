//! What is in the cartridge: where its ROM and its memory are, by the header that nearly all of them have. A file says nothing about it from outside, so the places where
//! a header can be are compared: the one that makes most sense wins, and if it is damaged the rest of it still helps.

use alloc::{format, string::String, sync::Arc, vec, vec::Vec};

use crate::Region;
use crate::chips::upd::{LARGE, SMALL};
use crate::chips::{FAR, MEMORY, NEAR, NEXT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    /// 32 KB in each bank, 64 KB in each bank, and the same for more than 4 MB.
    Lo,
    Hi,
    ExLo,
    ExHi,
    /// 3 MB in an order of its own, with a slot for a memory pack.
    Slot,
}

/// More than ROM and RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    None,
    /// Computes for turned and distant ground: DSP-1. Its later kinds, to DSP-4, do something else for one game each.
    Dsp(u8),
    /// The larger ones: ST010 and ST011.
    St(u8),
    /// A second processor.
    Sa1,
    /// Super FX, which computes pictures.
    Fx,
    /// CX4, which turns points.
    Cx4,
    /// OBC1, which sorts objects.
    Obc1,
    /// S-DD1 and SPC7110, which unpack.
    Sdd1,
    Spc7110,
    /// S-RTC.
    Clock,
    /// Something that isn't here, with its name.
    Missing(&'static str),
}

impl Chip {
    /// The file with its program, as collections name it, and its size. Without one it isn't there.
    pub fn file(self) -> Option<(&'static str, usize)> {
        Some(match self {
            Chip::Dsp(2) => ("dsp2.rom", SMALL),
            Chip::Dsp(3) => ("dsp3.rom", SMALL),
            Chip::Dsp(4) => ("dsp4.rom", SMALL),
            Chip::Dsp(_) => ("dsp1b.rom", SMALL),
            Chip::St(11) => ("st011.rom", LARGE),
            Chip::St(_) => ("st010.rom", LARGE),
            _ => return None,
        })
    }

    /// Why a cartridge doesn't run.
    pub fn why(self, name: &str) -> String {
        match self.file() {
            Some((file, size)) => format!("This cartridge has a chip with a program of its own, which isn't included with Flyback: copy it to /roms/snes/{file} ({size} bytes)."),
            None if name == "special" => "This cartridge has a special chip, which isn't here yet.".into(),
            None => format!("This cartridge has the chip {name}, which isn't here yet."),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Header {
    pub title: String,
    pub map: Map,
    pub chip: Chip,
    /// Bytes of memory, and whether a battery keeps them.
    pub ram: usize,
    pub battery: bool,
    pub region: Region,
}

pub const NOT_ONE: &str = "This isn't a Super Nintendo cartridge.";
const LARGEST: usize = 8 << 20;

fn word(rom: &[u8], at: usize) -> u16 {
    rom.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

/// How much a header at this place looks like one, and `None` if the console couldn't even start with it.
fn score(rom: &[u8], at: usize, map: Map) -> Option<i32> {
    let header = rom.get(at..at + 0x40)?;
    let start = word(header, 0x3C);
    if start < 0x8000 {
        return None;
    }
    // The first instruction: most switch off interrupts and the old mode, or jump.
    let first = *rom.get((at & !0x7FFF) | (start & 0x7FFF) as usize)?;
    let mut score = match first {
        0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C => 8,
        0xC2 | 0xE2 | 0xAD | 0xAE | 0xAC | 0xAF | 0xA9 | 0xA2 | 0xA0 | 0x20 | 0x22 | 0x80 | 0xEA | 0x08 | 0x4B => 4,
        0x00 | 0x02 | 0x40 | 0x60 | 0x6B | 0xCD | 0xEC | 0xCC | 0xDB | 0x42 | 0xFF => -8,
        _ => 0,
    };
    let (complement, sum) = (word(header, 0x1C), word(header, 0x1E));
    if complement ^ sum == 0xFFFF && sum != 0 {
        score += 6;
    }
    let mode = header[0x15];
    let fits = match map {
        Map::Lo => matches!(mode & 0x2F, 0x20 | 0x22 | 0x23),
        Map::Slot => false,
        Map::ExLo => mode & 0x2F == 0x22,
        Map::Hi => matches!(mode & 0x2F, 0x21 | 0x2A),
        Map::ExHi => mode & 0x2F == 0x25,
    };
    score += if fits { 4 } else { 0 };
    score += (header[..21].iter().all(|c| (0x20..0x7F).contains(c) || *c >= 0xA0) && header[0] != b' ') as i32 * 2;
    score += (header[0x16] < 8 || header[0x16] & 15 < 11) as i32;
    score += (0x07..0x0E).contains(&header[0x17]) as i32 + (header[0x18] < 9) as i32 + (header[0x19] < 0x15) as i32;
    Some(score)
}

/// The file as it is in the cartridge: without what copiers put in front of it, in the right order, and at least of one bank.
fn in_order(file: &[u8]) -> Vec<u8> {
    let rom = if file.len() % 1024 == 512 { &file[512..] } else { file };
    let mut rom = rom[..rom.len().min(LARGEST)].to_vec();
    let short = rom.len().next_multiple_of(0x8000).max(0x8000);
    rom.resize(short, 0);
    // Some copiers put all upper halves of the banks first: then a header for large banks is where one for small ones belongs.
    let banks = rom.len() / 0x1_0000;
    let turned = |rom: &[u8]| word(rom, 0x7FDC) ^ word(rom, 0x7FDE) == 0xFFFF && matches!(rom[0x7FD5] & 0x2F, 0x21 | 0x25 | 0x2A) && word(rom, 0x7FDE) != 0;
    // A title that is one letter too long and ends with ! looks like it, too.
    let long = rom[0x7FD5] == b'!' && rom[0x7FD4] > b' ';
    if banks > 0 && rom.len() % 0x1_0000 == 0 && !long && turned(&rom) && score(&rom, 0xFFC0, Map::Hi).is_none_or(|s| s < 12) {
        let half = |i: usize| if i.is_multiple_of(2) { banks + i / 2 } else { i / 2 };
        rom = (0..2 * banks).flat_map(|i| rom[half(i) * 0x8000..][..0x8000].iter().copied()).collect();
    }
    rom
}

impl Header {
    /// The ROM in the right order, and what is known about it.
    pub fn read(file: &[u8]) -> Result<(Vec<u8>, Header), String> {
        if file.len() < 0x2000 {
            return Err(NOT_ONE.into());
        }
        let rom = in_order(file);
        let places = [(0x7FC0, Map::Lo), (0xFFC0, Map::Hi), (0x40_7FC0, Map::ExLo), (0x40_FFC0, Map::ExHi)];
        // Of two that are as good the first one: small banks are more common.
        let best = places.iter().filter_map(|(at, map)| Some((score(&rom, *at, *map)?, *at, *map))).reduce(|a, b| if b.0 > a.0 { b } else { a });
        let (points, at, mut map) = best.ok_or(NOT_ONE)?;
        if points < 0 {
            return Err(NOT_ONE.into());
        }
        // With an S-DD1 the upper half is mapped by that.
        if map == Map::Lo && rom.len() > 4 << 20 && rom[at + 0x16] >> 4 != 4 {
            map = Map::ExLo;
        }
        // The two that have a slot for memory packs and three megabytes: a Z in front of a code of four letters.
        if map == Map::Lo && rom.len() == 3 << 20 && rom[at + 0x1A] == 0x33 && rom[at - 0xE] == b'Z' && rom[at - 0xB] != b' ' {
            map = Map::Slot;
        }
        let header = &rom[at..at + 0x40];
        let title = header[..21].iter().map(|c| if (0x20..0x7F).contains(c) { *c as char } else { ' ' }).collect::<String>().trim().into();
        let (kind, sub) = (header[0x16], if at > 0x10 { rom[at - 1] } else { 0 });
        // A header that is nonsense in other places isn't believed here.
        let believed = points >= 6;
        // With a Super FX it is said in front of the header, if at all.
        let ram = match if kind >> 4 == 1 && kind & 15 > 2 { if header[0x1A] == 0x33 { rom[at - 3].clamp(3, 7) } else { 6 } } else { header[0x18] } {
            n @ 1..=8 if believed && kind & 15 != 0 => 1024usize << n,
            _ => 0,
        };
        let chip = match (kind & 15, kind >> 4) {
            _ if !believed || header[0x15] & 0xE0 != 0x20 => Chip::None,
            (0..=2, _) => Chip::None,
            // Which of them it is no header says, only the board: how much memory is beside it, and how fast it is.
            (_, 0) => Chip::Dsp(match (map, ram) {
                (Map::Lo, 0x8000) => 2,
                (Map::Lo, 0x2000) if rom.len() <= 1 << 20 => 3,
                (Map::Lo, 0) if header[0x15] & 0x10 != 0 => 4,
                _ => 1,
            }),
            (_, 1) => Chip::Fx,
            (_, 2) => Chip::Obc1,
            (_, 3) => Chip::Sa1,
            (_, 4) => Chip::Sdd1,
            (_, 5) => Chip::Clock,
            (_, 15) => match sub {
                0x00 => Chip::Spc7110,
                0x01 => Chip::St(if rom.len() > 0x8_0000 { 10 } else { 11 }),
                0x02 => Chip::Missing("ST018"),
                0x10 => Chip::Cx4,
                _ => Chip::Missing("special"),
            },
            (_, 14) => Chip::Missing("special"),
            _ => Chip::None,
        };
        let region = match header[0x19] {
            0x02..=0x0C | 0x11 => Region::Pal,
            _ => Region::Ntsc,
        };
        let header = Header { title, map, chip, ram, battery: matches!(kind & 15, 2 | 5 | 6 | 9 | 10), region };
        Ok((rom, header))
    }
}

/// What is behind an address of 8 KB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    #[default]
    Nothing,
    Rom,
    Work,
    Save,
    /// Registers of the console.
    Ports,
    Chip,
    /// Memory that the console has in common with a processor in the cartridge, and the vectors that this one may put in the place of the ROM's.
    Shared,
    Vectors,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Page {
    pub at: u32,
    pub kind: Kind,
    pub clocks: u8,
}

#[derive(Clone)]
pub struct Cart {
    pub rom: Arc<[u8]>,
    pub header: Header,
    pub ram: Vec<u8>,
    /// Since somebody asked.
    pub written: bool,
}

impl Cart {
    pub fn new(file: &[u8]) -> Result<Cart, String> {
        let (rom, header) = Header::read(file)?;
        if let Chip::Missing(name) = header.chip {
            return Err(header.chip.why(name));
        }
        Ok(Cart { rom: rom.into(), ram: vec![0; header.ram], header, written: false })
    }

    /// What the battery keeps.
    pub fn battery(&self) -> &[u8] {
        if self.header.battery { &self.ram } else { &[] }
    }

    pub fn set_battery(&mut self, kept: &[u8]) -> bool {
        let fits = self.header.battery && kept.len() == self.ram.len();
        if fits {
            self.ram.copy_from_slice(kept);
        }
        fits
    }

    /// Where a byte of the cartridge is if it has less than there is room for: a smaller second half is there several times.
    pub fn mirrored(&self, mut at: usize) -> usize {
        let mut size = self.rom.len();
        let mut base = 0;
        while at >= size {
            let half = 1 << size.ilog2();
            if size == half {
                return base + at % size;
            }
            // The larger part once, then the rest again and again, up to twice the larger part.
            at %= 2 * half;
            if at < half {
                return base + at;
            }
            (at, base, size) = (at - half, base + half, size - half);
        }
        base + at
    }

    /// 8 KB of the console's memory, without the clocks.
    pub fn page(&self, number: usize) -> Page {
        let (bank, part) = (number >> 3 & 0xFF, number & 7);
        let (low, upper) = (bank & 0x7F, part >= 4);
        let fast = bank >= 0x80;
        let rom = |at: usize| Page { at: self.mirrored(at) as u32, kind: Kind::Rom, clocks: 8 };
        let save = |at: usize| if self.ram.is_empty() { Page { clocks: 8, ..Page::default() } } else { Page { at: at as u32, kind: Kind::Save, clocks: 8 } };
        if matches!(bank, 0x7E | 0x7F) {
            return Page { at: ((bank & 1) << 16 | part << 13) as u32, kind: Kind::Work, clocks: 8 };
        }
        if low < 0x40 && !upper {
            return match part {
                0 => Page { at: 0, kind: Kind::Work, clocks: 8 },
                1 | 2 => Page { at: 0, kind: Kind::Ports, clocks: 6 },
                _ if self.has_dsp_at_6000() && low < 0x20 => Page { at: NEAR, kind: Kind::Chip, clocks: 8 },
                _ if matches!(self.header.map, Map::Hi | Map::ExHi) && low >= 0x20 => save((low - 0x20) << 13),
                _ => Page { clocks: 8, ..Page::default() },
            };
        }
        let chip = |at| Page { at, kind: Kind::Chip, clocks: 8 };
        let linear = (bank & 0x3F) << 16 | part << 13;
        match self.header.map {
            Map::Hi => rom(linear),
            Map::ExHi => rom(linear | if fast { 0 } else { 0x40_0000 }),
            Map::Slot => match (low, upper) {
                (0x70..=0x7F, false) => save((low & 0xF) << 15 | part << 13),
                (0..=0x3F, true) => rom(low << 15 | (part & 3) << 13 | if fast && low < 0x20 { 2 << 20 } else { 0 }),
                // The pack, which isn't in.
                _ => Page { clocks: 8, ..Page::default() },
            },
            Map::Lo | Map::ExLo => {
                let at = low << 15 | (part & 3) << 13;
                let small = self.rom.len() <= 0x10_0000;
                match (self.header.chip, low, upper) {
                    (Chip::Dsp(_), 0x30..=0x3F, true) | (Chip::Dsp(2 | 3), 0x20..=0x2F, true) if small => chip(FAR | (part as u32 & 2) << 13),
                    (Chip::Dsp(_), 0x60..=0x6F, false) if !small => chip(FAR | (part as u32 & 2) << 13),
                    (Chip::St(_), 0x60..=0x67, false) => chip(NEXT),
                    (Chip::St(_), 0x68..=0x6F, false) => chip(MEMORY),
                    (_, 0x70..=0x7F, false) => save((low & 0xF) << 15 | part << 13),
                    _ if self.header.map == Map::ExLo && !fast => rom(at | 0x40_0000),
                    _ => rom(at),
                }
            }
        }
    }

    fn has_dsp_at_6000(&self) -> bool {
        matches!(self.header.chip, Chip::Dsp(_)) && self.header.map == Map::Hi
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn with_header(size: usize, at: usize, mode: u8, kind: u8, ram: u8) -> Vec<u8> {
        let mut rom = vec![0; size];
        rom[at..at + 21].copy_from_slice(b"A GAME OF OUR OWN    ");
        rom[at + 0x15..at + 0x1A].copy_from_slice(&[mode, kind, 9, ram, 1]);
        rom[at + 0x1C..at + 0x20].copy_from_slice(&[0xCB, 0xED, 0x34, 0x12]);
        rom[at + 0x3C..at + 0x3E].copy_from_slice(&[0x00, 0x80]);
        rom[at & !0x7FFF] = 0x78;
        rom
    }

    #[test]
    fn finds_the_header() {
        for (size, at, mode, map) in [(0x8_0000, 0x7FC0, 0x20, Map::Lo), (0x8_0000, 0xFFC0, 0x31, Map::Hi), (0x60_0000, 0x40_FFC0, 0x35, Map::ExHi)] {
            let mut file = with_header(size, at, mode, 2, 3);
            let (rom, header) = Header::read(&file).unwrap();
            assert_eq!((rom.len(), header.map, header.ram, header.battery, header.title.as_str()), (size, map, 8192, true, "A GAME OF OUR OWN"));
            // With what a copier puts in front, and with a sum that is wrong.
            file[at + 0x1C] = 0;
            let copied: Vec<u8> = [0; 512].into_iter().chain(file).collect();
            assert_eq!(Header::read(&copied).unwrap().1.map, map);
        }
        assert!(Header::read(&[0; 0x8000]).is_err());
        assert!(Header::read(&[]).is_err());
        assert!(Cart::new(&with_header(0x8_0000, 0x7FC0, 0x20, 0xE5, 3)).err().unwrap().contains("special"));
    }

    #[test]
    fn banks_in_another_order() {
        let mut rom = with_header(0x4_0000, 0xFFC0, 0x21, 0, 0);
        (0..8).for_each(|half| rom[half * 0x8000 + 0x100] = half as u8);
        let turned: Vec<u8> = [1, 3, 5, 7, 0, 2, 4, 6].iter().flat_map(|half| rom[half * 0x8000..][..0x8000].to_vec()).collect();
        let (back, header) = Header::read(&turned).unwrap();
        assert_eq!(header.map, Map::Hi);
        assert!(back == rom);
        // A title that is too long isn't one of these.
        let mut rom = with_header(0x4_0000, 0x7FC0, 0x20, 0, 0);
        rom[0x7FC0..0x7FD6].copy_from_slice(b"A GAME WITH A LONG ONE");
        rom[0x7FD5] = b'!';
        assert_eq!(Header::read(&rom).unwrap().1.map, Map::Lo);
    }

    #[test]
    fn a_smaller_half_is_there_several_times() {
        let cart = Cart::new(&with_header(0x14_0000, 0x7FC0, 0x20, 0, 0)).unwrap();
        assert_eq!([0xF_FFFF, 0x10_0000, 0x14_0000, 0x1F_FFFF, 0x20_0000, 0x30_0000].map(|at| cart.mirrored(at)), [0xF_FFFF, 0x10_0000, 0x10_0000, 0x13_FFFF, 0, 0x10_0000]);
        assert_eq!(cart.page(4).at, 0);
        assert_eq!((cart.page(0x01 << 3 | 4).at, cart.page(0x81 << 3 | 7).at), (0x8000, 0xE000));
    }
}
