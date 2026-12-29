//! A whole picture for every field: a video shows 50 or 60 of them a second, as the tube did. Where nothing moves the two fields together are
//! the picture; where something does, the lines that aren't there are what lies between their neighbours.

/// Less isn't a movement.
const LEAST: u8 = 8;

pub struct Weaver {
    width: usize,
    /// The fields as they were before the newest ones came.
    before: Vec<u32>,
    /// Whether a pixel was another one when its line was drawn the last time.
    moved: Vec<bool>,
    out: Vec<u32>,
}

fn differs(a: u32, b: u32) -> bool {
    a != b && a.to_le_bytes().iter().zip(b.to_le_bytes()).any(|(a, b)| a.abs_diff(b) > LEAST)
}

fn between(a: u32, b: u32) -> u32 {
    // Of each colour, rounded down.
    (a & b) + ((a ^ b) >> 1 & 0x7F_7F7F)
}

impl Weaver {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, before: vec![0; width * height], moved: vec![false; width * height], out: vec![0; width * height] }
    }

    /// `pixels`: both fields as they were shown last, the one with the odd lines or (`lower` false) the even ones just now.
    pub fn field(&mut self, pixels: &[u32], lower: bool) -> &[u32] {
        let (width, height) = (self.width, pixels.len() / self.width);
        let is_new = |y: usize| (y % 2 == 1) == lower;
        for y in (0..height).filter(|y| is_new(*y)) {
            let line = y * width..(y + 1) * width;
            for ((now, before), moved) in pixels[line.clone()].iter().zip(&mut self.before[line.clone()]).zip(&mut self.moved[line]) {
                *moved = differs(*now, *before);
                *before = *now;
            }
        }
        self.out.copy_from_slice(pixels);
        for y in (0..height).filter(|y| !is_new(*y)) {
            // At the edges there is only one neighbour.
            let above = if y > 0 { y - 1 } else { y + 1 }.min(height - 1);
            let below = if y + 1 < height { y + 1 } else { above };
            for x in 0..width {
                let at = |y: usize| y * width + x;
                let moves = |i: usize| self.moved[i] || x > 0 && self.moved[i - 1] || x + 1 < width && self.moved[i + 1];
                if moves(at(y)) || moves(at(above)) || moves(at(below)) {
                    self.out[at(y)] = between(pixels[at(above)], pixels[at(below)]);
                }
            }
        }
        &self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (32, 24);

    fn picture(pixel: impl Fn(usize, usize) -> u32) -> Vec<u32> {
        (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect()
    }

    /// The lines of a field come into what is there.
    fn show(tube: &mut [u32], picture: &[u32], lower: bool) {
        for y in (lower as usize..SIZE.1).step_by(2) {
            tube[y * SIZE.0..][..SIZE.0].copy_from_slice(&picture[y * SIZE.0..][..SIZE.0]);
        }
    }

    #[test]
    fn what_stands_still_is_whole() {
        // Lines of one colour each: the worst for whoever guesses.
        let still = picture(|_, y| y as u32 % 2 * 0xFF_FFFF);
        let (mut weaver, mut tube) = (Weaver::new(SIZE.0, SIZE.1), picture(|_, _| 0));
        for n in 0..6 {
            show(&mut tube, &still, n % 2 == 1);
            let out = weaver.field(&tube, n % 2 == 1);
            if n >= 3 {
                assert!(out == still, "field {n}");
            }
        }
    }

    #[test]
    fn what_moves_has_no_teeth() {
        let bar = |n: usize| picture(move |x, _| if (n * 4..n * 4 + 8).contains(&x) { 0xFF_FFFF } else { 0 });
        let (mut weaver, mut tube) = (Weaver::new(SIZE.0, SIZE.1), picture(|_, _| 0));
        for n in 0..6 {
            show(&mut tube, &bar(n), n % 2 == 1);
            assert!(weaver.field(&tube, n % 2 == 1) == bar(n), "field {n}");
        }
    }

    #[test]
    fn the_middle_of_two_colours() {
        assert_eq!(between(0xFF_00_10, 0x01_00_20), 0x80_00_18);
        assert_eq!(between(0xFF_FFFF, 0xFF_FFFF), 0xFF_FFFF);
        assert!(!differs(0x10_1010, 0x18_0810) && differs(0x10_1010, 0x19_1010));
    }
}
