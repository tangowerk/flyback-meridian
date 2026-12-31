//! The sound chip: two queues of 1024 bytes, left and right, played 22257 times a second.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::TICKS;

/// Samples a second.
pub const RATE: u64 = 22_257;
const ROOM: usize = 0x400;
const HALF: usize = 0x200;
/// What nobody has fetched, at most: a tenth of a second.
const KEPT: usize = RATE as usize / 10;

#[derive(Clone, Debug)]
pub struct Sound {
    regs: Vec<u8>,
    queues: [VecDeque<u8>; 2],
    last: [u8; 2],
    /// Samples played since the beginning.
    done: u64,
    /// Queues that have fallen below half or are empty since the last look, and those that were above.
    pub news: bool,
    pub out: Vec<[i16; 2]>,
}

impl Default for Sound {
    fn default() -> Self {
        Self { regs: alloc::vec![0; 0x800], queues: Default::default(), last: [0x80; 2], done: 0, news: false, out: Vec::new() }
    }
}

impl Sound {
    fn is_playing(&self) -> bool {
        self.regs[1] & 3 == 1
    }

    fn flags(&self) -> u8 {
        let of = |q: &VecDeque<u8>| (q.len() < HALF) as u8 | ((q.is_empty() || q.len() >= ROOM) as u8) << 1;
        of(&self.queues[0]) | of(&self.queues[1]) << 2
    }

    pub fn look(&mut self, now: u64) {
        let end = now * RATE / TICKS;
        if !self.is_playing() {
            self.done = end;
            return;
        }
        while self.done < end {
            self.done += 1;
            for i in 0..2 {
                let q = &mut self.queues[i];
                if let Some(v) = q.pop_front() {
                    self.last[i] = v;
                    self.news |= (q.is_empty() || q.len() == HALF - 1) && self.regs[0x709 + 0x20 * i] & 1 == 0;
                }
            }
            let volume = (self.regs[6] >> 5) as i32;
            if self.out.len() < KEPT {
                self.out.push(self.last.map(|v| ((v as i32 - 0x80) * 256 * volume / 7) as i16));
            }
        }
    }

    /// When a queue comes to half or its end.
    pub fn next(&self) -> u64 {
        if !self.is_playing() {
            return u64::MAX;
        }
        let of = |q: &VecDeque<u8>| if q.is_empty() { u64::MAX } else { (if q.len() >= HALF { q.len() - HALF + 1 } else { q.len() }) as u64 };
        let samples = of(&self.queues[0]).min(of(&self.queues[1]));
        if samples == u64::MAX { samples } else { (self.done + samples) * TICKS / RATE + 1 }
    }

    pub fn read(&mut self, at: u32, now: u64) -> u8 {
        self.look(now);
        match at {
            0x800 => 0xBB,
            0x804 => {
                self.news = false;
                self.flags()
            }
            _ => self.regs.get(at.wrapping_sub(0x800) as usize).copied().unwrap_or(0),
        }
    }

    pub fn write(&mut self, at: u32, v: u8, now: u64) {
        self.look(now);
        let q = &mut self.queues[(at >> 10 & 1) as usize];
        match at {
            0..0x800 if q.len() < ROOM => q.push_back(v),
            0..0x800 => {}
            _ => {
                self.regs[(at & 0x7FF) as usize] = v;
                if at == 0x803 && v & 0x80 != 0 || at == 0x801 && v & 3 != 1 {
                    self.queues.iter_mut().for_each(VecDeque::clear);
                    self.last = [0x80; 2];
                    self.news = false;
                }
                // Whoever lets a queue interrupt that has room is told so at once: that is how the Sound Manager begins.
                if matches!(at, 0x801 | 0xF09 | 0xF29) && self.is_playing() {
                    self.news |= (0..2).any(|i| self.regs[0x709 + 0x20 * i] & 1 == 0 && self.queues[i].len() < HALF);
                }
            }
        }
    }
}
