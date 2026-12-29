//! Whether a game stays too slow for its pace, so that a person can be told once.

/// Looked at together, in ns.
const WINDOW: u64 = 2_000_000_000;
/// Of its time that a game may lose, in percent: less is a stutter now and then.
const MOST: u64 = 10;
/// So many windows in a row have to be too slow.
const LASTING: u32 = 3;
/// After so many good ones it may be said again: half a minute.
const AGAIN: u32 = 15;

#[derive(Default)]
pub struct Slow {
    all: u64,
    lost: u64,
    /// Windows in a row.
    bad: u32,
    good: u32,
    said: bool,
}

impl Slow {
    /// So much time has passed on the display, and so much of it the game has lost because its pictures weren't ready. True: say it now.
    pub fn passed(&mut self, all: u64, lost: u64) -> bool {
        (self.all, self.lost) = (self.all + all, self.lost + lost);
        if self.all < WINDOW {
            return false;
        }
        let slow = self.lost * 100 > self.all * MOST;
        (self.all, self.lost) = (0, 0);
        (self.bad, self.good) = if slow { (self.bad + 1, 0) } else { (0, self.good + 1) };
        self.said &= self.good < AGAIN;
        if self.bad < LASTING || self.said {
            return false;
        }
        self.said = true;
        true
    }

    /// It stands still, loads, or somebody else takes its time: what was seen before doesn't count together with what comes.
    pub fn pause(&mut self) {
        (self.all, self.lost, self.bad) = (0, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: u64 = 20_000_000;

    /// Seconds of a game that is late with every n-th picture, 0: never. How often it is said.
    fn seconds(slow: &mut Slow, seconds: u64, late: u64) -> usize {
        (1..=seconds * 50).filter(|i| slow.passed(PICTURE, if late > 0 && i % late == 0 { PICTURE } else { 0 })).count()
    }

    #[test]
    fn is_said_once() {
        let mut slow = Slow::default();
        assert_eq!(seconds(&mut slow, 5, 2), 0);
        assert_eq!(seconds(&mut slow, 600, 2), 1);
    }

    #[test]
    fn a_stutter_is_not_too_slow() {
        let mut slow = Slow::default();
        assert_eq!(seconds(&mut slow, 600, 11), 0);
        for _ in 0..50 {
            assert_eq!(seconds(&mut slow, 4, 1) + seconds(&mut slow, 4, 0), 0);
        }
    }

    #[test]
    fn is_said_again_after_a_good_while() {
        let mut slow = Slow::default();
        assert_eq!(seconds(&mut slow, 20, 1), 1);
        // Too short.
        assert_eq!(seconds(&mut slow, 20, 0) + seconds(&mut slow, 20, 1), 0);
        assert_eq!(seconds(&mut slow, 40, 0) + seconds(&mut slow, 20, 1), 1);
    }

    #[test]
    fn what_was_before_a_pause_does_not_count() {
        let mut slow = Slow::default();
        for _ in 0..50 {
            assert_eq!(seconds(&mut slow, 5, 1), 0);
            slow.pause();
        }
    }
}
