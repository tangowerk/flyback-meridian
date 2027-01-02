//! Turns of a disk as times, and the cells that are in them.

use alloc::vec::Vec;

/// One turn: the times from one change of the field to the next. The first counts from the index hole, and what is left behind the last one leads back there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// How long it took.
    pub ticks: u32,
    pub gaps: Vec<u32>,
}

/// What was heard of one track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Ticks in a second.
    pub hz: u32,
    /// One behind the other, without anything missing between them.
    pub turns: Vec<Turn>,
    /// Whether they begin at the index hole. Without it there is only one, of any length.
    pub index: bool,
}

/// Times like these are no cells: nothing was written there.
const LONGEST_US: u32 = 200;
/// In all turns of a track together.
const MOST_CELLS: usize = 4 << 20;

impl Reading {
    /// The time of a turn, the mean of all.
    pub fn turn(&self) -> Option<u32> {
        let sum: u64 = self.turns.iter().map(|t| u64::from(t.ticks)).sum();
        (self.index && !self.turns.is_empty()).then(|| (sum / self.turns.len() as u64) as u32).filter(|t| *t > 0)
    }

    /// Changes of the field in a turn.
    pub fn changes(&self) -> usize {
        self.turns.iter().map(|t| t.gaps.len()).sum::<usize>() / self.turns.len().max(1)
    }

    /// The cells, as a drive's electronics find them: a clock that follows what it hears. `each`: how long one should take, in 1/256 ticks. `firm`: follow less,
    /// for a second try. A single turn goes round once more, so that whatever lies across the index hole is whole.
    pub fn cells(&self, each: u32, firm: bool) -> Bits {
        let mut bits = Bits::default();
        let usual = i64::from(each.max(256));
        let (most, least) = (usual + usual / 10, usual - usual / 10);
        let longest = (u64::from(LONGEST_US) * u64::from(self.hz) / 1_000_000) as i64 * 256;
        let (mut clock, mut time) = (usual, 0i64);
        let again = usize::from(self.index && self.turns.len() == 1);
        for turn in self.turns.iter().chain(self.turns.iter().take(again)) {
            if bits.len > MOST_CELLS {
                break;
            }
            bits.marks.push(bits.len);
            let mut left = i64::from(turn.ticks);
            for &gap in &turn.gaps {
                // No disk has so many: somebody has made that up.
                if bits.len > MOST_CELLS {
                    break;
                }
                left -= i64::from(gap);
                time += i64::from(gap) << 8;
                if time < clock / 2 {
                    continue;
                }
                if time > longest {
                    // Nothing for so long: the clock can't know where it is.
                    for _ in 0..(time / clock).min(1 << 16) {
                        bits.push(false);
                    }
                    (time, clock) = (0, usual);
                    bits.push(true);
                    continue;
                }
                let mut zeros = 0;
                time -= clock;
                while time >= clock / 2 {
                    time -= clock;
                    zeros += 1;
                    bits.push(false);
                }
                bits.push(true);
                // `time` is how late it was now. After a long silence that says little of the speed.
                if zeros <= 3 {
                    clock += time / if firm { 100 } else { 20 };
                } else {
                    clock += (usual - clock) / 20;
                }
                clock = clock.clamp(least, most);
                time = time * if firm { 9 } else { 4 } / 10;
            }
            time += left.max(0) << 8;
        }
        bits.marks.push(bits.len);
        bits
    }

