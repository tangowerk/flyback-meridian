//! Marks of a machine to go back to, many of them a second in bounded memory: the last one as it is, and of each before only how it differs from
//! the one after it. So one goes back step by step, and the oldest is forgotten without looking at any other.

use alloc::{boxed::Box, collections::VecDeque, vec, vec::Vec};

/// So many are kept at most, however small they are.
const MOST: usize = 8 << 10;
/// Words that are looked at at once.
const PIECE: usize = 16;

/// How to get from a mark to the one before it.
#[derive(Clone, Copy)]
struct Step {
    /// Its words in the ring, which are never in two pieces.
    at: usize,
    len: usize,
    /// How long the mark before was.
    before: usize,
    /// Pictures between the two.
    pictures: u32,
}

pub struct Ring {
    words: Box<[u32]>,
    /// The oldest one is the first.
    steps: VecDeque<Step>,
    /// The last mark, if there is one.
    now: Vec<u8>,
    is_there: bool,
    /// Memory for the next one.
    next: Vec<u8>,
    packed: Vec<u32>,
    /// Of all steps.
    pictures: u32,
    used: usize,
}

impl Ring {
    /// `bytes`: for the steps. A mark takes twice its size beside that.
    pub fn new(bytes: usize) -> Self {
        Self { words: vec![0; bytes / 4].into(), steps: VecDeque::new(), now: Vec::new(), is_there: false, next: Vec::new(), packed: Vec::new(), pictures: 0, used: 0 }
    }

    /// How many marks there are before the last one.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// How far it goes back from the last mark.
    pub fn pictures(&self) -> u32 {
        self.pictures
    }

    /// Bytes that all steps have.
    pub fn bytes(&self) -> usize {
        4 * self.used
    }

    pub fn clear(&mut self) {
        self.steps.clear();
        (self.is_there, self.pictures, self.used) = (false, 0, 0);
    }

    /// A new mark, so many pictures after the last one. `write` puts it into the empty list; false: there is none.
    pub fn mark(&mut self, pictures: u32, write: impl FnOnce(&mut Vec<u8>) -> bool) -> bool {
        self.next.clear();
        if !write(&mut self.next) {
            return false;
        }
        if self.is_there {
            let before = self.now.len();
            let long = before.max(self.next.len()).next_multiple_of(4 * PIECE);
            self.now.resize(long, 0);
            let new = self.next.len();
            self.next.resize(long, 0);
            self.packed.clear();
            pack(&self.now, &self.next, &mut self.packed);
            self.next.truncate(new);
            self.keep(before, pictures);
        }
        core::mem::swap(&mut self.now, &mut self.next);
        self.is_there = true;
        true
    }

    /// The step that was packed, in the place of the oldest ones.
    fn keep(&mut self, before: usize, pictures: u32) {
        let len = self.packed.len();
        if len > self.words.len() {
            // Nothing is as it was: from here on it begins again.
            self.steps.clear();
            (self.pictures, self.used) = (0, 0);
            return;
        }
        let end = self.steps.back().map_or(0, |s| s.at + s.len);
        let turns = end + len > self.words.len();
        let at = if turns { 0 } else { end };
        while let Some(first) = self.steps.front().copied() {
            // The oldest one is the next behind the newest, or the first of all again.
            let is_behind = first.at >= end;
            let is_free = if turns { !is_behind && first.at >= len } else { !is_behind || first.at >= at + len };
            if is_free && self.steps.len() < MOST {
                break;
            }
            self.steps.pop_front();
            self.pictures -= first.pictures;
            self.used -= first.len;
        }
        self.words[at..at + len].copy_from_slice(&self.packed);
        self.steps.push_back(Step { at, len, before, pictures });
        self.pictures += pictures;
        self.used += len;
    }

    /// Goes back by at least so many pictures, or as far as there are marks, and forgets what came after. The mark there, which is the last one
    /// now, and how many pictures it was; `None`: there is none.
    pub fn back(&mut self, pictures: u32) -> Option<(&[u8], u32)> {
        let mut gone = 0;
        while gone < pictures && let Some(step) = self.steps.pop_back() {
            self.now.resize(self.now.len().max(step.before).next_multiple_of(4 * PIECE), 0);
            unpack(&self.words[step.at..][..step.len], &mut self.now);
            self.now.truncate(step.before);
            gone += step.pictures;
            self.pictures -= step.pictures;
            self.used -= step.len;
        }
        self.is_there.then_some((&self.now, gone))
    }
}

/// What has to be turned over in `new` to get `old`, both as long: again and again how many words are the same, how many are not (16 bits each),
/// and of these the difference.
fn pack(old: &[u8], new: &[u8], out: &mut Vec<u32>) {
    let (old, new) = (old.as_chunks::<4>().0, new.as_chunks::<4>().0);
    // Where the words begin that aren't written yet, and the place of the last head.
    let (mut same, mut head) = (0, None::<usize>);
    for (i, (a, b)) in old.as_chunks::<PIECE>().0.iter().zip(new.as_chunks::<PIECE>().0).enumerate() {
        // Nearly always the same.
        if a == b {
            continue;
        }
        for (j, (a, b)) in a.iter().zip(b).enumerate() {
            if a == b {
                continue;
            }
            let at = PIECE * i + j;
            let differs = u32::from_le_bytes(*a) ^ u32::from_le_bytes(*b);
            match head {
                // One that is the same costs as much as a new head.
                Some(h) if at - same <= 1 && (out[h] >> 16) + 2 <= 0xFFFF => {
                    if at > same {
                        out.push(0);
                    }
                    out[h] += ((at + 1 - same) as u32) << 16;
                }
                _ => {
                    let mut skip = at - same;
                    while skip > 0xFFFF {
                        out.push(0xFFFF);
                        skip -= 0xFFFF;
                    }
                    head = Some(out.len());
                    out.push(skip as u32 | 1 << 16);
                }
            }
            out.push(differs);
            same = at + 1;
        }
    }
}

