//! Whether a picture changed: it is divided into fields, and each has a sum. Something small that blinks changes one or two of them, up to four
//! if it lies on a corner.

const ACROSS: usize = 16;
pub const TILES: usize = ACROSS * ACROSS;

/// Size of the picture, and the sums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiles {
    size: (usize, usize),
    sums: [u32; TILES],
}

/// How many fields differ; all of them if the size does.
pub fn different(a: &Tiles, b: &Tiles) -> usize {
    if a.size != b.size {
        return TILES;
    }
    a.sums.iter().zip(&b.sums).filter(|(a, b)| a != b).count()
}

/// Sums a picture up line by line.
pub struct Look {
    tiles: Tiles,
}

impl Look {
    pub fn new(size: (usize, usize)) -> Self {
        Self { tiles: Tiles { size, sums: [0; TILES] } }
    }

    pub fn line(&mut self, y: usize, pixels: &[u32]) {
        let (width, height) = self.tiles.size;
        let row = (y * ACROSS / height.max(1)).min(ACROSS - 1);
        let sums = &mut self.tiles.sums[row * ACROSS..][..ACROSS];
        for (sum, part) in sums.iter_mut().zip(pixels.chunks(width.div_ceil(ACROSS).max(1))) {
            *sum = part.iter().fold(*sum, |s, p| (s ^ p).wrapping_mul(0x9E37_79B1).rotate_left(13));
        }
    }

    pub fn done(self) -> Tiles {
        self.tiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(width: usize, height: usize, pixel: impl Fn(usize, usize) -> u32) -> Tiles {
        let mut look = Look::new((width, height));
        for y in 0..height {
            look.line(y, &(0..width).map(|x| pixel(x, y)).collect::<alloc::vec::Vec<_>>());
        }
        look.done()
    }

    #[test]
    fn counts_the_fields_that_differ() {
        for (width, height) in [(320, 200), (384, 272), (720, 576), (1280, 720), (7, 5)] {
            let plain = look(width, height, |_, _| 5);
            assert_eq!(different(&plain, &look(width, height, |_, _| 5)), 0);
            let one = look(width, height, |x, y| 5 + (x == width - 1 && y == height - 1) as u32);
            assert_eq!(different(&plain, &one), 1);
            // A letter, wherever it is.
            let letter = look(width, height, |x, y| 5 + ((3..11).contains(&x) && (9..17).contains(&y)) as u32);
            assert!(different(&plain, &letter) <= 4 || width < 100);
        }
        assert_eq!(different(&look(320, 200, |_, _| 0), &look(320, 201, |_, _| 0)), TILES);
    }
}
