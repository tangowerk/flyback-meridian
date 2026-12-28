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

#[cfg(test)]
mod tests {
    use super::*;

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
