//! The sound's own computer: the SPC700, its 64 KB, timers, the four ports to the console, and the S-DSP. It runs only when somebody looks, up to that moment: a port is read
//! and written by both sides at the right cycle, although they never run at the same time.

use alloc::{boxed::Box, vec::Vec};

use crate::cpu::Bus;
use crate::dsp::{Dsp, Ram};
use crate::spc::Spc;
use crate::state::kept;

/// What it does after it is switched on: tells that it is there (AA, BB), and then takes blocks from the ports, as each program for the console expects it. It is
/// a program of our own for the documented protocol; the places FFC0 and FFC9 are known to programs that go back to it.
#[rustfmt::skip]
const START: [u8; 64] = [
    0xE8, 0x00,       // FFC0  mov a, #0
    0xCD, 0x01,       //       mov x, #1
    0xAF,             // FFC4  mov (x)+, a      an empty page
    0xC8, 0xF0,       //       cmp x, #F0
    0xD0, 0xFB,       //       bne FFC4
    0x8F, 0xAA, 0xF4, // FFC9  mov F4, #AA      here I am
    0x8F, 0xBB, 0xF5, //       mov F5, #BB
    0x78, 0xCC, 0xF4, // FFCF  cmp F4, #CC      until somebody answers
    0xD0, 0xFB,       //       bne FFCF
    0xBA, 0xF6,       // FFD4  movw ya, F6      where to
    0xDA, 0x00,       //       movw 00, ya
    0xE4, 0xF5,       //       mov a, F5        a block, or the start?
    0xEB, 0xF4,       //       mov y, F4
    0xCB, 0xF4,       //       mov F4, y        understood
    0x8D, 0x00,       //       mov y, #0
    0x5D,             //       mov x, a
    0xD0, 0x03,       //       bne FFE6
    0x1F, 0x00, 0x00, //       jmp [0000+x]
    0x7E, 0xF4,       // FFE6  cmp y, F4        the first byte
    0xD0, 0xFC,       //       bne FFE6
    0xE4, 0xF5,       // FFEA  mov a, F5
    0xCB, 0xF4,       //       mov F4, y
    0xD7, 0x00,       //       mov [00]+y, a
    0xFC,             //       inc y
    0xD0, 0x02,       //       bne FFF5
    0xAB, 0x01,       //       inc 01
    0x7E, 0xF4,       // FFF5  cmp y, F4        the next one
    0xF0, 0xF1,       //       beq FFEA
    0x10, 0xFA,       //       bpl FFF5         not yet there
    0x2F, 0xD7,       //       bra FFD4         further on: another block
    0x00,
    0xC0, 0xFF,       // FFFE  where it starts
];

#[derive(Clone, Copy, Debug, Default)]
struct Timer {
    on: bool,
    divider: u8,
    inner: u8,
    out: u8,
    /// Ticks that it has seen.
    seen: u64,
}
kept!(Timer { on divider inner out seen });

impl Timer {
    fn go_on(&mut self, ticks: u64) {
        let count = ticks.saturating_sub(self.seen);
        self.seen = ticks;
        if !self.on {
            return;
        }
        let whole = if self.divider == 0 { 256 } else { self.divider as u64 };
        // The first time: a divider that was changed may be passed already, then it goes round once.
        let first = match self.divider.wrapping_sub(self.inner) { 0 => 256, n => n as u64 };
        if count < first {
            self.inner = self.inner.wrapping_add(count as u8);
        } else {
            let rest = count - first;
            self.out = (self.out as u64 + 1 + rest / whole) as u8 & 15;
            self.inner = (rest % whole) as u8;
        }
    }
}

/// All that the SPC700 sees.
#[derive(Clone)]
struct Side {
    ram: Box<Ram>,
    dsp: Dsp,
    /// Cycles since it was switched on, and until when the DSP has run.
    time: u64,
    heard: u64,
    timers: [Timer; 3],
    /// Which register of the DSP is at F3.
    chosen: u8,
    start_program: bool,
    from_main: [u8; 4],
    to_main: [u8; 4],
    /// What the console still sees until a write that is later than its own time.
    before: [u8; 4],
    since: [u64; 4],
    /// In half cycles: no port may be read after this, nobody knows yet what will be there. The instruction is then done once more later, with what it had read already.
    limit: u64,
    early: bool,
    read: [u8; 4],
    have: u8,
    turn: u8,
    out: Vec<[i16; 2]>,
}
kept!(Side { ram dsp time heard timers chosen start_program from_main to_main before since read have out; limit early turn });

impl Side {
    #[inline(always)]
    fn tick(&mut self) {
        self.time += 1;
        // At the end of each sample at the latest: so late it never notices.
        if self.time >= self.heard + 32 {
            self.hear();
        }
    }

