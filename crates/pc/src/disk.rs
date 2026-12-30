//! A hard disk at the first IDE port. What is on it is not here: whoever runs the machine sees in [`Disk::asked`] what is wanted, and the
//! processor stands still until [`Disk::answer`]. So the time that the card or a file needs is none for the machine.

use alloc::vec::Vec;

use luneo_beam_pc486::keep::{Keep, Keeper};
use luneo_beam_pc486::kept;

pub const SECTOR: usize = 512;

/// Whole sectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Read { from: u64, len: usize },
    Write { from: u64, data: Vec<u8> },
}

const BUSY: u8 = 0x80;
const READY: u8 = 0x40;
const SEEK_DONE: u8 = 0x10;
const DATA: u8 = 8;
const ERROR: u8 = 1;

const NOT_FOUND: u8 = 0x10;
const ABORTED: u8 = 4;

/// Until a command is done, in µs.
const START: u64 = 300;

#[derive(Clone)]
pub struct Disk {
    pub sectors: u32,
    /// Heads and sectors of a track, as somebody has set them.
    heads: u8,
    track: u8,
    /// Features, count, sector, cylinder low and high, drive and head.
    r: [u8; 6],
    error: u8,
    status: u8,
    command: u8,
    /// Sectors between two interrupts.
    several: u8,
    /// What goes over the port: for reading what is still to come, for writing what has come.
    data: Vec<u8>,
    at: usize,
    /// Where the sectors of the command begin, and how many bytes they are.
    from: u64,
    len: usize,
    asked: Option<Asked>,
    done: u64,
    quiet: bool,
    in_reset: bool,
    asks: bool,
}

kept!(Disk { sectors heads track r error status command several data at from len asked done quiet in_reset asks });

impl Default for Asked {
    fn default() -> Self {
        Asked::Read { from: 0, len: 0 }
    }
}

impl Keep for Asked {
    fn keep(&mut self, k: &mut Keeper) {
        let (mut from, mut len, mut data) = match self {
            Asked::Read { from, len } => (*from, *len, None),
            Asked::Write { from, data } => (*from, 0, Some(core::mem::take(data))),
        };
        from.keep(k);
        len.keep(k);
        data.keep(k);
        k.refuse_if(len > 256 * SECTOR);
        *self = match data {
            None => Asked::Read { from, len },
            Some(data) => Asked::Write { from, data },
        };
    }
}

impl Disk {
    pub fn new(sectors: u32) -> Self {
        Self {
            sectors: sectors.min(0x0FFF_FFFF),
            heads: 16,
            track: 63,
            r: [0, 1, 1, 0, 0, 0],
            error: 1,
            status: READY | SEEK_DONE,
            command: 0,
            several: 1,
            data: Vec::new(),
            at: 0,
            from: 0,
            len: 0,
            asked: None,
            done: !0,
            quiet: false,
            in_reset: false,
            asks: false,
        }
    }

    fn cylinders(&self) -> u16 {
        (self.sectors / (16 * 63)).min(16383) as u16
    }

    fn is_chosen(&self) -> bool {
        self.r[5] & 0x10 == 0
    }

    pub fn asked(&self) -> Option<&Asked> {
        self.asked.as_ref()
    }

    /// `None`: it didn't work.
    pub fn answer(&mut self, data: Option<&[u8]>, now: u64) {
        match (self.asked.take(), data) {
            (Some(Asked::Read { len, .. }), Some(data)) if data.len() == len => {
                (self.data, self.at) = (data.to_vec(), 0);
                self.done = now + START;
            }
            (Some(Asked::Write { .. }), Some(_)) => {
                self.data.clear();
                self.done = now + START;
            }
            _ => self.fail(0x40),
        }
    }

    fn fail(&mut self, error: u8) {
        self.data.clear();
        (self.status, self.error, self.asks, self.done, self.at) = (READY | SEEK_DONE | ERROR, error, true, !0, 0);
    }

    fn finish(&mut self) {
        (self.status, self.error, self.asks, self.done) = (READY | SEEK_DONE, 0, true, !0);
    }

    /// The first sector that is meant, if there is such a one.
    fn place(&self) -> Option<u64> {
        let [_, _, sector, low, high, head] = self.r.map(|r| r as u64);
        let at = if head & 0x40 != 0 {
            (head & 15) << 24 | high << 16 | low << 8 | sector
        } else {
            if sector == 0 || sector > self.track as u64 || head & 15 >= self.heads as u64 {
                return None;
            }
            ((high << 8 | low) * self.heads as u64 + (head & 15)) * self.track as u64 + sector - 1
        };
        (at < self.sectors as u64).then_some(at)
    }

