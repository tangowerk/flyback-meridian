//! How long the tunes of a SID file are, from the list of the High Voltage SID Collection: 5 MB of text that people put on the card
//! themselves. A line for each file, `MD5=1:02 0:45.5 ...`. It goes by in pieces and is never kept.

use alloc::vec::Vec;

use crate::Told;

/// Where it may be.
const PLACES: &[&str] = luneo_beam_systems::System::Player.known().shared;
/// Of the list at once: it is looked through within a picture.
pub const PIECE: usize = 64 << 10;
/// More than a line for 256 tunes.
const LONGEST: usize = 4 << 10;

/// Of the file that plays.
#[derive(Clone, Default)]
pub struct Lengths {
    /// `None`: it isn't in the list anyway.
    sum: Option<[u8; 16]>,
    /// Seconds of each tune, if they were found.
    pub all: Vec<u16>,
    /// Which of the places; behind the last one there is no list.
    place: usize,
    /// The next piece, where the search began, and whether it has been at the end since.
    at: u64,
    first: u64,
    around: bool,
    /// The start of a line whose end comes with the next piece.
    rest: Vec<u8>,
    /// There is nothing more to look for.
    done: bool,
}

impl Lengths {
    /// Another file. The next one of a folder is close by in the list, too.
    pub fn look_for(&mut self, sum: Option<[u8; 16]>) {
        self.sum = sum;
        (self.first, self.around, self.done) = (self.at, false, sum.is_none());
        self.all.clear();
        self.rest.clear();
    }

    pub fn wants(&self) -> Option<(&'static str, u64)> {
        PLACES.get(self.place).filter(|_| !self.done).map(|place| (*place, self.at))
    }

    pub fn told(&mut self, answer: &Told) {
        let Told::Read(piece) = answer else {
            // Not there, or it can't be read.
            (self.place, self.at, self.first, self.around) = (self.place + 1, 0, 0, false);
            return self.rest.clear();
        };
        let mut start = 0;
        for end in 0..=piece.len() {
            // The end of the file ends its last line, too.
            if if end < piece.len() { piece[end] != b'\n' } else { end == PIECE } {
                continue;
            }
            let line = &piece[start..end];
            start = end + 1;
            let found = if self.rest.is_empty() {
                self.of(line)
            } else {
                let mut whole = core::mem::take(&mut self.rest);
                whole.extend_from_slice(line);
                self.of(&whole)
            };
            if found {
                // The search for the next file begins with this piece.
                self.done = true;
                return;
            }
        }
        // The first line may have begun before: it comes again at the very end.
        self.done = self.around && self.at >= self.first;
        self.at += PIECE as u64;
        if piece.len() < PIECE {
            self.done |= self.first == 0 || self.around;
            (self.at, self.around) = (0, true);
        } else {
            if self.rest.len() > LONGEST {
                self.rest.clear();
            }
            self.rest.extend_from_slice(&piece[start..]);
        }
    }

    /// Whether a line is that of the file: then its times are taken, minutes, seconds, and perhaps thousandths, which count as one more. Old
    /// lists have letters behind them.
    fn of(&mut self, line: &[u8]) -> bool {
        let Some(sum) = self.sum.filter(|_| line.get(32) == Some(&b'=')) else { return false };
        for (i, byte) in sum.into_iter().enumerate() {
            let digit = |c: u8| (c as char).to_digit(16).unwrap_or(16);
            if digit(line[2 * i]) << 4 | digit(line[2 * i + 1]) != byte as u32 {
                return false;
            }
        }
        for time in line[33..].split(|b| *b == b' ') {
            let (mut parts, mut at) = ([0u32; 3], 0);
            for c in time {
                match c {
                    b'0'..=b'9' if at < 3 => parts[at] = (parts[at] * 10 + (c - b'0') as u32).min(9999),
                    b':' | b'.' => at += 1,
                    _ => break,
                }
            }
            if at > 0 {
                self.all.push((parts[0] * 60 + parts[1] + (parts[2] > 0) as u32).clamp(1, u16::MAX as u32) as u16);
            }
        }
        true
    }
}

