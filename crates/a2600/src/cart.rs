//! What is in a cartridge. The console shows it 4 KB and no line to write with: whoever had more ROM, or memory, changed between parts of it when
//! certain addresses came by. Nothing in a file says which way it is, so it is found out by what the program does.

use alloc::{format, string::String, sync::Arc, vec::Vec};

use crate::dpc::Dpc;
use crate::state::{Keep, Keeper};

/// The largest that is known.
pub const LARGEST: usize = 512 << 10;

/// How the parts are changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 2 or 4 KB, which are always there.
    Plain,
    /// Parts of 4 KB. Each has an address from the first one on.
    Parts { first: u16 },
    /// Parts of 4 KB one after the other, with each touch of 1FF0.
    F0,
    /// Activision: by what the processor reads or writes after the stack's address 1FE.
    Fe,
    /// Parker Brothers: four windows of 1 KB, the last one is always the same.
    E0,
    /// M Network: a window of 2 KB for ROM or 1 KB memory, one of 256 bytes of more memory, the rest is always the same.
    E7,
    /// Tigervision: a window of 2 KB, by what is written to 3F. With memory it is 3E, by which that is chosen.
    T3f,
    T3e,
    /// UA Limited, at addresses of the console itself; the other one is turned round, as in Brazil.
    Ua { turned: bool },
    /// Commavid: 1 KB memory below 2 KB ROM.
    Cv,
    /// Parts at 800 and 840.
    Econobank,
    /// With a chip of its own, DPC.
    Dpc,
}

/// Memory in front of the ROM: as much to write to, and behind that the same to read.
const SUPERCHIP: usize = 128;
const CBS: usize = 256;

#[derive(Clone)]
pub struct Cart {
    rom: Arc<[u8]>,
    pub kind: Kind,
    /// Which part is in each of the windows.
    pub parts: [u16; 4],
    /// Memory for E7's first window and 3E's is in its place.
    is_memory: bool,
    /// The last address was the one that is waited for.
    was_there: bool,
    pub ram: Vec<u8>,
    dpc: Dpc,
}

impl Keep for Cart {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { rom: _, kind: _, parts, is_memory, was_there, ram, dpc } = self;
        parts.keep(k);
        is_memory.keep(k);
        was_there.keep(k);
        k.bytes(ram);
        if self.kind == Kind::Dpc {
            dpc.keep(k);
        }
    }
}

/// How often an instruction with a whole address touches one that `is` of interest.
fn touches(rom: &[u8], is: impl Fn(u8, u16) -> bool) -> usize {
    const WHOLE: [u8; 16] = [0x0C, 0x0D, 0x2C, 0x2D, 0x4D, 0x6D, 0x8C, 0x8D, 0x8E, 0xAC, 0xAD, 0xAE, 0xCC, 0xCD, 0xEC, 0xED];
    rom.windows(3).filter(|w| WHOLE.contains(&w[0]) && is(w[0], u16::from_le_bytes([w[1], w[2]]))).count()
}

fn has(rom: &[u8], what: &[u8]) -> bool {
    rom.windows(what.len()).any(|w| w == what)
}

/// An address of the cartridge, whichever of its mirrors a program uses.
fn is_in(at: u16, from: u16, to: u16) -> bool {
    at & 0x1000 != 0 && (from..=to).contains(&(at & 0x1FFF))
}

/// Where memory is there is nothing in the ROM: in each part twice the same.
fn has_memory(rom: &[u8], size: usize) -> bool {
    rom.chunks(0x1000).all(|part| part.len() >= 2 * size && part[..size] == part[size..2 * size])
}

fn is_3f(rom: &[u8]) -> bool {
    has_twice(rom, &[0x85, 0x3F])
}

fn has_twice(rom: &[u8], what: &[u8; 2]) -> bool {
    rom.windows(2).filter(|w| w == what).count() > 1
}

fn is_3e(rom: &[u8]) -> bool {
    // The part of its memory is chosen with 0 at the beginning.
    has(rom, &[0x85, 0x3E, 0xA9, 0x00]) || has(rom, &[0xA9, 0x00, 0x85, 0x3E]) && has(rom, &[0x85, 0x3F])
}

