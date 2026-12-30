//! Where the graphics chip has the pixels of its texture. For its caches they aren't in lines: 4x4 pixels follow each other, four of
//! these make a block of 8x8, and the blocks go down in columns that are four of them wide.

/// Of the texture every job reads from; as in shaders/common.glsl and tools/shaders/record.c.
pub const WIDTH: usize = 768;
pub const HEIGHT: usize = 576;
/// Around the picture in the texture, black.
pub const BORDER: usize = 4;
/// In pixels, with what the chip may read behind them.
pub const LEN: usize = WIDTH * HEIGHT;

/// Number of the pixel in the texture's memory.
#[inline(always)]
pub const fn index(x: usize, y: usize) -> usize {
    let (row, column) = (y / 8 * 256 + (y & 4) * 8 + (y & 3) * 4, x / 32 * (HEIGHT / 8 * 256));
    column + row + ((x / 8) & 3) * 64 + (x & 4) * 4 + (x & 3)
}

/// A picture into the texture, inside its border. The texture's red is the framebuffer's blue: the texture unit swaps them (record.c), so nothing
/// is computed here. The border is one 4x4 block wide, so such blocks of the texture are blocks of the picture, 64 bytes, a line of the cache;
/// they are written in the order in which they lie in the memory.
pub fn put(texture: &mut [u32], (width, height): (usize, usize), pixels: &[u32]) {
    assert!(width + 2 * BORDER <= WIDTH && height + 2 * BORDER <= HEIGHT);
    let blocks = texture.as_chunks_mut::<16>().0;
    let (wide, high) = (width.div_ceil(4), height.div_ceil(4));
    for top in (0..high + 1).step_by(2) {
        for left in (0..wide + 1).step_by(2) {
            for (x, y) in [(left, top), (left + 1, top), (left, top + 1), (left + 1, top + 1)] {
                // Without the border.
                let (Some(bx), Some(by)) = (x.checked_sub(1), y.checked_sub(1)) else { continue };
                if bx >= wide || by >= high {
                    continue;
                }
                let block = &mut blocks[index(x * 4, y * 4) / 16];
                let (rows, at) = (block.as_chunks_mut::<4>().0, by * 4 * width + bx * 4);
                if let (true, Some(from)) = (bx * 4 + 4 <= width && by * 4 + 4 <= height, pixels.get(at..at + 3 * width + 4)) {
                    rows.iter_mut().enumerate().for_each(|(i, row)| row.copy_from_slice(&from[i * width..][..4]));
                } else {
                    for (i, p) in block.iter_mut().enumerate() {
                        let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
                        *p = if x < width && y < height { pixels[y * width + x] } else { 0 };
                    }
                }
            }
        }
    }
}

/// The parts of the texture's memory with a picture and its border, in pixels: of each column the upper part.
pub fn used((width, height): (usize, usize)) -> impl Iterator<Item = core::ops::Range<usize>> {
    let len = (height + 2 * BORDER).div_ceil(8) * 256;
    (0..(width + 2 * BORDER).div_ceil(32)).map(move |column| index(column * 32, 0)).map(move |at| at..at + len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_put_as_its_pixels() {
        for (width, height) in [(384, 272), (384, 247), (720, 285), (720, 288), (320, 240), (360, 288), (319, 201), (5, 3), (1, 1), (760, 568)] {
            let pixels: Vec<u32> = (1..=width * height).map(|i| i as u32).collect();
            let mut texture = vec![0; LEN];
            put(&mut texture, (width, height), &pixels);
            let mut want = vec![0; LEN];
            (0..height).for_each(|y| (0..width).for_each(|x| want[index(x + BORDER, y + BORDER)] = pixels[y * width + x]));
            assert!(texture == want, "{width}x{height}");
            // All of it and of the border goes to the chip.
            let used: Vec<_> = used((width, height)).collect();
            for (x, y) in (0..height + 2 * BORDER).flat_map(|y| (0..width + 2 * BORDER).map(move |x| (x, y))) {
                assert!(used.iter().any(|u| u.contains(&index(x, y))) && used.iter().all(|u| u.end <= LEN));
            }
        }
    }

    /// tools/shaders/make.py prints both from what Mesa makes of a texture.
    #[test]
    fn as_mesa_does_it() {
        let some = [(0, 0), (1, 0), (4, 0), (8, 0), (32, 0), (0, 1), (0, 4), (0, 8), (40, 200)];
        assert_eq!(some.map(|(x, y)| index(x, y)), [0, 1, 16, 64, 18432, 4, 32, 256, 24896]);
        let all = (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| index(x, y)));
        let hash = all.fold(0xCBF2_9CE4_8422_2325u64, |h, i| (h ^ i as u64).wrapping_mul(0x100_0000_01B3));
        assert_eq!(hash, 0xb904_ba32_387f_0325);
    }
}
