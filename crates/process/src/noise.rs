//! Random numbers for a tool: ChaCha20 (RFC 8439), from numbers of the chip's generator. Each tool has its own.

pub struct Noise {
    key: [u32; 8],
    count: u64,
}

fn quarter(s: &mut [u32; 16], [a, b, c, d]: [usize; 4]) {
    for (x, y, z, by) in [(a, b, d, 16), (c, d, b, 12), (a, b, d, 8), (c, d, b, 7)] {
        s[x] = s[x].wrapping_add(s[y]);
        s[z] = (s[z] ^ s[x]).rotate_left(by);
    }
}

fn block(key: &[u32; 8], tail: [u32; 4]) -> [u8; 64] {
    let mut start = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    start[4..12].copy_from_slice(key);
    start[12..].copy_from_slice(&tail);
    let mut s = start;
    for _ in 0..10 {
        for i in 0..4 {
            quarter(&mut s, [i, i + 4, i + 8, i + 12]);
        }
        for i in 0..4 {
            quarter(&mut s, [i, (i + 1) % 4 + 4, (i + 2) % 4 + 8, (i + 3) % 4 + 12]);
        }
    }
    let mut out = [0; 64];
    for ((o, a), b) in out.as_chunks_mut::<4>().0.iter_mut().zip(s).zip(start) {
        *o = a.wrapping_add(b).to_le_bytes();
    }
    out
}

impl Noise {
    pub fn new(seed: [u8; 32]) -> Self {
        let mut key = [0; 8];
        key.iter_mut().zip(seed.as_chunks::<4>().0).for_each(|(k, s)| *k = u32::from_le_bytes(*s));
        Self { key, count: 0 }
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        for piece in out.chunks_mut(64) {
            let block = block(&self.key, [self.count as u32, (self.count >> 32) as u32, 0, 0]);
            self.count += 1;
            piece.copy_from_slice(&block[..piece.len()]);
        }
    }
}

#[test]
fn as_the_standard_has_it() {
    // RFC 8439, 2.3.2.
    let key: [u32; 8] = core::array::from_fn(|i| u32::from_le_bytes([0, 1, 2, 3].map(|n| (4 * i + n) as u8)));
    let out = block(&key, [1, 0x0900_0000, 0x4a00_0000, 0]);
    assert_eq!((&out[..8], &out[60..]), (&[0x10, 0xf1, 0xe7, 0xe4, 0xd1, 0x3b, 0x59, 0x15][..], &[0xa2, 0x50, 0x3c, 0x4e][..]));
}