/// How often it goes to its parts as Parker Brothers' do.
fn of_e0(rom: &[u8]) -> usize {
    touches(rom, |_, at| is_in(at, 0x1FE0, 0x1FF7))
}

fn of_e7(rom: &[u8]) -> usize {
    touches(rom, |_, at| is_in(at, 0x1FE0, 0x1FEB))
}

/// How often it goes to parts in the usual way, by the last addresses.
fn usual(rom: &[u8], first: u16) -> usize {
    touches(rom, |_, at| is_in(at, first, 0x1FFB))
}

fn is_ua(rom: &[u8]) -> Option<Kind> {
    (touches(rom, |_, at| at == 0x240 || at == 0x2C0) > 0 && touches(rom, |_, at| at == 0x220 || at == 0x2A0) > 0 && touches(rom, |_, at| is_in(at, 0x1FF8, 0x1FF9)) == 0)
        .then_some(Kind::Ua { turned: touches(rom, |_, at| at == 0x2C0) > 0 })
}

/// Calls from one half to the other, which are the way: one is at Dxxx, the other at Fxxx.
fn is_fe(rom: &[u8]) -> bool {
    let calls = |high: u8| rom.windows(3).filter(|w| w[0] == 0x20 && w[2] & 0xF0 == high).count();
    calls(0xD0) > 3 && calls(0xF0) > 3 && touches(rom, |_, at| is_in(at, 0x1FF8, 0x1FF9)) == 0
}

fn is_cv(rom: &[u8]) -> bool {
    // It clears its memory: STA F3FF,X or STA F400,Y.
    has(rom, &[0x9D, 0xFF, 0xF3]) || has(rom, &[0x99, 0x00, 0xF4])
}

/// One that a cartridge may be: the kind, how much memory there is in front of its ROM, and the part that it begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    kind: Kind,
    memory: usize,
    start: u16,
}

impl Way {
    pub fn kind(&self) -> Kind {
        self.kind
    }
}

/// Where the program of a part begins is in its last bytes: in the cartridge, or it can't be the first part.
fn can_start(rom: &[u8], part: usize) -> bool {
    rom.get(part * 0x1000 + 0xFFD).is_some_and(|high| high & 0x10 != 0)
}

