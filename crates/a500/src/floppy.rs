//! The disk drives and the part of Paula that reads from them. A track is made from the 11 sectors of the image as the disk
//! would have it, when the head gets there.

use alloc::{sync::Arc, vec::Vec};

use crate::board::{Board, NEVER, Taken, slot};
use crate::state::{kept, kept_kinds};

pub const DISK_SIZE: usize = 80 * 2 * 11 * 512;
const TRACK: usize = 12_668;
/// Colour clocks per byte: 300 turns a minute.
const BYTE: u64 = 56;
const MS: u64 = crate::paula::CLOCK / 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Off,
    /// Until the word of DSKSYNC comes by.
    Waits,
    Reads,
}

#[derive(Clone, Debug)]
pub struct Controller {
    /// When the next byte has passed the head.
    pub at: u64,
    pub pt: u32,
    pub sync: u16,
    length: u16,
    state: State,
    shift: u16,
    bits: u8,
    fifo: [u8; 6],
    held: usize,
    /// The last byte, and that nobody has read it.
    byte: u16,
    synced: u64,
    /// Port B of the second CIA.
    lines: u8,
}

impl Default for Controller {
    fn default() -> Self {
        Self { at: NEVER, pt: 0, sync: 0, length: 0, state: State::Off, shift: 0, bits: 0, fifo: [0; 6], held: 0, byte: 0, synced: 0, lines: 0xFF }
    }
}

#[derive(Clone)]
pub struct Drive {
    /// It is there.
    pub connected: bool,
    pub disk: Option<Arc<[u8]>>,
    cylinder: usize,
    side: usize,
    pub motor: bool,
    /// Since when it runs or stands.
    since: u64,
    selected: bool,
    /// The disk was changed, and no step was made after it.
    changed: bool,
    stepped: u64,
    track: Vec<u8>,
    track_is: usize,
    offset: usize,
}

/// The even and the odd bits of a block apart, with room for the clock bits.
fn halves(block: &[u8], out: &mut Vec<u8>) {
    out.extend(block.iter().map(|b| b >> 1 & 0x55));
    out.extend(block.iter().map(|b| b & 0x55));
}

fn sum(coded: &[u8]) -> [u8; 4] {
    coded.as_chunks::<4>().0.iter().fold([0; 4], |s, c| core::array::from_fn(|i| s[i] ^ c[i]))
}

/// A clock bit is set between two zeros.
fn with_clock(track: &mut [u8]) {
    let mut before = 0u8;
    for b in track {
        if *b & 0xAA == 0 {
            let data = *b as u16 | (before as u16 & 1) << 8;
            *b |= (!(data << 1 | data >> 1) & 0xAA) as u8;
        }
        before = *b;
    }
}

pub(crate) fn encode(disk: &[u8], track: usize, out: &mut Vec<u8>) {
    out.clear();
    for sector in 0..11 {
        let from = out.len();
        out.extend([0, 0, 0, 0, 0x44, 0x89, 0x44, 0x89]);
        halves(&[0xFF, track as u8, sector as u8, 11 - sector as u8], out);
        halves(&[0; 16], out);
        let head = sum(&out[from + 8..]);
        halves(&head.map(|_| 0), out);
        let at = out.len() - 8;
        (0..4).for_each(|i| (out[at + i], out[at + 4 + i]) = (0, head[i] & 0x55));
        out.extend([0; 8]);
        let start = (track * 11 + sector) * 512;
        let empty = [0; 512];
        halves(disk.get(start..start + 512).unwrap_or(&empty), out);
        let data = sum(&out[from + 64..]);
        (0..4).for_each(|i| out[from + 60 + i] = data[i] & 0x55);
        // The mark breaks the rule on purpose: it is left out.
        with_clock(&mut out[from..from + 4]);
        with_clock(&mut out[from + 8..]);
        if out[from + 7] & 1 != 0 {
            out[from + 8] &= 0x7F;
        }
    }
    out.resize(TRACK, 0xAA);
}

impl Controller {
    pub(crate) fn fits(&self) -> bool {
        self.held <= self.fifo.len() && self.bits < 8
    }
}

