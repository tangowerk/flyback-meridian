//! Test images.

use crate::view::{FONT, scale};
use luneo_beam_proto::Shape;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    Card,
    Bars,
    Grid,
    Greys,
    Lines,
    White,
    Red,
    Green,
    Blue,
    Black,
    Motion,
    Edges,
    /// The used part of the picture with its bends, as a frame and squares.
    Shape(Shape),
}

const BARS: [u32; 8] = [0xFFFFFF, 0xC0C000, 0x00C0C0, 0x00C000, 0xC000C0, 0xC00000, 0x0000C0, 0x000000];
const OPAQUE: u32 = 0xFF00_0000;
const GREY: u32 = 0x40_4040;

impl Image {
    pub const ALL: [(Self, &str); 12] = [
        (Self::Card, "Test card"),
        (Self::Bars, "Colour bars"),
        (Self::Grid, "Grid: convergence"),
        (Self::Greys, "Greys"),
        (Self::Lines, "Fine lines"),
        (Self::White, "White"),
        (Self::Red, "Red: purity"),
        (Self::Green, "Green"),
        (Self::Blue, "Blue"),
        (Self::Black, "Black"),
        (Self::Motion, "Motion: 1, 2, 4, 8"),
        (Self::Edges, "Edges: % hidden"),
    ];

    /// Whether every frame looks different.
    pub fn moves(self) -> bool {
        self == Self::Motion
    }

    /// One opaque line. `frame` moves what moves.
    pub fn draw(self, (width, height): (usize, usize), y: usize, frame: u32, line: &mut [u32]) {
        // Interlaced lines come in pairs, one per field, or they would flicker.
        let thick = (1 + (width >= 640) as usize, 1 + (height >= 480) as usize);
        if let Self::Shape(shape) = self {
            return bent(shape, (width, height), thick, y, line);
        }
        let colour = |x: usize| match self {
            Self::Card => card((width, height), thick, x, y),
            Self::Bars => BARS[x * 8 / width],
            Self::Grid => {
                let on = grid((width, height), thick, x, y);
                // And a dot in the middle of every square.
                let middle = |at: usize, len: usize, parts: usize, thick: usize| (at * parts % len).abs_diff(len / 2) < thick * parts;
                if on || middle(x, width, 16, thick.0) && middle(y, height, 12, thick.1) { 0xFFFFFF } else { 0 }
            }
            Self::Greys if y < height / 2 => (x * 256 / width) as u32 * 0x01_0101,
            // Near black and near white: the darkest and the brightest should just be different.
            Self::Greys => match (y * 4 / height, x * 16 / width) {
                (2, i) => (i as u32 * 255 / 15) * 0x01_0101,
                (_, i @ 0..8) => i as u32 * 4 * 0x01_0101,
                (_, i) => (255 - (15 - i as u32) * 4) * 0x01_0101,
            },
            Self::Lines => {
                let pitch = 1 << (x * 4 / width);
                let across = if y < height / 2 { x } else { y };
                if (across / pitch).is_multiple_of(2) { 0xFFFFFF } else { 0 }
            }
            Self::White => 0xFFFFFF,
            Self::Red => 0xFF0000,
            Self::Green => 0x00FF00,
            Self::Blue => 0x0000FF,
            Self::Black => 0,
            Self::Shape(_) => 0,
            Self::Edges => edges((width, height), thick, x, y),
            Self::Motion => {
                let band = y * 4 / height;
                let at = (frame as usize * thick.0) << band;
                let x = (x + width * 8 - at % (width * 8)) % (width / 4);
                let gap = y * 4 % height < height / 16;
                if gap { 0x101010 } else if x < width / 32 { 0xFFFFFF } else { 0x202028 }
            }
        };
        for (x, p) in line.iter_mut().enumerate() {
            *p = colour(x) | OPAQUE;
        }
    }
}

/// What lies outside the shape stays black.
fn bent(shape: Shape, size: (usize, usize), thick: (usize, usize), y: usize, line: &mut [u32]) {
    line.fill(OPAQUE);
    let [left, top, width, height] = shape.area(size);
    let Some(y) = y.checked_sub(top).filter(|y| *y < height) else { return };
    let (from, to) = shape.ends(y, (width, height));
    let step = width as f32 / (to - from);
    let rim = y < thick.1 * 2 || y >= height - thick.1 * 2;
    for (x, p) in line[left..left + width].iter_mut().enumerate().take((to + 0.5) as usize).skip((from + 0.5) as usize) {
        // The place in the straight picture.
        let x = (((x as f32 + 0.5 - from) * step).max(0.0) as usize).min(width - 1);
        let frame = rim || x < thick.0 * 2 || x >= width - thick.0 * 2;
        *p = if frame { 0xFFE6_8E0D } else if grid((width, height), thick, x, y) { 0xFFC0_C0C0 } else { 0xFF10_1010 };
    }
}