fn unpack(mut packed: &[u32], new: &mut [u8]) {
    let mut rest = new.as_chunks_mut::<4>().0;
    while let Some((head, more)) = packed.split_first() {
        let (skip, count) = (*head as usize & 0xFFFF, (*head >> 16) as usize);
        let (differ, more) = more.split_at(count);
        let (now, behind) = rest[skip..].split_at_mut(count);
        now.iter_mut().zip(differ).for_each(|(b, d)| *b = (u32::from_le_bytes(*b) ^ d).to_le_bytes());
        (packed, rest) = (more, behind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u32);

    impl Dice {
        fn next(&mut self, below: u32) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 % below) as usize
        }
    }

    /// A machine that changes here and there, and is longer or shorter now and then.
    fn go_on(state: &mut Vec<u8>, dice: &mut Dice) {
        for _ in 0..dice.next(20) {
            let at = dice.next(state.len() as u32);
            let len = dice.next(40).min(state.len() - at);
            state[at..at + len].iter_mut().for_each(|b| *b = dice.next(256) as u8);
        }
        if dice.next(9) == 0 {
            state.resize(150_000 + dice.next(120_000), 7);
        }
    }

    #[test]
    fn every_mark_comes_back() {
        let mut dice = Dice(1);
        // One with room for all, and some that forget.
        for size in [16 << 20, 400_000, 40_000, 5000] {
            let mut ring = Ring::new(size);
            let (mut state, mut all) = (vec![3; 200_000], Vec::new());
            for round in 0..6 {
                for _ in 0..300 {
                    go_on(&mut state, &mut dice);
                    let pictures = 1 + dice.next(3) as u32;
                    assert!(ring.mark(pictures, |out| {
                        out.extend(&state);
                        true
                    }));
                    all.push((state.clone(), pictures));
                    assert!(ring.bytes() <= size);
                }
                if size == 16 << 20 {
                    assert_eq!(ring.len() + 1, all.len());
                }
                assert_eq!(ring.pictures(), all[all.len() - ring.len()..].iter().map(|m| m.1).sum::<u32>());
                // The last time to the end.
                let least = if round == 5 { 0 } else { ring.len().saturating_sub(200) };
                while ring.len() > least {
                    let want = 1 + dice.next(5) as u32;
                    let there = ring.pictures();
                    let (mark, gone) = ring.back(want).unwrap();
                    let (mark, mut left) = (mark.to_vec(), gone);
                    while left > 0 {
                        left -= all.pop().unwrap().1;
                    }
                    assert!(gone >= want.min(there) && gone <= want + 2);
                    assert!(mark == all.last().unwrap().0, "{size}: {} left", ring.len());
                }
                state.clone_from(&all.last().unwrap().0);
            }
            assert_eq!((ring.len(), ring.pictures(), ring.bytes()), (0, 0, 0));
            // The first one stays.
            assert_eq!(ring.back(9).unwrap().1, 0);
        }
    }

    #[test]
    fn odd_sizes_and_changes() {
        let mut ring = Ring::new(1 << 20);
        assert!(ring.back(1).is_none());
        assert!(!ring.mark(1, |_| false) && ring.back(1).is_none());
        // Longer than a head can say, all of it changed, nothing changed, nothing at all.
        let all = [vec![0; 700_000], [vec![0; 699_999], vec![1]].concat(), vec![9; 300_001], vec![9; 300_001], vec![], vec![1, 2, 3], vec![255; 600_000]];
        for mark in &all {
            assert!(ring.mark(1, |out| {
                out.extend(mark);
                true
            }));
        }
        // Only the last ones have room.
        assert_eq!(ring.len(), 2);
        assert!(ring.back(1).unwrap() == (&[1, 2, 3], 1) && ring.back(1).unwrap() == (&[], 1) && ring.back(1).unwrap() == (&[], 0));
        let mut ring = Ring::new(8 << 20);
        all.iter().for_each(|mark| assert!(ring.mark(1, |out| { out.extend(mark); true })));
        for mark in all.iter().rev().skip(1) {
            assert!(ring.back(1).unwrap() == (&mark[..], 1));
        }
        ring.clear();
        assert!(ring.back(1).is_none());
    }

    #[test]
    fn small_marks_have_an_end_too() {
        let mut ring = Ring::new(1 << 20);
        for i in 0..2 * MOST as u32 {
            ring.mark(1, |out| {
                out.extend(i.to_le_bytes());
                true
            });
        }
        assert_eq!(ring.len(), MOST);
        assert_eq!(ring.back(MOST as u32).unwrap(), (&(MOST as u32 - 1).to_le_bytes()[..], MOST as u32));
    }
}
