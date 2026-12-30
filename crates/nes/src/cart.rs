//! A cartridge: its file, its memory, and which part of it is where. What the boards do that switch it is in boards.rs.

use alloc::{format, string::String, sync::Arc, vec, vec::Vec};

use crate::Region;
use crate::extra::Extra;
use crate::state::{Keep, Keeper};

/// A page is a place in the ROMs or, with this bit, in the memory; with the other one there is nothing.
const MEMORY: u32 = 1 << 31;
pub(crate) const NOTHING: u32 = 1 << 30;
const PLACE: u32 = NOTHING - 1;

const K: usize = 1024;
/// The console's own picture memory is at the beginning of `mem`: 2 KB, and 2 more that some boards bring.
const NAMES: usize = 4 * K;
/// Behind the memory of an MMC5: a page that is all one tile.
pub(crate) const FILL: usize = K;

/// What the first sixteen bytes of a file say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub mapper: u16,
    pub sub: u8,
    pub prg: usize,
    pub chr: usize,
    pub wram: usize,
    pub chr_ram: usize,
    /// Its memory stays when it is switched off.
    pub battery: bool,
    /// The two halves of the picture memory are beside each other.
    pub vertical: bool,
    pub four: bool,
    trainer: bool,
    pub region: Option<Region>,
}

/// Files that go around with a wrong number in the header: that number, the CRC-32 of what follows the header, the right one.
const WRONG: [(u16, u32, u16); 4] = [(7, 0xE62E_3382, 71), (8, 0xF058_70D5, 79), (11, 0x5CAA_3E61, 144), (65, 0xA5E8_D2CD, 1)];

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ *byte as u32, |sum: u32, _| sum >> 1 ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())))
}

impl Header {
    pub fn read(file: &[u8]) -> Result<Header, String> {
        let Some((h, _)) = file.split_first_chunk::<16>().filter(|(h, _)| h.starts_with(b"NES\x1a")) else { return Err("not a NES file".into()) };
        let new = h[7] & 0x0C == 0x08;
        let mut mapper = (h[6] >> 4) as u16;
        // Old programs wrote their names here.
        if new || h[12..].iter().all(|b| *b == 0) {
            mapper |= (h[7] & 0xF0) as u16;
        }
        let mut all = Header {
            mapper, sub: 0, prg: h[4] as usize * 16 * K, chr: h[5] as usize * 8 * K, wram: 8 * K, chr_ram: 0, battery: h[6] & 2 != 0, vertical: h[6] & 1 != 0, four: h[6] & 8 != 0,
            trainer: h[6] & 4 != 0, region: None,
        };
        if new {
            let size = |low: u8, high: u8, unit: usize| match high {
                // A power of two, for sizes that are none of so many units.
                15 if low >> 2 < 28 => (1usize << (low >> 2)) * ((low & 3) as usize * 2 + 1),
                15 => usize::MAX,
                _ => (low as usize | (high as usize) << 8) * unit,
            };
            let ram = |n: u8| if n == 0 { 0 } else { 64usize << n };
            all.mapper |= (h[8] as u16 & 15) << 8;
            all.sub = h[8] >> 4;
            all.prg = size(h[4], h[9] & 15, 16 * K);
            all.chr = size(h[5], h[9] >> 4, 8 * K);
            all.wram = ram(h[10] & 15) + ram(h[10] >> 4);
            all.chr_ram = ram(h[11] & 15) + ram(h[11] >> 4);
            all.region = Some([Region::Ntsc, Region::Pal, Region::Ntsc, Region::Dendy][h[12] as usize & 3]);
            if all.wram > 512 * K || all.chr_ram > 512 * K {
                return Err("damaged: more memory than there ever was".into());
            }
        } else {
            all.region = (h[9] & 1 != 0 && h[12..].iter().all(|b| *b == 0)).then_some(Region::Pal);
            // It isn't said: as much as games with this board can have.
            all.wram = match mapper { 1 => 32 * K, 5 => 64 * K, _ => 8 * K };
            all.chr_ram = match mapper { _ if all.chr > 0 => 0, 13 => 16 * K, 28 | 30 => 32 * K, _ => 8 * K };
        }
        match mapper {
            119 => all.chr_ram = all.chr_ram.max(8 * K),
            _ if all.chr == 0 && all.chr_ram == 0 => all.chr_ram = 8 * K,
            _ => {}
        }
        if WRONG.iter().any(|w| w.0 == mapper) {
            let sum = crc32(&file[16..]);
            if let Some(wrong) = WRONG.iter().find(|w| w.0 == mapper && w.1 == sum) {
                all.mapper = wrong.2;
            }
        }
        // More than the plain board can have: it is one that switches, the simplest that does.
        match all.mapper {
            0 if all.chr > 8 * K => all.mapper = 3,
            0 if all.prg > 32 * K => all.mapper = 2,
            _ => {}
        }
        if all.prg == 0 {
            return Err("damaged: no program in it".into());
        }
        Ok(all)
    }
}

