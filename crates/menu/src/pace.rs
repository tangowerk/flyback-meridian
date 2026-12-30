//! How far a pointer goes on the screen.

/// Pixels of 720 in a line are half as wide as the lines of 288 are high: a pointer would run twice as fast up and down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pace {
    rest: i32,
}

impl Pace {
    /// Lines for so many steps of the mouse.
    pub fn down(&mut self, y: i32, (width, height): (usize, usize)) -> i32 {
        if width < 2 * height {
            return y;
        }
        let all = self.rest.saturating_add(y);
        self.rest = all % 2;
        all / 2
    }
}

/// The pointer stays in the same place of the picture when that gets another size: on a bar that is pulled down or below that, never above. After
/// any number of changes it is where it was if the size is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Along {
    /// Where somebody has put it, and how large the picture was then.
    from: ((i32, i32), (i32, i32)),
    /// What became of that.
    now: (i32, i32),
}

impl Along {
    pub fn go(&mut self, tip: (i32, i32), before: (i32, i32), size: (i32, i32)) -> (i32, i32) {
        if tip != self.now || self.from.1 == (0, 0) {
            self.from = (tip, before);
        }
        let (at, of) = self.from;
        let along = |at: i32, of: i32, to: i32| ((2 * at + 1) * to / (2 * of.max(1))).clamp(0, (to - 1).max(0));
        self.now = (along(at.0, of.0, size.0), along(at.1, of.1, size.1));
        self.now
    }
}

/// Whether somebody pushes the pointer on although it is at the edge already.
#[derive(Clone, Copy, Debug, Default)]
pub struct Push {
    lines: i32,
    at: u64,
}

impl Push {
    /// Longer between two reports of a mouse, and it was another push.
    const PAUSE_US: u64 = 300_000;

    /// The pointer would be so many lines beyond the edge now. True, once: together that was half of `far`.
    pub fn go(&mut self, beyond: i32, far: i32, now: u64) -> bool {
        if beyond <= 0 || now > self.at + Self::PAUSE_US {
            self.lines = 0;
        }
        self.at = now;
        self.lines = self.lines.saturating_add(beyond.max(0));
        let is_far = self.lines > far / 2;
        if is_far {
            self.lines = 0;
        }
        is_far
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_goes_along_with_the_mode() {
        let sizes = [(720, 480), (720, 288), (720, 576), (320, 240), (256, 240)];
        for from in sizes {
            for y in 0..from.1 {
                let (mut along, mut tip, mut size) = (Along::default(), (from.0 - 1, y), from);
                for to in sizes {
                    tip = along.go(tip, size, to);
                    size = to;
                    assert!((0..to.0).contains(&tip.0) && (0..to.1).contains(&tip.1));
                    // What was at or above it still is.
                    assert!((0..=y).all(|bar| bar * to.1 / from.1 <= tip.1), "{from:?} {to:?} {y}");
                }
                assert_eq!(along.go(tip, size, from), (from.0 - 1, y));
            }
        }
        // Moved meanwhile, it goes on from there.
        let mut along = Along::default();
        assert_eq!(along.go((10, 100), (720, 288), (720, 576)), (10, 201));
        assert_eq!(along.go((10, 300), (720, 576), (720, 288)), (10, 150));
    }

    #[test]
    fn a_push_is_one_that_goes_on() {
        let mut p = Push::default();
        let mut go = |beyond, now| p.go(beyond, 200, now);
        assert!(!go(60, 0) && !go(40, 100_000) && go(1, 200_000) && !go(60, 300_000));
        // Somebody only hits the edge now and then.
        assert!(!go(60, 900_000) && !go(60, 1_300_000) && !go(-5, 1_400_000) && !go(60, 1_500_000) && go(i32::MAX, 1_600_000));
    }

    #[test]
    fn nothing_is_lost() {
        let mut p = Pace::default();
        let go = |p: &mut Pace, steps: &[i32], size| steps.iter().map(|y| p.down(*y, size)).sum::<i32>();
        assert_eq!((go(&mut p, &[1; 10], (720, 288)), go(&mut p, &[-1; 10], (720, 288)), go(&mut p, &[3, -7], (720, 288))), (5, -5, -2));
        assert_eq!((go(&mut p, &[1; 10], (720, 576)), go(&mut p, &[1; 10], (320, 240)), go(&mut p, &[1; 10], (1280, 720))), (10, 10, 10));
    }
}
