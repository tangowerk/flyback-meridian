//! The chip for the floppy drive (SWIM 2), so far without a drive: its registers, and nothing at the lines.

use luneo_beam_keep::kept;

/// Half ticks for a byte at the speed of a disk with 1.4 MB: 16 µs.
const BYTE: u64 = 25;
/// Of the mode: a transfer goes on, and to the disk.
const MOVES: u8 = 8;
const WRITES: u8 = 0x10;

#[derive(Clone, Debug, Default)]
pub struct Floppy {
    /// When the bytes that were written are through, in half ticks: two at a time are on their way.
    through: u64,
    /// Read and written one after the other.
    parameters: [u8; 4],
    at: u8,
    phases: u8,
    setup: u8,
    mode: u8,
}

impl Floppy {
    pub fn read(&mut self, reg: u8, now: u64) -> u8 {
        match reg & 7 {
            3 => self.parameters[self.next()],
            4 => self.phases,
            5 => self.setup,
            // The older chip could be told by this bit to behave like its forerunner; this one can't.
            6 => self.mode | 0x40,
            // The drive's line is high, as nobody is there.
            7 if self.mode & (MOVES | WRITES) == MOVES | WRITES => {
                let left = self.through.saturating_sub(2 * now);
                0x0C | ((left <= BYTE) as u8) << 7 | ((left == 0) as u8) << 6
            }
            7 => 0x0C,
            _ => 0,
        }
    }

    fn next(&mut self) -> usize {
        let at = self.at as usize & 3;
        self.at = self.at.wrapping_add(1);
        at
    }

    pub fn write(&mut self, reg: u8, v: u8, now: u64) {
        match reg & 7 {
            0..=2 => self.through = self.through.max(2 * now) + BYTE,
            3 => {
                let at = self.next();
                self.parameters[at] = v;
            }
            4 => self.phases = v,
            5 => self.setup = v,
            // The mode's bits, to be cleared and to be set.
            6 => {
                self.mode &= !v;
                self.at = 0;
            }
            _ => self.mode |= v,
        }
    }
}

kept!(Floppy { through parameters at phases setup mode });
