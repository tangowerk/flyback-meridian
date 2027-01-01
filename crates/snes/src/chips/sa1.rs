//! SA-1: a second 65C816 in the cartridge, four times as fast as the console's, with 2 KB of memory of its own and everything else in the cartridge in common. Besides, it multiplies, moves
//! memory, turns pictures with their dots side by side into the console's, has a timer and reads packed data. Written from fullsnes.
//!
//! It computes whenever the console is about to touch something that both have, and otherwise some times in each line: so each sees what the other one did in the right order. Both wanting the
//! ROM at once, which slows the real one a bit, isn't here.

use alloc::boxed::Box;

use crate::cart::{Cart, Kind, Page};
use crate::cpu::{Bus, Cause, Cpu};
use crate::state::kept;

/// Flags and their switches: from the other processor, the timer, moved memory, and the one that can't be forbidden.
const OTHER: u8 = 0x80;
const TIMER: u8 = 0x40;
const MOVED: u8 = 0x20;
const ALARM: u8 = 0x10;
/// How the processor is held.
const WAIT: u8 = 0x40;
const RESET: u8 = 0x20;

const NEVER: u64 = u64::MAX;
/// Clocks of a cycle, and of a dot of its timer.
const CYCLE: u64 = 2;
const DOT: u64 = 4;

#[derive(Clone)]
pub struct Sa1 {
    cpu: Cpu,
    side: Side,
}
kept!(Sa1 { cpu side });

/// All but the processor.
#[derive(Clone)]
struct Side {
    /// How far it is, in clocks of the console.
    time: u64,
    own: Box<[u8; 2048]>,
    lines: u16,

    /// 2200 to 222F as they were written, and what is wanted from each of the two.
    regs: [u8; 48],
    for_it: u8,
    for_console: u8,
    alarmed: bool,

    timer_since: u64,
    timer_next: u64,
    /// Across and down, when somebody looked.
    seen: [u16; 2],

    moves: u8,
    picture: u8,
    from: u32,
    to: u32,
    count: u16,
    dots: [u8; 16],
    row: u8,
    /// The console takes a picture that is turned on the way.
    turns: bool,

    fine: bool,
    how: u8,
    a: u16,
    b: u16,
    result: u64,
    over: bool,

    bits: u8,
    bit: u32,

    /// For noticing that it only waits: nothing was written, and nothing read that changes by itself.
    quiet: bool,
    /// Banks of the ROM, by the upper two bits of an address below and above 0x400000.
    banks: [[u32; 4]; 2],
    /// The memory map of the console is another one.
    remap: bool,
}
kept!(Side {
    time own regs for_it for_console alarmed timer_since timer_next seen moves picture from to count dots row turns fine how a b result over bits bit;
    lines quiet banks remap
});

/// With what belongs to the cartridge.
struct Both<'a> {
    side: &'a mut Side,
    cart: &'a mut Cart,
}

fn byte(of: &mut u32, n: u16, value: u8) {
    let shift = 8 * n as u32;
    *of = *of & !(0xFF << shift) | (value as u32) << shift;
}

fn half(of: &mut u16, high: bool, value: u8) {
    *of = if high { *of & 0xFF | (value as u16) << 8 } else { *of & 0xFF00 | value as u16 };
}

impl Sa1 {
    /// `lines`: of a picture of this console.
    pub fn new(cart: &Cart, lines: u16) -> Sa1 {
        let mut regs = [0; 48];
        regs[0] = RESET;
        regs[0x20..0x24].copy_from_slice(&[0, 1, 2, 3]);
        regs[0x28] = 0xFF;
        let mut sa1 = Sa1 {
            cpu: Cpu::default(),
            side: Side {
                time: 0, own: Box::new([0; 2048]), lines, regs, for_it: 0, for_console: 0, alarmed: false, timer_since: 0, timer_next: NEVER, seen: [0; 2], moves: 0, picture: 0, from: 0, to: 0, count: 0,
                dots: [0; 16], row: 0, turns: false, fine: false, how: 0, a: 0, b: 0, result: 0, over: false, bits: 0, bit: 0, quiet: false, banks: [[0; 4]; 2], remap: false,
            },
        };
        sa1.side.map(cart);
        sa1
    }

