//! A mouse and whatever is pressed, in their order: a click counts where the pointer was then, however much comes at once.

use alloc::vec::Vec;

/// How far a mouse went, and its wheel, up is positive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Way {
    pub x: i32,
    pub y: i32,
    pub wheel: i32,
}

impl Way {
    pub const NONE: Self = Self { x: 0, y: 0, wheel: 0 };

    fn add(&mut self, other: Self) {
        *self = Self { x: self.x.saturating_add(other.x), y: self.y.saturating_add(other.y), wheel: self.wheel.saturating_add(other.wheel) };
    }
}

/// Events with the way before each of them, and the way after the last one.
pub type Taken<T> = (Vec<(Way, T)>, Way);

/// Events that wait for whoever looks once in a turn, each with the way that the mouse went before it.
pub struct Events<T> {
    waiting: Vec<(Way, T)>,
    /// After the last of them.
    way: Way,
}

impl<T> Events<T> {
    /// So many wait, and as many again of those that end something.
    const MOST: usize = 64;
    pub const NONE: Self = Self { waiting: Vec::new(), way: Way::NONE };

    pub fn go(&mut self, way: Way) {
        self.way.add(way);
    }

    /// `ends`: a key or button that goes up. It has room where one that goes down has none any more, so nothing stays held.
    pub fn push(&mut self, what: T, ends: bool) {
        if self.waiting.len() < Self::MOST << ends as u32 {
            self.waiting.push((core::mem::take(&mut self.way), what));
        }
    }

    /// All of them, and the way after the last one.
    pub fn take(&mut self) -> Taken<T> {
        (core::mem::take(&mut self.waiting), core::mem::take(&mut self.way))
    }
}

/// A mouse for a machine that looks at it once in a picture and sees way and buttons at the same time. So a picture has either a way
/// or other buttons, and each button changes at most once in it.
#[derive(Default)]
pub struct Clicks {
    waiting: Vec<(Way, u8, bool)>,
    way: Way,
    /// Buttons as bits: in truth, and as the machine has heard.
    held: u8,
    told: u8,
}

impl Clicks {
    /// Pictures that it may lag behind, about; then what lies between is lost, but neither way nor what is held in the end.
    const MOST: usize = 16;

    /// Buttons by their number, down or up. One that goes up without having gone down here is none of its business.
    pub fn push(&mut self, (events, rest): Taken<(u8, bool)>) {
        for (way, (button, down)) in events {
            self.way.add(way);
            let bit = 1u8.checked_shl(button.into()).unwrap_or(0);
            if (self.held & bit != 0) == down || bit == 0 {
                continue;
            }
            self.held ^= bit;
            self.waiting.push((core::mem::take(&mut self.way), button, down));
        }
        self.way.add(rest);
        if self.waiting.len() > Self::MOST {
            let mut way = Way::NONE;
            self.waiting.drain(..).for_each(|w| way.add(w.0));
            let (held, told) = (self.held, self.told);
            for button in (0..8).filter(|b| (held ^ told) >> b & 1 != 0) {
                self.waiting.push((core::mem::take(&mut way), button, held >> button & 1 != 0));
            }
            way.add(self.way);
            self.way = way;
        }
    }

    /// For the next picture: the way, and the buttons as bits.
    pub fn picture(&mut self) -> (Way, u8) {
        let (mut taken, mut changed) = (0, 0u8);
        let mut way = Way::NONE;
        for (before, button, _) in &mut self.waiting {
            if *before != Way::NONE {
                if changed == 0 {
                    way = core::mem::take(before);
                }
                break;
            }
            if changed >> *button & 1 != 0 {
                break;
            }
            changed |= 1 << *button;
            taken += 1;
        }
        self.waiting.drain(..taken);
        self.told ^= changed;
        if changed == 0 && self.waiting.is_empty() {
            way = core::mem::take(&mut self.way);
        }
        (way, self.told)
    }
}

/// Keys for a machine that looks at them once in a picture and only sees which are held. So each key changes at most once in a picture: one that is
/// pressed twice while a long picture is made would else look as if it had been held all the time.
#[derive(Default)]
pub struct Presses {
    waiting: Vec<(u8, bool)>,
    /// A bit for each usage: in truth, and as the machine has heard.
    held: [u32; 8],
    told: [u32; 8],
}

fn is_down(keys: &[u32; 8], usage: u8) -> bool {
    keys[usage as usize / 32] >> (usage % 32) & 1 != 0
}

impl Presses {
    /// Changes that may wait; with more only what is held in the end counts.
    const MOST: usize = 64;

    pub fn push(&mut self, usage: u8, down: bool) {
        if self.has(usage) == down {
            return;
        }
        self.held[usage as usize / 32] ^= 1 << (usage % 32);
        self.waiting.push((usage, down));
        if self.waiting.len() > Self::MOST {
            self.waiting.clear();
            let (held, told) = (self.held, self.told);
            self.waiting.extend((0..=u8::MAX).filter(|&u| is_down(&held, u) != is_down(&told, u)).map(|u| (u, is_down(&held, u))));
        }
    }

    /// In truth, whatever of it still waits.
    pub fn has(&self, usage: u8) -> bool {
        is_down(&self.held, usage)
    }

    /// As the machine has heard.
    pub fn told(&self) -> [u32; 8] {
        self.told
    }