    /// Leaves the place of the last sector in the registers.
    fn set_place(&mut self, at: u64) {
        if self.r[5] & 0x40 != 0 {
            (self.r[2], self.r[3], self.r[4]) = (at as u8, (at >> 8) as u8, (at >> 16) as u8);
            self.r[5] = self.r[5] & 0xF0 | (at >> 24) as u8 & 15;
        } else {
            let (track, head) = (self.track as u64, self.heads as u64);
            self.r[2] = (at % track + 1) as u8;
            self.r[5] = self.r[5] & 0xF0 | (at / track % head) as u8;
            let cylinder = at / track / head;
            (self.r[3], self.r[4]) = (cylinder as u8, (cylinder >> 8) as u8);
        }
        self.r[1] = 0;
    }

    fn begin(&mut self, command: u8, now: u64) {
        (self.command, self.error, self.asks) = (command, 0, false);
        self.data.clear();
        self.at = 0;
        let count = if self.r[1] == 0 { 256 } else { self.r[1] as u64 };
        let place = self.place().filter(|at| at + count <= self.sectors as u64);
        match command {
            0x20 | 0x21 | 0xC4 | 0x30 | 0x31 | 0xC5 | 0x40 | 0x41 => {
                let Some(from) = place else { return self.fail(NOT_FOUND) };
                (self.from, self.len) = (from, count as usize * SECTOR);
                if command & 0xFE == 0x40 {
                    self.set_place(from + count - 1);
                    self.done = now + START;
                    self.status = BUSY;
                } else if matches!(command, 0x30 | 0x31 | 0xC5) {
                    self.status = READY | SEEK_DONE | DATA;
                } else {
                    self.asked = Some(Asked::Read { from, len: self.len });
                    self.status = BUSY;
                }
            }
            0xEC => {
                self.data = self.about();
                self.done = now + START;
                self.status = BUSY;
            }
            // It checks itself, and says that all is well.
            0x90 => {
                self.r = [0, 1, 1, 0, 0, 0];
                self.finish();
                self.error = 1;
            }
            0x91 => {
                (self.heads, self.track) = ((self.r[5] & 15) + 1, self.r[1].max(1));
                self.finish();
            }
            0xC6 if self.r[1].is_power_of_two() && self.r[1] <= 16 => {
                self.several = self.r[1];
                self.finish();
            }
            0xE5 => {
                self.r[1] = 0xFF;
                self.finish();
            }
            0x10..=0x1F | 0x70..=0x7F | 0xE0..=0xE3 | 0xE7 | 0xEF => self.finish(),
            _ => self.fail(ABORTED),
        }
    }