/// 16 by 12 squares, and the outermost line of the picture.
fn grid((width, height): (usize, usize), thick: (usize, usize), x: usize, y: usize) -> bool {
    let near = |at: usize, len: usize, parts: usize, thick: usize| (at * parts + thick * parts / 2) % len < thick * parts;
    near(x, width, 16, thick.0) || near(y, height, 12, thick.1) || x == 0 || y == 0 || x == width - 1 || y == height - 1
}

fn card(size @ (width, height): (usize, usize), thick: (usize, usize), x: usize, y: usize) -> u32 {
    // On a screen of 4:3, from its middle, in units of its height.
    let (dx, dy) = ((x as f32 / width as f32 - 0.5) * 4.0 / 3.0, y as f32 / height as f32 - 0.5);
    let r = dx * dx + dy * dy;
    let (inner, outer) = (0.445 * 0.445, 0.455 * 0.455);
    if (inner..outer).contains(&r) {
        return 0xFFFFFF;
    }
    if r < inner {
        return match (y * 12 / height, (dx + 0.5).max(0.0)) {
            (3 | 4, at) => BARS[((at * 8.0) as usize).min(7)],
            (5, at) => ((at * 11.0) as u32).min(10) * 25 * 0x01_0101,
            (6, _) => if grid(size, thick, x, y) { 0xFFFFFF } else { 0 },
            // Finer and finer upright lines.
            (7, at) => {
                let pitch = [4, 3, 2, 1][((at * 4.0) as usize).min(3)];
                if (x / pitch).is_multiple_of(2) { 0xFFFFFF } else { 0 }
            }
            (8, at) => if at < 0.5 { 0x00FF0000 } else { 0x000000FF },
            _ => GREY,
        };
    }
    if grid(size, thick, x, y) {
        return 0xFFFFFF;
    }
    // The outer squares in turn: shows how much hides behind the edges.
    let (column, row) = (x * 16 / width, y * 12 / height);
    let edge = column == 0 || row == 0 || column == 15 || row == 11;
    if edge && (column + row) % 2 == 0 { 0xE68E0D } else if edge { 0 } else { GREY }
}

