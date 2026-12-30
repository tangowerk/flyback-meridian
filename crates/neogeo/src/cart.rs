//! A cartridge: its chips, put together from files that are named after them, and how the pictures in them become quick to draw.

use alloc::vec;
use alloc::vec::Vec;

/// What a file of a set is, with its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The program of the 68000. The ones that lie behind the first megabyte are `Bank`s.
    Program(u8),
    Bank(u8),
    /// Letters and frames.
    Fix,
    /// The program of the Z80.
    Sound,
    /// Samples for both kinds of voices, or for one of them.
    Samples(u8),
    /// Two chips lie side by side: 1 and 2, 3 and 4, ...
    Sprites(u8),
}

impl Part {
    /// By the name, as collections have them: `201-p1.p1`, `201-p1.bin`, `game-c3.rom`. The chip's name is the ending or at the end of the rest.
    pub fn of(name: &str) -> Option<Self> {
        let name = name.rsplit('/').next()?;
        let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
        Self::of_chip(ending).or_else(|| Self::of_chip(stem.rsplit(['-', '_', '.']).next()?))
    }

    fn of_chip(chip: &str) -> Option<Self> {
        let chip = chip.as_bytes();
        let letters = chip.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        let digits = chip[letters..].iter().take_while(|b| b.is_ascii_digit()).count();
        let number = chip[letters..][..digits].iter().take(3).fold(0u32, |n, b| n * 10 + (b - b'0') as u32).min(255) as u8;
        // Behind the number a version may come, but not another word.
        if number == 0 || digits > 2 || chip.len() > letters + digits + 4 {
            return None;
        }
        let is = |word: &[u8]| chip[..letters].eq_ignore_ascii_case(word);
        Some(match number {
            _ if is(b"p") || is(b"pg") => Part::Program(number),
            // A second small chip that goes on where the first one ends.
            _ if is(b"ep") => Part::Program(number + 8),
            _ if is(b"sp") => Part::Bank(number),
            _ if is(b"c") => Part::Sprites(number),
            _ if is(b"v") => Part::Samples(number),
            1 if is(b"m") => Part::Sound,
            1 if is(b"s") => Part::Fix,
            _ => return None,
        })
    }
}

/// All that a game is made of.
#[derive(Clone, Default)]
pub struct Cart {
    /// As the processor reads it.
    pub program: Vec<u16>,
    pub fix: Vec<u8>,
    pub sound: Vec<u8>,
    pub samples: Vec<u8>,
    /// Those of the long voice, if they have chips of their own.
    pub long: Vec<u8>,
    /// 128 bytes for each: 16 lines of 16 dots with 4 bits, the leftmost lowest, once [`Cart::arrange`] is through.
    pub sprites: Vec<u8>,
}

/// Where a file goes: into which memory, from where on, and how far its bytes are from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub part: Part,
    from: usize,
    every: usize,
}

/// Room for a megabyte of the program.
const BANK: usize = 1 << 20;

