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
