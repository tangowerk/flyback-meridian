//! Everything around the processor: who has which bus and when, the other processor with the sound, and the ports.
//!
//! All times are clocks of the console, 53 MHz. The 68000 is always the one that is furthest; the others are brought up to where it is when it could notice.

use alloc::{boxed::Box, vec, vec::Vec};

use flyback_a500::cpu::Bus;
use flyback_sn76489::Sn76489;
use flyback_vdp::Vdp;
use flyback_ym2610::state::{Keep, Keeper};
use flyback_ym2612::Ym2612;
use flyback_z80::Z80;

use crate::cart::Cart;
use crate::pad::Port;
use crate::{Region, mix::Mix};

/// Clocks of one clock of the processors, and of a line.
pub const MAIN: u64 = 7;
pub const SMALL: u64 = 15;
const LINE: u64 = flyback_vdp::times::LINE as u64;

/// Clocks for a sample of the large chip of the sound, and for a step of the small one.
pub const SAMPLE: u64 = 1008;
const STEP: u32 = 240;

/// The memory is refreshed after so many clocks, and that takes so many.
const REFRESH: u64 = 128 * MAIN;
/// The longest transfer there is, 64 K words while the picture is shown, takes some 3700 lines: nothing is further behind.
const BEHIND: u64 = 5000 * LINE;
const REFRESHES: u64 = 2 * MAIN;
/// What the processor reads it takes near the end of an access, and the chip of the picture shows how things are at that moment; what it writes is there as late.
const TAKEN: u64 = 3 * MAIN;
/// Nobody gives it a number for an interrupt: it makes one itself, as for a part of the older 6800. Such an access ends with that one's clock, which goes round every ten: it takes 9 clocks at least.
/// (Measured by Mask of Destiny, spritesmind.net.) Where that clock stands when the console starts is different each time there; here it begins with the first clock.
const ASKS: u64 = 9;
const ROUND: u64 = 10;

/// The sound: its processor, its two chips and its memory.
#[derive(Clone)]
pub struct Sound {
    pub z80: Z80,
    pub ram: Box<[u8; 0x2000]>,
    pub ym: Ym2612,
    pub psg: Sn76489,
    /// How far the processor is, and how far the chips are.
    now: u64,
    heard: u64,
    /// 32 KB of the other bus that it sees.
    bank: u16,
    /// The other processor wants its bus, or holds it in reset.
    asked: bool,
    reset: bool,
    pub mix: Mix,
    pub out: Vec<[i16; 2]>,
}

#[derive(Clone)]
pub struct Board {
    pub now: u64,
    /// When the memory is refreshed next.
    refresh: u64,
    pub cart: Cart,
    pub ram: Box<[u16; 0x8000]>,
    pub vdp: Vdp,
    pub sound: Sound,
    pub ports: [Port; 3],
    region: Region,
    /// The last word on the bus.
    last: u16,
    /// When the chip of the picture had the bus last.
    taken: [u64; 2],
}

impl Keep for Board {
    fn keep(&mut self, k: &mut Keeper) {
        let Self { now, refresh, cart, ram, vdp, sound, ports, region: _, last, taken } = self;
        let Sound { z80, ram: small, ym, psg, now: small_now, heard, bank, asked, reset, mix, out: _ } = sound;
        for part in [now as &mut dyn Keep, refresh, cart, vdp, ym, psg, small_now, heard, bank, asked, reset, mix, ports, last, taken] {
            part.keep(k);
        }
        k.bytes(&mut small[..]);
        for words in ram.as_chunks_mut::<256>().0 {
            let mut bytes = [0; 512];
            bytes.as_chunks_mut::<2>().0.iter_mut().zip(&*words).for_each(|(b, w)| *b = w.to_le_bytes());
            k.bytes(&mut bytes);
            words.iter_mut().zip(bytes.as_chunks::<2>().0).for_each(|(w, b)| *w = u16::from_le_bytes(*b));
        }
        let mut bytes = z80.to_bytes();
        k.bytes(&mut bytes);
        *z80 = Z80::from_bytes(&bytes);
        if matches!(k, Keeper::In { .. }) {
            vdp.renew();
            taken.iter_mut().for_each(|t| *t = (*t).min(1 << 61));
        }
        // Nobody is far ahead or behind, or it would take long to catch up. What is added to times never goes over.
        let near = |t: u64| t <= *now + 4 * LINE && t + BEHIND >= *now;
        k.refuse_if(*now > 1 << 60 || !near(*small_now) || !near(*heard) || *refresh > *now + REFRESH || !(vdp.wakes() + BEHIND >= *now && vdp.wakes() <= *now + 4 * LINE));
    }
}