/// What it may be, the likeliest first: bytes of a picture look like instructions now and then, so only a trial says which one it is. Or the name of
/// one that can't be used.
pub fn ways(rom: &[u8]) -> Result<Vec<Way>, String> {
    match rom.len() {
        0 => return Err("the file is empty".into()),
        1..256 => return Err("this is no cartridge of an Atari 2600: it is too small".into()),
        n if n > LARGEST => return Err("this is no cartridge of an Atari 2600: it is too large".into()),
        _ => {}
    }
    let say = |name: &[u8; 4]| rom.len() >= 8 && has(&rom[rom.len() - 8..], name);
    if rom.len().is_multiple_of(8448) || rom.len() == 6144 {
        return Err("games from cassette (Supercharger) aren't supported".into());
    }
    if has_times(rom, b"DPC+", 2) {
        return Err("cartridges with a processor (DPC+) aren't supported".into());
    }
    if has_times(rom, b"CDF", 3) || has(rom, b"PLUSCDFJ") {
        return Err("cartridges with a processor (CDF) aren't supported".into());
    }
    let mut all: Vec<Way> = Vec::new();
    let mut add = |kind, memory, start| {
        let way = Way { kind, memory, start };
        if !all.contains(&way) {
            all.push(way);
        }
    };
    // Real ones begin with any part, and most programs are ready for that. Some aren't.
    let parts = |first, memory, add: &mut dyn FnMut(Kind, usize, u16)| {
        let count = rom.len() / 0x1000;
        let good = |part: &usize| can_start(rom, *part);
        let mut which: Vec<usize> = [0, count - 1].into_iter().filter(good).collect();
        if which.is_empty() {
            which.push((0..count).find(good).unwrap_or(0));
        }
        which.into_iter().for_each(|start| add(Kind::Parts { first }, memory, start as u16));
    };
    match rom.len() {
        // Smaller than 2 KB: there is the same several times.
        ..=0x1000 => add(if is_cv(rom) { Kind::Cv } else { Kind::Plain }, 0, 0),
        0x1001..=0x2000 => {
            let usual = usual(rom, 0x1FF8);
            if has_memory(rom, SUPERCHIP) {
                parts(0x1FF8, SUPERCHIP, &mut add);
            }
            if of_e0(rom) > usual && of_e0(rom) > 3 {
                add(Kind::E0, 0, 0);
            }
            if is_3e(rom) {
                add(Kind::T3e, 0, 0);
            }
            if is_3f(rom) && usual == 0 {
                add(Kind::T3f, 0, 0);
            }
            if let Some(ua) = is_ua(rom) {
                add(ua, 0, 0);
            }
            if touches(rom, |_, at| at == 0x0840) > 1 && touches(rom, |_, at| at == 0x0800) > 1 {
                add(Kind::Econobank, 0, 0);
            }
            if is_fe(rom) {
                add(Kind::Fe, 0, 0);
            }
            parts(0x1FF8, 0, &mut add);
            [Kind::E0, Kind::Fe, Kind::T3f].into_iter().for_each(|kind| add(kind, 0, 0));
        }
        // Its program begins in the last part.
        0x2800..=0x2900 => add(Kind::Dpc, 0, 1),
        0x3000 => {
            add(Kind::Parts { first: 0x1FF8 }, CBS, 2);
            add(Kind::E7, 0, 0);
        }
        0x4000 => {
            if has_memory(rom, SUPERCHIP) {
                parts(0x1FF6, SUPERCHIP, &mut add);
            }
            if of_e7(rom) > usual(rom, 0x1FF6) {
                add(Kind::E7, 0, 0);
            }
            if is_3e(rom) {
                add(Kind::T3e, 0, 0);
            }
            if is_3f(rom) && usual(rom, 0x1FF6) == 0 {
                add(Kind::T3f, 0, 0);
            }
            parts(0x1FF6, 0, &mut add);
            [Kind::E7, Kind::T3f].into_iter().for_each(|kind| add(kind, 0, 0));
        }
        0x8000 => {
            if has_memory(rom, SUPERCHIP) {
                parts(0x1FF4, SUPERCHIP, &mut add);
            }
            if is_3e(rom) {
                add(Kind::T3e, 0, 0);
            }
            if is_3f(rom) && usual(rom, 0x1FF4) == 0 {
                add(Kind::T3f, 0, 0);
            }
            parts(0x1FF4, 0, &mut add);
            add(Kind::T3f, 0, 0);
        }
        // These say what they are.
        0x1_0000 if say(b"EFEF") => parts(0x1FE0, 0, &mut add),
        0x1_0000 if say(b"EFSC") => parts(0x1FE0, SUPERCHIP, &mut add),
        // Each part has the way to the next one, and the program adds up all of them before it shows anything: too long for a trial.
        0x1_0000 if rom.chunks(0x1000).all(|part| touches(part, |_, at| at & 0x1FFF == 0x1FF0) > 0) => add(Kind::F0, 0, 0),
        0x1_0000 => {
            if is_3e(rom) {
                add(Kind::T3e, 0, 0);
            }
            if is_3f(rom) {
                add(Kind::T3f, 0, 0);
            }
            if has_memory(rom, SUPERCHIP) {
                parts(0x1FE0, SUPERCHIP, &mut add);
            }
            parts(0x1FE0, 0, &mut add);
        }
        0x2_0000 if say(b"DFDF") => parts(0x1FC0, 0, &mut add),
        0x2_0000 if say(b"DFSC") => parts(0x1FC0, SUPERCHIP, &mut add),
        0x4_0000 if say(b"BFBF") => parts(0x1F80, 0, &mut add),
        0x4_0000 if say(b"BFSC") => parts(0x1F80, SUPERCHIP, &mut add),
        0x2_0000 | 0x4_0000 | 0x8_0000 if is_3e(rom) => add(Kind::T3e, 0, 0),
        0x2_0000 | 0x4_0000 | 0x8_0000 if is_3f(rom) => add(Kind::T3f, 0, 0),
        _ => return Err("this kind of cartridge isn't supported".into()),
    }
    Ok(all)
}

fn has_times(rom: &[u8], what: &[u8], times: usize) -> bool {
    rom.windows(what.len()).filter(|w| *w == what).count() >= times
}