impl Cart {
    /// Makes room for these files (name and size) and says where each belongs; `None`: it isn't part of the game. `Err`: what is missing.
    pub fn plan(&mut self, files: &[(&str, usize)]) -> Result<Vec<Option<Target>>, &'static str> {
        let mut parts: Vec<(Part, usize, usize)> = files.iter().enumerate().filter_map(|(i, (name, size))| Some((Part::of(name)?, i, *size))).collect();
        parts.sort_unstable();
        // The same chip twice: the first one of them.
        parts.dedup_by_key(|p| p.0);
        let mut targets = vec![None; files.len()];
        let mut at = [0usize; 6];
        let own = parts.iter().any(|p| matches!(p.0, Part::Samples(20..)));
        let banks = parts.iter().any(|p| matches!(p.0, Part::Bank(_)));
        let mut left = None;
        for (part, i, size) in parts {
            let (kind, from, every) = match part {
                Part::Program(n) => {
                    // The second one of a large program is behind the first megabyte, whatever is there before it.
                    if n > 1 && n < 9 && !banks && size >= BANK {
                        at[0] = at[0].max(BANK);
                    }
                    (0, at[0], 1)
                }
                Part::Bank(_) => {
                    at[0] = at[0].max(BANK);
                    (0, at[0], 1)
                }
                Part::Fix => (1, 0, 1),
                Part::Sound => (2, 0, 1),
                Part::Samples(n) if own && n >= 20 => (4, at[4], 1),
                Part::Samples(_) => (3, at[3], 1),
                Part::Sprites(n) => {
                    // The even one beside its odd one.
                    let from = match left {
                        Some((m, from)) if m + 1 == n && n % 2 == 0 => from + 1,
                        _ => at[5],
                    };
                    left = (n % 2 == 1).then_some((n, from));
                    (5, from, 2)
                }
            };
            targets[i] = Some(Target { part, from, every });
            at[kind] = at[kind].max(from - from % every + size * every);
        }
        for (size, what) in [(at[0], "the program (p1)"), (at[2], "the sound's program (m1)"), (at[5], "the sprites (c1, c2)")] {
            if size == 0 {
                return Err(what);
            }
        }
        self.program = vec![0xFFFF; at[0].div_ceil(2)];
        for (memory, size) in [(&mut self.fix, at[1]), (&mut self.sound, at[2]), (&mut self.samples, at[3]), (&mut self.long, at[4]), (&mut self.sprites, at[5].next_multiple_of(128))] {
            *memory = vec![0; size];
        }
        Ok(targets)
    }

    /// Bytes of a file, from `at` on.
    pub fn put(&mut self, target: Target, at: usize, bytes: &[u8]) {
        let from = target.from + at * target.every;
        let memory = match target.part {
            Part::Program(_) | Part::Bank(_) => {
                for (i, b) in bytes.iter().enumerate() {
                    if let Some(word) = self.program.get_mut((from + i) / 2) {
                        // The lower half first.
                        *word = if (from + i) & 1 == 0 { *word & 0xFF00 | *b as u16 } else { *word & 0xFF | (*b as u16) << 8 };
                    }
                }
                return;
            }
            Part::Fix => &mut self.fix,
            Part::Sound => &mut self.sound,
            Part::Samples(20..) if !self.long.is_empty() => &mut self.long,
            Part::Samples(_) => &mut self.samples,
            Part::Sprites(_) => &mut self.sprites,
        };
        let Some(memory) = memory.get_mut(from..) else { return };
        if target.every == 1 {
            let n = bytes.len().min(memory.len());
            memory[..n].copy_from_slice(&bytes[..n]);
        } else {
            memory.chunks_mut(2).zip(bytes).for_each(|(two, b)| two[0] = *b);
        }
    }

    /// Whether the program is the one of a game: it says so near its start. A chip of two megabytes may have its halves the other way round.
    pub fn settle(&mut self) -> bool {
        let has = |program: &[u16], at: usize| program.get(at + 0x80..at + 0x84) == Some(&[0x4E45, 0x4F2D, 0x4745, 0x4F00]) || program.get(at + 0x80..at + 0x83) == Some(&[0x4E45, 0x4F2D, 0x4745]);
        let half = BANK / 2;
        if !has(&self.program, 0) && has(&self.program, half) && self.program.len() >= 2 * half {
            let (first, second) = self.program.split_at_mut(half);
            first.swap_with_slice(&mut second[..half]);
        }
        has(&self.program, 0)
    }

    /// Makes sprites quick to draw, some from the `first` on. False: that were all.
    pub fn arrange(&mut self, first: usize, count: usize) -> bool {
        let end = self.sprites.len() / 128;
        let Some(some) = self.sprites.get_mut(first * 128..(first + count).min(end) * 128) else { return false };
        some.as_chunks_mut::<128>().0.iter_mut().for_each(sprite);
        first + count < end
    }
}

