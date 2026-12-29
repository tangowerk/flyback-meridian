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
