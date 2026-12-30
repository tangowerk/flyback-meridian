//! Marks of a machine to go back to, many of them a second in bounded memory: the last one as it is, and of each before only how it differs from
//! the one after it. So one goes back step by step, and the oldest is forgotten without looking at any other.

use alloc::{collections::VecDeque, vec, vec::Vec};

use crate::{Error, Memory};

/// What can go back: see the functions of these names in [`crate::Machine`].
pub trait Marked {
    fn mark(&mut self, out: &mut Vec<u8>) -> bool;
    fn back_to(&mut self, mark: &[u8]) -> Result<(), Error>;
    fn memory(&mut self) -> Option<Memory<'_>> {
        None
    }
}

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
    /// As much as was used so far, of memory for `room` words.
    words: Vec<u32>,
    room: usize,
    /// The oldest one is the first.
    steps: VecDeque<Step>,
    /// The last mark, if there is one, and the machine's memory then.
    now: Vec<u8>,
    memory: Vec<u16>,
    is_there: bool,
    /// Memory for the next one.
    next: Vec<u8>,
    packed: Vec<u32>,
    /// Pages of the memory that aren't in the machine as they are here.
    altered: Vec<u8>,
    /// Of all steps.
    pictures: u32,
    used: usize,
}

impl Ring {
    /// `bytes`: for the steps. A mark takes twice its size beside that, and the machine's memory once. `None`: there is no such piece of memory.
    pub fn new(bytes: usize) -> Option<Self> {
        let (room, mut words) = (bytes / 4, Vec::new());
        words.try_reserve_exact(room).ok()?;
        Some(Self { words, room, steps: VecDeque::new(), now: Vec::new(), memory: Vec::new(), is_there: false, next: Vec::new(), packed: Vec::new(), altered: Vec::new(), pictures: 0, used: 0 })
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

    /// A new mark, so many pictures after the last one. False: the machine makes none.
    pub fn mark(&mut self, pictures: u32, machine: &mut (impl Marked + ?Sized)) -> bool {
        self.next.clear();
        if !machine.mark(&mut self.next) {
            return false;
        }
        self.packed.clear();
        let (before, new) = (self.now.len(), self.next.len());
        let long = before.max(new).next_multiple_of(4 * PIECE);
        let mut pack = Pack { out: &mut self.packed, at: 0, head: None };
        if self.is_there {
            self.now.resize(long, 0);
            self.next.resize(long, 0);
            // Nearly all pieces are the same.
            for (i, (a, b)) in self.now.as_chunks::<4>().0.as_chunks::<PIECE>().0.iter().zip(self.next.as_chunks::<4>().0.as_chunks::<PIECE>().0).enumerate() {
                if a != b {
                    a.iter().zip(b).enumerate().for_each(|(j, (a, b))| pack.word(PIECE * i + j, u32::from_le_bytes(*a) ^ u32::from_le_bytes(*b)));
                }
            }
            self.next.truncate(new);
        }
        if let Some(Memory { words, touched, page }) = machine.memory() {
            if self.memory.len() != words.len() {
                (self.memory, self.altered) = (words.to_vec(), vec![0; touched.len()]);
                touched.fill(0);
            }
            // A run ends with the mark.
            pack.head = None;
            for (p, touched) in touched.iter_mut().enumerate().filter(|(_, t)| **t != 0) {
                *touched = 0;
                let from = p * page;
                let to = (from + page).min(words.len());
                let (old, new) = (&mut self.memory[from..to], &words[from..to]);
                for (i, (a, b)) in old.as_chunks::<2>().0.as_chunks::<PIECE>().0.iter().zip(new.as_chunks::<2>().0.as_chunks::<PIECE>().0).enumerate() {
                    if a != b {
                        let word = |w: &[u16; 2]| w[0] as u32 | (w[1] as u32) << 16;
                        a.iter().zip(b).enumerate().for_each(|(j, (a, b))| pack.word(long / 4 + from / 2 + PIECE * i + j, word(a) ^ word(b)));
                    }
                }
                old.copy_from_slice(new);
            }
        }
        if self.is_there {
            self.keep(before, pictures);
        }
        core::mem::swap(&mut self.now, &mut self.next);
        self.is_there = true;
        true
    }

    /// The step that was packed, in the place of the oldest ones.
    fn keep(&mut self, before: usize, pictures: u32) {
        let len = self.packed.len();
        if len > self.room {
            // Nothing is as it was: from here on it begins again.
            self.steps.clear();
            (self.pictures, self.used) = (0, 0);
            return;
        }
        let end = self.steps.back().map_or(0, |s| s.at + s.len);
        let turns = end + len > self.room;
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
        // It grows only once, piece by piece: all of it at once would take as long as a picture.
        if self.words.len() < at + len {
            self.words.resize(at + len, 0);
        }
        self.words[at..at + len].copy_from_slice(&self.packed);
        self.steps.push_back(Step { at, len, before, pictures });
        self.pictures += pictures;
        self.used += len;
    }

    /// Goes back by at least so many pictures, or as far as there are marks, and forgets what came after; by none to the last mark. How many it
    /// was; `None`: there is no mark.
    pub fn back(&mut self, pictures: u32, machine: &mut (impl Marked + ?Sized)) -> Option<Result<u32, Error>> {
        if !self.is_there {
            return None;
        }
        let mut gone = 0;
        while gone < pictures && let Some(step) = self.steps.pop_back() {
            self.now.resize(self.now.len().max(step.before).next_multiple_of(4 * PIECE), 0);
            let page = self.memory.len().div_ceil(self.altered.len().max(1)).max(1);
            unpack(&self.words[step.at..][..step.len], &mut self.now, &mut self.memory, |at| self.altered[at / page] = 1);
            self.now.truncate(step.before);
            gone += step.pictures;
            self.pictures -= step.pictures;
            self.used -= step.len;
        }
        if let Err(why) = machine.back_to(&self.now) {
            return Some(Err(why));
        }
        if let Some(Memory { words, touched, page }) = machine.memory() {
            for (p, (touched, altered)) in touched.iter_mut().zip(&mut self.altered).enumerate() {
                if core::mem::take(touched) | core::mem::take(altered) != 0 {
                    let (from, to) = (p * page, ((p + 1) * page).min(words.len()));
                    words[from..to].copy_from_slice(&self.memory[from..to]);
                }
            }
        }
        Some(Ok(gone))
    }
}

/// What has to be turned over in the new words to get the old ones: again and again how many words are the same, how many are not (16 bits each),
/// and of these the difference. The words of the memory are behind those of the mark.
struct Pack<'a> {
    out: &'a mut Vec<u32>,
    /// Where the words begin that aren't written yet, and the place of the last head.
    at: usize,
    head: Option<usize>,
}

