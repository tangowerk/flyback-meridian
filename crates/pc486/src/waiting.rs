//! Programs wait a lot: for the clock, for a key, for the picture. If after some instructions everything is as it was, registers and memory, and
//! nothing outside was asked, then the same happens again and again until something comes from outside: so these rounds needn't be run, only
//! counted. It is exactly what would have happened, whenever somebody looks for it.

use alloc::vec::Vec;

use crate::blocks::Step;
use crate::flags::Flags;
use crate::fpu::Fpu;
use crate::segments::Segment;
use crate::{Bus, Cpu};

/// So many blocks are looked at, and where a round may begin.
const MOST: u32 = 256;
const BEGINS: [u32; 3] = [12, 48, 112];
/// Places in memory that a round writes to.
const NOTES: usize = 128;
/// They are found again by their address in a table this large, of which half stays free.
const FOUND: usize = 2 * NOTES;
/// After that many failures in a row it is tried only at every so many calls.
const SELDOM: u32 = 16;
/// Whoever asks something outside so often isn't waiting, or at least not in a way that is seen here.
const TOUCHES: u32 = 6;

/// All that decides what a program does next, but for the memory.
#[derive(PartialEq)]
struct Moment {
    eip: u32,
    r: [u32; 16],
    flags: Flags,
    seg: [Segment; 8],
    stack: u32,
    user: usize,
    cpl: u8,
    lines: [bool; 6],
    control: [u32; 4],
    dr: [u32; 8],
    tr: [u32; 8],
    tables: [(u32, u32); 2],
    system: [Segment; 2],
    fpu: Fpu,
}

/// When to look again.
#[derive(Clone, Default)]
pub(crate) struct Patience {
    left: u32,
    failures: u32,
    /// Places in `mem`, 4 bytes each, and what was there.
    notes: Vec<(u32, u32)>,
    /// Their addresses, each at the first free place from its own on.
    noted: Noted,
    /// Blocks of a round when it waited the last time, else 0. Then it still does so most of the time.
    round: u32,
}

#[derive(Clone)]
struct Noted([u32; FOUND]);

impl Default for Noted {
    fn default() -> Self {
        // No address of 4 bytes.
        Self([!0; FOUND])
    }
}

impl<B: Bus> Cpu<B> {
    fn moment(&self) -> Moment {
        Moment {
            eip: self.eip,
            r: self.r,
            flags: self.flags.clone(),
            seg: self.seg,
            stack: self.stack,
            user: self.user,
            cpl: self.cpl,
            lines: [self.intr, self.shadow, self.halted, self.task_is_wide, self.fpu_error, self.quiet],
            control: [self.cr0, self.cr2, self.cr3, self.a20],
            dr: self.dr,
            tr: self.tr,
            tables: [self.gdt, self.idt],
            system: [self.ldt, self.task],
            fpu: self.fpu.clone(),
        }
    }

    /// Behind an IN AL,DX: if the program asks this port again and again until a bit is another one, and it will stay as it is for a while,
    /// these rounds are only counted. `took`: what the port has cost.
    #[inline]
    pub(crate) fn ask_again(&mut self, o: Step<B>, port: u16, v: u32, took: u64) {
        // Nobody may want to look around before the next block.
        if self.count >= self.chain {
            return;
        }
        let steady = self.bus.steady_for(port, self.count);
        if steady > 0
            && let Some(instructions) = self.asks_until(o, v)
        {
            let round = instructions + took;
            self.count += (steady.min(self.chain - self.count) - 1) / round * round;
        }
    }

    /// Whether the block that runs is nothing but [MOV DX,n;] IN AL,DX; TEST AL,n; JZ or JNZ to its beginning, and goes on with this value:
    /// how many instructions that are.
    fn asks_until(&self, o: Step<B>, v: u32) -> Option<u64> {
        let (begin, count) = self.blocks.now()?;
        let next = o.next as usize;
        let block = self.mem.get(begin..begin + next + 4)?;
        let before = match (o.len, next) {
            (1, 1) => 0,
            // The number has 2 or 4 bytes: either way there is nothing else.
            (1, 4 | 6) if block[0] == 0xBA && count == 4 => 1,
            _ => return None,
        };
        let [test, bits, jump, by] = block[next..] else { return None };
        let goes_on = match jump {
            0x74 => v as u8 & bits == 0,
            0x75 => v as u8 & bits != 0,
            _ => false,
        };
        (test == 0xA8 && goes_on && by as i8 as isize == -(next as isize + 4) && count == before + 3).then_some(count)
    }

    fn word(&self, at: u32) -> u32 {
        self.mem.get(at as usize..at as usize + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Before something is written there.
    pub(crate) fn note(&mut self, at: u32, bytes: u32) {
        for at in [at & !3, (at + bytes - 1) & !3] {
            let mut place = at as usize / 4 % FOUND;
            while ![at, !0].contains(&self.patience.noted.0[place]) {
                place = (place + 1) % FOUND;
            }
            if self.patience.noted.0[place] == at {
                continue;
            }
            if self.patience.notes.len() == NOTES {
                self.touched = true;
                return;
            }
            self.patience.noted.0[place] = at;
            let was = self.word(at);
            self.patience.notes.push((at, was));
        }
    }

    /// Runs a little, and if the program only waits, `count` is close to `until` afterwards.
    pub(crate) fn wait(&mut self) {
        if self.patience.left > 0 {
            self.patience.left -= 1;
            return;
        }
        self.see_writes();
        self.watching = true;
        let found = self.is_waiting();
        self.watching = false;
        let p = &mut self.patience;
        p.failures = if found { 0 } else { (2 * p.failures + 1).min(SELDOM) };
        p.left = p.failures;
    }

    fn is_waiting(&mut self) -> bool {
        let (mut begin, mut from) = (self.moment(), self.count);
        self.forget_notes();
        let round = core::mem::take(&mut self.patience.round);
        // Right from the beginning if it is known what to look for, and again if there was something else before.
        let begins = if round > 0 { [round, 2 * round + 12, MOST] } else { BEGINS };
        let (mut touches, mut began) = (0, 0);
        for n in 0..MOST {
            if !self.turn::<true>() {
                return false;
            }
            touches += self.touched as u32;
            if touches == TOUCHES {
                return false;
            }
            if self.touched || begins.contains(&n) {
                (begin, from) = (self.moment(), self.count);
                self.forget_notes();
                began = n + 1;
            } else if self.eip == begin.eip && self.r == begin.r && self.count < self.until && self.moment() == begin && self.patience.notes.iter().all(|n| self.word(n.0) == n.1) {
                let round = self.count - from;
                self.count += (self.until - 1 - self.count) / round.max(1) * round;
                self.patience.round = n + 1 - began;
                return true;
            }
        }
        false
    }

    fn forget_notes(&mut self) {
        self.patience.notes.clear();
        self.patience.noted = Noted::default();
        self.touched = false;
    }
}