/// Shows how much each side of the TV set hides: ten steps on every side, each 1 % of the picture deeper than the one
/// before. The lowest number whose step is still there is what is hidden, in percent. The green frame, 2 to 5 %, is where
/// the edge of a TV set usually lies.
fn edges(size @ (width, height): (usize, usize), thick: (usize, usize), x: usize, y: usize) -> u32 {
    const STEPS: usize = 10;
    let (right, below) = (width - 1 - x, height - 1 - y);
    let (across, down) = (x.min(right) * 100 / width, y.min(below) * 100 / height);
    // Large pixels, as for the menu's text.
    let (sx, sy) = scale(size);
    let (lx, ly, w, h) = (x / sx, y / sy, width / sx, height / sy);
    // Of one side: the place along it, the length of a step there, the depth in percent, and where in its number this is.
    let steps = |along: usize, step: usize, depth: usize, digit: &dyn Fn(usize) -> Option<(usize, usize)>| {
        let (n, at) = (along / step, along % step);
        if depth < STEPS {
            return Some(if n == depth && (1..step - 1).contains(&at) { 0xFFFFFF } else { 0 });
        }
        let (column, row) = digit(n)?;
        let bits = FONT[(b'0' - b' ') as usize * 8 + n * 8 + row];
        (bits >> column & 1 != 0).then_some(0xFFFFFF)
    };
    let within = |at: usize, from: usize| at.checked_sub(from).filter(|at| *at < 8);
    // A number starts behind the last step; on the far sides it ends there.
    let number = |at: usize, len: usize| within(at, len * 11 / 100).or_else(|| within(at, len - len * 11 / 100 - 8));
    let (columns, rows) = (w / 2 - STEPS * 8, h / 2 - STEPS * 5);
    let found = if let Some(along) = lx.checked_sub(columns).filter(|a| *a < STEPS * 16) {
        steps(along, 16, down, &|n| Some((within(lx, columns + n * 16 + 4)?, number(ly, h)?)))
    } else if let Some(along) = ly.checked_sub(rows).filter(|a| *a < STEPS * 10) {
        steps(along, 10, across, &|n| Some((number(lx, w)?, within(ly, rows + n * 10 + 1)?)))
    } else {
        None
    };
    if let Some(colour) = found {
        return colour;
    }
    if x.min(right) == 0 || y.min(below) == 0 {
        return 0xFFFFFF;
    }
    match across.min(down) {
        0 | 1 => 0xE68E0D,
        2..=4 => 0x00A040,
        _ => {
            let (dx, dy) = ((x as f32 / width as f32 - 0.5) * 4.0 / 3.0, y as f32 / height as f32 - 0.5);
            let round = (0.325 * 0.325..0.335 * 0.335).contains(&(dx * dx + dy * dy));
            if round { 0xC0C0C0 } else if grid(size, thick, x, y) { 0x505050 } else { 0x101010 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_image_fills_every_size() {
        for (w, h) in [(720, 576), (720, 480), (720, 240), (256, 240), (160, 128), (1280, 720)] {
            for (image, name) in Image::ALL {
                let mut line = vec![0; w];
                for y in 0..h {
                    image.draw((w, h), y, u32::MAX - 3, &mut line);
                    assert!(line.iter().all(|p| p >> 24 == 255), "{name} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn the_steps_at_the_edges_are_alike_on_all_sides() {
        for (w, h) in [(720, 576), (720, 480), (720, 240), (256, 240), (320, 288), (384, 240)] {
            let picture: Vec<Vec<u32>> = (0..h).map(|y| {
                let mut line = vec![0; w];
                Image::Edges.draw((w, h), y, 0, &mut line);
                line
            }).collect();
            let (sx, sy) = scale((w, h));
            let white = |x: usize, y: usize| picture[y][x] == 0xFFFF_FFFF;
            for n in 0..10 {
                let x = (w / sx / 2 - 80 + n * 16 + 8) * sx;
                let y = (h / sy / 2 - 50 + n * 10 + 5) * sy;
                let top: Vec<_> = (0..h.div_ceil(10)).filter(|&d| white(x, d)).collect();
                let bottom: Vec<_> = (0..h.div_ceil(10)).filter(|&d| white(x, h - 1 - d)).collect();
                let left: Vec<_> = (0..w.div_ceil(10)).filter(|&d| white(d, y)).collect();
                let right: Vec<_> = (0..w.div_ceil(10)).filter(|&d| white(w - 1 - d, y)).collect();
                assert_eq!((&top, &left), (&bottom, &right), "{w}x{h} {n}");
                assert!(top.iter().all(|d| d * 100 / h == n) && top.len() >= h / 100, "{w}x{h} {n}: {top:?}");
                assert!(left.iter().all(|d| d * 100 / w == n) && left.len() >= w / 100, "{w}x{h} {n}: {left:?}");
            }
        }
    }

    #[test]
    fn the_shape_shows_its_frame_at_the_ends() {
        let shape = Shape { left: 40, right: 10, top: 16, bottom: 20, pincushion: 20, ..Shape::default() };
        let mut line = vec![0; 720];
        let mut at = |y: usize| {
            Image::Shape(shape).draw((720, 480), y, 0, &mut line);
            let lit = |p: &u32| *p != OPAQUE;
            line.iter().position(lit).map(|l| (l, line.iter().rposition(lit).unwrap(), line[l]))
        };
        assert_eq!((at(15), at(460)), (None, None));
        assert_eq!((at(16), at(238)), (Some((50, 699, 0xFFE6_8E0D)), Some((40, 709, 0xFFE6_8E0D))));
    }

    #[test]
    fn the_card_shows_its_outermost_line() {
        for (w, h) in [(720, 576), (256, 240)] {
            let mut line = vec![0; w];
            for y in 0..h {
                Image::Card.draw((w, h), y, 0, &mut line);
                let white = |x: usize| line[x] == 0xFFFF_FFFF;
                assert!(white(0) && white(w - 1), "{y}");
                assert!((y != 0 && y != h - 1) || (0..w).all(white));
            }
        }
    }
}