#[derive(Clone)]
pub struct Cart {
    /// Program and pictures, one behind the other. Whole pages.
    rom: Arc<[u8]>,
    prg: usize,
    chr: usize,
    /// All that can be written: picture memory, that of the programs, that for patterns, and at the end what the board has itself.
    pub(crate) mem: Vec<u8>,
    wram: usize,
    chr_ram: usize,
    pub header: Header,

    /// 8 KB each from 0x6000 on.
    cpu: [u32; 5],
    /// 1 KB each, for the tiles and for the sprites: they differ only with an MMC5.
    tiles: [u32; 8],
    sprites: [u32; 8],
    names: [u32; 4],

    // What boards.rs needs, in the words of the boards.
    pub(crate) r: [u8; 48],
    pub(crate) count: u32,
    pub(crate) latch: u32,
    pub(crate) scale: i32,
    pub(crate) reload: bool,
    pub(crate) enabled: bool,
    /// The interrupt line.
    pub irq: bool,
    /// The cycle up to which its counter has run.
    pub(crate) clock: u64,
    /// The line A12 of the picture unit, and since which dot it is down.
    a12: bool,
    down_at: u64,
    /// Of an MMC5: the line of the picture, and what the tile that is being fetched brings with it.
    pub(crate) line: u16,
    pub(crate) in_picture: bool,
    pub(crate) more: u8,
    pub extra: Extra,
    /// Something was written to its memory.
    pub written: bool,

    // What the picture unit has to tell it, by its board.
    /// Every change of A12.
    pub watches: bool,
    /// Every pattern that was fetched.
    pub latches: bool,
    /// The beginning of every line.
    pub lines: bool,
    /// Its registers are also where memory usually is.
    pub(crate) low_registers: bool,
    /// The patterns of tiles come with an attribute of their own.
    pub(crate) own_attributes: bool,
}

impl Keep for Cart {
    fn keep(&mut self, k: &mut Keeper) {
        let Self {
            rom: _, prg: _, chr: _, mem, wram: _, chr_ram: _, header: _, cpu: _, tiles: _, sprites: _, names: _, r, count, latch, scale, reload, enabled, irq, clock, a12, down_at, line,
            in_picture, more, extra, written: _, watches: _, latches: _, lines: _, low_registers: _, own_attributes: _,
        } = self;
        k.bytes(mem);
        k.bytes(r);
        macro_rules! all { ($($f:ident)*) => { $($f.keep(k);)* } }
        all!(count latch scale reload enabled irq clock a12 down_at line in_picture more extra);
        k.refuse_if(*clock > 1 << 60 || scale.unsigned_abs() > 1 << 16);
        self.map();
    }
}

