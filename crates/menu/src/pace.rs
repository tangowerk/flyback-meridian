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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_lost() {
        let mut p = Pace::default();
        let go = |p: &mut Pace, steps: &[i32], size| steps.iter().map(|y| p.down(*y, size)).sum::<i32>();
        assert_eq!((go(&mut p, &[1; 10], (720, 288)), go(&mut p, &[-1; 10], (720, 288)), go(&mut p, &[3, -7], (720, 288))), (5, -5, -2));
        assert_eq!((go(&mut p, &[1; 10], (720, 576)), go(&mut p, &[1; 10], (320, 240)), go(&mut p, &[1; 10], (1280, 720))), (10, 10, 10));
    }
}