    fn hear(&mut self) {
        let cycles = self.time.saturating_sub(self.heard);
        self.heard += cycles;
        self.dsp.run(&mut self.ram, cycles as u32, &mut self.out);
    }

    fn timer(&mut self, n: usize) -> &mut Timer {
        let ticks = (self.time + if n == 2 { 15 } else { 127 }) >> if n == 2 { 4 } else { 7 };
        self.timers[n].go_on(ticks);
        &mut self.timers[n]
    }

    #[inline(never)]
    fn read_io(&mut self, at: u8) -> u8 {
        if self.early {
            return 0;
        }
        match at {
            0xF2 => self.chosen,
            0xF3 => {
                self.hear();
                self.dsp.read(self.chosen)
            }
            0xF4..=0xF7 => {
                let turn = self.turn as usize;
                self.turn += 1;
                if turn < self.have as usize {
                    return self.read[turn & 3];
                }
                if 2 * self.time > self.limit + 1 {
                    (self.early, self.have) = (true, turn as u8);
                    return 0;
                }
                self.read[turn & 3] = self.from_main[at as usize & 3];
                self.read[turn & 3]
            }
            0xF8 | 0xF9 => self.ram[at as usize],
            0xFD..=0xFF => core::mem::take(&mut self.timer(at as usize - 0xFD).out),
            _ => 0,
        }
    }

    #[inline(never)]
    fn write_io(&mut self, at: u8, value: u8) {
        match at {
            // What the console writes before it empties the ports must be there first.
            0xF1 if value & 0x30 != 0 && 2 * self.time > self.limit => (self.early, self.have) = (true, self.turn),
            0xF1 => {
                for n in 0..3 {
                    let on = value >> n & 1 != 0;
                    let timer = self.timer(n);
                    if on && !timer.on {
                        (timer.inner, timer.out) = (0, 0);
                    }
                    timer.on = on;
                }
                if value & 0x10 != 0 {
                    self.from_main[..2].fill(0);
                }
                if value & 0x20 != 0 {
                    self.from_main[2..].fill(0);
                }
                self.start_program = value & 0x80 != 0;
            }
            0xF2 => self.chosen = value,
            0xF3 => {
                self.hear();
                self.dsp.write(self.chosen, value);
            }
            0xF4..=0xF7 => {
                let n = at as usize & 3;
                (self.before[n], self.since[n]) = (self.to_main[n], self.time);
                self.to_main[n] = value;
            }
            0xFA..=0xFC => self.timer(at as usize - 0xFA).divider = value,
            _ => {}
        }
    }
}

impl Bus for Side {
    #[inline(always)]
    fn read(&mut self, at: u32) -> u8 {
        self.tick();
        let at = at as u16;
        if at & 0xFFF0 == 0x00F0 {
            self.read_io(at as u8)
        } else if at >= 0xFFC0 && self.start_program {
            START[at as usize & 63]
        } else {
            self.ram[at as usize]
        }
    }

    #[inline(always)]
    fn write(&mut self, at: u32, value: u8) {
        self.tick();
        if self.early {
            return;
        }
        let at = at as u16;
        self.ram[at as usize] = value;
        if at & 0xFFF0 == 0x00F0 {
            self.write_io(at as u8, value);
        }
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.tick();
    }
}

/// No instruction takes longer.
const LONGEST: u64 = 13;

#[derive(Clone)]
pub struct Apu {
    spc: Spc,
    side: Side,
    /// Its cycles in so many clocks of the console.
    speed: (u64, u64),
    /// Its cycle at which the console is.
    now: u64,
}
kept!(Apu { spc side now; speed });

impl Apu {
    pub fn new(speed: (u64, u64)) -> Self {
        let side = Side {
            ram: Box::new([0; 0x1_0000]),
            dsp: Dsp::default(),
            time: 0,
            heard: 0,
            timers: [Timer::default(); 3],
            chosen: 0,
            start_program: true,
            from_main: [0; 4],
            to_main: [0; 4],
            before: [0; 4],
            since: [0; 4],
            limit: 0,
            early: false,
            read: [0; 4],
            have: 0,
            turn: 0,
            out: Vec::new(),
        };
        let mut apu = Self { spc: Spc::default(), side, speed, now: 0 };
        apu.restart();
        apu
    }

    fn restart(&mut self) {
        self.spc = Spc { sp: 0xEF, z: true, pc: u16::from_le_bytes([START[62], START[63]]), ..Spc::default() };
    }

    pub fn reset(&mut self) {
        self.restart();
        let side = &mut self.side;
        (side.start_program, side.have, side.from_main, side.to_main, side.before) = (true, 0, [0; 4], [0; 4], [0; 4]);
        side.timers.iter_mut().for_each(|t| t.on = false);
        side.dsp.reset();
    }