    pub fn reset(&mut self, cart: &Cart) {
        let (time, own, lines) = (self.side.time, self.side.own.clone(), self.side.lines);
        *self = Sa1::new(cart, lines);
        (self.side.time, self.side.own, self.side.timer_since) = (time, own, time);
    }

    /// After a state was loaded.
    pub fn settle(&mut self, cart: &Cart) {
        self.side.map(cart);
        self.side.remap = false;
    }

    /// Whether it wants something from the console.
    pub fn calls(&self) -> bool {
        self.side.for_console & self.side.regs[1] & (OTHER | MOVED) != 0
    }

    pub fn wants_map(&mut self) -> bool {
        core::mem::take(&mut self.side.remap)
    }

    /// Up to a clock of the console.
    pub fn run(&mut self, until: u64, cart: &mut Cart) {
        if self.side.time >= until {
            return;
        }
        if until - self.side.time > 10_000_000 {
            self.side.time = until - 10_000_000;
        }
        let mut bus = Both { side: &mut self.side, cart };
        let cpu = &mut self.cpu;
        // Where it went back to last, as it was then, and how often it went back to other places.
        let (mut then, mut others) = (None::<Cpu>, 0);
        while bus.side.time < until {
            if bus.side.timer_next <= bus.side.time {
                bus.side.for_it |= TIMER;
                bus.side.plan_timer();
            }
            let wanted = bus.side.for_it & bus.side.regs[0x0A];
            let alarm = wanted & ALARM != 0 && !bus.side.alarmed;
            let held = bus.side.regs[0] & (WAIT | RESET) != 0;
            if held || cpu.stopped || cpu.waits && !alarm && wanted & !ALARM & 0xF0 == 0 {
                // Until something happens that it can hear of.
                bus.side.time = until.min(bus.side.timer_next).max(bus.side.time + CYCLE);
                continue;
            }
            cpu.waits = false;
            if alarm || wanted & !ALARM & 0xF0 != 0 && !cpu.i_then {
                cpu.interrupt(&mut bus, if alarm { Cause::Nmi } else { Cause::Irq });
                bus.side.alarmed |= alarm;
                // Its vectors aren't in the ROM.
                cpu.pc = bus.side.word(if alarm { 5 } else { 7 });
                then = None;
                continue;
            }
            let before = cpu.pc;
            cpu.step(&mut bus);
            if cpu.pc <= before {
                match &then {
                    Some(t) if t == cpu => {
                        if bus.side.quiet {
                            bus.side.time = until.min(bus.side.timer_next).max(bus.side.time);
                        }
                        bus.side.quiet = true;
                    }
                    Some(t) if t.pc != cpu.pc && others < 8 => others += 1,
                    _ => (then, others, bus.side.quiet) = (Some(cpu.clone()), 0, true),
                }
            }
        }
    }

    // What the console sees. It is up to date then.

    pub fn read(&mut self, at: u16) -> Option<u8> {
        let side = &self.side;
        match at {
            0x2300 => Some(side.for_console & (OTHER | MOVED) | side.regs[9] & 0x5F),
            0x230E => Some(1),
            0x3000..=0x37FF => Some(side.own[at as usize & 0x7FF]),
            _ => None,
        }
    }

    pub fn write(&mut self, at: u16, value: u8, cart: &mut Cart) {
        let side = &mut self.side;
        match at {
            0x2200 => {
                let was = core::mem::replace(&mut side.regs[0], value);
                side.for_it |= value & (OTHER | ALARM);
                if value & ALARM != 0 {
                    side.alarmed = false;
                }
                if was & !value & RESET != 0 {
                    let mut bus = Both { side, cart };
                    self.cpu.reset(&mut bus);
                    self.cpu.pc = bus.side.word(3);
                }
            }
            0x2202 => {
                side.regs[2] = value;
                side.for_console &= !(value & (OTHER | MOVED));
            }
            0x2201 | 0x2203..=0x2208 | 0x2226 | 0x2228 | 0x2229 => side.regs[at as usize & 63] = value,
            0x2220..=0x2224 => {
                side.regs[at as usize & 63] = value;
                side.map(cart);
            }
            0x2231..=0x2237 => Both { side, cart }.describe(at, value),
            0x3000..=0x37FF if side.regs[0x29] >> (at >> 8 & 7) & 1 != 0 => side.own[at as usize & 0x7FF] = value,
            _ => {}
        }
    }

