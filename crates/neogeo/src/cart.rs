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
    /// By the name, as collections have them: `999-p1.p1`, `999-p1.bin`, `game-c3.rom`. The chip's name is the ending or at the end of the rest.
    pub fn of(name: &str) -> Option<Self> {
        let name = name.rsplit('/').next()?;
        let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
        let of_stem = Self::of_chip(stem.rsplit(['-', '_', '.']).next()?);
        // Two chips with every other byte, as prototypes have them.
        if let Some(n) = ["podd", "peven"].iter().position(|e| ending.eq_ignore_ascii_case(e)) {
            return Some(Part::Program(n as u8 + 1));
        }
        match Self::of_chip(ending) {
            // The board's own program has such an ending, too, but no number of a cartridge's program before it.
            Some(Part::Bank(_)) if !matches!(of_stem, Some(Part::Program(_) | Part::Bank(_))) => None,
            None => of_stem,
            part => part,
        }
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
    /// Where four chips of one size begin, and how much they have.
    pub(crate) fours: Vec<(usize, usize)>,
    /// The program's chip can be asked who made it, and the game does that.
    pub is_asked: bool,
}

/// Where a file goes: into which memory, from where on, and how far its bytes are from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub part: Part,
    from: usize,
    every: usize,
    /// These bytes of it aren't used: another chip is there.
    skip: (usize, usize),
    /// From this byte on it lies further behind: some of the first cartridges have their chips in two halves.
    half: usize,
    gap: usize,
}

/// Room for a megabyte of the program.
const BANK: usize = 1 << 20;
const HALVES: usize = 4 << 20;
/// More doesn't fit beside the rest of the machine.
const MOST: usize = 124 << 20;