impl Cart {
    /// Of a file for which there are `ways`.
    pub fn new(file: &[u8], way: Way) -> Self {
        let Way { kind, memory, start } = way;
        let mut rom = file.to_vec();
        // The same several times up to a whole part.
        let least = if kind == Kind::Cv { 0x800 } else { 0x1000 };
        while rom.len() < least {
            let more = rom.len().min(least - rom.len());
            rom.extend_from_within(..more);
        }
        let ram = match kind {
            Kind::E7 => 0x800,
            Kind::Cv => 0x400,
            Kind::T3e => 0x8000,
            _ => memory,
        };
        if kind == Kind::Cv && rom.len() > 0x800 {
            // In such files the memory is in front, with what was in it.
            rom.drain(..rom.len() - 0x800);
        }
        let mut cart = Self { rom: rom.into(), kind, parts: [start; 4], is_memory: false, was_there: false, ram: alloc::vec![0; ram], dpc: Dpc::default() };
        if kind == Kind::E0 {
            cart.parts = [4, 5, 6, 7];
        }
        cart
    }

    /// For people: what is in it.
    pub fn name(&self) -> String {
        let memory = match (self.kind, self.ram.len()) {
            (Kind::Parts { .. }, SUPERCHIP) => "SC",
            _ => "",
        };
        let size = self.rom.len() >> 10;
        let name = match self.kind {
            Kind::Plain | Kind::Cv if size < 4 => "2k",
            Kind::Plain => "4k",
            Kind::Parts { .. } if self.ram.len() == CBS => "fa",
            Kind::Parts { first } => match first { 0x1FF8 => "f8", 0x1FF6 => "f6", 0x1FF4 => "f4", 0x1FE0 => "ef", 0x1FC0 => "df", _ => "bf" },
            Kind::F0 => "f0",
            Kind::Fe => "fe",
            Kind::E0 => "e0",
            Kind::E7 => "e7",
            Kind::T3f => "3f",
            Kind::T3e => "3e",
            Kind::Ua { .. } => "ua",
            Kind::Cv => "cv",
            Kind::Econobank => "0840",
            Kind::Dpc => "dpc",
        };
        match self.kind {
            Kind::Cv => "cv".into(),
            _ => format!("{name}{}", memory.to_lowercase()),
        }
    }

    #[inline(always)]
    fn byte(&self, at: usize) -> u8 {
        self.rom[at % self.rom.len()]
    }

    /// Where in its memory this address is, and whether that is the half to write to.
    #[inline(always)]
    fn memory(&self, at: u16) -> Option<(usize, bool)> {
        let at = at as usize & 0xFFF;
        match self.kind {
            Kind::Parts { .. } if at < 2 * self.ram.len() => Some((at % self.ram.len(), at < self.ram.len())),
            // To read is below here.
            Kind::Cv if at < 0x800 => Some((at & 0x3FF, at >= 0x400)),
            Kind::T3e if self.is_memory && at < 0x800 => Some((self.parts[1] as usize * 0x400 % self.ram.len() + (at & 0x3FF), at >= 0x400)),
            Kind::E7 if at < 0x800 && self.parts[0] == 7 => Some((0x400 + (at & 0x3FF), at < 0x400)),
            Kind::E7 if (0x800..0xA00).contains(&at) => Some((self.parts[1] as usize * 0x100 + (at & 0xFF), at < 0x900)),
            _ => None,
        }
    }

    /// Of the ROM, whatever else there is.
    fn in_rom(&self, at: u16) -> u8 {
        let at = at as usize & 0xFFF;
        let last = self.rom.len().saturating_sub(0x800);
        let part = |i: usize| self.parts[i] as usize;
        match self.kind {
            Kind::E0 => self.byte(if at < 0xC00 { part(at >> 10) } else { 7 } * 0x400 + (at & 0x3FF)),
            Kind::E7 if at < 0x800 => self.byte((part(0) % (self.rom.len() / 0x800)) * 0x800 + at),
            Kind::E7 | Kind::T3f | Kind::T3e if at >= 0x800 => self.byte(last + (at & 0x7FF)),
            Kind::T3f | Kind::T3e => self.byte(part(0) * 0x800 + at),
            Kind::Cv => self.byte(at & 0x7FF),
            _ => self.byte(part(0) * 0x1000 + at),
        }
    }

