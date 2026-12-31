//! Chance with a seed, and what it does to bytes.

pub struct Random(pub u64);

/// Numbers at which something ends or wraps around.
const EDGES: [u64; 20] = [0, 1, 2, 3, 7, 16, 32, 64, 127, 128, 255, 256, 512, 1024, 4096, 0x7FFF, 0xFFFF, 0x7FFF_FFFF, 0xFFFF_FFFF, u64::MAX];

impl Random {
    pub fn number(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.number() >> 1) as usize % n.max(1)
    }

    /// Mostly near the beginning, where the numbers are that matter.
    fn place(&mut self, len: usize) -> usize {
        match self.below(3) {
            0 => self.below(len.min(64)),
            1 => self.below(len.min(1024)),
            _ => self.below(len),
        }
    }

    /// Changes `data` in a few places. `other` is another case to take pieces from, `pairs` what the program has compared with what.
    pub fn damage(&mut self, data: &mut Vec<u8>, other: &[u8], pairs: &[(u64, u64, u8)], most: usize) {
        for _ in 0..1 << self.below(4) {
            self.once(data, other, pairs);
        }
        data.truncate(most);
    }

    fn once(&mut self, data: &mut Vec<u8>, other: &[u8], pairs: &[(u64, u64, u8)]) {
        if data.is_empty() {
            data.extend((0..1 + self.below(16)).map(|_| 0));
        }
        let at = self.place(data.len());
        let left = data.len() - at;
        match self.below(14) {
            0 => data[at] ^= 1 << self.below(8),
            1 => data[at] = self.number() as u8,
            2 => data[at] = data[at].wrapping_add([1, 255, 16, 240][self.below(4)]),
            3 | 4 => {
                // A number of one to eight bytes, either way round.
                let size = 1 << self.below(4);
                let mut n = EDGES[self.below(EDGES.len())];
                if self.below(3) == 0 {
                    n = n.wrapping_add(self.below(9) as u64).wrapping_sub(4);
                }
                self.put(data, at, n, size);
            }
            5 => {
                // The length of something, or nearly.
                let n = [data.len(), left, left / 2][self.below(3)] as u64;
                let n = n.wrapping_add(self.below(9) as u64).wrapping_sub(4);
                let size = 1 << self.below(4);
                self.put(data, at, n, size);
            }
            6 => data.truncate(at),
            7 => _ = data.drain(at..at + 1 + self.below(left.min(64))),
            8 => {
                let some: Vec<u8> = data[at..at + 1 + self.below(left.min(256))].to_vec();
                let to = self.place(data.len());
                let times = 1 + self.below(4) * self.below(8);
                data.splice(to..to, some.repeat(times));
            }
            9 => {
                let (b, n) = (self.number() as u8, 1 + self.below(32));
                data.splice(at..at, vec![[0, 0xFF, b][self.below(3)]; n]);
            }
            10 if !other.is_empty() => {
                let from = self.place(other.len());
                let some = &other[from..from + 1 + self.below((other.len() - from).min(512))];
                let end = if self.below(2) == 0 { at } else { (at + some.len()).min(data.len()) };
                data.splice(at..end, some.iter().copied());
            }
            11 => {
                let n = 1 + self.below(left.min(16));
                let from = self.place(data.len() - n + 1);
                data.copy_within(from..from + n, at);
            }
            _ if !pairs.is_empty() => {
                // Where one side of a comparison is found, the other one is put there.
                let (a, b, size) = pairs[self.below(pairs.len())];
                let (a, b) = if self.below(2) == 0 { (a, b) } else { (b, a) };
                let size = size as usize;
                let turn = |n: u64, big: bool| if big { n.to_be_bytes()[8 - size..].to_vec() } else { n.to_le_bytes()[..size].to_vec() };
                for big in [false, true] {
                    let (from, to) = (turn(a, big), turn(b, big));
                    let places: Vec<usize> = data.windows(size).enumerate().filter(|(_, w)| *w == from).map(|(i, _)| i).take(64).collect();
                    if !places.is_empty() {
                        let at = places[self.below(places.len())];
                        data[at..at + size].copy_from_slice(&to);
                        return;
                    }
                }
                self.put(data, at, b, size);
            }
            _ => data[at] = [0, 0xFF, 0x7F, 0x80, b' ', b'0', b'\n', b'/'][self.below(8)],
        }
    }

    fn put(&mut self, data: &mut [u8], at: usize, n: u64, size: usize) {
        let size = size.min(data.len() - at);
        if self.below(2) == 0 {
            data[at..at + size].copy_from_slice(&n.to_le_bytes()[..size]);
        } else {
            data[at..at + size].copy_from_slice(&n.to_be_bytes()[8 - size..]);
        }
    }
}
