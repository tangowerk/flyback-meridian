//! Cartridges: what their header says, the forms in which files have them, memory that is kept, and banks.

use alloc::{string::String, sync::Arc, vec, vec::Vec};

use flyback_ym2610::state::{Keep, Keeper};

use crate::Region;
use crate::eeprom::{self, Eeprom};

/// More than any cartridge of its time has, for new ones with banks.
pub const MOST: usize = 8 << 20;
/// Numbers of cartridges with a battery that their header doesn't tell of. Not simply all without: some look for memory there to find copies.
const SILENT: [&str; 9] = ["T-50086", "T-50166", "T-50216", "T-50286", "T-172036", "T-172046", "T-172176", "T-172186", "T-172196"];
/// Words of a bank.
const BANK: usize = 0x4_0000;

/// Memory that a battery keeps: from here to there, and the lanes that it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saves {
    pub from: u32,
    pub to: u32,
    pub lanes: u16,
}

#[derive(Clone)]
pub struct Cart {
    rom: Arc<[u16]>,
    /// Which bank is at each 512 KB.
    banks: [u8; 8],
    pub saves: Option<Saves>,
    /// It is there instead of the ROM.
    saves_on: bool,
    pub wires: Option<Eeprom>,
    ram: Vec<u8>,
    /// Something was written to what is kept, since this was `false`.
    pub written: bool,
    pub region: Region,
}

impl Keep for Cart {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { rom: _, banks, saves: _, saves_on, wires, ram, written: _, region: _ } = self;
        banks.keep(k);
        saves_on.keep(k);
        ram.keep(k);
        if let Some(wires) = wires {
            wires.keep(k);
        }
    }
}

fn has_header(data: &[u8]) -> bool {
    data.get(0x100..0x110).is_some_and(|name| name.windows(4).any(|w| w == b"SEGA"))
}

/// A file as the plain contents of a cartridge.
fn plain(file: &[u8]) -> Vec<u8> {
    // Of a copier: 512 bytes, then blocks of 16 KB with all odd bytes first.
    if file.len() % 0x4000 == 512 && !has_header(file) {
        let mut out = vec![0; file.len() - 512];
        for (to, from) in out.as_chunks_mut::<0x4000>().0.iter_mut().zip(file[512..].as_chunks::<0x4000>().0) {
            let (odd, even) = from.split_at(0x2000);
            to.as_chunks_mut::<2>().0.iter_mut().zip(even.iter().zip(odd)).for_each(|(w, (e, o))| *w = [*e, *o]);
        }
        if has_header(&out) || file[8..10] == [0xAA, 0xBB] {
            return out;
        }
        return file[512..].to_vec();
    }
    let mut out = file.to_vec();
    if !has_header(file) && file.get(0x100..0x104) == Some(b"ESAG") {
        out.as_chunks_mut::<2>().0.iter_mut().for_each(|w| w.swap(0, 1));
    }
    out
}

/// Where it was sold. Of several the one with 60 pictures a second, which most were made for.
fn region(letters: &[u8]) -> Region {
    let has = |c: u8| letters.contains(&c);
    match letters[0] {
        _ if has(b'U') => Region::America,
        _ if has(b'J') => Region::Japan,
        b'E' => Region::Europe,
        // Later a digit said it, with a bit for each kind of console.
        c if c.is_ascii_hexdigit() => {
            let bits = (c as char).to_digit(16).unwrap_or(0);
            [(4, Region::America), (1, Region::Japan), (8, Region::Europe)].into_iter().find(|(bit, _)| bits & bit != 0).map_or(Region::America, |(_, r)| r)
        }
        _ if has(b'E') => Region::Europe,
        _ => Region::America,
    }
}