impl Drive {
    pub(crate) fn fits(&self) -> bool {
        self.cylinder <= 83 && self.side <= 1 && self.offset < TRACK
    }

    pub fn new(connected: bool) -> Self {
        Self {
            connected,
            disk: None,
            cylinder: 0,
            side: 0,
            motor: false,
            since: 0,
            selected: false,
            changed: true,
            stepped: 0,
            track: Vec::new(),
            track_is: usize::MAX,
            offset: 0,
        }
    }

    pub fn insert(&mut self, disk: Option<Arc<[u8]>>) {
        self.disk = disk;
        self.changed = true;
        self.track_is = usize::MAX;
    }

    /// The disk that is in it all along, as after a state was loaded.
    pub fn holds(&mut self, disk: Option<Arc<[u8]>>) {
        (self.disk, self.track_is) = (disk, usize::MAX);
    }

    /// Where the head is.
    pub fn track(&self) -> usize {
        2 * self.cylinder + self.side
    }

    fn turns(&self) -> bool {
        self.connected && self.selected && self.motor
    }

    fn step(&mut self, now: u64, out: bool) {
        if self.disk.is_some() {
            self.changed = false;
        }
        if now - self.stepped < MS / 25 {
            return;
        }
        self.stepped = now;
        self.cylinder = if out { self.cylinder.saturating_sub(1) } else { (self.cylinder + 1).min(83) };
    }

    /// The next byte under the head, and whether the disk begins anew.
    fn read(&mut self) -> (u8, bool) {
        let Some(disk) = &self.disk else { return (0, false) };
        let track = 2 * self.cylinder + self.side;
        if self.track_is != track {
            encode(disk, track, &mut self.track);
            self.track_is = track;
        }
        let byte = self.track[self.offset];
        self.offset = (self.offset + 1) % TRACK;
        (byte, self.offset == 0)
    }
}

impl Board {
    /// The program waits for something from a disk.
    pub fn reads_disk(&self) -> bool {
        self.disk.state != State::Off
    }

    /// The lines /RDY, /TK0, /WPRO and /CHNG.
    pub(crate) fn drives_say(&self) -> u8 {
        let mut lines = 0x3C;
        for (i, d) in self.drives.iter().enumerate().filter(|(_, d)| d.connected && d.selected) {
            if !d.motor {
                // An outer drive tells its kind bit by bit: all ones; the inner one nothing.
                if i > 0 {
                    lines &= !0x20;
                }
            } else if d.disk.is_some() && self.now - d.since >= 380 * MS {
                lines &= !0x20;
            }
            if d.cylinder == 0 {
                lines &= !0x10;
            }
            // Nothing can be written yet.
            lines &= !8;
            if d.changed {
                lines &= !4;
            }
        }
        lines
    }

    /// Port B of the second CIA.
    pub(crate) fn drives_hear(&mut self, lines: u8) {
        let old = core::mem::replace(&mut self.disk.lines, lines);
        for (i, d) in self.drives.iter_mut().enumerate() {
            let select = 8 << i;
            d.selected = lines & select == 0;
            if old & select != 0 && d.selected {
                let motor = lines & 0x80 == 0 || old & 0x80 == 0;
                if d.motor != motor {
                    (d.motor, d.since) = (motor, self.now);
                }
            }
            if old & 1 == 0 && lines & 1 != 0 && old & select == 0 {
                d.step(self.now, lines & 2 != 0);
            }
            d.side = (lines & 4 == 0) as usize;
        }
        if self.disk.at == NEVER && self.drives.iter().any(Drive::turns) {
            self.disk.at = self.now + BYTE;
            self.soon(self.disk.at);
        }
    }