    /// The memory that both have, from the side of the console; `moving`: without its processor.
    pub fn look(&self, at: u32, moving: bool, cart: &Cart) -> u8 {
        if self.side.turns && moving {
            return self.side.turned(at, &cart.ram);
        }
        cart.ram.get(at as usize & cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0)
    }

    pub fn put(&mut self, at: u32, value: u8, cart: &mut Cart) {
        Both { side: &mut self.side, cart }.put(at, value);
    }

    /// The last 8 KB of the first bank, if the console's vectors come from here.
    pub fn vector(&self, at: u32) -> Option<u8> {
        let how = self.side.regs[9];
        let n = match at & 0x1FFF {
            n @ 0x1FEA..=0x1FEB if how & 0x10 != 0 => n - 0x1FEA + 0x0C,
            n @ 0x1FEE..=0x1FEF if how & 0x40 != 0 => n - 0x1FEE + 0x0E,
            _ => return None,
        };
        Some(self.side.regs[n as usize])
    }

    /// 8 KB of the console's memory.
    pub fn page(&self, cart: &Cart, number: usize) -> Page {
        let (bank, part) = (number >> 3 & 0xFF, number & 7);
        let rom = |kind| Page { at: self.side.rom_at((number as u32) << 13), kind, clocks: 8 };
        let shared = |at| Page { at, kind: Kind::Shared, clocks: 8 };
        match (bank, part) {
            (0..0x40 | 0x80..0xC0, 3) => shared((self.side.regs[0x24] as u32 & 0x1F) << 13),
            (0, 7) if self.side.regs[9] & 0x50 != 0 => rom(Kind::Vectors),
            (0..0x40 | 0x80..0xC0, 4..) | (0xC0.., _) => rom(Kind::Rom),
            (0x40..0x50, _) => shared(((bank & 3) << 16 | part << 13) as u32),
            (0x50..0x7E, _) => Page { clocks: 8, ..Page::default() },
            _ => cart.page(number),
        }
    }

    pub fn is_sound(&self) -> bool {
        self.side.time < 1 << 50 && self.side.timer_since <= self.side.time && self.side.row < 16
    }
}

