//! Pictures that one pass draws and another reads: how they lie in memory, and what the chip has to be told about them.
//!
//! All but the last one are in the chip's own order ("UIF"): blocks of 256 bytes, in columns four blocks wide. Sizes and padding as Mesa's `v3d_setup_slices` and
//! `v3d_get_ub_pad` make them (`src/gallium/drivers/v3d/v3d_resource.c`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Depths, for maps of shadows.
    Depth16,
    /// Three small floats without a sign.
    Float11,
    /// Four half floats.
    Float16,
    /// Of the screen: blue, green, red, nothing; one line after the other.
    Page,
}

impl Format {
    pub fn bytes(self) -> usize {
        match self {
            Format::Depth16 => 2,
            Format::Float11 | Format::Page => 4,
            Format::Float16 => 8,
        }
    }

    /// Pixels of a block of 256 bytes.
    fn block(self) -> [usize; 2] {
        match self {
            Format::Depth16 => [16, 8],
            Format::Float11 | Format::Page => [8, 8],
            Format::Float16 => [8, 4],
        }
    }

    /// "Texture Data Formats".
    fn read(self) -> u32 {
        match self {
            Format::Depth16 => 21,
            Format::Float11 => 19,
            Format::Float16 | Format::Page => 18,
        }
    }

    /// "Output Image Format".
    pub(super) fn store(self) -> u32 {
        match self {
            Format::Depth16 => 42,
            Format::Float11 => 8,
            Format::Float16 => 18,
            Format::Page => 27,
        }
    }
}

const BLOCK: usize = 256;
/// Rows of blocks: in a page of 4 KB, one and a half times that, and in the chip's cache of pages.
const HALF_MORE: usize = 6;
const CACHE: usize = 32;

/// Of the memory of a surface.
const ALIGN: usize = 4096;
/// "Memory Format".
const LINES: u32 = 0;
const BLOCKS: u32 = 4;
const BLOCKS_XOR: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub address: u32,
    pub width: usize,
    pub height: usize,
    pub format: Format,
    /// Bytes from one line to the next, only of a page.
    pitch: usize,
}

impl Surface {
    /// `address`: a multiple of 4096. `None`: so small that it would have to lie in another order, or larger than the chip can.
    pub fn new(address: u32, width: usize, height: usize, format: Format) -> Option<Self> {
        let [w, _] = format.block();
        let good = width > 2 * w && height > 4 && width <= 4096 && height <= 4096 && (address as usize).is_multiple_of(ALIGN) && format != Format::Page;
        good.then_some(Self { address, width, height, format, pitch: 0 })
    }

    pub fn page(address: u32, width: usize, height: usize, pitch: usize) -> Self {
        Self { address, width, height, format: Format::Page, pitch }
    }

    /// Rows of blocks that the picture needs, and those that are added.
    fn rows(&self) -> (usize, usize) {
        let rows = self.height.div_ceil(self.format.block()[1]);
        let over = rows % CACHE;
        let pad = match over {
            0 => 0,
            1..HALF_MORE if rows < CACHE => 0,
            1..HALF_MORE => HALF_MORE - over,
            o if o > CACHE - HALF_MORE => CACHE - over,
            _ => 0,
        };
        (rows, pad)
    }

    /// Every second column is then in another order.
    fn xor(&self) -> bool {
        let (rows, pad) = self.rows();
        (rows + pad).is_multiple_of(CACHE)
    }

    /// Bytes in memory, to a multiple of what the next one needs.
    pub fn size(&self) -> usize {
        if self.format == Format::Page {
            return self.pitch * self.height;
        }
        let (rows, pad) = self.rows();
        (self.width.div_ceil(self.format.block()[0]).next_multiple_of(4) * (rows + pad) * BLOCK).next_multiple_of(ALIGN)
    }

    /// For the packet that stores a tile: memory format, and rows of blocks or bytes of a line.
    pub(super) fn store(&self) -> (u32, u32) {
        let (rows, pad) = self.rows();
        match self.format {
            Format::Page => (LINES, self.pitch as u32),
            _ => (if self.xor() { BLOCKS_XOR } else { BLOCKS }, (rows + pad) as u32),
        }
    }

    /// "Texture Shader State": for the programs that read it. Not of a page.
    pub(super) fn state(&self) -> [u8; 24] {
        const RED: u32 = 2;
        const ONE: u32 = 1;
        let swizzle = match self.format {
            Format::Depth16 => [RED; 4],
            Format::Float11 => [RED, RED + 1, RED + 2, ONE],
            _ => [RED, RED + 1, RED + 2, RED + 3],
        };
        let (_, pad) = self.rows();
        let mut words = [0u64; 3];
        let mut put = |start: usize, value: u64| {
            words[start / 64] |= value << (start % 64);
            // Some lie over the border between two words.
            if !start.is_multiple_of(64) && start / 64 < 2 {
                words[start / 64 + 1] |= value >> (64 - start % 64);
            }
        };
        put(0, self.address.into());
        put(32, (self.size() / 64) as u64);
        put(58, self.width as u64);
        put(72, self.height as u64);
        put(86, 1);
        put(100, self.format.read().into());
        (0..4).for_each(|i| put(108 + 3 * i, swizzle[i].into()));
        // Always in blocks, however small.
        put(134, 1);
        // Only read when there is an extended part.
        put(107, 1);
        put(128, pad as u64);
        put(132, self.xor().into());
        let mut out = [0; 24];
        out.as_chunks_mut::<8>().0.iter_mut().zip(words).for_each(|(o, w)| *o = w.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(state: &[u8; 24], start: usize, size: usize) -> u32 {
        (0..size).map(|i| u32::from(state[(start + i) / 8] >> ((start + i) % 8) & 1) << i).sum()
    }

    /// What Mesa wrote for the same surfaces, recorded with tools/scene/effects.
    #[test]
    fn they_lie_as_mesa_puts_them() {
        for (width, height, format, memory, rows) in [
            (512, 512, Format::Depth16, BLOCKS_XOR, 64), (1024, 1024, Format::Depth16, BLOCKS_XOR, 128), (360, 144, Format::Float11, BLOCKS, 18),
            (720, 288, Format::Float16, BLOCKS, 72), (360, 144, Format::Float16, BLOCKS, 38), (180, 72, Format::Float11, BLOCKS, 9), (90, 36, Format::Float11, BLOCKS, 5),
            (45, 18, Format::Float11, BLOCKS, 3),
        ] {
            let s = Surface::new(0x2800_0000, width, height, format).unwrap();
            assert_eq!(s.store(), (memory, rows), "{width}x{height} {format:?}");
        }
    }

    #[test]
    fn states_say_what_the_surface_is() {
        let s = Surface::new(0x2801_3000, 360, 144, Format::Float16).unwrap();
        let state = s.state();
        assert_eq!([(0, 32), (58, 14), (72, 14), (86, 14), (128, 4), (132, 1), (134, 1)].map(|(a, n)| bits(&state, a, n)), [0x2801_3000, 360, 144, 1, 2, 0, 1]);
        assert_eq!([108, 111, 114, 117].map(|a| bits(&state, a, 3)), [2, 3, 4, 5]);
        assert_eq!(bits(&Surface::new(0, 512, 512, Format::Depth16).unwrap().state(), 132, 1), 1);
    }

    #[test]
    fn what_the_chip_cannot_is_refused() {
        assert!(Surface::new(0, 16, 16, Format::Float11).is_none() && Surface::new(8, 360, 144, Format::Float11).is_none());
        assert!(Surface::new(0, 5000, 144, Format::Float11).is_none() && Surface::new(0, 720, 288, Format::Page).is_none());
    }
}