    /// Turns cut out of what was heard without an index hole: there the same changes come once more. `usual`: how long a turn may be, 4 in 100 more or less.
    /// Where nothing comes again, as on a track that was never written, a turn is as long as usual.
    pub fn round(&self, usual: &[u32]) -> Self {
        const SAME: usize = 6000;
        /// More changes aren't in so short a time on any disk.
        const PLACES: usize = 20_000;
        let gaps: Vec<u32> = self.turns.iter().flat_map(|t| &t.gaps).copied().collect();
        let mut now = 0u64;
        // When each gap ends.
        let times: Vec<u64> = gaps.iter().map(|g| {
            now += u64::from(*g);
            now
        }).collect();
        // The gap behind `from` and those after it, and the best place where they come again.
        let again = |from: usize| {
            let like = gaps.get(from + 1..from + 1 + SAME)?;
            let places = usual.iter().flat_map(|t| {
                let part = |n: u64| times.partition_point(|at| *at < times[from] + u64::from(*t) * n / 100);
                (part(96)..part(104)).take(PLACES)
            });
            let off = |at: usize| {
                let there = gaps.get(at + 1..at + 1 + SAME)?;
                let mut wrong = 0;
                for (a, b) in like.iter().zip(there) {
                    wrong += usize::from(a.abs_diff(*b) > a / 6 + 4);
                    if wrong > SAME / 10 {
                        return None;
                    }
                }
                Some(wrong)
            };
            places.filter_map(|at| off(at).map(|n| (n, at))).min().map(|(_, at)| at)
        };
        let mut turns = Vec::new();
        for first in [0, gaps.len() / 20, gaps.len() / 10, gaps.len() / 5] {
            let mut from = first;
            while let Some(to) = again(from) {
                turns.push(Turn { ticks: (times[to] - times[from]).min(u32::MAX.into()) as u32, gaps: gaps[from + 1..=to].to_vec() });
                from = to;
            }
            if !turns.is_empty() {
                break;
            }
        }
        if turns.is_empty() {
            let ticks = usual.first().copied().unwrap_or(self.hz / 5);
            turns.push(Turn { ticks, gaps: gaps[..times.partition_point(|at| *at < ticks.into())].to_vec() });
        }
        Self { hz: self.hz, turns, index: true }
    }

    /// The same backwards: what a head hears of a side that was written with the disk turned over.
    pub fn backwards(&self) -> Self {
        let turns = self.turns.iter().rev().map(|t| {
            let sum: u64 = t.gaps.iter().map(|g| u64::from(*g)).sum();
            let rest = u64::from(t.ticks).saturating_sub(sum).min(u32::MAX.into()) as u32;
            Turn { ticks: t.ticks, gaps: core::iter::once(rest).chain(t.gaps.iter().skip(1).rev().copied()).collect() }
        }).collect();
        Self { hz: self.hz, turns, index: self.index }
    }

    /// The same in the ticks of another clock.
    pub fn at(&self, hz: u32) -> Self {
        let turns = self.turns.iter().map(|t| t.scaled(u64::from(hz), u64::from(self.hz.max(1)))).collect();
        Self { hz, turns, index: self.index }
    }
}

impl Turn {
    /// The same turn, beginning so many ticks later.
    pub fn turned(&self, by: u32) -> Self {
        let mut at = 0u64;
        let times: Vec<u64> = self.gaps.iter().map(|g| {
            at += u64::from(*g);
            at
        }).collect();
        let (by, whole) = (u64::from(by), u64::from(self.ticks));
        let cut = times.partition_point(|t| *t < by);
        let mut before = by;
        let gaps = times[cut..].iter().copied().chain(times[..cut].iter().map(|t| t + whole)).map(|t| t.saturating_sub(core::mem::replace(&mut before, t)) as u32).collect();
        Self { ticks: self.ticks, gaps }
    }

    /// All times by a factor, without a mistake that grows.
    pub fn scaled(&self, by: u64, of: u64) -> Self {
        let (mut sum, mut before) = (0u64, 0u64);
        let map = |t: u64| (t * by + of / 2) / of;
        let gaps = self.gaps.iter().map(|gap| {
            sum += u64::from(*gap);
            let at = map(sum);
            (at - core::mem::replace(&mut before, at)) as u32
        });
        let gaps = gaps.collect();
        Self { ticks: map(u64::from(self.ticks)) as u32, gaps }
    }

    /// Cells laid out over a turn of this length. `ahead`: so many ticks the magnet is switched earlier or later where two changes push each other apart.
    pub fn of(bits: &Bits, ticks: u32, ahead: u32) -> Self {
        let n = bits.len.max(1) as u64;
        let ones: Vec<usize> = (0..bits.len).filter(|i| bits.get(*i)).collect();
        let mut before = 0i64;
        let gaps = ones.iter().enumerate().map(|(i, at)| {
            let mut time = (*at as u64 * u64::from(ticks) / n) as i64;
            if let (Some(last), Some(next)) = (i.checked_sub(1).map(|i| ones[i]), ones.get(i + 1)) {
                match (at - last, next - at) {
                    (2, 3..) => time -= i64::from(ahead),
                    (3.., 2) => time += i64::from(ahead),
                    _ => (),
                }
            }
            let gap = (time - before).max(0);
            before += gap;
            gap as u32
        });
        let gaps = gaps.collect();
        Self { ticks, gaps }
    }
}