impl Cart {
    pub fn new(file: &[u8]) -> Result<Self, String> {
        if file.len() < 0x200 {
            return Err("too short for a cartridge".into());
        }
        if file.len() > MOST + 512 {
            return Err("larger than any cartridge".into());
        }
        let data = plain(file);
        let long = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        if long(4) & 1 != 0 || long(4) as usize >= data.len() && long(4) < 0xE0_0000 {
            return Err("no cartridge of a Mega Drive: it doesn't say where it begins".into());
        }
        let number: String = data[0x180..0x18E].iter().map(|b| *b as char).collect();
        let sum = u16::from_be_bytes([data[0x18E], data[0x18F]]);
        let (extra, from, to) = (&data[0x1B0..0x1B4], long(0x1B4), long(0x1B8));
        let has = &extra[..2] == b"RA";
        let kind = eeprom::find(&number, sum).filter(|_| !has || to.wrapping_sub(from) < 2 || number.contains(eeprom::MISTAKEN));
        let kind = kind.or((has && extra[2] & 0xF8 == 0xE8 && to.wrapping_sub(from) < 2).then_some(eeprom::USUAL));
        // No chip has less than 8 KB, whatever the header says: one game uses more than it tells of.
        let (from, to) = (from & 0xFF_FFFE, to | 1);
        let to = if to > from { to.max(from.saturating_add(0x3FFF)) } else { to };
        let saves = (has && kind.is_none() && (0x20_0000..0x40_0000).contains(&from) && to > from && to - from < 0x1_0000).then(|| Saves {
            from,
            to,
            lanes: match extra[2] & 0x18 {
                0x10 => 0xFF00,
                0x18 => 0x00FF,
                _ => 0xFFFF,
            },
        });
        let is_silent = !has && SILENT.iter().any(|n| number.get(3..).is_some_and(|number| number.strip_prefix(n).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))));
        let saves = saves.or(is_silent.then_some(Saves { from: 0x20_0000, to: 0x20_FFFF, lanes: 0xFFFF }));
        let size = saves.map_or(kind.map_or(0, |k| k.size), |s| (s.to - s.from + 1) as usize);
        let rom: Vec<u16> = data.chunks(2).map(|w| u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0xFF)])).collect();
        let len = rom.len();
        // One has its second half at 1 MB, and its header says so.
        let is_split = len == 0x4_0000 && long(0x1A4) == 0x13_FFFF;
        // A small one is seen again and again in the lower 2 MB. Above them nothing is: some look there for another cartridge.
        let whole = len.next_power_of_two().max(0x10_0000);
        let word = |i: usize| match i {
            _ if is_split => rom[i & 0x1_FFFF | i >> 2 & 0x2_0000],
            _ if len.is_power_of_two() => rom[i % len],
            _ => rom.get(i).copied().unwrap_or(0xFFFF),
        };
        let rom: Arc<[u16]> = if whole == len { rom.into() } else { (0..whole).map(word).collect() };
        let rom_there = len * 2;
        // An EEPROM is always there: at one place only if there is ROM around it.
        let saves_on = saves.is_some_and(|s| rom_there <= s.from as usize) || kind.is_some();
        Ok(Self { rom, banks: [0, 1, 2, 3, 4, 5, 6, 7], saves, saves_on, wires: kind.map(Eeprom::new), ram: vec![0xFF; size], written: false, region: region(&data[0x1F0..0x1F3]) })
    }

    pub fn reset(&mut self) {
        self.banks = [0, 1, 2, 3, 4, 5, 6, 7];
    }

    #[inline(always)]
    pub fn read(&self, at: u32) -> u16 {
        if at >= 0x20_0000 && self.saves_on
            && let Some(v) = self.read_kept(at)
        {
            return v;
        }
        let at = at as usize >> 1 & 0x1F_FFFF;
        let at = self.banks[(at / BANK) & 7] as usize * BANK + at % BANK;
        self.rom.get(at).copied().unwrap_or(0xFFFF)
    }

    /// Where in the memory with a battery an address is. Nothing but the ROM keeps it from answering everywhere above 2 MB, again and again: one game only ever uses it 30000h above the place in its header.
    fn place(&self, at: u32) -> Option<(Saves, usize)> {
        let saves = self.saves?;
        let size = saves.to - saves.from + 1;
        let is_again = size.is_power_of_two() && (self.rom.len() as u32 * 2..0x40_0000).contains(&at);
        ((saves.from..=saves.to).contains(&at) || is_again).then(|| (saves, (at.wrapping_sub(saves.from) % size) as usize))
    }

    #[cold]
    fn read_kept(&self, at: u32) -> Option<u16> {
        if let Some(wires) = &self.wires {
            let w = wires.kind.wires;
            return (at & if self.rom.get(w.read_at as usize / 2).is_some() { !1 } else { 0x38_0000 } == w.read_at).then(|| (wires.read() as u16 * 0x101) << w.out);
        }
        let (_, i) = self.place(at)?;
        Some(u16::from_be_bytes([*self.ram.get(i)?, *self.ram.get(i + 1)?]))
    }

    #[cold]
    pub fn write(&mut self, at: u32, v: u16, lanes: u16) {
        if let Some(wires) = &mut self.wires {
            let w = wires.kind.wires;
            if at & 0x38_0000 == w.write_at {
                let (mut clock, mut data) = wires.levels();
                if w.split {
                    if lanes & 0xFF00 != 0 { clock = v >> 8 >> w.clock & 1 != 0 }
                    if lanes & 0xFF != 0 { data = v >> w.data & 1 != 0 }
                } else {
                    (clock, data) = (v >> w.clock & 1 != 0, v >> w.data & 1 != 0);
                }
                self.written |= wires.write(clock, data, &mut self.ram);
            }
            return;
        }
        let Some((saves, i)) = self.place(at).filter(|_| self.saves_on) else { return };
        for (i, lane, byte) in [(i, 0xFF00, (v >> 8) as u8), (i + 1, 0xFF, v as u8)] {
            if let Some(cell) = self.ram.get_mut(i).filter(|_| lanes & saves.lanes & lane != 0) {
                self.written |= *cell != byte;
                *cell = byte;
            }
        }
    }

    /// A register of the cartridge, A130F1h to A130FFh.
    pub fn set(&mut self, at: u32, v: u8) {
        match at & 0xFF {
            0xF1 => self.saves_on = v & 1 != 0 && !self.ram.is_empty() || self.wires.is_some(),
            n @ 0xF3..=0xFF if n & 1 != 0 => self.banks[(n as usize >> 1) & 7] = v & 0x3F,
            _ => {}
        }
    }

    /// Of what is kept; empty: there is nothing.
    pub fn battery(&self) -> &[u8] {
        &self.ram
    }

    pub fn set_battery(&mut self, kept: &[u8]) -> bool {
        let fits = kept.len() == self.ram.len();
        if fits {
            self.ram.copy_from_slice(kept);
        }
        fits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 64 KB with a header, each word different.
    pub fn sample() -> Vec<u8> {
        let mut data: Vec<u8> = (0..0x8000u16).flat_map(|w| w.to_be_bytes()).collect();
        data[..8].copy_from_slice(&[0, 0xFF, 0, 0, 0, 0, 2, 0]);
        data[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        data[0x180..0x200].fill(b' ');
        data[0x1F0..0x1F3].copy_from_slice(b"E  ");
        data
    }

    #[test]
    fn all_forms_are_the_same_cartridge() {
        let data = sample();
        let mut copier = vec![0; 512];
        for block in data.chunks(0x4000) {
            copier.extend(block.iter().skip(1).step_by(2));
            copier.extend(block.iter().step_by(2));
        }
        let turned: Vec<u8> = data.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        for file in [&data, &copier, &turned] {
            let cart = Cart::new(file).ok().unwrap();
            assert!((0..0x20_0000).step_by(2).all(|at| cart.read(at) == u16::from_be_bytes([data[at as usize & 0xFFFF], data[at as usize & 0xFFFF | 1]])));
            assert_eq!(cart.region, Region::Europe);
        }
    }

    #[test]
    fn regions() {
        for (letters, is) in [(b"JUE", Region::America), (b"J  ", Region::Japan), (b"E  ", Region::Europe), (b"  E", Region::Europe), (b"4  ", Region::America), (b"8  ", Region::Europe), (b"1  ", Region::Japan), (b"F  ", Region::America), (b"\0\xFF ", Region::America)] {
            assert_eq!(region(letters), is, "{letters:?}");
        }
    }

    #[test]
    fn memory_and_banks() {
        let mut data = sample();
        data.resize(4 << 20, 0);
        (0..8).for_each(|bank| data[bank << 19 | 0x1000] = bank as u8);
        data[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3F, 0xFF]);
        let mut cart = Cart::new(&data).ok().unwrap();
        cart.write(0x20_0000, 0x1234, 0xFFFF);
        assert!(!cart.written, "the ROM is there");
        cart.set(0xA1_30F1, 1);
        cart.write(0x20_0000, 0x1234, 0xFFFF);
        assert!(cart.written && cart.read(0x20_0000) == 0xFF34 && cart.battery()[1] == 0x34);
        cart.set(0xA1_30F1, 0);
        assert_eq!(cart.read(0x20_1000) >> 8, 4);
        cart.set(0xA1_30F9, 7);
        assert_eq!(cart.read(0x20_1000) >> 8, 7);
    }

    #[test]
    fn a_small_memory_answers_everywhere_above_the_rom() {
        let mut data = sample();
        data[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x40, 0, 0x20, 0, 1, 0, 0x20, 0x0F, 0xFF]);
        let mut cart = Cart::new(&data).ok().unwrap();
        cart.write(0x23_06D0, 0x5656, 0xFF);
        assert_eq!([0x20_06D0, 0x23_06D0, 0x3F_C6D0, 0x23_06D2].map(|at| cart.read(at)), [0xFF56, 0xFF56, 0xFF56, 0xFFFF]);
        assert!(cart.written && cart.battery().len() == 0x4000 && cart.battery()[0x6D1] == 0x56);
        // Beside a larger ROM only where its header says.
        data.resize(4 << 20, 0);
        let mut cart = Cart::new(&data).ok().unwrap();
        cart.set(0xA1_30F1, 1);
        cart.write(0x23_06D0, 0x5656, 0xFF);
        assert!(!cart.written && cart.read(0x23_06D0) == 0);
    }

    #[test]
    fn a_header_may_forget_its_battery() {
        let mut data = sample();
        data[0x180..0x18E].copy_from_slice(b"GM T-50086 -00");
        let mut cart = Cart::new(&data).ok().unwrap();
        cart.write(0x20_0000, 0x1234, 0xFFFF);
        assert_eq!((cart.read(0x20_0000), cart.battery().len()), (0x1234, 0x1_0000));
        // A longer number is another one.
        data[0x180..0x18E].copy_from_slice(b"GM T-500861-00");
        assert!(Cart::new(&data).ok().unwrap().battery().is_empty());
    }

    #[test]
    fn a_header_may_be_mistaken_about_its_memory() {
        let mut data = sample();
        data[0x1B0..0x1BC].copy_from_slice(&[b'R', b'A', 0xF8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3F, 0xFF]);
        for (number, size) in [(b"GM T-50606 -00", 128), (b"GM T-50396 -01", 0x4000)] {
            data[0x180..0x18E].copy_from_slice(number);
            assert_eq!(Cart::new(&data).ok().unwrap().battery().len(), size);
        }
    }

    #[test]
    fn a_split_one_has_its_second_half_at_1_mb() {
        let mut data = sample();
        data.resize(512 << 10, 0);
        (data[0x1000], data[0x4_1000]) = (1, 2);
        data[0x1A4..0x1A8].copy_from_slice(&[0, 0x13, 0xFF, 0xFF]);
        let cart = Cart::new(&data).ok().unwrap();
        assert_eq!([0x1000, 0x10_1000].map(|at| cart.read(at) >> 8), [1, 2]);
    }

    #[test]
    fn nothing_is_above_a_small_one() {
        let cart = Cart::new(&sample()).ok().unwrap();
        assert_eq!((cart.read(0x1F_1000), cart.read(0x20_1000), cart.read(0x3F_FFFE)), (0x0800, 0xFFFF, 0xFFFF));
    }

    #[test]
    fn an_eeprom_is_there_beside_a_rom_of_any_size() {
        for size in [1, 3, 4] {
            let mut data = sample();
            data.resize(size << 20, 0x55);
            data[0x180..0x18E].copy_from_slice(b"GM T-81576 -00");
            let mut cart = Cart::new(&data).ok().unwrap();
            cart.set(0xA1_30F1, 0);
            let wires = cart.wires.as_ref().unwrap();
            assert_eq!(cart.read(0x20_0000), (wires.read() as u16 * 0x101) << wires.kind.wires.out, "{size} MB");
            assert_eq!(cart.read(0x20_0002), if size > 2 { 0x5555 } else { cart.read(0x20_0000) });
        }
    }
}