    pub(crate) fn disk_byte(&mut self) {
        let Some(drive) = self.drives.iter_mut().find(|d| d.turns()) else {
            self.disk.at = NEVER;
            return;
        };
        let (byte, index) = drive.read();
        self.disk.at += BYTE;
        if index {
            self.cias[1].flag(self.now);
        }
        self.disk.byte = 0x8000 | byte as u16;
        for i in (0..8).rev() {
            let d = &mut self.disk;
            d.shift = d.shift << 1 | (byte >> i & 1) as u16;
            d.bits += 1;
            if d.bits == 8 {
                d.bits = 0;
                if d.held == d.fifo.len() {
                    d.fifo.copy_within(2.., 0);
                    d.held -= 2;
                }
                d.fifo[d.held] = d.shift as u8;
                d.held += 1;
            }
            if d.shift == d.sync {
                d.synced = self.now;
                if d.state == State::Waits {
                    (d.bits, d.held, d.state) = (0, 0, State::Reads);
                }
                self.request(12);
            }
        }
    }

    /// One of the three slots of a line.
    pub(crate) fn disk_slot(&mut self) {
        let d = &mut self.disk;
        if d.state != State::Reads || d.held < 2 || d.length & 0x3FFF == 0 {
            return;
        }
        let word = u16::from_be_bytes([d.fifo[0], d.fifo[1]]);
        d.fifo.copy_within(2.., 0);
        d.held -= 2;
        d.length -= 1;
        let (at, over) = (d.pt, d.length & 0x3FFF == 0);
        d.pt = at.wrapping_add(2);
        self.taken = Taken::Slot(slot::DISK);
        self.set_chip(at, word);
        if over {
            self.disk.state = State::Off;
            self.request(1);
        }
    }

    /// DSKLEN: it has to be written twice.
    pub(crate) fn set_disk_length(&mut self, value: u16) {
        let waits = self.adkcon & 0x400 != 0;
        let d = &mut self.disk;
        let before = core::mem::replace(&mut d.length, value);
        if value & 0x8000 == 0 {
            (d.state, d.held) = (State::Off, 0);
        } else if before & 0x8000 != 0 {
            if value & 0x3FFF == 0 {
                self.request(1);
            } else if value & 0x4000 == 0 {
                (d.held, d.state) = (0, if waits { State::Waits } else { State::Reads });
            }
        }
    }

    pub(crate) fn disk_status(&mut self) -> u16 {
        let on = self.dma(0x10) && self.disk.state != State::Off;
        let d = &mut self.disk;
        let status = d.byte | (on as u16) << 14 | (d.length & 0x4000) >> 1 | ((self.now - d.synced <= 7) as u16) << 12;
        d.byte &= 0x7FFF;
        status
    }
}

kept_kinds!(State { Off Waits Reads });
kept!(Controller { at pt sync length state shift bits fifo held byte synced lines });
kept!(Drive { connected cylinder side motor since selected changed stepped offset; disk track track_is });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_can_be_read_back() {
        let disk: Vec<u8> = (0..DISK_SIZE).map(|i| (i * 7 + i / 512) as u8).collect();
        let mut track = Vec::new();
        encode(&disk, 33, &mut track);
        assert_eq!(track.len(), TRACK);
        for sector in 0..11 {
            let t = &track[sector * 1088..][..1088];
            assert_eq!(&t[..8], &[t[0], 0xAA, 0xAA, 0xAA, 0x44, 0x89, 0x44, 0x89]);
            let decode = |at: usize, n: usize| -> Vec<u8> { (0..n).map(|i| (t[at + i] & 0x55) << 1 | t[at + n + i] & 0x55).collect() };
            assert_eq!(decode(8, 4), [0xFF, 33, sector as u8, 11 - sector as u8]);
            assert_eq!(decode(64, 512), &disk[(33 * 11 + sector) * 512..][..512]);
            for (sum_at, from, to) in [(48, 8, 48), (56, 64, 1088)] {
                let s = sum(&t[from..to]).map(|b| b & 0x55);
                assert_eq!(decode(sum_at, 4), s);
            }
        }
        // Never two ones side by side, never more than three zeros between them, but for the marks.
        let bits: Vec<u8> = track[64..1088].iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).collect();
        assert!(bits.windows(2).all(|w| w != [1, 1]) && bits.windows(4).all(|w| w != [0; 4]));
    }
}