impl Side {
    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.regs[at], self.regs[at + 1]])
    }

    fn map(&mut self, cart: &Cart) {
        for n in 0..4 {
            let reg = self.regs[0x20 + n];
            let chosen = cart.mirrored((reg as usize & 7) << 20) as u32;
            self.banks[1][n] = chosen;
            self.banks[0][n] = if reg & 0x80 != 0 { chosen } else { cart.mirrored(n << 20) as u32 };
        }
        self.remap = true;
    }

    /// Where a byte is in the ROM; the address is one of those that lead there.
    #[inline(always)]
    fn rom_at(&self, at: u32) -> u32 {
        if at & 0x40_0000 != 0 {
            self.banks[1][(at >> 20 & 3) as usize] | at & 0xF_FFFF
        } else {
            self.banks[0][((at >> 22 & 2) | (at >> 21 & 1)) as usize] | (at & 0x1F_0000) >> 1 | at & 0x7FFF
        }
    }

    /// Dots since its timer began, as across and down.
    fn place(&self) -> [u16; 2] {
        let dots = self.time.saturating_sub(self.timer_since) / DOT;
        let (wide, high) = self.field();
        [(dots % wide) as u16, (dots / wide % high) as u16]
    }

    fn field(&self) -> (u64, u64) {
        if self.regs[0x10] & 0x80 != 0 { (512, 512) } else { (341, self.lines as u64) }
    }

    fn plan_timer(&mut self) {
        let (wide, high) = self.field();
        let (across, down) = (self.word(0x12) as u64 & 0x1FF, self.word(0x14) as u64 & 0x1FF);
        let (at, all) = match self.regs[0x10] & 3 {
            0 => return self.timer_next = NEVER,
            1 => (across, wide),
            2 => (down * wide, wide * high),
            _ => (down * wide + across, wide * high),
        };
        if at >= all || across >= wide && self.regs[0x10] & 1 != 0 {
            return self.timer_next = NEVER;
        }
        let now = self.time.saturating_sub(self.timer_since) / DOT;
        let next = now / all * all + at;
        self.timer_next = self.timer_since + DOT * if next > now { next } else { next + all };
    }

    /// A byte of a tile, made of dots that are side by side.
    fn turned(&self, at: u32, ram: &[u8]) -> u8 {
        // Bits of a dot, and as many bytes in a row of a tile.
        let deep = 8 >> (self.picture & 3).min(2) as u32;
        let wide = 1 << (self.picture >> 2 & 7).min(5);
        let (tile, row) = (deep * 8, wide * deep);
        let at = at.wrapping_sub(self.from) & 0x3_FFFF;
        let (block, inside) = (at / (row * 8) * (row * 8), at % (row * 8));
        let (n, part) = (inside / tile, inside % tile);
        let plane = (part & 1) + (part >> 4) * 2;
        let start = self.from.wrapping_add(block + (part >> 1 & 7) * row + n * deep);
        (0..8).fold(0, |bits, x| {
            let bit = x * deep + plane;
            let byte = ram.get(start.wrapping_add(bit / 8) as usize & ram.len().wrapping_sub(1)).copied().unwrap_or(0);
            bits << 1 | byte >> (bit % 8) & 1
        })
    }

    /// Eight dots that the processor has written one by one.
    fn turn_row(&mut self) {
        let deep = 8usize >> (self.picture & 3).min(2);
        let (row, dots) = (self.row as usize, &self.dots[self.row as usize % 2 * 8..][..8]);
        let start = (self.to as usize & !(deep * 16 - 1)) + row / 8 * deep * 8 + row % 8 * 2;
        for plane in 0..deep {
            self.own[(start + plane / 2 * 16 + plane % 2) & 0x7FF] = dots.iter().fold(0, |bits, dot| bits << 1 | dot >> plane & 1);
        }
        self.row = (self.row + 1) % 16;
    }

    fn compute(&mut self) {
        let (a, b) = (self.a as i16 as i64, self.b);
        match self.how & 3 {
            0 => self.result = (a * b as i16 as i64) as u32 as u64,
            1 => {
                let (quotient, rest) = if b == 0 { (0, 0) } else { (a.div_euclid(b as i64), a.rem_euclid(b as i64)) };
                self.result = quotient as u16 as u64 | (rest as u64) << 16;
                self.a = 0;
            }
            _ => {
                let sum = ((self.result << 24) as i64 >> 24) + a * b as i16 as i64;
                self.over = sum != sum << 24 >> 24;
                self.result = sum as u64 & 0xFF_FFFF_FFFF;
            }
        }
        self.b = 0;
    }
}

