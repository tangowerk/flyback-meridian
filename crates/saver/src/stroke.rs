//! A line as the beam of a tube writes it: bright in its middle, and dark soon beside it, without a step.

use crate::{Screen, WIDE, lighten};

#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    from: (f32, f32),
    way: (f32, f32),
    /// 1 by the square of its length, 0 for a point.
    over: f32,
    radius: f32,
    /// As far as that is along a line of the picture.
    half: f32,
    colour: u32,
    /// The lines of the picture that it is in.
    first: i32,
    last: i32,
}

impl Stroke {
    /// `None`: nobody would see it.
    pub fn new(from: (f32, f32), to: (f32, f32), radius: f32, colour: u32, screen: Screen) -> Option<Self> {
        let way = (to.0 - from.0, to.1 - from.1);
        let square = way.0 * way.0 + way.1 * way.1;
        let line = |y: f32| (y / screen.unit.1).clamp(-1.0, screen.size.1 as f32) as i32;
        let (first, last) = (line(from.1.min(to.1) - radius), line(from.1.max(to.1) + radius));
        let is_seen = last >= 0 && first < screen.size.1 as i32 && from.0.max(to.0) + radius > 0.0 && from.0.min(to.0) - radius < screen.size.0 as f32 * screen.unit.0;
        (is_seen && colour != 0).then_some(Self { from, way, over: if square > 0.01 { 1.0 / square } else { 0.0 }, radius, half: radius * root(square) / way.1.abs().max(0.01), colour, first, last })
    }

    #[inline]
    pub fn draw(&self, y: i32, screen: Screen, line: &mut [u32]) {
        if y < self.first || y > self.last {
            return;
        }
        let (unit, radius) = (screen.unit.0, self.radius);
        let down = (y as f32 + 0.5) * screen.unit.1 - self.from.1;
        // Its middle in this line, as if it had no ends, and so far to each side.
        let (middle, half) = if self.way.1.abs() > 0.01 { (down / self.way.1 * self.way.0, self.half) } else { (0.0, WIDE * 2.0) };
        let pixel = |x: f32| ((self.from.0 + x) / unit).clamp(0.0, line.len() as f32) as usize;
        let first = pixel((middle - half).max(self.way.0.min(0.0) - radius));
        let last = (pixel((middle + half).min(self.way.0.max(0.0) + radius)) + 1).min(line.len());
        let over = 1.0 / (radius * radius);
        // How bright eight pixels are is computed at once, without a branch; only then it is looked at who gets it.
        for (n, eight) in line[first..last.max(first)].chunks_mut(8).enumerate() {
            let mut light = [0.0; 8];
            for (i, light) in light.iter_mut().enumerate() {
                let across = ((first + n * 8 + i) as f32 + 0.5) * unit - self.from.0;
                let t = ((across * self.way.0 + down * self.way.1) * self.over).clamp(0.0, 1.0);
                let (dx, dy) = (across - t * self.way.0, down - t * self.way.1);
                let rest = (1.0 - (dx * dx + dy * dy) * over).max(0.0);
                *light = rest * rest * 256.0;
            }
            for (p, light) in eight.iter_mut().zip(light) {
                if light >= 1.0 {
                    lighten(p, self.colour, light as u32);
                }
            }
        }
    }
}

/// The square root, a little too large: from a first guess by its exponent, and two steps of Newton's.
fn root(x: f32) -> f32 {
    let guess = f32::from_bits((x.max(1e-6).to_bits() >> 1) + (127 << 22));
    let guess = 0.5 * (guess + x / guess);
    0.5 * (guess + x / guess) + 0.001
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots() {
        for x in [0.0f32, 0.5, 1.0, 2.0, 3.0, 77.0, 1000.5, 1_638_400.0] {
            assert!((0.0..0.01).contains(&((root(x) - x.sqrt()) / x.sqrt().max(1.0))), "{x}");
        }
    }

    /// What is left out beside it has no light: all of it is there, whichever way it goes.
    #[test]
    fn nothing_is_cut_off() {
        let screen = Screen { size: (512, 384), unit: (2.0, 2.0) };
        for (dx, dy) in [(300.0, 200.0), (-300.0, 200.0), (5.0, -200.0), (300.0, 1.5), (300.0, 0.0), (0.0, 300.0), (0.0, 0.0), (-200.0, -3.0)] {
            let (from, radius) = ((500.0f32, 380.0f32), 13.0);
            let stroke = Stroke::new(from, (from.0 + dx, from.1 + dy), radius, 0xFF_FFFF, screen).unwrap();
            for y in 0..384 {
                let mut line = [0; 512];
                stroke.draw(y, screen, &mut line);
                for (x, p) in line.iter().enumerate() {
                    let at = (x as f32 * 2.0 + 1.0 - from.0, y as f32 * 2.0 + 1.0 - from.1);
                    let t = ((at.0 * dx + at.1 * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
                    let away = (at.0 - t * dx).hypot(at.1 - t * dy) / radius;
                    let light = (1.0 - away * away).max(0.0).powi(2) * 255.0;
                    assert!((light - (p & 255) as f32).abs() < 2.0, "{dx} {dy}: {x} {y} {light} {p:x}");
                }
            }
        }
    }
}
