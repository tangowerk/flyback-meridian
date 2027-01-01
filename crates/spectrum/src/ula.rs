//! The chip that draws: when it fetches what, whom it keeps waiting for that, and the picture with its border.
//!
//! All times are clocks of the processor since the interrupt began. Sources: the references for the 48K and the 128K of the World of Spectrum FAQ, and the pages
//! "Contended memory", "Contended I/O" and "Floating bus" of the Sinclair Wiki. They tell of machines that are a clock later when they are warm: these are the early ones.

use alloc::{sync::Arc, vec::Vec};

/// What is seen of a picture: 48 dots and lines of border around the 256 x 192.
pub const WIDTH: usize = 352;
pub const HEIGHT: usize = 288;
const BORDER: usize = 48;
/// A cell is 8 dots wide, and takes 4 clocks.
const CELLS: i32 = (WIDTH / 8) as i32;
const SIDE: i32 = (BORDER / 8) as i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    K48,
    K128,
}

/// How a machine counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Clocks a second, in a line, and lines in a picture.
    pub clock: u32,
    pub line: i32,
    pub lines: i32,
    /// The first clock in which somebody has to wait. The first byte is fetched 3 clocks later.
    pub first: i32,
    /// So long an interrupt is asked for.
    pub asks: i32,
}

impl Timing {
    pub const fn picture(&self) -> i32 {
        self.line * self.lines
    }
}

impl Model {
    pub const fn timing(self) -> Timing {
        match self {
            Model::K48 => Timing { clock: 3_500_000, line: 224, lines: 312, first: 14_335, asks: 32 },
            Model::K128 => Timing { clock: 3_546_900, line: 228, lines: 311, first: 14_361, asks: 36 },
        }
    }
}

/// An instruction that began in a picture may end so much behind it, with all its waiting.
const BEHIND: i32 = 256;

/// For each clock how long an access to its memory has to wait.
pub fn delays(t: Timing) -> Arc<[u8]> {
    const PATTERN: [u8; 8] = [6, 5, 4, 3, 2, 1, 0, 0];
    (0..t.picture() + BEHIND).map(|now| fetching(t, now).map_or(0, |(_, clock)| PATTERN[clock as usize & 7])).collect()
}

/// The line of the 192, and how far into its 128 clocks of fetching this is.
fn fetching(t: Timing, now: i32) -> Option<(i32, i32)> {
    let since = now - t.first;
    (since >= 0 && since < 192 * t.line && since % t.line < 128).then(|| (since / t.line, since % t.line))
}

/// What of its memory is on the data lines in this clock, by the place in the picture's 6912 bytes.
pub fn fetched(t: Timing, now: i32) -> Option<usize> {
    let (y, clock) = fetching(t, now)?;
    let (x, step) = ((clock >> 2 & !1) as usize, clock & 7);
    match step {
        3 | 5 => Some(dots_at(y as usize) + x + (step == 5) as usize),
        4 | 6 => Some(colours_at(y as usize) + x + (step == 6) as usize),
        _ => None,
    }
}