/// Cells, or any other bits, the first one in the highest bit of the first byte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bits {
    pub bytes: Vec<u8>,
    pub len: usize,
    /// Where the index hole was, if somebody knows.
    pub marks: Vec<usize>,
}

impl Bits {
    pub fn of(bytes: Vec<u8>) -> Self {
        Self { len: bytes.len() * 8, bytes, marks: Vec::new() }
    }

    pub fn push(&mut self, bit: bool) {
        if self.len.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if bit && let Some(last) = self.bytes.last_mut() {
            *last |= 0x80 >> (self.len % 8);
        }
        self.len += 1;
    }

    /// The lowest `n` bits of `word`.
    pub fn add(&mut self, word: u32, n: u32) {
        (0..n.min(32)).rev().for_each(|i| self.push(word >> i & 1 != 0));
    }

    /// Nothing is behind the end.
    pub fn get(&self, at: usize) -> bool {
        at < self.len && self.bytes[at / 8] >> (7 - at % 8) & 1 != 0
    }

    /// `n` bits, 32 at most, from there.
    pub fn word(&self, at: usize, n: usize) -> u32 {
        (at..at + n.min(32)).fold(0, |word, i| word << 1 | u32::from(self.get(i)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn cells_come_back_as_they_were_laid_also_at_another_speed() {
        let mut bits = Bits::default();
        // Gaps of two to four cells, as in MFM.
        (0..3000u32).for_each(|i| bits.add(1, 2 + (i * 7 + i / 5) % 3));
        let n = bits.len;
        for speed in [93, 97, 100, 103, 107] {
            for wrong in [0, 3] {
                let mut turn = Turn::of(&bits, (n * 144) as u32, 0).scaled(speed, 100);
                // Every one a little off.
                for (i, gap) in turn.gaps.iter_mut().enumerate() {
                    *gap = *gap + [0, wrong * 3, 0, 0][i % 4] - [0, 0, wrong * 3, 0][i % 4];
                }
                let heard = Reading { hz: 72_000_000, turns: vec![turn], index: true };
                for firm in [false, true].into_iter().filter(|firm| !firm || (97..=103).contains(&speed)) {
                    let cells = heard.cells(144 << 8, firm);
                    // The clock has to find the speed first, and the end is the beginning again.
                    let all = (0..64).find(|by| (400..n - 8).all(|i| cells.get(i + by) == bits.get(i)));
                    assert!(all.is_some() || (400..n - 8).all(|i| cells.get(i) == bits.get(i + 1)), "speed {speed}, {wrong} off, firm {firm}");
                    assert!(cells.len.abs_diff(2 * n) < 8 && cells.marks.len() == 3);
                }
            }
        }
    }

    #[test]
    fn nothing_written_is_no_trouble() {
        let silence = Reading { hz: 72_000_000, turns: vec![Turn { ticks: 14_400_000, gaps: vec![] }, Turn { ticks: 14_400_000, gaps: vec![u32::MAX, 0, 0, 1, u32::MAX] }], index: true };
        assert!(silence.cells(0, false).len < 1 << 20);
        assert_eq!(Reading::default().turn(), None);
        assert_eq!(Turn::of(&Bits::default(), 100, 5), Turn { ticks: 100, gaps: vec![] });
    }

    #[test]
    fn scaling_loses_nothing_on_the_way() {
        let turn = Turn { ticks: 3_000_100, gaps: vec![1001; 2997] };
        let there = turn.scaled(40, 72);
        assert_eq!(there.gaps.iter().map(|g| u64::from(*g)).sum::<u64>(), (1001 * 2997 * 40 + 36) / 72);
        let back = there.scaled(72, 40);
        assert!(back.gaps.iter().all(|g| g.abs_diff(1001) <= 2) && back.ticks.abs_diff(turn.ticks) <= 2);
    }
}
