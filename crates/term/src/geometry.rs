//! How large everything is in a mode.

use flyback_proto::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Of the picture, in pixels.
    pub width: usize,
    pub height: usize,
    /// 80 or 40 letters in a line; fewer only in pictures that are too narrow.
    pub columns: usize,
    /// Lines of text between the margins.
    pub rows: usize,
    /// Pixels from letter to letter.
    pub cell: usize,
    /// Lines per dot of a letter. Two or more in interlaced pictures.
    pub dot: usize,
    /// Lines from text to text.
    pub pitch: usize,
    /// Margins, on both sides: a tube hides something at the edges.
    pub left: usize,
    pub top: usize,
    /// Where the text begins: at the margin, or below the bar.
    pub first: usize,
    /// Lines below the text: the margin, or the status line with its own.
    pub last: usize,
    /// Pixels of a line that can be seen on every tube.
    pub seen: usize,
    /// Lines per pixel of width for a 4:3 picture, as a fraction.
    shape: (u64, u64),
}

/// A line of the standard has 52 us of picture, and all but 8 % can be seen on every tube.
const LINE_NS: u64 = 52_000;
const SEEN_NS: u64 = 47_840;

impl Geometry {
    /// `large`: 40 columns, for the sofa.
    pub fn new(mode: Mode, large: bool) -> Self {
        let (width, height, timing) = (mode.width(), mode.height(), mode.timing());
        let line_ns = |pixels: usize| pixels as u64 * 1_000_000 / timing.clock_khz as u64;
        // Of an HDMI picture displays show all, or nearly.
        let seen = if mode.is_scart() { (width as u64 * SEEN_NS / line_ns(width).max(1)) as usize } else { width * 94 / 100 };
        let fitting = |columns: usize| {
            // Room for a frame around everything.
            [32, 24, 16, 12, 8, 7, 6].into_iter().find(|cell| columns * cell <= seen && (columns + 2) * cell <= width).map(|cell| (columns, cell))
        };
        let (columns, cell) = (if large { None } else { fitting(80) }).or_else(|| fitting(40)).unwrap_or(((width / 6).saturating_sub(2).max(1), 6));
        // 1 up to 288 lines, 2 up to 576, 3 for 720.
        let dot = (height / 240).max(1) + (large && height >= 400) as usize;
        let margin = height * 11 / 200;
        let view = height - 2 * margin;
        let pitch = (view / 25).clamp(9 * dot, 10 * dot);
        let shape = if mode.is_scart() {
            // Visible lines are 12 of 13: 288 of 312, 242 of 262.
            let lines = timing.v[3] as u64 * 12 / 13 * (1 + timing.interlaced as u64);
            (lines * 1_000_000, timing.clock_khz as u64 * LINE_NS)
        } else {
            // 16:9, whatever the pixels are.
            (height as u64 * 4, width as u64 * 3)
        };
        Self { width, height, columns, rows: view / pitch, cell, dot, pitch, left: (width - columns * cell) / 2, top: margin, first: margin, last: margin, seen, shape }
    }

    /// Lines of a 4:3 picture so many pixels wide: pixels are hardly ever square.
    pub fn lines(&self, width: usize) -> usize {
        ((width as u64 * self.shape.0 + self.shape.1 / 2) / self.shape.1) as usize
    }

    /// From the first line of text to the end of the last one.
    pub fn view(&self) -> usize {
        self.height - self.last - self.first
    }

    /// Of the lines that are thick enough for every tube.
    pub fn rule(&self) -> usize {
        (self.height / 240).max(2)
    }

    /// How high the bar is, from the upper edge of the picture on.
    pub fn bar(&self) -> usize {
        self.top + 10 * self.dot + self.rule()
    }

    /// The same with the bar above the text.
    pub fn below_bar(&self) -> Self {
        let below = Self { first: self.bar() + 3 * self.dot, ..*self };
        Self { rows: below.view() / self.pitch, ..below }
    }

    /// The same with the status line below the text: as high as the bar.
    pub fn above_status(&self) -> Self {
        let above = Self { last: self.bar() + 2 * self.dot, ..*self };
        Self { rows: above.view() / self.pitch, ..above }
    }

    /// Pixels of a line from top to bottom that looks as thick as a dot is high.
    pub fn side(&self) -> usize {
        (self.cell / 4).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_has_room() {
        let of = |name: &str, large| {
            let g = Geometry::new(Mode::from_name(name).unwrap(), large);
            (g.columns, g.cell, g.dot, g.pitch, g.rows)
        };
        assert_eq!((of("576i50", false), of("576i50", true)), ((80, 8, 2, 20, 25), (40, 16, 3, 27, 19)));
        assert_eq!((of("480i60", false), of("240p60", false), of("288p50", false)), ((80, 8, 2, 18, 23), (80, 8, 1, 9, 23), (80, 8, 1, 10, 25)));
        assert_eq!((of("720p50", false), of("720p50", true)), ((80, 12, 3, 27, 23), (40, 24, 4, 36, 17)));
        assert_eq!((of("240p60-320", false), of("288p50-256", false)), ((40, 7, 1, 9, 23), (40, 6, 1, 10, 25)));
        assert_eq!((of("640x480@60", false).0, of("512x480@60", false).0, of("496x240@60", false).0, of("160x240@60", false).0), (80, 80, 80, 24));
        for width in (160..=720).step_by(2) {
            for lines in [200, 240, 288, 480, 576] {
                let Some(mode) = Mode::from_name(&alloc::format!("{width}x{lines}@{}", if lines > 480 { 50 } else { 55 })) else { continue };
                for large in [false, true] {
                    let g = Geometry::new(mode, large);
                    assert!(g.left >= g.cell && g.left * 2 + g.columns * g.cell <= g.width && g.rows >= 14, "{g:?}");
                    assert!(!mode.timing().interlaced || g.dot >= 2);
                }
            }
        }
    }

    #[test]
    fn pictures_have_their_shape() {
        let lines = |name: &str, width| Geometry::new(Mode::from_name(name).unwrap(), false).lines(width);
        assert_eq!((lines("720p50", 960), lines("576p50", 540), lines("480p60", 540)), (720, 576, 480));
        // 702 pixels are 52 us at 13.5 MHz.
        assert_eq!((lines("576i50", 702), lines("288p50", 702), lines("480i60", 702)), (576, 288, 482));
        assert_eq!(lines("240p60-256", 256), 220);
    }
}
