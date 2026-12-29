//! A hard disk controller of our own: a card with a ROM (tools/amiga/driver.py) that a Kickstart 1.3 finds, and starts from. Its driver hands over
//! the address of an IORequest and waits; the work is done here. What is on the disk is not here: whoever runs the machine sees in [`Board::asked`]
//! what is wanted, and the processor stands still until [`Board::answer`]. So the time that the card or a file needs is none for the machine.

use alloc::vec::Vec;

use crate::board::Board;
use crate::state::kept;

static ROM: &[u8] = include_bytes!("driver.bin");
/// Where the ROM and the registers are in the card's 64 KB.
const ROM_AT: u32 = 0x1000;
const REQUEST: u32 = 0x4000;
const BUSY: u32 = 0x4004;
const LAST: u32 = 0x4008;

pub const SECTOR: usize = 512;
/// The usual one for images without a table of partitions: one head, 32 sectors.
const TRACK: u32 = 32;
/// Until it says that it is done, in colour clocks: 1 ms, and 890 KB a second.
const START: u64 = 3546;
const PER_BYTE: u64 = 4;

/// Of an IORequest.
mod io {
    pub const COMMAND: u32 = 28;
    pub const ERROR: u32 = 31;
    pub const ACTUAL: u32 = 32;
    pub const LENGTH: u32 = 36;
    pub const DATA: u32 = 40;
    pub const OFFSET: u32 = 44;
}

/// What programs are told.
const NO_COMMAND: u8 = -3i8 as u8;
const BAD_LENGTH: u8 = -4i8 as u8;
const BAD_ADDRESS: u8 = -5i8 as u8;
/// Something with the disk, nobody knows what.
const NOT_SPECIFIED: u8 = 20;

#[derive(Clone, Debug, Default)]
pub struct Controller {
    /// Where the card is, once the Kickstart has said so.
    base: Option<u32>,
    low: u8,
    /// The upper half of the address that is being written.
    high: u16,
    busy: u64,
    /// The IORequest that waits for its data.
    request: Option<u32>,
    pub sectors: u32,
}

kept!(Controller { base low high busy request sectors });

/// What the processor waits for: whole sectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Read { from: u64, len: usize },
    Write { from: u64, data: Vec<u8> },
}

impl Controller {
    pub fn new(size: u64) -> Self {
        Self { sectors: (size / SECTOR as u64).try_into().unwrap_or(u32::MAX) / TRACK * TRACK, ..Self::default() }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self { sectors: self.sectors, ..Self::default() };
    }

    pub fn waits(&self) -> bool {
        self.request.is_some()
    }

    /// Before it has its address it stands at $E80000 and tells who it is, four bits a word, most of them the other way round.
    fn about(at: u32) -> u16 {
        // Zorro II with a ROM, 64 KB; the first product; no memory; the maker's number for things that aren't sold; the ROM's place.
        const WHO: [u8; 24] = [0xD1, 1, 0, 0, 0x07, 0xDB, 0, 0, 0, 0, (ROM_AT >> 8) as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let byte = WHO.get(at as usize / 4).copied().unwrap_or(0);
        let half = if at & 2 == 0 { byte >> 4 } else { byte & 15 };
        // The kind, and the register for interrupts.
        let straight = at < 4 || (0x40..0x44).contains(&at);
        ((if straight { half } else { !half & 15 }) as u16) << 12 | 0xFFF
    }
}

impl Board {
    /// The place on the card, if this address is one of it.
    fn on_card(&self, at: u32) -> Option<(Option<u32>, u32)> {
        let base = self.hard.as_ref()?.base;
        (at & 0xFF_0000 == base.unwrap_or(0xE8_0000)).then_some((base, at & 0xFFFE))
    }

    pub(crate) fn read_card(&self, at: u32) -> Option<u16> {
        let (base, at) = self.on_card(at)?;
        let hard = self.hard.as_ref()?;
        let last = (hard.sectors / TRACK).saturating_sub(1);
        Some(match at {
            _ if base.is_none() => Controller::about(at),
            BUSY => ((self.now < hard.busy) as u16) << 15,
            LAST => (last >> 16) as u16,
            _ if at == LAST + 2 => last as u16,
            _ => {
                let i = at.wrapping_sub(ROM_AT) as usize;
                ROM.get(i..i + 2).map_or(0, |w| u16::from_be_bytes([w[0], w[1]]))
            }
        })
    }