impl Cart {
    /// Makes room for these files (name and size) and says where each belongs; `None`: it isn't part of the game. `Err`: what is missing.
    pub fn plan(&mut self, files: &[(&str, usize)]) -> Result<Vec<Option<Target>>, &'static str> {
        let mut parts: Vec<(Part, usize, usize)> = files.iter().enumerate().filter_map(|(i, (name, size))| Some((Part::of(name)?, i, *size))).collect();
        // Without a first chip the small ones are it, and the others come behind them.
        if !parts.iter().any(|p| p.0 == Part::Program(1)) {
            parts.iter_mut().for_each(|p| if let Part::Program(n @ 2..9) = &mut p.0 { *n += 16 });
        }
        parts.sort_unstable();
        // The same chip twice: the first one of them.
        parts.dedup_by_key(|p| p.0);
        let mut targets = vec![None; files.len()];
        let mut at = [0usize; 6];
        let own = parts.iter().any(|p| matches!(p.0, Part::Samples(20..)));
        let banks = parts.iter().any(|p| matches!(p.0, Part::Bank(_)));
        let (mut left, mut pairs) = (None, 0);
        self.fours.clear();
        // A small chip beside a large first one has the new beginning of it.
        let small = |p: &&(Part, usize, usize)| matches!(p.0, Part::Program(9..17)) && p.2 < BANK;
        let patched = parts.iter().any(|p| p.0 == Part::Program(1) && p.2 >= BANK);
        let skip = if patched { parts.iter().filter(small).map(|p| p.2).sum() } else { 0 };
        // One of 2 MB begins in its middle.
        let first = if parts.iter().any(|p| p.0 == Part::Program(1) && p.2 == 2 * BANK) { BANK } else { 0 };
        let mut patches = 0;
        // The maker's number of the game says it, nothing else does.
        let number = |p: &(Part, usize, usize)| files[p.1].0.rsplit('/').next()?.split_once('-')?.0.parse().ok();
        let is = |chip: u8, all: &[u32]| parts.iter().any(|p| p.0 == Part::Sprites(chip) && number(p).is_some_and(|n| all.contains(&n)));
        let (halves, wide) = (is(1, &[39, 40, 43, 44, 47, 51, 52, 53]), is(3, &[216]));
        for (part, i, size) in parts {
            let (kind, from, every) = match part {
                Part::Program(9..17) if patched && size < BANK => {
                    patches += size;
                    (0, first + patches - size, 1)
                }
                Part::Program(9..17) if size >= BANK => {
                    at[0] = at[0].max(BANK);
                    (0, at[0], 1)
                }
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
                        // One has its pairs 8 MB apart, however small they are.
                        _ if wide => at[5].next_multiple_of(8 << 20),
                        _ => at[5],
                    };
                    left = (n % 2 == 1).then_some((n, from));
                    if n % 2 == 1 {
                        if pairs % 2 == 0 {
                            self.fours.push((from, size * 4));
                        }
                        pairs += 1;
                    }
                    (5, from, 2)
                }
            };
            let mut target = Target { part, from, every, skip: if part == Part::Program(1) { (first, first + skip) } else { (0, 0) }, half: usize::MAX, gap: 0 };
            let mut end = from - from % every + size * every;
            if kind == 5 && halves {
                // The second half is 4 MB behind the first.
                (target.half, target.gap, end) = (size / 2, HALVES - size, end - size);
            }
            targets[i] = Some(target);
            at[kind] = at[kind].max(end);
        }
        if halves {
            at[5] += HALVES;
        }
        for (size, what) in [(at[0], "the program (p1)"), (at[2], "the sound's program (m1)"), (at[5], "the sprites (c1, c2)")] {
            if size == 0 {
                return Err(what);
            }
        }
        // Of a pair one chip may be missing, and its place is there all the same.
        if at.iter().sum::<usize>() > MOST {
            return Err("room for chips that lie so far apart");
        }
        self.program = vec![0xFFFF; at[0].div_ceil(2)];
        for (memory, size) in [(&mut self.fix, at[1]), (&mut self.sound, at[2]), (&mut self.samples, at[3]), (&mut self.long, at[4]), (&mut self.sprites, at[5].next_multiple_of(128))] {
            *memory = vec![0; size];
        }
        Ok(targets)
    }

    /// Bytes of a file, from `at` on.
    pub fn put(&mut self, target: Target, mut at: usize, mut bytes: &[u8]) {
        let (start, end) = target.skip;
        if at < end && at + bytes.len() > start {
            if at < start {
                self.put(target, at, &bytes[..start - at]);
            }
            bytes = bytes.get(end - at..).unwrap_or(&[]);
            at = end;
        }
        if at < target.half && at + bytes.len() > target.half {
            let (first, second) = bytes.split_at(target.half - at);
            self.put(target, at, first);
            return self.put(target, target.half, second);
        }
        let from = target.from + at * target.every + if at < target.half { 0 } else { target.gap };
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
        if !has(&self.program, 0) && self.program.len() >= half {
            // Two chips with every other byte each, as those have that were tried out before the game was made.
            let byte = |i: usize| self.program[i / 2] >> (8 * (i & 1)) & 0xFF;
            let mixed: Vec<u16> = (0..half).map(|i| byte(i) | byte(i + half) << 8).collect();
            if has(&mixed, 0) {
                self.program[..half].copy_from_slice(&mixed);
                // Their sprites are the same way: each of four chips has every fourth byte.
                for (from, size) in &self.fours {
                    let Some(all) = self.sprites.get_mut(*from..from + size) else { continue };
                    let (one, other) = all.split_at(size / 2);
                    let both: Vec<u8> = one.iter().zip(other).flat_map(|(a, b)| [*a, *b]).collect();
                    all.copy_from_slice(&both);
                }
            }
        }
        // One has the first megabyte spread over two, and twice as much there as is ever read. The first 256 words are at their place.
        if self.program.get(0x84) == Some(&0x242) && self.program.len() == 6 * half {
            let old = self.program[0x100..2 * half].to_vec();
            for (a, word) in self.program[..half].iter_mut().enumerate().skip(0x100) {
                let second = (a ^ a >> 2) & 1 != 0;
                // Two rows change places, but not everywhere.
                let row = if a & 0x7E == 0 || !second && a >> 17 == 2 { a } else { a ^ 0x80 };
                *word = old[if second { (row ^ 1) + half } else { row } - 0x100];
            }
            self.program.drain(half..2 * half);
            self.is_asked = true;
        }
        has(&self.program, 0)
    }

    /// Whether the program is for another machine with such cartridges: its stack is where the Neo Geo has no memory. Once it is settled.
    pub fn is_elsewhere(&self) -> bool {
        self.program.first().is_some_and(|w| *w >= 0x20)
    }

    /// Whether the sprites aren't pictures at all: in those that are encrypted no line of dots is like the one above it. Before they are arranged.
    pub fn is_locked(&self) -> bool {
        let tiles = self.sprites.as_chunks::<128>().0;
        let (mut same, mut all) = (0, 0);
        for tile in tiles.iter().step_by((tiles.len() / 4096).max(1)) {
            let lines = tile.as_chunks::<4>().0;
            // Empty ones say nothing.
            if lines.iter().any(|l| *l != lines[0]) {
                all += lines.len() - 1;
                same += lines.windows(2).filter(|l| l[0] == l[1]).count();
            }
        }
        all > 0 && same * 200 < all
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
            ("999-p1.p1", Some(Part::Program(1))), ("999-p2.sp2", Some(Part::Bank(2))), ("999-sp2.sp2", Some(Part::Bank(2))), ("sp-s2.sp1", None), ("a/999-c12.c12", Some(Part::Sprites(12))), ("999-c3.bin", Some(Part::Sprites(3))), ("999-pg1.p1", Some(Part::Program(1))),
            ("999-epr.ep1", Some(Part::Program(9))), ("x_v21.rom", Some(Part::Samples(21))), ("999-m1.m1", Some(Part::Sound)), ("999-s1sa.bin", Some(Part::Fix)), ("999-v1-08-e0.v1", Some(Part::Samples(1))), ("999-c1", Some(Part::Sprites(1))), ("999_p2_12ab.peven", Some(Part::Program(2))),
            ("sp-s2.sp1", None), ("sfix.sfix", None), ("000-lo.lo", None), ("sm1.sm1", None), ("readme.txt", None), ("", None), ("c0.c0", None),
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
        // Half of a pair takes the room of both.
        assert!(cart.plan(&[("a-p1.p1", 4), ("a-m1.m1", 2), ("a-c1.c1", 100 << 20)]).is_err_and(|what| what.starts_with("room")));
        // A small chip has the new beginning of a large one, wherever it is in the .zip.
        let files = [("a-ep1.ep1", 4), ("a-p1.p1", BANK), ("a-m1.m1", 2), ("52-c1.c1", 128), ("52-c2.c2", 128)];
        let targets: Vec<Target> = cart.plan(&files).unwrap().into_iter().flatten().collect();
        cart.put(targets[0], 0, &[1, 1, 1, 1]);
        cart.put(targets[1], 0, &[2, 2, 2]);
        cart.put(targets[1], 3, &[2, 2, 2]);
        assert_eq!((&cart.program[..4], cart.program.len()), (&[0x101, 0x101, 0x202, 0xFFFF][..], BANK / 2));
        cart.put(targets[3], 60, &[7; 8]);
        assert_eq!((cart.sprites.len(), &cart.sprites[126..129], &cart.sprites[HALVES..HALVES + 9]), (HALVES + 128, &[7, 0, 0][..], &[7, 0, 7, 0, 7, 0, 7, 0, 0][..]));
    }

    /// By the lines of the address, in bytes, as they are on that board.
    #[test]
    fn a_program_that_is_spread() {
        let word = |at: usize| ((at * 40503) >> 5) as u16;
        let mut cart = Cart { program: vec![0; 3 * BANK], ..Cart::default() };
        for at in (0..BANK).step_by(2) {
            let second = (at >> 1 ^ at >> 3) & 1 == 1;
            let row = if at % 256 < 4 || !second && (0x80000..0xC0000).contains(&at) { 0 } else { 0x100 };
            let from = if at < 0x200 { at } else { at ^ row ^ if second { 0x10_0002 } else { 0 } };
            cart.program[from / 2] = word(at);
        }
        cart.program[0x80..0x85].copy_from_slice(&[0x4E45, 0x4F2D, 0x4745, 0x4F10, 0x242]);
        cart.program[BANK] = 7;
        assert!(cart.settle() && cart.is_asked);
        assert_eq!((cart.program.len(), cart.program[BANK / 2]), (5 * BANK / 2, 7));
        assert_eq!((0x100..BANK / 2).find(|i| cart.program[*i] != word(i * 2)), None);
    }

    /// Two chips of the program with every other byte, four of the sprites with every fourth.
    #[test]
    fn chips_of_a_prototype() {
        let mut cart = Cart::default();
        let half = BANK / 2;
        let files = [("a-p1.p1", half), ("a-p2.p2", half), ("a-m1.m1", 2), ("a-c1.c11", 128), ("a-c2.c12", 128), ("a-c3.c13", 128), ("a-c4.c14", 128)];
        let targets: Vec<Target> = cart.plan(&files).unwrap().into_iter().flatten().collect();
        targets[..2].iter().for_each(|t| cart.put(*t, 0, &[0]));
        cart.put(targets[0], 0x80, b"E-E\0");
        cart.put(targets[1], 0x80, b"NOGO");
        for (n, target) in targets[3..].iter().enumerate() {
            cart.put(*target, 0, &[n as u8 + 1, n as u8 + 11]);
        }
        assert!(cart.settle() && !cart.is_elsewhere());
        assert_eq!(cart.sprites[..8], [1, 3, 2, 4, 11, 13, 12, 14]);
        cart.program[0] = 0x20;
        assert!(cart.is_elsewhere());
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