/// The sum by which the list knows a file: old, but not meant against anybody here (RFC 1321).
pub fn md5(data: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    // The sines of 1 to 64, in 32 bits behind the point.
    const SINES: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut all = data.to_vec();
    all.push(0x80);
    all.resize((all.len() + 8).next_multiple_of(64) - 8, 0);
    all.extend_from_slice(&(data.len() as u64 * 8).to_le_bytes());
    let mut sum = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in all.as_chunks::<64>().0 {
        let words = block.as_chunks::<4>().0;
        let [mut a, mut b, mut c, mut d] = sum;
        for i in 0..64 {
            let (mixed, word) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, 5 * i + 1),
                2 => (b ^ c ^ d, 3 * i + 5),
                _ => (c ^ (b | !d), 7 * i),
            };
            let turned = a.wrapping_add(mixed).wrapping_add(SINES[i]).wrapping_add(u32::from_le_bytes(words[word % 16])).rotate_left(TURNS[i / 16][i % 4]);
            (a, d, c, b) = (d, c, b, b.wrapping_add(turned));
        }
        sum = [sum[0].wrapping_add(a), sum[1].wrapping_add(b), sum[2].wrapping_add(c), sum[3].wrapping_add(d)];
    }
    let mut out = [0; 16];
    out.as_chunks_mut::<4>().0.iter_mut().zip(sum).for_each(|(to, word)| *to = word.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String, vec};

    fn hex(sum: [u8; 16]) -> String {
        sum.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Of RFC 1321, and lengths around the end of a block.
    #[test]
    fn sums() {
        for (text, sum) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
            ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "d174ab98d277d9f5a5611c2c9f419d9f"),
            ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a"),
        ] {
            assert_eq!(hex(md5(text.as_bytes())), sum, "{text}");
        }
    }

    /// Looks for a file, and says how many pieces that took.
    fn search(lengths: &mut Lengths, list: &[u8], file: &[u8]) -> usize {
        lengths.look_for(Some(md5(file)));
        let mut pieces = 0;
        while let Some((place, at)) = lengths.wants() {
            assert!(pieces < 100, "for ever");
            // It is at the second place.
            let answer = if place == PLACES[1] { Told::Read(list.iter().skip(at as usize).take(PIECE).copied().collect()) } else { Told::Failed("no such file".into()) };
            pieces += 1;
            lengths.told(&answer);
        }
        pieces
    }

    #[test]
    fn finds_a_file_in_the_list() {
        // Lines of many lengths, so that some lie across the end of a piece.
        let name = |i: usize| format!("file {i}").into_bytes();
        let mut list = b"[Database]\r\n".to_vec();
        for i in 0..5000 {
            let sum = hex(md5(&name(i)));
            let sum = if i % 2 == 0 { sum } else { sum.to_uppercase() };
            list.extend(format!("; /A/{}.sid\r\n{sum}={}:{:02} 0:05.250 1:00(G)\r\n", "x".repeat(i % 40), i / 60, i % 60).bytes());
        }
        assert!(list.len() > 5 * PIECE);
        let mut lengths = Lengths::default();
        for i in (0..5000).step_by(7).chain([4999, 0]) {
            search(&mut lengths, &list, &name(i));
            assert_eq!(lengths.all, [(i as u16).max(1), 6, 60], "{i}");
        }
        // The next one is close by.
        search(&mut lengths, &list, &name(2500));
        assert_eq!(search(&mut lengths, &list, &name(2501)), 1);
        // One that isn't in it: once around, wherever it begins.
        let once = search(&mut lengths, &list, b"another");
        assert!(lengths.all.is_empty() && once <= list.len() / PIECE + 2, "{once}");
        // The last line without an end; no list at all.
        search(&mut lengths, list.trim_ascii_end(), &name(4999));
        assert_eq!(lengths.all.len(), 3);
        let mut nothing = Lengths::default();
        nothing.look_for(Some([1; 16]));
        for _ in PLACES {
            nothing.told(&Told::Failed("no such file".into()));
        }
        assert_eq!(nothing.wants(), None);
        // Nonsense.
        search(&mut lengths, &vec![b'a'; 3 * PIECE], b"another");
        search(&mut lengths, &vec![b'a'; PIECE], b"another");
        search(&mut lengths, format!("{}=::. x 5 99999999:99 :\n", hex(md5(b"odd"))).as_bytes(), b"odd");
        assert!(lengths.all.iter().all(|s| *s > 0));
    }
}