    pub(crate) fn write_card(&mut self, at: u32, value: u16) {
        let Some((base, at)) = self.on_card(at) else { return };
        let Some(hard) = &mut self.hard else { return };
        match (base, at) {
            (None, 0x4A) => hard.low = (value >> 12) as u8,
            (None, 0x48) => hard.base = Some(((value >> 12) as u32) << 20 | (hard.low as u32) << 16),
            (Some(_), REQUEST) => hard.high = value,
            (Some(_), _) if at == REQUEST + 2 => {
                let request = (hard.high as u32) << 16 & 0xFF_0000 | value as u32 & 0xFFFE;
                self.begin(request);
            }
            _ => {}
        }
    }

    fn peek_long(&self, at: u32) -> u32 {
        (self.peek(at) as u32) << 16 | self.peek(at.wrapping_add(2)) as u32
    }

    fn poke_byte(&mut self, at: u32, value: u8) {
        let mut word = self.peek(at & !1).to_be_bytes();
        word[at as usize & 1] = value;
        self.poke(at & !1, u16::from_be_bytes(word));
    }

    /// Looks at the request: most are done at once.
    fn begin(&mut self, request: u32) {
        // Those of trackdisk.device, also with the counter of disks.
        match self.peek(request + io::COMMAND) & 0x7FFF {
            2 | 3 | 11 => {
                let (from, len) = (self.peek_long(request + io::OFFSET), self.peek_long(request + io::LENGTH));
                let end = from as u64 + len as u64;
                let size = self.hard.as_ref().map_or(0, |h| h.sectors as u64 * SECTOR as u64);
                if !(from as usize).is_multiple_of(SECTOR) || end > size {
                    self.over(request, 0, BAD_ADDRESS);
                } else if !(len as usize).is_multiple_of(SECTOR) || len as usize > self.memory_size() {
                    self.over(request, 0, BAD_LENGTH);
                } else if len == 0 {
                    self.over(request, 0, 0);
                } else if let Some(hard) = &mut self.hard {
                    hard.request = Some(request);
                }
            }
            // Update, clear, motor, seek, whether the disk was changed, is there and may be written, and who wants to know.
            4 | 5 | 9 | 10 | 12..=15 | 20 | 21 => self.over(request, 0, 0),
            // How many tracks.
            19 => self.over(request, self.hard.as_ref().map_or(0, |h| h.sectors / TRACK), 0),
            _ => self.over(request, 0, NO_COMMAND),
        }
    }

    fn over(&mut self, request: u32, actual: u32, error: u8) {
        self.poke(request + io::ACTUAL, (actual >> 16) as u16);
        self.poke(request + io::ACTUAL + 2, actual as u16);
        self.poke_byte(request + io::ERROR, error);
    }

    /// What it waits for. The processor must not go on before the answer.
    pub fn asked(&self) -> Option<Asked> {
        let request = self.hard.as_ref()?.request?;
        let (from, len) = (self.peek_long(request + io::OFFSET) as u64, self.peek_long(request + io::LENGTH) as usize);
        let write = self.peek(request + io::COMMAND) & 0x7FFF != 2;
        Some(if write {
            let data = self.peek_long(request + io::DATA) & 0xFF_FFFF;
            Asked::Write { from, data: (data..).take(len).map(|at| self.peek(at & !1).to_be_bytes()[at as usize & 1]).collect() }
        } else {
            Asked::Read { from, len }
        })
    }

    /// It is done: what was read, nothing after a write. `None`: it didn't work.
    pub fn answer(&mut self, data: Option<&[u8]>) {
        let Some(request) = self.hard.as_mut().and_then(|h| h.request.take()) else { return };
        let len = self.peek_long(request + io::LENGTH);
        match data {
            Some(data) => {
                let to = self.peek_long(request + io::DATA) & 0xFF_FFFF;
                if to.is_multiple_of(2) {
                    (to..).step_by(2).zip(data.as_chunks::<2>().0).for_each(|(at, w)| self.poke(at, u16::from_be_bytes(*w)));
                } else {
                    (to..).zip(data).for_each(|(at, b)| self.poke_byte(at, *b));
                }
                self.over(request, len, 0);
            }
            None => self.over(request, 0, NOT_SPECIFIED),
        }
        let now = self.now;
        if let Some(hard) = &mut self.hard {
            hard.busy = hard.busy.max(now) + START + PER_BYTE * len as u64;
        }
    }
}