/// The bits of a byte, each in 4 of their own.
const SPREAD: [u32; 256] = {
    let (mut all, mut i) = ([0; 256], 0);
    while i < 256 {
        let mut bit = 0;
        while bit < 8 {
            all[i] |= ((i as u32) >> bit & 1) << (4 * bit);
            bit += 1;
        }
        i += 1;
    }
    all
};

/// In the chips it is four squares of 8 dots, the right ones first, and each line of them has its bits in four bytes.
fn sprite(tile: &mut [u8; 128]) {
    let old = *tile;
    for y in 0..16 {
        let half = |side: usize| {
            let at = side * 64 + y * 4;
            // The first chip has bits 0 and 1, the second one 2 and 3.
            SPREAD[old[at] as usize] | SPREAD[old[at + 2] as usize] << 1 | SPREAD[old[at + 1] as usize] << 2 | SPREAD[old[at + 3] as usize] << 3
        };
        tile[y * 8..][..4].copy_from_slice(&half(1).to_le_bytes());
        tile[y * 8 + 4..][..4].copy_from_slice(&half(0).to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_by_name() {
        for (name, part) in [
            ("201-p1.p1", Some(Part::Program(1))), ("201-p2.sp2", Some(Part::Bank(2))), ("a/201-c12.c12", Some(Part::Sprites(12))), ("201-c3.bin", Some(Part::Sprites(3))), ("201-pg1.p1", Some(Part::Program(1))),
            ("201-epr.ep1", Some(Part::Program(9))), ("x_v21.rom", Some(Part::Samples(21))), ("201-m1.m1", Some(Part::Sound)), ("201-s1sa.bin", Some(Part::Fix)), ("201-v1-08-e0.v1", Some(Part::Samples(1))), ("201-c1", Some(Part::Sprites(1))),
            ("sp-s2.sp1", Some(Part::Bank(1))), ("sfix.sfix", None), ("000-lo.lo", None), ("sm1.sm1", None), ("readme.txt", None), ("", None), ("c0.c0", None),
        ] {
            assert_eq!(Part::of(name), part, "{name}");
        }
    }

    #[test]
    fn everything_at_its_place() {
        let mut cart = Cart::default();
        let files = [("a-c2.c2", 128), ("a-c1.c1", 128), ("a-p2.sp2", 4), ("a-p1.p1", 4), ("a-m1.m1", 2), ("a-v11.v11", 2), ("a-v21.v21", 2), ("a-c3.c3", 64), ("a-c4.c4", 64), ("what.txt", 9)];
        let targets = cart.plan(&files).unwrap();
        assert_eq!(targets.iter().filter(|t| t.is_none()).count(), 1);
        assert_eq!((cart.program.len() * 2, cart.sprites.len(), cart.samples.len(), cart.long.len()), (BANK + 4, 384, 2, 2));
        cart.put(targets[0].unwrap(), 1, &[2, 4]);
        cart.put(targets[1].unwrap(), 0, &[1, 3, 5]);
        cart.put(targets[2].unwrap(), 2, &[0x34, 0x12]);
        cart.put(targets[6].unwrap(), 1, &[9]);
        cart.put(targets[8].unwrap(), 0, &[7]);
        assert_eq!((&cart.sprites[..6], cart.sprites[257], cart.program[BANK / 2 + 1], cart.long[1]), (&[1, 0, 3, 2, 5, 4][..], 7, 0x1234, 9));
        assert_eq!(cart.plan(&files[2..4]), Err("the sound's program (m1)"));
    }

    #[test]
    fn dots_of_a_sprite() {
        let mut tile = [0; 128];
        // Line 1, leftmost dot: all four bits. Line 8, the rightmost one: bit 1.
        tile[64 + 4..64 + 8].fill(1);
        tile[32 + 2] = 0x80;
        sprite(&mut tile);
        assert_eq!((tile[8], tile[71], tile.iter().filter(|b| **b != 0).count()), (0x0F, 0x20, 2));
    }
}