impl Both<'_> {
    fn rom(&self, at: u32) -> u8 {
        self.cart.rom.get(self.side.rom_at(at) as usize).copied().unwrap_or(0)
    }

    fn shared(&self, at: u32) -> u8 {
        self.cart.ram.get(at as usize & self.cart.ram.len().wrapping_sub(1)).copied().unwrap_or(0)
    }

    /// The beginning can be closed. There is a switch on each side that opens it, and a game that only sets the console's has the other processor write there as well.
    fn put(&mut self, at: u32, value: u8) {
        let at = at as usize & self.cart.ram.len().wrapping_sub(1);
        if (self.side.regs[0x26] | self.side.regs[0x27]) & 0x80 == 0 && at < 256 << (self.side.regs[0x28] & 15) {
            return;
        }
        if let Some(byte) = self.cart.ram.get_mut(at) {
            self.cart.written |= *byte != value;
            *byte = value;
        }
    }

    /// Memory in which each address is a dot: where its byte is, its shift and its bits.
    fn dot(&self, at: u32) -> (u32, u32, u8) {
        if self.side.fine { (at >> 2, (at & 3) * 2, 3) } else { (at >> 1, (at & 1) * 4, 15) }
    }

    /// Where its own 8 KB of the common memory are, or a place among the dots.
    fn window(&self, at: u32) -> Result<u32, u32> {
        let (block, inside) = (self.side.regs[0x25] as u32, at & 0x1FFF);
        if block & 0x80 != 0 { Err((block & 0x7F) << 13 | inside) } else { Ok((block & 0x1F) << 13 | inside) }
    }

    fn read_dot(&self, at: u32) -> u8 {
        let (at, shift, bits) = self.dot(at);
        self.shared(at) >> shift & bits
    }

    fn write_dot(&mut self, at: u32, value: u8) {
        let (at, shift, bits) = self.dot(at);
        let all = self.shared(at) & !(bits << shift) | (value & bits) << shift;
        self.put(at, all);
    }

    /// 2231 to 2237, which both may write: what is moved.
    fn describe(&mut self, at: u16, value: u8) {
        let side = &mut *self.side;
        match at {
            0x2231 => {
                side.picture = value;
                side.turns &= value & 0x80 == 0;
            }
            0x2232..=0x2234 => byte(&mut side.from, at - 0x2232, value),
            _ => {
                byte(&mut side.to, at - 0x2235, value);
                let pictures = side.moves & 0x20 != 0;
                if at == 0x2236 && pictures && side.moves & 0x10 != 0 {
                    side.turns = true;
                    side.for_console |= MOVED;
                } else if side.moves & 0xA0 == 0x80 && at == if side.moves & 4 != 0 { 0x2237 } else { 0x2236 } {
                    self.move_all();
                }
            }
        }
    }

    fn move_all(&mut self) {
        let (how, from, to) = (self.side.moves, self.side.from, self.side.to);
        for n in 0..self.side.count as u32 {
            let at = from.wrapping_add(n);
            let value = match how & 3 {
                0 => self.rom(at),
                1 => self.shared(at & 0x3_FFFF),
                _ => self.side.own[at as usize & 0x7FF],
            };
            if how & 4 != 0 {
                self.put(to.wrapping_add(n) & 0x3_FFFF, value);
            } else {
                self.side.own[to.wrapping_add(n) as usize & 0x7FF] = value;
            }
        }
        self.side.for_it |= MOVED;
    }

    /// Packed data: 16 bits from where it is.
    fn packed(&self) -> u16 {
        let at = self.side.bit >> 4 << 1;
        let byte = |n: u32| {
            let at = at.wrapping_add(n) & 0xFF_FFFF;
            // As the processor sees it, or from the beginning of the ROM.
            let is_low = at & 0x40_0000 == 0 && at & 0x8000 != 0;
            if is_low { self.rom(at) } else { self.cart.rom.get(self.cart.mirrored(at as usize & 0x7F_FFFF)).copied().unwrap_or(0) }
        };
        (u32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)]) >> (self.side.bit & 15)) as u16
    }

    fn next_packed(&mut self) {
        self.side.bit = self.side.bit.wrapping_add((self.side.bits as u32).wrapping_sub(1) % 16 + 1);
    }

    #[inline(never)]
    fn read_port(&mut self, at: u16) -> u8 {
        let side = &mut *self.side;
        if at != 0x2301 {
            side.quiet = false;
        }
        match at {
            0x2301 => side.for_it & 0xF0 | side.regs[0] & 15,
            0x2302 => {
                side.seen = side.place();
                side.seen[0] as u8
            }
            0x2303..=0x2305 => side.seen[(at as usize - 0x2302) / 2].to_le_bytes()[at as usize & 1],
            0x2306..=0x230A => (side.result >> (8 * (at - 0x2306))) as u8,
            0x230B => (side.over as u8) << 7,
            0x230C => self.packed() as u8,
            0x230D => {
                let value = (self.packed() >> 8) as u8;
                if self.side.bits & 0x80 != 0 {
                    self.next_packed();
                }
                value
            }
            _ => 0,
        }
    }

    #[inline(never)]
    fn write_port(&mut self, at: u16, value: u8) {
        let side = &mut *self.side;
        match at {
            0x2209 => {
                side.remap |= (side.regs[9] ^ value) & 0x50 != 0;
                side.regs[9] = value;
                side.for_console |= value & OTHER;
            }
            0x220B => side.for_it &= !(value & 0xF0),
            0x2210 | 0x2212..=0x2215 => {
                side.regs[at as usize & 63] = value;
                side.plan_timer();
            }
            0x2211 => {
                side.timer_since = side.time;
                side.plan_timer();
            }
            0x220A | 0x220C..=0x220F | 0x2225 | 0x2227 | 0x222A => side.regs[at as usize & 63] = value,
            0x2230 => {
                side.moves = value;
                side.turns &= value & 0x30 == 0x30;
                side.row = 0;
            }
            0x2231..=0x2237 => self.describe(at, value),
            0x2238 | 0x2239 => half(&mut side.count, at & 1 != 0, value),
            0x223F => side.fine = value & 0x80 != 0,
            0x2240..=0x224F => {
                side.dots[at as usize & 15] = value;
                if at & 7 == 7 && side.moves & 0xB0 == 0xA0 {
                    side.turn_row();
                }
            }
            0x2250 => {
                side.how = value;
                if value & 2 != 0 {
                    side.result = 0;
                }
            }
            0x2251 | 0x2252 => half(&mut side.a, at & 1 == 0, value),
            0x2253 => half(&mut side.b, false, value),
            0x2254 => {
                half(&mut side.b, true, value);
                side.compute();
            }
            0x2258 => {
                side.bits = value;
                if value & 0x80 == 0 {
                    self.next_packed();
                }
            }
            0x2259..=0x225B => {
                let mut address = side.bit >> 3;
                byte(&mut address, at - 0x2259, value);
                side.bit = address << 3;
            }
            _ => {}
        }
    }
}

