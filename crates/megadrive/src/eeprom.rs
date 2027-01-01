//! A memory with two wires, as some cartridges have it for what they keep: the X24C01, the 24C02 to 24C16 and the 24C64. How the wires lie is different from maker to maker, and the
//! header doesn't say it: the number of the cartridge has to.

use flyback_ym2610::kept;

/// Where the wires are: bits of a byte. `split`: the clock is in the upper half of the bus and the data in the lower one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wires {
    /// Written anywhere from here on in 512 KB, and read from there on.
    pub write_at: u32,
    pub read_at: u32,
    pub data: u8,
    pub out: u8,
    pub clock: u8,
    pub split: bool,
}

/// How many bytes of an address it takes: none, the X24C01 has it in the first byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub wires: Wires,
    pub address: u8,
    pub size: usize,
}

const SEGA: Wires = Wires { write_at: 0x20_0000, read_at: 0x20_0000, data: 0, out: 0, clock: 1, split: false };
const ARTS: Wires = Wires { data: 7, out: 7, clock: 6, ..SEGA };
const FIRST: Wires = Wires { out: 1, ..SEGA };
const SPLIT: Wires = Wires { clock: 0, split: true, ..SEGA };
const JOINED: Wires = Wires { write_at: 0x30_0000, read_at: 0x38_0000, out: 7, ..SEGA };

const fn kind(wires: Wires, address: u8, size: usize) -> Kind {
    Kind { wires, address, size }
}

/// Any other one whose header tells of such a memory.
pub const USUAL: Kind = kind(SEGA, 0, 128);

/// Its header tells of ordinary memory with a battery, but its program only ever moves the two wires.
pub const MISTAKEN: &str = "T-50606";

/// By a part of the number in the header. (Measured by 8bitwizard and Eke, spritesmind.net.)
const KNOWN: [(&str, Kind); 20] = [
    ("T-081326", kind(FIRST, 1, 256)), ("T-81033", kind(FIRST, 1, 256)), ("T-81406", kind(SPLIT, 1, 256)), ("T-081276", kind(SPLIT, 1, 256)), ("T-081586", kind(SPLIT, 1, 2048)), ("T-81576", kind(SPLIT, 2, 8192)),
    ("T-81476", kind(SPLIT, 2, 8192)), ("T-12046", USUAL), ("T-12053", USUAL), ("T-50396", kind(ARTS, 0, 128)), ("T-50176", kind(ARTS, 0, 128)), ("T-50446", kind(ARTS, 0, 128)), ("T-50516", kind(ARTS, 0, 128)), (MISTAKEN, kind(ARTS, 0, 128)), ("MK-1215", USUAL), ("MK-1228", USUAL), ("G-5538", USUAL), ("PR-1993", USUAL), ("G-4060", USUAL),
    ("T-120096", kind(JOINED, 1, 1024)),
];

/// Those without a number, by their sum.
const SUMS: [(u16, Kind); 4] = [(0x168B, kind(JOINED, 1, 1024)), (0xCEE0, kind(JOINED, 1, 1024)), (0x165E, kind(JOINED, 1, 2048)), (0x2C41, kind(JOINED, 1, 2048))];

pub fn find(number: &str, sum: u16) -> Option<Kind> {
    let known = KNOWN.iter().find(|(code, _)| number.contains(code)).map(|(_, kind)| *kind);
    known.or_else(|| number.contains("00000000").then(|| SUMS.iter().find(|(s, _)| *s == sum).map(|(_, kind)| *kind)).flatten())
}

/// What the next byte is.
const SLEEPS: u8 = 0;
const DEVICE: u8 = 1;
const ADDRESS: u8 = 2;
const ADDRESS_LOW: u8 = 3;
const WRITES: u8 = 4;
const READS: u8 = 5;
/// It will give bytes as soon as it has answered.
const TURNS: u8 = 6;

#[derive(Clone, Debug)]
pub struct Eeprom {
    pub kind: Kind,
    clock: bool,
    data: bool,
    /// What it pulls the wire to.
    out: bool,
    does: u8,
    /// Bits of this byte that are through, and the byte.
    bits: u8,
    byte: u8,
    at: u16,
}

kept!(Eeprom { clock data out does bits byte at ; kind });

impl Eeprom {
    pub fn new(kind: Kind) -> Self {
        Self { kind, clock: true, data: true, out: true, does: SLEEPS, bits: 0, byte: 0, at: 0 }
    }

    /// What its wires were set to last: clock and data.
    pub fn levels(&self) -> (bool, bool) {
        (self.clock, self.data)
    }

    /// The bit it has on its wire.
    pub fn read(&self) -> bool {
        self.out && self.data || self.does == READS && self.out
    }