impl Cart {
    pub fn new(file: &[u8]) -> Result<Cart, String> {
        let mut header = Header::read(file)?;
        if !crate::boards::is_known(header.mapper) {
            return Err(format!("a cartridge of a kind that isn't known here: mapper {}", header.mapper));
        }
        let mut from = 16usize;
        let trainer = header.trainer.then(|| file.get(16..16 + 512)).flatten();
        if header.trainer {
            from += 512;
        }
        // Some headers promise more patterns than there are: what is there counts, if it is as much as a chip can have.
        let rest = file.len().saturating_sub(from.saturating_add(header.prg));
        if rest < header.chr && rest >= 8 * K && rest.is_power_of_two() {
            header.chr = rest;
        }
        let whole = header.prg.checked_add(header.chr).and_then(|n| n.checked_add(from)).filter(|n| *n <= file.len());
        let Some(whole) = whole else { return Err("the file is cut off".into()) };
        let (prg, chr) = file[from..whole].split_at(header.prg);
        // Smaller ones are there more than once.
        let mut rom = prg.to_vec();
        while !rom.len().is_multiple_of(8 * K) {
            rom.push(prg[rom.len() % prg.len()]);
        }
        let prg = rom.len();
        rom.extend(chr);
        while !(rom.len() - prg).is_multiple_of(8 * K) {
            rom.push(0);
        }
        let chr = rom.len() - prg;
        let (wram, chr_ram) = (header.wram.next_multiple_of(8 * K), header.chr_ram.next_multiple_of(8 * K));
        let own = if header.mapper == 5 { 2 * K } else { 0 };
        let mut cart = Cart {
            rom: rom.into(), prg, chr, mem: vec![0; NAMES + wram + chr_ram + own], wram, chr_ram, cpu: [NOTHING; 5], tiles: [NOTHING; 8], sprites: [NOTHING; 8], names: [0; 4], r: [0; 48],
            count: 0, latch: 0, scale: 0, reload: false, enabled: false, irq: false, clock: 0, a12: false, down_at: 0, line: 0, in_picture: false, more: 0, extra: Extra::new(header.mapper),
            written: false, watches: false, latches: false, lines: false, low_registers: false, own_attributes: false, header,
        };
        if let Some(trainer) = trainer && wram >= 0x1200 {
            cart.mem[NAMES + 0x1000..NAMES + 0x1200].copy_from_slice(trainer);
        }
        cart.begin();
        cart.map();
        Ok(cart)
    }

    /// What stays when it is switched off. Empty: nothing.
    pub fn battery(&self) -> &[u8] {
        if self.header.battery { &self.mem[NAMES..NAMES + self.wram] } else { &[] }
    }

    /// False: it doesn't fit.
    pub fn set_battery(&mut self, data: &[u8]) -> bool {
        let fits = self.header.battery && data.len() == self.wram;
        if fits {
            self.mem[NAMES..NAMES + data.len()].copy_from_slice(data);
        }
        fits
    }

    pub(crate) fn has_patterns_in_rom(&self) -> bool {
        self.chr > 0
    }

    /// Of 8 KB each.
    pub(crate) fn programs(&self) -> usize {
        self.prg / (8 * K)
    }

    pub(crate) fn wram_size(&self) -> usize {
        self.wram
    }

    /// Where the board's own memory begins in `mem`.
    pub(crate) fn own(&self) -> usize {
        NAMES + self.wram + self.chr_ram
    }

    // Pages. Banks beyond the end begin again.

    /// 8 KB of the program at 0x6000 + 0x2000 * `slot`; negative banks from the end.
    pub(crate) fn prg8(&mut self, slot: usize, bank: i32) {
        self.cpu[slot] = (bank.rem_euclid(self.programs() as i32) as usize * 8 * K) as u32;
    }

    /// 16 KB at 0x8000 or 0xC000.
    pub(crate) fn prg16(&mut self, slot: usize, bank: i32) {
        self.prg8(1 + 2 * slot, bank * 2);
        self.prg8(2 + 2 * slot, bank * 2 + 1);
    }

