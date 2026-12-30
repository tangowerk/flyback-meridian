//! Sound over HDMI, as far as a PC can test it: the words that the samples become (IEC 60958), what the display is told about them (CEA-861), and
//! what it says of itself (EDID).

use luneo_beam_proto::{SAMPLE_RATE, Sample};

/// For whoever listens to the clock: the sampling rate is that of the pixels * N / (128 * CTS). This is what HDMI recommends for 48 kHz.
pub const N: u32 = 128 * SAMPLE_RATE / 1000;

/// A sample and what goes with it are told in blocks of so many samples.
const BLOCK: u64 = 192;
/// Samples as numbers, may be copied; 48 kHz; 16 bits each. One bit goes with each sample.
const STATUS: u64 = 1 << 2 | 0b0010 << 24 | 0b0010 << 32;

/// The other half of the clock, for pixels at this rate. In whole kHz it is exact.
pub fn cts(clock_khz: u32) -> u32 {
    (clock_khz as u64 * 1000 * N as u64 / (128 * SAMPLE_RATE as u64)) as u32
}

/// Left and right of the sample with this number, as the chip wants them: the kind of word in bits 0 to 3, the sample up to bit 27, then whether it
/// is bad, two bits of data, and what makes the number of ones even.
pub fn words(at: u64, sample: Sample) -> [u32; 2] {
    const BEGINS: u32 = 8;
    const LEFT: u32 = 2;
    const RIGHT: u32 = 4;
    let bit = at % BLOCK;
    let status = if bit < 64 { (STATUS >> bit) as u32 & 1 } else { 0 };
    let word = |s: i16, kind: u32| {
        let word = (s as u16 as u32) << 12 | status << 30;
        word | (word.count_ones() & 1) << 31 | kind
    };
    [word(sample[0], if bit == 0 { BEGINS } else { LEFT }), word(sample[1], RIGHT)]
}

/// The message that says: two channels, everything else as in the stream.
pub const INFO: [u8; 14] = {
    let mut info = [0; 14];
    (info[0], info[1], info[2], info[4]) = (0x84, 1, 10, 1);
    let (mut i, mut sum) = (0, 0u8);
    while i < 14 {
        sum = sum.wrapping_add(info[i]);
        i += 1;
    }
    info[3] = sum.wrapping_neg();
    info
};

/// The same for the chip's memory for messages: three bytes in one word, four in the next. All that is there, or old bytes would be sent with it.
pub fn packed(info: &[u8]) -> [u32; 9] {
    let byte = |i: usize| info.get(i).copied().unwrap_or(0);
    core::array::from_fn(|word| {
        let (first, bytes) = (word / 2 * 7 + word % 2 * 3, 3 + word % 2);
        (0..bytes).fold(0, |all, i| all | (byte(first + i) as u32) << (8 * i))
    })
}

pub type Edid = [u8; 128];

/// How many more blocks there are after this first one. `None`: it isn't one.
pub fn more_blocks(first: &Edid) -> Option<usize> {
    (first[..8] == [0, 255, 255, 255, 255, 255, 255, 0] && is_whole(first)).then_some(first[126] as usize)
}

fn is_whole(block: &Edid) -> bool {
    block.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) == 0
}