    /// Both wires anew. `true`: something was written.
    pub fn write(&mut self, clock: bool, data: bool, memory: &mut [u8]) -> bool {
        let (had_clock, had_data) = (core::mem::replace(&mut self.clock, clock), core::mem::replace(&mut self.data, data));
        if had_clock && clock {
            if had_data && !data {
                // Begin.
                (self.does, self.bits, self.out) = (if self.kind.address == 0 { ADDRESS } else { DEVICE }, 0, true);
            } else if !had_data && data {
                (self.does, self.out) = (SLEEPS, true);
            }
            return false;
        }
        if self.does == SLEEPS || had_clock == clock {
            return false;
        }
        if clock {
            // It reads the wire when the clock goes up; the ninth one is the answer.
            if self.bits < 8 {
                self.byte = self.byte << 1 | data as u8;
            } else if self.does == READS && data {
                // Nobody wants more.
                self.does = SLEEPS;
            }
            self.bits += 1;
            return false;
        }
        // And changes it when the clock goes down.
        let mut written = false;
        match self.bits {
            8 if self.does == READS => self.out = true,
            8 => {
                self.out = false;
                written = self.take(memory);
            }
            9.. => {
                (self.bits, self.out) = (0, true);
                if self.does == TURNS {
                    self.does = READS;
                }
                if self.does == READS {
                    self.byte = memory.get(self.at as usize).copied().unwrap_or(0xFF);
                    self.at = (self.at + 1) & (self.kind.size - 1) as u16;
                    self.out = self.byte & 0x80 != 0;
                }
            }
            n if self.does == READS => self.out = memory.get((self.at.wrapping_sub(1) & (self.kind.size - 1) as u16) as usize).is_some_and(|b| b << n & 0x80 != 0),
            _ => {}
        }
        written
    }

    fn take(&mut self, memory: &mut [u8]) -> bool {
        let (byte, last) = (self.byte, (self.kind.size - 1) as u16);
        match self.does {
            DEVICE => {
                if byte & 1 != 0 {
                    self.does = TURNS;
                } else {
                    self.does = if self.kind.address == 2 { ADDRESS } else { ADDRESS_LOW };
                    // The smaller ones have more of the address here.
                    self.at = if self.kind.address == 1 { (byte as u16 >> 1 & 7) << 8 } else { 0 };
                }
            }
            ADDRESS if self.kind.address == 0 => {
                self.at = byte as u16 >> 1 & last;
                self.does = if byte & 1 != 0 { TURNS } else { WRITES };
            }
            ADDRESS => (self.at, self.does) = ((byte as u16) << 8, ADDRESS_LOW),
            ADDRESS_LOW => (self.at, self.does) = ((self.at & 0xFF00 | byte as u16) & last, WRITES),
            WRITES => {
                if let Some(cell) = memory.get_mut(self.at as usize) {
                    *cell = byte;
                }
                // Within a page of as many bytes as the smallest of them takes.
                let page = [3, 15, 31][self.kind.address as usize % 3];
                self.at = self.at & !page | (self.at + 1) & page;
                return true;
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    struct Wire(Eeprom, alloc::vec::Vec<u8>);

    impl Wire {
        fn set(&mut self, clock: bool, data: bool) {
            self.0.write(clock, data, &mut self.1);
        }
        fn begin(&mut self) {
            [(false, true), (true, true), (true, false), (false, false)].into_iter().for_each(|(c, d)| self.set(c, d));
        }
        fn end(&mut self) {
            [(false, false), (true, false), (true, true)].into_iter().for_each(|(c, d)| self.set(c, d));
        }
        /// Whether it was understood.
        fn byte(&mut self, byte: u8) -> bool {
            for i in (0..8).rev() {
                let bit = byte >> i & 1 != 0;
                [(false, bit), (true, bit), (false, bit)].into_iter().for_each(|(c, d)| self.set(c, d));
            }
            self.set(false, true);
            self.set(true, true);
            let heard = !self.0.read();
            self.set(false, true);
            heard
        }
        fn read(&mut self, last: bool) -> u8 {
            let mut byte = 0;
            for _ in 0..8 {
                self.set(true, true);
                byte = byte << 1 | self.0.read() as u8;
                self.set(false, true);
            }
            [(false, last), (true, last), (false, last)].into_iter().for_each(|(c, d)| self.set(c, d));
            self.set(false, true);
            byte
        }
    }

    #[test]
    fn keeps_what_was_written() {
        for (address, size) in [(0, 128), (1, 256), (1, 2048), (2, 8192)] {
            let mut wire = Wire(Eeprom::new(kind(SEGA, address, size)), vec![0xFF; size]);
            let at = size as u16 - 8;
            let point = |wire: &mut Wire, read: bool| {
                wire.begin();
                match address {
                    0 => assert!(wire.byte((at << 1) as u8 | read as u8)),
                    1 => assert!(wire.byte(0xA0 | (at >> 7) as u8 & 14) && wire.byte(at as u8)),
                    _ => assert!(wire.byte(0xA0) && wire.byte((at >> 8) as u8) && wire.byte(at as u8)),
                }
                if read && address > 0 {
                    wire.begin();
                    assert!(wire.byte(0xA1));
                }
            };
            point(&mut wire, false);
            assert!([0x12, 0xA5, 0xFF].into_iter().all(|b| wire.byte(b)));
            wire.end();
            assert_eq!(wire.1[at as usize..][..4], [0x12, 0xA5, 0xFF, 0xFF]);
            point(&mut wire, true);
            assert_eq!([wire.read(false), wire.read(false), wire.read(true)], [0x12, 0xA5, 0xFF], "{size}");
            wire.end();
        }
    }
}