impl Pack<'_> {
    #[inline]
    fn word(&mut self, at: usize, differs: u32) {
        if differs == 0 {
            return;
        }
        let same = at - self.at;
        match self.head {
            // One that is the same costs as much as a new head.
            Some(h) if same <= 1 && (self.out[h] >> 16) + 2 <= 0xFFFF => {
                if same == 1 {
                    self.out.push(0);
                }
                self.out[h] += (same as u32 + 1) << 16;
            }
            _ => {
                let mut skip = same;
                while skip > 0xFFFF {
                    self.out.push(0xFFFF);
                    skip -= 0xFFFF;
                }
                self.head = Some(self.out.len());
                self.out.push(skip as u32 | 1 << 16);
            }
        }
        self.out.push(differs);
        self.at = at + 1;
    }
}

/// `altered`: hears where something of the memory changes.
fn unpack(mut packed: &[u32], now: &mut [u8], memory: &mut [u16], mut altered: impl FnMut(usize)) {
    let (now, mut at) = (now.as_chunks_mut::<4>().0, 0);
    let memory = memory.as_chunks_mut::<2>().0;
    while let Some((head, more)) = packed.split_first() {
        at += *head as usize & 0xFFFF;
        let (differ, more) = more.split_at((*head >> 16) as usize);
        if at < now.len() {
            now[at..][..differ.len()].iter_mut().zip(differ).for_each(|(b, d)| *b = (u32::from_le_bytes(*b) ^ d).to_le_bytes());
        } else if !differ.is_empty() {
            let from = at - now.len();
            for (i, (words, d)) in memory[from..][..differ.len()].iter_mut().zip(differ).enumerate() {
                *words = [words[0] ^ *d as u16, words[1] ^ (d >> 16) as u16];
                // Few of them at once, and a page may begin anywhere among them.
                altered(2 * (from + i));
            }
        }
        (packed, at) = (more, at + differ.len());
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

    const PAGE: usize = 128;

    /// Something that has a state, and memory with or without pages.
    #[derive(Default)]
    struct Fake {
        state: Vec<u8>,
        memory: Vec<u16>,
        touched: Vec<u8>,
        makes_none: bool,
    }

    impl Marked for Fake {
        fn mark(&mut self, out: &mut Vec<u8>) -> bool {
            out.extend(&self.state);
            !self.makes_none
        }

        fn back_to(&mut self, mark: &[u8]) -> Result<(), Error> {
            self.state = mark.to_vec();
            Ok(())
        }

        fn memory(&mut self) -> Option<Memory<'_>> {
            (!self.memory.is_empty()).then_some(Memory { words: &mut self.memory, touched: &mut self.touched, page: PAGE })
        }
    }

    impl Fake {
        fn new(state: Vec<u8>, words: usize) -> Self {
            Self { state, memory: vec![0; words], touched: vec![1; words.div_ceil(PAGE)], makes_none: false }
        }

        /// It changes here and there, and its state is longer or shorter now and then.
        fn go_on(&mut self, dice: &mut Dice) {
            for _ in 0..dice.next(20) {
                let at = dice.next(self.state.len() as u32);
                let len = dice.next(40).min(self.state.len() - at);
                self.state[at..at + len].iter_mut().for_each(|b| *b = dice.next(256) as u8);
            }
            if dice.next(9) == 0 {
                self.state.resize(150_000 + dice.next(120_000), 7);
            }
            for _ in 0..dice.next(8) {
                // Sometimes all of it lies in one page, sometimes across several, and sometimes nothing is another value.
                let at = dice.next(self.memory.len() as u32);
                for i in at..(at + dice.next(400)).min(self.memory.len()) {
                    (self.memory[i], self.touched[i / PAGE]) = (dice.next(3) as u16 * 0x1234, 1);
                }
            }
        }

        fn all(&self) -> (Vec<u8>, Vec<u16>) {
            (self.state.clone(), self.memory.clone())
        }
    }

    #[test]
    fn every_mark_comes_back() {
        let mut dice = Dice(1);
        // One with room for all, and some that forget.
        for size in [16 << 20, 400_000, 40_000, 5000] {
            let mut ring = Ring::new(size).unwrap();
            let (mut fake, mut all) = (Fake::new(vec![3; 200_000], 100 * PAGE), Vec::new());
            for round in 0..6 {
                for _ in 0..300 {
                    fake.go_on(&mut dice);
                    let pictures = 1 + dice.next(3) as u32;
                    assert!(ring.mark(pictures, &mut fake));
                    assert!(fake.touched.iter().all(|t| *t == 0));
                    all.push((fake.all(), pictures));
                    assert!(ring.bytes() <= size);
                }
                if size == 16 << 20 {
                    assert_eq!(ring.len() + 1, all.len());
                }
                assert_eq!(ring.pictures(), all[all.len() - ring.len()..].iter().map(|m| m.1).sum::<u32>());
                // The last time to the end.
                let least = if round == 5 { 0 } else { ring.len().saturating_sub(200) };
                while ring.len() > least {
                    let want = dice.next(6) as u32;
                    let there = ring.pictures();
                    // What it did since then is over as well.
                    (0..dice.next(3)).for_each(|_| fake.go_on(&mut dice));
                    let mut left = ring.back(want, &mut fake).unwrap().unwrap();
                    assert!(left >= want.min(there) && left <= want + 2);
                    while left > 0 {
                        left -= all.pop().unwrap().1;
                    }
                    assert!(fake.all() == all.last().unwrap().0, "{size}: {} left", ring.len());
                }
            }
            assert_eq!((ring.len(), ring.pictures(), ring.bytes()), (0, 0, 0));
            // The first one stays.
            assert_eq!(ring.back(9, &mut fake), Some(Ok(0)));
        }
    }

    #[test]
    fn odd_sizes_and_changes() {
        assert!(Ring::new(isize::MAX as usize).is_none());
        let mut ring = Ring::new(1 << 20).unwrap();
        let mut fake = Fake { makes_none: true, ..Fake::default() };
        assert!(ring.back(1, &mut fake).is_none());
        assert!(!ring.mark(1, &mut fake) && ring.back(1, &mut fake).is_none());
        fake.makes_none = false;
        // Longer than a head can say, all of it changed, nothing changed, nothing at all.
        let all = [vec![0; 700_000], [vec![0; 699_999], vec![1]].concat(), vec![9; 300_001], vec![9; 300_001], vec![], vec![1, 2, 3], vec![255; 600_000]];
        for mark in &all {
            fake.state.clone_from(mark);
            assert!(ring.mark(1, &mut fake));
        }
        // Only the last ones have room.
        assert_eq!(ring.len(), 2);
        for (gone, want) in [(1, &[1, 2, 3][..]), (1, &[]), (0, &[])] {
            assert!(ring.back(1, &mut fake) == Some(Ok(gone)) && fake.state == want);
        }
        let mut ring = Ring::new(8 << 20).unwrap();
        for mark in &all {
            fake.state.clone_from(mark);
            assert!(ring.mark(1, &mut fake));
        }
        for mark in all.iter().rev().skip(1) {
            assert!(ring.back(1, &mut fake) == Some(Ok(1)) && fake.state == *mark);
        }
        ring.clear();
        assert!(ring.back(1, &mut fake).is_none());
    }

    /// The first and the last word of the memory, with a mark before them that has another length each time.
    #[test]
    fn the_ends_of_the_memory() {
        let (mut ring, mut fake, mut all) = (Ring::new(1 << 20).unwrap(), Fake::new(vec![1; 64], 300 * PAGE), Vec::new());
        for i in 0..100u16 {
            fake.state.resize(64 + 7 * (i as usize * 31 % 50), i as u8);
            let last = fake.memory.len() - 1;
            for at in [0, last] {
                (fake.memory[at], fake.touched[at / PAGE]) = (i, 1);
            }
            *fake.state.last_mut().unwrap() = i as u8;
            assert!(ring.mark(1, &mut fake));
            all.push(fake.all());
        }
        for want in all.iter().rev().skip(1) {
            assert!(ring.back(1, &mut fake) == Some(Ok(1)) && fake.all() == *want);
        }
    }

    #[test]
    fn small_marks_have_an_end_too() {
        let (mut ring, mut fake) = (Ring::new(1 << 20).unwrap(), Fake::default());
        for i in 0..2 * MOST as u32 {
            fake.state = i.to_le_bytes().to_vec();
            ring.mark(1, &mut fake);
        }
        assert_eq!(ring.len(), MOST);
        assert_eq!(ring.back(MOST as u32, &mut fake), Some(Ok(MOST as u32)));
        assert_eq!(fake.state, (MOST as u32 - 1).to_le_bytes());
    }
}