/// What a block after the first says: whether it is a display with HDMI, not DVI, and whether it takes sound, which then includes this kind.
pub fn takes_sound(block: &Edid) -> bool {
    if block[0] != 2 || !is_whole(block) {
        return false;
    }
    let end = (block[2] as usize).min(127);
    let mut data = block.get(4..end).unwrap_or(&[]);
    let mut is_hdmi = false;
    while let [head, rest @ ..] = data {
        let (kind, len) = (head >> 5, (head & 31) as usize);
        let Some((body, rest)) = rest.split_at_checked(len) else { break };
        // By the number of HDMI's makers.
        is_hdmi |= kind == 3 && body.starts_with(&[0x03, 0x0C, 0x00]);
        data = rest;
    }
    is_hdmi && block[3] & 1 << 6 != 0
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn a_word_has_all_of_its_sample() {
        for at in 0..400 {
            for s in [0, 1, -1, 12345, i16::MIN, i16::MAX] {
                let [left, right] = words(at, [s, !s]);
                assert_eq!([left, right].map(|w| (w >> 12) as u16 as i16), [s, !s]);
                assert_eq!((left & 15, right & 15), (if at % 192 == 0 { 8 } else { 2 }, 4));
                // The kind isn't counted. It isn't bad, and has nothing else to say.
                assert!([left, right].iter().all(|w| (w >> 4).count_ones().is_multiple_of(2) && w >> 28 & 3 == 0 && w >> 4 & 0xFF == 0));
            }
        }
    }

    /// Byte by byte as IEC 60958-3 has it for things at home.
    #[test]
    fn a_block_says_what_it_is() {
        let bits: Vec<u32> = (192..384).map(|at| words(at, [0; 2])).map(|[l, r]| (l >> 30 & 1, r >> 30 & 1)).map(|(l, r)| { assert_eq!(l, r); l }).collect();
        let bytes: Vec<u8> = bits.chunks(8).map(|b| b.iter().rev().fold(0, |all, bit| all << 1 | *bit as u8)).collect();
        assert_eq!(bytes[..5], [4, 0, 0, 2, 2]);
        assert!(bytes.len() == 24 && bytes[5..].iter().all(|b| *b == 0));
    }

    #[test]
    fn the_clock_is_exact() {
        // From HDMI's own table.
        assert_eq!((N, cts(27_000), cts(74_250), cts(148_500)), (6144, 27_000, 74_250, 148_500));
    }

    #[test]
    fn the_message_is_whole() {
        assert_eq!(INFO.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)), 0);
        assert_eq!(INFO[..5], [0x84, 1, 10, 0x70, 1]);
        assert_eq!(packed(&INFO), [0x0A_0184, 0x0000_0170, 0, 0, 0, 0, 0, 0, 0]);
        let all: Vec<u8> = (1..=31).collect();
        assert_eq!(packed(&all)[..3], [0x03_0201, 0x0706_0504, 0x0A_0908]);
    }

    fn block(mut start: Vec<u8>) -> Edid {
        start.resize(128, 0);
        start[127] = start.iter().fold(0u8, |sum, b| sum.wrapping_sub(*b));
        start.try_into().unwrap()
    }

    #[test]
    fn a_display_says_whether_it_takes_sound() {
        let mut first = [0, 255, 255, 255, 255, 255, 255, 0].to_vec();
        first.resize(126, 0);
        first.push(1);
        assert_eq!(more_blocks(&block(first.clone())), Some(1));
        let mut broken = block(first);
        broken[20] ^= 1;
        assert_eq!((more_blocks(&broken), more_blocks(&[0; 128])), (None, None));

        let tv = |flags: u8, maker: [u8; 3]| [&[2, 3, 4 + 3 + 4 + 6, flags, 0x42, 0x10, 0x03, 0x23, 9, 7, 7, 0x65][..], &maker, &[0x10, 0x00]].concat();
        let hdmi = [0x03, 0x0C, 0x00];
        assert!(takes_sound(&block(tv(1 << 6, hdmi))));
        assert!(!takes_sound(&block(tv(0, hdmi))), "without sound");
        assert!(!takes_sound(&block(tv(1 << 6, [1, 2, 3]))), "it is DVI");
        assert!(!takes_sound(&[0; 128]));
        // Nothing that comes from outside does harm.
        let mut n = 1u32;
        for _ in 0..20_000 {
            let mut any: Vec<u8> = (0..127).map(|_| { n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (n >> 24) as u8 }).collect();
            any[0] = 2;
            takes_sound(&block(any));
        }
    }
}
