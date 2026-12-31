//! The chip with the time and 256 bytes that stay when the machine is off. It hangs on three lines of the first VIA.

use luneo_beam_keep::kept;

#[derive(Clone, Debug)]
pub struct Clock {
    pub seconds: u32,
    pub kept: [u8; 256],
    protected: bool,
    /// The lines as they were.
    clock: bool,
    /// Bits so far of what comes in, and how many.
    taken: u32,
    count: u8,
    /// What goes out, bit 7 first.
    out: Option<u8>,
    pub data: bool,
}

/// What the ROM writes into an empty one, and that addresses have 32 bits (place 8A): Mac OS 8.1 would turn that on and start again, DOOM II
/// asks for it. Pairs of a place and the bytes from there on.
const FRESH: [(usize, &[u8]); 8] = [
    (0x01, &[0x80, 0x4F, 0x48]),
    (0x08, &[0x13, 0x88, 0, 0xCC]),
    (0x0C, b"NuMc"),
    (0x10, &[0xA8, 0, 0, 0, 0xCC, 0x0A, 0xCC, 0x0A]),
    (0x1D, &[2, 0x63]),
    (0x47, &[0x3B, 0x83, 0xC8, 0xC8, 6, 9]),
    (0x77, &[1, 0xFF, 0xFF, 0xFF, 0xDF]),
    (0x8A, &[5]),
];

impl Default for Clock {
    fn default() -> Self {
        let mut kept = [0; 256];
        for (at, bytes) in FRESH {
            kept[at..at + bytes.len()].copy_from_slice(bytes);
        }
        Self { seconds: 0, kept, protected: false, clock: true, taken: 0, count: 0, out: None, data: true }
    }
}

enum Place {
    Second(u8),
    Kept(u8),
    Test,
    Protect,
    Nothing,
}

impl Clock {
    /// The lines: what the machine puts on the one for data, the clock, and whether the chip isn't meant (the line is low if it is).
    pub fn lines(&mut self, data: bool, clock: bool, off: bool) {
        let rises = clock && !self.clock;
        let falls = !clock && self.clock;
        self.clock = clock;
        if off {
            (self.count, self.taken, self.out, self.data) = (0, 0, None, true);
            return;
        }
        if let Some(byte) = self.out {
            // The next bit comes when the clock falls, and is read before it does again.
            if falls {
                self.data = byte >> (7 - self.count) & 1 != 0;
                self.count += 1;
                if self.count == 8 {
                    self.out = None;
                    (self.count, self.taken) = (0, 0);
                }
            }
            return;
        }
        if rises {
            self.taken = self.taken << 1 | data as u32;
            self.count += 1;
            self.done();
        }
    }

    /// A command is one byte, or two for the larger part of the memory; when it writes, one more comes.
    fn done(&mut self) {
        let (first, bytes) = match self.count {
            8 => (self.taken as u8, 1),
            16 => ((self.taken >> 8) as u8, 2),
            24 => ((self.taken >> 16) as u8, 3),
            _ => return,
        };
        let is_long = first & 0x78 == 0x38;
        let place = if is_long {
            let second = (self.taken >> (8 * (bytes.max(2) - 2))) as u8;
            Place::Kept((first & 7) << 5 | second >> 2 & 0x1F)
        } else {
            match first >> 2 & 0x1F {
                n @ 0..=7 => Place::Second(n & 3),
                n @ 8..=11 => Place::Kept(n),
                12 => Place::Test,
                13 => Place::Protect,
                n @ 16..=31 => Place::Kept(n),
                _ => Place::Nothing,
            }
        };
        let command = 1 + is_long as u8;
        if first & 0x80 != 0 {
            if bytes == command {
                self.out = Some(match place {
                    Place::Second(n) => (self.seconds >> (8 * n)) as u8,
                    Place::Kept(n) => self.kept[n as usize],
                    _ => 0,
                });
                (self.count, self.taken) = (0, 0);
            }
        } else if bytes > command {
            let v = self.taken as u8;
            match place {
                Place::Protect => self.protected = v & 0x80 != 0,
                _ if self.protected => {}
                Place::Second(n) => self.seconds = self.seconds & !(0xFF << (8 * n)) | (v as u32) << (8 * n),
                Place::Kept(n) => self.kept[n as usize] = v,
                _ => {}
            }
            (self.count, self.taken) = (0, 0);
        }
    }
}

kept!(Clock { seconds kept protected clock taken count out data });

impl Clock {
    pub fn is_possible(&self) -> bool {
        self.count < if self.out.is_some() { 8 } else { 24 }
    }
}