impl Board {
    pub fn new(cart: Cart, region: Region) -> Self {
        let small: Box<[u8]> = vec![0; 0x2000].into();
        let ram: Box<[u16]> = vec![0; 0x8000].into();
        let sound = Sound {
            z80: Z80::new(), ram: small.try_into().unwrap_or_else(|_| unreachable!("as long as it is")), ym: Ym2612::default(), psg: Sn76489::default(), now: 0, heard: 0, bank: 0, asked: false, reset: true, mix: Mix::default(),
            out: Vec::new(),
        };
        Self {
            now: 0, refresh: REFRESH, cart, ram: ram.try_into().unwrap_or_else(|_| unreachable!("as long as it is")), vdp: Vdp::new(region == Region::Europe), sound, ports: Default::default(), region, last: 0, taken: [0; 2],
        }
    }

    /// The button: memories stay.
    pub fn reset(&mut self) {
        self.cart.reset();
        self.vdp.reset();
        self.sound.ym.reset();
        (self.sound.asked, self.sound.reset, self.sound.bank) = (false, true, 0);
        self.ports.iter_mut().for_each(Port::reset);
    }

    /// The processor waits for an interrupt: nothing happens until the next event.
    pub fn wait(&mut self) {
        let clocks = self.vdp.wakes().saturating_sub(self.now) / MAIN;
        self.now += clocks.min(4 * LINE / MAIN) * MAIN;
    }

    /// Brings the sound up to now.
    #[inline(never)]
    pub fn catch_up(&mut self) {
        // To know when the interrupt came.
        self.vdp.run(self.now);
        let Self { now, sound, cart, ram, vdp, taken, .. } = self;
        let to = *now;
        if sound.asked || sound.reset {
            sound.now = sound.now.max(to);
            return;
        }
        let mut waits = 0;
        while sound.now < to {
            let (called, now) = (vdp.called_at, sound.now);
            let calls = called > 0 && (called..called + LINE).contains(&now);
            // The line is low for as long as a line of the picture takes.
            let mut bus = Small { sound_ram: &mut sound.ram, ym: &mut sound.ym, psg: &mut sound.psg, heard: &mut sound.heard, bank: &mut sound.bank, mix: &mut sound.mix, out: &mut sound.out, cart, ram, taken: *taken, now, waits: 0, far: 0 };
            let clocks = if calls { sound.z80.interrupt(&mut bus, 0xFF) } else { None };
            let clocks = clocks.unwrap_or_else(|| sound.z80.step(&mut bus));
            let (more, far) = (bus.waits, bus.far);
            waits += far as u64;
            sound.now += clocks as u64 * SMALL + more;
        }
        // Each time it wants the bus of the 68000, that one has to wait.
        *now += waits * 11 * MAIN;
    }

    /// Brings the chips of the sound up to now.
    pub fn hear(&mut self, to: u64) {
        let s = &mut self.sound;
        hear(&mut s.ym, &mut s.psg, &mut s.heard, &mut s.mix, &mut s.out, to);
    }

    /// Where the sound is.
    pub fn heard(&self) -> u64 {
        self.sound.heard
    }

    /// Without doing anything by it.
    pub fn peek(&self, at: u32) -> u16 {
        match at >> 20 & 15 {
            0..4 => self.cart.read(at & 0xFF_FFFE),
            14.. => self.ram[at as usize >> 1 & 0x7FFF],
            10 if at & 0xFF_C000 == 0xA0_0000 => u16::from_be_bytes([self.sound.ram[at as usize & 0x1FFE], self.sound.ram[at as usize & 0x1FFE | 1]]),
            _ => 0xFFFF,
        }
    }