    /// Without doing anything.
    pub fn peek(&self, at: u16) -> u8 {
        match self.memory(at) {
            Some((at, _)) => self.ram[at],
            None => self.in_rom(at),
        }
    }

    /// `bus`: what was last on the lines. To read where it is to be written puts that there.
    #[inline(always)]
    pub fn read(&mut self, at: u16, bus: u8) -> u8 {
        if self.kind == Kind::Dpc && at & 0xFFF < 0x80 {
            return self.dpc.read(at as u8, &self.rom).unwrap_or(bus);
        }
        match self.memory(at) {
            Some((at, true)) => {
                self.ram[at] = bus;
                bus
            }
            Some((at, false)) => self.ram[at],
            None => self.in_rom(at),
        }
    }

    pub fn write(&mut self, at: u16, value: u8) {
        if self.kind == Kind::Dpc && at & 0xFFF < 0x80 {
            self.dpc.write(at as u8, value);
        } else if let Some((at, true)) = self.memory(at) {
            self.ram[at] = value;
        }
    }

    /// Changes a byte of its memory from outside.
    pub fn poke(&mut self, at: u16, value: u8) {
        if let Some((at, _)) = self.memory(at) {
            self.ram[at] = value;
        }
    }

    /// Every address and what was on the lines then, after it was read or written: nothing else tells a cartridge what to do.
    #[inline(always)]
    pub fn sees(&mut self, at: u16, value: u8, is_write: bool) {
        match self.kind {
            Kind::Plain | Kind::Cv => {}
            Kind::Parts { first } => {
                let part = (at & 0x1FFF).wrapping_sub(first);
                if (part as usize) < self.rom.len() >> 12 {
                    self.parts[0] = part;
                }
            }
            _ => self.sees_more(at, value, is_write),
        }
    }

    fn sees_more(&mut self, at: u16, value: u8, is_write: bool) {
        let at = at & 0x1FFF;
        let parts = (self.rom.len() >> 11) as u16;
        match self.kind {
            Kind::Dpc => {
                if let 0x1FF8 | 0x1FF9 = at {
                    self.parts[0] = at - 0x1FF8;
                }
                self.dpc.tick();
            }
            Kind::F0 if at == 0x1FF0 => self.parts[0] = (self.parts[0] + 1) % (parts / 2),
            Kind::Fe => {
                if self.was_there {
                    self.parts[0] = (value & 0x20 == 0) as u16;
                }
                self.was_there = at == 0x1FE;
            }
            Kind::E0 => {
                if let 0x1FE0..=0x1FF7 = at {
                    self.parts[(at - 0x1FE0) as usize >> 3] = at & 7;
                }
            }
            Kind::E7 => match at {
                0x1FE0..=0x1FE7 => self.parts[0] = at & 7,
                0x1FE8..=0x1FEB => self.parts[1] = at & 3,
                _ => {}
            },
            Kind::T3f | Kind::T3e if is_write => match at {
                0x3E if self.kind == Kind::T3e => (self.parts[1], self.is_memory) = (value as u16 % 32, true),
                0x3F => (self.parts[0], self.is_memory) = (value as u16 % parts, false),
                _ => {}
            },
            Kind::Ua { turned } => match at & 0x1260 {
                0x220 => self.parts[0] = turned as u16,
                0x240 => self.parts[0] = !turned as u16,
                _ => {}
            },
            Kind::Econobank => match at & 0x1840 {
                0x800 => self.parts[0] = 0,
                0x840 => self.parts[0] = 1,
                _ => {}
            },
            _ => {}
        }
    }

    pub fn check(&self) -> bool {
        let parts = self.rom.len() >> 12;
        let most = match self.kind {
            Kind::E0 | Kind::E7 => 8,
            Kind::T3f | Kind::T3e => 2 * parts.max(16),
            _ => parts.max(1),
        };
        self.parts.iter().all(|p| (*p as usize) < most) && (self.kind != Kind::E7 || self.parts[1] < 4) && (self.kind != Kind::T3e || self.parts[1] < 32) && self.dpc.check()
    }
}