const fn dots_at(y: usize) -> usize {
    (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2
}

const fn colours_at(y: usize) -> usize {
    0x1800 + (y >> 3) * 32
}

/// As far as the picture is drawn: only when something changes it is drawn up to there.
#[derive(Clone)]
pub struct Screen {
    /// A byte for each dot, one of 16 colours.
    pub dots: Vec<u8>,
    pub border: u8,
    /// Pictures: every 16 of them what flashes changes.
    pub pictures: u8,
    row: i32,
    cell: i32,
}

impl Default for Screen {
    fn default() -> Self {
        Self { dots: alloc::vec![0; WIDTH * HEIGHT], border: 7, pictures: 0, row: 0, cell: 0 }
    }
}

/// Eight dots of one colour.
const fn eight(colour: u8) -> u64 {
    colour as u64 * 0x0101_0101_0101_0101
}

/// For each byte of dots the eight bytes that are all ones where one is set, the left one first.
const MASKS: [u64; 256] = {
    let (mut all, mut i) = ([0; 256], 0);
    while i < 256 {
        let mut bit = 0;
        while bit < 8 {
            if i & 0x80 >> bit != 0 {
                all[i] |= 0xFF << (8 * bit);
            }
            bit += 1;
        }
        i += 1;
    }
    all
};

impl Screen {
    /// Draws all whose bytes were fetched, or whose border was looked at, before this clock. `memory`: the 6912 bytes that are shown, and more.
    pub fn draw_to(&mut self, t: Timing, now: i32, memory: &[u8]) {
        while self.row < HEIGHT as i32 {
            let y = self.row - BORDER as i32;
            // The border is looked at every 4 clocks: one that is changed with an OUT that ends 4 to 7 clocks after the first wait is seen from the first dot on.
            let begins = t.first + 4 + y * t.line - 4 * SIDE;
            if now <= begins + 4 * self.cell {
                return;
            }
            let to = ((now - begins + 3) >> 2).min(CELLS);
            self.draw(y, to, memory);
            if self.cell >= CELLS {
                (self.row, self.cell) = (self.row + 1, 0);
            }
        }
    }

    /// Cells of a line up to this one.
    fn draw(&mut self, y: i32, to: i32, memory: &[u8]) {
        let line = &mut self.dots[self.row as usize * WIDTH..][..WIDTH].as_chunks_mut::<8>().0;
        let border = eight(self.border).to_le_bytes();
        let is_paper = (0..192).contains(&y);
        while self.cell < to {
            let x = self.cell - SIDE;
            if !is_paper || !(0..32).contains(&x) {
                line[self.cell as usize] = border;
                self.cell += 1;
                continue;
            }
            // Two at a time, as it fetches them.
            let y = y as usize;
            for x in x as usize..x as usize + 2 {
                let (dots, colours) = (memory[dots_at(y) + x], memory[colours_at(y) + x]);
                let flashes = colours & 0x80 != 0 && self.pictures & 16 != 0;
                let mask = MASKS[(if flashes { !dots } else { dots }) as usize];
                let bright = colours >> 3 & 8;
                let (ink, paper) = (eight(colours & 7 | bright), eight(colours >> 3 & 7 | bright));
                line[x + SIDE as usize] = (ink & mask | paper & !mask).to_le_bytes();
            }
            self.cell += 2;
        }
    }

    /// A new one begins.
    pub fn next(&mut self) {
        (self.row, self.cell) = (0, 0);
        self.pictures = self.pictures.wrapping_add(1);
    }

    pub fn is_possible(&self) -> bool {
        self.border < 8 && self.dots.iter().all(|d| *d < 16)
    }
}

/// Of the 16 colours, as 0x00RRGGBB: the darker ones are at about 85 % of the voltage.
pub fn colours() -> [u32; 16] {
    core::array::from_fn(|i| {
        let level = if i < 8 { 0xD7 } else { 0xFF };
        ((i as u32 >> 1 & 1) * level) << 16 | ((i as u32 >> 2 & 1) * level) << 8 | ((i as u32 & 1) * level)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables of the Sinclair Wiki.
    #[test]
    fn who_waits_and_what_is_on_the_bus() {
        for (model, first) in [(Model::K48, 14_335), (Model::K128, 14_361)] {
            let t = model.timing();
            let delays = delays(t);
            let at = |n: i32| delays[n as usize];
            assert_eq!([0, 1, 2, 3, 4, 5, 6, 7, 8].map(|i| at(first + i)), [6, 5, 4, 3, 2, 1, 0, 0, 6]);
            assert_eq!((at(first - 1), at(first + 127), at(first + 128), at(first + t.line - 1), at(first + t.line)), (0, 0, 0, 0, 6));
            assert_eq!((at(first + 191 * t.line), at(first + 192 * t.line)), (6, 0));
            let bus = [2, 3, 4, 5, 6, 7, 10, 11].map(|i| fetched(t, first + i));
            assert_eq!(bus, [None, Some(0), Some(0x1800), Some(1), Some(0x1801), None, None, Some(2)]);
            assert_eq!(fetched(t, first + t.line + 3), Some(0x100));
            assert_eq!(fetched(t, first + 8 * t.line + 4), Some(0x1820));
        }
        assert_eq!((Model::K48.timing().picture(), Model::K128.timing().picture()), (69_888, 70_908));
    }
}
