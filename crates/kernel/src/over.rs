//! The bar of the shell over whatever else is on the screen: a program, or the picture of a PC. It is there when somebody calls it, with the
//! menu key or by pushing the pointer on at the upper edge. osd.rs puts it into the page over the picture.

use luneo_beam_home::{Bar, BarSpot};
use luneo_beam_menu::{Along, Pace, Push, hit, place};
use luneo_beam_proto::Mode;
use luneo_beam_term::{Geometry, Strip, depth, menu_place};
use luneo_beam_usb::Way;

/// The pointer goes when nobody moves it.
pub const POINTER_US: u64 = 4_000_000;

/// It is open at the left edge.
pub fn is_column(bar: &Bar) -> bool {
    bar.column && bar.open.is_some()
}

pub struct Over {
    strip: Strip,
    of: (Mode, bool),
    size: (i32, i32),
    bar: Option<Bar>,
    /// Tip of the pointer, also while nobody sees it.
    tip: (i32, i32),
    along: Along,
    /// Until then it is seen.
    until: u64,
    /// As it is in the page that is being drawn.
    pointer: Option<(i32, i32)>,
    pace: Pace,
    push: Push,
    /// The picture is pulled down so far, and the pointer isn't in the page.
    pulled: Option<i32>,
}

impl Over {
    pub fn new(mode: Mode) -> Self {
        Self { strip: Strip::new(Geometry::new(mode, false)), of: (mode, false), size: (mode.width() as i32, mode.height() as i32), bar: None, tip: (0, 0), along: Along::default(), until: 0, pointer: None, pace: Pace::default(), push: Push::default(), pulled: None }
    }

    fn size(&self) -> (i32, i32) {
        self.size
    }

    /// The mouse went this way. True: it was pushed on at the upper edge for so many lines.
    pub fn go(&mut self, way: Way, far: i32, now: u64) -> bool {
        if (way.x, way.y) == (0, 0) {
            return false;
        }
        let (width, height) = self.size();
        let y = self.tip.1.saturating_add(self.pace.down(way.y, (width as usize, height as usize)));
        self.tip = (self.tip.0.saturating_add(way.x).clamp(0, width - 1), y.clamp(0, height - 1));
        self.until = now + POINTER_US;
        self.push.go(-y, far * height, now)
    }

    /// With another mode the pointer stays in the same place of the picture.
    pub fn go_along(&mut self, mode: Mode) {
        let (from, to) = (self.size(), (mode.width() as i32, mode.height() as i32));
        if from != to {
            (self.tip, self.size) = (self.along.go(self.tip, from, to), to);
        }
    }

    /// Down to these lines at least, up to those at most: a bar there still has it.
    pub fn keep_within(&mut self, lines: (i32, i32)) {
        self.tip.1 = self.tip.1.clamp(lines.0, lines.1);
    }

    /// Somebody goes on with keys.
    pub fn hide(&mut self) {
        self.until = 0;
    }

    pub fn is_seen(&self, now: u64) -> bool {
        now < self.until
    }

    pub fn set_pulled(&mut self, lines: Option<i32>) {
        self.pulled = lines;
    }

    fn line(&self) -> i32 {
        self.tip.1 - self.pulled.unwrap_or(0)
    }

    /// Where the pointer is, if somebody sees it.
    pub fn pointer(&self, now: u64) -> Option<(i32, i32)> {
        self.is_seen(now).then_some(self.tip)
    }

    /// The picture took the pointer with it.
    pub fn shift(&mut self, lines: i32) {
        self.tip.1 = (self.tip.1 + lines).clamp(0, self.size().1 - 1);
    }

    /// The menu at the left edge, if that is open: the pages draw it.
    pub fn column(&self) -> Option<&Bar> {
        self.bar.as_ref().filter(|b| is_column(b))
    }

    /// What is under the pointer, of what is on the screen.
    pub fn hit(&self) -> Option<BarSpot> {
        if let Some(bar) = self.column() {
            return self.column_at(bar, self.tip);
        }
        self.strip.hit(self.tip.0, self.line())
    }

    /// The same for a pointer that is somewhere else.
    pub fn column_at(&self, bar: &Bar, tip: (i32, i32)) -> Option<BarSpot> {
        hit((self.size.0 as usize, self.size.1 as usize), bar, tip)
    }

    /// The pointer is well below the bar.
    pub fn is_low(&self) -> bool {
        self.line() > self.size().1 / 6
    }

    /// Lines that the bar needs with the menu that hangs from it.
    pub fn depth(&self, bar: &Bar) -> usize {
        depth(bar, &Geometry::new(self.of.0, self.of.1))
    }

    /// Where that menu is, in pixels.
    pub fn menu_place(&self, bar: &Bar) -> Option<(i32, i32, i32, i32)> {
        if is_column(bar) { Some(place((self.size.0 as usize, self.size.1 as usize))) } else { menu_place(bar, &Geometry::new(self.of.0, self.of.1)) }
    }

    /// What is to be there from now on. True: it has to be drawn.
    pub fn show(&mut self, bar: Option<&Bar>, now: u64) -> bool {
        let same = self.bar.as_ref() == bar && (bar.is_none() || self.pointer == self.seen(now));
        if self.bar.as_ref() != bar {
            self.bar = bar.cloned();
        }
        !same
    }

    fn seen(&self, now: u64) -> Option<(i32, i32)> {
        self.pointer(now).filter(|_| self.pulled.is_none())
    }

    /// Before a new page. False: there is nothing to draw.
    pub fn begin(&mut self, mode: Mode, large: bool, now: u64) -> bool {
        self.go_along(mode);
        if self.of != (mode, large) {
            (self.strip, self.of) = (Strip::new(Geometry::new(mode, large)), (mode, large));
        }
        let bar = self.bar.as_ref().filter(|b| !is_column(b));
        self.strip.show(bar);
        let is_there = bar.is_some();
        self.pointer = self.seen(now).filter(|_| is_there);
        is_there
    }

    /// Line `y` of the page, as it was at `begin`.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        if !self.strip.is_empty() {
            self.strip.draw_over(self.pointer, y, line);
        }
    }
}