impl Bus for Both<'_> {
    #[inline(always)]
    fn read(&mut self, at: u32) -> u8 {
        self.side.time += CYCLE;
        // ROM is what is read most.
        if at & 0xC0_0000 == 0xC0_0000 || at & 0x40_8000 == 0x8000 {
            return self.rom(at);
        }
        let low = at as u16;
        match (at >> 16 & 0x7F, low) {
            (0..0x40, 0..0x800 | 0x3000..0x3800) => self.side.own[low as usize & 0x7FF],
            (0..0x40, 0x2200..0x2400) => self.read_port(low),
            (0..0x40, 0x6000..0x8000) => {
                self.side.time += CYCLE;
                match self.window(at) {
                    Ok(at) => self.shared(at),
                    Err(dot) => self.read_dot(dot),
                }
            }
            (0x40..0x60, _) => {
                self.side.time += CYCLE;
                self.shared(at & 0x3_FFFF)
            }
            (0x60..0x70, _) => {
                self.side.time += CYCLE;
                self.read_dot(at & 0xF_FFFF)
            }
            _ => 0,
        }
    }

    #[inline(always)]
    fn write(&mut self, at: u32, value: u8) {
        self.side.time += CYCLE;
        self.side.quiet = false;
        let low = at as u16;
        match (at >> 16, low) {
            (0..0x40 | 0x80..0xC0, 0..0x800 | 0x3000..0x3800) => {
                if self.side.regs[0x2A] >> (low >> 8 & 7) & 1 != 0 {
                    self.side.own[low as usize & 0x7FF] = value;
                }
            }
            (0..0x40 | 0x80..0xC0, 0x2200..0x2400) => self.write_port(low, value),
            (0..0x40 | 0x80..0xC0, 0x6000..0x8000) => {
                self.side.time += CYCLE;
                match self.window(at) {
                    Ok(at) => self.put(at, value),
                    Err(dot) => self.write_dot(dot, value),
                }
            }
            (0x40..0x60, _) => {
                self.side.time += CYCLE;
                self.put(at & 0x3_FFFF, value);
            }
            (0x60..0x70, _) => {
                self.side.time += CYCLE;
                self.write_dot(at & 0xF_FFFF, value);
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.side.time += CYCLE;
    }
}
