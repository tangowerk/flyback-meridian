//! The part of a mode's picture that is used, and the bends of its sides: set at the receiver, computed by the sender.

/// Everything in pixels of the mode; the bends in half ones, at the corners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Black at each side.
    pub left: u8,
    pub right: u8,
    pub top: u8,
    pub bottom: u8,
    /// Narrower above and below; negative: in the middle.
    pub pincushion: i8,
    /// Narrower above; negative: below.
    pub trapezoid: i8,
    /// Above to the left, below to the right.
    pub slant: i8,
    /// Above and below to the right, the middle to the left.
    pub bow: i8,
}

impl Shape {
    pub const LEN: usize = 8;
    /// Largest bend, in half pixels.
    pub const MAX_BEND: i8 = 80;

    /// The most that can be black at one side of so many pixels: a fifth.
    pub fn max_margin(size: usize) -> u8 {
        (size / 5).min(255) as u8
    }

    /// Within its limits in a picture of this size.
    pub fn limited(self, (width, height): (usize, usize)) -> Self {
        let (across, down) = (Self::max_margin(width), Self::max_margin(height));
        let bend = |v: i8| v.clamp(-Self::MAX_BEND, Self::MAX_BEND);
        Self {
            left: self.left.min(across),
            right: self.right.min(across),
            top: self.top.min(down),
            bottom: self.bottom.min(down),
            pincushion: bend(self.pincushion),
            trapezoid: bend(self.trapezoid),
            slant: bend(self.slant),
            bow: bend(self.bow),
        }
    }

    /// Left, top, width and height of the used part.
    pub fn area(&self, (width, height): (usize, usize)) -> [usize; 4] {
        let s = self.limited((width, height));
        let [left, right, top, bottom] = [s.left, s.right, s.top, s.bottom].map(usize::from);
        [left, top, width - left - right, height - top - bottom]
    }

    pub fn bends(&self) -> bool {
        [self.pincushion, self.trapezoid, self.slant, self.bow] != [0; 4]
    }

    /// Both ends of line `y` of a used part of `width` by `height`, within 0 to `width`. The widest places touch the edges.
    pub fn ends(&self, y: usize, (width, height): (usize, usize)) -> (f32, f32) {
        let [pincushion, trapezoid, slant, bow] = [self.pincushion, self.trapezoid, self.slant, self.bow].map(|v| v as f32 / 2.0);
        let t = (2 * y + 1) as f32 / height as f32 - 1.0;
        let last = 1.0 - 1.0 / height as f32;
        // Each side is a parabola over the height.
        let (l, r) = ((pincushion + bow, slant - trapezoid), (bow - pincushion, slant + trapezoid));
        let at = |(a, b): (f32, f32), t: f32| (a * t + b) * t;
        let extremes = |p: (f32, f32)| {
            let turn = if p.0 == 0.0 { last } else { (-p.1 / (2.0 * p.0)).clamp(-last, last) };
            let v = [at(p, -last), at(p, last), at(p, turn)];
            (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]))
        };
        let width = width as f32;
        ((at(l, t) - extremes(l).0).max(0.0), (width + at(r, t) - extremes(r).1).min(width))
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        [self.left, self.right, self.top, self.bottom, self.pincushion as u8, self.trapezoid as u8, self.slant as u8, self.bow as u8]
    }

    pub fn from_bytes(b: [u8; Self::LEN]) -> Self {
        let [left, right, top, bottom, pincushion, trapezoid, slant, bow] = b;
        let [pincushion, trapezoid, slant, bow] = [pincushion, trapezoid, slant, bow].map(|v| v as i8);
        Self { left, right, top, bottom, pincushion, trapezoid, slant, bow }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bent(pincushion: i8, trapezoid: i8, slant: i8, bow: i8) -> Shape {
        Shape { pincushion, trapezoid, slant, bow, ..Shape::default() }
    }

    #[test]
    fn ends_stay_inside_and_touch_the_edges() {
        let size = (640, 480);
        for s in [bent(20, 0, 0, 0), bent(-20, 8, 6, -16), bent(0, -80, 80, 80), bent(80, 80, 80, 80), bent(0, 0, 0, 0)] {
            let ends: Vec<_> = (0..480).map(|y| s.ends(y, size)).collect();
            let min = ends.iter().map(|e| e.0).fold(f32::MAX, f32::min);
            let max = ends.iter().map(|e| e.1).fold(0.0, f32::max);
            assert!((0.0..0.01).contains(&min) && (639.99..=640.0).contains(&max), "{s:?} {min} {max}");
            assert!(ends.iter().all(|e| e.0 < e.1), "{s:?}");
        }
        let pincushion = |y| bent(20, 0, 0, 0).ends(y, size);
        assert!(pincushion(0).0 > 9.8 && pincushion(479).0 > 9.8 && pincushion(240).0 < 0.1 && pincushion(0).1 < 630.2);
        let above = |y| bent(0, 20, 0, 0).ends(y, size);
        assert!(above(0).0 > 19.0 && above(479).0 < 0.1);
        let slant = |y| bent(0, 0, 10, 0).ends(y, size);
        assert!(slant(0).0 < 0.1 && slant(479).0 > 9.8 && slant(479).1 > 639.9 && slant(0).1 < 630.1);
    }

    #[test]
    fn the_area_leaves_something() {
        let s = Shape { left: 58, right: 0, top: 16, bottom: 20, ..Shape::default() };
        assert_eq!(s.area((720, 480)), [58, 16, 662, 444]);
        assert_eq!(Shape::from_bytes(s.to_bytes()), s);
        let most = Shape { left: 255, right: 255, top: 255, bottom: 255, ..bent(-128, 127, 0, 0) };
        assert_eq!(most.area((256, 240)), [51, 48, 154, 144]);
        assert_eq!((most.limited((256, 240)).pincushion, most.limited((256, 240)).trapezoid), (-80, 80));
        assert_eq!(Shape::from_bytes(most.to_bytes()), most);
    }
}