    /// Only into memory.
    pub fn poke(&mut self, at: u32, v: u8) {
        match at >> 20 & 15 {
            14.. => {
                let word = &mut self.ram[at as usize >> 1 & 0x7FFF];
                *word = if at & 1 == 0 { *word & 0xFF | (v as u16) << 8 } else { *word & 0xFF00 | v as u16 };
            }
            10 if at & 0xFF_C000 == 0xA0_0000 => self.sound.ram[at as usize & 0x1FFF] = v,
            _ => {}
        }
    }

    fn has_small_bus(&self) -> bool {
        self.sound.asked && !self.sound.reset
    }

    #[inline(never)]
    fn read_port(&mut self, at: u32) -> u16 {
        match at >> 16 {
            0xA0 => {
                self.catch_up();
                if !self.has_small_bus() {
                    return self.last;
                }
                let v = match at & 0x6000 {
                    0 | 0x2000 => {
                        // Both lanes get the same byte; a word gives the one at its even address twice.
                        let (even, odd) = (self.sound.ram[at as usize & 0x1FFE], self.sound.ram[at as usize & 0x1FFE | 1]);
                        return u16::from_be_bytes([even, odd]);
                    }
                    0x4000 => {
                        self.hear(self.now);
                        self.sound.ym.read()
                    }
                    _ => 0xFF,
                };
                v as u16 * 0x101
            }
            0xA1 => match at & 0xFF00 {
                0 => {
                    let v = self.read_io(at as u8 & 0x1F);
                    v as u16 * 0x101
                }
                0x1100 => {
                    self.catch_up();
                    self.last & 0xFEFF | (!self.has_small_bus() as u16) << 8
                }
                _ => self.last,
            },
            0xC0..=0xDF => {
                let now = self.now + TAKEN;
                match at & 0x1C {
                    0 => {
                        let (v, then) = self.vdp.read(now);
                        self.now = then.max(now) - TAKEN;
                        v
                    }
                    4 => self.vdp.read_status(now) | self.last & 0xFC00,
                    8 | 12 => self.vdp.counters(now),
                    _ => self.last,
                }
            }
            _ => self.last,
        }
    }

    fn read_io(&self, at: u8) -> u8 {
        match at >> 1 {
            // Overseas, PAL, nothing at the expansion port, and the first version, which doesn't ask for a name.
            0 => 0x20 | if self.region == Region::Japan { 0 } else { 0x80 } | if self.region == Region::Europe { 0x40 } else { 0 },
            n @ 1..=3 => self.ports[n as usize - 1].read(self.now),
            n @ 4..=6 => self.ports[n as usize - 4].way(),
            7 | 10 | 13 => 0xFF,
            _ => 0,
        }
    }