    pub(crate) fn prg32(&mut self, bank: i32) {
        self.prg16(0, bank * 2);
        self.prg16(1, bank * 2 + 1);
    }

    /// 8 KB of the memory in the place of a program.
    pub(crate) fn wram8(&mut self, slot: usize, bank: usize) {
        self.cpu[slot] = if self.wram == 0 { NOTHING } else { MEMORY | (NAMES + bank * 8 * K % self.wram) as u32 };
    }

    pub(crate) fn no_program(&mut self, slot: usize) {
        self.cpu[slot] = NOTHING;
    }

    fn chr_page(&self, bank: i32) -> u32 {
        if self.chr > 0 { (self.prg + bank.rem_euclid((self.chr / K) as i32) as usize * K) as u32 } else { self.chr_ram_page(bank) }
    }

    pub(crate) fn chr_ram_page(&self, bank: i32) -> u32 {
        if self.chr_ram == 0 { NOTHING } else { MEMORY | (NAMES + self.wram + bank.rem_euclid((self.chr_ram / K) as i32) as usize * K) as u32 }
    }

    pub(crate) fn chr1(&mut self, slot: usize, bank: i32) {
        self.tiles[slot] = self.chr_page(bank);
    }

    pub(crate) fn chr2(&mut self, slot: usize, bank: i32) {
        (0..2).for_each(|i| self.chr1(slot * 2 + i, bank * 2 + i as i32));
    }

    pub(crate) fn chr4(&mut self, slot: usize, bank: i32) {
        (0..4).for_each(|i| self.chr1(slot * 4 + i, bank * 4 + i as i32));
    }

    pub(crate) fn chr8(&mut self, bank: i32) {
        (0..8).for_each(|i| self.chr1(i, bank * 8 + i as i32));
    }

    pub(crate) fn chr_ram1(&mut self, slot: usize, bank: i32) {
        self.tiles[slot] = self.chr_ram_page(bank);
    }

    /// For the sprites only, with a board that tells them apart.
    pub(crate) fn sprites1(&mut self, slot: usize, bank: i32) {
        self.sprites[slot] = self.chr_page(bank);
    }

    /// Which of the pages of picture memory are in the four places.
    pub(crate) fn names(&mut self, pages: [u8; 4]) {
        self.names = pages.map(|p| MEMORY | (p as usize * K) as u32);
    }

    pub(crate) fn names_from_page(&mut self, slot: usize, page: u8) {
        self.names[slot] = MEMORY | (page as usize * K) as u32;
    }

    /// Patterns from the console's picture memory.
    pub(crate) fn tiles_from_page(&mut self, slot: usize, page: u8) {
        self.tiles[slot] = MEMORY | (page as usize * K) as u32;
    }

    pub(crate) fn names_from_chr(&mut self, slot: usize, bank: i32) {
        self.names[slot] = self.chr_page(bank);
    }

    pub(crate) fn names_from_own(&mut self, slot: usize, at: usize) {
        self.names[slot] = MEMORY | (self.own() + at) as u32;
    }

    pub(crate) fn vertical(&mut self, is: bool) {
        self.names(if is { [0, 1, 0, 1] } else { [0, 0, 1, 1] });
    }

    pub(crate) fn single(&mut self, page: u8) {
        self.names([page & 1; 4]);
    }

    /// As it is soldered.
    pub(crate) fn soldered(&mut self) {
        if self.header.four { self.names([0, 1, 2, 3]) } else { self.vertical(self.header.vertical) }
    }

    // The processor's side.

    #[inline(always)]
    fn get(&self, page: u32, low: usize) -> u8 {
        let at = (page & PLACE) as usize + low;
        let from: &[u8] = if page & MEMORY != 0 { &self.mem } else { &self.rom };
        from.get(at).copied().unwrap_or(0)
    }

    /// From 0x6000 on. `None`: nobody answers.
    #[inline(always)]
    pub fn read(&self, address: u16) -> Option<u8> {
        let page = self.cpu[(address as usize >> 13) - 3];
        (page & NOTHING == 0).then(|| self.get(page, address as usize & 0x1FFF))
    }

