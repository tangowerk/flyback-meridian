//! A small computer for tests by hand: 1 MB of memory, a device, nothing anywhere else.

#![allow(dead_code)]

use luneo_beam_m68040::{After, Bus, Cpu, Map};

pub const CODE: u32 = 0x1000;
pub const STACK: u32 = 0x8000;
/// The handler of exception n begins at HANDLERS + 16 * n.
pub const HANDLERS: u32 = 0x2000;
pub const DEVICE: u32 = 0x20_0000;
pub const NOTHING: u32 = 0x30_0000;

#[derive(Clone, Default)]
pub struct Board {
    /// What was read and written there: address, size, and the value that was written.
    pub seen: Vec<(u32, u8, Option<u32>)>,
    pub level: u8,
    pub resets: u32,
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        match page {
            0..=0xFE => Map::Ram(page << 12),
            0xFF => Map::Rom(page << 12),
            _ => Map::Bus,
        }
    }

    fn read(&mut self, _: &mut [u8], at: u32, size: u8, _: &mut u64) -> Option<u32> {
        self.seen.push((at, size, None));
        (at >> 12 == DEVICE >> 12).then_some(0xA1B2_C3D4 >> (32 - (8 << size)))
    }

    fn write(&mut self, _: &mut [u8], at: u32, size: u8, value: u32, _: &mut u64) -> Option<()> {
        self.seen.push((at, size, Some(value)));
        (at >> 12 == DEVICE >> 12).then_some(())
    }

    fn after(&mut self) -> After {
        After { level: self.level, away: false }
    }

    fn reset(&mut self) {
        self.resets += 1;
    }
}

pub type Machine = Cpu<Board>;

pub fn words(cpu: &mut Machine, at: u32, code: &[u16]) {
    for (i, w) in code.iter().enumerate() {
        cpu.mem[at as usize + 2 * i..][..2].copy_from_slice(&w.to_be_bytes());
    }
}

pub fn set(cpu: &mut Machine, at: u32, value: u32) {
    cpu.mem[at as usize..][..4].copy_from_slice(&value.to_be_bytes());
}

pub fn long(cpu: &Machine, at: u32) -> u32 {
    u32::from_be_bytes(cpu.mem[at as usize..][..4].try_into().unwrap())
}

pub fn word(cpu: &Machine, at: u32) -> u16 {
    (long(cpu, at) >> 16) as u16
}

/// Ready to run this, as the supervisor. All handlers are RTE, behind something that nobody runs.
pub fn machine(code: &[u16]) -> Machine {
    let mut cpu = Cpu::new(Board::default(), vec![0; 1 << 20]);
    set(&mut cpu, 0, STACK);
    set(&mut cpu, 4, CODE);
    for n in 2..256 {
        set(&mut cpu, 4 * n, HANDLERS + 16 * n);
        words(&mut cpu, HANDLERS + 16 * n, &[0x4E73]);
    }
    words(&mut cpu, CODE, code);
    cpu.reset();
    cpu
}

/// The number of the exception whose handler comes next.
pub fn exception(cpu: &Machine) -> Option<u32> {
    let at = cpu.pc().wrapping_sub(HANDLERS);
    (at < 0x1000 && at & 15 == 0).then_some(at / 16)
}

pub fn steps(cpu: &mut Machine, n: usize) {
    (0..n).for_each(|_| cpu.step());
}

/// The words of the frame on the stack.
pub fn frame(cpu: &Machine, count: u32) -> Vec<u16> {
    (0..count).map(|i| word(cpu, cpu.a(7) + 2 * i)).collect()
}