    #[inline(never)]
    fn write_port(&mut self, at: u32, v: u16, lanes: u16) {
        // To places of eight bits: of a word the byte at the even address.
        let byte = if lanes & 0xFF00 != 0 { (v >> 8) as u8 } else { v as u8 };
        match at >> 16 {
            0xA0 => {
                self.catch_up();
                if !self.has_small_bus() {
                    return;
                }
                let at = at | (lanes & 0xFF00 == 0) as u32;
                match at & 0x7F00 {
                    0..0x4000 => self.sound.ram[at as usize & 0x1FFF] = byte,
                    0x4000..0x6000 => {
                        self.hear(self.now);
                        self.sound.ym.write(at as u8 & 3, byte);
                    }
                    0x6000 => self.sound.bank = self.sound.bank >> 1 | (byte as u16 & 1) << 8,
                    0x7F00 if at & 0xF9 == 0x11 => {
                        self.hear(self.now);
                        self.sound.psg.write(byte);
                    }
                    _ => {}
                }
            }
            0xA1 => match at & 0xFF00 {
                0 if lanes & 0xFF != 0 => match (at & 0x1F) >> 1 {
                    n @ 1..=3 => self.ports[n as usize - 1].write(self.now, v as u8),
                    n @ 4..=6 => self.ports[n as usize - 4].set_way(self.now, v as u8),
                    _ => {}
                },
                0x1100 if lanes & 0xFF00 != 0 => {
                    self.catch_up();
                    self.sound.asked = v & 0x100 != 0;
                }
                0x1200 if lanes & 0xFF00 != 0 => {
                    self.catch_up();
                    let reset = v & 0x100 == 0;
                    if reset {
                        self.hear(self.now);
                        self.sound.z80.reset();
                        self.sound.ym.reset();
                    }
                    self.sound.reset = reset;
                }
                0x3000 if lanes & 0xFF != 0 => self.cart.set(at | 1, v as u8),
                _ => {}
            },
            0xC0..=0xDF => match at & 0x1C {
                0 => {
                    let now = self.now + TAKEN;
                    self.now = self.vdp.write(now, v).max(now) - TAKEN;
                }
                4 => {
                    self.vdp.control(self.now + TAKEN, v);
                    if self.vdp.wants_bus() {
                        self.give();
                    }
                }
                0x10 | 0x14 if lanes & 0xFF != 0 => {
                    self.catch_up();
                    self.hear(self.now);
                    self.sound.psg.write(v as u8);
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// The chip of the picture takes what it needs, and nobody else has the bus meanwhile.
    fn give(&mut self) {
        self.catch_up();
        let Self { vdp, cart, ram, now, .. } = self;
        let from = *now;
        let then = vdp.take(from, |at| match at {
            0..0x40_0000 => cart.read(at),
            0xE0_0000.. => ram[at as usize >> 1 & 0x7FFF],
            _ => 0xFFFF,
        });
        self.taken = [from, then];
        // On its own beat.
        self.now += (then.max(from) - from).div_ceil(MAIN) * MAIN;
        self.refresh = self.now + REFRESH;
    }

    #[inline(always)]
    fn spend(&mut self) {
        if self.now >= self.refresh {
            self.now += REFRESHES;
            self.refresh = self.now + REFRESH;
        }
        self.now += 4 * MAIN;
    }
}

impl Bus for Board {
    #[inline(always)]
    fn read(&mut self, at: u32) -> u16 {
        let at = at & 0xFF_FFFE;
        let v = if at >= 0xE0_0000 {
            self.ram[at as usize >> 1 & 0x7FFF]
        } else if at < 0x40_0000 {
            self.cart.read(at)
        } else {
            self.read_port(at)
        };
        self.last = v;
        self.spend();
        v
    }

    #[inline(always)]
    fn write(&mut self, at: u32, value: u16, lanes: u16) {
        let at = at & 0xFF_FFFE;
        if at >= 0xE0_0000 {
            let word = &mut self.ram[at as usize >> 1 & 0x7FFF];
            *word = *word & !lanes | value & lanes;
        } else if at < 0x40_0000 {
            self.cart.write(at, value, lanes);
        } else {
            self.write_port(at, value, lanes);
        }
        self.spend();
    }

    /// The bus arbiter doesn't know this access: nothing arrives.
    #[inline(always)]
    fn write_locked(&mut self, at: u32, value: u16, lanes: u16) {
        if at & 0xFF_FFFF < 0xE0_0000 { self.write(at, value, lanes) } else { self.spend() }
    }

    #[inline(always)]
    fn idle(&mut self, clocks: u32) {
        self.now += clocks as u64 * MAIN;
    }

    #[inline(always)]
    fn level(&mut self) -> u8 {
        if self.now >= self.vdp.wakes() {
            self.vdp.run(self.now);
            if self.now - self.sound.now.min(self.now) > LINE {
                self.catch_up();
            }
        }
        self.vdp.level(self.now)
    }

    fn acknowledge(&mut self, level: u8) -> u8 {
        self.now += asks(self.now);
        self.vdp.acknowledge();
        24 + (level & 7)
    }

    fn reset(&mut self) {
        self.catch_up();
        self.hear(self.now);
        self.sound.z80.reset();
        self.sound.ym.reset();
    }
}

/// How long the processor asks for the number of an interrupt, if it begins now.
fn asks(now: u64) -> u64 {
    let clock = now / MAIN;
    ((clock + ASKS).next_multiple_of(ROUND) - clock) * MAIN
}

fn hear(ym: &mut Ym2612, psg: &mut Sn76489, heard: &mut u64, mix: &mut Mix, out: &mut Vec<[i16; 2]>, to: u64) {
    while *heard + SAMPLE <= to {
        *heard += SAMPLE;
        let fm = ym.sample();
        out.push(mix.sum(fm, psg.run(SAMPLE as u32, STEP)[0]));
    }
}

/// What the Z80 sees.
struct Small<'a> {
    sound_ram: &'a mut [u8; 0x2000],
    ym: &'a mut Ym2612,
    psg: &'a mut Sn76489,
    heard: &'a mut u64,
    bank: &'a mut u16,
    mix: &'a mut Mix,
    out: &'a mut Vec<[i16; 2]>,
    cart: &'a mut Cart,
    ram: &'a mut [u16; 0x8000],
    taken: [u64; 2],
    now: u64,
    /// Clocks that it waited, and how often it had the other bus.
    waits: u64,
    far: u8,
}

impl Small<'_> {
    fn hear(&mut self) {
        hear(self.ym, self.psg, self.heard, self.mix, self.out, self.now);
    }

    /// An address on the other bus, when it has it.
    fn take_bus(&mut self, at: u16) -> u32 {
        let now = self.now + self.waits;
        if now >= self.taken[0] && now < self.taken[1] {
            self.waits += self.taken[1] - now;
        }
        self.waits += 50;
        self.far += 1;
        (*self.bank as u32) << 15 | at as u32 & 0x7FFF
    }
}

impl flyback_z80::Bus for Small<'_> {
    #[inline(always)]
    fn read(&mut self, at: u16) -> u8 {
        match at {
            0..0x4000 => self.sound_ram[at as usize & 0x1FFF],
            0x4000..0x6000 => {
                self.hear();
                self.ym.read()
            }
            0x6000..0x8000 => 0xFF,
            _ => {
                let at = self.take_bus(at);
                let word = match at {
                    0..0x40_0000 => self.cart.read(at & 0xFF_FFFE),
                    0xE0_0000.. => self.ram[at as usize >> 1 & 0x7FFF],
                    _ => 0xFFFF,
                };
                word.to_be_bytes()[at as usize & 1]
            }
        }
    }

    #[inline(always)]
    fn write(&mut self, at: u16, v: u8) {
        match at {
            0..0x4000 => self.sound_ram[at as usize & 0x1FFF] = v,
            0x4000..0x6000 => {
                self.hear();
                self.ym.write(at as u8 & 3, v);
            }
            0x6000..0x6100 => *self.bank = *self.bank >> 1 | (v as u16 & 1) << 8,
            0x7F00..0x8000 if at & 0xF9 == 0x11 => {
                self.hear();
                self.psg.write(v);
            }
            0x8000.. => {
                let at = self.take_bus(at);
                let lanes = if at & 1 == 0 { 0xFF00 } else { 0xFF };
                match at {
                    0..0x40_0000 => self.cart.write(at & 0xFF_FFFE, v as u16 * 0x101, lanes),
                    0xE0_0000.. => {
                        let word = &mut self.ram[at as usize >> 1 & 0x7FFF];
                        *word = *word & !lanes | (v as u16 * 0x101) & lanes;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, _: u16) -> u8 {
        0xFF
    }

    fn output(&mut self, _: u16, _: u8) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupt_is_asked_for_in_step_with_the_slow_clock() {
        let all: Vec<u64> = (0..20).map(|clock| asks(clock * MAIN) / MAIN).collect();
        assert!(all.iter().enumerate().all(|(clock, n)| (9..19).contains(n) && (clock as u64 + n).is_multiple_of(10)), "{all:?}");
    }
}