    /// Only of memory; false: there is none, it is for the board.
    #[inline(always)]
    pub fn store(&mut self, address: u16, value: u8) -> bool {
        let page = self.cpu[(address as usize >> 13) - 3];
        if page & (MEMORY | NOTHING) != MEMORY || address < 0x8000 && self.low_registers {
            return false;
        }
        let at = (page & PLACE) as usize + (address as usize & 0x1FFF);
        if let Some(to) = self.mem.get_mut(at) {
            *to = value;
            self.written = true;
        }
        true
    }

    // The picture's side.

    #[inline(always)]
    pub fn tile(&mut self, v: u16) -> u8 {
        if self.own_attributes {
            self.more = self.mem[self.own() + (v as usize & 0x3FF)];
        }
        self.get(self.names[v as usize >> 10 & 3], v as usize & 0x3FF)
    }

    #[inline(always)]
    pub fn attributes(&self, at: u16) -> u8 {
        if self.own_attributes { (self.more >> 6) * 0x55 } else { self.get(self.names[at as usize >> 10 & 3], at as usize & 0x3FF) }
    }

    #[inline(always)]
    fn page_of_tile(&self, at: u16) -> u32 {
        if self.own_attributes {
            let bank = (self.more as i32 & 0x3F | (self.r[crate::boards::UPPER] as i32 & 3) << 6) * 4;
            return self.chr_page(bank + (at as i32 >> 10 & 3));
        }
        self.tiles[at as usize >> 10 & 7]
    }

    pub fn pattern(&self, at: u16) -> u8 {
        self.get(self.page_of_tile(at), at as usize & 0x3FF)
    }

    #[inline(always)]
    fn both(&self, page: u32, at: u16) -> (u8, u8) {
        (self.get(page, at as usize & 0x3F7), self.get(page, at as usize & 0x3F7 | 8))
    }

    /// Both bytes of one line of a pattern.
    #[inline(always)]
    pub fn planes(&self, at: u16) -> (u8, u8) {
        self.both(self.page_of_tile(at), at)
    }

    fn page_of_sprite(&self, at: u16) -> u32 {
        if self.lines { self.sprites[at as usize >> 10 & 7] } else { self.tiles[at as usize >> 10 & 7] }
    }

    pub fn sprite_pattern(&self, at: u16) -> u8 {
        self.get(self.page_of_sprite(at), at as usize & 0x3FF)
    }

    pub fn sprite_planes(&self, at: u16) -> (u8, u8) {
        self.both(self.page_of_sprite(at), at)
    }

    /// The processor reads through the picture unit.
    pub fn ppu_read(&self, at: u16) -> u8 {
        if at < 0x2000 { self.get(self.tiles[at as usize >> 10], at as usize & 0x3FF) } else { self.get(self.names[at as usize >> 10 & 3], at as usize & 0x3FF) }
    }

    pub fn ppu_write(&mut self, at: u16, value: u8) {
        let page = if at < 0x2000 { self.tiles[at as usize >> 10] } else { self.names[at as usize >> 10 & 3] };
        if page & MEMORY != 0
            && let Some(to) = self.mem.get_mut((page & PLACE) as usize + (at as usize & 0x3FF))
        {
            *to = value;
        }
    }

    /// Dots that A12 has to be down before a board takes notice when it goes up.
    const LONG: u64 = 10;

    pub fn is_long_down(&self, at: u64) -> bool {
        !self.a12 && at.saturating_sub(self.down_at) >= Self::LONG
    }

    #[inline(always)]
    pub fn a12(&mut self, up: bool, at: u64) {
        if up == self.a12 {
            return;
        }
        if up {
            if self.watches && self.is_long_down(at) {
                self.rise();
            }
        } else {
            self.down_at = at;
        }
        self.a12 = up;
    }
}