    /// Runs until this clock of the console.
    pub fn run(&mut self, clock: u64) {
        // In two parts: in one there would be no room for it after some days.
        let (whole, rest) = (clock / self.speed.1, clock % self.speed.1);
        let halves = 2 * whole * self.speed.0 + 2 * rest * self.speed.0 / self.speed.1;
        self.now = halves / 2;
        // It looks at a port in the middle of a cycle, and writes at the end of one: a program that clears the ports and at once looks whether they stay empty relies on it.
        let until = halves.div_ceil(2);
        let side = &mut self.side;
        side.limit = u64::MAX - 1;
        while side.time + LONGEST <= until {
            self.spc.step(side);
            (side.have, side.turn) = (0, 0);
        }
        side.limit = halves;
        while side.time < until {
            let (spc, time) = (self.spc.clone(), side.time);
            self.spc.step(side);
            side.turn = 0;
            if core::mem::take(&mut side.early) {
                (self.spc, side.time) = (spc, time);
                break;
            }
            side.have = 0;
        }
    }

    pub fn read(&mut self, clock: u64, port: usize) -> u8 {
        self.run(clock);
        let side = &self.side;
        if side.since[port & 3] > self.now { side.before[port & 3] } else { side.to_main[port & 3] }
    }

    pub fn write(&mut self, clock: u64, port: usize, value: u8) {
        self.run(clock);
        self.side.from_main[port & 3] = value;
    }

    /// The sound since the last time, 32,000 samples a second.
    pub fn sound(&mut self) -> &mut Vec<[i16; 2]> {
        &mut self.side.out
    }

    pub fn levels(&self) -> [u8; 8] {
        self.side.dsp.levels()
    }

    pub fn pc(&self) -> u16 {
        self.spc.pc
    }

    pub fn spc(&mut self) -> &mut Spc {
        &mut self.spc
    }

    pub fn ram(&mut self) -> &mut Ram {
        &mut self.side.ram
    }

    pub fn is_sound(&self, clock: u64) -> bool {
        let side = &self.side;
        let now = clock / self.speed.1 * self.speed.0 + clock % self.speed.1 * self.speed.0 / self.speed.1;
        side.time.abs_diff(now) < 1 << 20 && side.time.abs_diff(side.heard) <= 64 && side.have <= 3 && side.dsp.is_sound()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the console's programs do it: a block, then a start in it.
    #[test]
    fn takes_a_program() {
        let mut apu = Apu::new((1, 1));
        let mut now = 0;
        let mut wait = |apu: &mut Apu, port: usize, value: u8| {
            for _ in 0..10_000 {
                now += 1;
                if apu.read(now, port) == value {
                    return now;
                }
            }
            panic!("port {port} never says {value:02x}, but {:02x}; {:x?}", apu.read(now, port), apu.spc);
        };
        wait(&mut apu, 0, 0xAA);
        let now = wait(&mut apu, 1, 0xBB);
        // mov a, F4 / mov F6, a / bra to the start, and enough behind it to come into the next page.
        let mut program = [0xE4, 0xF4, 0xC4, 0xF6, 0x2F, 0xFA].to_vec();
        program.resize(700, 0x55);
        let send = |apu: &mut Apu, now: u64, start: bool, kick: u8| {
            for (port, value) in [(2, 0x80), (3, 0x02), (1, !start as u8), (0, kick)] {
                apu.write(now, port, value);
            }
        };
        send(&mut apu, now, false, 0xCC);
        wait(&mut apu, 0, 0xCC);
        for (i, byte) in program.iter().enumerate() {
            let now = wait(&mut apu, 0, if i == 0 { 0xCC } else { (i as u8).wrapping_sub(1) });
            apu.write(now, 1, *byte);
            apu.write(now, 0, i as u8);
        }
        let kick = (program.len() - 1) as u8;
        let now = wait(&mut apu, 0, kick);
        send(&mut apu, now, true, kick.wrapping_add(2) | 1);
        let now = wait(&mut apu, 0, kick.wrapping_add(2) | 1);
        assert_eq!(&apu.side.ram[0x280..0x280 + program.len()], &program[..]);
        apu.write(now, 0, 0x5A);
        wait(&mut apu, 2, 0x5A);
        assert_eq!((apu.spc.x, apu.spc.y, apu.spc.sp), (0, 0, 0xEF));
    }

    #[test]
    fn timers_count() {
        let mut timer = Timer { on: true, divider: 10, ..Timer::default() };
        timer.go_on(9);
        assert_eq!((timer.out, timer.inner), (0, 9));
        timer.go_on(31);
        assert_eq!((timer.out, timer.inner), (3, 1));
        // A divider of 0 is one of 256.
        let mut timer = Timer { on: true, ..Timer::default() };
        timer.go_on(255);
        assert_eq!(timer.out, 0);
        timer.go_on(256);
        assert_eq!((timer.out, timer.inner), (1, 0));
    }
}