    /// For the next picture. `reads`: whoever sees them makes letters of them and can't know which came first, so behind one that goes down there is
    /// neither another one nor a change of Shift and its like.
    pub fn picture(&mut self, reads: bool) -> [u32; 8] {
        let (mut taken, mut changed, mut letter) = (0, [0; 8], false);
        for &(usage, down) in &self.waiting {
            let modifier = usage >= 0xE0;
            if is_down(&changed, usage) || reads && letter && (down || modifier) {
                break;
            }
            changed[usage as usize / 32] |= 1 << (usage % 32);
            letter |= down && !modifier;
            taken += 1;
        }
        self.waiting.drain(..taken);
        self.told.iter_mut().zip(changed).for_each(|(t, c)| *t ^= c);
        self.told
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(x: i32, y: i32) -> Way {
        Way { x, y, wheel: 0 }
    }

    #[test]
    fn each_event_has_the_way_before_it() {
        let mut e = Events::NONE;
        e.go(way(2, 0));
        e.push('d', false);
        e.go(way(8, 1));
        e.go(way(8, 0));
        e.push('u', true);
        e.go(way(0, 60));
        assert_eq!(e.take(), (vec![(way(2, 0), 'd'), (way(16, 1), 'u')], way(0, 60)));
        assert_eq!(e.take(), (vec![], Way::NONE));
    }

    #[test]
    fn what_goes_up_has_room() {
        let mut e = Events::NONE;
        for _ in 0..100 {
            e.go(way(1, i32::MAX));
            e.push(true, false);
        }
        e.push(false, true);
        let (all, rest) = e.take();
        assert_eq!((all.len(), all.last(), rest), (65, Some(&(way(36, i32::MAX), false)), Way::NONE));
        (0..1000).for_each(|_| e.push(false, true));
        assert_eq!(e.take().0.len(), 128);
    }

    fn pictures(c: &mut Clicks) -> Vec<(i32, i32, u8)> {
        let mut all: Vec<_> = (0..30).map(|_| c.picture()).map(|(w, b)| (w.x, w.y, b)).collect();
        while all.len() > 1 && all.last() == Some(&(0, 0, all[all.len() - 2].2)) {
            all.pop();
        }
        all
    }

    #[test]
    fn a_machine_sees_the_same_order() {
        let mut c = Clicks::default();
        // Goes there, clicks twice, goes on: all of it at once.
        c.push((vec![(way(5, 5), (0, true)), (way(0, 0), (0, false)), (way(0, 0), (0, true)), (way(0, 0), (0, false))], way(9, 0)));
        assert_eq!(pictures(&mut c), [(5, 5, 0), (0, 0, 1), (0, 0, 0), (0, 0, 1), (0, 0, 0), (9, 0, 0)]);
        // Drags something, and lets go before it goes on. Two buttons at the same time are one picture.
        c.push((vec![(way(0, 0), (0, true)), (way(0, 0), (1, true)), (way(7, 0), (0, false)), (way(0, 0), (1, false))], way(0, 60)));
        assert_eq!(pictures(&mut c), [(0, 0, 3), (7, 0, 3), (0, 0, 0), (0, 60, 0)]);
        // Only a way is there at once.
        c.push((vec![], way(1, 2)));
        assert_eq!(pictures(&mut c), [(1, 2, 0)]);
    }

    #[test]
    fn too_much_loses_neither_way_nor_state() {
        let mut c = Clicks::default();
        // Pressed before it listened.
        c.push((vec![(way(0, 0), (2, false)), (way(0, 0), (200, true))], Way::NONE));
        assert_eq!(pictures(&mut c), [(0, 0, 0)]);
        for i in 0..101 {
            c.push((vec![(way(1, 0), (0, i % 2 == 0))], way(0, 1)));
            assert!(c.waiting.len() <= Clicks::MOST);
        }
        let all = pictures(&mut c);
        assert_eq!((all.iter().map(|p| p.0).sum::<i32>(), all.iter().map(|p| p.1).sum::<i32>(), all.last().unwrap().2), (101, 101, 1));
    }

    /// What went down in each picture, as long as something waits.
    fn downs(p: &mut Presses, reads: bool) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        while !p.waiting.is_empty() {
            let before = p.told();
            let now = p.picture(reads);
            all.push((0..=u8::MAX).filter(|&u| is_down(&now, u) && !is_down(&before, u)).collect());
        }
        all
    }

    #[test]
    fn a_key_pressed_again_is_seen_again() {
        let mut p = Presses::default();
        (0..3).for_each(|_| [true, false].into_iter().for_each(|down| p.push(0x1A, down)));
        assert_eq!(downs(&mut p, true), [vec![0x1A], vec![], vec![0x1A], vec![], vec![0x1A], vec![]]);
        // Held in one picture, let go and pressed again before the next.
        p.push(0x1A, true);
        p.picture(false);
        p.push(0x1A, false);
        p.push(0x1A, true);
        assert_eq!(downs(&mut p, false), [vec![], vec![0x1A]]);
        assert!(p.has(0x1A));
    }

    #[test]
    fn who_reads_gets_them_in_their_order() {
        let typed = [(0x1D, true), (0x1B, true), (0x1D, false), (0xE1, true), (0x04, true), (0x1B, false)];
        for (reads, seen) in [(true, vec![vec![0x1D], vec![0x1B], vec![0x04, 0xE1]]), (false, vec![vec![0x1B, 0x1D], vec![0x04, 0xE1]])] {
            let mut p = Presses::default();
            typed.iter().for_each(|&(u, down)| p.push(u, down));
            assert_eq!(downs(&mut p, reads), seen);
        }
    }

    #[test]
    fn nothing_stays_held() {
        let mut p = Presses::default();
        (0..1000).for_each(|n| p.push((n % 40) as u8 + 4, n / 40 % 2 == 0));
        (4..44).for_each(|u| p.push(u, false));
        downs(&mut p, true);
        assert_eq!(p.told(), [0; 8]);
    }
}