    /// 256 words about itself.
    fn about(&self) -> Vec<u8> {
        let mut words = [0u16; 256];
        let cylinders = self.cylinders();
        (words[0], words[1], words[3], words[4], words[5], words[6]) = (0x0040, cylinders, 16, 63 * 512, 512, 63);
        let mut text = |at: usize, len: usize, text: &[u8]| {
            for i in 0..len {
                let c = |i: usize| text.get(i).copied().unwrap_or(b' ') as u16;
                words[at + i] = c(2 * i) << 8 | c(2 * i + 1);
            }
        };
        text(10, 10, b"0001");
        text(23, 4, b"1.0");
        text(27, 20, b"LUNEO BEAM DISK");
        let now = cylinders as u32 * 16 * 63;
        (words[47], words[49], words[51], words[53]) = (0x8010, 0x0200, 0x0200, 1);
        (words[54], words[55], words[56], words[57], words[58]) = (cylinders, 16, 63, now as u16, (now >> 16) as u16);
        words[59] = 0x100 | self.several as u16;
        (words[60], words[61]) = (self.sectors as u16, (self.sectors >> 16) as u16);
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Bytes between two interrupts.
    fn piece(&self) -> usize {
        if matches!(self.command, 0xC4 | 0xC5) { self.several as usize * SECTOR } else { SECTOR }
    }

    /// Port 1F0h, 2 or 4 bytes.
    pub fn read_data(&mut self, bytes: usize) -> u32 {
        if self.status & DATA == 0 || !self.is_chosen() || self.at + bytes > self.data.len() {
            return 0xFFFF_FFFF;
        }
        let v = (0..bytes).fold(0, |v, i| v | (self.data[self.at + i] as u32) << (8 * i));
        self.at += bytes;
        if self.at == self.data.len() {
            if self.command != 0xEC {
                self.set_place(self.from + (self.len / SECTOR) as u64 - 1);
            }
            self.status = READY | SEEK_DONE;
        } else if self.at.is_multiple_of(self.piece()) {
            self.asks = true;
        }
        v
    }

    pub fn write_data(&mut self, v: u32, bytes: usize) {
        if self.status & DATA == 0 || !self.is_chosen() || !matches!(self.command, 0x30 | 0x31 | 0xC5) {
            return;
        }
        self.data.extend_from_slice(&v.to_le_bytes()[..bytes]);
        if self.data.len() >= self.len {
            self.set_place(self.from + (self.len / SECTOR) as u64 - 1);
            self.status = BUSY;
            self.asked = Some(Asked::Write { from: self.from, data: core::mem::take(&mut self.data) });
        } else if self.data.len().is_multiple_of(self.piece()) {
            self.asks = true;
        }
    }

    /// Ports 1F1h to 1F7h, and 3F6h as number 8.
    pub fn write(&mut self, at: u16, v: u8, now: u64) {
        match at {
            1..=6 => {
                if self.status & BUSY == 0 {
                    self.r[at as usize - 1] = v;
                }
            }
            7 if self.is_chosen() && !self.in_reset && self.status & BUSY == 0 => self.begin(v, now),
            8 => {
                self.quiet = v & 2 != 0;
                let reset = v & 4 != 0;
                if self.in_reset && !reset {
                    let (sectors, quiet) = (self.sectors, self.quiet);
                    *self = Self { quiet, ..Self::new(sectors) };
                }
                self.in_reset = reset;
                if reset {
                    (self.status, self.asked, self.asks, self.done) = (BUSY, None, false, !0);
                }
            }
            _ => {}
        }
    }

    pub fn read(&mut self, at: u16, now: u64) -> u8 {
        self.advance(now);
        if !self.is_chosen() && at != 6 {
            return 0;
        }
        match at {
            1 => self.error,
            2..=5 => self.r[at as usize - 1],
            6 => self.r[5] | 0xA0,
            _ => {
                if at == 7 {
                    self.asks = false;
                }
                self.status
            }
        }
    }

    pub fn advance(&mut self, now: u64) {
        if now < self.done {
            return;
        }
        self.finish();
        if !self.data.is_empty() {
            self.status |= DATA;
        }
    }

    /// Line 14.
    pub fn asks(&self) -> bool {
        self.asks && !self.quiet && self.is_chosen()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes() {
        let mut d = Disk::new(20_000);
        // Cylinder 1, head 2, sector 3 is 1008 + 126 + 2.
        for (at, v) in [(2, 2), (3, 3), (4, 1), (5, 0), (6, 0xA2), (7, 0x20)] {
            d.write(at, v, 0);
        }
        assert_eq!(d.asked(), Some(&Asked::Read { from: 1136, len: 1024 }));
        let data: Vec<u8> = (0..1024).map(|i| (i / 4) as u8).collect();
        d.answer(Some(&data), 0);
        assert_eq!(d.read(7, 1), BUSY);
        assert!(d.read(7, START) & DATA != 0);
        let got: Vec<u8> = (0..512).flat_map(|_| (d.read_data(2) as u16).to_le_bytes()).collect();
        assert!(got == data && d.asks() && d.read(7, START) & DATA == 0 && !d.asks());
        assert_eq!(d.read(3, START), 4);
        // The same by number.
        for (at, v) in [(2, 1), (3, 0x70), (4, 4), (5, 0), (6, 0xE0), (7, 0x30)] {
            d.write(at, v, 0);
        }
        (0..128).for_each(|i| d.write_data(i, 4));
        assert!(matches!(d.asked(), Some(Asked::Write { from: 1136, data }) if data.len() == 512 && data[4] == 1));
        // Behind the end.
        d.answer(Some(&[]), 0);
        d.advance(START);
        for (at, v) in [(3, 0x20), (4, 0x4E), (7, 0x20)] {
            d.write(at, v, 0);
        }
        assert!(d.asked().is_none() && d.read(1, 0) == NOT_FOUND);
    }
}
