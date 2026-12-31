//! The play: which scene is on, what time it is in it, and what the picture looks like.

use alloc::{boxed::Box, vec::Vec};

use luneo_beam_shadow::look::Look;
use luneo_beam_shadow::math::floor;
use luneo_beam_shadow::press::{Hands, Press};
use luneo_beam_shadow::sheet::Sheet;
use luneo_beam_shadow::solid::Frame;

use crate::scenes;
use crate::score::{BAR, BARS};

/// When it is, seen from the beginning of a scene.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub seconds: f32,
    pub bars: f32,
}

impl Now {
    pub fn new(seconds: f32) -> Self {
        Self { seconds, bars: seconds / BAR }
    }

    pub fn beats(&self) -> f32 {
        self.bars * 4.0
    }

    /// Beats since the last one.
    pub fn beat(&self) -> f32 {
        self.beats() - floor(self.beats())
    }

    /// Bars since bar `n` of the scene.
    pub fn since(&self, n: f32) -> f32 {
        self.bars - n
    }
}

/// What a scene draws on.
pub struct Paper<'a> {
    pub sheet: &'a mut Sheet,
    pub frame: Frame,
    pub look: Look,
    /// Shapes that are red, whatever is below them; empty nearly always.
    pub red: &'a mut Sheet,
}

pub trait Scene {
    /// Cloth and hair go on, from one time to another.
    fn go(&mut self, from: Now, to: Now) {
        let (_, _) = (from, to);
    }

    fn draw(&self, now: Now, paper: &mut Paper);
}

/// The whole play in seconds.
pub const LENGTH: f32 = BARS as f32 * BAR;

pub struct Play {
    press: Press,
    sheet: Sheet,
    red: Sheet,
    frame: Frame,
    scene: Box<dyn Scene>,
    number: usize,
    /// When it is, from the beginning.
    at: f32,
    look: Look,
}

impl Play {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            press: Press::new(width, height), sheet: Sheet::default(), red: Sheet::default(), frame: Frame::new(width, height), scene: scenes::ALL[0].1(), number: 0, at: 0.0, look: Look::PLAIN,
        }
    }

    fn begin(number: usize) -> f32 {
        scenes::ALL[number].0 * BAR
    }

    fn number(seconds: f32) -> usize {
        // A little before, as a time that was added up isn't exact.
        scenes::ALL.iter().rposition(|s| s.0 * BAR <= seconds + 1e-4).unwrap_or(0)
    }

    /// Everything as it is at this time. Goes on from the last one if that isn't long ago.
    pub fn go(&mut self, to: f32) {
        let number = Self::number(to);
        let begin = Self::begin(number);
        if number != self.number || to < self.at || to > self.at + 0.5 {
            (self.scene, self.number) = (scenes::ALL[number].1(), number);
            self.at = (to - 0.02).max(begin);
        }
        self.scene.go(Now::new(self.at - begin), Now::new(to - begin));
        self.at = to;
    }

    pub fn seconds(&self) -> f32 {
        self.at
    }

    pub fn number_of_scene(&self) -> usize {
        self.number
    }

    /// Lays the shapes out and prints them.
    pub fn draw(&mut self, out: &mut [u32], hands: &dyn Hands) {
        self.sheet.clear(0.0);
        self.red.clear(0.0);
        let mut paper = Paper { sheet: &mut self.sheet, frame: self.frame, look: Look::PLAIN, red: &mut self.red };
        self.scene.draw(Now::new(self.at - Self::begin(self.number)), &mut paper);
        self.look = paper.look;
        self.press.print(&self.sheet, hands);
        self.press.show(&self.look, out, hands);
        if self.red.counts()[0] > 0 {
            self.press.stain(&self.red, 0xE0_1020, out, hands);
        }
    }

    /// Shapes, polygons and corners of the last picture.
    pub fn counts(&self) -> [usize; 3] {
        self.sheet.counts()
    }
}

/// When each scene begins and ends, in seconds.
pub fn scenes() -> Vec<(f32, f32)> {
    let ends = scenes::ALL.iter().skip(1).map(|s| s.0).chain([BARS as f32]);
    scenes::ALL.iter().zip(ends).map(|(s, e)| (s.0 * BAR, e * BAR)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use luneo_beam_shadow::press::One;

    fn grey(out: &[u32]) -> f32 {
        out.iter().map(|p| (p & 255) as f32).sum::<f32>() / out.len() as f32 / 255.0
    }

    #[test]
    fn scenes_follow_one_another() {
        let all = scenes();
        assert_eq!(all[0].0, 0.0);
        assert!(all.windows(2).all(|w| w[0].1 == w[1].0 && w[0].0 < w[0].1));
        assert_eq!(all.last().unwrap().1, LENGTH);
        assert!((180.0..220.0).contains(&LENGTH));
    }

    #[test]
    fn every_scene_shows_something_in_both_sizes() {
        for (width, height) in [(720, 576), (720, 480)] {
            let mut play = Play::new(width, height);
            let mut out = vec![0; width * height];
            for (n, (from, to)) in scenes().into_iter().enumerate() {
                // Neither black nor white in its middle, whatever one jumps in from.
                play.go(from + (to - from) * 0.45);
                assert_eq!(play.number_of_scene(), n);
                play.draw(&mut out, &One);
                let grey = grey(&out);
                assert!((0.02..0.98).contains(&grey), "scene {n}: {grey}");
                assert!(out.iter().any(|p| *p != out[0]));
            }
        }
    }

    #[test]
    fn the_same_time_gives_the_same_picture() {
        // Whoever comes by the same way sees the same: nothing depends on the clock or on what was there before.
        let picture = |first: f32| {
            let mut play = Play::new(720, 576);
            let mut out = vec![0; 720 * 576];
            play.go(first);
            play.go(40.0);
            for i in 1..=10 {
                play.go(40.0 + i as f32 * 0.02);
            }
            play.draw(&mut out, &One);
            out
        };
        assert!(picture(3.0) == picture(150.0));
    }

    #[test]
    fn any_time_can_be_asked_for() {
        let mut play = Play::new(720, 480);
        let mut out = vec![0; 720 * 480];
        let mut dice = luneo_beam_shadow::math::Dice::new(9);
        for _ in 0..60 {
            play.go(dice.range(0.0, LENGTH));
            play.draw(&mut out, &One);
        }
        play.go(LENGTH);
        play.draw(&mut out, &One);
    }
}
