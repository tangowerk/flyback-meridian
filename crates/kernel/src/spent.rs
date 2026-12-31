//! What the processors spend their time with, for `ps` and `top`: core 0 by the parts of its main loop, core 1 by the guests that it works for.
//! Measured in ticks of the timer: reading it costs next to nothing, a division would be more than that.

use crate::heap;
use core::{
    arch::asm,
    sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
};

/// A part of the system.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Shell,
    Drawing,
    Sound,
    Network,
    Ssh,
    Usb,
    Bluetooth,
    /// All else.
    Kernel,
}

pub const PARTS: [(Part, &str); 8] = [
    (Part::Shell, "shell"), (Part::Drawing, "drawing"), (Part::Sound, "sound"), (Part::Network, "network"),
    (Part::Ssh, "ssh"), (Part::Usb, "usb"), (Part::Bluetooth, "bluetooth"), (Part::Kernel, "kernel"),
];

/// Core 0 asks everybody again and again whether there is something to do. What is over sooner was only the question.
const ASKED_US: u64 = 12;

/// Ticks since the start, and thousandths of the last second.
struct Sum(AtomicU64, AtomicU32);

impl Sum {
    fn read(&self, more: u64) -> (u64, u32) {
        (micros(self.0.load(Relaxed) + more), self.1.load(Relaxed))
    }
}

static OF_PARTS: [Sum; PARTS.len()] = [const { Sum(AtomicU64::new(0), AtomicU32::new(0)) }; PARTS.len()];
static OF_ROOMS: [Sum; heap::ROOMS] = [const { Sum(AtomicU64::new(0), AtomicU32::new(0)) }; heap::ROOMS];
/// Since when core 1 is with a guest, 0 if it isn't, and with which one.
static SINCE: AtomicU64 = AtomicU64::new(0);
static ROOM: AtomicU64 = AtomicU64::new(0);

fn ticks() -> u64 {
    let count: u64;
    // SAFETY: reads a system register.
    unsafe { asm!("mrs {}, cntpct_el0", out(reg) count, options(nomem, nostack)) };
    count
}

/// Ticks per second.
fn frequency() -> u64 {
    let frequency: u64;
    // SAFETY: as above.
    unsafe { asm!("mrs {}, cntfrq_el0", out(reg) frequency, options(nomem, nostack)) };
    frequency.max(1)
}

fn micros(ticks: u64) -> u64 {
    (ticks as u128 * 1_000_000 / frequency() as u128) as u64
}

/// Ticks that core 1 has been with the guest in this room and hasn't come back: long for one that hangs.
fn since(room: usize, now: u64) -> u64 {
    let since = SINCE.load(Relaxed);
    if since > 0 && ROOM.load(Relaxed) as usize == room { now.saturating_sub(since) } else { 0 }
}

/// Of the main loop.
pub struct Meter {
    last: u64,
    least: u64,
    spent: [u64; PARTS.len()],
    /// Something was done in this turn.
    any: bool,
    /// When the second began that is measured now, and what all had then.
    second: u64,
    parts: [u64; PARTS.len()],
    rooms: [u64; heap::ROOMS],
}

impl Default for Meter {
    fn default() -> Self {
        let now = ticks();
        Self { last: now, least: frequency() * ASKED_US / 1_000_000, spent: Default::default(), any: true, second: now, parts: Default::default(), rooms: Default::default() }
    }
}

impl Meter {
    /// Everything since the last call was this.
    pub fn done(&mut self, part: Part) {
        let now = ticks();
        let took = now.wrapping_sub(core::mem::replace(&mut self.last, now));
        if took >= self.least {
            self.spent[part as usize] += took;
            self.any = true;
        }
    }

    /// Everything since the last call was nothing.
    pub fn skip(&mut self) {
        self.last = ticks();
    }

    /// Once in every turn: whether something was done in it.
    pub fn turn(&mut self) -> bool {
        self.sum_up();
        core::mem::take(&mut self.any)
    }

    fn sum_up(&mut self) {
        let passed = self.last.wrapping_sub(self.second);
        if passed < frequency() {
            return;
        }
        self.second = self.last;
        let share = |now: u64, before: &mut u64| (now.saturating_sub(core::mem::replace(before, now)) * 1000 / passed).min(1000) as u32;
        for ((sum, now), before) in OF_PARTS.iter().zip(self.spent).zip(&mut self.parts) {
            sum.0.store(now, Relaxed);
            sum.1.store(share(now, before), Relaxed);
        }
        for (room, (sum, before)) in OF_ROOMS.iter().zip(&mut self.rooms).enumerate() {
            sum.1.store(share(sum.0.load(Relaxed) + since(room, self.last), before), Relaxed);
        }
    }
}

/// Core 1 goes to the guest in this room.
pub fn enters(room: usize) {
    ROOM.store(room as u64, Relaxed);
    SINCE.store(ticks(), Relaxed);
}

/// It is back.
pub fn leaves(room: usize) {
    let took = ticks().saturating_sub(SINCE.swap(0, Relaxed));
    if let Some(sum) = OF_ROOMS.get(room) {
        sum.0.fetch_add(took, Relaxed);
    }
}

/// It was stopped there and doesn't come back.
pub fn stopped() {
    SINCE.store(0, Relaxed);
}

/// Another one moves into this room.
pub fn begins(room: usize) {
    if let Some(sum) = OF_ROOMS.get(room) {
        (sum.0.store(0, Relaxed), sum.1.store(0, Relaxed));
    }
}

/// Microseconds since the start, and thousandths of a processor in the last second.
pub fn of_part(part: Part) -> (u64, u32) {
    OF_PARTS[part as usize].read(0)
}

pub fn of_room(room: usize) -> (u64, u32) {
    OF_ROOMS.get(room).map_or((0, 0), |sum| sum.read(since(room, ticks())))
}
