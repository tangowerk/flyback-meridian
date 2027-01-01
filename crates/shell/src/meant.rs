//! Which keys answer a question. One that was held already when it came isn't meant for it: it ran the line before, or opened the link. So an answer counts that is pressed
//! anew, and never one that only repeats.
//!
//! In a terminal elsewhere nobody hears that a key is let go, and one that is held looks like one that is pressed again and again. There the same key as before waits for a
//! moment: if another one follows at once it is held. Whoever takes another key, or comes later than `FIRST_US`, is heard at once.

use flyback_tty::How;

/// A held key comes again after no more than this. Most terminals take 25 to 50 ms.
const REPEATS_US: u64 = 100_000;
/// The first time it takes longer.
const FIRST_US: u64 = 1_000_000;

/// How each key was pressed. The shell has the only one of it, and tells it to whoever gets the key.
#[derive(Debug)]
pub struct Meant<K> {
    /// The last one from elsewhere, and when.
    last: Option<(K, u64)>,
}

impl<K> Default for Meant<K> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<K: Copy + PartialEq> Meant<K> {
    /// Call it for every key, whether there is a question or not. `again`: it is held, and only repeats. `far`: from a terminal elsewhere.
    pub fn press(&mut self, key: K, again: bool, far: bool, now: u64) -> How {
        let before = core::mem::replace(&mut self.last, far.then_some((key, now)));
        match before.filter(|b| far && b.0 == key).map(|b| now.saturating_sub(b.1)) {
            _ if again => How::Held,
            Some(..REPEATS_US) => How::Held,
            Some(..FIRST_US) => How::Perhaps,
            _ => How::Anew,
        }
    }
}

/// An answer that was held perhaps, of whoever asks.
#[derive(Debug)]
pub struct Perhaps<K>(Option<(K, u64)>);

impl<K> Default for Perhaps<K> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: Copy + PartialEq> Perhaps<K> {
    /// A key that would answer: whether it does so now.
    pub fn counts(&mut self, key: K, how: How, now: u64) -> bool {
        match how {
            How::Anew => return true,
            How::Held => self.0 = None,
            How::Perhaps => self.0 = Some((key, now)),
        }
        false
    }

    /// The one that waited, and wasn't held. `next`: another one comes now. Ask before that is looked at.
    pub fn due(&mut self, next: Option<K>, now: u64) -> Option<K> {
        self.0.take_if(|w| now >= w.1 + REPEATS_US || next.is_some_and(|n| n != w.0)).map(|w| w.0)
    }

    /// The question is gone.
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// What answers a question that is there from `asked` on, of keys at these milliseconds.
    fn answers(keys: &[(char, u64)], asked: u64) -> Vec<(char, u64)> {
        let (mut m, mut waits, mut out) = (Meant::default(), Perhaps::default(), Vec::new());
        for ms in 0..5000 {
            out.extend(waits.due(None, ms * 1000).map(|k| (k, ms)));
            for (key, _) in keys.iter().filter(|k| k.1 == ms) {
                out.extend(waits.due(Some(*key), ms * 1000).map(|k| (k, ms)));
                let how = m.press(*key, false, true, ms * 1000);
                if ms >= asked && waits.counts(*key, how, ms * 1000) {
                    out.push((*key, ms));
                }
            }
        }
        out
    }

    #[test]
    fn from_elsewhere() {
        // Held: first after 250 to 660 ms, then quickly.
        for (first, then) in [(250, 30), (500, 33), (660, 40), (400, 90)] {
            let held: Vec<_> = core::iter::once(0).chain((0..30).map(|i| first + i * then)).map(|ms| ('\r', ms)).collect();
            for asked in [5, first + 1, first + 10 * then + 1] {
                assert_eq!(answers(&held, asked), [], "{first} {then} {asked}");
            }
        }
        // Another key at once, the same one a moment later, and both.
        assert_eq!(answers(&[('\r', 0), ('y', 6)], 5), [('y', 6)]);
        assert_eq!(answers(&[('\r', 0), ('\r', 300)], 5), [('\r', 400)]);
        assert_eq!(answers(&[('\r', 0), ('\r', 300), ('y', 320)], 5), [('\r', 320), ('y', 320)]);
        assert_eq!(answers(&[('\r', 0), ('\r', 1500)], 5), [('\r', 1500)]);
        // Two questions, each answered when it is there.
        assert_eq!(answers(&[('\r', 0), ('\r', 120), ('\r', 240)], 5), [('\r', 220), ('\r', 340)]);
    }

    #[test]
    fn at_the_device() {
        let mut m = Meant::default();
        assert_eq!([m.press('\r', false, false, 0), m.press('\r', true, false, 400_000), m.press('\r', true, false, 435_000), m.press('\r', false, false, 440_000)], [How::Anew, How::Held, How::Held, How::Anew]);
    }
}
